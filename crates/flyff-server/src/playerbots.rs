//! What the server hands the playerbots at start: the hunting table, built from the spawn data it loaded (`notes/playerbots.md`,
//! "Plan for session 32"), and the shopkeepers. Same code for both profiles: each profile's own data gives its own tables.

use flyff_bot::playerbots::hunting::{
    Area, Boss, Ground, HuntingTable, MADRIGAL, Region, Wing, is_boss_class, is_left_alone_class,
    point_in_poly,
};
use flyff_common::defs::define::OT_MOVER;
use flyff_common::defs::itemkind::{IK1_CHARGED, IK2_BLINKWING, IK3_BLINKWING, IK3_TOWNBLINKWING};
use flyff_data::GameData;
use flyff_sim::num::Vec3;

/// Areas of one monster closer than this are one ground.
const MERGE_M: f32 = 24.0;
/// A merged ground stays smaller than this on each side: a chain of spawn areas would grow into one box over the town (V15's Aibatts,
/// session 32), and the bots took the town for their ground.
const MAX_SIDE_M: f32 = 160.0;

/// `a` and `b` (both of one monster) make one ground.
fn joins(a: &Area, b: &Area) -> bool {
    let u = a.union(b);
    a.gap(b) <= MERGE_M && u.0[2] - u.0[0] <= MAX_SIDE_M && u.0[3] - u.0[1] <= MAX_SIDE_M
}
/// A ground with fewer monsters than this is a lone quest or event monster (Ren, Sisif, Shuraiture...), not a hunting ground.
const MIN_COUNT: u32 = 3;
/// Monster levels above this are not real (the data's `-1`).
const MAX_LEVEL: u32 = 200;
/// Madrigal's monsters attack first from this level (`flyff_game::world::respawn::AGGRESSIVE_MIN_LEVEL`).
const AGGRESSIVE_MIN_LEVEL: u32 = 7;

/// The hunting table of `data`: every monster spawn line of every loaded world, as grounds (merged per monster where the areas
/// touch) and boss areas; Madrigal's continents and towns. Monsters that cannot be fought (not killable, flying, level -1, no
/// monster at all), the collectors' catchers and lone quest monsters are left out.
pub fn hunting_table(data: &GameData) -> HuntingTable {
    let mut t = HuntingTable::default();
    if let Some(f) = data.worlds.folders.get("wdmadrigal") {
        for c in &f.continents {
            if !c.use_real_data || c.vertices.is_empty() {
                continue;
            }
            let Ok(id) = u8::try_from(c.id) else {
                continue;
            };
            // the first block of an id wins, as in `Continents::from_defs`
            if t.regions.iter().any(|r| r.id == id && r.town == c.town) {
                continue;
            }
            t.regions.push(Region {
                id,
                name: c.name.clone(),
                town: c.town,
                poly: c.server_points(),
            });
        }
    }
    let continent = |world: u32, p: Vec3| -> u8 {
        if world != MADRIGAL {
            return 0;
        }
        t.regions
            .iter()
            .filter(|r| !r.town)
            .find(|r| point_in_poly(&r.poly, p.x as i32, p.z as i32))
            .map_or(0, |r| r.id)
    };
    let mut grounds: Vec<Ground> = Vec::new();
    let mut bosses: Vec<Boss> = Vec::new();
    for folder in data.worlds.folders.values() {
        for world in &folder.world_ids {
            let world = *world;
            for r in folder
                .respawns
                .iter()
                .filter(|r| r.obj_type == OT_MOVER && r.max_count > 0)
            {
                let Some(m) = data.mover(r.index) else {
                    continue;
                };
                if !(1..=MAX_LEVEL).contains(&m.level)
                    || m.flying != 0
                    || m.killable == 0
                    || is_left_alone_class(m.class)
                {
                    continue;
                }
                let area = Area::of_rect(r.rect);
                if is_boss_class(m.class) {
                    bosses.push(Boss {
                        world,
                        area,
                        prop: m.id,
                        name: m.name.clone(),
                        level: m.level,
                        class: m.class,
                    });
                    continue;
                }
                let aggressive = if world == MADRIGAL {
                    m.level >= AGGRESSIVE_MIN_LEVEL
                } else {
                    r.max_attack_num > 0
                };
                let count = u32::try_from(r.max_count).unwrap_or(0);
                if let Some(g) = grounds
                    .iter_mut()
                    .find(|g| g.world == world && g.prop == m.id && joins(&g.area, &area))
                {
                    g.area = g.area.union(&area);
                    g.count = g.count.saturating_add(count);
                    g.aggressive |= aggressive;
                    continue;
                }
                grounds.push(Ground {
                    world,
                    area,
                    prop: m.id,
                    name: m.name.clone(),
                    level: m.level,
                    count,
                    aggressive,
                    region: 0,
                });
            }
        }
    }
    // a merge can make two grounds of one monster touch: merge again until nothing changes
    loop {
        let mut merged = false;
        let mut i = 0;
        while i < grounds.len() {
            let mut j = i + 1;
            while j < grounds.len() {
                let (a, b) = (&grounds[i], &grounds[j]); // BOUNDS: i < j < len
                if a.world == b.world && a.prop == b.prop && joins(&a.area, &b.area) {
                    let b = grounds.remove(j);
                    let a = &mut grounds[i]; // BOUNDS: i < j <= len after the removal
                    a.area = a.area.union(&b.area);
                    a.count = a.count.saturating_add(b.count);
                    a.aggressive |= b.aggressive;
                    merged = true;
                } else {
                    j += 1;
                }
            }
            i += 1;
        }
        if !merged {
            break;
        }
    }
    grounds.retain(|g| g.count >= MIN_COUNT);
    for g in &mut grounds {
        g.region = continent(g.world, g.area.centre());
    }
    grounds.sort_by(|a, b| {
        (a.world, a.level, a.prop)
            .cmp(&(b.world, b.level, b.prop))
            .then(a.area.0[0].total_cmp(&b.area.0[0]))
    });
    t.grounds = grounds;
    t.bosses = bosses;
    t.wings = wings(data, &t);
    t
}

/// The Blinkwings with a price (a shop can sell them): the town wing and the wings with a destination of their own, with the
/// continent they lead to. The wings without a price (v6: Darkon 1 and 3, the dungeons) are never for sale, so the bots do not use
/// them; nor the escape wing of the cash shop.
fn wings(data: &GameData, t: &HuntingTable) -> Vec<Wing> {
    let mut out: Vec<Wing> = data
        .items
        .iter()
        .filter_map(|(_, p)| {
            // the escape wing (a cash item, `IK1_CHARGED`) is no shop's
            if p.item_kind2 != IK2_BLINKWING
                || p.item_kind1 == IK1_CHARGED
                || p.cost == 0
                || p.cost == u32::MAX
            {
                return None;
            }
            let min_level = if p.limit_level1 == u32::MAX {
                0
            } else {
                p.limit_level1
            };
            if p.item_kind3 == IK3_TOWNBLINKWING {
                return Some(Wing {
                    item: p.id,
                    to: None,
                    region: 0,
                    min_level,
                    cost: p.cost,
                });
            }
            if p.item_kind3 != IK3_BLINKWING || p.weapon_type == 0 || p.weapon_type == u32::MAX {
                return None;
            }
            let [x, y, z, _] = p.item_atk_order;
            let at = Vec3::new(x as f32, y as f32, z as f32);
            let region = t.continent_of(p.weapon_type, at).map_or(0, |r| r.id);
            Some(Wing {
                item: p.id,
                to: Some((p.weapon_type, at)),
                region,
                min_level,
                cost: p.cost,
            })
        })
        .collect();
    out.sort_by_key(|w| w.item);
    out
}

/// The shopkeepers of `data` for the bots' shop visits ([`flyff_bot::playerbots::shop`]): every NPC definition with a penya shop
/// (vendor type 0) and a stock, in file order, with the items of all its tabs. Where they stand the bots ask the server.
pub fn shop_table(data: &GameData) -> flyff_bot::playerbots::shop::ShopTable {
    let vendors = data
        .npcs
        .by_key
        .values()
        .filter(|d| d.vendor.vendor_type == 0 && flyff_game::world::dyo::language_allows(d))
        .filter_map(|d| {
            let mut items: Vec<u32> = d
                .vendor
                .tabs
                .iter()
                .flat_map(|t| t.stock.iter().map(|e| e.item))
                .collect();
            items.sort_unstable();
            items.dedup();
            (!items.is_empty()).then(|| flyff_bot::playerbots::shop::Vendor {
                key: d.key.clone(),
                items,
            })
        })
        .collect();
    flyff_bot::playerbots::shop::ShopTable::new(vendors)
}

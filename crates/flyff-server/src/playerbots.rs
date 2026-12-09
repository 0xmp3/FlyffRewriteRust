//! What the server hands the playerbots at start: the hunting table, built from the spawn data it loaded (`notes/playerbots.md`,
//! "Plan for session 32"), and the shopkeepers. Same code for both profiles: each profile's own data gives its own tables.

use flyff_bot::playerbots::hunting::{
    Area, Boss, Ground, HuntingTable, MADRIGAL, Region, Wing, capacity_of, is_boss_class,
    is_left_alone_class, point_in_poly,
};
use flyff_common::defs::define::OT_MOVER;
use flyff_common::defs::itemkind::{IK1_CHARGED, IK2_BLINKWING, IK3_BLINKWING, IK3_TOWNBLINKWING};
use flyff_data::GameData;
use flyff_game::world::respawn::{effective_mover_count, mover_base_time};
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

/// The share of a spawn line's maximum one due check brings back when the ground is hunted bare: the checks alternate between a
/// refill to the maximum and one to half (`flyff_game::world::respawn::plan_refill`), so 1 and 1/2 by turns.
const REFILL_SHARE: f32 = 0.75;

/// The monsters a minute spawn line of `max_count` (after `gameplay.increased_spawn`) and `base_time` gives when it is hunted
/// bare: [`REFILL_SHARE`] of the maximum at each due check, one about every `base_time + 1` seconds (the respawn's countdown
/// rolls `base * [50, 149] / 100` and counts down once a second, `flyff_game::world::respawn`).
pub fn line_supply(max_count: i32, base_time: u16) -> f32 {
    REFILL_SHARE * max_count.max(0) as f32 * 60.0 / (f32::from(base_time) + 1.0)
}

/// The hunting table of `data`: every monster spawn line of every loaded world, as grounds (merged per monster where the areas
/// touch) and boss areas; Madrigal's continents and towns. Monsters that cannot be fought (not killable, flying, level -1, no
/// monster at all), the collectors' catchers and lone quest monsters are left out. Each ground's supply and capacity follow from
/// its lines' respawn ([`line_supply`]) at `increased_spawn` (`gameplay.increased_spawn`).
pub fn hunting_table(data: &GameData, increased_spawn: f32) -> HuntingTable {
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
                let drop = Vec3::new(r.pos[0], r.pos[1], r.pos[2]);
                let supply = line_supply(
                    effective_mover_count(r.max_count, m, increased_spawn),
                    mover_base_time(r.time_s, m),
                );
                if let Some(g) = grounds
                    .iter_mut()
                    .find(|g| g.world == world && g.prop == m.id && joins(&g.area, &area))
                {
                    g.area = g.area.union(&area);
                    g.count = g.count.saturating_add(count);
                    if count > g.drop_count {
                        g.drop = Some(drop);
                        g.drop_count = count;
                    }
                    g.supply += supply;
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
                    supply,
                    capacity: 0,
                    drop: Some(drop),
                    drop_count: count,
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
                    a.supply += b.supply;
                    a.aggressive |= b.aggressive;
                    if b.drop_count > a.drop_count {
                        a.drop = b.drop;
                        a.drop_count = b.drop_count;
                    }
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
        g.capacity = capacity_of(g.supply);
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

/// The towns of the town bots (`notes/playerbots-town.md`): the revival points of Madrigal named `flaris`, `saintmorning` and
/// `darkon` (the lodestars a player is revived at; v6 has no town outlines in its continent file). The first point of each key
/// wins; a profile without one of them has that town missing.
pub fn towns(data: &GameData) -> Vec<flyff_bot::playerbots::town::Town> {
    let mut out: Vec<flyff_bot::playerbots::town::Town> = Vec::new();
    for key in ["flaris", "saintmorning", "darkon"] {
        if let Some((world, r)) = data
            .worlds
            .revival
            .points
            .iter()
            .find(|(w, r)| *w == MADRIGAL && r.key.eq_ignore_ascii_case(key))
        {
            out.push(flyff_bot::playerbots::town::Town::of(
                key,
                *world,
                Vec3::new(r.pos[0], r.pos[1], r.pos[2]),
            ));
        }
    }
    out
}

/// The server's static collision as the town layout's ground ([`flyff_bot::playerbots::layout::Ground`]).
struct CollisionGround<'a>(&'a flyff_sim::CollisionWorld);

impl flyff_bot::playerbots::layout::Ground for CollisionGround<'_> {
    fn height_below(&self, x: f32, y: f32, z: f32) -> f32 {
        self.0.full_height(Vec3::new(x, y, z))
    }

    fn walkable(&self, x: f32, z: f32) -> bool {
        self.0.height_attr(x, z) == 0
    }

    fn land_height(&self, x: f32, z: f32) -> f32 {
        self.0.land_height(x, z)
    }
}

/// Where Madrigal's NPCs stand (x, z), from its `.dyo` (empty when it cannot be read).
fn madrigal_npcs(vfs: &flyff_vfs::Vfs) -> Vec<(f32, f32)> {
    madrigal_npc_places(vfs)
        .into_iter()
        .map(|(_, x, z)| (x, z))
        .collect()
}

/// Madrigal's NPCs from its `.dyo`: the `character.inc` key (empty for a nameless mover) and where it stands (x, z).
pub fn madrigal_npc_places(vfs: &flyff_vfs::Vfs) -> Vec<(String, f32, f32)> {
    use flyff_common::defs::define::OT_MOVER;
    let Ok(bytes) = vfs.read("world/wdmadrigal/wdmadrigal.dyo") else {
        return Vec::new();
    };
    let Ok(parsed) = flyff_formats::dyo::parse(&bytes) else {
        return Vec::new();
    };
    parsed
        .value
        .records
        .iter()
        .filter(|r| r.obj_type == OT_MOVER)
        .map(|r| {
            let [x, _, z] = r.base.absolute_position(None);
            let key = r
                .mover()
                .map(|m| m.character_key.to_string_lossy_ascii())
                .unwrap_or_default();
            (key, x, z)
        })
        .collect()
}

/// [`towns`] with their spots ([`flyff_bot::playerbots::layout`]): read from `<home>/data/playerbots-towns.json`, a town missing
/// there generated from Madrigal's collision and NPCs and written back. Without collision (no derived data) the towns have no
/// spots (the bots stand on a ring around the lodestar). Returns a warning to log, if any.
pub fn towns_laid_out(
    data: &GameData,
    collision: Option<&flyff_sim::CollisionWorld>,
    vfs: Option<&flyff_vfs::Vfs>,
    home: &std::path::Path,
) -> (Vec<flyff_bot::playerbots::town::Town>, Option<String>) {
    use flyff_bot::playerbots::layout;
    let mut towns = towns(data);
    let Some(c) = collision else {
        return (
            towns,
            Some("no collision data: the town bots stand around the lodestars".to_owned()),
        );
    };
    let npcs = vfs.map(madrigal_npcs).unwrap_or_default();
    // the bankers and shopkeepers the idlers visit: `MMI_BANKING` in the menus, a penya shop
    let posts: Vec<layout::Post> = vfs
        .map(madrigal_npc_places)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(key, x, z)| {
            let d = data.npcs.get(&key)?;
            let bank = d.menus.contains(&flyff_common::defs::neuz::MMI_BANKING);
            let shop =
                d.vendor.vendor_type == 0 && d.vendor.tabs.iter().any(|t| !t.stock.is_empty());
            (bank || shop).then_some(layout::Post { x, z, bank })
        })
        .collect();
    let ground = CollisionGround(c);
    let make = |t: &flyff_bot::playerbots::town::Town| {
        let l = layout::generate(t, &ground, &npcs, &posts);
        tracing::info!(target: "playerbots", "town spots of {}: {} stalls, {} idle spots, {} bank and {} shop visits generated", t.key, l.stalls.len(), l.idle.len(), l.bank.len(), l.shops.len());
        l
    };
    let ctrls = flyff_sim::collision::dynamic::DynamicColliders::new();
    let solid = flyff_bot::playerbots::path::Solid {
        world: c,
        ctrls: &ctrls,
    };
    let fill = |t: &flyff_bot::playerbots::town::Town, l: &mut layout::TownLayout| {
        if !l.roads.is_empty() {
            return false;
        }
        let at = std::time::Instant::now();
        let roads = flyff_bot::playerbots::roads::generate(t, solid);
        let dropped = flyff_bot::playerbots::roads::drop_spots(l, &roads.cut_off);
        l.roads = roads.nodes;
        let links: usize = l.roads.iter().map(|n| n.to.len()).sum();
        tracing::info!(target: "playerbots", "town roads of {}: {} nodes, {links} links generated in {:.1} s; {dropped} spots no walk reaches left out", t.key, l.roads.len(), at.elapsed().as_secs_f32());
        !l.roads.is_empty()
    };
    let (layouts, warning) = layout::load_or_make(&layout::path_in(home), &towns, &make, &fill);
    for (t, l) in towns.iter_mut().zip(layouts) {
        t.layout = l;
    }
    (towns, warning)
}

/// A kill every this many seconds while a bot grinds (`tests/bot_load.rs`, session 40: 600 bots spread over their grounds made
/// 1,900 kills in 30 s, about one a bot every 10 s).
const CATCH_UP_KILL_S: f64 = 10.0;
/// The share of its time a bot grinds (the rest: resting, eating, shop trips, deaths, walking to a ground).
const CATCH_UP_BUSY: f64 = 0.6;

/// The activity gating's catch-up (`notes/playerbots-scale.md`): the EXP an hour of grinding is worth at each level (index = level,
/// `0..=MAX_LEVEL`), before the server's EXP rate. The monsters are those of the hunting table's grounds one level below to one
/// above (the nearest lower level that has grounds when none), each worth its `exp_value`. A first model: no level-difference
/// factor, no party bonus.
pub fn catch_up_exp(data: &GameData, t: &HuntingTable) -> Vec<u64> {
    let exp_of = |level: u32| -> Option<f64> {
        let near: Vec<f64> = t
            .grounds
            .iter()
            .filter(|g| g.level + 1 >= level && g.level <= level + 1)
            .filter_map(|g| data.mover(g.prop))
            .map(|m| m.exp_value.max(0) as f64)
            .collect();
        (!near.is_empty()).then(|| near.iter().sum::<f64>() / near.len() as f64)
    };
    let per_hour = 3600.0 / CATCH_UP_KILL_S * CATCH_UP_BUSY;
    let mut last = 0.0;
    (0..=MAX_LEVEL)
        .map(|level| {
            if let Some(e) = exp_of(level) {
                last = e;
            }
            (last * per_hour) as u64
        })
        .collect()
}

/// The EXP from each level to the next (index = level, `0..=MAX_LEVEL`; `GetMaxExp1`, `flyff_rules::progression::next_exp`: the
/// `EXP` column of row `level + 1`): the catch-up counts the levels a bot gains while away (`flyff_bot::playerbots::gate`).
/// `i64::MAX` where the table ends.
pub fn exp_next(data: &GameData) -> Vec<i64> {
    (0..=MAX_LEVEL as usize)
        .map(|level| {
            data.exp
                .character
                .get(level + 1)
                .map_or(i64::MAX, |r| r.exp1)
        })
        .collect()
}

/// Where every online character is, for the playerbots' activity gating (`flyff_bot::playerbots::gate`): the game thread's
/// `ListOnline`, bots included (the host tells its own from the players by character id); lingering avatars (no socket) left out.
pub fn watch(
    ops: std::sync::Arc<crate::admin::ops::AdminOps>,
) -> flyff_bot::playerbots::gate::Watch {
    flyff_bot::playerbots::gate::Watch(std::sync::Arc::new(move || {
        let ops = std::sync::Arc::clone(&ops);
        Box::pin(async move {
            use flyff_bot::playerbots::gate::{Seen, Spot};
            use flyff_game::input::{AdminActor, AdminCmd, AdminOutput};
            match ops
                .game(AdminCmd::ListOnline { limit: None }, AdminActor::Console)
                .await
            {
                Ok(AdminOutput::Online(rows)) => rows
                    .iter()
                    .filter(|r| !r.lingering)
                    .map(|r| Seen {
                        character: r.character_id.0,
                        spot: Spot {
                            world: r.world,
                            x: r.pos[0],
                            z: r.pos[2],
                        },
                        y: r.pos[1],
                    })
                    .collect(),
                _ => Vec::new(),
            }
        })
    }))
}

/// The GMs' `/bot` desk and the Playerbots window (`flyff_bot::playerbots::desk`): registers its sender on `ops` (the server's GM
/// request task hands it the lines and the window's requests, `admin/gm_reload.rs`); `/bot` answers go back as `[System]` lines,
/// the window's as `BotListNtf`.
pub fn desk(ops: std::sync::Arc<crate::admin::ops::AdminOps>) -> flyff_bot::playerbots::desk::Desk {
    let tell_ops = std::sync::Arc::clone(&ops);
    let show_ops = std::sync::Arc::clone(&ops);
    let (tx, desk) = flyff_bot::playerbots::desk::channel(
        std::sync::Arc::new(move |gm, lines| {
            let ops = std::sync::Arc::clone(&tell_ops);
            Box::pin(async move {
                crate::admin::gm_reload::deliver(&ops, Some(flyff_common::CharacterId(gm)), &lines)
                    .await;
            })
        }),
        std::sync::Arc::new(move |who, ntf| {
            let ops = std::sync::Arc::clone(&show_ops);
            Box::pin(async move {
                crate::admin::gm_reload::show_bots(&ops, flyff_common::CharacterId(who), ntf).await;
            })
        }),
    );
    *ops.bot_desk.lock() = Some(tx);
    desk
}

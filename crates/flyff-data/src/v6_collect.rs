//! The 2006 catchers and collector shops, for data that has none (`gameplay.v6_collecting` on V15's data; the plan of
//! 2026-12-12, `Documents/Flyff/notes/v6-systems.md`, A5: "side by side" with V15's own collecting, the user's call).
//!
//! V15's data still has the four catchers (`MI_MINECATCHER` .. `MI_GURUCATCHER`, `RANK_MATERIAL`), the four 2006 collectors
//! (`II_GEN_TOO_COL_NOMAL` .. `_ULTRA`, same loading time and amount as 2006) and the supplements, under the same ids. What
//! it lost: the four spawn lines of `WdMadrigal.rgn` and the `AddVendorItem( 0, IK3_COLLECTER, -1, 15, 15, 100 )` of five
//! shops (V15 lists every shop slot by hand and leaves the tools out). So, when no world spawns a catcher, the 2006 lines
//! are added to Madrigal, and when no shop sells a 2006 collector, the five 2006 sellers get the four tools at the end of
//! their first tab. V15's motion list also lost "Collect Supplement" (`MOT_BASE_COLLECT`, the only way to start it; its icon
//! is still in V15's `Icon` folder): it comes back when missing. Data written for it (the v6 profile's) is left alone. The lines are the January 2006 data's own
//! (positions and areas; the game data files themselves stay out of the repository).

use crate::character::{MAX_VENDOR_INVENTORY, NpcTable, VendorStockEntry};
use crate::props::item::ItemProp;
use crate::props::motion::MotionProp;
use crate::types::IdTable;
use crate::worlds::RespawnDef;
use flyff_common::defs::attribute::RANK_MATERIAL;
use flyff_common::defs::item::{
    II_GEN_TOO_COL_NOMAL, II_GEN_TOO_COL_POWER, II_GEN_TOO_COL_ULTRA, II_GEN_TOO_COL_VTHREE,
};
use flyff_common::defs::neuz::{MOT_BASE_COLLECT, MTI_COLLECT};

/// The four 2006 collectors, cheapest first (the 2006 shops' order).
pub const TOOLS: [u32; 4] = [
    II_GEN_TOO_COL_NOMAL,
    II_GEN_TOO_COL_VTHREE,
    II_GEN_TOO_COL_POWER,
    II_GEN_TOO_COL_ULTRA,
];

/// The shops that sold them in 2006: Flaris, Saint Morning, Darkon (two), the Kebaras island.
pub const SELLERS: [&str; 5] = [
    "MaFl_Lui",
    "MaSa_Bill",
    "MaDa_Achaben",
    "MaDa_Tandy",
    "KePe_Yuna",
];

/// The world folder of the catchers.
pub const FOLDER: &str = "WdMadrigal";

/// The catcher lines of the January 2006 `WdMadrigal.rgn` (three of each, 2100 s): MineCatcher near Flaris' east, Erons
/// by Flaris, Krasec on the way to Saint Morning, Guru west of Flaris.
pub const CATCHER_RGN: &str = "\
respawn3 5 556 8927.587891 81.272072 4336.214355 3 2100 0 8779 4157 9204 4425 1 30 1 24 1 1 0
respawn3 5 557 6983.792480 103.569107 3683.044678 3 2100 0 6806 3594 7164 3831 1 30 1 24 1 1 0
respawn3 5 558 8570.502930 97.051056 3154.445557 3 2100 0 8354 3077 8702 3423 1 30 1 24 1 1 0
respawn3 5 559 5892.032227 96.159668 3881.995605 3 2100 0 5741 3643 6135 3994 1 30 1 24 1 1 0
";

/// What [`apply`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CollectReport {
    /// Catcher lines added.
    pub spawns: usize,
    /// Shops that got the tools.
    pub shops: usize,
    /// The motion "Collect Supplement" was added.
    pub motion: bool,
}

/// A line spawns a catcher.
fn is_catcher_line(r: &RespawnDef, class_of: &impl Fn(u32) -> Option<u32>) -> bool {
    const MOVER: u32 = 5;
    r.obj_type == MOVER && class_of(r.index) == Some(RANK_MATERIAL)
}

/// Adds `lines` to `respawns` when no line of `all` spawns a catcher; the number added.
pub fn add_spawns<'a>(
    all: impl IntoIterator<Item = &'a RespawnDef>,
    respawns: &mut Vec<RespawnDef>,
    lines: Vec<RespawnDef>,
    class_of: impl Fn(u32) -> Option<u32>,
) -> usize {
    if all.into_iter().any(|r| is_catcher_line(r, &class_of)) {
        return 0;
    }
    let lines: Vec<RespawnDef> = lines
        .into_iter()
        .filter(|r| is_catcher_line(r, &class_of))
        .collect();
    let n = lines.len();
    respawns.extend(lines);
    n
}

/// Puts the four tools at the end of the first tab of the 2006 sellers when no shop sells one; the shops changed.
pub fn add_tools(npcs: &mut NpcTable, items: &IdTable<ItemProp>) -> usize {
    let sold = |n: &crate::character::NpcDef| {
        n.vendor
            .tabs
            .iter()
            .any(|t| t.stock.iter().any(|s| TOOLS.contains(&s.item)))
    };
    if npcs.iter().any(sold) {
        return 0;
    }
    let stock: Vec<VendorStockEntry> = TOOLS
        .iter()
        .filter_map(|&id| {
            let p = items.get(id)?;
            Some(VendorStockEntry {
                item: id,
                count: p.pack_max as i16,
                hit_point: p.endurance,
            })
        })
        .collect();
    let mut n = 0;
    for key in SELLERS {
        let Some(npc) = npcs.by_key.get_mut(&key.to_ascii_lowercase()) else {
            continue;
        };
        let tab = &mut npc.vendor.tabs[0];
        if tab.stock.is_empty() || tab.stock.len() + stock.len() > MAX_VENDOR_INVENTORY {
            continue; // not a shop in this data, or no room
        }
        tab.stock.extend(stock.iter().copied());
        n += 1;
    }
    n
}

/// Adds the 2006 motion "Collect Supplement" when the data has no `MOT_BASE_COLLECT`.
pub fn add_motion(emotes: &mut IdTable<MotionProp>) -> bool {
    if emotes.contains(MOT_BASE_COLLECT) {
        return false;
    }
    let row = MotionProp {
        ver: 6,
        id: MOT_BASE_COLLECT,
        motion: MTI_COLLECT,
        icon: "mot_baseCollect.dds".to_owned(),
        play: 2, // loop, as in 2006
        name: "Collect Supplement".to_owned(),
        desc: "Collect Supplement".to_owned(),
    };
    emotes.insert(MOT_BASE_COLLECT, row).is_ok()
}

/// The load step: the spawns (parsed with the `.rgn` reader) and the shops.
#[cfg(feature = "load")]
pub fn apply(cx: &mut crate::load::ctx::LoadCtx<'_>) -> CollectReport {
    use crate::worlds::WorldRegistry;
    let sctx = cx.script_ctx();
    let file = cx.file_arc("v6_collect.rgn");
    let parsed = flyff_formats::parse_rgn(CATCHER_RGN, &file, &sctx, &mut cx.diags);
    let lines: Vec<RespawnDef> = parsed.respawns.into_iter().map(RespawnDef::from).collect();
    let gd = &mut cx.gd;
    let movers = &gd.movers;
    let class_of = |id: u32| movers.get(id).map(|m| m.class);
    let mut report = CollectReport::default();
    let key = WorldRegistry::folder_key(FOLDER);
    let all: Vec<RespawnDef> = gd
        .worlds
        .folders
        .values()
        .flat_map(|f| f.respawns.iter().cloned())
        .collect();
    if let Some(folder) = gd.worlds.folders.get_mut(&key) {
        report.spawns = add_spawns(&all, &mut folder.respawns, lines, class_of);
    }
    report.shops = add_tools(&mut gd.npcs, &gd.items);
    report.motion = add_motion(&mut gd.emotes);
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::NpcDef;

    fn line(index: u32) -> RespawnDef {
        RespawnDef {
            version: 3,
            obj_type: 5,
            index,
            pos: [0.0; 3],
            max_count: 3,
            time_s: 2100,
            max_attack_num: 0,
            rect: [0; 4],
            day: (1, 30),
            hour: (1, 24),
            item: (1, 1),
            ai_state: 0,
            angle: 0.0,
            patrol_index: u32::MAX,
            patrol_cycle: false,
            ctrl_kind: 0,
            ctrl: None,
        }
    }

    #[test]
    fn spawns_only_where_none_are() {
        let class_of = |id: u32| Some(if id == 556 { RANK_MATERIAL } else { 1 });
        let mut rs = vec![line(20)];
        let before = rs.clone();
        assert_eq!(add_spawns(&before, &mut rs, vec![line(556)], class_of), 1);
        assert_eq!(rs.len(), 2);
        let now = rs.clone();
        assert_eq!(add_spawns(&now, &mut rs, vec![line(556)], class_of), 0);
    }

    #[test]
    fn the_motion_comes_back_once() {
        let mut emotes = IdTable::new();
        assert!(add_motion(&mut emotes));
        assert!(
            emotes
                .get(MOT_BASE_COLLECT)
                .is_some_and(|m| m.motion == MTI_COLLECT)
        );
        assert!(!add_motion(&mut emotes));
    }

    #[test]
    fn the_tools_go_to_the_sellers_once() {
        let mut items = IdTable::new();
        for id in TOOLS {
            let _ = items.insert(
                id,
                ItemProp {
                    id,
                    pack_max: 1,
                    endurance: 100,
                    ..ItemProp::default()
                },
            );
        }
        let mut npcs = NpcTable::default();
        for key in ["MaFl_Lui", "MaFl_Other"] {
            let mut n = NpcDef::new(key, 0);
            n.vendor.tabs[0].stock.push(VendorStockEntry {
                item: 1,
                count: 1,
                hit_point: 0,
            });
            npcs.by_key.insert(key.to_ascii_lowercase(), n);
        }
        assert_eq!(add_tools(&mut npcs, &items), 1);
        let lui = npcs.get("mafl_lui").map(|n| n.vendor.tabs[0].stock.len());
        assert_eq!(lui, Some(5));
        assert_eq!(add_tools(&mut npcs, &items), 0);
    }
}

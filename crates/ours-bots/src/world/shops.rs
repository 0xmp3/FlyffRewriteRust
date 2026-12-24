//! Which shopkeeper sells what, and where they stand (#182).
//!
//! What they sell is in the loaded data. Where they stand is not: the server reads that from the worlds' `.dyo` files and hands
//! it over ([`Placed`]).

use super::path::Maps;
use crate::types::Place;
use flyff_common::WorldId;
use flyff_common::defs::neuz::MMI_TRADE;
use flyff_data::GameData;
use flyff_data::character::NpcDef;
use flyff_data::props::item::ItemProp;
use flyff_game::world::dyo::{gating_event, language_allows};
use flyff_rules::consts::NULL_ID;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Customers stand this far from the shopkeeper, metres: in two rows, the second one between the places of the first.
const ROWS_M: [f32; 2] = [3.0, 4.2];

/// One of the townspeople, as the world's file places them.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// Its key in `character.inc`, in any case.
    pub key: String,
    /// Where it stands.
    pub place: Place,
}

/// A shopkeeper who takes penya.
#[derive(Clone, Debug, PartialEq)]
pub struct Keeper {
    /// Its key, as [`crate::types::Npc::key`] has it.
    pub key: Arc<str>,
    /// Where it stands.
    pub place: Place,
    /// Places beside it where a customer can stand, at least one, on whole metres as a teleport is.
    pub spots: Vec<Place>,
    /// What it sells (`ItemProp` ids), ascending. The stock never runs out.
    pub stock: Vec<u32>,
}

impl Keeper {
    /// It sells `item`.
    pub fn sells(&self, item: u32) -> bool {
        self.stock.binary_search(&item).is_ok()
    }
}

/// All shopkeepers who take penya. Without any the bots stay out of town.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shops {
    keepers: Vec<Keeper>,
    /// Everything that is sold in a world, ascending.
    stock: BTreeMap<WorldId, Vec<u32>>,
}

impl Shops {
    /// Those of `placed` that keep a shop. Left out are Red Chip shops, and who is there only during an event or in another
    /// language's server.
    pub fn build(data: &GameData, maps: &Maps, placed: &[Placed]) -> Self {
        let keepers = placed.iter().filter_map(|p| {
            let def = data.npc(&p.key).filter(|d| keeps_shop(d))?;
            let stock: BTreeSet<u32> = def
                .vendor
                .tabs
                .iter()
                .flat_map(|t| &t.stock)
                .map(|e| e.item)
                .filter(|i| data.item(*i).and_then(price).is_some())
                .collect();
            (!stock.is_empty()).then(|| Keeper {
                key: def.key.as_str().into(),
                place: p.place,
                spots: spots(maps, p.place),
                stock: stock.into_iter().collect(),
            })
        });
        Self::of(keepers.collect())
    }

    /// These shopkeepers.
    pub fn of(keepers: Vec<Keeper>) -> Self {
        let mut stock: BTreeMap<WorldId, Vec<u32>> = BTreeMap::new();
        for k in &keepers {
            stock.entry(k.place.world).or_default().extend(&k.stock);
        }
        for s in stock.values_mut() {
            s.sort_unstable();
            s.dedup();
        }
        Self { keepers, stock }
    }

    /// The shopkeepers.
    pub fn list(&self) -> &[Keeper] {
        &self.keepers
    }

    /// Those in the world of `from` and how far away, metres, the nearest first. The index names a shopkeeper for as long
    /// as the server runs.
    pub fn near(&self, from: Place) -> Vec<(usize, f32)> {
        let all = self.keepers.iter().enumerate();
        let mut near: Vec<_> = all
            .filter_map(|(i, k)| Some((i, k.place.distance(from)?)))
            .collect();
        near.sort_by(|a, b| a.1.total_cmp(&b.1));
        near
    }

    /// Everything that is sold in the world of `at`, ascending.
    pub fn stock(&self, at: Place) -> &[u32] {
        self.stock.get(&at.world).map_or(&[], Vec::as_slice)
    }
}

fn keeps_shop(def: &NpcDef) -> bool {
    def.is_vendor()
        && def.vendor.vendor_type != 1
        && def.has_menu(MMI_TRADE)
        && gating_event(&def.key).is_none()
        && language_allows(def)
}

/// What a shop asks for one, before a tax and at normal rates. `None`: it has no price.
pub fn price(p: &ItemProp) -> Option<u32> {
    (p.cost != NULL_ID && p.cost > 0).then_some(p.cost)
}

/// Where a customer can stand around `at`.
fn spots(maps: &Maps, at: Place) -> Vec<Place> {
    let mut all: Vec<Place> = Vec::new();
    for (row, far) in ROWS_M.into_iter().enumerate() {
        for i in 0..8u8 {
            let turn = f32::from(i) + row as f32 * 0.5;
            let (sin, cos) = (turn * std::f32::consts::FRAC_PI_4).sin_cos();
            let p = Place {
                x: (at.x + cos * far).round(),
                z: (at.z + sin * far).round(),
                ..at
            };
            // (rounded, two may be the same)
            if !all.contains(&p) {
                all.push(p);
            }
        }
    }
    let open = |p: &Place| maps.is_open(*p);
    let free: Vec<Place> = all.iter().copied().filter(open).collect();
    // behind a counter, or where the map knows no better: the server puts a player on firm ground by itself
    if free.is_empty() { all } else { free }
}

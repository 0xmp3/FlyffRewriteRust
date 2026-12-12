//! `DataOptions`: the configuration values that change loading (Plan/14 §5.5).
//!
//! The `[features]`/`[gameplay]` keys are the canonical names of Plan/03 §4.2-§4.5; `[data]` and
//! `[paths]` are proposed to doc 10. Defaults reproduce this repack. The data formats themselves (the
//! propJob BOW column `__BOWDMG_PROPJOB`, the `Setitem` 4th column `__BETTER_ARMOR_BONUS`) are **not**
//! switchable: the files contain those columns.

use flyff_common::config::RulesConfig;

/// Config values that change what `load_all` produces.
#[derive(Clone, Debug, PartialEq)]
pub struct DataOptions {
    /// `gameplay.max_pack_item` = 9999 (`__MAX_PACK_ITEM`; init-only, 03 §4.5): every prop with
    /// `pack_max > 1` is forced to this stack size.
    pub max_pack_item: u32,
    /// `gameplay.game_version` before 15 (the v6 profile): every prop keeps the stack size of the data, capped at
    /// [`Self::max_pack_item`] (the repack's `__MAX_PACK_ITEM` forces one size).
    pub data_pack_sizes: bool,
    /// `gameplay.all_cs_price` = 25,000,000 (`__ALL_CS_PRICE`): `cost` of `IK3_HAT/CLOTH/GLOVE/SHOES`.
    pub cs_item_price: u32,
    /// `gameplay.all_pet_price` = 25,000,000 (`__ALL_PET_PRICE`): `cost` of `IK3_PET`.
    pub pet_item_price: u32,
    /// `gameplay.guild_rate` = 200 (`__GUILD_RATE`): divisor of every guild-level PXP requirement.
    pub guild_exp_divisor: u32,
    /// `gameplay.couple_rate` = 200 (`__COUPLE_RATE`): divisor of every couple-level EXP requirement.
    pub couple_exp_divisor: i32,
    /// `features.improved_pets` = true gives 2.80, false 1.0 (`__IMPROVED_PETS`): factor of the
    /// `speed` of `AII_PET`/`AII_EGG` movers.
    pub pet_speed_factor: f32,
    /// `gameplay.v5_cast_times` = false: the cast times of skill rows older than v9 are kept as they are, not divided by 4.
    pub full_cast_times: bool,
    /// `features.addshopitem` = true (`__ADDSHOPITEM`): `AddShopItem(slot, item, price)` is honoured.
    pub add_shop_item: bool,
    /// The v6 dice (`gameplay.v6_dice`, or a version before 8; `flyff_rules::v6::V6Systems::dice`, a test there keeps
    /// both equal): a monster table without Power Dice gets the 2006 dice and element cards ([`crate::v6_drops`]).
    pub v6_dice_drops: bool,
    /// The v6 durability (`gameplay.v6_durability`, or a version before 7; `flyff_rules::v6::V6Systems::durability`, a test
    /// there keeps both equal): data whose wear columns are flat (V15's) gets the 2006 wear values and the smiths' repair
    /// menu ([`crate::v6_wear`]).
    pub v6_durability: bool,
    /// The v6 collecting (`gameplay.v6_collecting`, or a version before 7; `V6Systems::collecting`): data without catcher
    /// spawns or collector shops gets the 2006 ones ([`crate::v6_collect`]).
    pub v6_collecting: bool,
    /// `[data] cp1252_lossy` = false (14 §2.6, ledger PL-132): leftover Korean text in UTF-16 files
    /// becomes `?` as it did on the original server.
    pub cp1252_lossy: bool,
    /// `[data] strict` = false (14 §8): every Error diagnostic fails the start-up.
    pub strict: bool,
    /// `true` for serve / prepare / check; `false` for unit tests (skips P7 and its required files).
    pub load_client_data: bool,
}

impl Default for DataOptions {
    fn default() -> Self {
        Self {
            max_pack_item: 9_999,
            data_pack_sizes: false,
            cs_item_price: 25_000_000,
            pet_item_price: 25_000_000,
            guild_exp_divisor: 200,
            couple_exp_divisor: 200,
            pet_speed_factor: 2.80,
            full_cast_times: false,
            add_shop_item: true,
            v6_dice_drops: false,
            v6_durability: false,
            v6_collecting: false,
            cp1252_lossy: false,
            strict: false,
            load_client_data: true,
        }
    }
}

impl DataOptions {
    /// Options for unit tests: the defaults without client data.
    pub fn for_tests() -> Self {
        Self {
            load_client_data: false,
            ..Self::default()
        }
    }

    /// FNV-1a (128 bit) of every option, mixed into `GameData.meta.fingerprint`: the cached client bundles are built
    /// again when a value that changes the loaded data (stack sizes, prices) changes.
    pub fn fingerprint(&self) -> u128 {
        const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
        const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
        format!("{self:?}")
            .bytes()
            .fold(OFFSET, |h, b| (h ^ u128::from(b)).wrapping_mul(PRIME))
    }

    /// The loading-relevant values of a [`RulesConfig`]; `[data]` values stay at their defaults.
    pub fn from_rules(rules: &RulesConfig) -> Self {
        Self {
            max_pack_item: rules.gameplay.max_pack_item,
            data_pack_sizes: rules.gameplay.game_version < 15,
            cs_item_price: rules.gameplay.all_cs_price,
            pet_item_price: rules.gameplay.all_pet_price,
            guild_exp_divisor: rules.gameplay.guild_rate,
            couple_exp_divisor: i32::try_from(rules.gameplay.couple_rate).unwrap_or(i32::MAX),
            pet_speed_factor: if rules.features.improved_pets {
                2.80
            } else {
                1.0
            },
            full_cast_times: rules.gameplay.v5_cast_times,
            add_shop_item: rules.features.addshopitem,
            v6_dice_drops: rules.gameplay.v6_dice || rules.gameplay.game_version < 8,
            v6_durability: rules.gameplay.v6_durability || rules.gameplay.game_version < 7,
            v6_collecting: rules.gameplay.v6_collecting || rules.gameplay.game_version < 7,
            ..Self::default()
        }
    }
}

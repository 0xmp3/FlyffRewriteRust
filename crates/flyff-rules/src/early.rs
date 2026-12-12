//! The small rules of the versions before 8 and 9 (`gameplay.game_version`: the v6 profile), ported from the
//! `#if __VER < 8` / `#if __VER < 9` branches of the V15 source. Pure and shared by the server and the browser.
//! The power dice and the dice piercing are in [`crate::item::dice`].
//!
//! - **Death penalty** (`GetDieDecExp`, src:_Common/Mover.cpp:7111-7118, before v8): hard-coded by level instead of
//!   `DiePenalty.inc` ([`die_dec_exp`]). A loss (level 11 and above, no blessing) also empties PXP before v7
//!   ([`crate::skill_exp`]); levels 6-10 lose nothing, so their PXP clear flag never acts.
//! - **Revival HP** (before `__S_9_ADD`): the lodestar revival restores the penalty's rate (0.8 at level 1 down to
//!   0.3), the resurrection scroll its own table, which stops at level 15 and leaves 0.1 above
//!   ([`scroll_revival_rate`], src:WORLDSERVER/DPSrvr.cpp:994-1003); v9 made both 0.2.
//! - **After death** (`IsAfterDeath`, before v8): EXP x1.5 until the lost EXP is back (`AddExperienceSolo`, the
//!   party shares); before v9 the critical chance also gains `CRITICAL_AFTER_DEATH` (22).
//! - **Low HP** (`CRITICAL_BERSERK_HP`, before `__S_9_ADD`): below 30 % HP the critical chance gains up to 22
//!   ([`critical_bonus`], src:_Common/MoverAttack.cpp:635-646) and kill EXP up to 20 % ([`exp_bonus_solo`],
//!   [`exp_bonus_member`], src:_Common/Mover.cpp:6176-6196, 6343-6430).
//! - **Fly-by** (before `__FLYBYATTACK0608`): 30 % of critical hits knock the victim up, players too.
//! - **Player shops** (before `__S8_VENDOR_REVISION`, v8): 30 slots, the price at most 1000 x the NPC price
//!   ([`vendor_price_allowed`]), a buyer short of money buys what he can pay for ([`vendor_affordable`]); the
//!   "no shop within 3 m of an NPC" rule came with v9 (`__JEFF_9`).
//! - **Attack mode** (before `__RECOVERY10`): a 5 s window instead of 10, opened by attacking only (a hit does not
//!   put the victim in it), and the natural HP/MP/FP regeneration without the 10 % cut.
//! - **Monster speed** (before `__AI_0509`, v9): a monster moves at its full `fSpeed` ([`halves_monster_speed`];
//!   v9 halved it at creation, src:_Common/CreateObj.cpp:645-652, and made up for it with the speed factors 2.0 when
//!   chasing and 2.66 when returning home, src:_AIInterface/AIMonster.cpp:163, 295). No speed factor exists before
//!   v9 (`GetSpeed` has no `m_fSpeedFactor`, src:_Common/MoverParam.cpp:3262), so a chase or a way home runs at the
//!   same full speed as a stroll. The walk animation follows the speed only from v9 (`fFrame`, `Mover.cpp:3827`);
//!   the v6 converter writes that column as 0 (no factor).

/// The first version of the eighth update ("8차"): `__S8_PK`, the table death penalty, no after-death EXP.
pub const V8: u32 = 8;
/// The first version of the ninth update: `__S_9_ADD`, `__RECOVERY10`, `__FLYBYATTACK0608`.
pub const V9: u32 = 9;

/// The first version of the tenth update: `REMVOE_ATTRIBUTE` (element removal for penya).
pub const V10: u32 = 10;
/// The first version of the eleventh update: `PIERCINGREMOVE` (socket card removal for penya).
pub const V11: u32 = 11;
/// The first version of the twelfth update: the lord.
pub const V12: u32 = 12;
/// The first version of the fourteenth update: `SMELT_SAFETY` (the safe-upgrade window).
pub const V14: u32 = 14;

/// The upgrade packets of later versions exist from their version on (V15 `WorldServer/DPSrvr.cpp:275-291`: `SMELT_SAFETY` from
/// 14, `REMVOE_ATTRIBUTE` from 10, `CHANGE_ATTRIBUTE` from 13, `PIERCINGREMOVE` from 11; v5 has none of them). Before that the
/// server does not dispatch them, so a raw client gets nothing, not the later rule.
pub fn has_packet_since(game_version: u32, first: u32) -> bool {
    game_version >= first
}

/// The first version of the fifteenth update: `__IMPROVE_QUEST_INTERFACE`.
pub const V15: u32 = 15;

/// The quest conversation before `__IMPROVE_QUEST_INTERFACE` (v15): running quests first, offers as plain keys, no quest lists.
pub fn old_quest_dialogs(game_version: u32) -> bool {
    game_version < V15
}

/// The first version of the thirteenth update: `__EXT_ENCHANT`.
pub const V13: u32 = 13;

/// The element combat before `__EXT_ENCHANT` (v13): [`crate::combat::early_damage_property_factor`] and the element damage of skills.
pub fn before_v13(game_version: u32) -> bool {
    game_version < V13
}

/// The lord exists (elections, lord events, lord skills), from v12.
pub fn has_lord(game_version: u32) -> bool {
    game_version >= V12
}

/// Monster summons before `__NEW_SUMMON_RULE` (v12): a try every 20 s, only when all summons are dead, and then the whole group at once.
pub fn summons_in_groups(game_version: u32) -> bool {
    game_version < V12
}

/// The rules switched off by v8 apply.
pub fn before_v8(game_version: u32) -> bool {
    game_version < V8
}

/// A death that costs EXP leaves an EXP box (until v9, `CreateExpBox`'s commented-out `__S_9_ADD`).
pub fn has_exp_box(game_version: u32) -> bool {
    before_v9(game_version)
}

/// v5 `__S050504_QUESTITEM` (`DPSrvr.cpp` `OnGetItemBank`, `OnBankToBank`): a quest item in a bank compartment leaves it only into the bag of
/// the character it belongs to. V15 dropped both checks; nothing dates that, so the versions before 7 keep them.
pub fn bank_holds_quest_items(game_version: u32) -> bool {
    game_version < crate::skill_exp::V7
}

/// The rules switched off by v9 apply.
pub fn before_v9(game_version: u32) -> bool {
    game_version < V9
}

/// `CreateObj` halves the speed of an `AII_MONSTER` mover (v9 `__AI_0509`); with the v6 monster AI (`v6_monster_ai`:
/// `gameplay.v6_monster_ai`, or before v9; [`crate::v6::V6Systems::monster_ai`]) it keeps its `fSpeed`.
pub fn halves_monster_speed(v6_monster_ai: bool) -> bool {
    !v6_monster_ai
}

/// The AI's chase speed factor (`SetSpeedFactor(2.0)` in `MoveToDst(id)`, v9); 1.0 (none) with the v6 monster AI.
pub fn chase_speed_factor(v6_monster_ai: bool) -> f32 {
    if v6_monster_ai { 1.0 } else { 2.0 }
}

/// `CRITICAL_BERSERK_HP`: below this HP percent the low-HP bonuses start.
pub const CRITICAL_BERSERK_HP: i32 = 30;
/// `CRITICAL_BERSERK_PROB`: the critical bonus at 0 % HP.
pub const CRITICAL_BERSERK_PROB: i32 = 22;
/// `CRITICAL_AFTER_DEATH`: the critical bonus while after death.
pub const CRITICAL_AFTER_DEATH: i32 = 22;
/// The fly-by chance of a critical hit before v9, in percent (`xRandom(100) < 30`).
pub const FLY_BY_PERCENT: u32 = 30;
/// `SEC1 * 5`: the attack-mode window before `__RECOVERY10`, in ticks.
pub const ATTACK_MODE_TICKS: i32 = 75;
/// `MAX_VENDITEM`: the shop slots a registration may use before `__S8_VENDOR_REVISION` (20 from v8).
pub const VENDOR_SLOTS: usize = 30;

/// The pre-v8 price cap of a player shop: `(DWORD)nCost > dwCost * 1000` refuses (in `DWORD` arithmetic).
pub fn vendor_price_allowed(price: i32, item_cost: u32) -> bool {
    (price as u32) <= item_cost.wrapping_mul(1000)
}

/// The pre-v8 purchase of a buyer short of money: as many as `gold` pays for (`gold / price`), 0 = refused.
pub fn vendor_affordable(num: u16, price: i32, gold: i64) -> u16 {
    if price <= 0 || gold >= i64::from(price) * i64::from(num) {
        return num;
    }
    u16::try_from(gold.max(0) / i64::from(price))
        .unwrap_or(num)
        .min(num)
}

/// The pre-v8 `GetDieDecExp(level)`: `(revival HP rate, EXP loss fraction, PXP clear)`. Level 1 revives with 80 %,
/// 2 with 60 %, up to 5 with 50 %, up to 10 with 40 %, then 30 %; the loss is 2 % of the next level's EXP for
/// 11-15 and 3 % above; the PXP is cleared from level 6. (The level-down flag of level 16+ is forced off by
/// `SubDieDecExp` in every version, so it is not returned.)
pub fn die_dec_exp(level: i32) -> (f32, f32, bool) {
    match level {
        i32::MIN..=1 => (0.8, 0.0, false),
        2 => (0.6, 0.0, false),
        3..=5 => (0.5, 0.0, false),
        6..=10 => (0.4, 0.0, true),
        11..=15 => (0.3, 0.02, true),
        _ => (0.3, 0.03, true),
    }
}

/// The resurrection scroll's HP rate before `__S_9_ADD` (`OnRevival`): the same steps as [`die_dec_exp`] up to level
/// 15, and the default 0.1 above (the original's chain has no last `else`).
pub fn scroll_revival_rate(level: i32) -> f32 {
    if level > 15 {
        0.1
    } else {
        die_dec_exp(level).0
    }
}

/// The pre-v9 additions to a player's critical chance (`GetCriticalProb`): `after_death` adds 22; below 30 % HP
/// `22 - hp% * 22 / 30` (integer division) is added.
pub fn critical_bonus(after_death: bool, hp_percent: i32) -> i32 {
    let mut p = 0;
    if after_death {
        p += CRITICAL_AFTER_DEATH;
    }
    if hp_percent < CRITICAL_BERSERK_HP {
        p += CRITICAL_BERSERK_PROB - hp_percent * CRITICAL_BERSERK_PROB / CRITICAL_BERSERK_HP;
    }
    p
}

/// The solo kill EXP of the early versions before the level-gap factor (`AddExperienceSolo`, `EXPFLOAT`):
/// `after_death` (before v8) x1.5, then (`low_hp`, before v9) at 10 % HP or less x1.2, below 30 %
/// `+ exp * 0.2 - exp * 0.2 * hp% / 30`.
pub fn exp_bonus_solo(exp: f64, after_death: bool, low_hp: bool, hp_percent: i32) -> f64 {
    let mut e = exp;
    if after_death {
        e *= 1.5;
    }
    if low_hp && hp_percent < CRITICAL_BERSERK_HP {
        if hp_percent <= 10 {
            e *= f64::from(1.2_f32);
        } else {
            let fifth = e * f64::from(0.2_f32);
            e += fifth - fifth * f64::from(hp_percent) / f64::from(CRITICAL_BERSERK_HP);
        }
    }
    e
}

/// The same for a party member's share (`EXPINTEGER nMemberExp`): `nMemberExp *= (EXPFLOAT)1.5f` in `double`,
/// `nMemberExp *= 1.2f` and `nMemberExp += (nMemberExp * .2f) - ...` in `float`, each truncated back to the
/// integer.
pub fn exp_bonus_member(exp: i64, after_death: bool, low_hp: bool, hp_percent: i32) -> i64 {
    let mut e = exp;
    if after_death {
        e = (e as f64 * 1.5) as i64;
    }
    if low_hp && hp_percent < CRITICAL_BERSERK_HP {
        if hp_percent <= 10 {
            e = (e as f32 * 1.2_f32) as i64;
        } else {
            let fifth = e as f32 * 0.2_f32;
            let add = fifth - fifth * hp_percent as f32 / CRITICAL_BERSERK_HP as f32;
            e = (e as f32 + add) as i64;
        }
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gates() {
        assert!(before_v8(6) && before_v8(7) && !before_v8(8));
        assert!(before_v9(8) && !before_v9(9) && !before_v9(15));
    }

    #[test]
    fn monster_speed_model() {
        assert!(!halves_monster_speed(true) && halves_monster_speed(false));
        assert_eq!(chase_speed_factor(true), 1.0);
        assert_eq!(chase_speed_factor(false), 2.0);
    }

    #[test]
    fn death_penalty_by_level() {
        assert_eq!(die_dec_exp(1), (0.8, 0.0, false));
        assert_eq!(die_dec_exp(2), (0.6, 0.0, false));
        assert_eq!(die_dec_exp(5), (0.5, 0.0, false));
        assert_eq!(die_dec_exp(6), (0.4, 0.0, true));
        assert_eq!(die_dec_exp(10), (0.4, 0.0, true));
        assert_eq!(die_dec_exp(11), (0.3, 0.02, true));
        assert_eq!(die_dec_exp(15), (0.3, 0.02, true));
        assert_eq!(die_dec_exp(16), (0.3, 0.03, true));
        assert_eq!(die_dec_exp(120), (0.3, 0.03, true));
        assert_eq!(scroll_revival_rate(15), 0.3);
        assert_eq!(scroll_revival_rate(16), 0.1);
        assert_eq!(scroll_revival_rate(1), 0.8);
    }

    #[test]
    fn critical() {
        assert_eq!(critical_bonus(false, 100), 0);
        assert_eq!(critical_bonus(false, 30), 0);
        assert_eq!(critical_bonus(false, 29), 22 - 29 * 22 / 30);
        assert_eq!(critical_bonus(false, 15), 11);
        assert_eq!(critical_bonus(false, 0), 22);
        assert_eq!(critical_bonus(true, 100), 22);
        assert_eq!(critical_bonus(true, 0), 44);
    }

    #[test]
    fn vendors() {
        assert!(vendor_price_allowed(1000, 1));
        assert!(!vendor_price_allowed(1001, 1));
        assert!(!vendor_price_allowed(1, 0));
        assert_eq!(vendor_affordable(10, 100, 5_000), 10);
        assert_eq!(vendor_affordable(10, 100, 450), 4);
        assert_eq!(vendor_affordable(10, 100, 99), 0);
        assert_eq!(vendor_affordable(10, 0, 0), 10);
    }

    #[test]
    fn exp_bonuses() {
        assert_eq!(exp_bonus_solo(1000.0, false, true, 50), 1000.0);
        assert_eq!(exp_bonus_solo(1000.0, true, false, 5), 1500.0);
        assert!((exp_bonus_solo(1000.0, false, true, 10) - 1200.0).abs() < 0.01);
        // 15 %: + 200 - 200 * 15 / 30 = +100
        assert!((exp_bonus_solo(1000.0, false, true, 15) - 1100.0).abs() < 0.01);
        assert!((exp_bonus_solo(1000.0, true, true, 15) - 1650.0).abs() < 0.01);
        assert_eq!(exp_bonus_member(1000, true, false, 100), 1500);
        assert_eq!(exp_bonus_member(1000, false, true, 10), 1200);
        assert_eq!(exp_bonus_member(1000, false, true, 15), 1100);
        assert_eq!(exp_bonus_member(1000, false, true, 30), 1000);
    }
}

//! What the bot does with its hands (Plan/60 §11.1 `actions/`, §11.4; WP-TEST-13): the primitives the fight, loot and
//! inventory scenarios are built from. Every action is an operation on `&mut Bot` that sends the same client messages the
//! browser sends and pumps the bot until the effect shows (or a time limit passes); none of them reads the server.
//!
//! | file | actions |
//! |---|---|
//! | [`combat`] | `target`, `attack_until_dead`, `wait_level`, `revive`, the monster census of the view |
//! | [`loot`] | `pick_up_nearby` |
//! | [`inventory`] | `equip`, `unequip`, `move_item`, `drop_item`, `remove_item`, `use_item` |
//! | [`npc`] | `npc_open`, `dialog_key`, `dialog_answer`, `npc_close`, `npcs_in_view`, `walk_to_npc` (WP-TEST-19) |
//! | [`shop`] | `shop_open`, `shop_buy`, `shop_sell`, `shop_close` with a `ShopReceipt` of penya and item counts (WP-TEST-19) |
//! | [`buff`] | `npc_buff`, `wait_buff_removed` (WP-TEST-19) |
//! | [`ctrl`] | `ctrls_in_view`, `ctrl_open` (WP-TEST-19) |
//! | [`trade`] | `trade_request`, `trade_accept`, `trade_put`, `trade_put_gold`, `trade_ok`, `trade_confirm`, `trade_cancel` and the two-bot `trade_with` (WP-TEST-19) |
//! | [`bank`] | `bank_open`, `bank_confirm`, `bank_change_pin`, `bank_put_item`, `bank_get_item`, `bank_put_gold`, `bank_get_gold`, `bank_close` with a `BankReceipt` (WP-TEST-19) |
//! | [`mail`] | `mail_send`, `mail_open_box`, `mail_take_item`, `mail_take_gold`, `mail_read`, `mail_delete` (WP-TEST-19) |
//! | [`vendor`] | `vendor_register`, `vendor_open`, `vendor_open_shop`, `vendor_close`, `vendor_visit`, `vendor_buy`, `vendor_leave` (WP-TEST-19) |
//! | [`upgrade`] | `upgrade_refine`, `upgrade_to`: the safe smelt (WP-TEST-19) |
//! | [`pet`] | `pet_summon`, `pet_release` (WP-TEST-19) |
//! | [`job`] | `fast_job_change`, `gm_level`, `gm_reset_skills` (WP-TEST-22) |
//! | [`skill`] | `learn_skills`, `learn_table`, `use_skill` (WP-TEST-22) |
//! | [`party`] | `party_invite`, `party_accept`, `party_decline`, `party_leave`, `party_remove` (WP-TEST-22) |
//! | [`duel`] | `duel_request`, `duel_accept`, `duel_decline`, `wait_duel_state` (WP-TEST-22) |
//! | [`fly`] | `take_off`, `fly_to`, `fly_route`, `land`, `hover` (WP-TEST-22) |
//! | [`chat`] | `request` / `settle` / `Receipt`, `say_line`, `party_say`, `guild_say`, `shout_line`, `whisper_to` (task tests-m6) |
//! | [`guild`], [`guildbank`] | the guild requests and the bank window with a `GuildBankReceipt` (task tests-m6) |
//! | [`war`], [`siege`] | the war tab and the siege windows' requests (task tests-m6) |
//! | [`messenger`], [`relation`] | friends, notes, summons; couple, campus, honor, cheering (task tests-m6) |

pub mod bank;
pub mod buff;
pub mod chat;
pub mod combat;
pub mod ctrl;
pub mod duel;
pub mod fly;
pub mod guild;
pub mod guildbank;
pub mod inventory;
pub mod job;
pub mod loot;
pub mod mail;
pub mod messenger;
pub mod npc;
pub mod party;
pub mod pet;
pub mod relation;
pub mod shop;
pub mod siege;
pub mod skill;
pub mod trade;
pub mod upgrade;
pub mod vendor;
pub mod war;
// ---- the M7 actions (task tests-m7)
pub mod event;
pub mod instance;
pub mod lord;
pub mod quiz;
pub mod secretroom;

pub use bank::BankReceipt;
pub use buff::{BuffReport, Expiry};
pub use combat::{
    AttackKind, AttackOpts, AttackOutcome, MonsterView, ReviveKind, ReviveReport, monsters_in_view,
};
pub use ctrl::{CtrlOpenReport, CtrlView};
pub use fly::FlightLeg;
pub use job::{JobReport, ResetReport};
pub use loot::{LootReport, Pick};
pub use mail::{SendReceipt, TakeReceipt};
pub use npc::{DialogReply, NpcView};
pub use party::{InviteReport, PlayerView};
pub use shop::{ShopReceipt, TradeKind};
pub use skill::{KillReport, LearnReport, UseReport};
pub use trade::{Holdings, Offer, TradeOutcome, TradeReport, trade_with};
pub use upgrade::{RefineReport, RefineRun};
pub use vendor::{BuyReceipt, Good};

//! Guilds and the guild house (test coverage plan, item 13; item 26 merged in): creation at Helena, invites,
//! authority, ranks, leaving and kicks with the rejoin cooldown, contributions and guild levels, the guild bank, and
//! the small guild house (buy, enter, furniture and its stats, upkeep, the comeback scroll, expiry). Every
//! expectation is written from retail V15's C++ (VS19 `Source`, quoted below) and from Resource files this test reads
//! itself (`WorldDialog.txt`, `expTable.inc`, `propItem.txt`), never from upstream's port (`flyff-game/src/social/
//! guild/*`, `event/guild_house/*`); upstream's admin `GuildDetail` is read as the SUBJECT.
//!
//! Retail:
//! - **Creation** (`WORLDDIALOG/NpcScript.cpp` `masa_helena_1` / `_865`): `IsSetQuest( QUEST_CREGUILD ) &&
//!   GetQuestState( QUEST_CREGUILD ) == QS_END && GetPlayerGold() >= 3000000`, else `Say( 755 )`; then `IsPartyMaster()
//!   == 1 && GetPartyNum() >= 3 && IsPartyGuild() == 0`, else `Say( 863 )`; then `RemoveGold( 3000000 );
//!   CreateGuild(); Say( 752 )`. `CDPCoreSrvr::OnCreateGuild` (`CORESERVER/DPCoreSrvr.cpp:1345`): no name yet
//!   (`SendCreateGuild( info, nSize, "" )`), the leader `GUD_MASTER` with `m_adwPower[ GUD_MASTER ] = 0x000000FF`,
//!   every other party member `GUD_ROOKIE` (other ranks' powers 0, `CGuild::CGuild` `ZeroMemory( m_adwPower )`).
//! - **Invites** (`CDPSrvr::InviteCompany`, `WORLDSERVER/DPSrvr.cpp:9801`): `!pGuild->IsCmdCap( pMember->m_nMemberLv,
//!   PF_INVITATION )` -> `TID_GAME_GUILDINVAITNOTWARR`; else the target gets the invite and the inviter
//!   `TID_GAME_COMACCEPTKINGPIN`. Accepting (`CDPCacheSrvr::OnAddGuildMember`, `CORESERVER/DPCacheSrvr.cpp:1245`):
//!   `tCurrent < pPlayer->m_tGuildMember` -> `TID_GAME_GUILDNOTINCLUDE` to both; else a `GUD_ROOKIE`.
//! - **`IsPartyGuild`** (`_Common/ScriptLib.cpp:738`): 1 for a party member in a guild, 2 for one whose `m_tGuildMember`
//!   is still ahead, 1 for one who is offline; Helena creates only at 0, so a party without such a member is served.
//! - **Authority** (`OnGuildAuthority`, `:1527`): the master writes `m_adwPower[5]`.
//! - **Powers** (`CGuild::IsCmdCap`, `_Common/guild.h:330`: `m_adwPower[ nMemberLv ] & dwPower`): `PF_MEMBERLEVEL`
//!   for ranks, `PF_LEVEL` for classes (`OnGuildClass`, `DPCacheSrvr.cpp:1640`), both else
//!   `TID_GAME_GUILDAPPNOTWARRANT`; `PF_INVITATION`; `PF_PENYA` and `PF_ITEM` at the bank (`IsGetPenya` / `IsGetItem`,
//!   else silent). Each bit opens its own action only, for the rank that holds it.
//! - **Ranks** (`OnGuildMemberLv`, `:1441`): `pMember1->m_nMemberLv >= nMemberLv` -> `TID_GAME_GUILDWARRANTREGOVER`;
//!   `!IsCmdCap( pMember1->m_nMemberLv, PF_MEMBERLEVEL )` -> `TID_GAME_GUILDAPPNOTWARRANT`; else the rank is set.
//! - **Leaving / kicks** (`OnRemoveGuildMember`, `:1357`): another member's id by a non-master ->
//!   `TID_GAME_COMLEAVENOKINGPIN`; the master's own id -> `TID_GAME_COMLEAVEKINGPIN`; else removed, and the removed
//!   player's `m_tGuildMember = now + CTimeSpan( 2, 0, 0, 0 )` (two days before any guild takes him).
//! - **A new master** (`OnChgMaster`, `:1719`): `!pPlayer2` (offline) or himself -> nothing; one of the two not in the
//!   guild -> `TID_GAME_COMLEAVENOCOM`; only the master's request counts (silent otherwise). The old master becomes
//!   `GUD_ROOKIE`, the new one `GUD_MASTER`, both `m_nClass = 0`; every online member is told (`SendChgMaster`).
//!   Not reproduced: with `TID_GAME_COMLEAVENOCOM` retail also sets the asker's own `m_idGuild` to 0 (`:1741`), so after
//!   naming an online outsider a master's next request finds no guild either. Here he keeps his guild; the test asks for
//!   the outsider last, so nothing after it rests on the difference.
//! - **Dissolving** (`OnDestroyGuild`, `:1185`): no guild -> `TID_GAME_COMNOHAVECOM`, not the master ->
//!   `TID_GAME_COMDELNOTKINGPIN`; else the guild is removed and every member waits two days. The online ones are set
//!   there (`:1229`), the offline ones by the database: `Database/1. Database.sql`, procedure `GUILD_STR`, `D1` sets
//!   `m_tGuildMember` to now + 2 days for every row of `GUILD_MEMBER_TBL` (`D2` for one removed member). Everybody
//!   online hears it (`g_UserMng.AddDestroyGuild`, `DPCoreClient.cpp:1755`).
//! - **Contributions** (`CDPSrvr::OnGuildContribution`, `DPSrvr.cpp:1808`): `nGold > 0`: more than held ->
//!   `TID_GAME_GUILDNOTENGGOLD`; else every usable `IK3_GEM` stack in the bag goes, worth `(dwItemLV + 1) / 2 *
//!   m_nItemNum` points. `CGuild::AddContribution` (`_Common/guild.cpp:582`): when the pool reaches BOTH the next
//!   level's points and penya (`expTable.inc` `expCompanyTest`), both are taken off and the level rises (an `if`:
//!   one level per contribution, whichever of the two pools it fed). Every online member of a NAMED guild hears the
//!   numbers after it (`OnGuildContributionACK`, `DPCoreClient.cpp:2260`; the core sends nothing for a guild without a
//!   name, `DPCoreSrvr.cpp:1925`). VS19 has no `__GUILD_RATE` (VS22's `ServerCommon.h:162` adds a divisor 200):
//!   upstream's `gameplay.guild_rate` defaults to 1 since 2026-12-18 (B104; it was VS22's 200): the test runs the
//!   default.
//! - **No contribution for a kill**: `CDPSrvr::OnGuildContribution` is the only source of points (through
//!   `CDPCoreClient::SendGuildStat` / `Contribute`, `DPCoreClient.cpp:2589-2658`); VS22's `ServerCommon.h:160` adds
//!   25 a kill. Upstream's `gameplay.guild_kill_contri` defaults to 0 since #91; 25 still works for a VS22 home.
//! - **The guild bank** (`OnPutItemGuildBank` / `OnGetItemGuildBank`, `DPSrvr.cpp:3528` / `:3617`): only near an
//!   `MMI_GUILDBANKING` NPC (or inside the guild house), silent otherwise; items in (mode 1); out by a rank with
//!   `PF_ITEM`; penya out (mode 0) by a rank with `PF_PENYA`, at most the pool, and the taker's `m_nGiveGold` drops by
//!   it (`DecrementMemberContribution`).
//! - **The guild house** (`_Common/GuildHouse.cpp`, `__VER >= 15`; `__GUILD_HOUSE_MIDDLE` is defined only for the
//!   test servers in `WORLDSERVER/VersionCommon.h`, so retail V15 has the SMALL house only): `IsBuyAble` (`:1197`) in
//!   order `BUY_MASTER`, `BUY_LEVEL` (3), `BUY_POPULATION` (12), `BUY_EXPENSE` (100,000,000), `BUY_HAVE`; the database
//!   gives 7 days of upkeep and a teleporter (`GuildHouseDBCtrl.cpp:122-128`); every online member hears `PURCHASE`.
//!   Entering (`EnteranceGuildHouse`, `:1370`) at an `MMI_GUILDHOUSE_ENTER` NPC (else silent) or by the comeback
//!   scroll from Madrigal (marking position 6968, 3328.8); an expired house -> `TID_GAME_GUILDHOUSE_EXPIRATION`.
//!   Furniture is listed by using it, set up by the master (`0xFF`) inside: its DSTs go to EVERY online member
//!   (`SetDSTFunriture`, `:638`), removing takes them off. Upkeep (`PreCheckPacket`, `:493`): total days `>= 35` ->
//!   `TID_GAME_GUILDHOUSE_TAX_MAX`, else `days * 2,400,000` penya. The rank's power (`IsAuthority`, `:408`): upkeep
//!   needs `PF_GUILDHOUSE_UPKEEP` (0x40), from anywhere, else `TID_GAME_GUILDHOUSE_TAX_LEVEL`; listing, setting up
//!   and removing need `PF_GUILDHOUSE_FURNITURE` (0x20), else `TID_GAME_GUILDHOUSE_INSIDE_INSTALL_LEVEL`, and the
//!   player inside the house.
//! - **Guild house expiry**: a piece's keep time (`dwAbilityMin` minutes) starts at its first setup (`:470`, only at
//!   `tKeepTime == 0`); the teleporter's 7 days start at the purchase (`GuildHouseDBCtrl.cpp:128`). The
//!   database's pass (`ProcessExpired`, `:1467`) drops ONE piece a run, the first IN LIST ORDER whose keep time ran out
//!   (`GetFirstExpiredFurnitureIndex`, `:706`; 0 = never set up, never expires), and in the same run expires a house
//!   whose upkeep ran out (`ExpiredGuildHouse`: installed furniture removed, upkeep 0).
//!
//! Upstream's FIXes kept (not retail, accepted): the guild bank's put and take need the window open (VR-016;
//! retail checks only the banker's distance), the guild house purchase needs the sale NPC near (VR-012; retail's
//! `OnBuyGuildHouse` has no NPC check), and a dialog key the NPC did not offer is not answered (so Helena is driven
//! through what `#init` offers, as the client would).
//!
//! Stand-ins, named: `/bq` + `/eq QUEST_CREGUILD` (the guild quest itself is the quest sweep's), `/gg`, `/ci`
//! (gems, furniture, the scroll), `Actor::skip` (the two days, the upkeep). Not covered:
//! - the errors of the first naming (a taken or bad name, a non-master, a second name), the logo, cloaks (also their
//!   removal when a guild ends), the notice, votes, salaries, nicknames;
//! - the caps: members by guild level, 5 / 10 / 20 per rank;
//! - the guild bank's refusals by item (quest, bound, worn, a full bank) and its log;
//! - the deletion of a member's or master's character;
//! - persistence: guilds, members, a new master and the cooldown over a server restart;
//! - that a contribution to a guild without a name is told to nobody;
//! - guild war and the locks it sets (`guild_war.rs`), the siege, guild quests (`QUEST_WARMON_*` needs
//!   `IsWormonServer`);
//! - in the guild house (the later points of #94):
//!   - 34 days of upkeep taken (only 35 refused), too little penya for it, upkeep that revives an expired house;
//!   - `PURCHASE` to every online member, one by one (the buyer and one more are checked); that the NPC stands away
//!     from the scroll's marking position (the test does not assert the distance);
//!   - a piece that expires while the upkeep runs on (the teleporter on day 7);
//!   - a guild with a house: dissolved, a member joining, leaving, kicked inside or logging in (the stats), a relog
//!     inside, the house expiring with a player inside;
//!   - the rest points and the rest EXP, the landing point, the 200-piece list limit, moving a piece (RESET), the
//!     `INSTALL_KIND` / `FUR_INSTALL_LEVEL` refusals;
//!   - upstream's differences: the upkeep must be ahead of now to enter (retail: not 0), `close_npc` looks at the layer,
//!     `in_world3` bounds a piece's position. The test needs `events.guild_bank` on (upstream's default; retail's
//!     `GUILDBANK` token).
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^guilds::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_common::GuildId;
use flyff_game::admin::queries::guilds::GuildDetail;
use flyff_game::social::guild::GuildRank;
use flyff_proto::pb;
use flyff_proto::pb::dialog_op::Op;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{combat, guild, items, npc, party, presets, travel};

/// Ticks in one day (15 a second).
const DAY_TICKS: u64 = 15 * 86_400;
/// `PF_*` (`_Common/guild.h:38-45`).
const PF_MEMBERLEVEL: u32 = 0x01;
const PF_LEVEL: u32 = 0x02;
const PF_INVITATION: u32 = 0x04;
const PF_PENYA: u32 = 0x08;
const PF_ITEM: u32 = 0x10;
const PF_GUILDHOUSE_FURNITURE: u32 = 0x20;
const PF_GUILDHOUSE_UPKEEP: u32 = 0x40;
/// `GUILDHOUSE_PCKTTYPE_*` (`_Common/GuildHouse.h`).
const GH_LISTDROP: i32 = 1;
const GH_SETUP: i32 = 2;
const GH_REMOVE: i32 = 3;
const GH_UPKEEP: i32 = 6;
/// The furniture: a bed with `DST_STR` +10 (`propItem.txt`, read below).
const BED: &str = "II_GHOU_FUR_BED_WOOD01";
/// The teleporter a new house comes with.
const TELEPORTER: &str = "II_GHOU_FUR_NPC_TELEPORTER";

fn resource() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19"))
}

/// `WorldDialog.txt`: the dialog lines by id (0-based; `Say( 752 )` is line index 752).
fn dialog() -> Vec<String> {
    let b = std::fs::read(resource().join("WorldDialog.txt")).unwrap();
    String::from_utf8_lossy(&b)
        .lines()
        .map(|l| l.trim_end_matches('\r').to_owned())
        .collect()
}

/// `expTable.inc` `expCompanyTest`: row `i` = level `i + 1`: (points, penya, max members).
fn company() -> Vec<(u32, u32, u32)> {
    let b = std::fs::read(resource().join("expTable.inc")).unwrap();
    let s = String::from_utf8_lossy(&b).into_owned();
    let start = s.find("expCompanyTest").unwrap();
    let body = &s[start..];
    let open = body.find('{').unwrap();
    let close = body.find('}').unwrap();
    let mut nums = Vec::new();
    for line in body[open + 1..close].lines() {
        let line = line.split("//").next().unwrap();
        nums.extend(line.split_whitespace().map(|t| t.parse::<u32>().unwrap()));
    }
    nums.chunks(3).map(|c| (c[0], c[1], c[2])).collect()
}

/// `propItem.txt`'s column `col` of `item`.
fn prop(item: &str, col: &str) -> String {
    let b = std::fs::read(resource().join("propItem.txt")).unwrap();
    let s = String::from_utf8_lossy(&b).into_owned();
    let header: Vec<&str> = s
        .lines()
        .find(|l| l.contains("dwAbilityMin"))
        .unwrap()
        .split('\t')
        .collect();
    let i = header.iter().position(|h| h.trim() == col).unwrap();
    let row: Vec<&str> = s
        .lines()
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .find(|r| r.get(1).is_some_and(|n| n.trim() == item))
        .unwrap_or_else(|| panic!("no {item}"));
    row[i].trim().to_owned()
}

/// A gem stack's worth in points: `(dwItemLV + 1) / 2 * n`.
#[allow(clippy::manual_div_ceil)] // retail's own form
fn gem_points(item: &str, n: u32) -> u32 {
    let lv: u32 = prop(item, "dwItemLV").parse().unwrap();
    assert_eq!(prop(item, "dwItemKind3"), "IK3_GEM", "{item} is a gem");
    (lv + 1) / 2 * n
}

/// The defined texts since `mark`.
fn tids(a: &Actor<'_>, mark: usize) -> Vec<u32> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::DefinedText(t) => Some(t.tid as u32),
            _ => None,
        })
        .collect()
}

/// The `Say` texts since `mark`.
fn says(a: &Actor<'_>, mark: usize) -> Vec<String> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::DialogOps(d) => Some(d.ops.clone()),
            _ => None,
        })
        .flatten()
        .filter_map(|op| match op.op {
            Some(Op::Say(t)) => Some(t.text),
            _ => None,
        })
        .collect()
}

fn tid(a: &Actor<'_>, name: &str) -> u32 {
    must(a.define(name))
}

fn gold(a: &mut Actor<'_>) -> u64 {
    must(a.inventory()).gold
}

fn gm(a: &mut Actor<'_>, line: &str) {
    must(a.gm(line));
}

/// Sets the actor's penya to exactly `n` (a `/gg` that lands where asked, asserted).
fn set_gold(a: &mut Actor<'_>, n: u64) {
    let have = gold(a);
    let delta = i64::try_from(n).unwrap() - i64::try_from(have).unwrap();
    if delta != 0 {
        gm(a, &format!("/gg {delta}"));
    }
    assert_eq!(gold(a), n, "setup: {} has {n} penya", a.name);
}

fn guild_of(a: &mut Actor<'_>, c: u32) -> Option<GuildId> {
    must(guild::of(a, c))
}

fn detail(a: &mut Actor<'_>, g: GuildId) -> GuildDetail {
    must(guild::detail(a, g))
}

fn rank(d: &GuildDetail, who: &Actor<'_>) -> Option<GuildRank> {
    d.members
        .iter()
        .find(|m| m.character == who.character)
        .map(|m| m.rank)
}

/// How many of `item` the server holds in `a`'s bag (the guild bank's take is silent for the actor's own fold:
/// upstream's client adds the item from `item_mine`).
fn count_of(a: &mut Actor<'_>, item: &str) -> i32 {
    let id = must(a.define(item));
    must(a.inventory())
        .items
        .iter()
        .filter(|i| i.item_id == id)
        .map(|i| i.num)
        .sum()
}

/// The net `DST_STR` the server told `a` since `mark` (`SetDestParam` minus `ResetDestParam`, what retail's
/// `SetDestParam( n, pItemProp )` sends; upstream's admin detail shows the BASE stat only).
fn str_told(a: &mut Actor<'_>, mark: usize) -> i32 {
    must(a.wait_ticks(2));
    let dst = i32::try_from(must(a.define("DST_STR"))).unwrap();
    let me = a.obj_id;
    a.log[mark..]
        .iter()
        .filter(|e| e.obj_id == 0 || e.obj_id == me)
        .map(|e| match &e.msg {
            Msg::SetDestParam(p) if p.dst == dst => p.adj,
            Msg::ResetDestParam(p) if p.dst == dst => -p.adj,
            _ => 0,
        })
        .sum()
}

/// The guild house packets of kind `op` told to `a` since `mark`: `(index, item id, the end of its keep time)`.
fn house_told(a: &Actor<'_>, mark: usize, op: i32) -> Vec<(i32, u32, i64)> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::GuildHousePacketNtf(n) if n.op == op => {
                n.info.as_ref().map(|i| (n.index, i.item_id, i.expire_at))
            }
            _ => None,
        })
        .collect()
}

/// The PC's clock in unix seconds (the server's too, until the test skips time).
fn unix_now() -> i64 {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    i64::try_from(d.unwrap().as_secs()).unwrap()
}

/// Whether `a` was told of a guild invite by `inviter` since `mark`.
fn invited(a: &mut Actor<'_>, mark: usize, inviter: &Actor<'_>) -> bool {
    must(a.drain());
    a.log[mark..]
        .iter()
        .any(|e| matches!(&e.msg, Msg::GuildInviteNtf(n) if n.id_inviter == inviter.character.0))
}

/// `inviter` invites `who`, who accepts; asserts `who` is a member after.
fn join(inviter: &mut Actor<'_>, who: &mut Actor<'_>, g: GuildId) {
    let mark = who.log.len();
    must(guild::invite(inviter, who.obj_id));
    assert!(invited(who, mark, inviter), "{} got no invite", who.name);
    must(guild::accept(who, inviter.character.0));
    assert_eq!(
        guild_of(inviter, who.character.0),
        Some(g),
        "{} joined",
        who.name
    );
}

/// Forms a party of `leader` and `members` (the leader invites).
fn party_of<'s>(leader: &mut Actor<'s>, members: &mut [&mut Actor<'s>]) {
    for m in members.iter_mut() {
        must(party::invite(leader, m.character.0));
        must(m.drain());
        must(party::accept(m, leader.character.0));
    }
}

/// Talks to Helena like a player: `#init`; when it offers "Create Guild" (key line 865), presses it. Returns the
/// `Say`s of `#init` and of the key (empty when it was not offered).
fn helena_create(leader: &mut Actor<'_>, lines: &[String]) -> (Vec<String>, Vec<String>) {
    let r = must(travel::to_npc(leader, "MaSa_Helena"));
    let npc = travel::npc_of(&r);
    let mark = leader.log.len();
    must(npc::talk(leader, npc, "", 0, 0));
    let init = says(leader, mark);
    let offered = leader.log[mark..].iter().any(|e| match &e.msg {
        Msg::DialogOps(d) => d
            .ops
            .iter()
            .any(|o| matches!(&o.op, Some(Op::AddKey(k)) if k.key == lines[865])),
        _ => false,
    });
    if !offered {
        return (init, Vec::new());
    }
    let mark = leader.log.len();
    must(npc::talk(leader, npc, &lines[865], 0, 0));
    (init, says(leader, mark))
}

/// The guild's name set by its master, asserted.
fn name_guild(master: &mut Actor<'_>, g: GuildId, name: &str) {
    must(guild::set_name(master, name));
    let row = detail(master, g).row;
    assert!(row.named && row.name == name, "named: {:?}", row.name);
}

/// The guild's level, penya and points.
fn pools(a: &mut Actor<'_>, g: GuildId) -> (u8, u32, u32) {
    let row = detail(a, g).row;
    (row.level, row.gold, row.pxp)
}

/// The contributions `a` was told of since `mark`.
fn told_contributions(a: &mut Actor<'_>, mark: usize) -> Vec<pb::GuildContributionNtf> {
    must(a.drain());
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::GuildContributionNtf(n) => Some(*n),
            _ => None,
        })
        .collect()
}

/// Opens the guild bank window of `a`, asserted.
fn open_bank(a: &mut Actor<'_>) {
    let mark = a.log.len();
    must(guild::bank_open(a));
    assert!(
        a.log[mark..]
            .iter()
            .any(|e| matches!(e.msg, Msg::GuildBankWndNtf(_))),
        "setup: {}'s guild bank window open",
        a.name
    );
}

/// `a` puts `n` of its held item into the guild bank: the item's id there.
fn bank_item(a: &mut Actor<'_>, held: u32, n: u32) -> u32 {
    let mark = a.log.len();
    must(guild::bank_put(a, held, n));
    a.log[mark..]
        .iter()
        .find_map(|e| match &e.msg {
            Msg::PutItemGuildBankNtf(n) => n.item.as_ref().map(|i| i.obj_id),
            _ => None,
        })
        .expect("PutItemGuildBankNtf")
}

/// How many of the bank's item `bank_id` there are.
fn banked(d: &GuildDetail, bank_id: u32) -> i32 {
    d.bank
        .items
        .iter()
        .filter(|i| i.obj_id == bank_id)
        .map(|i| i.num)
        .sum()
}

/// `inviter` invites `who`, who accepts: whether he is in the guild after. A refusal must be the rejoin cooldown's,
/// told to both.
fn try_join(inviter: &mut Actor<'_>, who: &mut Actor<'_>) -> bool {
    let notinclude = tid(inviter, "TID_GAME_GUILDNOTINCLUDE");
    let mark = who.log.len();
    let imark = inviter.log.len();
    must(guild::invite(inviter, who.obj_id));
    assert!(invited(who, mark, inviter), "the invite itself is allowed");
    must(guild::accept(who, inviter.character.0));
    must(inviter.drain());
    let joined = guild_of(inviter, who.character.0).is_some();
    if !joined {
        assert!(tids(who, mark).contains(&notinclude), "{} told", who.name);
        assert!(
            tids(inviter, imark).contains(&notinclude),
            "the inviter told"
        );
    }
    joined
}

/// Whether an NPC answered `a` with at least one dialog op since `mark`.
fn answered(a: &Actor<'_>, mark: usize) -> bool {
    a.log[mark..]
        .iter()
        .any(|e| matches!(&e.msg, Msg::DialogOps(d) if !d.ops.is_empty()))
}

/// A guild founded the retail way (the quest done by GM, 3,000,000 penya, a party of three at Helena): returns its
/// id; the leader is the master.
fn found<'s>(leader: &mut Actor<'s>, a: &mut Actor<'s>, b: &mut Actor<'s>) -> GuildId {
    let lines = dialog();
    let q = must(leader.define("QUEST_CREGUILD"));
    gm(leader, &format!("/bq {q}"));
    gm(leader, &format!("/eq {q}"));
    set_gold(leader, 3_000_000);
    party_of(leader, &mut [a, b]);
    let (init, said) = helena_create(leader, &lines);
    assert!(said.contains(&lines[752]), "Helena: {init:?} {said:?}");
    let leader_c = leader.character.0;
    let g = guild_of(leader, leader_c).expect("a guild");
    let d = detail(leader, g);
    assert_eq!(rank(&d, leader), Some(GuildRank::Master));
    g
}

#[test]
fn create_invite_ranks_leave() {
    let Some(server) = common::start() else {
        return;
    };
    let lines = dialog();
    let mut leo = must(Actor::spawn(&server, "Leo"));
    let mut ann = must(Actor::spawn(&server, "Ann"));
    let mut bob = must(Actor::spawn(&server, "Bob"));
    let mut cid = must(Actor::spawn(&server, "Cid"));
    let mut dee = must(Actor::spawn(&server, "Dee"));
    let mut eve = must(Actor::spawn(&server, "Eve"));
    let mut fay = must(Actor::spawn(&server, "Fay"));
    let mut gil = must(Actor::spawn(&server, "Gil"));
    for a in [
        &mut leo, &mut ann, &mut bob, &mut cid, &mut dee, &mut eve, &mut fay, &mut gil,
    ] {
        must(presets::apply(a, "merc30"));
    }
    let q = must(leo.define("QUEST_CREGUILD"));
    let (leo_c, bob_c) = (leo.character.0, bob.character.0);
    set_gold(&mut leo, 3_000_000);

    // ---- creation: the quest, then the party of three ----
    party_of(&mut leo, &mut [&mut ann]);
    let mark = leo.log.len();
    let (init, said) = helena_create(&mut leo, &lines);
    eprintln!("no quest: #init {init:?}");
    assert!(answered(&leo, mark), "Helena answered (LaunchQuest)");
    assert!(
        said.is_empty() && !init.contains(&lines[863]) && !init.contains(&lines[864]),
        "no guild quest: LaunchQuest, no creation offered: {init:?} {said:?}"
    );
    assert_eq!(guild_of(&mut leo, leo_c), None);
    gm(&mut leo, &format!("/bq {q}"));
    gm(&mut leo, &format!("/eq {q}"));
    let (init, said) = helena_create(&mut leo, &lines);
    assert!(
        init.contains(&lines[863]) && said.is_empty(),
        "a party of two: Say( 863 ), no Create Guild: {init:?} {said:?}"
    );
    assert_eq!(gold(&mut leo), 3_000_000, "nothing taken");
    party_of(&mut leo, &mut [&mut bob]);
    // the penya gate: `GetPlayerGold() >= 3000000`, else LaunchQuest
    set_gold(&mut leo, 2_999_999);
    let mark = leo.log.len();
    let (init, said) = helena_create(&mut leo, &lines);
    assert!(answered(&leo, mark), "Helena answered");
    assert!(
        said.is_empty() && !init.contains(&lines[864]) && !init.contains(&lines[863]),
        "2,999,999 penya: no creation offered: {init:?} {said:?}"
    );
    assert_eq!(guild_of(&mut leo, leo_c), None);
    set_gold(&mut leo, 3_000_000);
    let (init, said) = helena_create(&mut leo, &lines);
    assert!(
        init.contains(&lines[864]),
        "a party of three: Say( 864 ): {init:?}"
    );
    assert!(said.contains(&lines[752]), "created: Say( 752 ): {said:?}");
    assert_eq!(gold(&mut leo), 0, "RemoveGold( 3000000 )");
    let g = guild_of(&mut leo, leo_c).expect("a guild");
    let d = detail(&mut leo, g);
    eprintln!(
        "created: guild {} level {} named {:?} powers {:?}",
        g.0, d.row.level, d.row.name, d.powers
    );
    assert_eq!(d.row.level, 1);
    assert!(!d.row.named, "CreateGuild sends no name");
    assert_eq!(d.members.len(), 3);
    assert_eq!(rank(&d, &leo), Some(GuildRank::Master));
    assert_eq!(rank(&d, &ann), Some(GuildRank::Rookie));
    assert_eq!(rank(&d, &bob), Some(GuildRank::Rookie));
    assert_eq!(
        d.powers,
        [0xFF, 0, 0, 0, 0],
        "m_adwPower[ GUD_MASTER ] = 0xFF"
    );
    name_guild(&mut leo, g, "Ravens");

    // ---- invites: a rookie has no PF_INVITATION; the master's goes through ----
    let mark = cid.log.len();
    let amark = ann.log.len();
    must(guild::invite(&mut ann, cid.obj_id));
    assert!(
        !invited(&mut cid, mark, &ann),
        "a rookie's invite reached Cid"
    );
    assert!(
        tids(&ann, amark).contains(&tid(&ann, "TID_GAME_GUILDINVAITNOTWARR")),
        "GUILDINVAITNOTWARR: {:?}",
        tids(&ann, amark)
    );
    let mark = leo.log.len();
    join(&mut leo, &mut cid, g);
    assert!(tids(&leo, mark).contains(&tid(&leo, "TID_GAME_COMACCEPTKINGPIN")));
    assert_eq!(rank(&detail(&mut leo, g), &cid), Some(GuildRank::Rookie));

    // ---- authority: rookies may invite once the master says so ----
    must(guild::authority(&mut leo, [0xFF, 0, 0, 0, PF_INVITATION]));
    assert_eq!(detail(&mut leo, g).powers, [0xFF, 0, 0, 0, PF_INVITATION]);
    join(&mut ann, &mut dee, g);

    // ---- ranks ----
    let mark = ann.log.len();
    must(guild::member_level(&mut leo, ann.character.0, 1));
    must(ann.drain());
    assert!(
        ann.log[mark..].iter().any(|e| matches!(&e.msg,
            Msg::GuildMemberLevelNtf(n) if n.id_player == ann.character.0 && n.rank == 1)),
        "Ann told of her rank"
    );
    assert_eq!(rank(&detail(&mut leo, g), &ann), Some(GuildRank::Kingpin));
    let mark = leo.log.len();
    must(guild::member_level(&mut leo, bob.character.0, 0));
    assert!(
        tids(&leo, mark).contains(&tid(&leo, "TID_GAME_GUILDWARRANTREGOVER")),
        "a second master: {:?}",
        tids(&leo, mark)
    );
    let mark = ann.log.len();
    must(guild::member_level(&mut ann, bob.character.0, 2));
    assert!(
        tids(&ann, mark).contains(&tid(&ann, "TID_GAME_GUILDAPPNOTWARRANT")),
        "a kingpin without PF_MEMBERLEVEL: {:?}",
        tids(&ann, mark)
    );
    assert_eq!(
        rank(&detail(&mut leo, g), &bob),
        Some(GuildRank::Rookie),
        "Bob's rank unchanged"
    );
    let mark = ann.log.len();
    must(guild::member_level(&mut ann, leo_c, 2));
    assert!(
        tids(&ann, mark).contains(&tid(&ann, "TID_GAME_GUILDAPPOVER")),
        "a kingpin on the master: {:?}",
        tids(&ann, mark)
    );
    assert_eq!(rank(&detail(&mut leo, g), &leo), Some(GuildRank::Master));
    must(guild::authority(&mut ann, [0xFF; 5]));
    assert_eq!(
        detail(&mut leo, g).powers,
        [0xFF, 0, 0, 0, PF_INVITATION],
        "a non-master's authority is ignored"
    );

    // ---- leaving and kicks ----
    let mark = leo.log.len();
    must(guild::remove(&mut leo, leo_c));
    assert!(tids(&leo, mark).contains(&tid(&leo, "TID_GAME_COMLEAVEKINGPIN")));
    let mark = ann.log.len();
    must(guild::remove(&mut ann, cid.character.0));
    assert!(tids(&ann, mark).contains(&tid(&ann, "TID_GAME_COMLEAVENOKINGPIN")));
    assert_eq!(guild_of(&mut leo, cid.character.0), Some(g), "Cid stays");
    must(guild::remove(&mut leo, cid.character.0));
    assert_eq!(guild_of(&mut leo, cid.character.0), None, "kicked");
    must(guild::remove(&mut bob, bob_c));
    assert_eq!(guild_of(&mut leo, bob.character.0), None, "left");
    assert_eq!(guild_of(&mut leo, leo_c), Some(g), "the master stays");

    // ---- IsPartyGuild: no creation with a member in a guild or in the cooldown ----
    let eq = format!("/eq {q}");
    gm(&mut eve, &format!("/bq {q}"));
    gm(&mut eve, &eq);
    set_gold(&mut eve, 3_000_000);
    party_of(&mut eve, &mut [&mut fay, &mut dee]);
    let (init, said) = helena_create(&mut eve, &lines);
    assert!(
        init.contains(&lines[863]) && said.is_empty(),
        "a member in a guild: Say( 863 ): {init:?} {said:?}"
    );
    must(party::leave(&mut dee));
    party_of(&mut eve, &mut [&mut cid]);
    let (init, said) = helena_create(&mut eve, &lines);
    assert!(
        init.contains(&lines[863]) && said.is_empty(),
        "a member in the rejoin cooldown: Say( 863 ): {init:?} {said:?}"
    );
    assert_eq!(gold(&mut eve), 3_000_000, "nothing taken");
    let eve_c = eve.character.0;
    assert_eq!(guild_of(&mut eve, eve_c), None);
    // the control: Eve and Fay with a third member who has neither a guild nor a cooldown
    must(party::leave(&mut cid));
    party_of(&mut eve, &mut [&mut gil]);
    let r = must(travel::to_npc(&mut eve, "MaSa_Helena"));
    let mark = eve.log.len();
    must(npc::talk(&mut eve, travel::npc_of(&r), "", 0, 0));
    let init = says(&eve, mark);
    assert!(
        init.contains(&lines[864]),
        "a clean third member: Say( 864 ), the creation is offered: {init:?}"
    );
    // the same party with Gil offline
    must(gil.leave());
    drop(gil);
    let (init, said) = helena_create(&mut eve, &lines);
    assert!(
        init.contains(&lines[863]) && said.is_empty(),
        "an offline member: Say( 863 ): {init:?} {said:?}"
    );
    let mut gil = must(Actor::spawn(&server, "Gil"));
    must(gil.wait_ticks(2));
    must(party::leave(&mut gil));
    party_of(&mut eve, &mut [&mut cid]);

    // ---- the rejoin cooldown: two days, for Bob (left) and Dee (kicked) with an invite, for Cid at Helena ----
    must(guild::remove(&mut leo, dee.character.0));
    assert_eq!(guild_of(&mut leo, dee.character.0), None, "Dee kicked");
    for x in [&mut bob, &mut dee] {
        assert!(!try_join(&mut leo, x), "{} at once (left / kicked)", x.name);
    }
    must(leo.skip(DAY_TICKS * 2 - 15 * 3_600));
    for x in [&mut bob, &mut dee] {
        assert!(!try_join(&mut leo, x), "{} after 47 h", x.name);
    }
    let (init, said) = helena_create(&mut eve, &lines);
    assert!(
        init.contains(&lines[863]) && said.is_empty(),
        "Cid after 47 h: Say( 863 ): {init:?} {said:?}"
    );
    must(leo.skip(15 * 7_200));
    for x in [&mut bob, &mut dee] {
        assert!(try_join(&mut leo, x), "{} after 49 h", x.name);
    }
    assert_eq!(rank(&detail(&mut leo, g), &bob), Some(GuildRank::Rookie));
    // the same three as in the refusal, only later
    let (init, said) = helena_create(&mut eve, &lines);
    assert!(
        said.contains(&lines[752]),
        "Eve, Fay and Cid after 49 h: created: {init:?} {said:?}"
    );
    let eg = guild_of(&mut eve, eve_c).expect("Eve's guild");
    assert_ne!(eg, g);
    for x in [&fay, &cid] {
        assert_eq!(guild_of(&mut eve, x.character.0), Some(eg), "{}", x.name);
    }
    assert_eq!(gold(&mut eve), 0, "RemoveGold( 3000000 )");
    let _ = server;
}

#[test]
fn contributions_levels_and_bank() {
    let Some(server) = common::start() else {
        return;
    };
    let mut kai = must(Actor::spawn(&server, "Kai"));
    let mut lia = must(Actor::spawn(&server, "Lia"));
    let mut max = must(Actor::spawn(&server, "Max"));
    for a in [&mut kai, &mut lia, &mut max] {
        must(presets::apply(a, "merc30"));
    }
    let g = found(&mut kai, &mut lia, &mut max);
    name_guild(&mut kai, g, "Keepers");
    let table = company();
    let (pxp2, pen2, _) = table[1];
    eprintln!("expCompanyTest level 2: {pxp2} points, {pen2} penya");
    assert!(pxp2 > 0 && pen2 > 0);

    // ---- penya: more than held refused, then a gift that levels nothing alone ----
    set_gold(&mut kai, u64::from(pen2) + 1_000);
    let mark = kai.log.len();
    must(guild::contribute(
        &mut kai,
        i32::try_from(pen2).unwrap() + 1_001,
        false,
    ));
    assert!(tids(&kai, mark).contains(&tid(&kai, "TID_GAME_GUILDNOTENGGOLD")));
    assert_eq!(gold(&mut kai), u64::from(pen2) + 1_000, "nothing taken");
    assert_eq!(detail(&mut kai, g).row.gold, 0);
    must(lia.drain());
    let (kmark, lmark) = (kai.log.len(), lia.log.len());
    must(guild::contribute(
        &mut kai,
        i32::try_from(pen2).unwrap(),
        false,
    ));
    let told = pb::GuildContributionNtf {
        id_guild: g.0,
        id_player: kai.character.0,
        pxp_delta: 0,
        penya_delta: pen2,
        guild_pxp: 0,
        guild_penya: pen2,
        guild_level: 1,
    };
    assert_eq!(told_contributions(&mut kai, kmark), [told]);
    assert_eq!(
        told_contributions(&mut lia, lmark),
        [told],
        "the other members hear it too"
    );
    assert_eq!(gold(&mut kai), 1_000);
    let d = detail(&mut kai, g);
    assert_eq!(
        (d.row.level, d.row.gold, d.row.pxp),
        (1, pen2, 0),
        "penya alone: no level"
    );

    // ---- gems: every gem stack goes; the level rises when both reach the table ----
    let (g1, g2) = ("II_GEN_GEM_GEM_FORFORM", "II_GEN_GEM_GEM_TWINKLESTONE");
    let need = pxp2.div_ceil(gem_points(g1, 1));
    gm(&mut kai, &format!("/ci {g1} {need}"));
    gm(&mut kai, &format!("/ci {g2} 1"));
    assert_eq!(
        (count_of(&mut kai, g1), count_of(&mut kai, g2)),
        (i32::try_from(need).unwrap(), 1),
        "setup: the gems"
    );
    let worth = gem_points(g1, need) + gem_points(g2, 1);
    assert!(worth >= pxp2);
    must(guild::contribute(&mut kai, 0, true));
    assert_eq!(count_of(&mut kai, g1), 0, "{g1} given");
    assert_eq!(count_of(&mut kai, g2), 0, "{g2} given");
    let d = detail(&mut kai, g);
    eprintln!(
        "after the gems ({worth}): level {} pool {} penya {} points",
        d.row.level, d.row.gold, d.row.pxp
    );
    assert_eq!(
        (d.row.level, d.row.gold, d.row.pxp),
        (2, 0, worth - pxp2),
        "level 2; the table's points and penya taken off the pool"
    );
    let me = d
        .members
        .iter()
        .find(|m| m.character == kai.character)
        .unwrap();
    assert_eq!(
        (me.give_gold, me.give_pxp),
        (i32::try_from(pen2).unwrap(), worth)
    );

    // ---- one level per contribution: a pool that pays levels 3 AND 4 gives level 3, the next gift level 4 ----
    let ((pxp3, pen3, _), (pxp4, pen4, _)) = (table[2], table[3]);
    let mut points = worth - pxp2;
    let mut gems = (pxp3 + pxp4).div_ceil(gem_points(g1, 1));
    while gems > 0 {
        let n = gems.min(99);
        gm(&mut kai, &format!("/ci {g1} {n}"));
        must(lia.drain());
        let (kmark, lmark) = (kai.log.len(), lia.log.len());
        must(guild::contribute(&mut kai, 0, true));
        assert_eq!(count_of(&mut kai, g1), 0, "{n} {g1} given");
        points += gem_points(g1, n);
        let told = pb::GuildContributionNtf {
            id_guild: g.0,
            id_player: kai.character.0,
            pxp_delta: gem_points(g1, n),
            penya_delta: 0,
            guild_pxp: points,
            guild_penya: 0,
            guild_level: 2,
        };
        assert_eq!(told_contributions(&mut kai, kmark), [told], "a gem gift");
        assert_eq!(told_contributions(&mut lia, lmark), [told], "Lia hears it");
        gems -= n;
    }
    assert_eq!(pools(&mut kai, g), (2, 0, points), "points alone: no level");
    assert!(points >= pxp3 + pxp4, "setup: the points of both levels");
    set_gold(&mut kai, u64::from(pen3 + pen4) + 1_000);
    must(lia.drain());
    let lmark = lia.log.len();
    must(guild::contribute(
        &mut kai,
        i32::try_from(pen3 + pen4).unwrap(),
        false,
    ));
    assert_eq!(
        pools(&mut kai, g),
        (3, pen4, points - pxp3),
        "one level, though the rest pays level 4 as well"
    );
    let told: Vec<_> = told_contributions(&mut lia, lmark)
        .iter()
        .map(|n| (n.penya_delta, n.guild_level, n.guild_penya, n.guild_pxp))
        .collect();
    assert_eq!(
        told,
        [(pen3 + pen4, 3, pen4, points - pxp3)],
        "Lia hears the new level and the pools after it"
    );
    must(guild::contribute(&mut kai, 1_000, false));
    assert_eq!(
        pools(&mut kai, g),
        (4, 1_000, points - pxp3 - pxp4),
        "the next contribution pays level 4"
    );
    assert_eq!(gold(&mut kai), 0);

    // ---- the bank: only at a guild banker; items in, out by PF_ITEM; penya out by PF_PENYA ----
    let ware = "II_GEN_GEM_GEM_PALIN";
    gm(&mut kai, &format!("/ci {ware} 5"));
    let held = must(items::find(&kai, ware, Some(false)));
    assert_eq!(held.num, 5, "setup");
    gm(&mut kai, "/teleport 1 6925 2995");
    open_bank(&mut kai);
    must(guild::bank_put(&mut kai, held.obj_id, 3));
    assert_eq!(count_of(&mut kai, ware), 5, "away from a banker: silent");
    for a in [&mut kai, &mut lia] {
        must(travel::to_npc(a, "MaFl_Juria"));
    }
    open_bank(&mut lia);
    let bank_id = bank_item(&mut kai, held.obj_id, 3);
    assert_eq!(count_of(&mut kai, ware), 2);
    assert_eq!(banked(&detail(&mut kai, g), bank_id), 3);
    must(guild::bank_get(&mut lia, bank_id, 3, 1));
    assert_eq!(
        count_of(&mut lia, ware),
        0,
        "a rookie (no PF_ITEM) takes nothing"
    );
    assert_eq!(banked(&detail(&mut kai, g), bank_id), 3);
    must(guild::bank_get(&mut kai, bank_id, 3, 1));
    assert_eq!(count_of(&mut kai, ware), 5, "the master takes it back");
    assert_eq!(banked(&detail(&mut kai, g), bank_id), 0);

    assert_eq!(detail(&mut kai, g).row.gold, 1_000, "the pool");
    must(guild::bank_get(&mut lia, 0, 500, 0));
    must(guild::bank_get(&mut kai, 0, 1_500, 0));
    assert_eq!(
        detail(&mut kai, g).row.gold,
        1_000,
        "a rookie, then more than the pool: nothing"
    );
    assert_eq!(gold(&mut kai), 0);
    must(guild::bank_get(&mut kai, 0, 500, 0));
    assert_eq!(gold(&mut kai), 500);
    let d = detail(&mut kai, g);
    assert_eq!(d.row.gold, 500);
    let me = d
        .members
        .iter()
        .find(|m| m.character == kai.character)
        .unwrap();
    assert_eq!(
        me.give_gold,
        i32::try_from(pen2 + pen3 + pen4).unwrap() + 1_000 - 500,
        "DecrementMemberContribution"
    );
    let _ = server;
}

/// Lia, a captain, holds exactly one power bit at a time while every other rank below the master holds all the others:
/// each bit opens its own action and none of the other four.
#[test]
fn each_power_alone() {
    let Some(server) = common::start() else {
        return;
    };
    let mut kai = must(Actor::spawn(&server, "Kai"));
    let mut lia = must(Actor::spawn(&server, "Lia"));
    let mut max = must(Actor::spawn(&server, "Max"));
    let mut ned = must(Actor::spawn(&server, "Ned"));
    for a in [&mut kai, &mut lia, &mut max, &mut ned] {
        must(presets::apply(a, "merc30"));
    }
    let g = found(&mut kai, &mut lia, &mut max);
    let (lia_c, max_c) = (lia.character.0, max.character.0);
    must(guild::member_level(&mut kai, lia_c, 2));
    assert_eq!(
        rank(&detail(&mut kai, g), &lia),
        Some(GuildRank::Captain),
        "setup"
    );
    let ware = "II_GEN_GEM_GEM_PALIN";
    gm(&mut kai, &format!("/ci {ware} 5"));
    let held = must(items::find(&kai, ware, Some(false)));
    for a in [&mut kai, &mut lia] {
        must(travel::to_npc(a, "MaFl_Juria"));
        open_bank(a);
    }
    let bank_id = bank_item(&mut kai, held.obj_id, 5);
    set_gold(&mut kai, 100);
    must(guild::contribute(&mut kai, 100, false));
    let d = detail(&mut kai, g);
    assert_eq!((banked(&d, bank_id), d.row.gold), (5, 100), "setup");

    let powers = [
        ("PF_MEMBERLEVEL", PF_MEMBERLEVEL),
        ("PF_LEVEL", PF_LEVEL),
        ("PF_INVITATION", PF_INVITATION),
        ("PF_PENYA", PF_PENYA),
        ("PF_ITEM", PF_ITEM),
    ];
    let all: u32 = powers.iter().map(|p| p.1).sum();
    let notwarrant = tid(&lia, "TID_GAME_GUILDAPPNOTWARRANT");
    let invaitnotwarr = tid(&lia, "TID_GAME_GUILDINVAITNOTWARR");
    for (k, (name, bit)) in powers.iter().enumerate() {
        let rest = all & !bit;
        let power = [0xFF, rest, *bit, rest, rest];
        must(guild::authority(&mut kai, power));
        // Max back to a rookie of class 0
        must(guild::member_level(&mut kai, max_c, 4));
        let before = detail(&mut kai, g);
        assert_eq!(before.powers, power, "setup: {name}");
        let max_row = |d: &GuildDetail| {
            let m = d.members.iter().find(|m| m.character.0 == max_c).unwrap();
            (m.rank, m.class)
        };
        assert_eq!(max_row(&before), (GuildRank::Rookie, 0), "setup: {name}");
        let purse = gold(&mut lia);
        let wares = count_of(&mut lia, ware);

        let mark = lia.log.len();
        must(guild::member_level(&mut lia, max_c, 3));
        let ranked = max_row(&detail(&mut kai, g)) == (GuildRank::Supporter, 0);
        let rank_refused = tids(&lia, mark).contains(&notwarrant);
        let mark = lia.log.len();
        must(guild::class(&mut lia, max_c, true));
        let classed = max_row(&detail(&mut kai, g)).1 == 1;
        let class_refused = tids(&lia, mark).contains(&notwarrant);
        let (mark, nmark) = (lia.log.len(), ned.log.len());
        must(guild::invite(&mut lia, ned.obj_id));
        let asked = invited(&mut ned, nmark, &lia);
        let invite_refused = tids(&lia, mark).contains(&invaitnotwarr);
        // the bank refuses without a word: the penya and the items on both sides tell
        must(guild::bank_get(&mut lia, 0, 10, 0));
        let paid = (gold(&mut lia) - purse, detail(&mut kai, g).row.gold);
        must(guild::bank_get(&mut lia, bank_id, 1, 1));
        let took = (
            count_of(&mut lia, ware) - wares,
            banked(&detail(&mut kai, g), bank_id),
        );

        let pool = before.row.gold;
        let stock = banked(&before, bank_id);
        let has = |i: usize| i == k;
        assert_eq!(
            (ranked, rank_refused),
            (has(0), !has(0)),
            "{name} alone: a rank"
        );
        assert_eq!(
            (classed, class_refused),
            (has(1), !has(1)),
            "{name} alone: a class"
        );
        assert_eq!(
            (asked, invite_refused),
            (has(2), !has(2)),
            "{name} alone: an invite"
        );
        let want = if has(3) { (10, pool - 10) } else { (0, pool) };
        assert_eq!(paid, want, "{name} alone: penya");
        let want = if has(4) { (1, stock - 1) } else { (0, stock) };
        assert_eq!(took, want, "{name} alone: an item");
    }
    let _ = server;
}

#[test]
fn a_new_master() {
    let Some(server) = common::start() else {
        return;
    };
    let mut kai = must(Actor::spawn(&server, "Kai"));
    let mut lia = must(Actor::spawn(&server, "Lia"));
    let mut max = must(Actor::spawn(&server, "Max"));
    let mut ned = must(Actor::spawn(&server, "Ned"));
    for a in [&mut kai, &mut lia, &mut max, &mut ned] {
        must(presets::apply(a, "merc30"));
    }
    let g = found(&mut kai, &mut lia, &mut max);
    let (kai_c, max_c) = (kai.character.0, max.character.0);
    // both sides get a class, so its reset shows
    must(guild::member_level(&mut kai, max_c, 3));
    for c in [kai_c, max_c] {
        must(guild::class(&mut kai, c, true));
    }
    let of = |d: &GuildDetail, c: u32| {
        let m = d.members.iter().find(|m| m.character.0 == c).unwrap();
        (m.rank, m.class, m.online)
    };
    let d = detail(&mut kai, g);
    assert_eq!(of(&d, kai_c), (GuildRank::Master, 1, true), "setup");
    assert_eq!(of(&d, max_c), (GuildRank::Supporter, 1, true), "setup");
    let members = d.members.clone();

    // ---- not the master, or himself: nothing happens, without a word ----
    let mark = lia.log.len();
    must(guild::change_master(&mut lia, max_c));
    assert_eq!(tids(&lia, mark), [0_u32; 0], "a rookie's request: silent");
    assert_eq!(detail(&mut kai, g).members, members, "a rookie's request");
    let mark = kai.log.len();
    must(guild::change_master(&mut kai, kai_c));
    assert_eq!(tids(&kai, mark), [0_u32; 0], "himself: silent");
    assert_eq!(detail(&mut kai, g).members, members, "himself");

    // ---- Max offline: nothing happens; back online the same request goes through ----
    must(max.leave());
    drop(max);
    let d = detail(&mut kai, g);
    assert_eq!(
        of(&d, max_c),
        (GuildRank::Supporter, 1, false),
        "Max is offline"
    );
    must(guild::change_master(&mut kai, max_c));
    assert_eq!(
        detail(&mut kai, g).members,
        d.members,
        "an offline member is not made master"
    );
    let mut max = must(Actor::spawn(&server, "Max"));
    must(max.wait_ticks(2));
    assert_eq!(max.character.0, max_c, "setup: the same Max");
    must(lia.drain());
    must(ned.drain());
    let nmark = ned.log.len();
    let marks = [kai.log.len(), lia.log.len(), max.log.len()];
    must(guild::change_master(&mut kai, max_c));
    let d = detail(&mut kai, g);
    assert_eq!(
        of(&d, max_c),
        (GuildRank::Master, 0, true),
        "GUD_MASTER, class 0"
    );
    assert_eq!(
        of(&d, kai_c),
        (GuildRank::Rookie, 0, true),
        "the old master: GUD_ROOKIE, class 0"
    );
    assert_eq!(rank(&d, &lia), Some(GuildRank::Rookie), "Lia as before");
    for (a, mark) in [&mut kai, &mut lia, &mut max].into_iter().zip(marks) {
        must(a.drain());
        assert!(
            a.log[mark..].iter().any(|e| matches!(&e.msg,
                Msg::ChgMasterNtf(n) if n.old_master == kai_c && n.new_master == max_c)),
            "{} told",
            a.name
        );
    }
    must(ned.drain());
    assert!(
        !ned.log[nmark..]
            .iter()
            .any(|e| matches!(e.msg, Msg::ChgMasterNtf(_))),
        "Ned, outside the guild, hears nothing"
    );

    // ---- the rights moved with the rank ----
    let mark = kai.log.len();
    must(guild::destroy(&mut kai));
    assert!(
        tids(&kai, mark).contains(&tid(&kai, "TID_GAME_COMDELNOTKINGPIN")),
        "the old master no longer dissolves: {:?}",
        tids(&kai, mark)
    );
    let power = [0xFF, 0, 0, 0, PF_INVITATION];
    must(guild::authority(&mut kai, power));
    assert_eq!(detail(&mut kai, g).powers, [0xFF, 0, 0, 0, 0]);
    must(guild::authority(&mut max, power));
    assert_eq!(detail(&mut kai, g).powers, power, "the new master's word");

    // ---- an online player outside the guild: refused (last, see the header) ----
    let members = detail(&mut kai, g).members;
    let mark = max.log.len();
    must(guild::change_master(&mut max, ned.character.0));
    assert!(
        tids(&max, mark).contains(&tid(&max, "TID_GAME_COMLEAVENOCOM")),
        "somebody outside the guild: {:?}",
        tids(&max, mark)
    );
    assert_eq!(detail(&mut kai, g).members, members, "an outsider");
    let _ = server;
}

#[test]
fn a_guild_dissolved() {
    let Some(server) = common::start() else {
        return;
    };
    let mut kai = must(Actor::spawn(&server, "Kai"));
    let mut lia = must(Actor::spawn(&server, "Lia"));
    let mut max = must(Actor::spawn(&server, "Max"));
    let mut ned = must(Actor::spawn(&server, "Ned"));
    let mut rex = must(Actor::spawn(&server, "Rex"));
    let mut ria = must(Actor::spawn(&server, "Ria"));
    let mut rob = must(Actor::spawn(&server, "Rob"));
    for a in [
        &mut kai, &mut lia, &mut max, &mut ned, &mut rex, &mut ria, &mut rob,
    ] {
        must(presets::apply(a, "merc30"));
    }
    let g = found(&mut kai, &mut lia, &mut max);
    let rg = found(&mut rex, &mut ria, &mut rob);
    let ids = [kai.character.0, lia.character.0, max.character.0];
    must(max.leave());
    drop(max);

    // ---- only the master dissolves it ----
    let refused = |a: &mut Actor<'_>, want: &str| {
        let mark = a.log.len();
        must(guild::destroy(a));
        assert!(
            tids(a, mark).contains(&tid(a, want)),
            "{}: {want}: {:?}",
            a.name,
            tids(a, mark)
        );
    };
    refused(&mut lia, "TID_GAME_COMDELNOTKINGPIN");
    refused(&mut ned, "TID_GAME_COMNOHAVECOM");
    let d = detail(&mut kai, g);
    let online: Vec<bool> = ids
        .iter()
        .map(|c| {
            let m = d.members.iter().find(|m| m.character.0 == *c);
            m.expect("still a member").online
        })
        .collect();
    assert_eq!(
        online,
        [true, true, false],
        "all three still in, Max offline"
    );

    must(ned.drain());
    must(lia.drain());
    let (lmark, nmark) = (lia.log.len(), ned.log.len());
    must(guild::destroy(&mut kai));
    assert!(guild::detail(&mut kai, g).is_err(), "the guild is gone");
    for c in ids {
        assert_eq!(guild_of(&mut kai, c), None, "{c} has no guild");
    }
    assert_eq!(
        detail(&mut rex, rg).members.len(),
        3,
        "the other guild stays"
    );
    for (a, mark) in [(&mut lia, lmark), (&mut ned, nmark)] {
        must(a.drain());
        assert!(
            a.log[mark..].iter().any(|e| matches!(&e.msg,
                Msg::DestroyGuildNtf(n) if n.id_guild == g.0 && n.master_name == "Kai")),
            "{} hears it",
            a.name
        );
    }

    // ---- two days before another guild takes any of them: the master, a member, the one who was offline ----
    let mut max = must(Actor::spawn(&server, "Max"));
    must(max.wait_ticks(2));
    assert_eq!(max.character.0, ids[2], "setup: the same Max");
    for x in [&mut kai, &mut lia, &mut max] {
        assert!(!try_join(&mut rex, x), "{} at once", x.name);
    }
    assert!(
        try_join(&mut rex, &mut ned),
        "Ned was in no guild: taken at once"
    );
    must(rex.skip(DAY_TICKS * 2 - 15 * 3_600));
    for x in [&mut kai, &mut lia, &mut max] {
        assert!(!try_join(&mut rex, x), "{} after 47 h", x.name);
    }
    must(rex.skip(15 * 7_200));
    for x in [&mut kai, &mut lia, &mut max] {
        assert!(try_join(&mut rex, x), "{} after 49 h", x.name);
    }
    assert_eq!(detail(&mut rex, rg).members.len(), 7);
    let _ = server;
}

/// The guild's and the master's points before and after the master killed one Aibatt, on a server with `keys`.
fn points_of_a_kill(keys: &[(&str, toml::Value)]) -> Option<((u32, u32), (u32, u32))> {
    let server = common::start_with(keys)?;
    let mut kai = must(Actor::spawn(&server, "Kai"));
    let mut lia = must(Actor::spawn(&server, "Lia"));
    let mut max = must(Actor::spawn(&server, "Max"));
    for a in [&mut kai, &mut lia, &mut max] {
        must(presets::apply(a, "merc30"));
    }
    let g = found(&mut kai, &mut lia, &mut max);
    let points = |a: &mut Actor<'_>| {
        let d = detail(a, g);
        let me = d.members.iter().find(|m| m.character == a.character);
        (d.row.pxp, me.unwrap().give_pxp)
    };
    must(presets::apply(&mut kai, "field"));
    gm(&mut kai, "/ok");
    let before = points(&mut kai);
    // `combat::kill` fails unless the monster died
    let (ids, _) = must(combat::spawn(&mut kai, "MI_AIBATT1", 1, false));
    must(combat::kill(&mut kai, ids[0]));
    must(kai.wait_ticks(5));
    Some((before, points(&mut kai)))
}

#[test]
fn kills_give_no_contribution() {
    let Some(retail) = points_of_a_kill(&[]) else {
        return;
    };
    assert_eq!(retail, ((0, 0), (0, 0)), "retail: no points for a kill");
    // the control: the same kill counts once the VS22 value is set, so the zero above is the default's
    let vs22 = [("gameplay.guild_kill_contri", toml::Value::Integer(25))];
    assert_eq!(
        points_of_a_kill(&vs22),
        Some(((0, 0), (25, 25))),
        "25 points a kill with the value set"
    );
}

#[test]
fn guild_house() {
    let Some(server) = common::start() else {
        return;
    };
    let mut gus = must(Actor::spawn(&server, "Gus"));
    let mut hal = must(Actor::spawn(&server, "Hal"));
    let mut ivy = must(Actor::spawn(&server, "Ivy"));
    for a in [&mut gus, &mut hal, &mut ivy] {
        must(presets::apply(a, "merc30"));
    }
    let g = found(&mut gus, &mut hal, &mut ivy);
    let mut more: Vec<Actor<'_>> = (0..9)
        .map(|i| must(Actor::spawn(&server, &format!("Gh{i}"))))
        .collect();
    for a in more.iter_mut().take(8) {
        join(&mut gus, a, g);
    }
    assert_eq!(detail(&mut gus, g).members.len(), 11, "setup: 11 members");
    let table = company();
    let level_up = |gus: &mut Actor<'_>, lv: usize| {
        let (pxp, pen, _) = table[lv - 1];
        let gem = "II_GEN_GEM_GEM_TWINKLESTONE";
        let per = gem_points(gem, 1);
        let want = pxp.div_ceil(per);
        let mut left = want;
        while left > 0 {
            let n = left.min(99);
            gm(gus, &format!("/ci {gem} {n}"));
            left -= n;
        }
        assert_eq!(
            count_of(gus, gem),
            i32::try_from(want).unwrap(),
            "setup: gems"
        );
        must(guild::contribute(gus, 0, true));
        assert_eq!(count_of(gus, gem), 0, "setup: gems given");
        set_gold(gus, u64::from(pen));
        must(guild::contribute(gus, i32::try_from(pen).unwrap(), false));
        assert_eq!(
            detail(gus, g).row.level as usize,
            lv,
            "setup: guild level {lv}"
        );
    };
    level_up(&mut gus, 2);

    let buy = |a: &mut Actor<'_>, want: &str| {
        let before = gold(a);
        let mark = a.log.len();
        must(guild::house_buy(a));
        let t = tids(a, mark);
        assert!(t.contains(&tid(a, want)), "{want}: {t:?}");
        if want != "TID_GAME_GUILDHOUSE_PURCHASE" {
            assert_eq!(gold(a), before, "{want}: nothing taken");
        }
    };
    for a in [&mut gus, &mut hal] {
        must(travel::to_npc(a, "MaFl_GUILDHOUSESALE"));
    }
    let mark = gus.log.len();
    must(guild::house_enter(&mut gus));
    assert!(
        tids(&gus, mark).contains(&tid(&gus, "TID_GAME_GUILDHOUSE_ENTER_HAVE")),
        "no house to enter"
    );
    set_gold(&mut gus, 100_000_000);
    buy(&mut hal, "TID_GAME_GUILDHOUSE_BUY_MASTER");
    buy(&mut gus, "TID_GAME_GUILDHOUSE_BUY_LEVEL");
    level_up(&mut gus, 3);
    set_gold(&mut gus, 100_000_000);
    buy(&mut gus, "TID_GAME_GUILDHOUSE_BUY_POPULATION");
    let mut last = more.pop().unwrap();
    join(&mut gus, &mut last, g);
    set_gold(&mut gus, 99_999_999);
    buy(&mut gus, "TID_GAME_GUILDHOUSE_BUY_EXPENSE");
    assert!(
        detail(&mut gus, g).house.is_none(),
        "no house after four refusals"
    );
    set_gold(&mut gus, 100_000_000);
    let hmark = hal.log.len();
    let bought_from = unix_now();
    buy(&mut gus, "TID_GAME_GUILDHOUSE_PURCHASE");
    let bought_to = unix_now();
    must(hal.drain());
    assert!(
        tids(&hal, hmark).contains(&tid(&hal, "TID_GAME_GUILDHOUSE_PURCHASE")),
        "every online member hears PURCHASE"
    );
    assert_eq!(gold(&mut gus), 0, "BUY_PENYA taken");
    let house = detail(&mut gus, g).house.expect("a house");
    eprintln!("bought: {house:?}");
    assert_eq!(house.days_left, Some(7), "seven days of upkeep");
    assert_eq!(
        (house.furniture_listed, house.furniture_installed),
        (1, 1),
        "the teleporter"
    );
    set_gold(&mut gus, 100_000_000);
    buy(&mut gus, "TID_GAME_GUILDHOUSE_BUY_HAVE");
    assert_eq!(gold(&mut gus), 100_000_000);

    // ---- entering: only at the guild house NPC ----
    let gh_world = must(gus.define("WI_GUILDHOUSE_SMALL"));
    gm(&mut gus, "/teleport 1 6925 2995");
    must(guild::house_enter(&mut gus));
    assert_eq!(must(gus.detail()).world, 1, "away from the NPC: silent");
    must(travel::to_npc(&mut gus, "MaFl_GUILDHOUSESALE"));
    let at_npc = must(gus.detail());
    must(guild::house_enter(&mut gus));
    must(gus.wait_ticks(5));
    let d = must(gus.detail());
    assert_eq!(
        (d.world, d.layer),
        (gh_world, i32::try_from(g.0).unwrap()),
        "inside"
    );

    // ---- furniture: listed by use, set up inside, its stat on every online member ----
    gm(&mut gus, &format!("/ci {BED} 1"));
    let bed = must(items::find(&gus, BED, Some(false)));
    let bed_id = must(gus.define(BED));
    assert_eq!(prop(BED, "dwDestParam1"), "DST_STR");
    let plus: u32 = prop(BED, "nAdjParamVal1").parse().unwrap();
    must(items::use_item(&mut gus, bed.obj_id));
    must(gus.wait_ticks(3));
    assert!(
        items::find(&gus, BED, Some(false)).is_err(),
        "listed: the item is gone"
    );
    assert_eq!(detail(&mut gus, g).house.unwrap().furniture_listed, 2);
    let plus = i32::try_from(plus).unwrap();
    let d = must(gus.detail());
    let info = |setup: bool| pb::GhFntrInfo {
        item_id: bed_id,
        setup,
        pos: Some(pb::Vec3 {
            x: d.x,
            y: 100.0,
            z: d.z,
        }),
        angle: 0.0,
        ctrl_obj_id: 0,
        expire_at: 0,
    };
    let next_expiry = |a: &mut Actor<'_>| {
        let house = detail(a, g).house.unwrap();
        house.next_furniture_expiry.map(|s| s.unix_ms / 1000)
    };
    let teleporter = must(gus.define(TELEPORTER));
    let teleporter_keep = next_expiry(&mut gus).expect("the teleporter's keep time runs");
    let week = 7 * 86_400;
    assert!(
        (bought_from + week - 1..=bought_to + week + 1).contains(&teleporter_keep),
        "the teleporter's keep time: {} s from the purchase, 7 days are {week}",
        teleporter_keep - bought_from
    );
    let (gm0, hm0) = (gus.log.len(), hal.log.len());
    let from = unix_now();
    must(guild::house_packet(&mut gus, GH_SETUP, 1, info(true)));
    let to = unix_now();
    assert_eq!(detail(&mut gus, g).house.unwrap().furniture_installed, 2);
    // the bed's keep time starts now and ends before the teleporter's
    let keep_secs = prop(BED, "dwAbilityMin").parse::<i64>().unwrap() * 60;
    let set_up = house_told(&gus, gm0, GH_SETUP);
    let &[(1, item, bed_keep)] = set_up.as_slice() else {
        panic!("one setup, of index 1: {set_up:?}");
    };
    assert_eq!(item, bed_id);
    assert!(
        (from + keep_secs - 1..=to + keep_secs + 1).contains(&bed_keep),
        "the bed's keep time: {} s, dwAbilityMin says {keep_secs}",
        bed_keep - from
    );
    assert!(bed_keep < teleporter_keep, "setup: the bed ends first");
    assert_eq!(next_expiry(&mut gus), Some(bed_keep), "the bed is next");
    assert_eq!(str_told(&mut gus, gm0), plus, "inside");
    assert_eq!(str_told(&mut hal, hm0), plus, "a member outside");
    let (gm1, hm1) = (gus.log.len(), hal.log.len());
    must(guild::house_packet(&mut gus, GH_REMOVE, 1, info(false)));
    assert_eq!(detail(&mut gus, g).house.unwrap().furniture_installed, 1);
    assert_eq!(str_told(&mut gus, gm1), -plus, "removed");
    assert_eq!(str_told(&mut hal, hm1), -plus);

    // ---- upkeep: under 35 days in all ----
    // half a day on (the test clock stands still between skips): 6.5 days left, so 29 more total 35 (refused,
    // `nTotalDays >= MAX_UPKEEP_DAY`) where a limit of 36 would take them
    must(gus.skip(DAY_TICKS / 2));
    let mark = gus.log.len();
    let upkeep = |days: u32| pb::GhFntrInfo {
        item_id: days,
        ..info(false)
    };
    must(guild::house_packet(&mut gus, GH_UPKEEP, 0, upkeep(29)));
    assert!(tids(&gus, mark).contains(&tid(&gus, "TID_GAME_GUILDHOUSE_TAX_MAX")));
    assert_eq!(gold(&mut gus), 100_000_000, "nothing paid");
    must(guild::house_packet(&mut gus, GH_UPKEEP, 0, upkeep(3)));
    assert_eq!(
        gold(&mut gus),
        100_000_000 - 3 * 2_400_000,
        "UPKEEP_DAY_PENYA_SMALL a day"
    );
    assert_eq!(detail(&mut gus, g).house.unwrap().days_left, Some(10));

    // ---- a rookie (powers 0): no upkeep (TAX_LEVEL), no list-up (INSIDE_INSTALL_LEVEL) ----
    set_gold(&mut hal, 10_000_000);
    let mark = hal.log.len();
    must(guild::house_packet(&mut hal, GH_UPKEEP, 0, upkeep(1)));
    assert!(tids(&hal, mark).contains(&tid(&hal, "TID_GAME_GUILDHOUSE_TAX_LEVEL")));
    assert_eq!(gold(&mut hal), 10_000_000, "a rookie pays nothing");
    assert_eq!(detail(&mut gus, g).house.unwrap().days_left, Some(10));
    gm(&mut hal, &format!("/ci {BED} 1"));
    let hbed = must(items::find(&hal, BED, Some(false)));
    let mark = hal.log.len();
    let _ = items::use_item(&mut hal, hbed.obj_id); // refused: a text
    must(hal.wait_ticks(3));
    assert!(
        tids(&hal, mark).contains(&tid(&hal, "TID_GAME_GUILDHOUSE_INSIDE_INSTALL_LEVEL")),
        "a rookie lists nothing: {:?}",
        tids(&hal, mark)
    );
    assert_eq!(count_of(&mut hal, BED), 1, "the rookie keeps the bed");
    assert_eq!(detail(&mut gus, g).house.unwrap().furniture_listed, 2);

    // ---- one power bit each: Hal's rank holds only the furniture, Ivy's only the upkeep ----
    // the ranks nobody of the two has hold both, so a server that reads another rank's bits lets them through
    let both = PF_GUILDHOUSE_FURNITURE | PF_GUILDHOUSE_UPKEEP;
    let power = [
        0xFF,
        both,
        PF_GUILDHOUSE_FURNITURE,
        PF_GUILDHOUSE_UPKEEP,
        both,
    ];
    must(guild::authority(&mut gus, power));
    must(guild::member_level(&mut gus, hal.character.0, 2));
    must(guild::member_level(&mut gus, ivy.character.0, 3));
    let d = detail(&mut gus, g);
    assert_eq!(d.powers, power, "setup: the powers");
    assert_eq!(
        (rank(&d, &hal), rank(&d, &ivy)),
        (Some(GuildRank::Captain), Some(GuildRank::Supporter)),
        "setup: the ranks"
    );
    let days = |gus: &mut Actor<'_>| detail(gus, g).house.unwrap().days_left;
    // Ivy pays a day from outside the house: only the furniture asks for being inside
    must(travel::to_npc(&mut ivy, "MaFl_GUILDHOUSESALE"));
    set_gold(&mut ivy, 10_000_000);
    must(guild::house_packet(&mut ivy, GH_UPKEEP, 0, upkeep(1)));
    assert_eq!(
        gold(&mut ivy),
        10_000_000 - 2_400_000,
        "GH_UPKEEP alone: a day paid"
    );
    assert_eq!(days(&mut gus), Some(11), "GH_UPKEEP alone: a day paid");
    // both inside, where the furniture is handled
    for a in [&mut hal, &mut ivy] {
        must(guild::house_enter(a));
        must(a.wait_ticks(5));
        assert_eq!(must(a.detail()).world, gh_world, "setup: {} inside", a.name);
    }
    let furniture = |gus: &mut Actor<'_>| {
        let h = detail(gus, g).house.unwrap();
        (h.furniture_listed, h.furniture_installed)
    };
    // Hal: lists a second bed, sets the first one up and takes it down again; no upkeep
    let _ = items::use_item(&mut hal, hbed.obj_id); // the bed and the list tell
    must(hal.wait_ticks(3));
    assert_eq!(count_of(&mut hal, BED), 0, "GH_FURNITURE alone: listed");
    assert_eq!(furniture(&mut gus), (3, 1), "GH_FURNITURE alone: listed");
    let mark = hal.log.len();
    must(guild::house_packet(&mut hal, GH_SETUP, 1, info(true)));
    assert_eq!(furniture(&mut gus), (3, 2), "GH_FURNITURE alone: set up");
    assert_eq!(
        house_told(&hal, mark, GH_SETUP),
        [(1, bed_id, bed_keep)],
        "half a day later the keep time still ends when the first setup said"
    );
    must(guild::house_packet(&mut hal, GH_REMOVE, 1, info(false)));
    assert_eq!(furniture(&mut gus), (3, 1), "GH_FURNITURE alone: removed");
    let mark = hal.log.len();
    must(guild::house_packet(&mut hal, GH_UPKEEP, 0, upkeep(1)));
    assert!(
        tids(&hal, mark).contains(&tid(&hal, "TID_GAME_GUILDHOUSE_TAX_LEVEL")),
        "GH_FURNITURE alone: no upkeep"
    );
    assert_eq!(gold(&mut hal), 10_000_000, "GH_FURNITURE alone: no upkeep");
    assert_eq!(days(&mut gus), Some(11), "GH_FURNITURE alone: no upkeep");
    // Ivy: lists nothing, sets nothing up, takes nothing down (the teleporter stands)
    gm(&mut ivy, &format!("/ci {BED} 1"));
    let ibed = must(items::find(&ivy, BED, Some(false)));
    let no_furniture = tid(&ivy, "TID_GAME_GUILDHOUSE_INSIDE_INSTALL_LEVEL");
    let mark = ivy.log.len();
    let _ = items::use_item(&mut ivy, ibed.obj_id); // refused: a text
    must(ivy.wait_ticks(3));
    assert!(
        tids(&ivy, mark).contains(&no_furniture),
        "GH_UPKEEP alone: lists nothing"
    );
    assert_eq!(count_of(&mut ivy, BED), 1, "GH_UPKEEP alone: keeps the bed");
    for (op, index, what) in [(GH_SETUP, 1, "sets up"), (GH_REMOVE, 0, "removes")] {
        let mark = ivy.log.len();
        must(guild::house_packet(
            &mut ivy,
            op,
            index,
            info(op == GH_SETUP),
        ));
        assert!(
            tids(&ivy, mark).contains(&no_furniture),
            "GH_UPKEEP alone: {what} nothing"
        );
        assert_eq!(
            furniture(&mut gus),
            (3, 1),
            "GH_UPKEEP alone: {what} nothing"
        );
    }
    for a in [&mut hal, &mut ivy] {
        must(guild::house_go_out(a));
        must(a.wait_ticks(5));
        assert_eq!(must(a.detail()).world, 1, "setup: {} outside", a.name);
    }

    // ---- out, and back by the comeback scroll (from Madrigal only) ----
    must(guild::house_go_out(&mut gus));
    must(gus.wait_ticks(5));
    let d = must(gus.detail());
    assert_eq!(d.world, 1, "out to Madrigal");
    assert!(
        (d.x - at_npc.x).abs() < 1.0 && (d.z - at_npc.z).abs() < 1.0,
        "back where he entered (SetMarkingPos): {} {} vs {} {}",
        d.x,
        d.z,
        at_npc.x,
        at_npc.z
    );
    // set up from outside the house: refused silently
    let gm2 = gus.log.len();
    must(guild::house_packet(&mut gus, GH_SETUP, 1, info(true)));
    assert_eq!(
        detail(&mut gus, g).house.unwrap().furniture_installed,
        1,
        "not from Madrigal"
    );
    assert_eq!(str_told(&mut gus, gm2), 0);
    gm(&mut gus, "/ci II_SYS_TICKET_GUILDHOUSE_COMEBACK01 2");
    let scroll = must(items::find(
        &gus,
        "II_SYS_TICKET_GUILDHOUSE_COMEBACK01",
        Some(false),
    ));
    must(items::use_item(&mut gus, scroll.obj_id));
    must(gus.wait_ticks(5));
    assert_eq!(
        must(gus.detail()).world,
        gh_world,
        "the scroll takes him in"
    );
    assert_eq!(
        count_of(&mut gus, "II_SYS_TICKET_GUILDHOUSE_COMEBACK01"),
        1,
        "one scroll used"
    );
    let scroll = must(items::find(
        &gus,
        "II_SYS_TICKET_GUILDHOUSE_COMEBACK01",
        Some(false),
    ));
    let mark = gus.log.len();
    let _ = items::use_item(&mut gus, scroll.obj_id); // refused: a text
    must(gus.wait_ticks(5));
    assert!(
        tids(&gus, mark).contains(&tid(&gus, "TID_GAME_GUILDHOUSE_COMEBACK_ERROR01")),
        "the scroll outside Madrigal: {:?}",
        tids(&gus, mark)
    );
    assert_eq!(
        count_of(&mut gus, "II_SYS_TICKET_GUILDHOUSE_COMEBACK01"),
        1,
        "kept"
    );
    must(guild::house_go_out(&mut gus));
    must(gus.wait_ticks(5));
    let d = must(gus.detail());
    assert_eq!(d.world, 1);
    assert!(
        (d.x - 6968.0).abs() < 1.0 && (d.z - 3328.8).abs() < 1.0,
        "the scroll's marking position: {} {}",
        d.x,
        d.z
    );

    // ---- expiry: the upkeep runs out ----
    must(travel::to_npc(&mut gus, "MaFl_GUILDHOUSESALE"));
    must(guild::house_enter(&mut gus));
    must(gus.wait_ticks(5));
    let hm2 = hal.log.len();
    must(guild::house_packet(&mut gus, GH_SETUP, 1, info(true)));
    assert_eq!(str_told(&mut hal, hm2), plus, "set up again");
    let hm3 = hal.log.len();
    must(guild::house_go_out(&mut gus));
    must(gus.wait_ticks(5));
    // 10.5 days of upkeep were left. The keep times of the bed (1 day) and the teleporter (7 days) ran out too: stop
    // at the FIRST pass, which drops one piece (the teleporter: first in the list, though the bed's time ended days
    // before) and then expires the house, so the stat is taken off by the expiry and not by a later list drop of the bed
    assert_eq!(next_expiry(&mut gus), Some(bed_keep), "the bed is next");
    let xmark = gus.log.len();
    must(gus.skip(DAY_TICKS * 11));
    let mut house = detail(&mut gus, g).house.expect("the house");
    for _ in 0..40 {
        if house.expired {
            break;
        }
        must(gus.fast_forward(5));
        house = detail(&mut gus, g).house.expect("the house stays, expired");
    }
    must(hal.drain());
    eprintln!("expired: {house:?}");
    assert!(house.expired);
    assert_eq!(
        (house.furniture_listed, house.furniture_installed),
        (2, 0),
        "ExpiredGuildHouse uninstalls the bed (still listed: the teleporter left first)"
    );
    assert_eq!(
        house_told(&gus, xmark, GH_LISTDROP),
        [(0, teleporter, teleporter_keep)],
        "the first pass drops the teleporter, and only it"
    );
    assert_eq!(
        house.next_furniture_expiry.map(|s| s.unix_ms / 1000),
        Some(bed_keep),
        "the bed that was set up is still listed"
    );
    assert_eq!(str_told(&mut hal, hm3), -plus, "its stat gone");
    // the next pass drops that bed; Hal's was never set up, so no keep time runs and it stays
    let xmark = gus.log.len();
    must(gus.fast_forward(15 * 30));
    assert_eq!(
        house_told(&gus, xmark, GH_LISTDROP),
        [(0, bed_id, bed_keep)],
        "then the bed that was set up, and nothing after it"
    );
    assert_eq!(furniture(&mut gus), (1, 0), "the bed never set up stays");
    assert_eq!(next_expiry(&mut gus), None, "no keep time runs");
    let mark = gus.log.len();
    must(guild::house_enter(&mut gus));
    assert!(tids(&gus, mark).contains(&tid(&gus, "TID_GAME_GUILDHOUSE_EXPIRATION")));
    assert_eq!(must(gus.detail()).world, 1);
    let _ = server;
}

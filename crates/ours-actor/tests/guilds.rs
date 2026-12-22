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
//! - **Authority** (`OnGuildAuthority`, `:1527`): the master writes `m_adwPower[5]`.
//! - **Ranks** (`OnGuildMemberLv`, `:1441`): `pMember1->m_nMemberLv >= nMemberLv` -> `TID_GAME_GUILDWARRANTREGOVER`;
//!   `!IsCmdCap( pMember1->m_nMemberLv, PF_MEMBERLEVEL )` -> `TID_GAME_GUILDAPPNOTWARRANT`; else the rank is set.
//! - **Leaving / kicks** (`OnRemoveGuildMember`, `:1357`): another member's id by a non-master ->
//!   `TID_GAME_COMLEAVENOKINGPIN`; the master's own id -> `TID_GAME_COMLEAVEKINGPIN`; else removed, and the removed
//!   player's `m_tGuildMember = now + CTimeSpan( 2, 0, 0, 0 )` (two days before any guild takes him).
//! - **Contributions** (`CDPSrvr::OnGuildContribution`, `DPSrvr.cpp:1808`): `nGold > 0`: more than held ->
//!   `TID_GAME_GUILDNOTENGGOLD`; else every usable `IK3_GEM` stack in the bag goes, worth `(dwItemLV + 1) / 2 *
//!   m_nItemNum` points. `CGuild::AddContribution` (`_Common/guild.cpp:582`): when the pool reaches BOTH the next
//!   level's points and penya (`expTable.inc` `expCompanyTest`), both are taken off and the level rises (an `if`:
//!   one level per contribution). VS19 has no `__GUILD_RATE` (VS22's `ServerCommon.h:162` adds a divisor 200):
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
//!   `TID_GAME_GUILDHOUSE_TAX_MAX`, else `days * 2,400,000` penya. The database's pass (`ProcessExpired`, `:1467`)
//!   expires a house whose upkeep ran out (`ExpiredGuildHouse`: installed furniture removed, upkeep 0).
//!
//! Upstream's FIXes kept (not retail, accepted): the guild bank's put and take need the window open (VR-016;
//! retail checks only the banker's distance), the guild house purchase needs the sale NPC near (VR-012; retail's
//! `OnBuyGuildHouse` has no NPC check), and a dialog key the NPC did not offer is not answered (so Helena is driven
//! through what `#init` offers, as the client would).
//!
//! Stand-ins, named: `/bq` + `/eq QUEST_CREGUILD` (the guild quest itself is the quest sweep's), `/gg`, `/ci`
//! (gems, furniture, the scroll), `Actor::skip` (the two days, the upkeep). Not covered: guild war, the siege
//! (Guild Combat: its own event flow, with item 28), guild quests (`QUEST_WARMON_*` needs `IsWormonServer`), rank
//! caps (5 / 10 / 20), the member cap by level, nicknames, logo / cloak, the notice, votes, salaries, the bank
//! log, a full guild bank, the rest points, the `INSTALL_KIND` / `FUR_INSTALL_LEVEL` refusals, furniture expiry.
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
const PF_INVITATION: u32 = 0x04;
/// `GUILDHOUSE_PCKTTYPE_*` (`_Common/GuildHouse.h`).
const GH_SETUP: i32 = 2;
const GH_REMOVE: i32 = 3;
const GH_UPKEEP: i32 = 6;
/// The furniture: a bed with `DST_STR` +10 (`propItem.txt`, read below).
const BED: &str = "II_GHOU_FUR_BED_WOOD01";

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
    for a in [
        &mut leo, &mut ann, &mut bob, &mut cid, &mut dee, &mut eve, &mut fay,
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
    must(guild::set_name(&mut leo, "Ravens"));
    let d = detail(&mut leo, g);
    assert!(
        d.row.named && d.row.name == "Ravens",
        "named: {:?}",
        d.row.name
    );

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
    must(party::leave(&mut cid));

    // ---- the rejoin cooldown: two days ----
    let notinclude = tid(&leo, "TID_GAME_GUILDNOTINCLUDE");
    let try_rejoin = |leo: &mut Actor<'_>, bob: &mut Actor<'_>| -> bool {
        let mark = bob.log.len();
        let lmark = leo.log.len();
        must(guild::invite(leo, bob.obj_id));
        assert!(invited(bob, mark, leo), "the invite itself is allowed");
        must(guild::accept(bob, leo.character.0));
        must(leo.drain());
        let joined = guild_of(leo, bob.character.0).is_some();
        if !joined {
            assert!(tids(bob, mark).contains(&notinclude), "Bob told");
            assert!(tids(leo, lmark).contains(&notinclude), "the inviter told");
        }
        joined
    };
    for x in [&mut bob, &mut cid] {
        assert!(
            !try_rejoin(&mut leo, x),
            "{} at once (left / kicked)",
            x.name
        );
    }
    must(leo.skip(DAY_TICKS * 2 - 15 * 3_600));
    for x in [&mut bob, &mut cid] {
        assert!(!try_rejoin(&mut leo, x), "{} after 47 h", x.name);
    }
    must(leo.skip(15 * 7_200));
    for x in [&mut bob, &mut cid] {
        assert!(try_rejoin(&mut leo, x), "{} after 49 h", x.name);
    }
    assert_eq!(rank(&detail(&mut leo, g), &bob), Some(GuildRank::Rookie));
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
    must(guild::contribute(
        &mut kai,
        i32::try_from(pen2).unwrap(),
        false,
    ));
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

    // ---- the bank: only at a guild banker; items in, out by PF_ITEM; penya out by PF_PENYA ----
    let ware = "II_GEN_GEM_GEM_PALIN";
    gm(&mut kai, &format!("/ci {ware} 5"));
    let held = must(items::find(&kai, ware, Some(false)));
    assert_eq!(held.num, 5, "setup");
    gm(&mut kai, "/teleport 1 6925 2995");
    let window = |a: &mut Actor<'_>| {
        let mark = a.log.len();
        must(guild::bank_open(a));
        assert!(
            a.log[mark..]
                .iter()
                .any(|e| matches!(e.msg, Msg::GuildBankWndNtf(_))),
            "setup: {}'s guild bank window open",
            a.name
        );
    };
    window(&mut kai);
    must(guild::bank_put(&mut kai, held.obj_id, 3));
    assert_eq!(count_of(&mut kai, ware), 5, "away from a banker: silent");
    for a in [&mut kai, &mut lia] {
        must(travel::to_npc(a, "MaFl_Juria"));
    }
    window(&mut lia);
    let mark = kai.log.len();
    must(guild::bank_put(&mut kai, held.obj_id, 3));
    let bank_id = kai.log[mark..]
        .iter()
        .find_map(|e| match &e.msg {
            Msg::PutItemGuildBankNtf(n) => n.item.as_ref().map(|i| i.obj_id),
            _ => None,
        })
        .expect("PutItemGuildBankNtf");
    assert_eq!(count_of(&mut kai, ware), 2);
    let banked = |d: &GuildDetail| -> i32 {
        d.bank
            .items
            .iter()
            .filter(|i| i.obj_id == bank_id)
            .map(|i| i.num)
            .sum()
    };
    assert_eq!(banked(&detail(&mut kai, g)), 3);
    must(guild::bank_get(&mut lia, bank_id, 3, 1));
    assert_eq!(
        count_of(&mut lia, ware),
        0,
        "a rookie (no PF_ITEM) takes nothing"
    );
    assert_eq!(banked(&detail(&mut kai, g)), 3);
    must(guild::bank_get(&mut kai, bank_id, 3, 1));
    assert_eq!(count_of(&mut kai, ware), 5, "the master takes it back");
    assert_eq!(banked(&detail(&mut kai, g)), 0);

    must(guild::contribute(&mut kai, 1_000, false));
    assert_eq!(gold(&mut kai), 0);
    assert_eq!(detail(&mut kai, g).row.gold, 1_000);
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
        i32::try_from(pen2).unwrap() + 1_000 - 500,
        "DecrementMemberContribution"
    );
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
    buy(&mut gus, "TID_GAME_GUILDHOUSE_PURCHASE");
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
    let (gm0, hm0) = (gus.log.len(), hal.log.len());
    must(guild::house_packet(&mut gus, GH_SETUP, 1, info(true)));
    assert_eq!(detail(&mut gus, g).house.unwrap().furniture_installed, 2);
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
    // the bed's own keep time (1 day) ran out too: stop at the FIRST pass that expires the house (the pass drops
    // the first expired entry, the teleporter, then expires the house), so the stat is taken off by the expiry and
    // not by a later list drop of the bed
    must(gus.skip(DAY_TICKS * 10 + 15 * 600));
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
        (1, 0),
        "ExpiredGuildHouse uninstalls the bed (still listed: the teleporter left first)"
    );
    assert_eq!(str_told(&mut hal, hm3), -plus, "its stat gone");
    let mark = gus.log.len();
    must(guild::house_enter(&mut gus));
    assert!(tids(&gus, mark).contains(&tid(&gus, "TID_GAME_GUILDHOUSE_EXPIRATION")));
    assert_eq!(must(gus.detail()).world, 1);
    let _ = server;
}

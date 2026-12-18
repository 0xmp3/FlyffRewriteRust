//! Guild setups shared by the guild tests (`guild_war.rs`; the siege next): a guild founded the retail way at Helena,
//! members joined by invite, levels reached by contributions against `expTable.inc` `expCompanyTest`. Expectations
//! are read from the Resource here (`WorldDialog.txt`, `expTable.inc`, `propItem.txt`), never from upstream's port;
//! upstream's admin `GuildDetail` is read as the SUBJECT. (`guilds.rs`, item 13, keeps its own copies.)

use super::must;
use flyff_common::GuildId;
use flyff_game::admin::queries::guilds::GuildDetail;
use flyff_game::social::guild::GuildRank;
use flyff_proto::pb::dialog_op::Op;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{guild, npc, party, travel};

fn resource() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19"))
}

/// `WorldDialog.txt`: the dialog lines by id (0-based; `Say( 752 )` is line index 752).
pub fn dialog() -> Vec<String> {
    let b = std::fs::read(resource().join("WorldDialog.txt")).unwrap();
    String::from_utf8_lossy(&b)
        .lines()
        .map(|l| l.trim_end_matches('\r').to_owned())
        .collect()
}

/// `expTable.inc` `expCompanyTest`: row `i` = level `i + 1`: (points, penya, max members).
pub fn company() -> Vec<(u32, u32, u32)> {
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
pub fn prop(item: &str, col: &str) -> String {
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

/// A gem stack's worth in points (`CDPSrvr::OnGuildContribution`): `(dwItemLV + 1) / 2 * n`.
#[allow(clippy::manual_div_ceil)] // retail's own form
pub fn gem_points(item: &str, n: u32) -> u32 {
    let lv: u32 = prop(item, "dwItemLV").parse().unwrap();
    assert_eq!(prop(item, "dwItemKind3"), "IK3_GEM", "{item} is a gem");
    (lv + 1) / 2 * n
}

/// The defined texts `a` got since `mark`.
pub fn tids(a: &Actor<'_>, mark: usize) -> Vec<u32> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::DefinedText(t) => Some(t.tid as u32),
            _ => None,
        })
        .collect()
}

/// A define's value by name, from the loaded data (names only).
pub fn tid(a: &Actor<'_>, name: &str) -> u32 {
    must(a.define(name))
}

pub fn gold(a: &mut Actor<'_>) -> u64 {
    must(a.inventory()).gold
}

pub fn gm(a: &mut Actor<'_>, line: &str) {
    must(a.gm(line));
}

/// Sets the actor's penya to exactly `n` (a `/gg` that lands where asked, asserted).
pub fn set_gold(a: &mut Actor<'_>, n: u64) {
    let have = gold(a);
    let delta = i64::try_from(n).unwrap() - i64::try_from(have).unwrap();
    if delta != 0 {
        gm(a, &format!("/gg {delta}"));
    }
    assert_eq!(gold(a), n, "setup: {} has {n} penya", a.name);
}

/// How many of `item` the server holds in `a`'s bag.
pub fn count_of(a: &mut Actor<'_>, item: &str) -> i32 {
    let id = must(a.define(item));
    must(a.inventory())
        .items
        .iter()
        .filter(|i| i.item_id == id)
        .map(|i| i.num)
        .sum()
}

pub fn guild_of(a: &mut Actor<'_>, c: u32) -> Option<GuildId> {
    must(guild::of(a, c))
}

pub fn detail(a: &mut Actor<'_>, g: GuildId) -> GuildDetail {
    must(guild::detail(a, g))
}

pub fn rank(d: &GuildDetail, who: &Actor<'_>) -> Option<GuildRank> {
    d.members
        .iter()
        .find(|m| m.character == who.character)
        .map(|m| m.rank)
}

/// Whether `a` was told of a guild invite by `inviter` since `mark`.
pub fn invited(a: &mut Actor<'_>, mark: usize, inviter: &Actor<'_>) -> bool {
    must(a.drain());
    a.log[mark..]
        .iter()
        .any(|e| matches!(&e.msg, Msg::GuildInviteNtf(n) if n.id_inviter == inviter.character.0))
}

/// `inviter` invites `who`, who accepts; asserts `who` is a member after.
pub fn join(inviter: &mut Actor<'_>, who: &mut Actor<'_>, g: GuildId) {
    let mark = who.log.len();
    must(guild::invite(inviter, who.obj_id));
    assert!(invited(who, mark, inviter), "{} got no invite", who.name);
    must(guild::accept(who, inviter.character.0));
    assert_eq!(
        guild_of(inviter, who.character.0),
        Some(g),
        "setup: {} joined",
        who.name
    );
}

/// Forms a party of `leader` and `members` (the leader invites).
pub fn party_of<'s>(leader: &mut Actor<'s>, members: &mut [&mut Actor<'s>]) {
    for m in members.iter_mut() {
        must(party::invite(leader, m.character.0));
        must(m.drain());
        must(party::accept(m, leader.character.0));
    }
}

/// A guild founded the retail way (`masa_helena_1` / `_865`: `QUEST_CREGUILD` done by GM, 3,000,000 penya, a party
/// of three, "Create Guild" as `#init` offers it), named `name`; the party is left again (a party changes duels).
/// Returns its id; `leader` is the master, `a` and `b` rookies.
pub fn found<'s>(
    leader: &mut Actor<'s>,
    a: &mut Actor<'s>,
    b: &mut Actor<'s>,
    name: &str,
) -> GuildId {
    let lines = dialog();
    let q = must(leader.define("QUEST_CREGUILD"));
    gm(leader, &format!("/bq {q}"));
    gm(leader, &format!("/eq {q}"));
    set_gold(leader, 3_000_000);
    party_of(leader, &mut [a, b]);
    let r = must(travel::to_npc(leader, "MaSa_Helena"));
    let npc_id = travel::npc_of(&r);
    let mark = leader.log.len();
    must(npc::talk(leader, npc_id, "", 0, 0));
    let offered = leader.log[mark..].iter().any(|e| match &e.msg {
        Msg::DialogOps(d) => d
            .ops
            .iter()
            .any(|o| matches!(&o.op, Some(Op::AddKey(k)) if k.key == lines[865])),
        _ => false,
    });
    assert!(
        offered,
        "setup: Helena offers Create Guild to {}",
        leader.name
    );
    must(npc::talk(leader, npc_id, &lines[865], 0, 0));
    let leader_c = leader.character.0;
    let g = guild_of(leader, leader_c).expect("setup: a guild");
    must(guild::set_name(leader, name));
    let d = detail(leader, g);
    assert!(d.row.named && d.row.name == name, "setup: named {name}");
    assert_eq!(rank(&d, leader), Some(GuildRank::Master));
    for m in [a, b] {
        must(party::leave(m));
    }
    must(leader.drain());
    g
}

/// The gem the setups contribute: level 135, worth `(135 + 1) / 2` = 68 points a piece (guild level 20 needs
/// 717,178 points in all; the 1-point Twinklestone would take 7,000 GM lines a guild).
pub const GEM: &str = "II_GEN_GEM_GEM_DEVILPIECE";

/// The master raises guild `g` by ONE level to `lv` (`CGuild::AddContribution`: one level per contribution, when
/// the pool reaches both the points and the penya of `expCompanyTest` row `lv`): gems for the points, then the
/// penya. Asserted.
pub fn level_up(master: &mut Actor<'_>, g: GuildId, lv: usize) {
    let (pxp, pen, _) = company()[lv - 1];
    let gem = GEM;
    let per = gem_points(gem, 1);
    let have = detail(master, g).row.pxp;
    let want = pxp.saturating_sub(have).div_ceil(per);
    let mut left = want;
    while left > 0 {
        let n = left.min(99);
        gm(master, &format!("/ci {gem} {n}"));
        left -= n;
    }
    assert_eq!(
        count_of(master, gem),
        i32::try_from(want).unwrap(),
        "setup: gems"
    );
    if want > 0 {
        must(guild::contribute(master, 0, true));
        assert_eq!(count_of(master, gem), 0, "setup: gems given");
    }
    set_gold(master, u64::from(pen));
    must(guild::contribute(
        master,
        i32::try_from(pen).unwrap(),
        false,
    ));
    assert_eq!(
        detail(master, g).row.level as usize,
        lv,
        "setup: guild level {lv}"
    );
}

/// [`level_up`] level by level until `g` is at `lv`.
pub fn level_to(master: &mut Actor<'_>, g: GuildId, lv: usize) {
    let now = detail(master, g).row.level as usize;
    for l in now + 1..=lv {
        level_up(master, g, l);
    }
}

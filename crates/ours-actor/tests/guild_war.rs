//! Guild war (test coverage plan, item 33, first half; issue #15): declare / accept with every refusal, what a war
//! locks, the war's combat rules, deaths, surrenders, the truce, the end by a master's death, by surrender and by the
//! two-hour timeout, and the win points. Every expectation is written from retail V15's C++ (VS19 `Source`, quoted
//! below) and from Resource files read by `common::guild`, never from upstream's port (`flyff-game/src/social/guild/
//! war/*`, `combat/pvp/*`); upstream's admin `GuildDetail` is read as the SUBJECT.
//!
//! Retail:
//! - **Declare** (`CDPCacheSrvr::OnDeclWar`, `CORESERVER/DPCacheSrvr.cpp:2426`), in order: no guild
//!   `TID_GAME_COMNOHAVECOM`; not the master `TID_GAME_COMDELNOTKINGPIN`; `pDecl->m_nLevel < 6`
//!   `TID_GAME_GUILDWARREQLV6`; `pDecl->GetWar()` `TID_GAME_GUILDWARSTILLNOWAR`; no guild of that name
//!   `TID_GAME_GUILDWARNOTHINGGUILD`; `pAcpt->m_nLevel < 6` `TID_GAME_GUILDWAROHTERLV6`; its master offline
//!   `TID_GAME_GUILDWARMASTEROFF`; `pAcpt->GetSize() < 10` `TID_GAME_GUILDWARMEMBER10`; `pAcpt->GetWar()`
//!   `TID_GAME_GUILDWAROTHERWAR`; else `SendDeclWar( idDecl, szMaster )` to the target master only. (The level and
//!   size checks are `#ifndef __INTERNALSERVER`: live servers.)
//! - **Accept** (`OnAcptWar`, `:2503`): no guild `COMNOHAVECOM`; not the master `COMDELNOTKINGPIN`; own guild at war
//!   `TID_GAME_GUILDWARNOREQUEST`; the declaring guild missing `TID_GAME_GUILDWARNOFINDGUILD`; its master offline
//!   `GUILDWARMASTEROFF`; it is at war `GUILDWAROTHERWAR`; else a `CGuildWar` (`m_Decl.nSize` / `m_Acpt.nSize` =
//!   the sizes NOW, `m_time` now), `SendAcptWar( idWar, idDecl, idAcpt )` to `DPID_ALLPLAYERS`, and the world's
//!   `OnAcptWar` (`WORLDSERVER/DPCoreClient.cpp:2091`) `AddSetWar( pUser, idWar )` for every online member.
//! - **The locks** while `pGuild->GetWar()`: dissolving `TID_GAME_GUILDWARNODISMISS` (`OnDestroyGuild`, `:1217`), an
//!   invite `TID_GAME_GUILDWARNOMEMBER` (`CDPSrvr::InviteCompany`, `WORLDSERVER/DPSrvr.cpp:9845`), accepting an
//!   invite `TID_GAME_GUILDWARNOINVATE` (`OnAddGuildMember`, `:1298`), leaving / kicking, ranks, authority, classes
//!   and a new master `TID_GAME_GUILDWARNOMEMBER` (`:1383`, `:1467`, `:1546`, `:1666`, `:1744`), the logo
//!   `TID_GAME_GUILDWARNOLOGO` (`CDPCoreSrvr::OnGuildLogo`, `CORESERVER/DPCoreSrvr.cpp:1889`).
//! - **Combat** (`_Common/MoverAttack.cpp`): `GetHitType` answers `HITTYPE_WAR` for `IsWarTarget` (`:1972`: the
//!   event `EVE_GUILDWAR`, the same war id, different guilds) BEFORE the region test, so two enemies fight in a
//!   town; then `if( g_eLocal.GetState( EVE_GUILDWAR ) ) if( m_idWar > 0 || pMover->m_idWar > 0 ) return
//!   HITTYPE_FAIL;` (`:1870`): a fighter can neither PK nor be PK'd. A duel request runs `IsPVPInspection( .., 1 )`
//!   (`_Common/Mover.cpp:6723`) -> `IsPVPInspectionBase`: `m_idWar > 0` returns 1 -> `TID_PK_SAFETY_NO`.
//! - **A death** (`CMover::SubPVP` -> `GetPVPCase`, `Mover.cpp:5735`: the same war -> `PVP_MODE_GUILDWAR` ->
//!   `SubWar`, no `SubPK`; `DoDie` `:5147`: any mode but `PVP_MODE_PK` sets `m_bLastPK = TRUE`, so the death costs
//!   no EXP (`SubDieDecExp`, `:7171`)). The core (`CDPCoreSrvr::OnWarDead`, `DPCoreSrvr.cpp:1623`): the victim a
//!   master -> `Result( .., (int)bDecl )` (the declarer's master: `WR_ACPT_GN`, the acceptor's: `WR_DECL_GN`); else
//!   his side's `nDead++` and `SendWarDead( idWar, name, bDecl )` to the online members of both guilds.
//! - **Surrender** (`OnSurrender`, `DPCacheSrvr.cpp:2275`): no war `TID_GAME_GUILDWARNOETC`; else the member's and
//!   his side's `nSurrender++`, `SendSurrender` to both guilds, `m_idWar = 0`; the master, or `nSurrender * 100 /
//!   nSize > 70`, ends the war for the other side (`WR_ACPT_SR` / `WR_DECL_SR`).
//! - **Truce** (`OnQueryTruce`, `:2360`): the master of a guild at war, the enemy master online ->
//!   `SendQueryTruce` to him (anybody else: nothing). `OnAcptTruce` (`:2402`) -> `WR_TRUCE`.
//! - **The timeout** (`CGuildWar::Process`, `_Common/guildwar.cpp:64`, from the once-a-second `1SEC_Process`,
//!   `WORLDSERVER/ThreadMng.cpp:462`): `GetEndTime() < time` with `GetEndTime() = m_time + CTimeSpan( 0, 2, 0, 0 )`
//!   (live servers) -> `OnWarTimeout` (`DPCoreSrvr.cpp:1701`): more master absence loses (`WR_ACPT_AB` /
//!   `WR_DECL_AB`), equal: more deaths loses (`WR_ACPT_DD` / `WR_DECL_DD`), equal: `WR_DRAW`. Each pass with a
//!   master not online sends `SendWarMasterAbsent`: one `nAbsent` per second.
//! - **The points** (`CGuildWarMng::Result`, `guildwar.cpp:165`), for `nType < WR_TRUCE`: the winner gains `(int)(
//!   W + (float)( 10 + W ) / (float)( ( (float)( W + 4 ) / (float)( L + 1 ) ) * 0.05 ) + 1 )`, at most `(int)( (
//!   10 + W * 0.05 ) * 5 )`, and a win; the loser loses `(int)( 10 + L * 0.02 )` (not below 0) and gets a loss; then
//!   every member's `m_idWar = 0` and `AddSetWar( pUser, 0 )`, `SendWarEnd( idWar, nWptDecl, nWptAcpt, nType )` to
//!   everybody. A truce and a draw change no points.
//! - **A member logging in** during a war gets the war (`CUser::AddMyGuildWar`, `WORLDSERVER/User.cpp:332`).
//!
//! The server runs retail's `WorldServer.ini` tokens (`18`, `PK`, `PKCOST`, `GUILDWAR`; `events.pk` / `pk_cost` are
//! off by default upstream, B112): `start_retail`.
//!
//! Upstream's FIXes kept (not retail, accepted): an accept needs a LIVE declaration from the current master of that
//! guild (VR-043), so an accept naming a missing guild is silent (retail `GUILDWARNOFINDGUILD`), and a truce accept
//! needs a live request of the enemy master (retail's `OnAcptTruce` ended the war for ANY member who sent it);
//! declarations and truce requests live `gameplay.invite_ttl_s` (60 s) and a logout drops them, so an accept after
//! the declaring master logged out is silent too (retail `GUILDWARMASTEROFF`: B122, open, the user's call).
//! Fixed with this test: B121, the timeout came at exactly two hours, a second before retail's strict `<`.
//!
//! Stand-ins, named: `/bq` + `/eq QUEST_CREGUILD`, `/gg`, `/ci` (gems), `/ok` (one-hit kills), `/teleport`,
//! `/kill` (the EXP control), `Actor::skip` (the two hours), `Actor::fast_forward` (seconds of absence). Not covered:
//! a declaration on the own guild and an accept of the own guild (both silent: the own guild never has 10 members
//! and a live declaration here), a truce request with the enemy master offline (silent), the nickname lock
//! (`OnGuildNickName` asks guild level 10 first), the war's 10 s `SetPKTargetLimit` (a seam in
//! upstream; the C++ tree does not define it), the absence counter as the client sees it at login (retail's world
//! copy never counts it), a war over a server restart, the war world `WI_WORLD_GUILDWAR` (that is the siege).
//!
//! Breaks (`tools/breaks.py` sets `war_decl`, `war_kill`, `war_time`): 44 / 45 red at their check. The green one,
//! a second surrender counted, cannot be observed: upstream refuses it twice (the player's war flag is already 0,
//! then `fights`), the second check is never reached.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^guild_war::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::guild::{detail, found, gm, guild_of, invited, join, level_to, rank, tid, tids};
use common::must;
use flyff_common::GuildId;
use flyff_common::UnixMs;
use flyff_game::social::guild::GuildRank;
use flyff_game::tick::WallClockSource;
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as Out;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::systems::{combat, exchange, guild, presets, stats};
use ours_actor::{Actor, Failure, Report};
use ours_testkit::TestServer;

/// Ticks a second.
const TPS: u64 = 15;
/// `GetEndTime()`: two hours (live servers).
const WAR_S: u64 = 2 * 3600;
/// `WR_*` (`_Common/guildwar.h:27`), in the enum's order.
const WR_DECL_GN: i32 = 0;
const WR_ACPT_GN: i32 = 1;
const WR_DECL_SR: i32 = 2;
const WR_ACPT_SR: i32 = 3;
const WR_DECL_AB: i32 = 4;
const WR_DECL_DD: i32 = 6;
const WR_TRUCE: i32 = 8;
const WR_DRAW: i32 = 9;
/// Where the merc30 preset stands: Flaris, a safe town region.
const TOWN: &str = "/teleport 1 6968 3328";
/// The Aibatt field south of Flaris (the merc30field preset): PK is allowed there.
const FIELD: &str = "/teleport 1 6922 2942";

/// The test server with retail's `WorldServer.ini` PK tokens (B112); `GUILDWAR` and `18` are upstream's defaults.
fn start_retail() -> Option<TestServer> {
    common::start_with(&[
        ("events.pk", toml::Value::Boolean(true)),
        ("events.pk_cost", toml::Value::Boolean(true)),
    ])
}

fn spawn<'h>(server: &'h TestServer, name: &str) -> Actor<'h> {
    let mut a = must(Actor::spawn(server, name));
    must(presets::apply(&mut a, "merc30"));
    a
}

/// `CGuildWarMng::Result`'s points, written from the C++ (single precision except the `* 0.05` / `* 0.02` doubles):
/// `(winner after, loser after)`.
fn retail_points(w: i32, l: i32) -> (i32, i32) {
    let (raw, cap) = retail_gain(w, l);
    let loss = (10.0 + f64::from(l) * 0.02) as i32;
    (w + raw.min(cap), (l - loss).max(0))
}

/// The winner's `nWinPoint` and `nMaxWinPoint` (`guildwar.cpp:199-200`).
fn retail_gain(w: i32, l: i32) -> (i32, i32) {
    let ratio = (((w + 4) as f32 / (l + 1) as f32) as f64 * 0.05) as f32;
    let raw = (w as f32 + (10 + w) as f32 / ratio + 1.0f32) as i32;
    let cap = ((10.0 + f64::from(w) * 0.05) * 5.0) as i32;
    (raw, cap)
}

/// Sends a request and asserts `a` was told `want` (by name) since.
fn refused<'s>(
    a: &mut Actor<'s>,
    want: &str,
    f: impl FnOnce(&mut Actor<'s>) -> Result<Report, Failure>,
) {
    let mark = a.log.len();
    must(f(a));
    let t = tids(a, mark);
    assert!(
        t.contains(&tid(a, want)),
        "{}: {want} expected, got {t:?}",
        a.name
    );
}

/// The messages `a` got since `mark`, picked by `f`.
fn got<T>(a: &mut Actor<'_>, mark: usize, f: impl Fn(&Msg) -> Option<T>) -> Vec<T> {
    must(a.drain());
    a.log[mark..].iter().filter_map(|e| f(&e.msg)).collect()
}

fn decls(a: &mut Actor<'_>, mark: usize) -> Vec<(u32, String)> {
    got(a, mark, |m| match m {
        Msg::DeclGuildWarNtf(n) => Some((n.id_decl_guild, n.master_name.clone())),
        _ => None,
    })
}

fn ends(a: &mut Actor<'_>, mark: usize) -> Vec<(u32, i32, i32, i32)> {
    got(a, mark, |m| match m {
        Msg::WarEnd(n) => Some((n.id_war, n.points_decl, n.points_acpt, n.result)),
        _ => None,
    })
}

fn deads(a: &mut Actor<'_>, mark: usize) -> Vec<(u32, String, bool)> {
    got(a, mark, |m| match m {
        Msg::WarDead(n) => Some((n.id_war, n.player_name.clone(), n.decl)),
        _ => None,
    })
}

fn surrenders(a: &mut Actor<'_>, mark: usize) -> Vec<(u32, u32, String, bool)> {
    got(a, mark, |m| match m {
        Msg::SurrenderNtf(n) => Some((n.id_war, n.id_player, n.name.clone(), n.decl)),
        _ => None,
    })
}

/// The `SetWar` ids `a` was told about object `of` (its own come with 0 or its id) since `mark`.
fn set_wars(a: &mut Actor<'_>, mark: usize, of: u32) -> Vec<u32> {
    must(a.drain());
    let me = a.obj_id;
    a.log[mark..]
        .iter()
        .filter(|e| e.obj_id == of || (of == me && e.obj_id == 0))
        .filter_map(|e| match &e.msg {
            Msg::SetWar(s) => Some(s.id_war),
            _ => None,
        })
        .collect()
}

/// The running war of guild `g` and its enemy (upstream's admin view, the subject).
fn war_of(a: &mut Actor<'_>, g: GuildId) -> Option<(u32, GuildId)> {
    detail(a, g).row.war.map(|(w, e)| (w.0, e))
}

/// `decl`'s master declares on `name`, `acpt`'s master accepts: returns the war id (from `AcptGuildWarNtf`).
fn start_war(decl: &mut Actor<'_>, acpt: &mut Actor<'_>, name: &str, decl_g: GuildId) -> u32 {
    must(acpt.drain());
    let mark = acpt.log.len();
    must(guild::war_declare(decl, name));
    assert_eq!(
        decls(acpt, mark),
        vec![(decl_g.0, decl.name.clone())],
        "{} got the declaration",
        acpt.name
    );
    let mark = acpt.log.len();
    must(guild::war_accept(acpt, decl_g.0));
    let started = got(acpt, mark, |m| match m {
        Msg::AcptGuildWarNtf(n) => Some(n.id_war),
        _ => None,
    });
    assert_eq!(started.len(), 1, "the war started: {started:?}");
    started[0]
}

/// One melee swing of `a` at `target`: whether it landed (a `Damage` from `a` on `target`, or the target's death:
/// under `/ok` a one-hit kill may come without a `Damage`; review of the breaks) within 45 ticks.
fn landed(a: &mut Actor<'_>, target: u32) -> bool {
    let me = a.obj_id;
    let mark = a.log.len();
    must(a.send(Out::MeleeAttackReq(pb::MeleeAttackReq {
        atk_msg: combat::ATK1,
        target,
        param2: 0,
        param3: 0,
    })));
    let s = must(a.settle(mark, 45, None, |_, ev| {
        ev.iter()
            .any(|e| {
                e.obj_id == target
                    && (matches!(&e.msg, Msg::Damage(d) if d.attacker == me)
                        || matches!(&e.msg, Msg::MoverDeath(_)))
            })
            .then(|| "hit".to_owned())
    }));
    s.done()
}

/// The pink states `a` was told about object `of` since `mark`.
fn pinks(a: &mut Actor<'_>, mark: usize, of: u32) -> Vec<u32> {
    must(a.drain());
    let me = a.obj_id;
    a.log[mark..]
        .iter()
        .filter(|e| e.obj_id == of || (of == me && e.obj_id == 0))
        .filter_map(|e| match &e.msg {
            Msg::PkRelation(pb::PkRelation {
                sub: Some(pb::pk_relation::Sub::Pink(p)),
            }) => Some(p.pink),
            _ => None,
        })
        .collect()
}

/// Back at the lodestar, and past upstream's 75-tick invulnerability of a revival (`REVIVAL_INVULNERABLE_TICKS`,
/// retail's `m_nDead`), so that a later death can land.
fn revive(a: &mut Actor<'_>) {
    must(combat::revive_lodestar(a));
    must(a.wait_ticks(80));
}

/// Takes `slot`'s character offline: it leaves and `slot` holds the actor `stand_in` until [`back`]. Returns the
/// name.
fn away<'h>(server: &'h TestServer, slot: &mut Actor<'h>, stand_in: &str) -> String {
    let name = slot.name.clone();
    let mut gone = std::mem::replace(slot, must(Actor::spawn(server, stand_in)));
    must(gone.leave());
    name
}

/// Brings the character `name` back into `slot` (the re-join keeps the guild; the stand-in leaves).
fn back<'h>(server: &'h TestServer, slot: &mut Actor<'h>, name: &str) {
    let mut stand_in = std::mem::replace(slot, must(Actor::spawn(server, name)));
    must(stand_in.leave());
    must(slot.wait_ticks(2));
}

/// Ravens (`ravens_size` members, Rex, Ria, Rob first) and Wolves (`wolves_size`, Wes first) at level `lv`.
struct Sides<'h> {
    ravens: Vec<Actor<'h>>,
    wolves: Vec<Actor<'h>>,
    rg: GuildId,
    wg: GuildId,
}

fn sides<'h>(
    server: &'h TestServer,
    ravens_size: usize,
    wolves_size: usize,
    lv: usize,
) -> Sides<'h> {
    let mut ravens: Vec<Actor<'h>> = ["Rex", "Ria", "Rob"]
        .iter()
        .map(|n| n.to_string())
        .chain((3..ravens_size).map(|i| format!("Raven{i}")))
        .map(|n| spawn(server, &n))
        .collect();
    let mut wolves: Vec<Actor<'h>> = ["Wes".to_owned()]
        .into_iter()
        .chain((0..wolves_size - 1).map(|i| format!("Wolf{i}")))
        .map(|n| spawn(server, &n))
        .collect();
    let rg = {
        let (m, rest) = ravens.split_first_mut().unwrap();
        let (a, b) = rest.split_at_mut(1);
        let rg = found(m, &mut a[0], &mut b[0], "Ravens");
        for x in b.iter_mut().skip(1) {
            join(m, x, rg);
        }
        rg
    };
    let wg = {
        let (m, rest) = wolves.split_first_mut().unwrap();
        let (a, b) = rest.split_at_mut(1);
        let wg = found(m, &mut a[0], &mut b[0], "Wolves");
        for w in b.iter_mut().skip(1) {
            join(m, w, wg);
        }
        wg
    };
    level_to(&mut ravens[0], rg, lv);
    level_to(&mut wolves[0], wg, lv);
    assert_eq!(detail(&mut ravens[0], rg).members.len(), ravens_size);
    assert_eq!(detail(&mut ravens[0], wg).members.len(), wolves_size);
    Sides {
        ravens,
        wolves,
        rg,
        wg,
    }
}

/// Declare and accept with every refusal branch, the start, what the war locks (each control after the truce),
/// the truce.
#[test]
fn declare_accept_locks_and_truce() {
    let Some(server) = start_retail() else { return };
    let mut s = sides(&server, 3, 9, 5);
    let (rg, wg) = (s.rg, s.wg);
    let mut out = spawn(&server, "Outis");
    let mut ned = spawn(&server, "Ned");
    let mut bears: Vec<Actor<'_>> = (0..10)
        .map(|i| spawn(&server, &format!("Bear{i}")))
        .collect();
    let bg = {
        let (m, rest) = bears.split_first_mut().unwrap();
        let (a, b) = rest.split_at_mut(1);
        let bg = found(m, &mut a[0], &mut b[0], "Bears");
        for x in b.iter_mut().skip(1) {
            join(m, x, bg);
        }
        level_to(m, bg, 6);
        bg
    };
    let [rex, ria, rob] = &mut s.ravens[..] else {
        panic!()
    };
    let (wes, wolves) = s.wolves.split_first_mut().unwrap();
    let cal = &mut bears[0];

    // ---- declare: each refusal in retail's order; Wes hears nothing ----
    let wmark = wes.log.len();
    refused(&mut out, "TID_GAME_COMNOHAVECOM", |a| {
        guild::war_declare(a, "Wolves")
    });
    refused(ria, "TID_GAME_COMDELNOTKINGPIN", |a| {
        guild::war_declare(a, "Wolves")
    });
    refused(rex, "TID_GAME_GUILDWARREQLV6", |a| {
        guild::war_declare(a, "Wolves")
    });
    level_to(rex, rg, 6);
    refused(rex, "TID_GAME_GUILDWARNOTHINGGUILD", |a| {
        guild::war_declare(a, "Nobody")
    });
    refused(rex, "TID_GAME_GUILDWAROHTERLV6", |a| {
        guild::war_declare(a, "Wolves")
    });
    level_to(wes, wg, 6);
    assert!(decls(wes, wmark).is_empty(), "no declaration reached Wes");
    // the target master offline
    let name = away(&server, wes, "StandIn1");
    refused(rex, "TID_GAME_GUILDWARMASTEROFF", |a| {
        guild::war_declare(a, "Wolves")
    });
    back(&server, wes, &name);
    assert_eq!(guild_of(wes, wes.character.0), Some(wg), "Wes is back");
    let wmark = wes.log.len();
    refused(rex, "TID_GAME_GUILDWARMEMBER10", |a| {
        guild::war_declare(a, "Wolves")
    });
    assert!(decls(wes, wmark).is_empty(), "no declaration reached Wes");
    let mut tenth = spawn(&server, "Wolf9");
    join(wes, &mut tenth, wg);
    assert_eq!(detail(wes, wg).members.len(), 10);
    // the control: Wes is told, Rex hears nothing
    let rmark = rex.log.len();
    must(guild::war_declare(rex, "Wolves"));
    assert_eq!(decls(wes, wmark), vec![(rg.0, "Rex".to_owned())]);
    assert!(tids(rex, rmark).is_empty(), "the declarer is not answered");
    assert_eq!(war_of(rex, rg), None, "a declaration starts nothing");

    // ---- accept: the refusals ----
    refused(&mut out, "TID_GAME_COMNOHAVECOM", |a| {
        guild::war_accept(a, rg.0)
    });
    refused(&mut wolves[0], "TID_GAME_COMDELNOTKINGPIN", |a| {
        guild::war_accept(a, rg.0)
    });
    assert_eq!(war_of(wes, wg), None, "no war from a refused accept");
    // the declaring master offline: retail answers GUILDWARMASTEROFF; upstream drops the declaration at the
    // logout (invite records, VR-043) and answers nothing (B122); no war either way
    let name = away(&server, rex, "StandIn2");
    let mark = wes.log.len();
    must(guild::war_accept(wes, rg.0));
    assert!(tids(wes, mark).is_empty(), "B122: upstream is silent");
    assert_eq!(war_of(wes, wg), None, "no war without the declaring master");
    back(&server, rex, &name);
    // upstream's FIX (VR-043): no live declaration of that guild -> silent (retail GUILDWARNOFINDGUILD)
    let mark = wes.log.len();
    must(guild::war_accept(wes, 999_999));
    assert!(tids(wes, mark).is_empty() && war_of(wes, wg).is_none());

    // live declarations for the later branches: Bears -> Wolves, Ravens -> Bears
    must(guild::war_declare(cal, "Wolves"));
    let cmark = cal.log.len();
    must(guild::war_declare(rex, "Bears"));
    assert_eq!(decls(cal, cmark), vec![(rg.0, "Rex".to_owned())]);
    // an invite made before the war, accepted during it (after Rex's logout above: a logout drops his records)
    let nmark = ned.log.len();
    must(guild::invite(rex, ned.obj_id));
    assert!(invited(&mut ned, nmark, rex), "setup: Ned invited");

    // ---- the war starts ----
    let (omark, rmark, rimark) = (out.log.len(), rex.log.len(), ria.log.len());
    let wmark = wolves[0].log.len();
    let war = start_war(rex, wes, "Wolves", rg);
    let acpt = |a: &mut Actor<'_>, mark: usize| {
        got(a, mark, |m| match m {
            Msg::AcptGuildWarNtf(n) => Some((n.id_war, n.id_decl, n.id_acpt)),
            _ => None,
        })
    };
    assert_eq!(
        acpt(&mut out, omark),
        vec![(war, rg.0, wg.0)],
        "to everybody"
    );
    assert_eq!(acpt(rex, rmark), vec![(war, rg.0, wg.0)]);
    let rex_obj = rex.obj_id;
    assert_eq!(set_wars(rex, rmark, rex_obj), vec![war], "Rex's SetWar");
    let ria_obj = ria.obj_id;
    assert_eq!(set_wars(ria, rimark, ria_obj), vec![war], "Ria's SetWar");
    let w0 = wolves[0].obj_id;
    assert_eq!(set_wars(&mut wolves[0], wmark, w0), vec![war]);
    assert_eq!(war_of(rex, rg), Some((war, wg)));
    assert_eq!(war_of(rex, wg), Some((war, rg)));
    assert_eq!(war_of(rex, bg), None);

    // ---- the branches that need a running war ----
    refused(rex, "TID_GAME_GUILDWARSTILLNOWAR", |a| {
        guild::war_declare(a, "Bears")
    });
    refused(cal, "TID_GAME_GUILDWAROTHERWAR", |a| {
        guild::war_declare(a, "Wolves")
    });
    refused(wes, "TID_GAME_GUILDWARNOREQUEST", |a| {
        guild::war_accept(a, bg.0)
    });
    refused(cal, "TID_GAME_GUILDWAROTHERWAR", |a| {
        guild::war_accept(a, rg.0)
    });
    assert_eq!(war_of(rex, bg), None, "Bears fight nobody");
    assert_eq!(war_of(rex, rg), Some((war, wg)), "one war, unchanged");

    // ---- the locks ----
    let (ria_c, rob_c) = (ria.character.0, rob.character.0);
    let before = detail(rex, rg);
    let omark = out.log.len();
    refused(rex, "TID_GAME_GUILDWARNOMEMBER", |a| {
        guild::invite(a, out.obj_id)
    });
    assert!(!invited(&mut out, omark, rex), "no invite during a war");
    refused(&mut ned, "TID_GAME_GUILDWARNOINVATE", |a| {
        guild::accept(a, rex.character.0)
    });
    assert_eq!(guild_of(rex, ned.character.0), None, "Ned not taken");
    refused(rex, "TID_GAME_GUILDWARNOMEMBER", |a| {
        guild::remove(a, rob_c)
    });
    refused(ria, "TID_GAME_GUILDWARNOMEMBER", |a| {
        guild::remove(a, ria_c)
    });
    refused(rex, "TID_GAME_GUILDWARNOMEMBER", |a| {
        guild::member_level(a, ria_c, 3)
    });
    refused(rex, "TID_GAME_GUILDWARNOMEMBER", |a| {
        guild::class(a, ria_c, true)
    });
    refused(rex, "TID_GAME_GUILDWARNOMEMBER", |a| {
        guild::authority(a, [0xFF, 0x04, 0x04, 0x04, 0x04])
    });
    refused(rex, "TID_GAME_GUILDWARNOMEMBER", |a| {
        guild::change_master(a, ria_c)
    });
    refused(rex, "TID_GAME_GUILDWARNOLOGO", |a| guild::logo(a, 1));
    refused(rex, "TID_GAME_GUILDWARNODISMISS", |a| guild::destroy(a));
    let w1 = wolves[1].character.0;
    refused(wes, "TID_GAME_GUILDWARNOMEMBER", |a| guild::remove(a, w1));
    let after = detail(rex, rg);
    assert_eq!(after.members, before.members, "Ravens' roster unchanged");
    assert_eq!(after.powers, before.powers);
    assert_eq!(after.row.logo, 0);
    assert_eq!(rank(&after, rex), Some(GuildRank::Master));
    assert_eq!(
        detail(wes, wg).members.len(),
        10,
        "Wolves' roster unchanged"
    );

    // ---- the truce: only the master asks; upstream's FIX: an accept needs the request ----
    let wmark = wes.log.len();
    must(guild::war_query_truce(ria));
    must(guild::war_accept_truce(wes));
    let asked = |a: &mut Actor<'_>, mark: usize| {
        got(a, mark, |m| {
            matches!(m, Msg::QueryTruceNtf(_)).then_some(())
        })
        .len()
    };
    assert_eq!(asked(wes, wmark), 0, "a member's request reaches nobody");
    assert_eq!(
        war_of(rex, rg),
        Some((war, wg)),
        "no truce without a request"
    );
    must(guild::war_query_truce(rex));
    assert_eq!(asked(wes, wmark), 1, "Wes asked by Rex");
    let omark = out.log.len();
    must(guild::war_accept_truce(wes));
    assert_eq!(ends(&mut out, omark), vec![(war, 0, 0, WR_TRUCE)]);
    for g in [rg, wg] {
        let d = detail(rex, g);
        assert_eq!(d.row.war, None);
        assert_eq!(
            (d.war_record.wins, d.war_record.losses, d.war_record.points),
            (0, 0, 0),
            "a truce changes no points"
        );
    }

    // ---- every lock's control: the same requests go through now ----
    let omark = out.log.len();
    must(guild::invite(rex, out.obj_id));
    assert!(invited(&mut out, omark, rex));
    must(guild::accept(&mut out, rex.character.0));
    assert_eq!(guild_of(rex, out.character.0), Some(rg), "Outis joined");
    let nmark = ned.log.len();
    must(guild::invite(rex, ned.obj_id));
    assert!(invited(&mut ned, nmark, rex));
    must(guild::accept(&mut ned, rex.character.0));
    assert_eq!(guild_of(rex, ned.character.0), Some(rg), "Ned joined");
    must(guild::member_level(rex, ria_c, 3));
    must(guild::class(rex, ria_c, true));
    must(guild::authority(rex, [0xFF, 0x04, 0x04, 0x04, 0x04]));
    must(guild::logo(rex, 1));
    let d = detail(rex, rg);
    let ria_row = d.members.iter().find(|m| m.character.0 == ria_c).unwrap();
    assert_eq!(
        (ria_row.rank, ria_row.class),
        (GuildRank::Supporter, 1),
        "rank and class set"
    );
    assert_eq!(d.powers, [0xFF, 0x04, 0x04, 0x04, 0x04]);
    assert_eq!(d.row.logo, 1);
    must(guild::remove(rex, rob_c));
    assert_eq!(guild_of(rex, rob_c), None, "Rob kicked");
    must(guild::remove(&mut wolves[1], w1));
    assert_eq!(guild_of(rex, w1), None, "a Wolf left");
    must(guild::change_master(rex, ria_c));
    assert_eq!(rank(&detail(rex, rg), ria), Some(GuildRank::Master));
    must(guild::destroy(ria));
    assert_eq!(guild_of(rex, ria_c), None, "Ravens dissolved");
    eprintln!(
        "war {war}: 9 declare / 5 accept refusals, 10 locks, truce; every control went through"
    );
}

/// Combat in a war, deaths, surrenders, and the points over five wars (master killed both ways, surrender by
/// count and by the master, one gain under the cap).
#[test]
fn kills_surrenders_and_points() {
    let Some(server) = start_retail() else { return };
    let mut s = sides(&server, 10, 10, 6);
    let (rg, wg) = (s.rg, s.wg);
    let mut out = spawn(&server, "Outis");
    let mut ned = spawn(&server, "Ned");
    // Bears: a fresh guild (0 points) for the uncapped gain in war 4
    let mut bears: Vec<Actor<'_>> = (0..3)
        .map(|i| spawn(&server, &format!("Bear{i}")))
        .collect();
    let bg = {
        let [m, a, b] = &mut bears[..] else { panic!() };
        let bg = found(m, a, b, "Bears");
        level_to(m, bg, 6);
        bg
    };
    for a in s
        .ravens
        .iter_mut()
        .chain(s.wolves.iter_mut())
        .chain(bears.iter_mut())
    {
        gm(a, TOWN);
    }
    let [rex, ria, _rob] = &mut s.ravens[..3] else {
        panic!()
    };
    let (wes, wolves) = s.wolves.split_first_mut().unwrap();
    let (mut pr, mut pw) = (0, 0); // the win points, followed by the test

    // ---- before the war: the town is safe, PK on or not ----
    assert!(
        !landed(rex, wolves[0].obj_id),
        "no hit in town without a war"
    );

    // ---- war 1 ----
    let war = start_war(rex, wes, "Wolves", rg);
    assert!(landed(rex, wolves[0].obj_id), "enemies fight in town");
    // a war kill: WarDead to both guilds, no PK, no pink, no EXP lost
    gm(&mut wolves[0], "/ok");
    must(combat::hunt(&mut wolves[0], "MI_SKELWOLF", 1));
    gm(&mut wolves[0], "/nook");
    let exp = stats::progress(&wolves[0]).exp;
    assert!(exp > 0, "setup: EXP in the bar");
    gm(rex, "/ok");
    let marks = (rex.log.len(), ria.log.len(), wes.log.len(), out.log.len());
    must(combat::kill(rex, wolves[0].obj_id));
    let want = vec![(war, "Wolf0".to_owned(), false)];
    assert_eq!(deads(rex, marks.0), want, "Rex told");
    assert_eq!(deads(ria, marks.1), want, "Ria told");
    assert_eq!(deads(wes, marks.2), want, "Wes told");
    assert!(
        deads(&mut out, marks.3).is_empty(),
        "an outsider is not told"
    );
    let rex_obj = rex.obj_id;
    assert_eq!(stats::progress(rex).pk_value, 0, "a war kill is no PK");
    assert!(pinks(rex, marks.0, rex_obj).is_empty(), "no pink");
    revive(&mut wolves[0]);
    assert_eq!(
        stats::progress(&wolves[0]).exp,
        exp,
        "a war death costs no EXP"
    );
    // the control: a death without a killer costs EXP
    must(combat::die(&mut wolves[0]));
    revive(&mut wolves[0]);
    assert!(
        stats::progress(&wolves[0]).exp < exp,
        "control: /kill costs EXP"
    );
    gm(&mut wolves[0], TOWN);

    // a fighter neither PKs nor is PK'd; outsiders can (the field, PK on)
    for a in [&mut *ria, &mut out, &mut ned] {
        gm(a, FIELD);
    }
    must(ria.wait_ticks(3));
    // a duel: TID_PK_SAFETY_NO for a fighter; the control between outsiders (before any swing: a player in
    // attack mode may not ask for a duel, `GetSummonState`)
    let duel = |a: &mut Actor<'_>, b: &Actor<'_>| {
        exchange(
            a,
            "duel.request",
            Out::DuelRequestReq(pb::DuelRequestReq {
                src: a.character.0,
                dst: b.character.0,
            }),
            4,
        )
    };
    let duel_asked = |b: &mut Actor<'_>, mark: usize| {
        got(b, mark, |m| {
            matches!(m, Msg::DuelRequestNtf(_)).then_some(())
        })
        .len()
    };
    let nmark = ned.log.len();
    refused(ria, "TID_PK_SAFETY_NO", |a| duel(a, &ned));
    assert_eq!(
        duel_asked(&mut ned, nmark),
        0,
        "no duel request reached Ned"
    );
    let rmark = ria.log.len();
    must(duel(&mut out, ria));
    assert_eq!(duel_asked(ria, rmark), 0, "nor one at a fighter");
    let omark = out.log.len();
    must(duel(&mut ned, &out));
    assert_eq!(
        duel_asked(&mut out, omark),
        1,
        "control: outsiders may duel"
    );
    assert!(!landed(ria, out.obj_id), "a fighter cannot PK an outsider");
    assert!(!landed(&mut out, ria.obj_id), "nor be PK'd");
    assert!(landed(&mut out, ned.obj_id), "control: outsiders PK");
    gm(&mut out, "/ok");
    must(combat::kill(&mut out, ned.obj_id));
    assert_eq!(
        stats::progress(&out).pk_value,
        1,
        "control: a PK kill counts"
    );
    must(combat::revive_lodestar(&mut ned));
    gm(&mut ned, FIELD);
    must(ned.wait_ticks(3));
    gm(ria, TOWN);

    // surrenders: 7 of 10 (70 %) is not more than 70; a second one and an outsider's are refused
    let mut cmark: Vec<usize> = vec![rex.log.len(), wes.log.len()];
    for w in wolves.iter_mut().skip(1).take(7) {
        must(guild::war_surrender(w));
        let obj = w.obj_id;
        assert_eq!(set_wars(w, 0, obj).last(), Some(&0), "{}: SetWar 0", w.name);
    }
    let seven: Vec<(u32, u32, String, bool)> = wolves[1..8]
        .iter()
        .map(|w| (war, w.character.0, w.name.clone(), false))
        .collect();
    assert_eq!(surrenders(rex, cmark[0]), seven, "Rex told of each");
    assert_eq!(surrenders(wes, cmark[1]), seven, "Wes told of each");
    assert_eq!(war_of(rex, rg), Some((war, wg)), "7 of 10: still at war");
    assert!(
        !landed(rex, wolves[1].obj_id),
        "a surrendered member is no target"
    );
    refused(
        &mut wolves[1],
        "TID_GAME_GUILDWARNOETC",
        guild::war_surrender,
    );
    refused(&mut out, "TID_GAME_GUILDWARNOETC", guild::war_surrender);
    // a member logging in gets the war with its counters
    let name = away(&server, &mut wolves[0], "StandIn1");
    back(&server, &mut wolves[0], &name);
    let snap = got(&mut wolves[0], 0, |m| match m {
        Msg::War(w) => w.war,
        _ => None,
    });
    let info = snap.last().expect("a War at login");
    let (d, a) = (info.decl.unwrap(), info.acpt.unwrap());
    assert_eq!(info.id_war, war);
    assert_eq!((d.id_guild, d.size, d.dead), (rg.0, 10, 0));
    assert_eq!(
        (a.id_guild, a.size, a.surrender, a.dead),
        (wg.0, 10, 7, 1),
        "the acceptor's counters"
    );
    // the 8th surrender ends it: Ravens win by surrender
    cmark[0] = out.log.len();
    must(guild::war_surrender(&mut wolves[8]));
    let (r, w) = retail_points(pr, pw);
    (pr, pw) = (r, w);
    assert_eq!(ends(&mut out, cmark[0]), vec![(war, pr, pw, WR_DECL_SR)]);
    let rec = |a: &mut Actor<'_>, g: GuildId| {
        let d = detail(a, g);
        (d.war_record.wins, d.war_record.losses, d.war_record.points)
    };
    assert_eq!(rec(rex, rg), (1, 0, pr));
    assert_eq!(rec(rex, wg), (0, 1, pw));
    assert_eq!(war_of(rex, rg), None);
    // the end clears every member (`Result`'s clean-up: `m_idWar = 0`, `AddSetWar( pUser, 0 )`): no more fighting
    let rex_obj = rex.obj_id;
    assert_eq!(set_wars(rex, 0, rex_obj).last(), Some(&0), "Rex: SetWar 0");
    assert!(
        !landed(rex, wolves[0].obj_id),
        "after the war: no hit in town on a Wolf who never surrendered"
    );
    eprintln!("war {war}: Ravens won by 8 surrenders of 10: {pr} / {pw}");

    // ---- war 2: the declarer's master killed: the acceptor wins at once ----
    let war = start_war(rex, wes, "Wolves", rg);
    let marks = (out.log.len(), ria.log.len());
    gm(&mut wolves[0], "/ok");
    must(combat::kill(&mut wolves[0], rex.obj_id));
    let (w, r) = retail_points(pw, pr);
    (pr, pw) = (r, w);
    assert_eq!(ends(&mut out, marks.0), vec![(war, pr, pw, WR_ACPT_GN)]);
    assert!(
        deads(ria, marks.1).is_empty(),
        "a master's death is no WarDead"
    );
    assert_eq!(rec(rex, wg), (1, 1, pw));
    assert_eq!(rec(rex, rg), (1, 1, pr));
    revive(rex);
    gm(rex, TOWN);
    eprintln!("war {war}: Rex killed: {pr} / {pw}");

    // ---- war 3: the declarer's master surrenders ----
    let war = start_war(rex, wes, "Wolves", rg);
    let mark = out.log.len();
    must(guild::war_surrender(rex));
    let (w, r) = retail_points(pw, pr);
    (pr, pw) = (r, w);
    assert_eq!(ends(&mut out, mark), vec![(war, pr, pw, WR_ACPT_SR)]);
    eprintln!("war {war}: Rex surrendered: {pr} / {pw}");

    // ---- war 4: Bears (0 points) declare on Ravens and lose their master: the UNCAPPED gain ----
    let (raw, cap) = retail_gain(pr, 0);
    assert!(
        raw < cap,
        "coverage: war 4 must reach the uncapped gain ({raw} < {cap})"
    );
    let war = start_war(&mut bears[0], rex, "Ravens", bg);
    let mark = out.log.len();
    gm(rex, "/ok");
    must(combat::kill(rex, bears[0].obj_id));
    let (r, b) = retail_points(pr, 0);
    pr = r;
    assert_eq!(ends(&mut out, mark), vec![(war, b, pr, WR_ACPT_GN)]);
    assert_eq!(rec(rex, bg), (0, 1, 0), "a loser stays at 0");
    eprintln!("war {war}: Bears' master killed: Ravens {pr} (gain {raw} under the cap {cap})");

    // ---- war 5: the acceptor's master killed: the declarer wins ----
    let war = start_war(rex, wes, "Wolves", rg);
    let mark = out.log.len();
    must(combat::kill(rex, wes.obj_id));
    let (r, w) = retail_points(pr, pw);
    (pr, pw) = (r, w);
    assert_eq!(ends(&mut out, mark), vec![(war, pr, pw, WR_DECL_GN)]);
    assert_eq!(rec(rex, rg), (3, 2, pr));
    assert_eq!(
        rec(rex, wg),
        (2, 2, pw),
        "Wolves: won 2 and 3, lost 1 and 5"
    );
    eprintln!("war {war}: Wes killed: {pr} / {pw}");
}

/// The two-hour end: not before `m_time + 2 h < now`; a draw, then the absent master's side loses (even with
/// fewer deaths), then the side with more deaths.
#[test]
fn timeout_absence_deaths_draw() {
    let Some(server) = start_retail() else { return };
    let mut s = sides(&server, 3, 10, 6);
    let (rg, wg) = (s.rg, s.wg);
    let mut out = spawn(&server, "Outis");
    for a in s.ravens.iter_mut().chain(s.wolves.iter_mut()) {
        gm(a, TOWN);
    }
    let (mut pr, mut pw) = (0, 0);
    let pass = |a: &mut Actor<'_>| must(a.wait_ticks(2 * TPS as u32));
    // the wall clock frozen on a whole second and moved by hand: `Actor::skip` puts an offset on the RUNNING system
    // clock, so "exactly 2 h" would land anywhere inside a second (review of item 33a)
    let wall = server.handle().wall_clock();
    let mut clock = (wall.now_ms().0 / 1000 + 1) * 1000;
    wall.set_source(WallClockSource::Fixed(UnixMs(clock)));
    must(out.wait_ticks(2));
    let mut ahead = |s: i64| {
        clock += s * 1000;
        assert!(
            wall.set_manual_ms(UnixMs(clock)),
            "setup: the clock is manual"
        );
    };

    // ---- a draw, on the second ----
    let war = start_war(&mut s.ravens[0], &mut s.wolves[0], "Wolves", rg);
    let mark = out.log.len();
    ahead(WAR_S as i64);
    pass(&mut out);
    assert!(ends(&mut out, mark).is_empty(), "at exactly 2 h: still on");
    assert_eq!(war_of(&mut out, rg), Some((war, wg)));
    ahead(1);
    pass(&mut out);
    assert_eq!(ends(&mut out, mark), vec![(war, 0, 0, WR_DRAW)]);
    assert_eq!(
        detail(&mut out, rg).war_record.points,
        0,
        "a draw: no points"
    );

    // ---- absence beats deaths: Ravens die twice, Wes is away 20 s, Rex 10 s ----
    let war = start_war(&mut s.ravens[0], &mut s.wolves[0], "Wolves", rg);
    gm(&mut s.wolves[1], "/ok");
    for _ in 0..2 {
        let rob = s.ravens[2].obj_id;
        must(combat::kill(&mut s.wolves[1], rob));
        revive(&mut s.ravens[2]);
        gm(&mut s.ravens[2], TOWN);
        must(s.ravens[2].wait_ticks(3));
    }
    let wes = away(&server, &mut s.wolves[0], "StandIn1");
    must(out.fast_forward(10 * TPS as u32));
    let rex = away(&server, &mut s.ravens[0], "StandIn2");
    must(out.fast_forward(10 * TPS as u32));
    back(&server, &mut s.ravens[0], &rex);
    back(&server, &mut s.wolves[0], &wes);
    let mark = out.log.len();
    ahead(WAR_S as i64 + 1);
    pass(&mut out);
    let (r, w) = retail_points(pr, pw);
    (pr, pw) = (r, w);
    assert_eq!(
        ends(&mut out, mark),
        vec![(war, pr, pw, WR_DECL_AB)],
        "Wes away longer: Ravens win though they died more"
    );

    // ---- deaths: both masters present, Wolves lose one more ----
    let war = start_war(&mut s.ravens[0], &mut s.wolves[0], "Wolves", rg);
    gm(&mut s.ravens[1], "/ok");
    let w2 = s.wolves[2].obj_id;
    must(combat::kill(&mut s.ravens[1], w2));
    let mark = out.log.len();
    ahead(WAR_S as i64 + 1);
    pass(&mut out);
    let (r, w) = retail_points(pr, pw);
    (pr, pw) = (r, w);
    assert_eq!(
        ends(&mut out, mark),
        vec![(war, pr, pw, WR_DECL_DD)],
        "more Wolves died"
    );
    assert_eq!(detail(&mut out, rg).war_record.wins, 2);
    assert_eq!(detail(&mut out, wg).war_record.losses, 2);
    eprintln!("timeouts: draw, absence, deaths: {pr} / {pw}");
}

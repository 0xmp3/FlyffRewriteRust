//! Secret Room setups shared by `secret_room.rs` and `tax.rs` (test plan item 28a, issue #85): `SecretRoom.lua` read
//! here (never upstream's parse), readers for what the Secret Room sends, the weekly opening on the frozen clock, and
//! the fight. Upstream's admin panel is read as the SUBJECT.

use super::guild::{gold, tid};
use super::must;
use super::siege::{Clock, DAY_MS, TPS};
use flyff_common::GuildId;
use flyff_db::{SecretRoomTenderState, TaxContinent};
use flyff_game::admin::map::EntityKind;
use flyff_game::admin::queries::content::secret_room::{SecretRoomPanel, SrTenderRow};
use flyff_game::admin::{AdminQuery, AdminQueryResult};
use flyff_game::tick::WallClockSource;
use flyff_proto::pb::secret_room_info::Sub;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::systems::{combat, secret_room, travel};
use ours_actor::{Actor, Failure, Report};

/// The side NPCs (`character.inc`, placed in `WdMadrigal.dyo`).
pub const EAST: &str = "MaFl_SecretRoom_EAST";
pub const WEST: &str = "MaDa_SecretRoom_WEST";
/// `CONT_EAST`, `CONT_WEST` (`_Common/Continent.h:35`, `:42`).
pub const CONT_EAST: u32 = 0x0f;
pub const CONT_WEST: u32 = 0xf0;
/// `WI_DUNGEON_SECRET_0` / `_1` (`defineWorld.h`): the hunting ground and the first room.
pub const HUNTING_GROUND: u32 = 151;
pub const FIRST_ROOM: u32 = 152;
/// `CContinent::GetRevivalPos` (`_Common/Continent.cpp`): `CONT_EAST`, `CONT_WEST` (x, z).
pub const REVIVAL_EAST: (f32, f32) = (6959.0, 3217.0);
pub const REVIVAL_WEST: (f32, f32) = (3824.0, 4456.0);
/// `SetTeleportNormalRoom` / `SetTeleportBossRoom`: the spot before `xRandom( 4 ) - 2` (x, z).
pub const NORMAL_SPOT: (f32, f32) = (295.0, 530.0);
pub const BOSS_SPOT: (f32, f32) = (600.0, 310.0);

/// One `AddMonster` row: kind (`NORMAL`, `MIDBOSS`, `BOSS`), monster, count, aggressive, `[x1, z1, x2, z2]`.
#[derive(Clone, Debug)]
pub struct Row {
    pub kind: String,
    pub id: String,
    pub num: i32,
    pub red: bool,
    pub rect: [i32; 4],
}

/// `SecretRoom.lua`, read here.
pub struct Script {
    pub min_guild_level: usize,
    pub min_member_level: u32,
    pub min_penya: i32,
    pub max_guilds: usize,
    pub min_members: i32,
    pub max_members: i32,
    pub cancel_rate: i32,
    pub dropout_rate: i32,
    /// `OpenTime`: (day 1..7 = Sunday..Saturday as [`Clock::set`], hour, minute).
    pub open: (i64, i64, i64),
    /// Seconds.
    pub line_up: u64,
    pub entrance: u64,
    pub war_wait: u64,
    pub war: u64,
    pub close_wait: u64,
    pub gen_num: i32,
    pub monsters: Vec<Row>,
}

impl Script {
    /// Retail's own file.
    pub fn read() -> Script {
        let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
        let b = std::fs::read(std::path::Path::new(&dir).join("SecretRoom.lua")).unwrap();
        Script::parse(&String::from_utf8_lossy(&b))
    }

    pub fn parse(s: &str) -> Script {
        let lines: Vec<&str> = s
            .lines()
            .map(|l| l.split("--").next().unwrap().trim())
            .filter(|l| !l.is_empty())
            .collect();
        let raw = |k: &str| -> &str {
            lines
                .iter()
                .find_map(|l| l.split_once('=').filter(|(n, _)| n.trim() == k))
                .unwrap_or_else(|| panic!("SecretRoom.lua: no {k}"))
                .1
                .trim()
        };
        let num = |k: &str| -> i32 { raw(k).parse().unwrap() };
        // `SEC(a)` = a * 1000, `MIN(a)` = SEC(a) * 60 (`LuaFunc/SecretRoomFunc.lua`)
        let secs = |k: &str| -> u64 {
            let v = raw(k);
            let n: u64 = v[4..v.len() - 1].trim().parse().unwrap();
            match &v[..4] {
                "SEC(" => n,
                "MIN(" => n * 60,
                _ => panic!("SecretRoom.lua: {k} = {v}"),
            }
        };
        let open = raw("OpenTime").trim_matches('"');
        let (day, hm) = open.split_once(' ').unwrap();
        let (h, m) = hm.split_once(':').unwrap();
        let day = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
            .iter()
            .position(|d| *d == day)
            .unwrap();
        let monsters = lines
            .iter()
            .filter_map(|l| l.strip_prefix("AddMonster("))
            .map(|l| {
                let w: Vec<&str> = l.trim_end_matches(')').split(',').map(str::trim).collect();
                let n = |i: usize| -> i32 { w[i].parse().unwrap() };
                Row {
                    kind: w[0].trim_start_matches("MONSTER_").to_owned(),
                    id: w[1].trim_matches('"').to_owned(),
                    num: n(2),
                    red: w[3] == "true",
                    rect: [n(4), n(5), n(6), n(7)],
                }
            })
            .collect();
        Script {
            min_guild_level: usize::try_from(num("MinGuildLevel")).unwrap(),
            min_member_level: u32::try_from(num("MinGuildMemberLevel")).unwrap(),
            min_penya: num("MinPenya"),
            max_guilds: usize::try_from(num("MaxGuildNum")).unwrap(),
            min_members: num("MinGuildMemberNum"),
            max_members: num("MaxGuildMemberNum"),
            cancel_rate: num("CancelReturnRate"),
            dropout_rate: num("DropoutReturnRate"),
            open: (
                i64::try_from(day).unwrap() + 1,
                h.parse().unwrap(),
                m.parse().unwrap(),
            ),
            line_up: secs("LineUpTime"),
            entrance: secs("EntranceTime"),
            war_wait: secs("WarWaitTime"),
            war: secs("WarTime"),
            close_wait: secs("CloseWaitTime"),
            gen_num: num("MonsterGenNum"),
            monsters,
        }
    }

    /// The rows of a kind, in order.
    pub fn rows(&self, kind: &str) -> Vec<Row> {
        self.monsters
            .iter()
            .filter(|r| r.kind == kind)
            .cloned()
            .collect()
    }

    /// `m_mapMonsterNum`: the kills a kind needs.
    pub fn total(&self, kind: &str) -> i32 {
        self.rows(kind).iter().map(|r| r.num).sum()
    }
}

/// `(int)( nPenya - ( nPenya * static_cast<float>(rate/100.0f) ) )`: every step single precision.
pub fn refund(penya: i32, rate: i32) -> i32 {
    let p = penya as f32;
    (p - p * (rate as f32 / 100.0_f32)) as i32
}

/// A mark in `a`'s log after everything that waits for it.
pub fn mark(a: &mut Actor<'_>) -> usize {
    must(a.drain());
    a.log.len()
}

/// The defined texts `a` got since `mark`: (tid, args).
pub fn defined(a: &mut Actor<'_>, mark: usize) -> Vec<(u32, Vec<String>)> {
    must(a.drain());
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::DefinedText(t) => Some((t.tid as u32, t.args.clone())),
            _ => None,
        })
        .collect()
}

/// Sends a request and asserts it was answered with exactly the text `name` (`args`) and that no penya moved.
pub fn refused<'s>(
    a: &mut Actor<'s>,
    name: &str,
    args: &[&str],
    f: impl FnOnce(&mut Actor<'s>) -> Result<Report, Failure>,
) {
    let before = gold(a);
    let m = mark(a);
    must(f(a));
    let want = vec![(
        tid(a, name),
        args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(),
    )];
    assert_eq!(defined(a, m), want, "{}: {name} {args:?}", a.name);
    assert_eq!(gold(a), before, "{}: no penya moved", a.name);
}

/// Sends a request and asserts the server answered nothing at all and no penya moved.
pub fn silent<'s>(
    a: &mut Actor<'s>,
    what: &str,
    f: impl FnOnce(&mut Actor<'s>) -> Result<Report, Failure>,
) {
    let before = gold(a);
    let m = mark(a);
    must(f(a));
    assert_eq!(defined(a, m), vec![], "{}: {what}: silent", a.name);
    assert!(
        !a.log[m..].iter().any(|e| matches!(
            &e.msg,
            Msg::SecretRoomTenderOpenWndNtf(_)
                | Msg::SecretRoomLineUpOpenWndNtf(_)
                | Msg::SecretRoomTenderViewNtf(_)
                | Msg::Replace(_)
        )),
        "{}: {what}: no answer",
        a.name
    );
    assert_eq!(gold(a), before, "{}: {what}: no penya moved", a.name);
}

/// The captions `a` got since `mark`.
pub fn captions(a: &mut Actor<'_>, mark: usize) -> Vec<String> {
    must(a.drain());
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::Caption(c) => Some(c.text.clone()),
            _ => None,
        })
        .collect()
}

/// The `SecretRoomMngState`s `a` got since `mark`: (tick, state, remaining ms).
pub fn states(a: &mut Actor<'_>, mark: usize) -> Vec<(u64, i32, u32)> {
    must(a.drain());
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::SecretRoomMngState(s) => Some((e.tick, s.state, s.remain_ms)),
            _ => None,
        })
        .collect()
}

/// [`states`] as (state, remaining ms).
pub fn state_pairs(a: &mut Actor<'_>, mark: usize) -> Vec<(i32, u32)> {
    states(a, mark).into_iter().map(|s| (s.1, s.2)).collect()
}

/// The `SecretRoomInfo` subs `a` got since `mark`, with their continent.
pub fn infos(a: &mut Actor<'_>, mark: usize) -> Vec<(u32, Sub)> {
    must(a.drain());
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::SecretRoomInfo(i) => i.sub.clone().map(|s| (i.continent, s)),
            _ => None,
        })
        .collect()
}

/// The `SECRETROOM_WARSTATE`s `a` got since `mark`: (index, war state).
pub fn war_states(a: &mut Actor<'_>, mark: usize) -> Vec<(i32, i32)> {
    infos(a, mark)
        .into_iter()
        .filter_map(|(_, s)| match s {
            Sub::WarState(w) => Some((w.index, w.war_state)),
            _ => None,
        })
        .collect()
}

/// The `SECRETROOM_KILLCOUNT`s `a` got since `mark`: (index, kills).
pub fn kill_counts(a: &mut Actor<'_>, mark: usize) -> Vec<(i32, i32)> {
    infos(a, mark)
        .into_iter()
        .filter_map(|(_, s)| match s {
            Sub::KillCount(k) => Some((k.index, k.kills)),
            _ => None,
        })
        .collect()
}

pub fn panel(a: &mut Actor<'_>) -> SecretRoomPanel {
    must(secret_room::panel(a))
}

/// The state, and the tenders in rank order, of the side `cont`.
pub fn side(a: &mut Actor<'_>, cont: u32) -> (String, Vec<SrTenderRow>) {
    let p = panel(a);
    let s = p
        .sides
        .into_iter()
        .find(|s| u32::from(s.continent) == cont)
        .unwrap();
    (s.state, s.tenders)
}

/// The ranking of `cont`: (guild id, bid).
pub fn ranking(a: &mut Actor<'_>, cont: u32) -> Vec<(u32, i32)> {
    side(a, cont)
        .1
        .iter()
        .map(|t| (t.guild.id, t.penya))
        .collect()
}

/// `g`'s row of `cont`.
pub fn row(a: &mut Actor<'_>, cont: u32, g: GuildId) -> SrTenderRow {
    side(a, cont)
        .1
        .into_iter()
        .find(|t| t.guild.id == g.0)
        .unwrap_or_else(|| panic!("no tender of guild {}", g.0))
}

/// The stored state letter of `g`'s tender of `round` (`SECRET_ROOM_TBL`), after every queued write.
pub fn stored(a: &Actor<'_>, round: u32, cont: u32, g: GuildId) -> SecretRoomTenderState {
    let side = if cont == CONT_EAST {
        TaxContinent::East
    } else {
        TaxContinent::West
    };
    let p = a.host().persist();
    p.flush_blocking(std::time::Duration::from_secs(10))
        .unwrap();
    p.read_blocking(move |c| flyff_db::repo::realm::secret_room_tender_by_key(c, round, side, g))
        .unwrap()
        .expect("a stored tender")
        .state
}

/// (world, x, z) of `a` as the server has it.
pub fn place(a: &mut Actor<'_>) -> (u32, f32, f32) {
    let d = must(a.detail());
    (d.world, d.x, d.z)
}

/// Asserts `a` stands in `world` within `off` of `at`.
pub fn assert_at(a: &mut Actor<'_>, world: u32, at: (f32, f32), off: f32, why: &str) {
    let p = place(a);
    assert!(
        p.0 == world && (p.1 - at.0).abs() <= off && (p.2 - at.1).abs() <= off,
        "{}: {why}: at {p:?}, not {world} {at:?}",
        a.name
    );
}

/// Asserts `a` arrived at a room spot: `at` + `xRandom( 4 ) - 2` (-2..=1) on both axes.
pub fn assert_spot(a: &mut Actor<'_>, world: u32, at: (f32, f32), why: &str) {
    let p = place(a);
    let ok = |v: f32, c: f32| (-2.01..=1.01).contains(&(v - c));
    assert!(
        p.0 == world && ok(p.1, at.0) && ok(p.2, at.1),
        "{}: {why}: at {p:?}, not {world} {at:?} + -2..=1",
        a.name
    );
}

/// Lets the wall clock RUN from the time `clock` stands at (a frozen clock also stops the attack timers); call it
/// again after an `Actor::skip`, and `clock.refreeze( 0 )` before the next `clock.set`.
pub fn run(clock: &Clock) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let now = i64::try_from(now).unwrap();
    clock
        .cell
        .set_source(WallClockSource::Offset(clock.ms - now));
}

/// Moves the frozen clock across the next `at` (day 1..7 = Sunday..Saturday, hour, minute) after it: ten seconds
/// before it (asserted still `Close`), then ten seconds past it, two seconds of ticks each (wall jobs run in the
/// one-second slot).
pub fn cross(clock: &mut Clock, out: &mut Actor<'_>, at: (i64, i64, i64)) {
    let (d, h, m) = at;
    // 1970-01-04 00:00 UTC was a Sunday
    let week = 7 * DAY_MS;
    let in_week = (clock.ms - 3 * DAY_MS).rem_euclid(week);
    let target = ((d - 1) * 24 + h) * 3_600_000 + m * 60_000 + 10_000;
    let ahead = (target - in_week).rem_euclid(week);
    let ahead = if ahead <= 20_000 { ahead + week } else { ahead };
    clock.ms += ahead - 20_000;
    clock.refreeze(0);
    must(out.wait_ticks(30));
    assert_eq!(
        panel(out).state,
        "Close",
        "closed ten seconds before {at:?}"
    );
    clock.ms += 20_000;
    clock.refreeze(0);
    must(out.wait_ticks(30));
}

/// The manager leaves `from` after `secs` seconds: skipped to two seconds before the end (still `from`), then real
/// ticks until the state changes, at most four seconds. Returns the new state.
pub fn leave_state(clock: &mut Clock, out: &mut Actor<'_>, from: &str, secs: u64) -> String {
    let p = panel(out);
    assert_eq!(p.state, from);
    assert!(
        u64::from(p.remain_ms) <= secs * 1000,
        "{from}: {} ms left of {secs} s",
        p.remain_ms
    );
    let left = u64::from(p.remain_ms) / 1000;
    if left > 3 {
        clock.skip(out, (left - 2) * TPS);
        assert_eq!(panel(out).state, from, "{from}: two seconds before its end");
    }
    for _ in 0..4 * TPS {
        must(out.wait_ticks(1));
        let s = panel(out).state;
        if s != from {
            return s;
        }
    }
    panic!("{from} did not end after {secs} s");
}

/// The monsters of kind `id` alive in `world`: object ids.
pub fn alive(a: &mut Actor<'_>, world: u32, id: &str) -> Vec<u32> {
    let prop = must(a.define(id));
    must(a.find(&prop.to_string()))
        .into_iter()
        .filter(|h| h.kind != EntityKind::Player && h.prop == prop && h.world == world)
        .map(|h| h.obj_id)
        .collect()
}

/// How many monsters of kind `id` are alive in `world` (upstream's admin census: `Find` stops at 50 hits).
pub fn count(a: &mut Actor<'_>, world: u32, id: &str) -> usize {
    let prop = must(a.define(id));
    match must(a.query(AdminQuery::Census(flyff_common::WorldId(world)))) {
        AdminQueryResult::Census(c) => c
            .top
            .iter()
            .find(|t| t.prop == prop)
            .map_or(0, |t| usize::try_from(t.alive).unwrap()),
        other => panic!("census of {world}: {other:?}"),
    }
}

/// Goes to the monster `target` and kills it (`/ok`: one hit). A swing that misses sends nothing and the monster may
/// walk on: go to it again, a few times. `false` when it was dead or gone already (`Find` lists corpses).
pub fn slay(a: &mut Actor<'_>, target: u32) -> bool {
    for _ in 0..8 {
        let Ok(d) = a.inspect_object(target) else {
            return false; // gone
        };
        if d.hp == 0 {
            return false;
        }
        must(a.gm(&format!("/goto {} {} {}", d.x, d.y, d.z)));
        for _ in 0..30 {
            if a.in_view.contains(&target) {
                break;
            }
            must(a.wait_ticks(1));
        }
        if combat::kill(a, target).is_ok() {
            return true;
        }
    }
    panic!("{}: #{target} still alive", a.name);
}

/// Kills the script's `rows` in the room `world` as they spawn until `n` died.
pub fn clear(a: &mut Actor<'_>, world: u32, rows: &[Row], n: i32) {
    let mut done = 0;
    let mut idle = 0;
    while done < n {
        let mut any = false;
        for r in rows {
            for t in alive(a, world, &r.id) {
                if done == n {
                    return;
                }
                if slay(a, t) {
                    done += 1;
                    any = true;
                }
            }
        }
        if !any {
            idle += 1;
            assert!(idle < 20, "{done} of {n} killed, no more in world {world}");
            must(a.wait_ticks(15));
        }
    }
}

/// Goes to the side NPC `npc` and enters the guild's room; asserts the arrival at `spot`.
pub fn enter(a: &mut Actor<'_>, npc: &str, world: u32, spot: (f32, f32)) {
    must(travel::to_npc(a, npc));
    must(secret_room::enter(a));
    must(a.wait_ticks(3));
    assert_spot(a, world, spot, "entered");
}

/// Three actors `<tag>a`, `<tag>b`, `<tag>c` (level 30).
pub fn trio<'s>(server: &'s ours_testkit::TestServer, tag: &str) -> Vec<Actor<'s>> {
    ["a", "b", "c"]
        .iter()
        .map(|s| super::siege::spawn(server, &format!("{tag}{s}")))
        .collect()
}

pub fn ids(v: &[Actor<'_>]) -> Vec<u32> {
    v.iter().map(|a| a.character.0).collect()
}

/// Bids `penya` at the NPC `a` stands at: accepted, and exactly `pays` leaves the purse.
pub fn bid(a: &mut Actor<'_>, penya: i32, pays: i32) {
    let before = gold(a);
    let m = mark(a);
    must(secret_room::tender(a, penya));
    let done = (tid(a, "TID_GAME_SECRETROOM_TENDERCOMPLETE"), vec![]);
    assert_eq!(defined(a, m), vec![done], "{} bids {penya}", a.name);
    assert_eq!(
        before - gold(a),
        u64::try_from(pays).unwrap(),
        "{}: what the bid of {penya} takes",
        a.name
    );
}

/// Submits the line-up: accepted.
pub fn line_up(a: &mut Actor<'_>, ids: &[u32]) {
    let m = mark(a);
    must(secret_room::lineup(a, ids));
    let done = (tid(a, "TID_GAME_SECRETROOM_LINEUPCOMPLETE"), vec![]);
    assert_eq!(defined(a, m), vec![done], "{} lines up {ids:?}", a.name);
}

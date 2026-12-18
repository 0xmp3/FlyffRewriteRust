//! Siege setups shared by `guild_siege.rs` (the bid and the opening, issue #16) and `guild_siege_fight.rs` (the
//! fight, issue #26): `GuildCombat.txt` read here (never upstream's parse), a UTC server with a frozen wall clock, the
//! guilds at the siege level, and readers for what the siege sends. Upstream's admin siege panel is read as the
//! SUBJECT.

use super::guild::{found, gold, join, level_to, tid, tids};
use super::must;
use flyff_common::{GuildId, UnixMs};
use flyff_game::tick::WallClockSource;
use flyff_proto::pb::guild_combat::Sub;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::systems::{mail, presets, siege};
use ours_actor::{Actor, Failure, Report};
use ours_testkit::TestServer;

pub const DAY_MS: i64 = 86_400_000;
/// Ticks per second.
pub const TPS: u64 = 15;

/// One row of the `OPEN` block: (kind, wait in ms, command, param).
#[derive(Clone, Debug)]
pub struct Row {
    pub kind: String,
    pub wait_ms: i64,
    pub command: i64,
    pub param: i64,
}

/// `GuildCombat.txt`, read here.
pub struct Settings {
    pub join_penya: u32,
    pub guild_level: usize,
    pub min_guilds: usize,
    pub max_guilds: usize,
    pub max_life: i32,
    pub max_join_member: usize,
    pub max_war_player: usize,
    pub max_map_time: i64,
    pub guild_percent: i64,
    pub player_percent: i64,
    pub cancel_percent: i64,
    pub not_request_percent: i64,
    /// `AUTO_OPEN_IDC`: (day 1..7 = Sunday..Saturday, hour, minute).
    pub open: (i64, i64, i64),
    /// The uncommented rows of the `OPEN` block, in order.
    pub script: Vec<Row>,
}

impl Settings {
    pub fn read() -> Settings {
        let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
        let b = std::fs::read(std::path::Path::new(&dir).join("GuildCombat.txt")).unwrap();
        let s = String::from_utf8_lossy(&b).into_owned();
        // `/* .. */` hides the GCSENDITEM block; nothing else of interest sits in one
        let mut text = String::new();
        let mut rest = s.as_str();
        while let Some(i) = rest.find("/*") {
            text.push_str(&rest[..i]);
            rest = rest[i..].find("*/").map_or("", |j| &rest[i + j + 2..]);
        }
        text.push_str(rest);
        let lines: Vec<String> = text
            .lines()
            .map(|l| l.split("//").next().unwrap().trim().to_owned())
            .collect();
        let key = |k: &str| -> i64 {
            lines
                .iter()
                .find_map(|l| {
                    let mut w = l.split_whitespace();
                    (w.next() == Some(k)).then(|| w.next().unwrap().parse().unwrap())
                })
                .unwrap_or_else(|| panic!("GuildCombat.txt: no {k}"))
        };
        let i = lines.iter().position(|l| l == "AUTO_OPEN_IDC").unwrap();
        let row: Vec<i64> = lines[i + 1..]
            .iter()
            .find(|l| !l.is_empty() && *l != "{")
            .unwrap()
            .split_whitespace()
            .map(|t| t.parse().unwrap())
            .collect();
        let o = lines
            .iter()
            .position(|l| l.split_whitespace().next() == Some("OPEN"))
            .unwrap();
        let script = lines[o + 1..]
            .iter()
            .skip_while(|l| *l != "{")
            .skip(1)
            .take_while(|l| *l != "}")
            .filter(|l| !l.is_empty())
            .map(|l| {
                let w: Vec<&str> = l.split_whitespace().collect();
                Row {
                    kind: w[0].to_owned(),
                    wait_ms: w[1].parse().unwrap(),
                    command: w[2].parse().unwrap(),
                    param: w[3].parse().unwrap(),
                }
            })
            .collect();
        Settings {
            join_penya: u32::try_from(key("JOINPENYA")).unwrap(),
            guild_level: usize::try_from(key("GUILDLEVEL")).unwrap(),
            min_guilds: usize::try_from(key("MINJOINGUILDSIZE")).unwrap(),
            max_guilds: usize::try_from(key("MAXJOINGUILDSIZE")).unwrap(),
            max_life: i32::try_from(key("MAXPLAYERLIFE")).unwrap(),
            max_join_member: usize::try_from(key("MAXJOINMEMBERSIZE")).unwrap(),
            max_war_player: usize::try_from(key("MAXWARPLAYER")).unwrap(),
            max_map_time: key("MAXMAPTIME"),
            guild_percent: key("MAXGUILDPERCENT"),
            player_percent: key("MAXPLAYERPERCENT"),
            cancel_percent: key("REQUESTCANCLEPERCENT"),
            not_request_percent: key("NOTREQUESTPERCENT"),
            open: (row[0], row[1], row[2]),
            script,
        }
    }

    /// Seconds from the row that sets the war state `war` to the row that sets the next war state (`ProcessCommand`:
    /// a row runs, then the script waits its `dwTime`); for 100 (`NOTENTER_STATE`, set by the opening itself) from
    /// the first row.
    pub fn secs_in(&self, war: i64) -> i64 {
        let start = if war == 100 {
            0
        } else {
            self.script
                .iter()
                .position(|r| r.kind == "WARSTATE" && r.command == war)
                .unwrap_or_else(|| panic!("no WARSTATE {war}"))
        };
        let mut ms = 0;
        for (n, r) in self.script[start..].iter().enumerate() {
            if r.kind == "WARSTATE" && (n > 0 || war == 100) {
                break;
            }
            ms += r.wait_ms;
        }
        ms / 1000
    }
}

/// The server: UTC for the weekly schedule.
pub fn start() -> Option<TestServer> {
    super::start_with(&[("server.timezone", toml::Value::String("UTC".to_owned()))])
}

/// A frozen wall clock, moved by hand.
pub struct Clock {
    pub cell: flyff_game::tick::WallClockCell,
    pub ms: i64,
}

impl Clock {
    /// Frozen on Monday 12:00 UTC of next week (the first boundary crossings land before any bid).
    pub fn freeze(server: &TestServer) -> Clock {
        let cell = server.handle().wall_clock();
        let days = cell.now_ms().0.div_euclid(DAY_MS);
        let sunday = days - (days + 4).rem_euclid(7); // 1970-01-01 was a Thursday
        let ms = (sunday + 7 + 1) * DAY_MS + 12 * 3_600_000;
        cell.set_source(WallClockSource::Fixed(UnixMs(ms)));
        Clock { cell, ms }
    }

    /// Moves to `day` (1..7 = Sunday..Saturday, retail's `GetDayOfWeek`) of this week at `h:m:s`.
    pub fn set(&mut self, day: i64, h: i64, m: i64, s: i64) {
        let days = self.ms.div_euclid(DAY_MS);
        let sunday = days - (days + 4).rem_euclid(7);
        self.ms = (sunday + day - 1) * DAY_MS + ((h * 60 + m) * 60 + s) * 1000;
        assert!(
            self.cell.set_manual_ms(UnixMs(self.ms)),
            "the clock is manual"
        );
    }

    /// `Actor::skip` puts the clock back on the running system clock plus an offset: freeze it again, `secs` on.
    pub fn refreeze(&mut self, secs: i64) {
        self.ms += secs * 1000;
        self.cell
            .set_source(WallClockSource::Fixed(UnixMs(self.ms)));
    }

    /// `a` skips `ticks` of game time, the wall clock follows (frozen again).
    pub fn skip(&mut self, a: &mut Actor<'_>, ticks: u64) {
        if ticks == 0 {
            return;
        }
        must(a.skip(ticks));
        self.refreeze(i64::try_from(ticks / TPS).unwrap());
    }
}

/// An actor with `merc30` (level 30, in Flaris).
pub fn spawn<'h>(server: &'h TestServer, name: &str) -> Actor<'h> {
    let mut a = must(Actor::spawn(server, name));
    must(presets::apply(&mut a, "merc30"));
    a
}

/// A level-`lv` guild named `name`: `members[0]` its master, the rest joined.
pub fn guild_at(members: &mut [Actor<'_>], name: &str, lv: usize) -> GuildId {
    let (m, rest) = members.split_first_mut().unwrap();
    let (a, b) = rest.split_at_mut(1);
    let g = found(m, &mut a[0], &mut b[0], name);
    for x in b.iter_mut().skip(1) {
        join(m, x, g);
    }
    level_to(m, g, lv);
    g
}

/// The text of `name` from the loaded tables with retail's printf conversions filled in order.
pub fn text(a: &Actor<'_>, name: &str, args: &[&str]) -> String {
    let mut s = a.host().data().texts.get(tid(a, name)).to_owned();
    for v in args {
        let i = ["%d", "%s", "%u"]
            .iter()
            .filter_map(|p| s.find(p))
            .min()
            .unwrap_or_else(|| panic!("{name}: no conversion left for {v}"));
        s.replace_range(i..i + 2, v);
    }
    s
}

/// The `Text` lines `a` got since `mark`: (kind, text); kind 1 a chat line (`AddText`), 2 a message box
/// (`AddDiagText`).
pub fn lines(a: &Actor<'_>, mark: usize) -> Vec<(u32, String)> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::Text(t) => Some((t.kind, t.text.clone())),
            _ => None,
        })
        .collect()
}

/// The system notices `a` got since `mark`.
pub fn notices(a: &Actor<'_>, mark: usize) -> Vec<String> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::SystemNotice(n) => Some(n.text.clone()),
            _ => None,
        })
        .collect()
}

/// Sends a request and asserts `a` got the line `(kind, want)` since, and that its penya did not move.
pub fn refused_line<'s>(
    a: &mut Actor<'s>,
    kind: u32,
    want: &str,
    f: impl FnOnce(&mut Actor<'s>) -> Result<Report, Failure>,
) {
    let before = gold(a);
    let mark = a.log.len();
    must(f(a));
    let got = lines(a, mark);
    assert!(
        got.iter().any(|(k, t)| *k == kind && t == want),
        "{}: ({kind}, {want:?}) expected, got {got:?} / tids {:?}",
        a.name,
        tids(a, mark)
    );
    assert_eq!(gold(a), before, "{}: no penya moved", a.name);
}

/// The ranked bidders as upstream's panel has them: (guild id, fee) in rank order.
pub fn ranking(a: &mut Actor<'_>) -> Vec<(u32, u32)> {
    let mut b: Vec<_> = must(siege::panel(a))
        .bidders
        .into_iter()
        .filter_map(|r| r.rank.map(|k| (k, r.guild.id, r.fee)))
        .collect();
    b.sort_by_key(|r| r.0);
    b.into_iter().map(|(_, g, f)| (g, f)).collect()
}

/// The `GuildCombat` subs `a` got since `mark` that `f` picks, in order (with the tick each came in).
pub fn gc<T>(a: &mut Actor<'_>, mark: usize, f: impl Fn(&Sub) -> Option<T>) -> Vec<(u64, T)> {
    must(a.drain());
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::GuildCombat(g) => g.sub.as_ref().and_then(&f).map(|t| (e.tick, t)),
            _ => None,
        })
        .collect()
}

/// [`gc`] without the ticks.
pub fn gcs<T>(a: &mut Actor<'_>, mark: usize, f: impl Fn(&Sub) -> Option<T>) -> Vec<T> {
    gc(a, mark, f).into_iter().map(|(_, t)| t).collect()
}

/// The guild names of `GC_REQUEST_STATUS` (the window's ranking) after a `RequestStatus`.
pub fn status_names(a: &mut Actor<'_>) -> Vec<String> {
    let mark = a.log.len();
    must(siege::request_status(a));
    gcs(a, mark, |s| match s {
        Sub::GcRequestStatus(st) => Some(st.guild_names.clone()),
        _ => None,
    })
    .pop()
    .expect("a GC_REQUEST_STATUS")
}

/// The gold of every mail with gold in `a`'s box.
pub fn mailed_gold(a: &mut Actor<'_>) -> Vec<u32> {
    must(mail::mailbox(a));
    mail::last_box(a)
        .unwrap_or_default()
        .iter()
        .filter(|m| m.gold > 0)
        .map(|m| m.gold)
        .collect()
}

/// Moves the clock to the `AUTO_OPEN_IDC` day (of next week when `next_week`) ten seconds before the opening minute,
/// then ten seconds past it, and returns the system notices `out` got across the boundary.
pub fn saturday(
    clock: &mut Clock,
    out: &mut Actor<'_>,
    open: (i64, i64, i64),
    next_week: bool,
) -> Vec<String> {
    let (d, h, m) = open;
    if next_week {
        clock.ms += 7 * DAY_MS;
    }
    clock.set(d, h, m - 1, 50);
    must(out.wait_ticks(30));
    must(out.drain());
    let omark = out.log.len();
    clock.set(d, h, m, 10);
    must(out.wait_ticks(30));
    must(out.drain());
    notices(out, omark)
}

/// The bid window `a` (a master) is shown: (prize, its bid, the minimum).
pub fn bid_window(a: &mut Actor<'_>) -> (i64, u32, u32) {
    let mark = a.log.len();
    must(siege::window(a));
    gcs(a, mark, |s| match s {
        Sub::GcInWindow(w) => Some((w.prize, w.my_bid, w.min_bid)),
        _ => None,
    })
    .pop()
    .expect("a GC_IN_WINDOW")
}

/// The `GC_DIAGMESSAGE` texts `a` got since `mark`.
pub fn gc_diags(a: &mut Actor<'_>, mark: usize) -> Vec<String> {
    gcs(a, mark, |s| match s {
        Sub::GcDiagMessage(d) => Some(d.text.clone()),
        _ => None,
    })
}

/// The `GC_GCSTATE` states `a` got since `mark`.
pub fn gc_states(a: &mut Actor<'_>, mark: usize) -> Vec<i32> {
    gcs(a, mark, |s| match s {
        Sub::GcGcState(st) => Some(st.state),
        _ => None,
    })
}

/// The `GC_GCSTATE` war states `a` got since `mark`, with their ticks.
pub fn war_states(a: &mut Actor<'_>, mark: usize) -> Vec<(u64, i32)> {
    gc(a, mark, |s| match s {
        Sub::GcGcState(st) => Some(st.war_state),
        _ => None,
    })
}

//! Home grounds on VS19's data, and the reset (#181). The band and the time away are tested beside the code
//! (`src/roster/bands.rs`), a login at home and the ceiling after a relog in `host.rs`.
//!
//! Not covered: a home that a real player hunts on too (its bots see that when they are there), a server killed in the
//! middle of a reset (only the note it leaves).

#![allow(clippy::unwrap_used, clippy::print_stderr)]

use crate::common;

use flyff_common::rt::reply_pair;
use flyff_common::time::UnixTime;
use flyff_common::{AccountId, CharacterId};
use flyff_db::model::account::{CreatedVia, NewAccountRecord};
use flyff_db::ops::{AtomicBatch, AtomicKind, AtomicOutcome, DbOp};
use flyff_db::queries;
use flyff_game::GameInput;
use flyff_game::input::CreateCharacterRequest;
use flyff_rules::names::NameLimits;
use ours_actor::systems::{gm, stats};
use ours_actor::{Actor, Host};
use ours_bots::body::{Body, Parts, Stage};
use ours_bots::brain::Habits;
use ours_bots::brain::hunt::hunts_as;
use ours_bots::roster::accounts::Removed;
use ours_bots::roster::bands::{
    Away, HOME_LEVELS, Home, Homes, Progress, Spot, ceiling, ground_at,
};
use ours_bots::roster::classes::{SECOND_JOB_LEVEL, job_name, job_top, second_job};
use ours_bots::roster::levels::{level_between, level_within};
use ours_bots::roster::store::{self, Reset};
use ours_bots::roster::{Roster, Wanted, accounts, names, reset};
use ours_bots::types::{BotIndex, Class, Ground, Personality};
use ours_bots::world::grounds::{Grounds, SpawnRates};
use ours_bots::world::path::Maps;
use ours_testkit::TestServer;

fn grounds(s: &TestServer) -> Grounds {
    let data = s.handle().data();
    let maps = Maps::new(s.handle().derived().collision.clone(), &data);
    Grounds::build(&data, &maps, SpawnRates::default())
}

fn who(i: usize) -> (BotIndex, Personality) {
    let index = BotIndex(u32::try_from(i).unwrap());
    (index, names::personality(index))
}

#[test]
fn every_bot_gets_a_home_of_its_level_and_no_ground_is_too_full() {
    let Some(s) = common::start() else { return };
    let grounds = grounds(&s);
    let of = |homes: &Homes, bots: usize| {
        let mut n = vec![0; grounds.list().len()];
        for i in (0..bots).filter_map(|b| homes.ground(b)) {
            n[i] += 1;
        }
        n
    };

    // a hundred bots from level 1 to 60
    const BOTS: usize = 100;
    let level = |i: usize| level_within(BotIndex(u32::try_from(i).unwrap()), 60);
    let mut homes = Homes::new(BOTS);
    for i in 0..BOTS {
        let home = homes.settle(&grounds, i, who(i), level(i));
        let g = grounds
            .get(home.expect("a home for each of a hundred"))
            .unwrap();
        assert_eq!(g.area.world.0, 1, "{}", g.name);
        assert!(g.level.abs_diff(level(i)) <= HOME_LEVELS, "bot {i}: {g:?}");
        // there is room enough for each to have one that it hunts on by itself
        let habits = Habits::of(who(i).1);
        assert!(habits.takes(level(i)).contains(&g.level), "bot {i}: {g:?}");
        assert!(
            habits.bold || !g.aggressive || g.level <= level(i),
            "bot {i}: {g:?}"
        );
    }
    let full = of(&homes, BOTS);
    for (g, n) in grounds.list().iter().zip(&full) {
        assert!(*n <= g.room, "{n} bots on {}, room {}", g.name, g.room);
    }
    let used = full.iter().filter(|n| **n > 0).count();
    eprintln!(
        "100 bots on {used} grounds, at most {:?} on one",
        full.iter().max()
    );

    // it keeps its home while that fits, also when there is an emptier one; and gets another when it has outgrown it
    let before = homes.clone();
    let home = homes.ground(0).unwrap();
    assert_eq!(homes.settle(&grounds, 0, who(0), level(0)), Some(home));
    assert_eq!(homes, before);
    let grown = homes.settle(&grounds, 0, who(0), 30).unwrap();
    assert!(grounds.get(grown).unwrap().level.abs_diff(30) <= HOME_LEVELS);
    // asked again, it does not go back and forth
    assert_eq!(homes.settle(&grounds, 0, who(0), 30), Some(grown));

    // far too many of one level: the rooms fill up, and nobody gets one too many
    const MANY: usize = 1000;
    let mut homes = Homes::new(MANY);
    let mut given = Vec::new();
    for i in 0..MANY {
        let home = homes.settle(&grounds, i, who(i), 10);
        given.push(home);
        // one that it would walk away from only when there is no other
        let habits = Habits::of(who(i).1);
        let stays = |g: &Ground| {
            g.area.world.0 == 1
                && habits.takes(10).contains(&g.level)
                && (habits.bold || !g.aggressive || g.level <= 10)
        };
        if home.is_none_or(|h| !stays(grounds.get(h).unwrap())) {
            let full = of(&homes, MANY);
            let mut all = grounds.list().iter().zip(full);
            let free = all.find(|(g, n)| stays(g) && *n < g.room);
            assert_eq!(free, None, "bot {i}");
        }
    }
    let full = of(&homes, MANY);
    for (g, n) in grounds.list().iter().zip(&full) {
        assert!(*n <= g.room, "{n} bots on {}, room {}", g.name, g.room);
        if g.area.world.0 == 1 && g.level.abs_diff(10) <= HOME_LEVELS {
            assert_eq!(*n, g.room, "{} has room, and bots have no home", g.name);
        } else {
            assert_eq!(*n, 0, "{g:?}");
        }
    }
    let without = given
        .iter()
        .position(Option::is_none)
        .expect("all have one");
    assert_eq!(homes.settle(&grounds, without, who(without), 10), None);
    // one goes elsewhere: its place is free for the next one that asks
    let left = homes.ground(3).unwrap();
    let moved = homes.settle(&grounds, 3, who(3), 40).unwrap();
    assert_ne!(moved, left);
    assert_eq!(
        homes.settle(&grounds, without, who(without), 10),
        Some(left)
    );
}

/// Madrigal has no monsters of level 120, and those above are for masters and heroes: from 115 on they live where one of 114 does.
#[test]
fn there_is_a_home_for_each_level_up_to_120() {
    let Some(s) = common::start() else { return };
    let grounds = grounds(&s);
    let above = grounds.list().iter().filter(|g| g.area.world.0 == 1);
    assert!(above.map(|g| g.level).max() > Some(120));
    for level in 1..=120 {
        // some of each personality
        for i in 0..12 {
            let mut homes = Homes::new(i + 1);
            let home = homes.settle(&grounds, i, who(i), level);
            let g = grounds.get(home.expect("a home")).unwrap();
            let far = g.level.abs_diff(hunts_as(level));
            assert!(far <= HOME_LEVELS, "bot {i} of {level}: {g:?}");
            assert_eq!(g.area.world.0, 1, "bot {i} of {level}: {g:?}");
            assert!(g.level <= 119, "bot {i} of {level}: {g:?}");
            // asked again, it does not go back and forth
            assert_eq!(homes.settle(&grounds, i, who(i), level), home);
        }
    } // more of 120 than there is room for: nobody is sent up, the rest waits
    const MANY: usize = 300;
    let mut homes = Homes::new(MANY);
    let all: Vec<u32> = (0..MANY)
        .filter_map(|i| homes.settle(&grounds, i, who(i), 120))
        .map(|g| grounds.get(g).unwrap().level)
        .collect();
    assert!(all.iter().all(|l| (111..=117).contains(l)), "{all:?}");
    assert!((100..MANY).contains(&all.len()), "{}", all.len());
}

/// At the top it keeps its home as well, though another ground of the same level has become emptier. (Another monster's lines become
/// one more of level 114 here.)
#[test]
fn who_is_of_the_highest_levels_keeps_its_home() {
    let Some(s) = common::start() else { return };
    let mut data = (*s.handle().data()).clone();
    let (from, to) = {
        let all = grounds(&s);
        let of = |level| {
            let mut all = all.list().iter();
            let g = all.find(|g| g.area.world.0 == 1 && g.level == level);
            g.unwrap().monster
        };
        (of(119), of(114))
    };
    let folder = data.worlds.folders.get_mut("wdmadrigal").unwrap();
    for line in folder.respawns.iter_mut().filter(|l| l.index == from) {
        line.index = to;
    }
    let maps = Maps::new(s.handle().derived().collision.clone(), &data);
    let grounds = Grounds::build(&data, &maps, SpawnRates::default());
    let mut top: Vec<u32> = grounds
        .list()
        .iter()
        .filter(|g| g.monster == to)
        .map(|g| g.room)
        .collect();
    top.sort_unstable();
    assert!(top.len() >= 2 && top[top.len() - 2] >= 2, "{top:?}");
    for level in [118, 119, 120] {
        for how in [Personality::Noob, Personality::Casual, Personality::Pro] {
            let what = format!("{how:?} of {level}");
            let who = (BotIndex(0), how);
            let mut homes = Homes::new(20);
            let home = homes.settle(&grounds, 0, who, level).expect("a home");
            let g = grounds.get(home).unwrap();
            // what it hunts by itself: all of them as one of 114
            let own = match how {
                Personality::Noob => 112..=114,
                Personality::Casual => 112..=115,
                Personality::Pro => 114..=116,
            };
            assert!(own.contains(&g.level), "{what}: {g:?}");
            // it stays on every ground of these levels, and on no other: so who lived at 117 or 118 by the older rule moves
            for lives in 114 - HOME_LEVELS..=118 {
                let there = |g: &&Ground| g.area.world.0 == 1 && g.level == lives;
                let old = grounds.list().iter().position(|g| there(&g)).unwrap();
                let mut other = Homes::new(1);
                other.restore(&grounds, 0, Spot::of(grounds.get(old).unwrap()));
                assert_eq!(other.ground(0), Some(old), "{what}");
                let now = other.settle(&grounds, 0, who, level).unwrap();
                assert_eq!(now == old, own.contains(&lives), "{what} at {lives}");
                let now = grounds.get(now).unwrap();
                assert!(own.contains(&now.level), "{what} from {lives}: {now:?}");
            }
            // others take all places but its own: now the other ground of that level is emptier
            for bot in 1..g.room as usize {
                homes.restore(&grounds, bot, Spot::of(g));
                assert_eq!(homes.ground(bot), Some(home), "{what}");
            }
            let again = homes.settle(&grounds, 0, who, level);
            assert_eq!(again, Some(home), "{what}");
        }
    }
}

/// The home of the play test: two bots of each level from 60 to 120, and as many again at the top. All of those from 115 on live
/// where one of 114 does.
#[test]
fn many_bots_of_the_highest_levels_all_find_homes() {
    let Some(s) = common::start() else { return };
    let grounds = grounds(&s);
    let number = |i: usize| BotIndex(u32::try_from(i).unwrap());
    let two_of_each = (0..122).map(|i| level_between(number(i), 60, 120));
    let more = (0..60).map(|i| level_between(number(i), 115, 120));
    let levels: Vec<u32> = two_of_each.chain(more).collect();
    let mut homes = Homes::new(levels.len());
    for (i, level) in levels.into_iter().enumerate() {
        let home = homes.settle(&grounds, i, who(i), level);
        let g = grounds.get(home.expect("a home for each")).unwrap();
        // (one takes in need what it does not hunt by itself: up to three levels away)
        assert!(
            level < 115 || (111..=117).contains(&g.level),
            "bot {i} of {level}: {g:?}"
        );
        assert!(
            g.level.abs_diff(level.min(114)) <= HOME_LEVELS,
            "bot {i} of {level}: {g:?}"
        );
    }
}

/// Spread over all levels, as the host deals them: one after the other.
#[test]
fn bots_of_all_levels_find_homes_and_no_ground_is_too_full() {
    let Some(s) = common::start() else { return };
    let grounds = grounds(&s);
    for bots in [100, 200, 300, 500] {
        let mut homes = Homes::new(bots);
        let level = |i: usize| level_within(BotIndex(u32::try_from(i).unwrap()), 120);
        let mut without = Vec::new();
        for i in 0..bots {
            match homes.settle(&grounds, i, who(i), level(i)) {
                Some(g) => {
                    let g = grounds.get(g).unwrap();
                    assert!(
                        g.level.abs_diff(hunts_as(level(i))) <= HOME_LEVELS,
                        "bot {i}: {g:?}"
                    );
                }
                None => without.push(level(i)),
            }
        }
        without.sort_unstable();
        eprintln!(
            "{bots} bots from level 1 to 120: {} without a home, levels {without:?}",
            without.len()
        );
        for (i, g) in grounds.list().iter().enumerate() {
            let n = (0..bots).filter(|b| homes.ground(*b) == Some(i)).count();
            assert!(
                n <= g.room as usize,
                "{n} bots on {}, room {}",
                g.name,
                g.room
            );
        }
        if bots <= 200 {
            assert_eq!(without, [0; 0], "of {bots} bots");
        }
    }
}

#[test]
fn a_home_is_found_again_while_it_has_room() {
    let Some(s) = common::start() else { return };
    let grounds = grounds(&s);
    let at = |i: usize| grounds.get(i).unwrap();
    let small = (0..grounds.list().len())
        .find(|i| at(*i).room == 2 && at(*i).area.world.0 == 1)
        .unwrap();
    let text = serde_json::to_string(&Spot::of(at(small))).unwrap();
    let spot: Spot = serde_json::from_str(&text).unwrap();
    let mut homes = Homes::new(4);
    for bot in 0..3 {
        homes.restore(&grounds, bot, spot);
    }
    // the settings may have changed since it was given to more
    assert_eq!(
        [0, 1, 2].map(|b| homes.ground(b)),
        [Some(small), Some(small), None]
    );
    let gone = Spot {
        monster: u32::MAX,
        ..spot
    };
    homes.restore(&grounds, 3, gone);
    assert_eq!(homes.ground(3), None);
    // and by its entry, for the brain
    let found = ground_at(&grounds, at(small).entry, at(small).level).unwrap();
    assert_eq!(at(found).entry, at(small).entry);
    let begin = ours_bots::roster::NURSERY;
    assert_eq!(ground_at(&grounds, begin, 1), None);
}

#[test]
fn two_hours_away_give_some_exp_at_every_level() {
    let Some(s) = common::start() else { return };
    let away = Away::new(&s.handle().data(), &grounds(&s));
    const HOUR: u64 = 3600 * 15;
    let mut line = String::new();
    // (a first job ends at 60, a second one at 120)
    for level in 1..=119 {
        let from = Progress { level, exp: 0 };
        let (to, exp) = away.gain(from, 2 * HOUR, Some(level + 3));
        assert!(exp > 0, "level {level}");
        assert!(to.level <= level + 3);
        line += &format!("{level}->{} ", to.level);
    }
    eprintln!("two hours away, with a band of 3: {line}");
    let last = Progress { level: 120, exp: 0 };
    let top = job_top(second_job(Class::Blade));
    assert_eq!(away.gain(last, 2 * HOUR, Some(top)), (last, 0));
}

/// The amounts are large up there. `/giveexp` takes each, and the server comes to the same level and EXP.
#[test]
fn the_server_gives_a_grown_bot_what_was_reckoned() {
    let Some(s) = common::start() else { return };
    let away = Away::new(&s.handle().data(), &grounds(&s));
    const HOUR: u64 = 3600 * 15;
    let mut a = Actor::spawn(&s, "Grown").unwrap();
    let job = second_job(Class::Blade);
    let mut crossed = 0;
    for level in [SECOND_JOB_LEVEL, 70, 85, 100, 110, 117, 119] {
        let stop = ceiling(level, 3).unwrap();
        gm::line(&mut a, &format!("/lv {} {level}", job_name(job))).unwrap();
        gm::line(&mut a, &format!("/expceiling {stop}")).unwrap();
        // so near to the next level that the time away crosses it
        let need = s.handle().data().exp.character[level as usize + 1].exp1;
        gm::line(&mut a, &format!("/giveexp {}", need - 1000)).unwrap();
        assert_eq!(stats::progress(&a).level, level);
        for ticks in [HOUR / 7, 2 * HOUR] {
            let p = stats::progress(&a);
            let from = Progress {
                level: p.level,
                exp: p.exp,
            };
            let (to, exp) = away.gain(from, ticks, Some(stop.min(job_top(job))));
            assert!(exp > 0, "{from:?}");
            gm::line(&mut a, &format!("/giveexp {exp}")).unwrap();
            let p = stats::progress(&a);
            eprintln!("{from:?} + {exp} = {to:?}");
            assert_eq!((p.level, p.exp), (to.level, to.exp), "{from:?} + {exp}");
            crossed += to.level - from.level;
            if to.level == 120 {
                break;
            }
        }
    }
    assert_eq!(crossed, 7);
    a.leave().unwrap();
}

// ---- the reset ----

fn open(s: &TestServer, count: u32) -> Vec<CharacterId> {
    let r = Roster::open(s, NameLimits::default(), s.home(), &Wanted::new(count));
    assert_eq!(r.failed(), []);
    r.bots().iter().map(|b| b.character).collect()
}

fn characters(s: &TestServer, account: AccountId) -> Vec<(CharacterId, String, u16)> {
    s.persist()
        .read_blocking(move |c| queries::character_list(c, account))
        .unwrap()
        .into_iter()
        .map(|e| (e.id, e.name, e.level))
        .collect()
}

/// A player whose account has the very name of bot 1's, with a character made as in the lobby.
fn namesake(s: &TestServer) -> AccountId {
    let record = NewAccountRecord::new("pbot0001", "a hash", UnixTime(1), CreatedVia::Web);
    let made = s.persist().call_blocking(AtomicBatch::of_ops(
        AtomicKind::Other("test"),
        vec![DbOp::CreateAccount(record)],
    ));
    let account = match made {
        Ok(AtomicOutcome::AccountCreated(id)) => id,
        other => panic!("{other:?}"),
    };
    let (reply, answer) = reply_pair();
    let req = CreateCharacterRequest {
        slot: 0,
        name: "Namesake".to_owned(),
        sex: 0,
        hair_mesh: 0,
        head_mesh: 0,
        skin_set: 0,
        bank_pin: *b"1234",
    };
    let input = GameInput::CreateCharacter {
        account,
        req: Box::new(req),
        reply,
    };
    s.game().send(input).unwrap();
    let made = s.stepping(600, move || answer.recv()).unwrap();
    made.expect("the player's character");
    account
}

#[test]
fn a_reset_removes_the_bots_once_and_nobody_else() {
    let Some(s) = common::start() else { return };
    let home = s.home().to_owned();
    // two real players: one of them has an account that is called like a bot's
    let mut a = Actor::spawn(&s, "Realplayer").unwrap();
    let mut players = vec![a.account];
    a.leave().unwrap();
    players.push(namesake(&s));
    let real = || {
        players
            .iter()
            .map(|p| characters(&s, *p))
            .collect::<Vec<_>>()
    };
    let before = real();
    assert!(before.iter().all(|c| c.len() == 1), "{before:?}");

    let first = open(&s, 3);
    // not asked for: nothing happens, and nothing is written
    reset(&s, &home, Some(false)).unwrap();
    assert!(!home.join(store::RESET_FILE).exists());
    assert_eq!(open(&s, 3), first);

    // one that cannot be written down is not done: it would be done again at every start
    let block = home.join("playerbots.reset.tmp");
    std::fs::create_dir(&block).unwrap();
    reset(&s, &home, Some(true)).unwrap();
    assert_eq!(open(&s, 3), first, "removed, and nothing says so");
    std::fs::remove_dir(&block).unwrap();

    // asked for: all are new, also bot 2, which is more than there are to be now
    reset(&s, &home, Some(true)).unwrap();
    assert!(
        [store::FILE, store::COPY]
            .iter()
            .all(|f| !home.join(f).exists())
    );
    let second = open(&s, 2);
    assert!(second.iter().all(|c| !first.contains(c)), "{second:?}");
    let third_bot = open(&s, 3)[2];
    assert!(!first.contains(&third_bot));
    let second = [second, vec![third_bot]].concat();
    assert_eq!(real(), before, "a player's character");

    // it stays in the settings: once is enough, also when the bots' file is lost
    reset(&s, &home, Some(true)).unwrap();
    assert_eq!(open(&s, 3), second);
    for f in [store::FILE, store::COPY] {
        std::fs::remove_file(home.join(f)).unwrap();
    }
    reset(&s, &home, Some(true)).unwrap();
    assert_eq!(open(&s, 3), second, "removed again");

    // a mistyped value takes nothing back: who corrects it does not lose the bots
    assert_eq!(reset(&s, &home, None), Ok(None));
    assert_eq!(Reset::read(&home), Reset::Done);
    assert_eq!(reset(&s, &home, Some(true)), Ok(None));
    assert_eq!(open(&s, 3), second);

    // taken back, and asked for again
    reset(&s, &home, Some(false)).unwrap();
    assert_eq!(open(&s, 3), second);
    reset(&s, &home, Some(true)).unwrap();
    let third = open(&s, 3);
    assert!(third.iter().all(|c| !second.contains(c)), "{third:?}");

    // cut short: it goes on at the next start
    Reset::Begun.write(&home).unwrap();
    reset(&s, &home, Some(true)).unwrap();
    assert_eq!(Reset::read(&home), Reset::Done);
    assert!(open(&s, 3).iter().all(|c| !third.contains(c)));
    assert_eq!(real(), before, "a player's character");
    // nor is anybody but the bots looked at
    let all = Removed {
        removed: 3,
        stayed: vec![],
    };
    assert_eq!(accounts::delete_characters(&s), Ok(all));
    assert_eq!(real(), before, "a player's character");
}

/// The game deletes nobody who is online. The host never resets then, but it is one way to be refused.
#[test]
fn a_bot_that_the_game_does_not_delete_stays_as_it_is() {
    let Some(s) = common::start() else { return };
    let home = s.home().to_owned();
    let mut r = Roster::open(&s, NameLimits::default(), &home, &Wanted::new(3));
    let bots = r.bots().to_vec();
    let place = bots[1].place;
    assert!(r.remember(BotIndex(1), place, 7));
    let level = 6;
    let lives = Home {
        level,
        ground: None,
    };
    r.set_home(BotIndex(1), lives);
    r.save().unwrap();
    drop(r);
    let known = |i| store::Store::open(&home).get(BotIndex(i)).copied();
    let before = known(1).unwrap();

    let mut body = Body::join(Parts::of(&s, None), bots[1].account, bots[1].character);
    for _ in 0..3000 {
        if body.step() == Stage::InWorld {
            break;
        }
        s.step(1).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(body.stage(), Stage::InWorld);
    let done = reset(&s, &home, Some(true)).unwrap().unwrap();
    let expected = Removed {
        removed: 2,
        stayed: vec![bots[1].character],
    };
    assert_eq!(done, expected);
    assert_eq!(
        done.to_string(),
        "2 bot characters were removed, 1 could not be removed and play on (to try again start the server once with \
         reset = false, then with true: that removes all bots)"
    );
    // what is known of it is kept, and nothing of the others
    assert_eq!([known(0), known(1), known(2)], [None, Some(before), None]);
    let now = open(&s, 3);
    assert_eq!(now[1], bots[1].character);
    assert!(now[0] != bots[0].character && now[2] != bots[2].character);
    // once is once: it is not tried again at the next start, which would hit the new ones too
    assert_eq!(reset(&s, &home, Some(true)), Ok(None));
    assert_eq!(open(&s, 3), now);
}

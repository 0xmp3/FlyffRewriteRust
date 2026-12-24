//! The same bots at every start (#162): accounts, characters, the remembered file and the starting gear, on a VS19 test
//! server. What needs no server (the draw itself, the shares, the spread of the levels, the file format) is tested beside
//! the code in `src/roster/`.
//!
//! Not covered: a player's account that is deleted later (upstream has no such operation), all eight account names of a
//! bot taken by players, two bots drawing the same first name (the
//! game refuses it like a player's).
//!
//! `FLYFF_RESOURCE_VS19` set: `cargo nextest run --cargo-profile fasttest -p ours-bots-tests -E 'test(/^roster::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr)]

use crate::common;

use flyff_common::defs::item::{
    II_ARM_F_VAG_BOOTS01, II_ARM_F_VAG_GAUNTLET01, II_ARM_F_VAG_HELMET02, II_ARM_F_VAG_SUIT01,
    II_ARM_M_VAG_BOOTS02, II_ARM_M_VAG_BOOTS03, II_ARM_M_VAG_GAUNTLET02, II_ARM_M_VAG_GAUNTLET03,
    II_ARM_M_VAG_HELMET02, II_ARM_M_VAG_HELMET03, II_ARM_M_VAG_SUIT02, II_ARM_M_VAG_SUIT03,
    II_WEA_SWO_CRIMSON, II_WEA_SWO_HANDCLAW, II_WEA_SWO_LONG,
};
use flyff_common::defs::neuz::PARTS_RWEAPON;
use flyff_common::rt::reply_pair;
use flyff_common::time::UnixTime;
use flyff_common::{AccountId, CharacterId, WorldId};
use flyff_db::model::account::{AccountListFilter, CreatedVia, NewAccountRecord};
use flyff_db::ops::{AtomicBatch, AtomicKind, AtomicOutcome, DbOp};
use flyff_db::{password, queries};
use flyff_game::GameInput;
use flyff_game::input::CreateCharacterRequest;
use flyff_rules::names::{NameLimits, validate_character_name};
use ours_actor::actor::ACTOR_ACCOUNT_MARK;
use ours_actor::systems::{combat, gm, items, stats};
use ours_actor::{Actor, Host};
use ours_bots::roster::accounts::BOT_ACCOUNT_MARK;
use ours_bots::roster::bands::Home;
use ours_bots::roster::levels::Start;
use ours_bots::roster::{Bot, NURSERY, Roster, Wanted, classes, levels, names, store};
use ours_bots::types::{BotIndex, Class, Identity, Place, Shares};
use ours_testkit::TestServer;
use std::collections::HashSet;
use std::io::{Read, Write};

/// The password of the test's players, as the client sends it: 32 hex digits.
const PWHASH: &str = "0123456789abcdef0123456789abcdef";

fn open(s: &TestServer, count: u32) -> Roster {
    open_as(s, &Wanted::new(count))
}

fn open_as(s: &TestServer, wanted: &Wanted) -> Roster {
    let r = Roster::open(s, NameLimits::default(), s.home(), wanted);
    assert_eq!(r.failed(), []);
    assert_eq!(r.bots().len(), wanted.count as usize);
    r
}

/// Only bots of `class`.
fn only(class: Class) -> Shares {
    let mut shares = Shares::default();
    for c in Class::ALL {
        shares.set(c, u32::from(c == class));
    }
    shares
}

fn classes_of(r: &Roster) -> Vec<Class> {
    r.bots().iter().map(|b| b.identity.class).collect()
}

/// Every account whose name contains `part`: name and number of characters.
fn accounts(s: &TestServer, part: &str) -> Vec<(String, u32)> {
    let filter = AccountListFilter {
        name_substr: Some(part.to_owned()),
        ..AccountListFilter::default()
    };
    s.persist()
        .read_blocking(move |c| queries::list_accounts(c, &filter, UnixTime(0)))
        .unwrap()
        .into_iter()
        .map(|a| (a.name, a.characters))
        .collect()
}

/// The first names bot `index` would take on this server.
fn wanted(s: &TestServer, index: u32) -> Vec<String> {
    names::names(BotIndex(index), &s.data().name_rules, NameLimits::default())
        .take(2)
        .collect()
}

/// A player's account, with the password [`PWHASH`].
fn player_account(s: &TestServer, account: &str) -> AccountId {
    let hash = password::hash_pwhash(PWHASH).unwrap();
    let record = NewAccountRecord::new(account, hash, UnixTime(1), CreatedVia::Web);
    let made = s.persist().call_blocking(AtomicBatch::of_ops(
        AtomicKind::Other("test"),
        vec![DbOp::CreateAccount(record)],
    ));
    match made {
        Ok(AtomicOutcome::AccountCreated(id)) => id,
        other => panic!("{account}: {other:?}"),
    }
}

fn player_character(s: &TestServer, account: AccountId, name: &str) -> CharacterId {
    let (reply, answer) = reply_pair();
    let req = CreateCharacterRequest {
        slot: 0,
        name: name.to_owned(),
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
    s.stepping(600, move || answer.recv())
        .unwrap()
        .expect("the player's character")
}

/// The remembered file as JSON.
fn file(s: &TestServer) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(s.home().join(store::FILE)).unwrap()).unwrap()
}

#[test]
fn the_first_start_creates_and_the_second_finds() {
    let Some(mut s) = common::start() else {
        return;
    };
    let mut first = open(&s, 20);
    for b in first.bots() {
        let i = &b.identity;
        eprintln!(
            "{:>2}  {:<16} {:?} {:?} level {}",
            i.index.0, i.name, i.personality, i.class, b.start.level
        );
    }
    let data = s.data();
    let mut seen = HashSet::new();
    let begin = first.bots()[0].place;
    for (n, b) in first.bots().iter().enumerate() {
        let i = &b.identity;
        assert_eq!(i.index, BotIndex(n as u32));
        assert_eq!(
            validate_character_name(&i.name, &data.name_rules, 4, 16),
            Ok(i.name.as_str())
        );
        assert!(seen.insert(i.name.to_lowercase()), "{} twice", i.name);
        assert_eq!(i.personality, names::personality(i.index));
        assert_eq!(b.start.level, levels::start_level(i.index));
        assert_eq!(
            b.start,
            Start::of(&data, i.index, i.class, i.sex, b.start.level),
            "{}",
            i.name
        );
        // new characters begin at one spot (give or take the server's scatter), at level 1
        assert!(b.new && b.level == 1, "{b:?}");
        assert!(b.place.distance(begin).unwrap() < 50.0, "{b:?}");
        // but nobody is there to be seen yet
        let id = b.account;
        let list = s
            .persist()
            .read_blocking(move |c| queries::character_list(c, id))
            .unwrap();
        assert_eq!(
            (list[0].world_id, list[0].pos[0], list[0].pos[2]),
            (NURSERY.world.0, NURSERY.x, NURSERY.z)
        );
        let account = s
            .persist()
            .read_blocking(move |c| queries::account_by_id(c, id))
            .unwrap()
            .unwrap();
        assert_eq!(account.password_hash, BOT_ACCOUNT_MARK);
        assert_eq!(account.authority, b'F');
    }
    let sexes: HashSet<u8> = first.bots().iter().map(|b| b.identity.sex).collect();
    assert_eq!(sexes.len(), 2);
    // 20 bots: every class, by its share
    let dealt = classes_of(&first);
    let of = Class::ALL.map(|c| dealt.iter().filter(|d| **d == c).count());
    assert!(of[..7].iter().all(|n| (2..=3).contains(n)), "{of:?}");
    assert!((1..=2).contains(&of[7]) && of[8] <= 1, "{of:?}");

    // one bot has played
    let there = Place {
        world: WorldId(1),
        x: 7000.5,
        z: 3300.25,
    };
    let nowhere = Place {
        x: f32::NAN,
        ..there
    };
    // (as the host does, before anybody plays)
    let level = first.bots()[3].start.level;
    let home = Home {
        level,
        ground: None,
    };
    first.set_home(BotIndex(3), home);
    assert!(first.remember(BotIndex(3), there, 5));
    assert!(!first.remember(BotIndex(3), nowhere, 6), "a NaN was taken");
    assert!(
        !first.remember(BotIndex(20), there, 5),
        "there is no bot 20"
    );
    first.save().unwrap();
    let before: Vec<Bot> = first.bots().to_vec();
    assert_eq!(
        (before[3].new, before[3].level, before[3].place),
        (false, 5, there)
    );
    let made = accounts(&s, "");

    s.restart().unwrap();
    let second = open(&s, 20);
    assert_eq!(second.bots(), before);
    assert_eq!(accounts(&s, ""), made, "accounts or characters were added");
    assert_eq!(made.iter().filter(|a| a.0.starts_with("pbot")).count(), 20);
    assert!(made.iter().all(|a| a.1 <= 1), "{made:?}");

    // other shares: the one that has played keeps its class. The others were never in the game: they are dealt again, as the
    // two new bots (#210)
    assert_eq!(second.fresh().len(), 19);
    drop(second);
    let more = Wanted {
        count: 22,
        level_lowest: 1,
        level_spread: 60,
        shares: only(Class::Jester),
        ..Wanted::new(22)
    };
    let third = open_as(&s, &more);
    for (i, class) in classes_of(&third).into_iter().enumerate() {
        let expected = if i == 3 { dealt[3] } else { Class::Jester };
        assert_eq!(class, expected, "bot {i}");
    }
    assert!(!third.fresh().contains(&BotIndex(3)));
    assert_eq!(third.bots()[21].start.level, 4);
    // 47 and 24: a start above 14 has the first job
    assert_eq!(third.bots()[2].start.level, 47);
    assert_eq!(
        third.bots()[2].start.job,
        classes::first_job(third.bots()[2].identity.class)
    );
    // the one that has played is left as it is
    assert_eq!((third.bots()[3].new, third.bots()[3].level), (false, 5));
    drop(third);

    // the file of the first version has no classes: each bot is dealt one and keeps it from then on
    let mut old = file(&s);
    for b in old["bots"].as_object_mut().unwrap().values_mut() {
        assert!(b.as_object_mut().unwrap().remove("class").is_some());
    }
    std::fs::write(s.home().join(store::FILE), old.to_string()).unwrap();
    let ringmasters = Wanted {
        shares: only(Class::Ringmaster),
        ..Wanted::new(20)
    };
    let r = open_as(&s, &ringmasters);
    assert_eq!(classes_of(&r), [Class::Ringmaster; 20]);
    let played = &r.bots()[3];
    assert_eq!((played.new, played.level, played.place), (false, 5, there));
    drop(r);
    // (bots 20 and 21 have none yet)
    let r = open(&s, 22);
    let all = classes_of(&r);
    assert_eq!(all[3], Class::Ringmaster);
    let ringmasters = all.iter().filter(|c| **c == Class::Ringmaster).count();
    assert!((1..=2).contains(&ringmasters), "{all:?}");
}

/// A change of the settings (#210). Whoever may have been in the game is left alone, and nothing of the old deal is left in
/// one that is dealt again.
#[test]
fn only_who_was_never_in_the_game_is_dealt_again() {
    let Some(s) = common::start() else {
        return;
    };
    let as_wanted = |class, level| Wanted {
        count: 4,
        level_lowest: level,
        level_spread: level,
        shares: only(class),
        ..Wanted::new(4)
    };
    let mut r = open_as(&s, &as_wanted(Class::Blade, 20));
    let home = Home {
        level: 20,
        ground: None,
    };
    for i in 0..4 {
        r.set_home(BotIndex(i), home);
    }
    let place = r.bots()[1].place;
    assert!(r.remember(BotIndex(1), place, 22));
    r.save().unwrap();
    drop(r);
    // bot 2: the file does not say that it is new, though its character is untouched. Bot 3: the file does not know it
    let mut old = file(&s);
    old["bots"]["2"]["new"] = false.into();
    old["bots"].as_object_mut().unwrap().remove("3");
    std::fs::write(s.home().join(store::FILE), old.to_string()).unwrap();

    let r = open_as(&s, &as_wanted(Class::Ranger, 40));
    let fresh: Vec<u32> = r.fresh().iter().map(|i| i.0).collect();
    assert_eq!(fresh, [0]);
    let [again, played, unclear, unknown] = r.bots() else {
        panic!("{:?}", r.bots());
    };
    let i = &again.identity;
    let start = Start::of(&s.data(), i.index, Class::Ranger, i.sex, 40);
    assert_eq!((i.class, &again.start), (Class::Ranger, &start));
    assert!(again.new && again.level == 1 && again.job == 0, "{again:?}");
    assert_eq!(r.home(BotIndex(0)), None);
    let (account, id) = (again.account, again.character);
    let load = s
        .persist()
        .read_blocking(move |c| queries::load_character(c, account, id))
        .unwrap();
    assert_eq!((load.row.gold, load.row.exp), (0, 0));

    for (b, level) in [(played, 22), (unclear, 1)] {
        assert_eq!((b.identity.class, b.level), (Class::Blade, level), "{b:?}");
        assert!(!b.new);
        assert_eq!(r.home(b.identity.index), Some(home));
    }
    // nobody knows its class any more, so it has to have a new one
    assert_eq!(unknown.identity.class, Class::Ranger);
}

#[test]
fn a_missing_or_damaged_file_makes_no_new_characters() {
    let Some(mut s) = common::start() else {
        return;
    };
    let path = s.home().join(store::FILE);
    let mut roster = open(&s, 4);
    let begin = roster.bots()[1].place;
    let there = Place {
        world: WorldId(1),
        x: 7000.5,
        z: 3300.25,
    };
    assert!(roster.remember(BotIndex(1), there, 9));
    roster.save().unwrap();
    let made = accounts(&s, "pbot");
    let who = |r: &Roster| -> Vec<_> {
        r.bots()
            .iter()
            .map(|b| (b.identity.clone(), b.account, b.character))
            .collect()
    };
    let same = who(&roster);

    // its copy knows all of it, whatever the settings are now
    std::fs::remove_file(&path).unwrap();
    s.restart().unwrap();
    let others = Wanted {
        shares: only(Class::Jester),
        ..Wanted::new(4)
    };
    let r = open_as(&s, &others);
    let played = &r.bots()[1];
    assert_eq!(played.identity, same[1].0);
    assert_eq!((played.place, played.level, played.new), (there, 9, false));
    drop(open(&s, 4));

    let copy = s.home().join(store::COPY);
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_file(&copy).unwrap();
    s.restart().unwrap();
    let r = open(&s, 4);
    assert_eq!(who(&r), same, "without the file");
    // the place and the level are the database's now
    assert_eq!((r.bots()[1].place, r.bots()[1].level), (begin, 1));
    // nobody has gained EXP or a level, so nobody can have been given its start
    let new: Vec<(u32, bool)> = r.bots().iter().map(|b| (b.start.level, b.new)).collect();
    assert_eq!(new, [(1, true), (6, true), (11, true), (2, true)]);

    for f in [&path, &copy] {
        std::fs::write(f, b"{\"version\": 1, \"bots\": {\"0\": {\"char").unwrap();
    }
    s.restart().unwrap();
    let r = open(&s, 4);
    assert_eq!(who(&r), same, "with a damaged file");
    assert_eq!(accounts(&s, "pbot"), made);
    assert_eq!(file(&s)["bots"].as_object().unwrap().len(), 4, "rewritten");
    drop(r);

    // the file of another database: the characters it names are somebody else's. Bot 1 has another one here; bot 4 is
    // only now made, and gets the very number the file has for it
    let next = same.iter().map(|b| b.2.0).max().unwrap() + 1;
    let mut old = file(&s);
    let far = serde_json::json!({"world": 1, "x": 1.0, "z": 2.0});
    for (bot, character) in [("1", 999_999), ("4", next)] {
        old["bots"][bot] =
            serde_json::json!({"character": character, "place": far, "level": 14, "new": false});
    }
    std::fs::write(&path, old.to_string()).unwrap();
    let r = open(&s, 5);
    // the same ones. (Their classes were dealt again, now for five: none of them was ever in the game)
    let ids = |all: &[(Identity, AccountId, CharacterId)]| -> Vec<_> {
        let id = |b: &(Identity, _, _)| (b.0.name.clone(), b.1, b.2);
        all.iter().map(id).collect()
    };
    assert_eq!(ids(&who(&r)[..4]), ids(&same));
    assert_eq!(r.bots()[4].character, CharacterId(next));
    for bot in [&r.bots()[1], &r.bots()[4]] {
        assert_eq!((bot.level, bot.new), (1, true), "{bot:?}");
        assert!(bot.place.distance(begin).unwrap() < 50.0, "{bot:?}");
    }
}

/// The home of a bot that has played is not in the file (one of an older version, or both are lost): its class is dealt for the
/// level it has, not for the one the settings would give a new bot.
#[test]
fn who_has_played_has_its_seat_at_its_own_level() {
    let Some(s) = common::start() else {
        return;
    };
    let wanted = |lowest| Wanted {
        level_lowest: lowest,
        level_spread: lowest + 1,
        ..Wanted::new(12)
    };
    let mut r = open_as(&s, &wanted(1));
    let place = r.bots()[0].place;
    // as if all of them had played: far apart, in another order than their numbers
    let level = |i: u32| 1 + i * 5 % 12 * 5;
    for i in 0..12 {
        assert!(r.remember(BotIndex(i), place, level(i)));
    }
    r.save().unwrap();
    drop(r);
    let mut old = file(&s);
    for b in old["bots"].as_object_mut().unwrap().values_mut() {
        b.as_object_mut().unwrap().remove("class");
    }
    let old = old.to_string();
    let dealt = |lowest| {
        std::fs::write(s.home().join(store::FILE), &old).unwrap();
        classes_of(&open_as(&s, &wanted(lowest)))
    };
    let seat = |i| classes::Seat {
        index: BotIndex(i),
        level: level(i),
        class: None,
        job: 0,
    };
    let seats: Vec<_> = (0..12).map(seat).collect();
    let expected = classes::deal(&seats, &Shares::default());
    assert_eq!(dealt(1), expected);
    assert_eq!(dealt(40), expected, "with other settings");
}

/// A server that stops at the `left`th tick from now, as far as the roster can tell.
struct Dying<'a> {
    server: &'a TestServer,
    left: std::cell::Cell<u32>,
}

impl Host for Dying<'_> {
    fn game(&self) -> flume::Sender<GameInput> {
        self.server.game()
    }
    fn persist(&self) -> flyff_db::PersistHandle {
        self.server.persist()
    }
    fn data(&self) -> std::sync::Arc<flyff_data::GameData> {
        self.server.data()
    }
    fn telemetry(&self) -> std::sync::Arc<flyff_common::rt::Telemetry> {
        self.server.telemetry()
    }
    fn tick(&self) -> Result<u64, String> {
        let now = Host::tick(self.server)?;
        self.left.set(self.left.get() - 1);
        if self.left.get() == 0 {
            return Err("the server stopped".to_owned());
        }
        Ok(now)
    }
}

/// Makes the account `account` one of the test actors' (or a bot's again): so an actor can play a bot's character.
fn mark(s: &TestServer, account: AccountId, mark: &str) {
    s.persist()
        .call_blocking(AtomicBatch::of_ops(
            AtomicKind::Other("test"),
            vec![DbOp::SetAccountPassword {
                account_id: account,
                password_hash: mark.to_owned(),
            }],
        ))
        .unwrap();
}

#[test]
fn a_stop_during_the_first_start_costs_nobody_its_start() {
    let Some(mut s) = common::start() else {
        return;
    };
    // the game makes bot 0's character, and the server stops before the roster hears of it
    let dying = Dying {
        server: &s,
        left: std::cell::Cell::new(1),
    };
    let r = Roster::open(&dying, NameLimits::default(), s.home(), &Wanted::new(3));
    assert_eq!((r.bots().len(), r.failed().len()), (0, 1), "{r:?}");
    drop(r);
    s.restart().unwrap();
    assert_eq!(accounts(&s, "pbot"), [("pbot0000".to_owned(), 1)]);
    let mut r = open(&s, 1);
    let bot = r.bots()[0].clone();
    assert_eq!((bot.start.level, bot.level, bot.new), (1, 1, true));

    // given its start and remembered: that holds, although it has no EXP yet
    assert!(r.remember(BotIndex(0), bot.place, 1));
    r.save().unwrap();
    s.restart().unwrap();
    assert!(!open(&s, 1).bots()[0].new, "the file does not count");

    // without the file: a bot that has gained EXP has played
    mark(&s, bot.account, ACTOR_ACCOUNT_MARK);
    let mut a = Actor::spawn(&s, &bot.identity.name).unwrap();
    assert!(a.rejoined);
    // out of the nursery, as a start ends: a bot that is still in there counts as new, whatever it has
    let out = format!("/teleport 1 {:.0} {:.0}", bot.place.x, bot.place.z);
    gm::line(&mut a, &out).unwrap();
    gm::line(&mut a, "/ok").unwrap(); // one swing kills
    combat::hunt(&mut a, "MI_AIBATT1", 1).unwrap();
    let p = stats::progress(&a);
    assert!(p.level == 1 && p.exp > 0, "{p:?}");
    a.leave().unwrap();
    drop(a);
    mark(&s, bot.account, BOT_ACCOUNT_MARK);
    for f in [store::FILE, store::COPY] {
        std::fs::remove_file(s.home().join(f)).unwrap();
    }
    let r = open(&s, 1);
    let played = &r.bots()[0];
    assert_eq!((played.character, played.new), (bot.character, false));
}

#[test]
fn a_players_name_and_account_stay_the_players() {
    let Some(mut s) = common::start() else {
        return;
    };
    let names: Vec<Vec<String>> = (0..3).map(|i| wanted(&s, i)).collect();
    // a player has the first name of bot 0 (in capitals: names are the same without case), a test actor that of bot 1,
    // and a player has registered the account name of bot 2
    let player = player_account(&s, "realplayer");
    let character = player_character(&s, player, &names[0][0].to_uppercase());
    let mut actor = Actor::spawn(&s, &names[1][0]).unwrap();
    let actors = (actor.account, actor.character);
    actor.leave().unwrap();
    drop(actor);
    let squatter = player_account(&s, "pbot0002");
    let own = player_character(&s, squatter, "Squatter");

    let r = open(&s, 3);
    let got: Vec<&str> = r.bots().iter().map(|b| b.identity.name.as_str()).collect();
    assert_eq!(got, [&names[0][1], &names[1][1], &names[2][0]]);
    for b in r.bots() {
        assert!(![player, actors.0, squatter].contains(&b.account), "{b:?}");
        assert!(![character, actors.1, own].contains(&b.character), "{b:?}");
    }
    let made = accounts(&s, "");
    assert!(made.contains(&("realplayer".to_owned(), 1)), "{made:?}");
    assert!(made.contains(&("pbot0002".to_owned(), 1)), "{made:?}");
    assert!(made.contains(&("pbot0002b".to_owned(), 1)), "{made:?}");
    assert_ne!(BOT_ACCOUNT_MARK, ACTOR_ACCOUNT_MARK);

    let before = r.bots().to_vec();
    s.restart().unwrap();
    assert_eq!(open(&s, 3).bots(), before, "found again under other names");
    assert_eq!(accounts(&s, ""), made);
}

/// `POST /api/login`: the status, and whether the answer has a session token.
fn login(s: &TestServer, account: &str, pwhash: &str) -> (u16, bool) {
    let body = serde_json::json!({"account": account, "pwhash": pwhash, "force": true}).to_string();
    let mut c = std::net::TcpStream::connect(s.addr()).unwrap();
    write!(
        c,
        "POST /api/login HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        s.addr(),
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    c.read_to_string(&mut answer).unwrap();
    let status = answer.split(' ').nth(1).unwrap().parse().unwrap();
    (status, answer.contains("\"token\""))
}

#[test]
fn nobody_logs_in_to_a_bots_account() {
    let Some(s) = common::start() else {
        return;
    };
    open(&s, 1);
    player_account(&s, "realplayer");
    // the player's password, none at all, and the mark's own bytes as hex
    let mark: String = BOT_ACCOUNT_MARK
        .bytes()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect();
    for pwhash in [PWHASH, "d41d8cd98f00b204e9800998ecf8427e", &mark] {
        // the same request works for a player. Before each try: a wrong password locks the address for a while, and
        // then a refusal says nothing about the account
        assert_eq!(login(&s, "realplayer", PWHASH), (200, true));
        let (status, token) = login(&s, "pbot0000", pwhash);
        eprintln!("login with {pwhash}: {status}");
        assert!(status >= 400 && !token, "{pwhash}: {status}");
    }
}

/// The actor's item `item`, worn or in the bag.
fn holds(a: &Actor<'_>, item: u32, worn: bool) -> Option<items::Held> {
    items::held(a)
        .into_iter()
        .find(|h| h.item_id == item && h.worn == worn)
}

#[test]
fn the_starting_gear_is_the_shops_best_and_can_be_worn() {
    let Some(s) = common::start() else {
        return;
    };
    let data = s.data();
    let gear = |level, sex| levels::gear(&data, level, sex);
    // read off VS19's propItem.txt by hand. Level 1 has no helmet; the level 5 drops and quest weapons (Sword of
    // BoBoKu, the Parmil set) and the level 9 quest suit are not in it
    assert_eq!(
        gear(1, 1),
        [
            II_WEA_SWO_LONG,
            II_ARM_F_VAG_SUIT01,
            II_ARM_F_VAG_GAUNTLET01,
            II_ARM_F_VAG_BOOTS01
        ]
    );
    assert_eq!(
        gear(8, 0),
        [
            II_WEA_SWO_HANDCLAW,
            II_ARM_M_VAG_HELMET02,
            II_ARM_M_VAG_SUIT02,
            II_ARM_M_VAG_GAUNTLET02,
            II_ARM_M_VAG_BOOTS02
        ]
    );
    assert_eq!(
        gear(14, 0),
        [
            II_WEA_SWO_CRIMSON,
            II_ARM_M_VAG_HELMET03,
            II_ARM_M_VAG_SUIT03,
            II_ARM_M_VAG_GAUNTLET03,
            II_ARM_M_VAG_BOOTS03
        ]
    );
    assert_eq!(gear(4, 1)[1], II_ARM_F_VAG_HELMET02);

    // the server lets a Vagrant of that level and sex wear every piece, all at once
    for (sex, name) in [(0, "GearBoy"), (1, "GearGirl")] {
        let mut a = Actor::spawn_as(&s, name, sex).unwrap();
        for level in 1..=levels::TOP_LEVEL {
            gm::line(&mut a, &format!("/lv vagrant {level}")).unwrap();
            let gear = gear(level, sex);
            for &item in &gear {
                if holds(&a, item, true).is_some() {
                    continue; // still worn from the level before
                }
                gm::line(&mut a, &format!("/ci {item} 1")).unwrap();
                let held = holds(&a, item, false).expect("the item in the bag");
                items::equip(&mut a, held.obj_id).unwrap();
            }
            for &item in &gear {
                assert!(
                    holds(&a, item, true).is_some(),
                    "level {level}, sex {sex}: item {item} is not worn"
                );
            }
        }
        a.leave().unwrap();
    }
}

/// Every tenth level of the first jobs, that of the job change and the last one.
const JOB_LEVELS: [u32; 7] = [15, 16, 20, 30, 40, 50, 59];

/// Levels of the second jobs: the first one, before and after new gear, the last one.
const SECOND_LEVELS: [u32; 6] = [60, 65, 69, 70, 90, 120];

/// The parts of a start's gear, as `(IK3, worn)` in the order they are given.
fn kinds(data: &flyff_data::GameData, start: &Start) -> Vec<(u32, bool)> {
    let kind = |item| data.item(item).unwrap().item_kind3;
    start.gear.iter().map(|p| (kind(p.item), p.worn)).collect()
}

#[test]
fn every_class_starts_with_a_weapon_and_armour_it_can_use() {
    use flyff_common::defs::itemkind::*;
    let Some(s) = common::start() else {
        return;
    };
    let data = s.data();
    let armour = [IK3_HELMET, IK3_SUIT, IK3_GAUNTLET, IK3_BOOTS].map(|k| (k, true));
    let of = |i: u32, class, sex, level| Start::of(&data, BotIndex(i), class, sex, level);
    for (i, class) in (0..).zip(Class::ALL) {
        let hands: &[(u32, bool)] = match class {
            // these two depend on the bot: sword or axe
            Class::Blade | Class::Knight => &[(classes::weapon(class, BotIndex(i)), true)],
            Class::Ranger => &[(IK3_BOW, true), (IK3_ARROW, true)],
            Class::Jester => &[(IK3_YOYO, true)],
            Class::Psykeeper => &[(IK3_WAND, true), (IK3_SHIELD, true)],
            Class::Elementor => &[(IK3_STAFF, true)],
            Class::Billposter => &[
                (IK3_CHEERSTICK, false),
                (IK3_KNUCKLEHAMMER, true),
                (IK3_SHIELD, true),
            ],
            Class::Ringmaster | Class::FullAssist => &[(IK3_CHEERSTICK, true)],
        };
        let mut expected = hands.to_vec();
        if class == Class::Knight {
            expected.push((IK3_SHIELD, true));
        }
        expected.extend(armour);
        for sex in [0, 1] {
            for level in JOB_LEVELS {
                let start = of(i, class, sex, level);
                assert_eq!(kinds(&data, &start), expected, "{class:?} {level} {sex}");
                assert_eq!(start.job, classes::first_job(class));
            }
            // below the job change it is any Vagrant's
            let young = of(i, class, sex, 14);
            let gear: Vec<u32> = young.gear.iter().map(|p| p.item).collect();
            assert_eq!(gear, levels::gear(&data, 14, sex));
            assert!(young.gear.iter().all(|p| p.worn && p.count == 1));
        }
        // good for the level: of the weapons and suits of the class, one of the last 15 levels
        for level in [20, 30, 40, 50, 59] {
            for p in of(i, class, 0, level).gear {
                let item = data.item(p.item).unwrap();
                if item.item_kind3 != IK3_ARROW {
                    assert!(item.limit_level1 + 15 > level, "{}: {level}", item.name);
                }
                assert_eq!(
                    p.count,
                    if item.item_kind3 == IK3_ARROW {
                        1000
                    } else {
                        1
                    }
                );
            }
        }
    }

    // the server lets each class wear all of it at once
    for (i, class) in (0..).zip(Class::ALL) {
        let sex = i as u8 % 2;
        let mut a = Actor::spawn_as(&s, &format!("Class{i}"), sex).unwrap();
        for level in JOB_LEVELS {
            let start = of(i, class, sex, level);
            let job = classes::job_name(start.job);
            if level == 15 {
                gm::line(&mut a, "/lv Vagrant 15").unwrap();
                gm::line(&mut a, &format!("/npcjob {job}")).unwrap();
            } else {
                gm::line(&mut a, &format!("/lv {job} {level}")).unwrap();
            }
            assert_eq!(a.detail().unwrap().job, start.job, "{class:?} {level}");
            for p in &start.gear {
                if holds(&a, p.item, p.worn).is_none() {
                    gm::line(&mut a, &format!("/ci {} {}", p.item, p.count)).unwrap();
                    let held = holds(&a, p.item, false).expect("the item in the bag");
                    if p.worn {
                        items::equip(&mut a, held.obj_id).unwrap();
                    }
                }
            }
            for p in &start.gear {
                let held = holds(&a, p.item, p.worn);
                assert!(held.is_some(), "{class:?}, level {level}: {p:?}");
            }
        }
        a.leave().unwrap();
    }
}

/// What the shops sell for a second job. (From level 70 on a finished set takes its place, once there is one: `kit.rs`.)
#[test]
fn every_second_job_starts_with_what_its_skills_need() {
    use flyff_common::defs::attribute::{HD_ONE, HD_TWO};
    use flyff_common::defs::itemkind::*;
    let Some(s) = common::start() else {
        return;
    };
    let data = s.data();
    // sword and axe fighters of both kinds
    for (i, class) in (0..4).flat_map(|i| Class::ALL.map(|c| (i, c))) {
        let index = BotIndex(i);
        let main = classes::weapon(class, index);
        // the hands, as (kind, worn, how it is held)
        let hands: &[(u32, bool, u32)] = match class {
            Class::Blade => &[(main, true, HD_ONE), (main, true, HD_ONE)],
            Class::Knight => &[(main, true, HD_TWO)],
            Class::Ranger => &[(IK3_BOW, true, HD_TWO)],
            Class::Jester => &[(IK3_YOYO, true, HD_TWO)],
            Class::Psykeeper => &[(IK3_WAND, true, HD_ONE), (IK3_SHIELD, true, HD_ONE)],
            Class::Elementor => &[(IK3_STAFF, true, HD_TWO)],
            Class::Billposter => &[
                (IK3_CHEERSTICK, false, HD_TWO),
                (IK3_KNUCKLEHAMMER, true, HD_ONE),
                (IK3_SHIELD, true, HD_ONE),
            ],
            Class::Ringmaster | Class::FullAssist => &[(IK3_CHEERSTICK, true, HD_TWO)],
        };
        for (sex, level) in [0, 1].iter().flat_map(|s| SECOND_LEVELS.map(|l| (*s, l))) {
            let what = format!("{class:?} {i}, level {level}, sex {sex}");
            let start = Start::of(&data, index, class, sex, level);
            assert_eq!(start.job, classes::second_job(class), "{what}");
            let items = || {
                let item = |p: &levels::Piece| (data.item(p.item).unwrap(), *p);
                start.gear.iter().map(item)
            };
            let is_hand = |k| !matches!(k, IK3_HELMET | IK3_SUIT | IK3_GAUNTLET | IK3_BOOTS);
            let held: Vec<_> = items()
                .filter(|(p, _)| is_hand(p.item_kind3) && p.item_kind3 != IK3_ARROW)
                .map(|(p, g)| (p.item_kind3, g.worn, p.handed))
                .collect();
            assert_eq!(held, hands, "{what}");
            let arrows: Vec<u32> = items()
                .filter(|(p, g)| p.item_kind3 == IK3_ARROW && g.worn)
                .map(|(_, g)| g.count)
                .collect();
            let expected: &[u32] = if class == Class::Ranger { &[1000] } else { &[] };
            assert_eq!(arrows, expected, "{what}");
            let armour: Vec<_> = items()
                .filter(|(p, g)| !is_hand(p.item_kind3) && g.worn)
                .map(|(p, _)| p.item_kind3)
                .collect();
            let suit = [IK3_HELMET, IK3_SUIT, IK3_GAUNTLET, IK3_BOOTS];
            assert_eq!(armour, suit, "{what}");
            // its own job's. (The Acrobat's helmet for 60 is better than the Ranger's for 59)
            let own = items().filter(|(p, _)| p.item_job == start.job).count();
            assert!(own >= 3, "{what}: {own} pieces of its own job");
            // the best that the data marks for the shops: the last weapon is for 85, the last armour for 83, the last shield for 58
            for (p, _) in items().filter(|(p, _)| !matches!(p.item_kind3, IK3_ARROW | IK3_SHIELD)) {
                assert!(p.limit_level1 + 12 > level.min(83), "{what}: {}", p.name);
            }
        }
    }
    // two equal ones, not a better and a worse
    let blade = Start::of(&data, BotIndex(0), Class::Blade, 0, 65).gear;
    assert_eq!(blade[0], blade[1]);
    // a Knight's is for both hands, also when there is a better one for one hand (in V15 there never is)
    let mut other = (*data).clone();
    other.items.get_mut(blade[0].item).unwrap().ability_max = 9999;
    let knight = Start::of(&other, BotIndex(0), Class::Knight, 0, 65).gear;
    let sword = data.item(knight[0].item).unwrap();
    let kind = data.item(blade[0].item).unwrap().item_kind3;
    assert_eq!((sword.item_kind3, sword.handed), (kind, HD_TWO));
}

/// The server lets everybody of `sex` wear its whole second job's start at once.
fn second_jobs_can_wear_it(sex: u8) {
    let Some(s) = common::start() else {
        return;
    };
    let data = s.data();
    for (i, class) in (0..).zip(Class::ALL) {
        let mut before = None;
        for level in SECOND_LEVELS {
            let start = Start::of(&data, BotIndex(i), class, sex, level);
            // (90 and 120 are the same)
            if before.as_ref() == Some(&start.gear) {
                continue;
            }
            before = Some(start.gear.clone());
            // a new one for each: whoever has a weapon in each hand gets a new one into the left only
            let mut a = Actor::spawn_as(&s, &format!("Second{i}x{level}"), sex).unwrap();
            let job = classes::job_name(start.job);
            gm::line(&mut a, &format!("/lv {job} {level}")).unwrap();
            let d = a.detail().unwrap();
            assert_eq!((d.job, d.level), (start.job, level), "{class:?}");
            // (the sword of a new character: a Blade's new ones would both go to the left hand)
            let old = items::held(&a).into_iter().filter(|h| h.worn);
            let kind = |h: &items::Held| data.item(h.item_id).unwrap().parts;
            for h in old.filter(|h| kind(h) == PARTS_RWEAPON) {
                items::unequip(&mut a, h.obj_id).unwrap();
            }
            for p in &start.gear {
                gm::line(&mut a, &format!("/ci {} {}", p.item, p.count)).unwrap();
                let held = holds(&a, p.item, false).expect("the item in the bag");
                if p.worn {
                    items::equip(&mut a, held.obj_id).unwrap();
                }
            }
            let sorted = |mut all: Vec<(u32, bool)>| {
                all.sort_unstable();
                all
            };
            let mine = |h: &items::Held| start.gear.iter().any(|p| p.item == h.item_id);
            let held = items::held(&a).into_iter().filter(mine);
            assert_eq!(
                sorted(held.map(|h| (h.item_id, h.worn)).collect()),
                sorted(start.gear.iter().map(|p| (p.item, p.worn)).collect()),
                "{class:?}, level {level}"
            );
            a.leave().unwrap();
        }
    }
}

#[test]
fn the_men_of_the_second_jobs_can_wear_their_start() {
    second_jobs_can_wear_it(0);
}

#[test]
fn the_women_of_the_second_jobs_can_wear_their_start() {
    second_jobs_can_wear_it(1);
}

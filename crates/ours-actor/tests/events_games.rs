//! The quiz and the four NPC mini-games (test coverage plan, item 32 second half, issue #39; V15: VS19
//! `WORLDSERVER/VersionCommon.h` defines `__QUIZ` and `__EVE_MINIGAME` for every server kind). Every expectation is
//! written from retail V15's C++ (VS19 `Source`, quoted below) and from Resource files this test reads itself
//! (`MiniGame_*.txt`, `QuizEvent.lua`, the `.dyo` placements, `character.inc`), never from upstream's port
//! (`flyff-game/src/event/{minigame,quiz}`).
//!
//! Retail, the mini-games (`_Common/MiniGame.cpp`, `WORLDSERVER/DPSrvr.cpp:9440-9590`; the server checks no NPC at
//! all, upstream requires the game's NPC menu within reach: an exploit FIX, VR-012):
//! - **Kawibawibo** (`Result_Kawibawibo`, `ResultItem_Kawibawibo`): a round needs a coupon
//!   `II_SYS_SYS_EVE_KAWIBAWIBO` unless the last result was a win or a draw (`m_nKawibawiboState`); no coupon =
//!   `KAWIBAWIBO_FAILED` 3. The row of the current streak (`MiniGame_KawiBawiBo.txt` `SENDITEM streak draw lost win
//!   item count`, parts per million) gives the draw and loss chances; a win raises the streak and answers the item of
//!   the new streak and of the next one (`OnKawibawiboStart`); a loss resets it. `KAWIBAWIBO_GETITEM` pays the row of
//!   the streak, resets it and sets the state to `KAWIBAWIBO_GETITEM` 4 (the next round needs a coupon again); a
//!   streak of 0 gets nothing.
//! - **Reassemble** (`Result_Reassemble`): nine inventory items, each the card of its place
//!   (`MiniGame_Reassemble.txt` `CARD`); any wrong one fails silently with nothing taken; else the nine are taken and
//!   the weighted `ITEM` list pays (VS19: one `II_SYS_SYS_SCR_BXTREASURE03` at 1 000 000).
//! - **Alphabet** (`Result_Alphabet`): `PENYA` (50 000) short = `ALPHABET_NOTENOUGH_MONEY` 998, nothing taken; else
//!   the fee and the five cards are taken BEFORE the word is compared; a wrong word = `ALPHABET_FAILED` 999; a right
//!   one pays the word's weighted item (`TID_GAME_REAPITEM` `"\"%s\""`). The window offers a random word with the
//!   letter `nPublic` shown (`OpenWnd_Alphabet`: position `nPublic - 1`).
//! - **Five-system** (`Bet_FiveSystem`, `Result_FiveSystem`, `ResultPenya_FiveSystem`, `DestroyWnd_FiveSystem`): a
//!   stake outside `MINPENYA..=MAXPENYA` (0 excepted: a withdrawal) or above the wallet plus the old stake =
//!   `FIVESYSTEM_NOTENOUGH` 999; a negative one or a face outside 0..=5 = `FIVESYSTEM_FAILED` 997; else the
//!   difference to the old stake is taken or paid back and `FIVESYSTEM_BETOK` 996 answers it. The roll pays the
//!   winning face's stake x `MULTIPLE` (5) and clears every stake; with the same stake on all six faces every face
//!   is a winner of that stake. Closing the window pays every stake back.
//!
//! Retail, the quiz (`_Common/Quiz.cpp`, `databaseserver/QuizDBCtrl.cpp`, `Resource/QuizEvent.lua`: `TYPE_4C`, the
//! timings and the prize read below): `OpenQuizEvent` places `MaFl_Ete` and opens the entrance for `EntranceTime`;
//! `EntranceQuizEvent` from a quiz-menu NPC answers `TID_GAME_QUIZ_NOT_OPEN` while closed, else `QuizState{type,
//! state}` and the quiz zone (open / watch-zone phases) or the watch zone (any other phase). `Process()`, each phase
//! after its time (`dwTick > next`): the entrance ends (`TID_GAME_QUIZ_WAIT_QUESTION`), `WaitTime` later the question
//! (`TID_GAME_QUIZ_QUESTION` with `QE_QUESTION`, `QuizQuestion{type, text, QuestionTime / SEC(1)}`), `QuestionTime`
//! later the answer (`TID_GAME_QUIZ_END_SOLVE_QUESTION` with the count, `TID_GAME_QUIZ_CORRECT_ANSWER_4C` with the
//! answer), `WaitTime` later the drop-out (`DropOutWrongUser`: `TID_GAME_QUIZ_DROP_OUT`; whoever stands in the quiz
//! zone outside the answer's rect goes to the watch zone). With more than one right answer and more than one
//! question left the next question follows; else the winners (`TID_GAME_QUIZ_WINNERCOUNT` with `QE_CLOSE_WAIT`) get
//! `PrizeItemId x PrizeItemNum` by mail (`PostPrizeItem`: `TID_GAME_QUIZ_PRIZEITEM_TITLE`), and with `REMAIN_QUIZ`
//! (30) or fewer questions left the quiz closes: `TID_GAME_QUIZ_CLOSING` to everybody, `CloseWaitTime` later
//! everybody in the quiz world goes to Madrigal (6971.984, 3336.884) and the NPC is removed. `TeleportToQuizEvent`:
//! an answer zone is refused (`TID_GAME_QUIZ_DO_NOT_TELEPORT`) during the drop-out or from the watch zone.
//!
//! **What retail V15's data reaches:** VS19's `.dyo` files place `MaFl_KAWIBAWIBO` (world 207) and none of
//! `MaFl_FINDWORD`, `MaFl_FIVESYSTEM`, `MaFl_REASSEMBLE` (`MaFl_FIVESYSTEM` also has `SetOutput( false )`), so only
//! rock-paper-scissors is playable there; the quiz database ships empty (upstream's PD-12: `flyff quiz import`).
//! Stand-ins, named: an overrides folder adds the three missing NPCs next to `MaFl_KAWIBAWIBO` (a copy of its `.dyo`
//! record with the key changed) and drops `MaFl_FIVESYSTEM`'s `SetOutput( false )`; the quiz questions are imported
//! with upstream's own import (`flyff_db::quiz_import`); `/ci` gives coupons and cards, `/gg` penya, `/teleport` the
//! places.
//!
//! VS19 data quirks, kept: every `MiniGame_Alphabet.txt.txt` question text is empty, and the word `Surf` has four
//! letters (five cards can never spell it).
//!
//! Upstream FIXes checked as such: the NPC menu in reach for every request; an alphabet question id other than the
//! offered one, and a non-card item, refused with nothing taken (retail took any id and read any item as 'A'); a
//! reassemble stack used for more slots than it holds refused (retail took one piece for three slots).
//!
//! Fixed with #91 (B131): a stake outside the limits answered `FIVESYSTEM_OVERMAX` 998; retail answers
//! `FIVESYSTEM_NOTENOUGH` 999 (`MiniGame.cpp:495`), and never sends 998 for a stake.
//!
//! Not covered: the kawibawibo chances themselves and the forced loss at the top streak (ten wins in a row are out of
//! reach), prizes into a full bag (the mail path), the wallet overflow mails, the logout refund of the stakes, an OX
//! quiz, the watch zone reopening (more than 30 questions left), a quiz restart, the watch-zone notices.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor -E
//! 'test(/^events_games::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::guild::{count_of, gold, set_gold};
use common::must;
use flyff_db::{DbConfig, QuizQuestionRecord};
use flyff_proto::pb::mini_game::{
    AlphabetResult, FiveSystemOpenWnd, FiveSystemResult, KawibawiboResult, ReassembleResult, Sub,
};
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::events::{
    MiniGameReq, QuizSeen, minigame, quiz_enter, quiz_since, quiz_zone,
};
use ours_actor::systems::{items, mail};
use ours_testkit::TestServer;
use std::path::PathBuf;

/// Ticks in one second.
const SEC: u32 = 15;

fn resource() -> PathBuf {
    PathBuf::from(std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19"))
}

/// A Resource text file as Latin-1-ish text (only its ASCII matters here).
fn read_text(name: &str) -> String {
    String::from_utf8_lossy(&std::fs::read(resource().join(name)).expect(name)).into_owned()
}

/// `CScanner`'s comments: `/* .. */` (not nested: the first `*/` ends it) and `//` to the end of the line.
fn scrub(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        rest = rest[i + 2..]
            .find("*/")
            .map_or("", |j| &rest[i + 2 + j + 2..]);
    }
    out.push_str(rest);
    out.lines()
        .map(|l| l.find("//").map_or(l, |i| &l[..i]))
        .collect::<Vec<_>>()
        .join("\n")
}

fn tid(a: &Actor<'_>, name: &str) -> u32 {
    must(a.define(name))
}

fn text(a: &Actor<'_>, name: &str) -> String {
    a.host().data().texts.get(tid(a, name)).to_owned()
}

/// The first `%d` / `%c` / `%s` of `template` filled with `arg` (retail's `Format` with one argument).
fn fill(template: &str, arg: &str) -> String {
    for p in ["%d", "%c", "%s"] {
        if let Some(i) = template.find(p) {
            return format!("{}{arg}{}", &template[..i], &template[i + 2..]);
        }
    }
    template.to_owned()
}

/// The defined texts since `mark`, `(tid, args)`.
fn texts(a: &Actor<'_>, mark: usize) -> Vec<(u32, Vec<String>)> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::DefinedText(t) => Some((t.tid as u32, t.args.clone())),
            _ => None,
        })
        .collect()
}

fn item_name(a: &Actor<'_>, id: u32) -> String {
    a.host().data().item(id).map(|p| p.name.clone()).unwrap()
}

/// The storage ids of the held items of define `item`, one per piece (a stack of 3 gives its id 3 times).
fn pieces(a: &Actor<'_>, item: &str) -> Vec<u32> {
    let id = tid(a, item);
    items::held(a)
        .iter()
        .filter(|h| h.item_id == id && !h.worn)
        .flat_map(|h| std::iter::repeat_n(h.obj_id, usize::try_from(h.num).unwrap()))
        .collect()
}

fn give(a: &mut Actor<'_>, item: &str, n: u32) {
    must(a.gm(&format!("/ci {item} {n}")));
    must(a.wait_ticks(2));
    assert!(
        count_of(a, item) >= i32::try_from(n).unwrap(),
        "setup: /ci {item} {n}"
    );
}

/// `(world, x, z)` of the actor on the server.
fn place(a: &mut Actor<'_>) -> (u32, f32, f32) {
    let me = a.obj_id;
    let d = must(a.inspect_object(me));
    (d.world, d.x, d.z)
}

fn teleport(a: &mut Actor<'_>, world: u32, x: f32, z: f32) {
    must(a.gm(&format!("/teleport {world} {x} {z}")));
    must(a.wait_ticks(3));
    let (w, px, pz) = place(a);
    assert!(
        w == world && (px - x).abs() < 3.0 && (pz - z).abs() < 3.0,
        "setup: {} at {world} ({x}, {z}), is at {w} ({px}, {pz})",
        a.name
    );
}

// ---- the .dyo placements ------------------------------------------------------------------------------------------

/// A `.dyo` mover record: the type word, the 60-byte base, the 136-byte tail (`CMover::Read`).
const RECORD: usize = 200;
/// The character key's offset in a record (type 4, base 60, name 64, dialog 32).
const KEY_AT: usize = 160;
/// The stored position's offset (type 4, angle 4, axis 12): x / 4, y, z / 4.
const POS_AT: usize = 20;

fn dyo_path(world: &str) -> PathBuf {
    resource()
        .join("World")
        .join(world)
        .join(format!("{world}.dyo"))
}

/// The byte offset and world `(x, z)` of the mover record whose key is `key`.
fn npc_record(dyo: &[u8], key: &str) -> Option<(usize, f32, f32)> {
    let mut needle = key.as_bytes().to_vec();
    needle.push(0);
    let at = dyo.windows(needle.len()).position(|w| w == needle)?;
    let start = at.checked_sub(KEY_AT)?;
    assert_eq!(
        u32::from_le_bytes(dyo[start..start + 4].try_into().unwrap()),
        5,
        "{key}: an OT_MOVER record"
    );
    let f = |o: usize| f32::from_le_bytes(dyo[start + o..start + o + 4].try_into().unwrap());
    Some((start, f(POS_AT) * 4.0, f(POS_AT + 8) * 4.0))
}

const KAWI_WORLD: u32 = 207;
const STAND_INS: [&str; 3] = ["MaFl_FINDWORD", "MaFl_FIVESYSTEM", "MaFl_REASSEMBLE"];

/// `MaFl_KAWIBAWIBO`'s place in world 207.
fn kawi_npc() -> (f32, f32) {
    let dyo = std::fs::read(dyo_path("WdVolcaneYellow")).unwrap();
    let (_, x, z) =
        npc_record(&dyo, "MaFl_KAWIBAWIBO").expect("MaFl_KAWIBAWIBO in WdVolcaneYellow.dyo");
    (x, z)
}

/// The stand-in overrides: `WdVolcaneYellow.dyo` with three copies of `MaFl_KAWIBAWIBO`'s record keyed
/// `MaFl_FINDWORD`, `MaFl_FIVESYSTEM`, `MaFl_REASSEMBLE` (1 to 3 metres east of it), and `character.inc` without
/// `MaFl_FIVESYSTEM`'s `SetOutput( false )`.
fn stand_in_server(tag: &str) -> Option<StandIn> {
    // no game data: skip (or fail) before reading any Resource file
    ours_testkit::needs_resource_vs19()?;
    let dir = std::env::temp_dir().join(format!("ours-events-games-{}-{tag}", std::process::id()));
    // owns the folder from here: removed when the test ends, also after a failed setup
    let mut guard = StandIn {
        server: None,
        dir: dir.clone(),
    };
    let wdir = dir.join("World").join("WdVolcaneYellow");
    std::fs::create_dir_all(&wdir).unwrap();
    let dyo = std::fs::read(dyo_path("WdVolcaneYellow")).unwrap();
    let (start, _, _) = npc_record(&dyo, "MaFl_KAWIBAWIBO").unwrap();
    assert_eq!(
        &dyo[dyo.len() - 4..],
        &[0xff; 4],
        "the .dyo ends with 0xFFFFFFFF"
    );
    let mut out = dyo[..dyo.len() - 4].to_vec();
    for (i, key) in STAND_INS.iter().enumerate() {
        let mut rec = dyo[start..start + RECORD].to_vec();
        rec[KEY_AT..KEY_AT + 32].fill(0);
        rec[KEY_AT..KEY_AT + key.len()].copy_from_slice(key.as_bytes());
        let x = f32::from_le_bytes(rec[POS_AT..POS_AT + 4].try_into().unwrap());
        #[allow(clippy::cast_precision_loss)]
        let moved = x + (i as f32 + 1.0) / 4.0;
        rec[POS_AT..POS_AT + 4].copy_from_slice(&moved.to_le_bytes());
        out.extend_from_slice(&rec);
    }
    out.extend_from_slice(&[0xff; 4]);
    std::fs::write(wdir.join("WdVolcaneYellow.dyo"), out).unwrap();

    let raw = std::fs::read(resource().join("character.inc")).unwrap();
    assert_eq!(&raw[..2], &[0xff, 0xfe], "character.inc is UTF-16 LE");
    let units: Vec<u16> = raw[2..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    let inc = String::from_utf16(&units).unwrap();
    let block = inc
        .find("\nMaFl_FIVESYSTEM")
        .expect("MaFl_FIVESYSTEM in character.inc");
    let off = inc[block..].find("SetOutput( false );").unwrap() + block;
    assert!(off - block < 400, "SetOutput is MaFl_FIVESYSTEM's own");
    let inc = format!(
        "{}{}",
        &inc[..off],
        &inc[off + "SetOutput( false );".len()..]
    );
    let mut bytes = vec![0xff, 0xfe];
    for u in inc.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    std::fs::write(dir.join("character.inc"), bytes).unwrap();

    let path = dir.display().to_string().replace('\\', "/");
    guard.server = Some(common::start_with(&[(
        "paths.overrides_dir",
        toml::Value::String(path),
    )])?);
    Some(guard)
}

/// A stand-in server and its overrides folder in `%TEMP%`: the server stops first, then the folder goes.
struct StandIn {
    server: Option<TestServer>,
    dir: PathBuf,
}

impl std::ops::Deref for StandIn {
    type Target = TestServer;
    fn deref(&self) -> &TestServer {
        self.server.as_ref().unwrap()
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        drop(self.server.take());
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A player standing at the stand-in NPCs, `penya` in the wallet.
fn at_the_npcs<'s>(server: &'s TestServer, name: &str, penya: u64) -> Actor<'s> {
    let mut a = must(Actor::spawn(server, name));
    let (x, z) = kawi_npc();
    teleport(&mut a, KAWI_WORLD, x + 0.5, z);
    set_gold(&mut a, penya);
    a
}

// ---- kawibawibo -----------------------------------------------------------------------------------------------------

const KAWI_WIN: i32 = 0;
const KAWI_LOST: i32 = 1;
const KAWI_DRAW: i32 = 2;
const KAWI_FAILED: i32 = 3;
const KAWI_GETITEM: i32 = 4;

/// `MiniGame_KawiBawiBo.txt`: `(streak, draw, lost, item define, count)` per `SENDITEM` row.
fn kawi_table() -> Vec<(i32, u32, u32, String, i32)> {
    scrub(&read_text("MiniGame_KawiBawiBo.txt"))
        .lines()
        .filter_map(|l| {
            let t: Vec<&str> = l.split_whitespace().collect();
            (t.first() == Some(&"SENDITEM")).then(|| {
                (
                    t[1].parse().unwrap(),
                    t[2].parse().unwrap(),
                    t[3].parse().unwrap(),
                    t[5].to_owned(),
                    t[6].parse().unwrap(),
                )
            })
        })
        .collect()
}

fn kawi(subs: &[Sub]) -> Option<KawibawiboResult> {
    match subs {
        [Sub::KawibawiboResult(r)] => Some(*r),
        [] => None,
        other => panic!("one KawibawiboResult expected, got {other:?}"),
    }
}

#[test]
fn kawibawibo_streaks_at_its_npc() {
    let Some(server) = common::start() else {
        return;
    };
    let mut a = must(Actor::spawn(&server, "Kawiplay"));
    let table = kawi_table();
    let max_win = table.iter().map(|r| r.0).max().unwrap();
    eprintln!(
        "MiniGame_KawiBawiBo.txt: {} rows, top streak {max_win}",
        table.len()
    );
    assert_eq!(
        (table.len(), max_win),
        (11, 10),
        "VS19 ships the Korean rows 0..=10"
    );
    let row = |streak: i32| table.iter().find(|r| r.0 == streak).unwrap();

    // what VS19's worlds place: the kawibawibo NPC, none of the other three
    assert!(
        !must(a.find("MaFl_KAWIBAWIBO")).is_empty(),
        "MaFl_KAWIBAWIBO stands"
    );
    for key in STAND_INS {
        assert!(
            must(a.find(key)).is_empty(),
            "{key} is not placed on retail data"
        );
    }

    // FIX (VR-012): away from the NPC every request is ignored
    assert_eq!(
        must(minigame(&mut a, MiniGameReq::KawiStart)),
        vec![],
        "no NPC in reach: ignored"
    );
    let (x, z) = kawi_npc();
    teleport(&mut a, KAWI_WORLD, x + 0.5, z);

    // no coupon: FAILED, nothing else
    let r = kawi(&must(minigame(&mut a, MiniGameReq::KawiStart))).unwrap();
    assert_eq!((r.result, r.win_count), (KAWI_FAILED, 0), "no coupon");
    assert_eq!(
        must(minigame(&mut a, MiniGameReq::KawiGetItem)),
        vec![],
        "a streak of 0 gets nothing"
    );

    let coupon = "II_SYS_SYS_EVE_KAWIBAWIBO";
    give(&mut a, coupon, 200);
    let (mut streak, mut last, mut collected) = (0, KAWI_FAILED, false);
    let mut seen = [false; 3];
    let mut after_prize_checked = false;
    // also needed: a round right after a kept win (free), and a loss that ends a streak
    let (mut after_win_checked, mut streak_lost) = (false, false);
    for round in 1..=200 {
        let before = count_of(&mut a, coupon);
        let r = kawi(&must(minigame(&mut a, MiniGameReq::KawiStart))).unwrap();
        let free = last == KAWI_WIN || last == KAWI_DRAW;
        assert_eq!(
            count_of(&mut a, coupon),
            before - i32::from(!free),
            "round {round} after {last}: a coupon unless the last was a win or a draw"
        );
        if last == KAWI_WIN {
            after_win_checked = true;
        }
        if last == KAWI_GETITEM {
            after_prize_checked = true;
        }
        match r.result {
            KAWI_WIN => {
                streak += 1;
                let (now, next) = (row(streak), row(streak + 1));
                assert_eq!(
                    (
                        r.win_count,
                        r.item_id,
                        r.item_count,
                        r.next_item_id,
                        r.next_item_count,
                        r.max_win_count
                    ),
                    (
                        streak,
                        tid(&a, &now.3),
                        now.4,
                        tid(&a, &next.3),
                        next.4,
                        max_win
                    ),
                    "round {round}: a win answers the prize of the new streak and of the next"
                );
            }
            KAWI_DRAW => assert_eq!(
                r.win_count, streak,
                "round {round}: a draw keeps the streak"
            ),
            KAWI_LOST => {
                streak_lost |= streak > 0;
                streak = 0;
                assert_eq!(r.win_count, 0, "round {round}: a loss resets the streak");
            }
            other => panic!("round {round}: result {other}"),
        }
        seen[usize::try_from(r.result).unwrap()] = true;
        last = r.result;
        if r.result == KAWI_WIN && !collected {
            let prize = row(streak);
            let have = count_of(&mut a, &prize.3);
            let g = kawi(&must(minigame(&mut a, MiniGameReq::KawiGetItem))).unwrap();
            assert_eq!(
                (g.result, g.win_count, g.item_id, g.item_count),
                (KAWI_GETITEM, streak, tid(&a, &prize.3), prize.4),
                "the prize of streak {streak}"
            );
            assert_eq!(
                count_of(&mut a, &prize.3),
                have + prize.4,
                "{} x{} in the bag",
                prize.3,
                prize.4
            );
            assert_eq!(
                must(minigame(&mut a, MiniGameReq::KawiGetItem)),
                vec![],
                "the streak is spent"
            );
            eprintln!(
                "round {round}: won streak {streak}, took {} x{}",
                prize.3, prize.4
            );
            (streak, last, collected) = (0, KAWI_GETITEM, true);
        }
        if seen.iter().all(|s| *s)
            && collected
            && after_prize_checked
            && after_win_checked
            && streak_lost
        {
            eprintln!("all results seen after {round} rounds");
            break;
        }
    }
    assert!(
        seen.iter().all(|s| *s)
            && collected
            && after_prize_checked
            && after_win_checked
            && streak_lost,
        "seen {seen:?}, collected {collected}"
    );
}

// ---- reassemble ---------------------------------------------------------------------------------------------------

/// `MiniGame_Reassemble.txt`: the `CARD` defines in order and the `ITEM` rows `(define, count, per million)`.
fn reassemble_data() -> (Vec<String>, Vec<(String, i32, u32)>) {
    let text = scrub(&read_text("MiniGame_Reassemble.txt"));
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let block = |name: &str| -> Vec<&str> {
        let at = tokens.iter().position(|t| *t == name).unwrap();
        let end = tokens[at..].iter().position(|t| *t == "}").unwrap() + at;
        tokens[at + 2..end].to_vec()
    };
    let cards = block("CARD").iter().map(|s| (*s).to_owned()).collect();
    let items = block("ITEM")
        .chunks(3)
        .map(|c| {
            (
                c[0].to_owned(),
                c[1].parse().unwrap(),
                c[2].parse().unwrap(),
            )
        })
        .collect();
    (cards, items)
}

#[test]
fn reassemble_takes_nine_cards_in_order() {
    let Some(server) = stand_in_server("reassemble") else {
        return;
    };
    let mut a = at_the_npcs(&server, "Puzzler", 0);
    let (cards, prizes) = reassemble_data();
    eprintln!("cards {cards:?}, prizes {prizes:?}");
    assert_eq!(cards.len(), 9);
    assert_eq!(prizes.iter().map(|p| p.2).sum::<u32>(), 1_000_000);

    let open = must(minigame(&mut a, MiniGameReq::ReassembleOpen));
    let ids: Vec<u32> = cards.iter().map(|c| tid(&a, c)).collect();
    assert!(
        matches!(&open[..], [Sub::ReassembleOpenWnd(w)] if w.card_item_ids == ids),
        "the window lists the cards in order: {open:?}"
    );

    let kinds: Vec<String> = {
        let mut k = cards.clone();
        k.dedup();
        k
    };
    let need = |k: &str| u32::try_from(cards.iter().filter(|c| *c == k).count()).unwrap();
    let slots = |a: &Actor<'_>, order: &[String]| -> Vec<u32> {
        let mut left: Vec<(String, Vec<u32>)> =
            kinds.iter().map(|k| (k.clone(), pieces(a, k))).collect();
        order
            .iter()
            .map(|c| {
                left.iter_mut()
                    .find(|(k, _)| k == c)
                    .unwrap()
                    .1
                    .pop()
                    .unwrap()
            })
            .collect()
    };
    let held = |a: &mut Actor<'_>| -> Vec<i32> { kinds.iter().map(|k| count_of(a, k)).collect() };

    // FIX: the first card's pieces one short (a stack of 2, or two single pieces): one piece named for its three
    // slots is refused (retail took one piece for the three)
    let first = kinds[0].clone();
    assert!(
        cards[..3].iter().all(|c| *c == first),
        "VS19: the first three slots hold one card"
    );
    give(&mut a, &first, need(&first) - 1);
    for k in &kinds[1..] {
        give(&mut a, k, need(k));
    }
    let one = pieces(&a, &first)[0];
    let mut short = vec![one; 3];
    short.extend(slots(&a, &cards[3..]));
    let before_short = held(&mut a);
    assert_eq!(
        must(minigame(&mut a, MiniGameReq::ReassembleStart(short))),
        vec![],
        "FIX: one piece for three slots"
    );
    assert_eq!(held(&mut a), before_short, "nothing taken");
    give(&mut a, &first, 1);
    let full = held(&mut a);

    // a wrong order: silent, nothing taken
    let mut wrong = cards.clone();
    wrong.rotate_left(3);
    let ids_wrong = slots(&a, &wrong);
    assert_eq!(
        must(minigame(&mut a, MiniGameReq::ReassembleStart(ids_wrong))),
        vec![],
        "a wrong order is silent"
    );
    assert_eq!(held(&mut a), full, "nothing taken");

    // the right order: the nine taken, the prize given
    let right = slots(&a, &cards);
    let prize = &prizes[0];
    let before = count_of(&mut a, &prize.0);
    let r = must(minigame(&mut a, MiniGameReq::ReassembleStart(right)));
    assert_eq!(
        r,
        vec![Sub::ReassembleResult(ReassembleResult {
            item_id: tid(&a, &prize.0),
            count: prize.1,
        })],
        "the prize (VS19: the only row, 1 000 000)"
    );
    assert_eq!(
        held(&mut a),
        vec![0; kinds.len()],
        "the nine cards are taken"
    );
    assert_eq!(count_of(&mut a, &prize.0), before + prize.1);
}

// ---- alphabet -----------------------------------------------------------------------------------------------------

/// One `WORD` of `MiniGame_Alphabet.txt`: the word (upper case), `nPublic`, the question key, the prize rows.
struct Word {
    word: String,
    public: usize,
    prizes: Vec<(String, i32, u32)>,
}

/// `PENYA` and the words in file order (the question id is the index).
fn alphabet_data() -> (i64, Vec<Word>) {
    let text = scrub(&read_text("MiniGame_Alphabet.txt"));
    let t: Vec<&str> = text.split_whitespace().collect();
    let (mut pay, mut words, mut i) = (0, Vec::new(), 0);
    while i < t.len() {
        match t[i] {
            "PENYA" => {
                pay = t[i + 1].parse().unwrap();
                i += 2;
            }
            "WORD" => {
                let end = t[i..].iter().position(|s| *s == "}").unwrap() + i;
                let prizes = t[i + 5..end]
                    .chunks(3)
                    .map(|c| {
                        (
                            c[0].to_owned(),
                            c[1].parse().unwrap(),
                            c[2].parse().unwrap(),
                        )
                    })
                    .collect();
                words.push(Word {
                    word: t[i + 1].to_uppercase(),
                    public: t[i + 2].parse().unwrap(),
                    prizes,
                });
                i = end + 1;
            }
            _ => i += 1,
        }
    }
    (pay, words)
}

fn card(letter: char) -> String {
    format!("II_SYS_SYS_EVE_{letter}_CARD")
}

/// The storage ids spelling `word` with the held letter cards.
fn spell(a: &Actor<'_>, word: &str) -> Vec<u32> {
    let mut used: Vec<u32> = Vec::new();
    word.chars()
        .map(|c| {
            let all = pieces(a, &card(c));
            let id = *all
                .iter()
                .find(|id| {
                    all.iter().filter(|x| x == id).count() > used.iter().filter(|x| x == id).count()
                })
                .unwrap();
            used.push(id);
            id
        })
        .collect()
}

fn alpha(subs: &[Sub]) -> AlphabetResult {
    match subs {
        [Sub::AlphabetResult(r)] => *r,
        other => panic!("one AlphabetResult expected, got {other:?}"),
    }
}

#[test]
fn alphabet_spells_the_offered_word() {
    let Some(server) = stand_in_server("alphabet") else {
        return;
    };
    let (pay, words) = alphabet_data();
    eprintln!("PENYA {pay}, {} words", words.len());
    assert_eq!((pay, words.len()), (50_000, 50), "VS19's fee and words");
    let mut a = at_the_npcs(&server, "Speller", 0);

    // open until a five-letter word is offered (VS19's `Surf` can never be spelt with five cards)
    let (q, w) = loop {
        let open = must(minigame(&mut a, MiniGameReq::AlphabetOpen));
        let [Sub::AlphabetOpenWnd(o)] = &open[..] else {
            panic!("one AlphabetOpenWnd expected, got {open:?}");
        };
        let w = &words[usize::try_from(o.question_id).unwrap()];
        let shown = char::from(w.word.as_bytes()[w.public - 1]);
        assert_eq!(
            (o.public_pos, o.public_char, o.question.as_str()),
            (
                i32::try_from(w.public).unwrap() - 1,
                i32::from(shown as u8),
                ""
            ),
            "word {} shows letter {} at {} and VS19's (empty) question",
            w.word,
            w.public,
            o.public_pos
        );
        if w.word.len() == 5 {
            break (o.question_id, w);
        }
    };
    eprintln!("offered {q}: {}", w.word);
    let mut letters: Vec<char> = w.word.chars().collect();
    for c in &letters {
        give(&mut a, &card(*c), 1);
    }
    let cards_held = |a: &mut Actor<'_>| -> i32 {
        let mut l: Vec<char> = w.word.chars().collect();
        l.sort_unstable();
        l.dedup();
        l.iter().map(|c| count_of(a, &card(*c))).sum()
    };

    // short of the fee: 998, nothing taken
    set_gold(&mut a, u64::try_from(pay - 1).unwrap());
    let ids = spell(&a, &w.word);
    let r = alpha(&must(minigame(
        &mut a,
        MiniGameReq::AlphabetStart {
            question: q,
            cards: ids.clone(),
        },
    )));
    assert_eq!(r.result, 998, "ALPHABET_NOTENOUGH_MONEY");
    assert_eq!(
        (gold(&mut a), cards_held(&mut a)),
        (u64::try_from(pay - 1).unwrap(), 5)
    );

    // FIX: a question that was not offered; a non-card item: 999, nothing taken
    set_gold(&mut a, u64::try_from(pay * 3).unwrap());
    let other = (q + 1) % i32::try_from(words.len()).unwrap();
    let r = alpha(&must(minigame(
        &mut a,
        MiniGameReq::AlphabetStart {
            question: other,
            cards: ids.clone(),
        },
    )));
    assert_eq!(r.result, 999, "FIX: only the offered question");
    give(&mut a, "II_CHR_FOO_COO_BULLHAMS", 1);
    let mut odd = ids.clone();
    odd[0] = pieces(&a, "II_CHR_FOO_COO_BULLHAMS")[0];
    let r = alpha(&must(minigame(
        &mut a,
        MiniGameReq::AlphabetStart {
            question: q,
            cards: odd,
        },
    )));
    assert_eq!(r.result, 999, "FIX: only letter cards");
    assert_eq!(
        (gold(&mut a), cards_held(&mut a)),
        (u64::try_from(pay * 3).unwrap(), 5),
        "nothing taken"
    );

    // a wrong word: the fee and the five cards are taken first, then 999
    letters.reverse();
    let reversed: String = letters.iter().collect();
    assert_ne!(reversed, w.word, "the word is no palindrome");
    let cards = spell(&a, &reversed);
    let r = alpha(&must(minigame(
        &mut a,
        MiniGameReq::AlphabetStart { question: q, cards },
    )));
    assert_eq!(r.result, 999, "ALPHABET_FAILED");
    assert_eq!(
        (gold(&mut a), cards_held(&mut a)),
        (u64::try_from(pay * 2).unwrap(), 0),
        "KEEP: the fee and the cards are gone"
    );

    // the right word: fee and cards taken, a prize of the word's list
    for c in w.word.chars() {
        give(&mut a, &card(c), 1);
    }
    let mark = a.log.len();
    let cards = spell(&a, &w.word);
    let r = alpha(&must(minigame(
        &mut a,
        MiniGameReq::AlphabetStart { question: q, cards },
    )));
    let prize = w
        .prizes
        .iter()
        .find(|p| tid(&a, &p.0) == r.item_id)
        .unwrap_or_else(|| panic!("{} is one of {}'s prizes", r.item_id, w.word));
    assert_eq!(
        (r.result, r.count),
        (q, prize.1),
        "the question id and the prize count"
    );
    assert_eq!(
        (gold(&mut a), cards_held(&mut a)),
        (u64::try_from(pay).unwrap(), 0)
    );
    let name = item_name(&a, r.item_id);
    assert!(
        texts(&a, mark).contains(&(tid(&a, "TID_GAME_REAPITEM"), vec![format!("\"{name}\"")])),
        "TID_GAME_REAPITEM \"{name}\": {:?}",
        texts(&a, mark)
    );
}

// ---- five-system --------------------------------------------------------------------------------------------------

/// `MiniGame_FiveSystem.txt`: `MINPENYA`, `MAXPENYA`, `MULTIPLE`.
fn five_data() -> (i32, i32, i32) {
    let text = scrub(&read_text("MiniGame_FiveSystem.txt"));
    let t: Vec<&str> = text.split_whitespace().collect();
    let val = |k: &str| {
        t[t.iter().position(|s| *s == k).unwrap() + 1]
            .parse()
            .unwrap()
    };
    (val("MINPENYA"), val("MAXPENYA"), val("MULTIPLE"))
}

fn five(subs: &[Sub]) -> Option<FiveSystemResult> {
    match subs {
        [Sub::FiveSystemResult(r)] => Some(*r),
        [] => None,
        other => panic!("one FiveSystemResult expected, got {other:?}"),
    }
}

fn bet(a: &mut Actor<'_>, face: i32, penya: i32) -> Option<FiveSystemResult> {
    five(&must(minigame(a, MiniGameReq::FiveBet { face, penya })))
}

#[test]
fn five_system_stakes_rolls_and_refunds() {
    let Some(server) = stand_in_server("five") else {
        return;
    };
    let (min, max, multiple) = five_data();
    eprintln!("MINPENYA {min}, MAXPENYA {max}, MULTIPLE {multiple}");
    let start = 1_000_000u64;
    let mut a = at_the_npcs(&server, "Dicer", start);
    let rich = u64::try_from(max).unwrap() + 1;

    let open = must(minigame(&mut a, MiniGameReq::FiveOpen));
    assert_eq!(
        open,
        vec![Sub::FiveSystemOpenWnd(FiveSystemOpenWnd {
            min_bet: min,
            max_bet: max,
            multiple,
        })],
        "the limits of the data"
    );

    // refusals: nothing taken
    assert_eq!(
        bet(&mut a, 0, min - 1).unwrap().result,
        999,
        "below MINPENYA: FIVESYSTEM_NOTENOUGH"
    );
    assert_eq!(
        bet(&mut a, 6, 1000).unwrap().result,
        997,
        "face 6: FIVESYSTEM_FAILED"
    );
    assert_eq!(
        bet(&mut a, 0, -5).unwrap().result,
        997,
        "a negative stake: FIVESYSTEM_FAILED"
    );
    assert_eq!(
        bet(&mut a, 0, i32::try_from(start).unwrap() + 1)
            .unwrap()
            .result,
        999,
        "above the wallet"
    );
    assert_eq!(
        bet(&mut a, 0, 0),
        None,
        "no stake, no withdrawal: nothing at all"
    );
    assert_eq!(gold(&mut a), start, "nothing taken by a refusal");

    // above MAXPENYA with a purse that holds it: the limit refuses, not the wallet (the same code)
    set_gold(&mut a, rich);
    assert_eq!(
        bet(&mut a, 0, max + 1).unwrap().result,
        999,
        "above MAXPENYA: FIVESYSTEM_NOTENOUGH"
    );
    assert_eq!(gold(&mut a), rich, "nothing taken above the limit");
    set_gold(&mut a, start);

    // a stake, a smaller one, a withdrawal
    let ok = |penya: i32, face: i32| FiveSystemResult {
        result: 996,
        penya,
        bet_num: face,
    };
    assert_eq!(bet(&mut a, 2, 1000), Some(ok(1000, 2)), "FIVESYSTEM_BETOK");
    assert_eq!(gold(&mut a), start - 1000);
    assert_eq!(
        bet(&mut a, 2, 400),
        Some(ok(400, 2)),
        "a smaller stake pays back the difference"
    );
    assert_eq!(gold(&mut a), start - 400);
    assert_eq!(bet(&mut a, 2, 0), Some(ok(0, 2)), "0 withdraws");
    assert_eq!(gold(&mut a), start);

    // the window closes: every stake comes back, no answer
    assert!(bet(&mut a, 0, 500).is_some() && bet(&mut a, 5, 700).is_some());
    assert_eq!(gold(&mut a), start - 1200);
    assert_eq!(
        must(minigame(&mut a, MiniGameReq::FiveClose)),
        vec![],
        "no answer to the close"
    );
    assert_eq!(gold(&mut a), start, "the stakes are back");

    // the same stake on all six faces: whatever face wins pays stake x MULTIPLE
    let stake = 10_000;
    for face in 0..6 {
        assert_eq!(bet(&mut a, face, stake), Some(ok(stake, face)));
    }
    assert_eq!(gold(&mut a), start - 6 * 10_000);
    let roll = five(&must(minigame(&mut a, MiniGameReq::FiveStart))).unwrap();
    assert!((0..6).contains(&roll.result), "a face: {roll:?}");
    assert_eq!(roll.penya, stake * multiple, "the face's stake x MULTIPLE");
    assert_eq!(gold(&mut a), start - 6 * 10_000 + 5 * 10_000);
    assert_eq!(
        must(minigame(&mut a, MiniGameReq::FiveClose)),
        vec![],
        "the roll cleared the stakes"
    );
    assert_eq!(
        gold(&mut a),
        start - 10_000,
        "nothing comes back after the roll"
    );

    // a stake on one face only: the roll pays it x MULTIPLE or nothing
    assert!(bet(&mut a, 3, 20_000).is_some());
    let before = gold(&mut a);
    let roll = five(&must(minigame(&mut a, MiniGameReq::FiveStart))).unwrap();
    let paid = if roll.result == 3 {
        20_000 * multiple
    } else {
        0
    };
    assert_eq!(
        (roll.penya, gold(&mut a)),
        (paid, before + u64::try_from(paid).unwrap()),
        "{roll:?}"
    );
}

// ---- the quiz -----------------------------------------------------------------------------------------------------

/// `QuizEvent.lua`: a `MIN(n)` / `SEC(n)` value in ms.
fn lua_ms(lua: &str, key: &str) -> u64 {
    let line = lua
        .lines()
        .find(|l| l.trim_start().starts_with(key))
        .unwrap();
    let v = line
        .split('=')
        .nth(1)
        .unwrap()
        .split("--")
        .next()
        .unwrap()
        .trim();
    let n: u64 = v[4..v.find(')').unwrap()].trim().parse().unwrap();
    if v.starts_with("MIN") {
        n * 60_000
    } else {
        n * 1000
    }
}

fn lua_str(lua: &str, key: &str) -> String {
    let line = lua
        .lines()
        .find(|l| l.trim_start().starts_with(key))
        .unwrap();
    let v = line
        .split('=')
        .nth(1)
        .unwrap()
        .split("--")
        .next()
        .unwrap()
        .trim();
    v.trim_matches('"').to_owned()
}

fn ticks(ms: u64) -> u32 {
    u32::try_from(ms / 1000).unwrap() * SEC
}

/// The quiz rect of `TYPE_4C` (`InitQuizData`) and the answer rects (`CRect::PtInRect`: right and bottom out).
const QUIZ_RECT: (i32, i32, i32, i32) = (1728, 1792, 1824, 1888);
const ANSWER_RECTS: [(i32, i32, i32, i32); 4] = [
    (1728, 1857, 1759, 1888),
    (1761, 1857, 1792, 1888),
    (1728, 1824, 1759, 1855),
    (1761, 1824, 1792, 1855),
];
const QUIZ_WORLD: u32 = 211;
const EXIT: (f32, f32) = (6971.984, 3336.884);

#[allow(clippy::cast_possible_truncation)]
fn inside(r: (i32, i32, i32, i32), x: f32, z: f32) -> bool {
    let (x, z) = (x as i32, z as i32);
    r.0 <= x && x < r.2 && r.1 <= z && z < r.3
}

/// The answer rect (1..=4) the actor stands in, 0 = none; `None` outside the quiz world.
fn answer_of(a: &mut Actor<'_>) -> Option<usize> {
    let (w, x, z) = place(a);
    (w == QUIZ_WORLD).then(|| {
        ANSWER_RECTS
            .iter()
            .position(|r| inside(*r, x, z))
            .map_or(0, |i| i + 1)
    })
}

fn in_watch_zone(a: &mut Actor<'_>) -> bool {
    let (w, x, z) = place(a);
    w == QUIZ_WORLD && !inside(QUIZ_RECT, x, z)
}

/// Runs a quiz phase of `ms`: `early` seconds before its end nothing of `what` has come, then second by second it
/// comes within `early + 2` seconds (each phase changes in the first 1 s slot strictly after its time). The quiz
/// messages since the start.
fn phase(
    a: &mut Actor<'_>,
    ms: u64,
    early: u32,
    what: &str,
    done: impl Fn(&QuizSeen) -> bool,
) -> Vec<QuizSeen> {
    let m = a.log.len();
    must(a.fast_forward(ticks(ms) - early * SEC));
    assert!(
        !quiz_since(a, m).iter().any(&done),
        "{what} before its time: {:?}",
        quiz_since(a, m)
    );
    for _ in 0..early + 2 {
        must(a.fast_forward(SEC));
        if quiz_since(a, m).iter().any(&done) {
            return quiz_since(a, m);
        }
    }
    panic!("{what} never came: {:?}", quiz_since(a, m));
}

/// Ticks `a` one tick at a time, 20 ms of real time apart, until `seen` holds; fails after 30 s of real time.
/// For database work (a read the open waits for, a mail write): never a fixed wait in ticks (testing.md §1). The
/// pause keeps game time close to real time meanwhile (one tick of 66 ms per 20 ms).
fn until_real(a: &mut Actor<'_>, what: &str, mut seen: impl FnMut(&mut Actor<'_>) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !seen(a) {
        assert!(
            std::time::Instant::now() < deadline,
            "{what}: not seen in 30 s"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
        must(a.wait_ticks(1));
    }
}

fn imported(server: &TestServer, questions: &[QuizQuestionRecord]) {
    let db = server.home().join(&DbConfig::default().path);
    let report =
        flyff_db::quiz_import::import_into(&db, &DbConfig::default(), questions, None).unwrap();
    eprintln!("imported: {report:?}");
    assert_eq!(report.inserted, u32::try_from(questions.len()).unwrap());
}

#[test]
fn quiz_runs_its_rounds_and_mails_the_winner() {
    let Some(server) = common::start() else {
        return;
    };
    let lua = read_text("QuizEvent.lua");
    let (entrance, wait, question, close_wait) = (
        lua_ms(&lua, "EntranceTime"),
        lua_ms(&lua, "WaitTime"),
        lua_ms(&lua, "QuestionTime"),
        lua_ms(&lua, "CloseWaitTime"),
    );
    let prize = lua_str(&lua, "PrizeItemId");
    eprintln!(
        "QuizEvent.lua: entrance {entrance}, wait {wait}, question {question}, close {close_wait}, {prize}"
    );
    assert!(lua.contains("TYPE_4C"), "VS19 runs a four-choice quiz");

    // three four-choice questions (answers 1, 3, 2), one disabled, one OX: only the three can be asked
    let asked = [("Q-one?", 1u8), ("Q-three?", 3), ("Q-two?", 2)];
    let mut qs: Vec<QuizQuestionRecord> = asked
        .iter()
        .map(|(q, ans)| QuizQuestionRecord::four_choice(*q, ["a", "b", "c", "d"], *ans))
        .collect();
    let mut off = QuizQuestionRecord::four_choice("Q-disabled?", ["a", "b", "c", "d"], 4);
    off.enabled = false;
    qs.push(off);
    qs.push(QuizQuestionRecord::ox("Q-ox?", 1));
    imported(&server, &qs);
    let answer = |q: &str| {
        usize::from(
            asked
                .iter()
                .find(|(t, _)| *t == q)
                .unwrap_or_else(|| panic!("{q:?} is not one of the enabled four-choice questions"))
                .1,
        )
    };

    let mut a = must(Actor::spawn(&server, "Quiza"));
    let mut b = must(Actor::spawn(&server, "Quizb"));
    let mut c = must(Actor::spawn(&server, "Quizc"));
    let mut late = must(Actor::spawn(&server, "Quizlate"));

    // closed: the entrance at a quiz-menu NPC of retail's data (MaFl_Juria) says so
    let mad = std::fs::read(dyo_path("WdMadrigal")).unwrap();
    let (_, jx, jz) = npc_record(&mad, "MaFl_Juria").expect("MaFl_Juria in WdMadrigal.dyo");
    teleport(&mut a, 1, jx + 1.0, jz);
    let mark = a.log.len();
    must(quiz_enter(&mut a));
    assert!(
        texts(&a, mark)
            .iter()
            .any(|t| t.0 == tid(&a, "TID_GAME_QUIZ_NOT_OPEN")),
        "TID_GAME_QUIZ_NOT_OPEN: {:?}",
        texts(&a, mark)
    );
    assert_eq!(place(&mut a).0, 1, "nobody moves");

    // open: the notice to everybody, MaFl_Ete at its place
    let mark_b = b.log.len();
    let mark_late = late.log.len();
    must(a.gm("/qeo"));
    // the open waits for its question read (a database read): until the first notice reaches B
    until_real(&mut a, "the quiz open notice", |_| {
        must(b.drain());
        quiz_since(&b, mark_b)
            .iter()
            .any(|s| matches!(s, QuizSeen::Notice { .. }))
    });
    let notices: Vec<QuizSeen> = quiz_since(&b, mark_b);
    eprintln!("open: {notices:?}");
    // `remain / MIN(1) + 1`: 11 when the notice runs in the very tick the open lands (the open waits for its
    // question read), else 10
    let left = i32::try_from(entrance / 60_000).unwrap();
    let pre1 = i32::try_from(tid(&b, "TID_GAME_QUIZ_PRE_NOTICE1")).unwrap();
    assert!(
        matches!(notices.first(), Some(QuizSeen::Notice { tid, all: false, channel: 1, time })
            if *tid == pre1 && (*time == left || *time == left + 1)),
        "PRE_NOTICE1 with the minutes left, to every player: {notices:?}"
    );
    assert!(!must(a.find("MaFl_Ete")).is_empty(), "MaFl_Ete stands");
    let state = must(a.gm("/content quiz")).join(" ");
    assert!(
        state.contains("3 questions"),
        "only the three enabled four-choice questions are loaded: {state}"
    );

    // the entrance: QuizState{4C, QE_OPEN}, the quiz zone
    let ete = (6963.0, 3214.0);
    for p in [&mut a, &mut b, &mut c] {
        teleport(p, 1, ete.0 + 1.0, ete.1);
        let mark = p.log.len();
        must(quiz_enter(p));
        assert_eq!(
            quiz_since(p, mark),
            vec![QuizSeen::State { kind: 2, state: 1 }],
            "{}: QuizState",
            p.name
        );
        assert!(
            answer_of(p).is_some_and(|z| z >= 1),
            "{} stands on an answer",
            p.name
        );
    }
    teleport(&mut late, 1, ete.0 + 1.0, ete.1);

    // the entrance time runs out (strictly after its end)
    let mut rounds = Vec::new();
    let wait_q = QuizSeen::Message {
        state: 0,
        text: text(&a, "TID_GAME_QUIZ_WAIT_QUESTION"),
    };
    // the setup above took a few seconds of the entrance time
    phase(&mut a, entrance, 10, "TID_GAME_QUIZ_WAIT_QUESTION", |s| {
        *s == wait_q
    });

    // a late player enters during the questions: the watch zone, no answer zone from there
    // the entrance notices came once a minute with the minutes left (`NoticeMessage`: remain / MIN(1) + 1)
    must(late.drain());
    let minutes: Vec<i32> = quiz_since(&late, mark_late)
        .iter()
        .filter_map(|s| match s {
            QuizSeen::Notice { tid, time, .. } if *tid == pre1 => Some(*time),
            _ => None,
        })
        .collect();
    // ten notices, one a minute (`tick > cycle`, cycle = +60 s): the first reads 10, or 11 when it ran at exactly
    // 10:00 left (then the next, strictly over a minute later, reads 9); the rest count 9 down to 1
    let first = minutes.first().copied().unwrap_or(0);
    assert!(first == left || first == left + 1, "{minutes:?}");
    assert_eq!(
        minutes[1..],
        (1..left).rev().collect::<Vec<_>>(),
        "one PRE_NOTICE1 a minute: {minutes:?}"
    );
    let mark = late.log.len();
    must(quiz_enter(&mut late));
    assert!(
        matches!(quiz_since(&late, mark).first(), Some(QuizSeen::State { kind: 2, state }) if *state != 1 && *state != 3),
        "QuizState of a running round: {:?}",
        quiz_since(&late, mark)
    );
    assert!(
        in_watch_zone(&mut late),
        "a late entrant goes to the watch zone"
    );

    let mut m_close = 0;
    for round in 1..=2usize {
        // the question
        let seen = phase(&mut a, wait, 1, "the question", |s| {
            matches!(s, QuizSeen::Question { .. })
        });
        let q = seen
            .iter()
            .find_map(|s| match s {
                QuizSeen::Question {
                    kind: 2,
                    text,
                    secs,
                } => {
                    assert_eq!(u64::try_from(*secs).unwrap(), question / 1000);
                    Some(text.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("round {round}: a question: {seen:?}"));
        assert!(
            seen.contains(&QuizSeen::Message {
                state: 4,
                text: text(&a, "TID_GAME_QUIZ_QUESTION")
            }),
            "round {round}: TID_GAME_QUIZ_QUESTION with QE_QUESTION"
        );
        // upstream sends the question with its choices, one per line (retail's text is one database string)
        let mut lines = q.lines();
        let q = lines.next().unwrap().to_owned();
        assert_eq!(
            lines.collect::<Vec<_>>(),
            ["a", "b", "c", "d"],
            "round {round}: the choices"
        );
        let right = answer(&q);
        eprintln!("round {round}: {q} (answer {right})");
        rounds.push(q.clone());
        // the picks: a and b right in round 1, c wrong; a right in round 2, b wrong
        let want = |pick: usize| if pick == 1 { right } else { right % 4 + 1 };
        let plan: Vec<usize> = match round {
            1 => vec![want(1), want(1), want(2)],
            _ => vec![want(1), want(2)],
        };
        for (p, zone) in [&mut a, &mut b, &mut c].into_iter().zip(&plan) {
            must(quiz_zone(p, 100 + i32::try_from(*zone).unwrap()));
            assert_eq!(
                answer_of(p),
                Some(*zone),
                "round {round}: {} on answer {zone}",
                p.name
            );
        }
        if round == 2 {
            // from the watch zone an answer zone is refused
            must(c.drain());
            let mark = c.log.len();
            must(quiz_zone(&mut c, 101));
            assert!(
                texts(&c, mark)
                    .iter()
                    .any(|t| t.0 == tid(&c, "TID_GAME_QUIZ_DO_NOT_TELEPORT")),
                "round 2: no answer zone from the watch zone"
            );
            assert!(in_watch_zone(&mut c));
        }
        // the answer
        let seen = phase(&mut a, question, 1, "the answer", |s| {
            matches!(s, QuizSeen::Message { state: 5, .. })
        });
        assert!(
            seen.contains(&QuizSeen::Message {
                state: 5,
                text: fill(
                    &text(&a, "TID_GAME_QUIZ_END_SOLVE_QUESTION"),
                    &round.to_string()
                ),
            }) && seen.contains(&QuizSeen::Message {
                state: 0,
                text: fill(
                    &text(&a, "TID_GAME_QUIZ_CORRECT_ANSWER_4C"),
                    &right.to_string()
                ),
            }),
            "round {round}: the end of the question and the answer: {seen:?}"
        );
        // during the drop-out wait an answer zone is refused (`QE_DROP_OUT`)
        must(b.drain());
        let mark = b.log.len();
        must(quiz_zone(&mut b, 100 + i32::try_from(right).unwrap()));
        assert!(
            texts(&b, mark)
                .iter()
                .any(|t| t.0 == tid(&b, "TID_GAME_QUIZ_DO_NOT_TELEPORT")),
            "round {round}: no answer change during the drop-out"
        );
        // the drop-out
        if round == 2 {
            // the closing notice follows the last drop-out in the next slot: b's log from here
            must(b.drain());
            m_close = b.log.len();
        }
        let seen = phase(&mut a, wait, 1, "the drop-out", |s| {
            matches!(s, QuizSeen::Message { state: 6, .. })
        });
        assert!(
            seen.contains(&QuizSeen::Message {
                state: 6,
                text: text(&a, "TID_GAME_QUIZ_DROP_OUT")
            }),
            "round {round}: TID_GAME_QUIZ_DROP_OUT: {seen:?}"
        );
        if round == 1 {
            assert_eq!(
                (answer_of(&mut a), answer_of(&mut b)),
                (Some(right), Some(right)),
                "the right stay"
            );
            assert!(
                in_watch_zone(&mut c),
                "the wrong one goes to the watch zone"
            );
        } else {
            assert!(
                seen.contains(&QuizSeen::Message {
                    state: 2,
                    text: fill(&text(&a, "TID_GAME_QUIZ_WINNERCOUNT"), "1")
                }),
                "one winner, QE_CLOSE_WAIT: {seen:?}"
            );
            assert_eq!(answer_of(&mut a), Some(right), "the winner stays");
            assert!(
                in_watch_zone(&mut b),
                "the wrong one goes to the watch zone"
            );
        }
    }
    let mut unique = rounds.clone();
    unique.dedup();
    assert_eq!(unique.len(), 2, "two different questions: {rounds:?}");

    // the prize: a mail to the winner only
    let prize_id = tid(&a, &prize);
    let title = text(&a, "TID_GAME_QUIZ_PRIZEITEM_TITLE");
    let mails = |p: &mut Actor<'_>| {
        must(mail::mailbox(p));
        mail::last_box(p).unwrap_or_default()
    };
    // the prize mail is a database write: until it is in the box (any mail at all, then checked)
    let mut won = Vec::new();
    until_real(&mut a, "the prize mail", |p| {
        won = mails(p);
        !won.is_empty()
    });
    assert!(
        won.iter().any(|m| m
            .item
            .as_ref()
            .is_some_and(|i| (i.item_id, i.num) == (prize_id, 1))
            && m.title == title),
        "{prize} x1 by mail, TID_GAME_QUIZ_PRIZEITEM_TITLE: {won:?}"
    );
    for p in [&mut b, &mut c, &mut late] {
        assert!(mails(p).is_empty(), "{}: no prize", p.name);
    }

    // one question left (<= REMAIN_QUIZ): the closing notice, CloseWaitTime later everybody out, the NPC gone
    must(b.drain());
    let closing = i32::try_from(tid(&b, "TID_GAME_QUIZ_CLOSING")).unwrap();
    assert!(
        quiz_since(&b, m_close)
            .iter()
            .any(|s| matches!(s, QuizSeen::Notice { tid, all: true, .. } if *tid == closing)),
        "TID_GAME_QUIZ_CLOSING to everybody: {:?}",
        quiz_since(&b, m_close)
    );
    // the notice came a few seconds ago (the prize checks): CloseWaitTime from it, within a few seconds
    must(a.fast_forward(ticks(close_wait) - 10 * SEC));
    assert_eq!(
        place(&mut a).0,
        QUIZ_WORLD,
        "still inside before CloseWaitTime"
    );
    let mut waited = 0;
    while place(&mut a).0 == QUIZ_WORLD {
        waited += 1;
        assert!(waited <= 12, "the quiz closes after CloseWaitTime");
        must(a.fast_forward(SEC));
    }
    eprintln!("closed {waited} s after CloseWaitTime - 10 s");
    for p in [&mut a, &mut b, &mut c, &mut late] {
        let (w, x, z) = place(p);
        assert!(
            w == 1 && (x - EXIT.0).abs() < 3.0 && (z - EXIT.1).abs() < 3.0,
            "{} back in Madrigal at the exit: {w} ({x}, {z})",
            p.name
        );
    }
    assert!(must(a.find("MaFl_Ete")).is_empty(), "MaFl_Ete is removed");
}

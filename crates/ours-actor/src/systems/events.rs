//! The event system as a player sees it (test plan item 32): the Event.lua descriptions the client is told
//! (`EventLuaDesc`: 1 started, 0 ended, 2 at login), the attendance bits (`CallTheRoll`), upstream's admin
//! events panel (the script families, the Lua events, the running list, the cached modifiers), the four NPC
//! mini-games (`__EVE_MINIGAME`: the ten client requests, the `MiniGame` answers) and the quiz (`__QUIZ`: the entrance,
//! the zone teleports, what the quiz tells its players) and the rainbow race (`__RAINBOW_RACE`: the five client requests,
//! the race state and game answers, upstream's admin panel).

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_game::admin::queries::content::{
    ContentPanel, PanelBody, events::EventsPanel, rainbow::RainbowPanel,
};
use flyff_game::admin::queries::{AdminQuery, AdminQueryResult};
use flyff_proto::pb;
use flyff_proto::pb::mini_game::Sub;
use flyff_proto::pb::server_msg::Msg;
use serde_json::{Value, json};

/// Ticks a mini-game or quiz request is given: the server answers in the tick that handles it.
const ANSWER_TICKS: u32 = 4;

/// Upstream's admin events panel.
pub fn panel(a: &mut Actor<'_>) -> Result<EventsPanel, Failure> {
    match a.query(AdminQuery::Content(ContentPanel::Events))? {
        AdminQueryResult::Content(v) => match v.body {
            PanelBody::Events(p) => Ok(p),
            other => Err(a.failure("events.panel", format!("{other:?}"))),
        },
        other => Err(a.failure("events.panel", format!("{other:?}"))),
    }
}

/// The `EventLuaDesc` messages since `mark`, as `(state, description)` in arrival order.
pub fn descs_since(a: &Actor<'_>, mark: usize) -> Vec<(i32, String)> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::EventLuaDesc(d) => Some((d.state, d.description.clone())),
            _ => None,
        })
        .collect()
}

/// The attendance bit words (`CallTheRoll`) since `mark`, in arrival order.
pub fn roll_bits_since(a: &Actor<'_>, mark: usize) -> Vec<i64> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::CallTheRoll(c) => Some(c.attendance_bits),
            _ => None,
        })
        .collect()
}

/// One of the ten mini-game requests (`DPSrvr.cpp` `OnKawibawiboStart` .. `OnFiveSystemDestroyWnd`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MiniGameReq {
    /// `KAWIBAWIBO_START`: one round of rock-paper-scissors.
    KawiStart,
    /// `KAWIBAWIBO_GETITEM`: the prize of the current streak.
    KawiGetItem,
    /// `REASSEMBLE_OPENWND`: the card list.
    ReassembleOpen,
    /// `REASSEMBLE_START`: nine inventory object ids, one per card slot.
    ReassembleStart(Vec<u32>),
    /// `ALPHABET_OPENWND`: a word to find.
    AlphabetOpen,
    /// `ALPHABET_START`: the offered question and five letter cards.
    AlphabetStart {
        /// The question id the window was opened with.
        question: i32,
        /// Five inventory object ids, in the order of the word.
        cards: Vec<u32>,
    },
    /// `FIVESYSTEM_OPENWND`: the stake limits.
    FiveOpen,
    /// `FIVESYSTEM_BET`: a stake on a face (0 withdraws it).
    FiveBet {
        /// The face, 0..=5.
        face: i32,
        /// The stake.
        penya: i32,
    },
    /// `FIVESYSTEM_START`: the roll.
    FiveStart,
    /// `FIVESYSTEM_DESTROYWND`: the window closes (the stakes come back).
    FiveClose,
}

impl MiniGameReq {
    fn msg(self) -> pb::client_envelope::Msg {
        use pb::client_envelope::Msg as C;
        match self {
            MiniGameReq::KawiStart => C::KawibawiboStart(pb::KawibawiboStart {}),
            MiniGameReq::KawiGetItem => C::KawibawiboGetItem(pb::KawibawiboGetItem {}),
            MiniGameReq::ReassembleOpen => C::ReassembleOpenWnd(pb::ReassembleOpenWnd {}),
            MiniGameReq::ReassembleStart(item_obj_ids) => {
                C::ReassembleStart(pb::ReassembleStart { item_obj_ids })
            }
            MiniGameReq::AlphabetOpen => C::AlphabetOpenWnd(pb::AlphabetOpenWnd {}),
            MiniGameReq::AlphabetStart { question, cards } => C::AlphabetStart(pb::AlphabetStart {
                question_id: question,
                item_obj_ids: cards,
            }),
            MiniGameReq::FiveOpen => C::FiveSystemOpenWnd(pb::FiveSystemOpenWnd {}),
            MiniGameReq::FiveBet { face, penya } => C::FiveSystemBet(pb::FiveSystemBet {
                bet_num: face,
                bet_penya: penya,
            }),
            MiniGameReq::FiveStart => C::FiveSystemStart(pb::FiveSystemStart {}),
            MiniGameReq::FiveClose => C::FiveSystemDestroyWnd(pb::FiveSystemDestroyWnd {}),
        }
    }
}

/// The `MiniGame` answers since `mark`, in arrival order.
pub fn minigame_since(a: &Actor<'_>, mark: usize) -> Vec<Sub> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::MiniGame(m) => m.sub.clone(),
            _ => None,
        })
        .collect()
}

/// Sends one mini-game request and returns the `MiniGame` answers of the next ticks (empty: refused silently).
pub fn minigame(a: &mut Actor<'_>, req: MiniGameReq) -> Result<Vec<Sub>, Failure> {
    let mark = a.log.len();
    a.send(req.msg())?;
    a.settle(mark, ANSWER_TICKS, None, |_, _| None)?;
    Ok(minigame_since(a, mark))
}

/// What the quiz told a player (`AddQuizEventState`, `AddQuizEventMessage`, `AddQuizQuestion`,
/// `SendQuizSystemMessage`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuizSeen {
    /// `QuizState{type, state}` (at the entrance).
    State {
        /// `TYPE_OX` 1, `TYPE_4C` 2.
        kind: i32,
        /// `QE_*`.
        state: i32,
    },
    /// `QuizMessage{message, state}` (0 = no state change).
    Message {
        /// `QE_*` or 0.
        state: i32,
        /// The text.
        text: String,
    },
    /// `QuizQuestion{type, question, count}` (`count` = the seconds to answer).
    Question {
        /// The type.
        kind: i32,
        /// The question.
        text: String,
        /// `m_dwQuestionTime / SEC(1)`.
        secs: i32,
    },
    /// `QuizNotice{text_id, all, channel, time}` (to everybody online).
    Notice {
        /// The text id.
        tid: i32,
        /// `bAll`.
        all: bool,
        /// The channel.
        channel: i32,
        /// The minutes.
        time: i32,
    },
}

/// The quiz messages since `mark`, in arrival order.
pub fn quiz_since(a: &Actor<'_>, mark: usize) -> Vec<QuizSeen> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::QuizState(m) => Some(QuizSeen::State {
                kind: m.r#type,
                state: m.state,
            }),
            Msg::QuizMessage(m) => Some(QuizSeen::Message {
                state: m.state,
                text: m.message.clone(),
            }),
            Msg::QuizQuestion(m) => Some(QuizSeen::Question {
                kind: m.r#type,
                text: m.question.clone(),
                secs: m.count,
            }),
            Msg::QuizNotice(m) => Some(QuizSeen::Notice {
                tid: m.text_id,
                all: m.all,
                channel: m.channel,
                time: m.time,
            }),
            _ => None,
        })
        .collect()
}

/// `QUIZ_ENTRANCE` (the menu of an NPC with `MMI_QUIZ_ENTRANCE`); settles the answer ticks.
pub fn quiz_enter(a: &mut Actor<'_>) -> Result<(), Failure> {
    let mark = a.log.len();
    a.send(pb::client_envelope::Msg::QuizEntrance(pb::QuizEntrance {}))?;
    a.settle(mark, ANSWER_TICKS, None, |_, _| None)?;
    Ok(())
}

/// `QUIZ_TELEPORT{zone}` (`ZONE_QUIZ` 100, `ZONE_1..4` 101..=104, `ZONE_WATCHING` 105, `ZONE_EXIT` 106); settles the
/// answer ticks.
pub fn quiz_zone(a: &mut Actor<'_>, zone: i32) -> Result<(), Failure> {
    let mark = a.log.len();
    a.send(pb::client_envelope::Msg::QuizTeleport(pb::QuizTeleport {
        zone,
    }))?;
    a.settle(mark, ANSWER_TICKS, None, |_, _| None)?;
    Ok(())
}

/// One rainbow race request (`DPSrvr.cpp` `OnRainbowRacePrevRankingOpenWnd` .. `OnRainbowRaceReqFinish`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RainbowReq {
    /// `RAINBOWRACE_PREVRANKING_OPENWND`: the previous ranking.
    PrevRanking,
    /// `RAINBOWRACE_APPLICATION_OPENWND`: the number of applicants.
    ApplicationWindow,
    /// `RAINBOWRACE_APPLICATION`: apply (the fee of the day).
    Apply,
    /// `RAINBOWRACE_REQ_FINISH`: report after the seventh game.
    Finish,
    /// `RAINBOWRACE_MINIGAME_PACKET` (`__MINIGAME_PACKET`, with `data` `__MINIGAME_EXT_PACKET`).
    Game {
        /// The game's bit (`1 << RMG_*`).
        game: u32,
        /// `MP_*`.
        state: i32,
        /// `nParam1`.
        p1: i32,
        /// `nParam2`.
        p2: i32,
        /// The texts of an ext packet.
        data: Option<Vec<String>>,
    },
}

impl RainbowReq {
    fn msg(self) -> pb::client_envelope::Msg {
        use pb::client_envelope::Msg as C;
        match self {
            RainbowReq::PrevRanking => {
                C::RainbowRacePrevRankingOpenWndReq(pb::RainbowRacePrevRankingOpenWndReq {})
            }
            RainbowReq::ApplicationWindow => {
                C::RainbowRaceApplicationOpenWndReq(pb::RainbowRaceApplicationOpenWndReq {})
            }
            RainbowReq::Apply => C::RainbowRaceApplication(pb::RainbowRaceApplication {}),
            RainbowReq::Finish => C::RainbowRaceReqFinish(pb::RainbowRaceReqFinish {}),
            RainbowReq::Game {
                game,
                state,
                p1,
                p2,
                data,
            } => C::RainbowRaceMiniGamePacket(pb::RainbowRaceMiniGamePacket {
                ext: data.is_some(),
                packet: Some(pb::MiniGamePacket {
                    now_game: game,
                    state,
                    param1: p1,
                    param2: p2,
                }),
                data: data.unwrap_or_default(),
            }),
        }
    }
}

/// What the rainbow race told a player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RainbowSeen {
    /// `RAINBOWRACE_APPLICATION_OPENWND`: how many applied.
    Applicants(i32),
    /// `RAINBOWRACE_PREVRANKING_OPENWND`: the previous ranking (character ids).
    PrevRanking(Vec<u32>),
    /// `RAINBOWRACE_NOWSTATE` (`CRainbowRace::Serialize`).
    State {
        /// The bit of the current game.
        now: u32,
        /// The bits of the completed games.
        done: u32,
        /// The milliseconds left.
        remain_ms: u32,
    },
    /// `RAINBOWRACE_MINIGAMESTATE`, with `data` `RAINBOWRACE_MINIGAMEEXTSTATE`.
    Game {
        /// The game's bit.
        game: u32,
        /// `MP_*`.
        state: i32,
        /// `nParam1`.
        p1: i32,
        /// `nParam2`.
        p2: i32,
        /// The texts of an ext packet.
        data: Option<Vec<String>>,
    },
}

fn rainbow_game(p: pb::MiniGamePacket, data: Option<Vec<String>>) -> RainbowSeen {
    RainbowSeen::Game {
        game: p.now_game,
        state: p.state,
        p1: p.param1,
        p2: p.param2,
        data,
    }
}

/// The rainbow race messages since `mark`, in arrival order.
pub fn rainbow_since(a: &Actor<'_>, mark: usize) -> Vec<RainbowSeen> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::RainbowRaceApplicationOpenWndNtf(m) => Some(RainbowSeen::Applicants(m.applicants)),
            Msg::RainbowRacePrevRankingOpenWndNtf(m) => {
                Some(RainbowSeen::PrevRanking(m.id_players.clone()))
            }
            Msg::RainbowRaceNowState(m) => {
                let r = m.race.unwrap_or_default();
                Some(RainbowSeen::State {
                    now: r.now_game,
                    done: r.completed_mask,
                    remain_ms: r.remain_ms,
                })
            }
            Msg::RainbowRaceMiniGameState(m) => {
                Some(rainbow_game(m.packet.unwrap_or_default(), None))
            }
            Msg::RainbowRaceMiniGameExtState(m) => {
                let x = m.packet.clone().unwrap_or_default();
                Some(rainbow_game(x.packet.unwrap_or_default(), Some(x.data)))
            }
            _ => None,
        })
        .collect()
}

/// Sends one rainbow race request and returns the race messages of the next ticks (a refusal is a text, read it from
/// the log; some are silent).
pub fn rainbow(a: &mut Actor<'_>, req: RainbowReq) -> Result<Vec<RainbowSeen>, Failure> {
    let mark = a.log.len();
    a.send(req.msg())?;
    a.settle(mark, ANSWER_TICKS, None, |_, _| None)?;
    Ok(rainbow_since(a, mark))
}

/// Upstream's admin rainbow-race panel.
pub fn rainbow_panel(a: &mut Actor<'_>) -> Result<RainbowPanel, Failure> {
    match a.query(AdminQuery::Content(ContentPanel::RainbowRace))? {
        AdminQueryResult::Content(v) => match v.body {
            PanelBody::RainbowRace(p) => Ok(p),
            other => Err(a.failure("rainbow.panel", format!("{other:?}"))),
        },
        other => Err(a.failure("rainbow.panel", format!("{other:?}"))),
    }
}

fn verb_rainbow(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    const VERB: &str = "rainbow.request";
    let kind = args::str(a, v, VERB, "request")?.to_owned();
    let n = |key: &str| {
        v.get(key)
            .and_then(Value::as_i64)
            .and_then(|n| i32::try_from(n).ok())
            .unwrap_or(0)
    };
    let req = match kind.as_str() {
        "prev_ranking" => RainbowReq::PrevRanking,
        "application_window" => RainbowReq::ApplicationWindow,
        "apply" => RainbowReq::Apply,
        "finish" => RainbowReq::Finish,
        "game" => RainbowReq::Game {
            game: u32::try_from(n("game")).unwrap_or(0),
            state: n("state"),
            p1: n("p1"),
            p2: n("p2"),
            data: v
                .get("texts")
                .and_then(Value::as_str)
                .map(|t| t.split(',').map(str::to_owned).collect()),
        },
        other => return Err(a.failure(VERB, format!("unknown request {other}"))),
    };
    a.run(VERB, move |a| {
        let start = a.now();
        let mark = a.log.len();
        let seen: Vec<String> = rainbow(a, req)?.iter().map(|s| format!("{s:?}")).collect();
        let texts = a.texts_since(mark);
        let outcome = if seen.is_empty() && texts.is_empty() {
            Outcome::Idle
        } else {
            Outcome::Done("answered".to_owned())
        };
        Ok(Settled::new(outcome, ANSWER_TICKS, start)
            .with(json!({ "rainbow": seen, "texts": texts })))
    })
}

fn verb_minigame(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    const VERB: &str = "minigame.request";
    let kind = args::str(a, v, VERB, "request")?.to_owned();
    let n = |key: &str| {
        v.get(key)
            .and_then(Value::as_i64)
            .and_then(|n| i32::try_from(n).ok())
            .unwrap_or(0)
    };
    let objs: Vec<u32> = args::str(a, v, VERB, "objs")
        .unwrap_or("")
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    let req = match kind.as_str() {
        "kawibawibo" => MiniGameReq::KawiStart,
        "kawibawibo_get" => MiniGameReq::KawiGetItem,
        "reassemble_open" => MiniGameReq::ReassembleOpen,
        "reassemble" => MiniGameReq::ReassembleStart(objs),
        "alphabet_open" => MiniGameReq::AlphabetOpen,
        "alphabet" => MiniGameReq::AlphabetStart {
            question: n("question"),
            cards: objs,
        },
        "five_open" => MiniGameReq::FiveOpen,
        "five_bet" => MiniGameReq::FiveBet {
            face: n("face"),
            penya: n("penya"),
        },
        "five_start" => MiniGameReq::FiveStart,
        "five_close" => MiniGameReq::FiveClose,
        other => return Err(a.failure(VERB, format!("unknown request {other}"))),
    };
    a.run(VERB, move |a| {
        let start = a.now();
        let subs = minigame(a, req)?;
        let outcome = if subs.is_empty() {
            Outcome::Idle
        } else {
            Outcome::Done("answered".to_owned())
        };
        let shown: Vec<String> = subs.iter().map(|s| format!("{s:?}")).collect();
        Ok(Settled::new(outcome, ANSWER_TICKS, start).with(json!({ "answers": shown })))
    })
}

fn verb_quiz(a: &mut Actor<'_>, verb: &'static str, zone: Option<i32>) -> Result<Report, Failure> {
    a.run(verb, move |a| {
        let start = a.now();
        let mark = a.log.len();
        match zone {
            Some(z) => quiz_zone(a, z)?,
            None => quiz_enter(a)?,
        }
        let seen: Vec<String> = quiz_since(a, mark)
            .iter()
            .map(|q| format!("{q:?}"))
            .collect();
        let texts = a.texts_since(mark);
        Ok(
            Settled::new(Outcome::Done("sent".to_owned()), ANSWER_TICKS, start)
                .with(json!({ "quiz": seen, "texts": texts })),
        )
    })
}

/// Registers the event verbs.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "minigame.request",
        help: "one NPC mini-game request (the NPC's menu must be in reach): kawibawibo, kawibawibo_get, reassemble_open, \
               reassemble, alphabet_open, alphabet, five_open, five_bet, five_start, five_close; the MiniGame answers",
        args: const {
            &[
                Arg::req("request", Kind::Str, "which request (kawibawibo, five_bet ...)"),
                Arg::opt("objs", Kind::Str, "inventory object ids, comma separated (reassemble: 9, alphabet: 5)"),
                Arg::opt("question", Kind::Num, "alphabet: the question id the window offered"),
                Arg::opt("face", Kind::Num, "five_bet: the face 0..=5"),
                Arg::opt("penya", Kind::Num, "five_bet: the stake (0 withdraws)"),
            ]
        },
        run: verb_minigame,
    });
    r.register(Verb {
        name: "quiz.enter",
        help: "the quiz entrance (an NPC with the quiz menu in reach); what the quiz said and the texts",
        args: const { &[] },
        run: |a, _| verb_quiz(a, "quiz.enter", None),
    });
    r.register(Verb {
        name: "quiz.zone",
        help: "a quiz teleport: 100 the quiz zone, 101..104 an answer, 105 the watch zone, 106 out to Madrigal",
        args: const { &[Arg::req("zone", Kind::Num, "the zone (100..=106)")] },
        run: |a, v| {
            let z = i32::try_from(args::u32(a, v, "quiz.zone", "zone")?).unwrap_or(0);
            verb_quiz(a, "quiz.zone", Some(z))
        },
    });
    r.register(Verb {
        name: "rainbow.request",
        help: "one rainbow race request (its NPC in reach): prev_ranking, application_window, apply, finish, game (a \
               mini-game packet); what the race answered and the texts",
        args: const {
            &[
                Arg::req("request", Kind::Str, "which request (apply, game ...)"),
                Arg::opt("game", Kind::Num, "game: the game's bit (1 rock-paper-scissors .. 64 ladder)"),
                Arg::opt("state", Kind::Num, "game: 1 opens the window, 2 plays, 5 the time ran out"),
                Arg::opt("p1", Kind::Num, "game: the first number (an answer, a time, a card)"),
                Arg::opt("p2", Kind::Num, "game: the second number (a card)"),
                Arg::opt("texts", Kind::Str, "game: the typed texts, comma separated"),
            ]
        },
        run: verb_rainbow,
    });
    r.register(Verb {
        name: "events.panel",
        help: "the Event.lua events, the running ones and the cached modifiers (upstream's admin panel)",
        args: const { &[] },
        run: |a, _| {
            a.run("events.panel", |a| {
                let start = a.now();
                let p = panel(a)?;
                Ok(Settled::new(Outcome::Done("read".to_owned()), 0, start).with(json!({
                    "events": p.events,
                    "running": p.running,
                    "modifiers": p.modifiers,
                })))
            })
        },
    });
}

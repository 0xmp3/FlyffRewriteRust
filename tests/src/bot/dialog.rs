//! The bot's NPC dialog store (Plan/60 §11.4 `npc_open` / `dialog_key`; WP-TEST-19): the state the browser's `dialogStore`
//! keeps (`web/src/features/npc/dialog/state.ts`: `m_aKeyButton`, `m_aWordButton`, the text pages, the two quest lists), driven by
//! the same rules. One accepted request of the player is answered with ONE `DialogOps` (Plan/20 §7.5); the operations are applied
//! in order. The client drops a message of another NPC or with a `session_seq` that is not above the last applied one.
//!
//! The mirror is exact about what a *player* would see, so a scenario can say "the NPC offered these keys" and "the farewell closed the
//! window" without caring how the script produced them.

use flyff_proto::pb;
use flyff_proto::pb::dialog_op::Op;

/// `m_aKeyButton[32]`, `m_aWordButton[32]`.
pub const MAX_BUTTONS: usize = 32;
/// How many responses the history keeps.
const HISTORY: usize = 64;

/// A key or answer button (`DialogKey`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    /// The label shown.
    pub word: String,
    /// What `ScriptDlg.key` carries when it is clicked.
    pub key: String,
    /// `ScriptDlg.param`.
    pub param: u32,
    /// `ScriptDlg.quest_id`.
    pub quest_id: u32,
}

impl From<&pb::DialogKey> for Button {
    fn from(k: &pb::DialogKey) -> Button {
        Button {
            word: k.word.clone(),
            key: k.key.clone(),
            param: k.param,
            quest_id: k.quest_id,
        }
    }
}

/// An effect of an operation outside the dialog window (the own stats, a rename window, the navigator arrow).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// `INITSTAT*`: `stat` back to 15, the remaining points = `value`.
    InitStat {
        /// `all`, `str`, `sta`, `dex` or `int`.
        stat: &'static str,
        /// The remaining growth points.
        value: u32,
    },
    /// `QUERYSETPLAYERNAME`.
    RenamePlayer,
    /// `SETNAVIGATOR`.
    Navigator {
        /// The world.
        world: u32,
    },
}

/// One applied response, for reports and assertions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    /// The NPC.
    pub npc: u32,
    /// `session_seq`.
    pub seq: u32,
    /// The operations as text (`add_key Introduction`, `say "..."`, `exit`, ...).
    pub ops: Vec<String>,
    /// The texts of the `say` operations, as sent.
    pub said: Vec<String>,
    /// The bot frame the message arrived at.
    pub frame: u64,
}

/// The dialog of the bot.
#[derive(Clone, Debug, Default)]
pub struct DialogLog {
    /// A dialog is open (`begin` ran and `exit`/`close` did not).
    pub open: bool,
    /// The NPC the dialog belongs to (0 = none).
    pub npc: u32,
    /// The last applied `session_seq`.
    pub seq: u32,
    /// The key buttons.
    pub keys: Vec<Button>,
    /// The answer buttons (cleared when the bot sends a request, like the window does).
    pub answers: Vec<Button>,
    /// The text pages in order (every `say` appends one).
    pub pages: Vec<String>,
    /// The "new quest" list.
    pub new_quests: Vec<Button>,
    /// The "current quest" list.
    pub current_quests: Vec<Button>,
    /// `exit` was received: the window closed itself.
    pub exited: bool,
    /// `DialogOps` messages received, applied or not.
    pub received: u64,
    /// Responses applied.
    pub responses: u64,
    /// Responses dropped by the stale rule (another NPC, a sequence number that is not above the last).
    pub stale: u64,
    /// The effects outside the window, in order.
    pub effects: Vec<Effect>,
    /// The last responses (bounded).
    pub history: Vec<Response>,
}

/// One operation as text.
pub fn op_text(op: &pb::DialogOp) -> String {
    match op.op.as_ref() {
        Some(Op::AddKey(k)) => format!("add_key {}", k.word),
        Some(Op::AddAnswer(k)) => format!("add_answer {}", k.word),
        Some(Op::NewQuest(k)) => format!("new_quest {}", k.word),
        Some(Op::CurrQuest(k)) => format!("curr_quest {}", k.word),
        Some(Op::RemoveKey(t)) => format!("remove_key {}", t.text),
        Some(Op::Say(t)) => format!("say {:?}", t.text),
        Some(Op::SayQuest(t)) => format!("say_quest {:?}", t.text),
        Some(Op::Exit(_)) => "exit".to_owned(),
        Some(Op::RemoveAllKey(_)) => "remove_all_key".to_owned(),
        Some(other) => format!("{other:?}"),
        None => "empty".to_owned(),
    }
}

impl DialogLog {
    /// The bot opens a dialog with `npc` (it is about to send the `#init` request): a fresh state.
    pub fn begin(&mut self, npc: u32) {
        let (received, responses, stale) = (self.received, self.responses, self.stale);
        let history = std::mem::take(&mut self.history);
        *self = DialogLog {
            open: true,
            npc,
            received,
            responses,
            stale,
            history,
            ..DialogLog::default()
        };
    }

    /// The window closes (Esc, the NPC leaves, a world change): nothing is sent to the server.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// The bot sends a key or answer: the answers of the last response are gone.
    pub fn on_request(&mut self) {
        self.answers.clear();
    }

    /// The words of the key buttons.
    pub fn key_words(&self) -> Vec<&str> {
        self.keys.iter().map(|k| k.word.as_str()).collect()
    }

    /// The button with `word` among the keys, then among the answers.
    pub fn button(&self, word: &str) -> Option<&Button> {
        self.keys
            .iter()
            .chain(&self.answers)
            .find(|b| b.word == word || b.key == word)
    }

    /// The text of the last page.
    pub fn last_page(&self) -> Option<&str> {
        self.pages.last().map(String::as_str)
    }

    /// Applies a `DialogOps` message (`CDPClient::OnRunScriptFunc`). Returns `true` when it was applied, `false` when the stale
    /// rule dropped it.
    pub fn on_ops(&mut self, m: &pb::DialogOps, frame: u64) -> bool {
        self.received += 1;
        if !self.open || m.npc_obj_id != self.npc || m.session_seq <= self.seq {
            self.stale += 1;
            return false;
        }
        for o in &m.ops {
            let Some(op) = o.op.as_ref() else { continue };
            match op {
                Op::AddKey(k) => {
                    let b = Button::from(k);
                    if self.keys.len() < MAX_BUTTONS && !self.keys.iter().any(|x| x.word == b.word)
                    {
                        self.keys.push(b);
                    }
                }
                Op::RemoveKey(t) => {
                    if let Some(i) = self.keys.iter().position(|k| k.key == t.text) {
                        self.keys.remove(i);
                    }
                }
                Op::RemoveAllKey(_) => {
                    self.keys.clear();
                    self.new_quests.clear();
                    self.current_quests.clear();
                }
                Op::AddAnswer(k) => {
                    if self.answers.len() < MAX_BUTTONS {
                        self.answers.push(Button::from(k));
                    }
                }
                Op::Say(t) | Op::SayQuest(t) => self.pages.push(t.text.clone()),
                Op::NewQuest(k) => {
                    let b = Button::from(k);
                    if !self.new_quests.iter().any(|x| x.word == b.word) {
                        self.new_quests.push(b);
                    }
                }
                Op::CurrQuest(k) => {
                    let b = Button::from(k);
                    if !self.current_quests.iter().any(|x| x.word == b.word) {
                        self.current_quests.push(b);
                    }
                }
                Op::Exit(_) => {
                    self.exited = true;
                    self.open = false;
                }
                Op::InitStat(v) => self.effects.push(Effect::InitStat {
                    stat: "all",
                    value: v.value,
                }),
                Op::InitStr(v) => self.effects.push(Effect::InitStat {
                    stat: "str",
                    value: v.value,
                }),
                Op::InitSta(v) => self.effects.push(Effect::InitStat {
                    stat: "sta",
                    value: v.value,
                }),
                Op::InitDex(v) => self.effects.push(Effect::InitStat {
                    stat: "dex",
                    value: v.value,
                }),
                Op::InitInt(v) => self.effects.push(Effect::InitStat {
                    stat: "int",
                    value: v.value,
                }),
                Op::SetNavigator(n) => self.effects.push(Effect::Navigator { world: n.value }),
                Op::QuerySetPlayerName(_) => self.effects.push(Effect::RenamePlayer),
                Op::SetMark(_)
                | Op::GoMark(_)
                | Op::EndSay(_)
                | Op::CreateGuild(_)
                | Op::DestroyGuild(_) => {}
            }
        }
        self.seq = m.session_seq;
        self.responses += 1;
        if self.history.len() >= HISTORY {
            self.history.remove(0);
        }
        self.history.push(Response {
            npc: m.npc_obj_id,
            seq: m.session_seq,
            ops: m.ops.iter().map(op_text).collect(),
            said: m
                .ops
                .iter()
                .filter_map(|o| match o.op.as_ref() {
                    Some(Op::Say(t) | Op::SayQuest(t)) => Some(t.text.clone()),
                    _ => None,
                })
                .collect(),
            frame,
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(word: &str) -> pb::DialogOp {
        pb::DialogOp {
            op: Some(Op::AddKey(pb::DialogKey {
                word: word.to_owned(),
                key: word.to_owned(),
                param: 0,
                quest_id: 0,
            })),
        }
    }

    fn say(text: &str) -> pb::DialogOp {
        pb::DialogOp {
            op: Some(Op::Say(pb::DialogText {
                text: text.to_owned(),
                quest_id: 0,
            })),
        }
    }

    fn ops(npc: u32, seq: u32, ops: Vec<pb::DialogOp>) -> pb::DialogOps {
        pb::DialogOps {
            npc_obj_id: npc,
            ops,
            session_seq: seq,
        }
    }

    #[test]
    fn keys_are_unique_by_word_and_pages_accumulate() {
        let mut d = DialogLog::default();
        d.begin(7);
        assert!(d.on_ops(
            &ops(
                7,
                1,
                vec![
                    key("Introduction"),
                    key("Farewell"),
                    key("Farewell"),
                    say("hi")
                ]
            ),
            10
        ));
        assert_eq!(d.key_words(), ["Introduction", "Farewell"]);
        assert_eq!(d.pages, ["hi"]);
        assert_eq!(d.seq, 1);
        assert!(d.on_ops(&ops(7, 2, vec![say("more")]), 20));
        assert_eq!(d.pages, ["hi", "more"]);
        assert_eq!(d.history.len(), 2);
    }

    #[test]
    fn a_stale_or_foreign_message_is_dropped() {
        let mut d = DialogLog::default();
        // no dialog open
        assert!(!d.on_ops(&ops(7, 1, vec![say("x")]), 1));
        d.begin(7);
        assert!(d.on_ops(&ops(7, 3, vec![say("a")]), 1));
        assert!(!d.on_ops(&ops(7, 3, vec![say("same seq")]), 2));
        assert!(!d.on_ops(&ops(7, 2, vec![say("older")]), 3));
        assert!(!d.on_ops(&ops(8, 9, vec![say("other npc")]), 4));
        assert_eq!(d.pages, ["a"]);
        assert_eq!(d.stale, 4);
    }

    #[test]
    fn exit_closes_and_remove_all_key_clears_the_lists() {
        let mut d = DialogLog::default();
        d.begin(1);
        d.on_ops(&ops(1, 1, vec![key("A"), key("B")]), 0);
        d.on_ops(
            &ops(
                1,
                2,
                vec![pb::DialogOp {
                    op: Some(Op::RemoveKey(pb::DialogText {
                        text: "A".to_owned(),
                        quest_id: 0,
                    })),
                }],
            ),
            0,
        );
        assert_eq!(d.key_words(), ["B"]);
        d.on_ops(
            &ops(
                1,
                3,
                vec![pb::DialogOp {
                    op: Some(Op::Exit(pb::DialogEmpty {})),
                }],
            ),
            0,
        );
        assert!(d.exited && !d.open);
        // begin starts afresh and keeps the counters
        d.begin(1);
        assert!(d.keys.is_empty() && !d.exited && d.open && d.seq == 0);
        assert_eq!(d.responses, 3);
    }
}

//! The quiz as the bot sees it (task tests-m7, WP-TEST-26; Plan/22 §15, WP-EVENT-19): `QuizState` (the quiz type and the step), `QuizMessage` (a text with the
//! state), `QuizQuestion` (the question text, the question number and - after the ruling of the quiz task - the answer seconds in `count`) and `QuizNotice`
//! (a defined text for everybody or the world). Every record carries the sequence number of the fight log.

use crate::bot::event::{Stamped, push_capped};
use flyff_proto::pb;

/// The phases the quiz service sends in `QuizState.state` (`QuizPhase::code()` of the server).
pub mod phase {
    /// No quiz (also the closing wait).
    pub const CLOSE: i32 = 0;
    /// Open: the entrance.
    pub const OPEN: i32 = 1;
    /// Closing wait.
    pub const CLOSE_WAIT: i32 = 2;
    /// The watch zone is open.
    pub const WATCHING_ZONE_OPEN: i32 = 3;
    /// A question is shown.
    pub const QUESTION: i32 = 4;
    /// The correct answer is shown.
    pub const CORRECT_ANSWER: i32 = 5;
    /// The wrong players drop out.
    pub const DROP_OUT: i32 = 6;
    /// The winner state of the legacy (never entered).
    pub const WINNER: i32 = 7;
}

/// One `QuizMessage`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Msg {
    /// The text.
    pub text: String,
    /// The state it belongs to.
    pub state: i32,
}

/// One `QuizQuestion`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// The quiz type (`TYPE_OX` 1, `TYPE_4C` 2).
    pub kind: i32,
    /// The text.
    pub text: String,
    /// The question number / answer seconds (`count`).
    pub count: i32,
}

/// One `QuizNotice`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// The defined text id.
    pub text_id: i32,
    /// For everybody.
    pub all: bool,
    /// The channel.
    pub channel: i32,
    /// The time argument.
    pub time: i32,
}

/// The bot's view of the quiz.
#[derive(Clone, Debug, Default)]
pub struct QuizMirror {
    /// Every `QuizState` `(type, state)`.
    pub states: Vec<Stamped<(i32, i32)>>,
    /// Every `QuizMessage`.
    pub messages: Vec<Stamped<Msg>>,
    /// Every `QuizQuestion`.
    pub questions: Vec<Stamped<Question>>,
    /// Every `QuizNotice`.
    pub notices: Vec<Stamped<Notice>>,
}

impl QuizMirror {
    /// `QuizState`.
    pub fn on_state(&mut self, m: &pb::QuizState, seq: u64, frame: u64) {
        push_capped(&mut self.states, seq, frame, (m.r#type, m.state));
    }

    /// `QuizMessage`.
    pub fn on_message(&mut self, m: &pb::QuizMessage, seq: u64, frame: u64) {
        push_capped(
            &mut self.messages,
            seq,
            frame,
            Msg {
                text: m.message.clone(),
                state: m.state,
            },
        );
    }

    /// `QuizQuestion`.
    pub fn on_question(&mut self, m: &pb::QuizQuestion, seq: u64, frame: u64) {
        push_capped(
            &mut self.questions,
            seq,
            frame,
            Question {
                kind: m.r#type,
                text: m.question.clone(),
                count: m.count,
            },
        );
    }

    /// `QuizNotice`.
    pub fn on_notice(&mut self, m: &pb::QuizNotice, seq: u64, frame: u64) {
        push_capped(
            &mut self.notices,
            seq,
            frame,
            Notice {
                text_id: m.text_id,
                all: m.all,
                channel: m.channel,
                time: m.time,
            },
        );
    }

    /// The last `(type, state)`.
    pub fn state(&self) -> Option<(i32, i32)> {
        self.states.last().map(|s| s.v)
    }

    /// The questions after `seq`.
    pub fn questions_since(&self, seq: u64) -> Vec<&Question> {
        self.questions
            .iter()
            .filter(|q| q.seq > seq)
            .map(|q| &q.v)
            .collect()
    }

    /// Whether a notice with the text id `id` came after `seq`.
    pub fn saw_notice_since(&self, id: i32, seq: u64) -> bool {
        self.notices
            .iter()
            .any(|n| n.seq > seq && n.v.text_id == id)
    }

    /// Whether a message containing `needle` came after `seq`.
    pub fn message_mentions(&self, seq: u64, needle: &str) -> bool {
        !needle.is_empty()
            && self
                .messages
                .iter()
                .any(|m| m.seq > seq && m.v.text.contains(needle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_questions_messages_and_notices_are_stamped() {
        let mut q = QuizMirror::default();
        q.on_state(
            &pb::QuizState {
                r#type: 2,
                state: 1,
            },
            1,
            1,
        );
        q.on_message(
            &pb::QuizMessage {
                message: "Question 1".into(),
                state: 1,
            },
            2,
            2,
        );
        q.on_question(
            &pb::QuizQuestion {
                r#type: 2,
                question: "2 + 2?".into(),
                count: 15,
            },
            3,
            3,
        );
        q.on_notice(
            &pb::QuizNotice {
                text_id: 5,
                all: true,
                channel: 0,
                time: 10,
            },
            4,
            4,
        );
        assert_eq!(q.state(), Some((2, 1)));
        assert_eq!(q.questions_since(2).len(), 1);
        assert_eq!(q.questions_since(3).len(), 0);
        assert!(q.saw_notice_since(5, 3) && !q.saw_notice_since(5, 4));
        assert!(q.message_mentions(0, "Question") && !q.message_mentions(2, "Question"));
        assert!(!q.message_mentions(0, ""));
        assert_eq!(q.questions[0].v.count, 15);
    }
}

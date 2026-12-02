//! The quiz requests (task tests-m7, WP-TEST-26; Plan/22 §15): the entrance at `MaFl_Ete` (menu 137) and the zone buttons inside the quiz world 211.

use super::event::EventReceipt;
use crate::bot::{Bot, BotError};
use flyff_proto::pb;

/// The answer zones and the exit of `QuizTeleport.zone`.
pub mod zone {
    /// The quiz zone.
    pub const QUIZ: i32 = 100;
    /// Answer 1 (O in an OX round).
    pub const ANSWER_1: i32 = 101;
    /// Answer 2 (X in an OX round).
    pub const ANSWER_2: i32 = 102;
    /// Answer 3 (4C only).
    pub const ANSWER_3: i32 = 103;
    /// Answer 4 (4C only).
    pub const ANSWER_4: i32 = 104;
    /// The watch zone.
    pub const WATCH: i32 = 105;
    /// The exit.
    pub const EXIT: i32 = 106;
}

impl Bot {
    /// `QuizEntrance` (menu 137 at Ete, which stands in Flaris only while a quiz runs): into the quiz zone while the quiz is open, else the watch zone.
    pub async fn quiz_enter(&mut self) -> Result<EventReceipt, BotError> {
        self.event_request("quiz_enter", pb::QuizEntrance {}).await
    }

    /// `QuizTeleport{zone}`: a zone button of the quiz world (VR-062: ignored outside world 211).
    pub async fn quiz_teleport(&mut self, zone: i32) -> Result<EventReceipt, BotError> {
        self.event_request("quiz_teleport", pb::QuizTeleport { zone })
            .await
    }
}

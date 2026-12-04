//! NPC actions (Plan/60 §11.4 `npc_open`, `dialog_key`, `dialog_answer`, `npc_close`; WP-TEST-19): the dialog of Plan/20 §7 as the
//! browser plays it. `npc_open` is the click on an NPC without a menu (`ScriptDlg` with an empty key = `#init`), `dialog_key` and
//! `dialog_answer` are the clicks on a key word or an answer button (`ScriptDlg` with the key the server offered), `npc_close` is
//! the window closing (local; nothing is sent). Every request waits for the ONE `DialogOps` it is answered with; the pause the
//! throttle of VR-061 needs (400 ms) is kept by the bot itself, the way the window's one second does.
//!
//! A request the server drops without an answer (a key it did not offer, the throttle, an NPC out of range) is not an error of the
//! transport: [`Bot::dialog_try`] returns `Ok(None)`, and the checked forms ([`Bot::npc_open`], [`Bot::dialog_key`]) turn it into a
//! timeout that names the key.

use crate::bot::actions::combat::dist;
use crate::bot::dialog::{Button, DialogLog};
use crate::bot::mirror::EntityKind;
use crate::bot::{Bot, BotError, BotErrorKind, WalkMode};
use flyff_proto::pb;
use flyff_sim::num::Vec3;

/// Frames between two dialog requests (the 400 ms of VR-061 plus a margin: 30 frames = 500 ms).
pub const DIALOG_PAUSE_FRAMES: u64 = 30;
/// Frames a request waits for its answer (3 s: a tick is 4 frames, the answer comes in the next one).
pub const DIALOG_WAIT_FRAMES: u64 = 180;

/// An NPC in view.
#[derive(Clone, Debug, PartialEq)]
pub struct NpcView {
    /// The object id.
    pub id: u32,
    /// The character key (`MaFl_Gergantes`).
    pub key: String,
    /// The `MoverProp` id of its model.
    pub prop: u32,
    /// Where it is now.
    pub pos: Vec3,
    /// Metres from the bot (horizontal).
    pub dist: f32,
}

/// What one answered request left on the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogReply {
    /// The NPC.
    pub npc: u32,
    /// `session_seq` of the response.
    pub seq: u32,
    /// The operations of the response as text, in order.
    pub ops: Vec<String>,
    /// The texts the response said.
    pub said: Vec<String>,
    /// The key words on the window after the response.
    pub keys: Vec<String>,
    /// The answer words on the window after the response.
    pub answers: Vec<String>,
    /// The response closed the dialog (`exit`).
    pub exited: bool,
}

impl DialogReply {
    /// `true` when the window offers the key word `word`.
    pub fn offers(&self, word: &str) -> bool {
        self.keys.iter().chain(&self.answers).any(|k| k == word)
    }
}

fn reply_of(d: &DialogLog) -> Option<DialogReply> {
    let r = d.history.last()?;
    Some(DialogReply {
        npc: r.npc,
        seq: r.seq,
        said: r.said.clone(),
        ops: r.ops.clone(),
        keys: d.keys.iter().map(|k| k.word.clone()).collect(),
        answers: d.answers.iter().map(|k| k.word.clone()).collect(),
        exited: d.exited,
    })
}

impl Bot {
    /// The NPCs in view (character key, position now), nearest first.
    pub fn npcs_in_view(&self) -> Vec<NpcView> {
        let me = self.pos().unwrap_or(Vec3::ZERO);
        let mut v: Vec<NpcView> = self
            .world
            .entities
            .values()
            .filter(|e| e.kind == EntityKind::Npc)
            .map(|e| {
                let pos = self.world.pos_of(e.id).unwrap_or(e.spawn_pos);
                NpcView {
                    id: e.id,
                    key: e.name.clone(),
                    prop: e.prop,
                    pos,
                    dist: dist(me, pos),
                }
            })
            .collect();
        v.sort_by(|a, b| a.dist.total_cmp(&b.dist).then(a.id.cmp(&b.id)));
        v
    }

    /// Where the character `key` stands in the bot's world (`QuestHelperReqNpcPos`, the quest window's helper). `None`: in another
    /// world, never placed, or no answer within 2 s (the server sends nothing for a key that is no character).
    pub async fn locate_npc(&mut self, key: &str) -> Result<Option<Vec3>, BotError> {
        self.step("locate_npc");
        let seen = self.npc_pos.0;
        let from_seq = self.fight.seq();
        self.send(pb::QuestHelperReqNpcPos {
            character_key: key.to_owned(),
        });
        let until = self.frame() + 120;
        while self.npc_pos.0 == seen && self.frame() < until {
            // the refusal is a text (`TID_GAME_QUESTINFO_FAIL`): no position message comes
            if self.fight.texts.iter().any(|(s, t)| {
                *s > from_seq && *t == flyff_common::defs::text::TID_GAME_QUESTINFO_FAIL as i32
            }) {
                break;
            }
            self.advance().await?;
        }
        Ok(if self.npc_pos.0 == seen {
            None
        } else {
            self.npc_pos.1
        })
    }

    /// The NPC with the character key `key` (case-insensitive) in view.
    pub fn find_npc(&self, key: &str) -> Option<NpcView> {
        self.npcs_in_view()
            .into_iter()
            .find(|n| n.key.eq_ignore_ascii_case(key))
    }

    /// Walks up to `npc` (a straight walk by the keys, then a click walk when that stalls) until it is within `within` metres.
    pub async fn walk_to_npc(&mut self, npc: &NpcView, within: f32) -> Result<(), BotError> {
        self.step("walk_to_npc");
        self.catch_up().await?;
        let now = self.world.pos_of(npc.id).unwrap_or(npc.pos);
        let y = self.pos().map_or(now.y, |p| p.y);
        let to = Vec3::new(now.x, y, now.z);
        if self.pos().is_some_and(|p| dist(p, to) <= within) {
            return Ok(());
        }
        match self.walk_to(to, WalkMode::Keys, within.max(1.0)).await {
            Ok(_) => Ok(()),
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => self
                .walk_to(to, WalkMode::Click, within.max(1.0))
                .await
                .map(|_| ()),
            Err(e) => Err(e),
        }
    }

    /// Runs frames until the throttle pause since the last `ScriptDlg` has passed.
    async fn dialog_pause(&mut self) -> Result<(), BotError> {
        if let Some(last) = self.last_dialog_send {
            let due = last + DIALOG_PAUSE_FRAMES;
            if self.frame() < due {
                let n = due - self.frame();
                self.run_frames(n).await?;
            }
        }
        Ok(())
    }

    /// Sends a `ScriptDlg` as it is (any key, any parameters) and waits for the response. `Ok(None)` when none came within
    /// [`DIALOG_WAIT_FRAMES`]: the server dropped the request (VR-060 key not offered, VR-061 throttle, VR-012 range, no script).
    /// The window is not touched except for the answers being cleared (and `begin` for an empty key).
    pub async fn dialog_try(
        &mut self,
        npc: u32,
        key: &str,
        param: i32,
        quest_id: i32,
    ) -> Result<Option<DialogReply>, BotError> {
        // a bot that was not pumped while another bot of a script acted is behind the wall clock: its frame budget would be used up by the
        // catch-up before the server's answer can arrive (tests/NOTES "Found by these scenarios" 1)
        self.catch_up().await?;
        self.dialog_pause().await?;
        if key.is_empty() {
            self.dialog.begin(npc);
        } else {
            self.dialog.on_request();
        }
        let received = self.dialog.received;
        let responses = self.dialog.responses;
        self.send(pb::ScriptDlg {
            npc_obj_id: npc,
            key: key.to_owned(),
            param,
            quest_id,
        });
        self.last_dialog_send = Some(self.frame());
        let until = self.frame() + DIALOG_WAIT_FRAMES;
        while self.dialog.received == received && self.frame() < until {
            self.advance().await?;
        }
        // nothing came, or the window dropped what came (another NPC, an old sequence number)
        if self.dialog.responses == responses {
            return Ok(None);
        }
        Ok(reply_of(&self.dialog))
    }

    /// `npc_open`: the click on `npc` without a menu: `ScriptDlg` with an empty key. The response (`#init`) lists the key words.
    pub async fn npc_open(&mut self, npc: u32) -> Result<DialogReply, BotError> {
        self.step("npc_open");
        match self.dialog_try(npc, "", 0, 0).await? {
            Some(r) => Ok(r),
            None => Err(self.error(BotErrorKind::Timeout(format!(
                "the NPC {npc} did not answer the dialog request"
            )))),
        }
    }

    /// `dialog_key`: the click on the key button with the word (or key) `word`, which must be on the window. The response is the
    /// next page.
    pub async fn dialog_key(&mut self, word: &str) -> Result<DialogReply, BotError> {
        self.step("dialog_key");
        let Some(b) = self
            .dialog
            .keys
            .iter()
            .find(|b| b.word == word || b.key == word)
        else {
            return Err(self.error(BotErrorKind::Protocol(format!(
                "the dialog offers no key {word:?} (keys: {:?})",
                self.dialog.key_words()
            ))));
        };
        self.click_button(b.clone()).await
    }

    /// `dialog_answer`: the click on the answer button with the word (or key) `word`, which must be on the window.
    pub async fn dialog_answer(&mut self, word: &str) -> Result<DialogReply, BotError> {
        self.step("dialog_answer");
        let Some(b) = self
            .dialog
            .answers
            .iter()
            .find(|b| b.word == word || b.key == word)
        else {
            return Err(self.error(BotErrorKind::Protocol(format!(
                "the dialog offers no answer {word:?} (answers: {:?})",
                self.dialog
                    .answers
                    .iter()
                    .map(|a| &a.word)
                    .collect::<Vec<_>>()
            ))));
        };
        self.click_button(b.clone()).await
    }

    async fn click_button(&mut self, b: Button) -> Result<DialogReply, BotError> {
        let npc = self.dialog.npc;
        let param = i32::try_from(b.param).unwrap_or(i32::MAX);
        let quest = i32::try_from(b.quest_id).unwrap_or(i32::MAX);
        match self.dialog_try(npc, &b.key, param, quest).await? {
            Some(r) => Ok(r),
            None => Err(self.error(BotErrorKind::Timeout(format!(
                "the NPC {npc} did not answer the key {:?}",
                b.key
            )))),
        }
    }

    /// `npc_close`: the window closes (Esc). Nothing is sent: the server's session stays until the next `#init`.
    pub fn npc_close(&mut self) {
        self.dialog.close();
    }
}

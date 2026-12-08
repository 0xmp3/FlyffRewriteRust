//! What the bot heard (Plan/21 §10, Plan/60 §11.6 S-CHAT-01 and S-SOCIAL-05; WP-SOCIAL-24): the chat lines of the server in order
//! (`Say`, `Shout`, `Whisper`, `ReturnSay`, `PartyChat`, `GuildChat`, `ChatNtf`, `SystemNotice`), the defined texts WITH their arguments
//! (`DefinedText{tid, args}`; the fight log keeps only the ids) and the privacy answers (`BlockNtf`, `ChatSettingsNtf`). Every record carries
//! the global sequence number of the fight log, so "A's whisper came before the echo" is one statement across mirrors.

use flyff_proto::pb;

/// Whispers put in from outside the connection (the playerbot host's `/bot` desk): read with the inbound messages, as if
/// the server had sent them ([`crate::bot::Bot::set_inbox`]).
pub type Inbox = std::sync::Arc<std::sync::Mutex<Vec<pb::Whisper>>>;

/// Records kept per list.
const CAP: usize = 4_000;

/// The channel of a heard line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    /// `Say` (also the offline answer of a whisper: `search`).
    Say,
    /// `Shout`.
    Shout,
    /// `Whisper`.
    Whisper,
    /// `ReturnSay`.
    ReturnSay,
    /// `PartyChat`.
    Party,
    /// `GuildChat`.
    Guild,
    /// `ChatNtf` (a server line).
    Ntf,
    /// `SystemNotice`.
    Notice,
}

/// One heard line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// Global sequence number.
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// The channel.
    pub channel: Channel,
    /// The speaker's name (empty for a server line).
    pub from: String,
    /// The addressee's name (whispers).
    pub to: String,
    /// The text.
    pub text: String,
    /// The wire object id of the message (the speaker's mover for shouts and party/guild lines).
    pub obj: u32,
    /// `Say.search` / `ReturnSay.flag` / the shout colour.
    pub flag: i64,
    /// The speaker's character id (`Whisper` / `Say`; 0 for the other channels).
    pub id_from: u32,
}

/// One `DefinedText`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defined {
    /// Global sequence number.
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// The text id.
    pub tid: i32,
    /// The arguments.
    pub args: Vec<String>,
}

/// The privacy settings of the last `ChatSettingsNtf`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Trade requests.
    pub trade: bool,
    /// Whispers.
    pub whisper: bool,
    /// Party invitations.
    pub party: bool,
    /// Shouts.
    pub shout: bool,
    /// Friend requests.
    pub messenger: bool,
    /// Friend login notices.
    pub messenger_join: bool,
    /// The ignore list, in stored order.
    pub ignored: Vec<String>,
}

/// The bot's chat log.
#[derive(Clone, Debug, Default)]
pub struct ChatLog {
    /// Every line heard, in order.
    pub lines: Vec<Line>,
    /// Every defined text with its arguments.
    pub defined: Vec<Defined>,
    /// `(seq, frame, gu, name)` of every `BlockNtf`.
    pub blocks: Vec<(u64, u64, u32, String)>,
    /// Every `ChatSettingsNtf`: `(seq, settings)`.
    pub settings: Vec<(u64, Settings)>,
}

fn push_capped<T>(v: &mut Vec<T>, x: T) {
    if v.len() >= CAP {
        v.drain(..CAP / 10);
    }
    v.push(x);
}

impl ChatLog {
    fn line(&mut self, l: Line) {
        push_capped(&mut self.lines, l);
    }

    /// `Say`.
    pub fn on_say(&mut self, obj: u32, m: &pb::Say, seq: u64, frame: u64) {
        self.line(Line {
            seq,
            frame,
            channel: Channel::Say,
            from: m.from.clone(),
            to: m.to.clone(),
            text: m.text.clone(),
            obj,
            flag: i64::from(m.search),
            id_from: m.id_from,
        });
    }

    /// `Shout`.
    pub fn on_shout(&mut self, obj: u32, m: &pb::Shout, seq: u64, frame: u64) {
        self.line(Line {
            seq,
            frame,
            channel: Channel::Shout,
            from: m.name.clone(),
            to: String::new(),
            text: m.text.clone(),
            obj: if m.obj_id != 0 { m.obj_id } else { obj },
            flag: i64::from(m.color),
            id_from: 0,
        });
    }

    /// `Whisper`.
    pub fn on_whisper(&mut self, obj: u32, m: &pb::Whisper, seq: u64, frame: u64) {
        self.line(Line {
            seq,
            frame,
            channel: Channel::Whisper,
            from: m.from.clone(),
            to: m.to.clone(),
            text: m.text.clone(),
            obj,
            flag: i64::from(m.search),
            id_from: m.id_from,
        });
    }

    /// `ReturnSay`.
    pub fn on_return_say(&mut self, obj: u32, m: &pb::ReturnSay, seq: u64, frame: u64) {
        self.line(Line {
            seq,
            frame,
            channel: Channel::ReturnSay,
            from: String::new(),
            to: String::new(),
            text: m.text.clone(),
            obj,
            flag: i64::from(m.flag),
            id_from: 0,
        });
    }

    /// `PartyChat`.
    pub fn on_party(&mut self, obj: u32, m: &pb::PartyChat, seq: u64, frame: u64) {
        self.line(Line {
            seq,
            frame,
            channel: Channel::Party,
            from: m.name.clone(),
            to: String::new(),
            text: m.text.clone(),
            obj: if m.obj_id != 0 { m.obj_id } else { obj },
            flag: 0,
            id_from: 0,
        });
    }

    /// `GuildChat`.
    pub fn on_guild(&mut self, obj: u32, m: &pb::GuildChat, seq: u64, frame: u64) {
        self.line(Line {
            seq,
            frame,
            channel: Channel::Guild,
            from: m.name.clone(),
            to: String::new(),
            text: m.text.clone(),
            obj: if m.obj_id != 0 { m.obj_id } else { obj },
            flag: 0,
            id_from: 0,
        });
    }

    /// `ChatNtf`.
    pub fn on_ntf(&mut self, obj: u32, m: &pb::ChatNtf, seq: u64, frame: u64) {
        self.line(Line {
            seq,
            frame,
            channel: Channel::Ntf,
            from: String::new(),
            to: String::new(),
            text: m.text.clone(),
            obj,
            flag: 0,
            id_from: 0,
        });
    }

    /// `SystemNotice`.
    pub fn on_notice(&mut self, m: &pb::SystemNotice, seq: u64, frame: u64) {
        self.line(Line {
            seq,
            frame,
            channel: Channel::Notice,
            from: String::new(),
            to: String::new(),
            text: m.text.clone(),
            obj: 0,
            flag: 0,
            id_from: 0,
        });
    }

    /// `DefinedText`.
    pub fn on_defined(&mut self, m: &pb::DefinedText, seq: u64, frame: u64) {
        push_capped(
            &mut self.defined,
            Defined {
                seq,
                frame,
                tid: m.tid,
                args: m.args.clone(),
            },
        );
    }

    /// `BlockNtf`.
    pub fn on_block(&mut self, m: &pb::BlockNtf, seq: u64, frame: u64) {
        push_capped(&mut self.blocks, (seq, frame, m.gu, m.name.clone()));
    }

    /// `ChatSettingsNtf`.
    pub fn on_settings(&mut self, m: &pb::ChatSettingsNtf, seq: u64) {
        push_capped(
            &mut self.settings,
            (
                seq,
                Settings {
                    trade: m.trade,
                    whisper: m.whisper,
                    party: m.party,
                    shout: m.shout,
                    messenger: m.messenger,
                    messenger_join: m.messenger_join,
                    ignored: m.ignored.clone(),
                },
            ),
        );
    }

    /// The lines of `channel` after `seq`.
    pub fn since(&self, channel: Channel, seq: u64) -> Vec<&Line> {
        self.lines
            .iter()
            .filter(|l| l.seq > seq && l.channel == channel)
            .collect()
    }

    /// Whether a line of `channel` after `seq` has exactly `text`.
    pub fn heard(&self, channel: Channel, seq: u64, text: &str) -> bool {
        self.lines
            .iter()
            .any(|l| l.seq > seq && l.channel == channel && l.text == text)
    }

    /// The defined texts after `seq` with the id `tid`.
    pub fn defined_since(&self, tid: i32, seq: u64) -> Vec<&Defined> {
        self.defined
            .iter()
            .filter(|d| d.seq > seq && d.tid == tid)
            .collect()
    }

    /// The settings of the last `ChatSettingsNtf`.
    pub fn current_settings(&self) -> Option<&Settings> {
        self.settings.last().map(|(_, s)| s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_keep_their_channel_order_and_text() {
        let mut c = ChatLog::default();
        c.on_say(
            5,
            &pb::Say {
                from: "Ann".into(),
                to: String::new(),
                text: "hello".into(),
                id_from: 1,
                id_to: 0,
                search: 0,
            },
            1,
            1,
        );
        c.on_shout(
            6,
            &pb::Shout {
                obj_id: 6,
                name: "Bob".into(),
                text: "HEY".into(),
                color: 0xFFFF99CC,
            },
            2,
            2,
        );
        c.on_whisper(
            0,
            &pb::Whisper {
                from: "Ann".into(),
                to: "Bob".into(),
                text: "psst".into(),
                id_from: 1,
                id_to: 2,
                search: 0,
            },
            3,
            3,
        );
        c.on_party(
            5,
            &pb::PartyChat {
                obj_id: 5,
                name: "Ann".into(),
                text: "pt".into(),
            },
            4,
            4,
        );
        c.on_guild(
            5,
            &pb::GuildChat {
                obj_id: 5,
                name: "Ann".into(),
                text: "gd".into(),
            },
            5,
            5,
        );
        let ch: Vec<Channel> = c.lines.iter().map(|l| l.channel).collect();
        assert_eq!(
            ch,
            vec![
                Channel::Say,
                Channel::Shout,
                Channel::Whisper,
                Channel::Party,
                Channel::Guild
            ]
        );
        assert!(c.heard(Channel::Whisper, 0, "psst"));
        assert!(!c.heard(Channel::Whisper, 3, "psst"), "after seq 3 nothing");
        assert_eq!(c.since(Channel::Guild, 0).len(), 1);
        assert_eq!(c.lines[1].flag, 0xFFFF99CC);
    }

    #[test]
    fn defined_texts_keep_their_arguments_and_settings_their_list() {
        let mut c = ChatLog::default();
        c.on_defined(
            &pb::DefinedText {
                tid: 625,
                args: vec!["Bob".into()],
                display: 0,
            },
            1,
            1,
        );
        assert_eq!(c.defined_since(625, 0)[0].args, vec!["Bob".to_owned()]);
        assert!(c.defined_since(625, 1).is_empty());
        c.on_settings(
            &pb::ChatSettingsNtf {
                trade: true,
                whisper: false,
                party: true,
                shout: true,
                messenger: true,
                messenger_join: true,
                ignored: vec!["Cy".into()],
            },
            2,
        );
        let s = c.current_settings().unwrap();
        assert!(!s.whisper && s.ignored == vec!["Cy".to_owned()]);
        c.on_block(
            &pb::BlockNtf {
                gu: 1,
                name: "Bob".into(),
            },
            3,
            3,
        );
        assert_eq!(c.blocks.len(), 1);
    }
}

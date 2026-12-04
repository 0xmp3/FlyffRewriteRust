//! The bot's mailbox (Plan/19 §11, `proto/flyff/v1/mail.proto`; WP-TEST-19 "`ItemMirror` for mail"): the letters of the last `QueryMailBoxNtf`
//! and what happened to them since, as the browser's `mailStore` keeps them (`web/src/features/mail/state.ts`).
//!
//! | message | effect |
//! |---|---|
//! | `QueryMailBoxNtf{mails}` | the box is replaced |
//! | `PostMail{mail}` | one letter is added (defined, not pushed by the server: Plan/19 §11.2) |
//! | `RemoveMail{mail_id, kind}` | kind 0: the letter is deleted; 1: its item was taken (the letter stays, without the item); 2: its penya were taken; 3: it is read |

use flyff_proto::pb;

/// `RemoveMail.kind`: delete the letter.
pub const KIND_DELETE: i32 = 0;
/// `RemoveMail.kind`: the attached item was taken.
pub const KIND_TAKE_ITEM: i32 = 1;
/// `RemoveMail.kind`: the attached penya were taken.
pub const KIND_TAKE_GOLD: i32 = 2;
/// `RemoveMail.kind`: the letter is read.
pub const KIND_READ: i32 = 3;

/// One letter.
#[derive(Clone, Debug, PartialEq)]
pub struct MailEntry {
    /// The mail id.
    pub id: u32,
    /// The sender's player id (0: the system).
    pub sender: u32,
    /// The attached item.
    pub item: Option<pb::ItemElem>,
    /// The attached penya.
    pub gold: u32,
    /// Unix seconds.
    pub created_at: i64,
    /// Read.
    pub read: bool,
    /// The title.
    pub title: String,
    /// The text.
    pub text: String,
}

impl MailEntry {
    fn from_wire(m: &pb::Mail) -> MailEntry {
        MailEntry {
            id: m.mail_id,
            sender: m.id_sender,
            item: m.item.clone(),
            gold: m.gold,
            created_at: m.created_at,
            read: m.read,
            title: m.title.clone(),
            text: m.text.clone(),
        }
    }
}

/// One `RemoveMail`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// Global sequence number.
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// The mail.
    pub mail_id: u32,
    /// `KIND_*`.
    pub kind: i32,
}

/// The mailbox of one bot.
#[derive(Clone, Debug, Default)]
pub struct MailMirror {
    /// The letters in the order of the box.
    pub letters: Vec<MailEntry>,
    /// The mailbox owner of the last `QueryMailBoxNtf` (player id).
    pub receiver: u32,
    /// `QueryMailBoxNtf` messages received.
    pub loaded: u64,
    /// `PostMail` messages received.
    pub posts: u64,
    /// Every `RemoveMail`, oldest first.
    pub changes: Vec<Change>,
    /// `RemoveMail` messages that named a letter the box does not hold.
    pub misses: u64,
}

impl MailMirror {
    /// `QueryMailBoxNtf`: the whole box.
    pub fn on_box(&mut self, m: &pb::QueryMailBoxNtf) {
        self.loaded += 1;
        self.receiver = m.id_receiver;
        self.letters = m.mails.iter().map(MailEntry::from_wire).collect();
    }

    /// `PostMail`: one letter more (replacing a letter of the same id).
    pub fn on_post(&mut self, m: &pb::PostMail) {
        self.posts += 1;
        let Some(mail) = m.mail.as_ref() else {
            return;
        };
        let e = MailEntry::from_wire(mail);
        match self.letters.iter_mut().find(|l| l.id == e.id) {
            Some(l) => *l = e,
            None => self.letters.push(e),
        }
    }

    /// `RemoveMail`.
    pub fn on_remove(&mut self, m: &pb::RemoveMail, seq: u64, frame: u64) {
        self.changes.push(Change {
            seq,
            frame,
            mail_id: m.mail_id,
            kind: m.kind,
        });
        let Some(i) = self.letters.iter().position(|l| l.id == m.mail_id) else {
            self.misses += 1;
            return;
        };
        match m.kind {
            KIND_DELETE => {
                self.letters.remove(i);
            }
            KIND_TAKE_ITEM => self.letters[i].item = None,
            KIND_TAKE_GOLD => self.letters[i].gold = 0,
            KIND_READ => self.letters[i].read = true,
            _ => self.misses += 1,
        }
    }

    /// The letter with this id.
    pub fn letter(&self, id: u32) -> Option<&MailEntry> {
        self.letters.iter().find(|l| l.id == id)
    }

    /// The newest letter (highest id) whose title is `title`.
    pub fn with_title(&self, title: &str) -> Option<&MailEntry> {
        self.letters
            .iter()
            .filter(|l| l.title == title)
            .max_by_key(|l| l.id)
    }

    /// Letters not read yet.
    pub fn unread(&self) -> usize {
        self.letters.iter().filter(|l| !l.read).count()
    }

    /// The penya attached to the letters of the box.
    pub fn attached_gold(&self) -> i64 {
        self.letters.iter().map(|l| i64::from(l.gold)).sum()
    }

    /// The count of `item_id` attached to the letters of the box.
    pub fn attached_count(&self, item_id: u32) -> i64 {
        self.letters
            .iter()
            .filter_map(|l| l.item.as_ref())
            .filter(|i| i.item_id == item_id)
            .map(|i| i64::from(i.num))
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(id: u32, title: &str, item: Option<(u32, i32)>, gold: u32) -> pb::Mail {
        pb::Mail {
            mail_id: id,
            id_sender: 7,
            item: item.map(|(item_id, num)| pb::ItemElem {
                item_id,
                num,
                ..Default::default()
            }),
            gold,
            created_at: 1_700_000_000,
            read: false,
            title: title.to_owned(),
            text: "text".to_owned(),
        }
    }

    fn loaded() -> MailMirror {
        let mut m = MailMirror::default();
        m.on_box(&pb::QueryMailBoxNtf {
            id_receiver: 3,
            mails: vec![
                mail(1, "old", None, 0),
                mail(2, "gift", Some((2800, 5)), 300),
            ],
        });
        m
    }

    #[test]
    fn the_box_is_replaced_by_every_query_and_found_by_title_and_id() {
        let mut m = loaded();
        assert_eq!((m.loaded, m.receiver, m.letters.len()), (1, 3, 2));
        assert_eq!(m.with_title("gift").map(|l| l.id), Some(2));
        assert_eq!(m.attached_gold(), 300);
        assert_eq!(m.attached_count(2800), 5);
        assert_eq!(m.unread(), 2);
        m.on_box(&pb::QueryMailBoxNtf {
            id_receiver: 3,
            mails: vec![mail(9, "new", None, 0)],
        });
        assert_eq!(m.loaded, 2);
        assert!(m.letter(2).is_none() && m.letter(9).is_some());
    }

    #[test]
    fn taking_the_item_and_the_penya_empties_the_letter_but_keeps_it() {
        let mut m = loaded();
        m.on_remove(
            &pb::RemoveMail {
                mail_id: 2,
                kind: KIND_TAKE_ITEM,
            },
            5,
            50,
        );
        assert!(
            m.letter(2)
                .is_some_and(|l| l.item.is_none() && l.gold == 300)
        );
        m.on_remove(
            &pb::RemoveMail {
                mail_id: 2,
                kind: KIND_TAKE_GOLD,
            },
            6,
            60,
        );
        assert!(m.letter(2).is_some_and(|l| l.item.is_none() && l.gold == 0));
        m.on_remove(
            &pb::RemoveMail {
                mail_id: 2,
                kind: KIND_READ,
            },
            7,
            70,
        );
        assert_eq!(m.unread(), 1);
        m.on_remove(
            &pb::RemoveMail {
                mail_id: 2,
                kind: KIND_DELETE,
            },
            8,
            80,
        );
        assert!(m.letter(2).is_none());
        assert_eq!(m.changes.len(), 4);
        assert_eq!(m.misses, 0);
    }

    #[test]
    fn a_removal_of_a_letter_the_box_does_not_hold_is_a_miss_but_still_recorded() {
        let mut m = loaded();
        m.on_remove(
            &pb::RemoveMail {
                mail_id: 99,
                kind: KIND_DELETE,
            },
            5,
            50,
        );
        assert_eq!((m.misses, m.changes.len()), (1, 1));
        m.on_remove(
            &pb::RemoveMail {
                mail_id: 1,
                kind: 42,
            },
            6,
            60,
        );
        assert_eq!(m.misses, 2, "an unknown kind");
    }

    #[test]
    fn a_pushed_letter_is_added_once() {
        let mut m = loaded();
        let p = pb::PostMail {
            mail: Some(mail(3, "push", None, 10)),
        };
        m.on_post(&p);
        m.on_post(&p);
        assert_eq!((m.posts, m.letters.len()), (2, 3));
    }
}

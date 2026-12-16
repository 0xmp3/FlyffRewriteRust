//! The diff of a verb: the server's own state before and after (upstream's `InspectCharacter` and `Containers`
//! queries), plus the messages and texts the actor received in between.

use crate::actor::Event;
use flyff_game::admin::watch::{CharacterDetail, ContainerSnapshot};
use flyff_proto::pb::server_msg::Msg;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The authoritative state at one tick.
#[derive(Clone, Debug)]
pub struct Snapshot {
    /// The character (level, job, stats, HP, quests, position).
    pub detail: CharacterDetail,
    /// The inventory (items and gold).
    pub inventory: ContainerSnapshot,
    /// The worn equipment (so wearing or taking off an item is no item gain or loss).
    pub equipment: ContainerSnapshot,
}

impl Snapshot {
    /// A snapshot.
    pub fn new(
        detail: CharacterDetail,
        inventory: ContainerSnapshot,
        equipment: ContainerSnapshot,
    ) -> Self {
        Self {
            detail,
            inventory,
            equipment,
        }
    }

    /// The named values a diff compares.
    pub fn values(&self) -> Vec<(&'static str, i64)> {
        let d = &self.detail;
        vec![
            ("level", d.level.into()),
            ("job", d.job.into()),
            ("exp_permille", d.exp_permille.into()),
            ("hp", d.hp.into()),
            ("hp_max", d.hp_max.into()),
            ("mp", d.mp.into()),
            ("fp", d.fp.into()),
            ("str", d.str.into()),
            ("sta", d.sta.into()),
            ("dex", d.dex.into()),
            ("int", d.int.into()),
            ("stat_points", d.stat_points.into()),
            ("skill_points", d.skill_points.into()),
            ("world", d.world.into()),
            ("party", d.party_id.into()),
            (
                "gold",
                i64::try_from(self.inventory.gold).unwrap_or(i64::MAX),
            ),
        ]
    }

    /// Item id -> count carried, bag and worn together.
    pub fn items(&self) -> BTreeMap<u32, i64> {
        let mut m = BTreeMap::new();
        for i in self.inventory.items.iter().chain(&self.equipment.items) {
            *m.entry(i.item_id).or_insert(0) += i64::from(i.num.max(1));
        }
        m
    }

    /// Quest id -> state.
    pub fn quests(&self) -> BTreeMap<u32, u32> {
        self.detail
            .quests
            .iter()
            .map(|q| (q.quest, q.state))
            .collect()
    }

    /// The state of quest `q`, if the character has it.
    pub fn quest(&self, q: u32) -> Option<u32> {
        self.quests().get(&q).copied()
    }

    /// What changed from `self` to `after`; `events` are the messages received in between, `me` the actor's
    /// object id.
    pub fn diff(&self, after: &Snapshot, events: &[Event], me: u32) -> Diff {
        let values = self
            .values()
            .into_iter()
            .zip(after.values())
            .filter(|((_, a), (_, b))| a != b)
            .map(|((k, a), (_, b))| (k, a, b))
            .collect();
        let (bi, ai) = (self.items(), after.items());
        let mut items = BTreeMap::new();
        for id in bi.keys().chain(ai.keys()) {
            let d = ai.get(id).copied().unwrap_or(0) - bi.get(id).copied().unwrap_or(0);
            if d != 0 {
                items.insert(*id, d);
            }
        }
        let (bq, aq) = (self.quests(), after.quests());
        let mut quests = Vec::new();
        for q in bq.keys().chain(aq.keys()) {
            let (x, y) = (bq.get(q).copied(), aq.get(q).copied());
            if x != y && !quests.iter().any(|(id, _, _)| id == q) {
                quests.push((*q, x, y));
            }
        }
        let (b, a) = (&self.detail, &after.detail);
        let moved = (b.x - a.x).abs() > 0.01 || (b.z - a.z).abs() > 0.01;
        let mut messages = BTreeMap::new();
        let mut texts = Vec::new();
        for e in events {
            *messages.entry(e.name()).or_insert(0) += 1;
            match &e.msg {
                Msg::DefinedText(t) => texts.push(format!("tid {} {:?}", t.tid, t.args)),
                Msg::Text(t) => texts.push(t.text.clone()),
                Msg::Damage(d) if e.obj_id == me => {
                    texts.push(format!("took {} from #{}", d.damage, d.attacker));
                }
                _ => {}
            }
        }
        Diff {
            values,
            items,
            quests,
            moved: moved.then_some(((b.x, b.z), (a.x, a.z))),
            messages,
            texts,
        }
    }
}

/// What a verb changed.
#[derive(Clone, Debug, Default)]
pub struct Diff {
    /// `(name, before, after)` for every value that changed.
    pub values: Vec<(&'static str, i64, i64)>,
    /// Item id -> count gained (negative: lost).
    pub items: BTreeMap<u32, i64>,
    /// `(quest, before, after)` states (`None`: not held).
    pub quests: Vec<(u32, Option<u32>, Option<u32>)>,
    /// `((x, z) before, (x, z) after)` when the character moved.
    pub moved: Option<((f32, f32), (f32, f32))>,
    /// Message name -> count received.
    pub messages: BTreeMap<String, u32>,
    /// Texts shown to the player (system texts by id, free texts, damage taken).
    pub texts: Vec<String>,
}

impl Diff {
    /// The change of value `name`, if it changed.
    pub fn value(&self, name: &str) -> Option<(i64, i64)> {
        self.values
            .iter()
            .find(|(k, _, _)| *k == name)
            .map(|(_, a, b)| (*a, *b))
    }

    /// As JSON.
    pub fn to_json(&self) -> Value {
        json!({
            "values": self.values.iter().map(|(k, a, b)| json!([k, a, b])).collect::<Vec<_>>(),
            "items": self.items.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
            "quests": self.quests.iter().map(|(q, a, b)| json!([q, a, b])).collect::<Vec<_>>(),
            "moved": self.moved.map(|((a, b), (c, d))| json!([[a, b], [c, d]])),
            "messages": self.messages,
            "texts": self.texts,
        })
    }
}

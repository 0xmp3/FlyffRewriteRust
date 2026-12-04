//! Loot (Plan/60 §11.4 `pick_up_nearby`; WP-TEST-13): walking onto ground items. A pick-up is the movement arrival at the
//! ground item (Plan/19 §6.7): the bot stands next to it and sends `SetDestObjReq{item, range}`; the server runs the
//! loot rights and `do_loot`, answers with `CreateItem` (or `SetPointParam{DST_GOLD}` for penya) and the `DelObj` of the
//! item.

use super::combat::dist;
use crate::bot::mirror::EntityKind;
use crate::bot::{Bot, BotError, BotErrorKind, WalkMode};
use flyff_common::defs::text::{TID_GAME_LACKSPACE, TID_GAME_PRIORITYITEMPER};
use flyff_sim::num::Vec3;
use std::time::Duration;

/// `II_GOLD_SEED1` .. the penya item (`propItem` id 15).
const PENYA_ITEM: u32 = 15;

/// One ground item the bot went for.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    /// The ground object.
    pub obj: u32,
    /// The item.
    pub item_id: u32,
    /// The stack count on the ground.
    pub num: i32,
    /// The penya amount of a gold seed (0 for other items).
    pub gold: i32,
    /// Where it lay.
    pub pos: Vec3,
    /// It is gone and the bot's inventory or gold changed: the bot has it.
    pub picked: bool,
    /// The `DelObj` arrived but nothing came into the bag (expired, or somebody else's).
    pub vanished_only: bool,
}

/// What [`Bot::pick_up_nearby`] did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LootReport {
    /// One entry per item the bot tried.
    pub picks: Vec<Pick>,
    /// Penya gained.
    pub gold_gained: i64,
    /// `CreateItem` messages that arrived.
    pub creates: u64,
}

impl LootReport {
    /// Items picked up.
    pub fn picked(&self) -> usize {
        self.picks.iter().filter(|p| p.picked).count()
    }
}

impl Bot {
    /// The ground items in view within `radius` metres of the bot, nearest first: `(object, position)`.
    pub fn ground_items_within(&self, radius: f32) -> Vec<(u32, Vec3)> {
        let me = self.pos().unwrap_or(Vec3::ZERO);
        let mut v: Vec<(u32, Vec3, f32)> = self
            .world
            .entities
            .values()
            .filter(|e| e.kind == EntityKind::Item)
            .map(|e| (e.id, e.spawn_pos))
            .map(|(id, p)| (id, p, dist(me, p)))
            .filter(|x| x.2 <= radius)
            .collect();
        v.sort_by(|a, b| a.2.total_cmp(&b.2));
        v.into_iter().map(|x| (x.0, x.1)).collect()
    }

    /// Walks to every ground item within `radius` (at most `max_items`, nearest first) and picks it up. A walk that does
    /// not arrive is not an error (the report says the item was not picked).
    pub async fn pick_up_nearby(
        &mut self,
        radius: f32,
        max_items: usize,
    ) -> Result<LootReport, BotError> {
        self.step("pick_up_nearby");
        let items: Vec<_> = self
            .ground_items_within(radius)
            .into_iter()
            .take(max_items)
            .collect();
        self.pick_up(&items).await
    }

    /// Walks to each of `items` (`(object, position)`, as [`Bot::ground_items_within`] lists them) in order and picks it up.
    pub async fn pick_up(&mut self, items: &[(u32, Vec3)]) -> Result<LootReport, BotError> {
        self.step("pick_up");
        let mut report = LootReport::default();
        let creates0 = self.items.stats.creates;
        let gold0 = self.items.gold();
        for &(obj, pos) in items {
            // gone while the bot walked to the previous one
            if !self.world.entities.contains_key(&obj) {
                continue;
            }
            let (item_id, num, gold) = self
                .fight
                .items_spawned
                .iter()
                .rev()
                .find(|i| i.2 == obj)
                .map_or((0, 0, 0), |i| (i.4, i.5, i.6));
            let creates_before = self.items.stats.creates;
            let gold_before = self.items.gold();
            match self.walk_to(pos, WalkMode::Click, 0.8).await {
                Ok(_) => {}
                Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
                Err(e) => return Err(e),
            }
            let from_seq = self.fight.seq();
            self.request_dest_obj(obj, 0.3);
            // the pick-up follows the arrival within a few frames; a drop that is not ours (another's loot rights) or a full bag is
            // said at once: no waiting for those (4 s a drop, the bots stood beside other players' drops, 2026-12-05)
            let refused = |b: &Bot| {
                b.fight.texts.iter().any(|(s, t)| {
                    *s > from_seq
                        && (*t == TID_GAME_PRIORITYITEMPER as i32
                            || *t == TID_GAME_LACKSPACE as i32)
                })
            };
            let gone = self
                .wait_until(Duration::from_secs(4), |b| {
                    b.fight.deleted_after(obj, from_seq).is_some()
                        || refused(b)
                        // taken by another while the bot walked to it
                        || !b.world.entities.contains_key(&obj)
                })
                .await
                .is_ok()
                && self.fight.deleted_after(obj, from_seq).is_some();
            // the CreateItem / SetPointParam of the pick-up follow the DelObj by at most the same frame
            self.run_frames(6).await?;
            let got = self.items.stats.creates > creates_before || self.items.gold() != gold_before;
            report.picks.push(Pick {
                obj,
                item_id,
                num,
                gold: if item_id == PENYA_ITEM { gold } else { 0 },
                pos,
                picked: gone && got,
                vanished_only: gone && !got,
            });
        }
        report.gold_gained = self.items.gold() - gold0;
        report.creates = self.items.stats.creates - creates0;
        Ok(report)
    }
}

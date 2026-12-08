//! Inventory actions (Plan/60 §11.4, WP-TEST-13): the item requests of Plan/19 §5 as the browser sends them
//! (`web/src/features/inventory/senders.ts`). Each action sends one message and runs the bot for [`SETTLE_FRAMES`] frames so
//! that the answer (`DoEquipNtf`, `MoveItemNtf`, `UpdateItem`, `CreateItem`, texts) has reached the [`ItemMirror`].
//!
//! [`ItemMirror`]: crate::bot::items::ItemMirror

use crate::bot::{Bot, BotError};
use flyff_proto::pb;
use flyff_sim::num::Vec3;

/// Frames the bot runs after a request (the server answers within a few ticks of 4 frames).
pub const SETTLE_FRAMES: u64 = 24;
/// `NULL_ID`.
const NULL_ID: u32 = 0xFFFF_FFFF;

/// `MAKELONG(ITYPE_ITEM = 0, obj_id)`: the item is in the high word.
pub fn item_data(obj_id: u32) -> u32 {
    obj_id << 16
}

impl Bot {
    /// `DoEquipReq{obj_id, part: -1}`: equips the bag item (the part is derived from the item).
    pub async fn equip(&mut self, obj_id: u32) -> Result<(), BotError> {
        self.step("equip");
        self.send(pb::DoEquipReq { obj_id, part: -1 });
        self.run_frames(SETTLE_FRAMES).await
    }

    /// `DoEquipReq{obj_id, part}` for the item worn in `part`: takes it off. Nothing is sent for an empty part.
    pub async fn unequip(&mut self, part: u32) -> Result<(), BotError> {
        self.step("unequip");
        if let Some(obj_id) = self.items.equip_id(part) {
            self.send(pb::DoEquipReq {
                obj_id,
                part: part as i32, // BOUNDS: a part is below 31
            });
        }
        self.run_frames(SETTLE_FRAMES).await
    }

    /// `MoveItemReq{src, dst}`: swaps two bag slots (merging compatible stacks).
    pub async fn move_item(&mut self, src_slot: u32, dst_slot: u32) -> Result<(), BotError> {
        self.step("move_item");
        self.send(pb::MoveItemReq {
            item_type: 0,
            src_slot,
            dst_slot,
        });
        self.run_frames(SETTLE_FRAMES).await
    }

    /// `DropItem{obj_id, num, pos}`: drops `num` of a stack at the bot's feet (with `events.drop_item_remove` the items
    /// are destroyed instead of appearing on the ground).
    pub async fn drop_item(&mut self, obj_id: u32, num: i32) -> Result<(), BotError> {
        self.step("drop_item");
        let p = self.pos().unwrap_or(Vec3::ZERO);
        self.send(pb::DropItem {
            item_type: 0,
            obj_id,
            num,
            pos: Some(pb::Vec3 {
                x: p.x,
                y: p.y,
                z: p.z,
            }),
        });
        self.run_frames(SETTLE_FRAMES).await
    }

    /// `RemoveInvenItem{obj_id, num}`: destroys `num` of a stack.
    pub async fn remove_item(&mut self, obj_id: u32, num: i32) -> Result<(), BotError> {
        self.step("remove_item");
        self.send(pb::RemoveInvenItem { obj_id, num });
        self.run_frames(SETTLE_FRAMES).await
    }

    /// `DoUseItem{item}`: uses an item (food, potion) or toggles the equipment of a wearable one.
    pub async fn use_item(&mut self, obj_id: u32) -> Result<(), BotError> {
        self.step("use_item");
        if let Some(item) = self.items.get(obj_id).map(|i| i.item_id())
            && let Some((group, ms)) = self.cooldown_of(item)
            && self.item_ready(item)
        {
            // BOUNDS: the group is 0 or 1
            self.item_ready_at[group] = self.frame() + u64::from(ms) * 60 / 1000;
        }
        self.send(pb::DoUseItem {
            data: item_data(obj_id),
            target: NULL_ID,
            part: -1,
        });
        self.run_frames(SETTLE_FRAMES).await
    }

    /// The cooldown group of an item (0 food, 1 pills: `CooldownGroup` 1 and 2) and its time in milliseconds; `None`: none.
    pub fn cooldown_of(&self, item_id: u32) -> Option<(usize, u32)> {
        let row = self.shared.item(item_id)?;
        (row.kind2 == flyff_common::defs::itemkind::IK2_FOOD && row.skill_ready > 0).then(|| {
            (
                usize::from(row.kind3 == flyff_common::defs::itemkind::IK3_PILL),
                row.skill_ready,
            )
        })
    }

    /// Whether the item's cooldown group is ready (as the bot counts it).
    pub fn item_ready(&self, item_id: u32) -> bool {
        self.cooldown_of(item_id)
            // BOUNDS: the group is 0 or 1
            .is_none_or(|(g, _)| self.frame() >= self.item_ready_at[g])
    }

    /// Frames until the item's cooldown group is ready (0: now).
    pub fn item_wait(&self, item_id: u32) -> u64 {
        self.cooldown_of(item_id)
            // BOUNDS: the group is 0 or 1
            .map_or(0, |(g, _)| self.item_ready_at[g].saturating_sub(self.frame()))
    }
}

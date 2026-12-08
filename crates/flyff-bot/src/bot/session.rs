//! The bot's session layer (Plan/60 §11.1 `session.rs`, §11.2 items 1, 2, 7): the HTTP login exactly like the
//! browser (`POST /api/login` with `md5_hex_lower(salt + password)`), the admin-API account creation of
//! `--create-accounts`, and the handlers that decode every server message through the generated
//! [`ServerHandlers`] of `flyff-proto`. Every received case is tallied; an unknown or unhandled case is counted,
//! never fatal.

use crate::bot::assets::BotShared;
use crate::bot::mirror::{MirrorEffect, Stamp};
use crate::bot::skills;
use crate::bot::transport::http_post_json;
use crate::bot::{Bot, BotErrorKind, BotState};
use anyhow::Result;
use flyff_proto::{ServerHandlers, pb};
use flyff_sim::client::commands::Cmd;
use std::net::SocketAddr;

/// A successful `POST /api/login`.
#[derive(Clone, Debug)]
pub struct LoginOk {
    /// The session token (`Hello.token`).
    pub token: String,
    /// The normalised account name.
    pub account: String,
    /// The authority letter code.
    pub authority: u8,
}

/// `POST /api/login` with `md5_hex_lower(salt + password)` (12 §3.2); a refusal is an error with the body's
/// `code` and `tid`.
pub async fn login(
    shared: &BotShared,
    addr: SocketAddr,
    account: &str,
    password: &str,
    force: bool,
) -> Result<LoginOk, BotErrorKind> {
    let pwhash = flyff_db::password::legacy_pwhash(&shared.salt, password).clone();
    let body =
        serde_json::json!({ "account": account, "pwhash": pwhash, "force": force }).to_string();
    let resp = http_post_json(addr, "/api/login", &body, &[])
        .await
        .map_err(|e| BotErrorKind::Setup(format!("POST /api/login: {e:#}")))?;
    let json: serde_json::Value = serde_json::from_slice(&resp.body).map_err(|e| {
        BotErrorKind::Setup(format!("login answer is not JSON ({e}): {}", resp.text()))
    })?;
    if resp.status == 200 {
        return Ok(LoginOk {
            token: json["token"]
                .as_str()
                .ok_or_else(|| BotErrorKind::Setup("login answer has no token".into()))?
                .to_owned(),
            account: json["account"].as_str().unwrap_or_default().to_owned(),
            authority: u8::try_from(json["authority"].as_u64().unwrap_or(0)).unwrap_or(0),
        });
    }
    Err(BotErrorKind::LoginRefused {
        status: resp.status,
        code: i32::try_from(json["code"].as_i64().unwrap_or(0)).unwrap_or(0),
        tid: i32::try_from(json["tid"].as_i64().unwrap_or(0)).unwrap_or(0),
    })
}

/// `POST /admin/api/accounts` (Plan/12 §5.5) with the bearer token of `data/admin.token`: creates `name` with
/// `password`; `Ok(false)` when the account already exists.
pub async fn create_account(
    shared: &BotShared,
    addr: SocketAddr,
    admin_token: &str,
    name: &str,
    password: &str,
) -> Result<bool> {
    let pwhash = flyff_db::password::legacy_pwhash(&shared.salt, password).clone();
    let body = serde_json::json!({ "name": name, "pwhash": pwhash, "by": "flyff-bot" }).to_string();
    let auth = format!("Bearer {admin_token}");
    // the admin API allows `admin.mutations_per_s` (30) changes a second per identity: a swarm that creates hundreds of accounts waits
    // for the bucket (`429`, `details.retry_after_s`) instead of failing (WP-ADMIN-33)
    let mut waited = 0;
    loop {
        let resp = http_post_json(
            addr,
            "/admin/api/accounts",
            &body,
            &[("Authorization", &auth)],
        )
        .await?;
        match resp.status {
            201 => return Ok(true),
            409 => return Ok(false),
            429 if waited < 60 => {
                waited += 1;
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            s => anyhow::bail!("POST /admin/api/accounts: HTTP {s}: {}", resp.text()),
        }
    }
}

/// The `Kick` reason as text.
fn kick_reason(k: &pb::Kick) -> String {
    format!(
        "{:?}",
        pb::kick::Reason::try_from(k.reason).unwrap_or(pb::kick::Reason::Unspecified)
    )
}

impl Bot {
    fn stamp(&self) -> Stamp {
        Stamp {
            local_frame: self.world.sim.frame(),
            batch_frame: self.last_batch_frame,
            batch_no: self.batch_no,
        }
    }

    fn apply_effect(&mut self, e: Option<MirrorEffect>) {
        match e {
            Some(MirrorEffect::WorldChanged { world, pos }) => {
                self.me.on_gone();
                self.state = BotState::Entering;
                self.pending_world = Some((world, pos));
            }
            Some(MirrorEffect::SelfSpawned {
                id,
                id_player,
                name,
            }) => {
                self.me.on_spawned(id, id_player, &name);
                self.state = BotState::InWorld;
                self.joined_at = Some((
                    self.world.sim.frame(),
                    self.link.as_ref().map_or(0, |l| l.stats.received_bytes),
                ));
                self.world.kpi.bytes_down = 0;
                self.world.kpi.bytes_secs = 0.0;
                self.join_pos = self.world.pos_of(id);
            }
            None => {}
        }
    }
}

impl ServerHandlers for Bot {
    fn unhandled(&mut self, _obj_id: u32, name: &'static str) {
        // counted with every received case (`tally`); nothing to do, never fatal
        *self.tally.unhandled.entry(name).or_default() += 1;
    }

    fn on_hello_ack(&mut self, _obj_id: u32, m: pb::HelloAck) {
        let result =
            pb::hello_ack::Result::try_from(m.result).unwrap_or(pb::hello_ack::Result::Unspecified);
        match result {
            pb::hello_ack::Result::Ok => {
                self.add_clock_sample(m.client_frame_echo, m.server_frame, None);
            }
            pb::hello_ack::Result::ReloadRequired => self.fail(BotErrorKind::ReloadRequired),
            other => self.fail(BotErrorKind::HelloRefused(format!("{other:?}"))),
        }
        self.hello_ack = Some(m);
    }

    fn on_server_time(&mut self, _obj_id: u32, m: pb::ServerTime) {
        let perf = self.perf_ms();
        // the request announced `client_frame + shift` (see `send_time_req`): the sample uses the frame it was sent at
        let shift = self
            .time_shifts
            .remove(&m.client_frame_echo)
            .unwrap_or_default();
        self.add_clock_sample(
            m.client_frame_echo.wrapping_sub(shift),
            m.server_frame,
            Some((m.client_perf_ms_echo, perf)),
        );
        self.time_echoes.push(m.client_frame_echo);
        if self.time_echoes.len() > 64 {
            self.time_echoes.remove(0);
        }
    }

    fn on_kick(&mut self, _obj_id: u32, m: pb::Kick) {
        let reason = kick_reason(&m);
        self.fail(BotErrorKind::Kicked {
            reason,
            detail: m.detail.clone(),
            code: None,
        });
    }

    fn on_char_list(&mut self, _obj_id: u32, m: pb::CharList) {
        self.char_list = Some(m);
        if self.state != BotState::InWorld && self.state != BotState::Entering {
            self.state = BotState::Lobby;
        }
        // back at the character select after a leave: the avatar is gone
        if self.world.self_id.is_some() || self.world.world.is_some() {
            self.world.leave_world();
            self.me.on_gone();
        }
    }

    fn on_lobby_error(&mut self, _obj_id: u32, m: pb::LobbyError) {
        self.lobby_error = Some(m);
    }

    // ---- the world -----------------------------------------------------------------------------------------------

    fn on_world_read_info(&mut self, _obj_id: u32, m: pb::WorldReadInfo) {
        match self.world.world_read_info(&m) {
            Ok(e) => self.apply_effect(Some(e)),
            Err(e) => self.fail(BotErrorKind::Protocol(format!("WorldReadInfo: {e:#}"))),
        }
    }

    fn on_replace(&mut self, _obj_id: u32, m: pb::Replace) {
        let at = self.stamp();
        self.world.replace(at);
        let Some(world) = self.shared.world(m.world_id).cloned() else {
            self.fail(BotErrorKind::Protocol(format!(
                "Replace: world {} unknown",
                m.world_id
            )));
            return;
        };
        match self.world.begin_world(&world) {
            Ok(()) => {
                let pos = m.pos.map_or(flyff_sim::num::Vec3::ZERO, |p| {
                    flyff_sim::num::Vec3::new(p.x, p.y, p.z)
                });
                self.apply_effect(Some(MirrorEffect::WorldChanged { world, pos }));
            }
            Err(e) => self.fail(BotErrorKind::Protocol(format!("Replace: {e:#}"))),
        }
    }

    fn on_spawn_self(&mut self, obj_id: u32, m: pb::SpawnSelf) {
        let at = self.stamp();
        let frame = at.local_frame;
        let e = self.world.spawn_self(obj_id, &m, at);
        self.apply_effect(e);
        let part = m.self_.as_ref();
        self.items.on_join(
            part.and_then(|s| s.inventory.as_ref()),
            part.map_or(0, |s| s.gold),
            frame,
        );
        self.fight.on_spawn_self(obj_id, &m, frame);
        if let Some(p) = &m.player {
            self.karma.set(obj_id, p.karma, p.pk_value);
            self.karma.on_join(p.mode, &p.sm_time);
        }
        // a join (or world change) starts with no dialog and no shop; the buffs are the ones the batch carries
        self.dialog.close();
        self.shop.close();
        // ... and the bank of the join, no trade and no stall in progress
        self.bank.on_join(part);
        self.trade.session = None;
        self.vendor.own_title = None;
        self.vendor.goods.clear();
        self.vendor.titles.clear();
        self.vendor.visit = None;
        self.pet.summoned = None;
        let batch_frame = self.last_batch_frame;
        self.buffs.on_join(&m.buffs, frame, batch_frame);
        self.skills.on_join(&m);
    }

    fn on_modify_mode(&mut self, obj_id: u32, m: pb::ModifyMode) {
        if obj_id == 0 || obj_id == self.me.obj_id {
            self.karma.mode = m.mode;
        }
    }

    fn on_sm_mode(&mut self, _obj_id: u32, m: pb::SmMode) {
        self.karma.on_sm(m.sm_type, m.value);
    }

    fn on_pk_relation(&mut self, _obj_id: u32, _m: pb::PkRelation) {
        self.karma.relations += 1;
    }

    fn on_wanted_list_ntf(&mut self, _obj_id: u32, m: pb::WantedListNtf) {
        let row = |e: pb::WantedEntry| (e.name, e.gold);
        self.karma.wanted = m.entries.into_iter().map(row).collect();
    }

    fn on_set_karma(&mut self, obj_id: u32, m: pb::SetKarma) {
        self.karma.set(obj_id, m.karma, m.num_kill);
    }

    fn on_spawn_player(&mut self, obj_id: u32, m: pb::SpawnPlayer) {
        if let Some(p) = &m.player {
            self.karma.set(obj_id, p.karma, p.pk_value);
        }
        let at = self.stamp();
        self.world.spawn_player(obj_id, &m, at);
    }

    fn on_spawn_npc(&mut self, obj_id: u32, m: pb::SpawnNpc) {
        let at = self.stamp();
        self.fight.on_spawn_npc(obj_id, &m, at.local_frame);
        self.world.spawn_npc(obj_id, &m, at);
    }

    fn on_spawn_item(&mut self, obj_id: u32, m: pb::SpawnItem) {
        let at = self.stamp();
        self.fight.on_spawn_item(obj_id, &m, at.local_frame);
        self.world.spawn_static(
            obj_id,
            crate::bot::mirror::EntityKind::Item,
            m.obj.as_ref(),
            at,
        );
    }

    fn on_spawn_ctrl(&mut self, obj_id: u32, m: pb::SpawnCtrl) {
        let at = self.stamp();
        self.world.spawn_static(
            obj_id,
            crate::bot::mirror::EntityKind::Ctrl,
            m.obj.as_ref(),
            at,
        );
    }

    fn on_del_obj(&mut self, obj_id: u32, _m: pb::DelObj) {
        let at = self.stamp();
        self.fight.on_del_obj(obj_id, at.local_frame);
        self.world.del_obj(obj_id, at);
    }

    // ---- movement ----------------------------------------------------------------------------------------------

    fn on_mover_state_ntf(&mut self, obj_id: u32, m: pb::MoverStateNtf) {
        let at = self.stamp();
        if let (Some(hub), Some(p)) = (&self.cfg.hub, &m.pos)
            && let Some(ms) = hub.latency_of(obj_id, p.x, p.y, p.z)
        {
            self.world.kpi.relay_latency(ms);
        }
        self.world.mover_state(obj_id, &m, at);
    }

    fn on_mover_keyframe(&mut self, obj_id: u32, m: pb::MoverKeyframe) {
        self.world.mover_keyframe(obj_id, &m);
    }

    fn on_dest_pos_ntf(&mut self, obj_id: u32, m: pb::DestPosNtf) {
        self.world.dest_pos(obj_id, &m);
    }

    fn on_set_dest_obj_ntf(&mut self, obj_id: u32, m: pb::SetDestObjNtf) {
        if m.target_obj_id == self.me.obj_id && obj_id != self.me.obj_id && self.me.obj_id != 0 {
            self.fight.on_aggro();
        }
        self.world.dest_obj(obj_id, &m);
    }

    fn on_dest_angle(&mut self, obj_id: u32, m: pb::DestAngle) {
        self.world.dest_angle(obj_id, &m);
    }

    fn on_set_move_pattern(&mut self, obj_id: u32, m: pb::SetMovePattern) {
        self.world.move_pattern(obj_id, &m);
    }

    fn on_set_speed_factor(&mut self, obj_id: u32, m: pb::SetSpeedFactor) {
        self.world.speed_factor(obj_id, &m);
    }

    fn on_set_pos(&mut self, obj_id: u32, m: pb::SetPos) {
        let at = self.stamp();
        self.world.set_pos(obj_id, &m, at);
    }

    fn on_motion_ntf(&mut self, obj_id: u32, m: pb::MotionNtf) {
        self.world.motion(obj_id, &m);
    }

    fn on_motion_arrive(&mut self, obj_id: u32, m: pb::MotionArrive) {
        self.world.motion_arrive(obj_id, &m);
    }

    fn on_push_power(&mut self, obj_id: u32, m: pb::PushPower) {
        self.world.push_power(obj_id, &m);
    }

    // ---- items, fights, progression (WP-TEST-13) ---------------------------------------------------------------------

    fn on_create_item(&mut self, _obj_id: u32, m: pb::CreateItem) {
        let frame = self.world.sim.frame();
        self.items.on_create(&m, frame);
    }

    fn on_move_item_ntf(&mut self, _obj_id: u32, m: pb::MoveItemNtf) {
        let frame = self.world.sim.frame();
        self.items.on_move(&m, &*self.shared, frame);
    }

    fn on_do_equip_ntf(&mut self, obj_id: u32, m: pb::DoEquipNtf) {
        // the notification goes to the wearer and to everyone near; only the wearer's own bag is mirrored
        let own = obj_id == self.me.obj_id && self.me.obj_id != 0;
        let frame = self.world.sim.frame();
        if own {
            self.items.on_equip(&m, &*self.shared, frame);
        }
        // the ride rule (`CMover::RedoEquip`, the browser's `RideSync`): a ride put on takes the wearer's copy off the ground, a ride
        // taken off lands it
        let item = m.info.as_ref().map_or(0, |i| i.item_id);
        let part = u32::try_from(m.part)
            .ok()
            .or_else(|| self.shared.item(item).and_then(|r| r.parts));
        if part == Some(crate::bot::flight::PARTS_RIDE) {
            let change =
                self.world
                    .sync_ride(obj_id, m.equip.then_some(item), self.last_batch_frame);
            let seq = self.fight.stamp();
            let batch = self.last_batch_frame;
            self.flight
                .on_ride(seq, frame, batch, obj_id, item, m.equip, change, own);
        }
    }

    fn on_update_item(&mut self, _obj_id: u32, m: pb::UpdateItem) {
        let frame = self.world.sim.frame();
        self.items.on_update(&m, frame);
    }

    fn on_set_point_param(&mut self, obj_id: u32, m: pb::SetPointParam) {
        let frame = self.world.sim.frame();
        if m.dst == crate::bot::items::DST_GOLD && (obj_id == self.me.obj_id || obj_id == 0) {
            self.items.on_gold(m.value, frame);
        }
        self.fight.on_pool(obj_id, &m, frame);
    }

    fn on_set_experience(&mut self, _obj_id: u32, m: pb::SetExperience) {
        let frame = self.world.sim.frame();
        self.fight.on_experience(&m, frame);
        // the skill points travel with the experience (level-ups, the job change)
        self.skills.points = m.skill_point;
        self.skills.pxp = m.pxp;
    }

    fn on_set_skill_exp(&mut self, _obj_id: u32, m: pb::SetSkillExp) {
        self.skills.on_skill_exp(m);
    }

    fn on_set_growth_learning_point(&mut self, _obj_id: u32, m: pb::SetGrowthLearningPoint) {
        self.fight.on_gp(&m);
    }

    // the answer of IncStatLevel (to everyone near: only the own one counts) and the full stat refresh carry the remaining stat points
    fn on_set_stat_level(&mut self, obj_id: u32, m: pb::SetStatLevel) {
        if obj_id == self.fight.me || obj_id == 0 {
            self.fight.vitals.gp = m.remain_gp;
            // `103`: INT
            if m.stat_id == 103 {
                self.fight.vitals.int = m.value;
            }
        }
    }

    fn on_set_state(&mut self, _obj_id: u32, m: pb::SetState) {
        self.fight.vitals.gp = m.remain_gp;
        self.fight.vitals.int = m.r#int;
    }

    fn on_damage(&mut self, obj_id: u32, m: pb::Damage) {
        let frame = self.world.sim.frame();
        self.fight.on_damage(obj_id, &m, frame);
    }

    fn on_mover_death(&mut self, obj_id: u32, m: pb::MoverDeath) {
        let frame = self.world.sim.frame();
        self.fight.on_death(obj_id, &m, frame);
    }

    fn on_revival_ntf(&mut self, obj_id: u32, _m: pb::RevivalNtf) {
        let frame = self.world.sim.frame();
        self.fight.on_revival(obj_id, false, frame);
    }

    fn on_revival_to_lodestar_ntf(&mut self, obj_id: u32, _m: pb::RevivalToLodestarNtf) {
        let frame = self.world.sim.frame();
        self.fight.on_revival(obj_id, true, frame);
    }

    fn on_projectile_spawn(&mut self, obj_id: u32, m: pb::ProjectileSpawn) {
        let frame = self.world.sim.frame();
        self.fight.on_projectile_spawn(obj_id, &m, frame);
    }

    fn on_projectile_hit(&mut self, _obj_id: u32, m: pb::ProjectileHit) {
        self.fight.on_projectile_hit(&m);
    }

    fn on_defined_text(&mut self, _obj_id: u32, m: pb::DefinedText) {
        self.fight.on_text(&m);
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.chat.on_defined(&m, seq, frame);
    }

    fn on_melee_attack_ntf(&mut self, _obj_id: u32, _m: pb::MeleeAttackNtf) {
        self.fight.on_attack_ntf();
    }

    fn on_range_attack_ntf(&mut self, _obj_id: u32, _m: pb::RangeAttackNtf) {
        self.fight.on_attack_ntf();
    }

    fn on_sp_attack(&mut self, _obj_id: u32, _m: pb::SpAttack) {
        self.fight.on_attack_ntf();
    }

    // ---- NPCs, shops, buffs (WP-TEST-19) -----------------------------------------------------------------------------

    fn on_dialog_ops(&mut self, _obj_id: u32, m: pb::DialogOps) {
        let frame = self.world.sim.frame();
        self.dialog.on_ops(&m, frame);
    }

    fn on_open_shop_wnd_ntf(&mut self, obj_id: u32, m: pb::OpenShopWndNtf) {
        self.shop.on_open(obj_id, &m);
    }

    fn on_resurrection_message(&mut self, _obj_id: u32, _m: pb::ResurrectionMessage) {
        self.resurrection_offers = self.resurrection_offers.wrapping_add(1);
    }

    fn on_resurrection(&mut self, obj_id: u32, _m: pb::Resurrection) {
        // an accepted Resurrection skill: a revival in place, as the scroll's
        let frame = self.world.sim.frame();
        self.fight.on_revival(obj_id, false, frame);
    }

    fn on_quest_helper_npc_pos(&mut self, _obj_id: u32, m: pb::QuestHelperNpcPos) {
        let pos = m.pos.map(|p| flyff_sim::num::Vec3::new(p.x, p.y, p.z));
        self.npc_pos = (self.npc_pos.0.wrapping_add(1), pos);
    }

    fn on_set_skill_state(&mut self, _obj_id: u32, m: pb::SetSkillState) {
        let frame = self.world.sim.frame();
        self.buffs
            .on_set(self.me.obj_id, &m, frame, self.last_batch_frame);
    }

    fn on_remove_skill_influence(&mut self, obj_id: u32, m: pb::RemoveSkillInfluence) {
        let frame = self.world.sim.frame();
        self.buffs
            .on_remove(self.me.obj_id, obj_id, &m, frame, self.last_batch_frame);
    }

    fn on_remove_all_skill_influence(&mut self, obj_id: u32, _m: pb::RemoveAllSkillInfluence) {
        let frame = self.world.sim.frame();
        self.buffs
            .on_remove_all(self.me.obj_id, obj_id, frame, self.last_batch_frame);
    }

    // ---- trade, bank, mail, vendor, upgrade and pets (WP-TEST-19, task tests-m4b) ----------------------------------------

    fn on_text(&mut self, _obj_id: u32, m: pb::Text) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.notices.on_text(seq, frame, &m);
    }

    fn on_confirm_trade_ntf(&mut self, obj_id: u32, _m: pb::ConfirmTradeNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.trade.on_confirm_trade(obj_id, seq, frame);
    }

    fn on_confirm_trade_cancel_ntf(&mut self, obj_id: u32, _m: pb::ConfirmTradeCancelNtf) {
        let seq = self.fight.stamp();
        self.trade.on_confirm_trade_cancel(obj_id, seq);
    }

    fn on_trade_ntf(&mut self, obj_id: u32, m: pb::TradeNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.trade.on_trade(obj_id, &m, seq, frame);
    }

    fn on_trade_put_ntf(&mut self, obj_id: u32, m: pb::TradePutNtf) {
        self.fight.stamp();
        self.trade.on_put(self.me.obj_id, obj_id, &m);
    }

    fn on_trade_put_error(&mut self, _obj_id: u32, _m: pb::TradePutError) {
        self.fight.stamp();
        self.trade.on_put_error();
    }

    fn on_trade_pull_ntf(&mut self, obj_id: u32, m: pb::TradePullNtf) {
        self.fight.stamp();
        self.trade.on_pull(self.me.obj_id, obj_id, &m);
    }

    fn on_trade_put_gold_ntf(&mut self, obj_id: u32, m: pb::TradePutGoldNtf) {
        self.fight.stamp();
        self.trade.on_put_gold(self.me.obj_id, obj_id, &m);
    }

    fn on_trade_ok_ntf(&mut self, obj_id: u32, _m: pb::TradeOkNtf) {
        self.fight.stamp();
        self.trade.on_ok(self.me.obj_id, obj_id);
    }

    fn on_trade_last_confirm(&mut self, _obj_id: u32, _m: pb::TradeLastConfirm) {
        self.fight.stamp();
        self.trade.on_last_confirm();
    }

    fn on_trade_last_confirm_ok(&mut self, obj_id: u32, _m: pb::TradeLastConfirmOk) {
        self.fight.stamp();
        self.trade.on_last_confirm_ok(self.me.obj_id, obj_id);
    }

    fn on_trade_consent(&mut self, _obj_id: u32, _m: pb::TradeConsent) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.trade.on_consent(seq, frame);
    }

    fn on_trade_cancel_ntf(&mut self, obj_id: u32, m: pb::TradeCancelNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.trade.on_cancel(obj_id, &m, seq, frame);
    }

    fn on_register_p_vendor_item_ntf(&mut self, _obj_id: u32, m: pb::RegisterPVendorItemNtf) {
        self.fight.stamp();
        self.vendor.on_register(&m);
    }

    fn on_unregister_p_vendor_item_ntf(&mut self, _obj_id: u32, m: pb::UnregisterPVendorItemNtf) {
        self.fight.stamp();
        self.vendor.on_unregister(&m);
    }

    fn on_p_vendor_open_ntf(&mut self, obj_id: u32, m: pb::PVendorOpenNtf) {
        let seq = self.fight.stamp();
        self.vendor.on_open(self.me.obj_id, obj_id, &m, seq);
    }

    fn on_p_vendor_close_ntf(&mut self, obj_id: u32, m: pb::PVendorCloseNtf) {
        let seq = self.fight.stamp();
        self.vendor.on_close(self.me.obj_id, obj_id, &m, seq);
    }

    fn on_p_vendor_item(&mut self, obj_id: u32, m: pb::PVendorItem) {
        let seq = self.fight.stamp();
        self.vendor.on_item(obj_id, &m, seq);
    }

    fn on_p_vendor_item_num(&mut self, obj_id: u32, m: pb::PVendorItemNum) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.vendor
            .on_item_num(self.me.obj_id, obj_id, &m, seq, frame);
    }

    fn on_bank_window(&mut self, _obj_id: u32, m: pb::BankWindow) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.bank.on_window(&m, seq, frame);
    }

    fn on_confirm_bank_pass(&mut self, _obj_id: u32, m: pb::ConfirmBankPass) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.bank.on_confirm(&m, seq, frame);
    }

    fn on_change_bank_pass_ntf(&mut self, _obj_id: u32, m: pb::ChangeBankPassNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.bank.on_change_pass(&m, seq, frame);
    }

    fn on_bank_is_full(&mut self, _obj_id: u32, _m: pb::BankIsFull) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.bank.on_full(seq, frame);
    }

    fn on_put_item_bank(&mut self, _obj_id: u32, m: pb::PutItemBank) {
        self.fight.stamp();
        self.bank.on_put_item(&m, &*self.shared);
    }

    fn on_get_item_bank(&mut self, _obj_id: u32, _m: pb::GetItemBank) {
        self.fight.stamp();
        self.bank.on_get_item();
    }

    fn on_update_bank_item(&mut self, _obj_id: u32, m: pb::UpdateBankItem) {
        self.fight.stamp();
        self.bank.on_update_item(&m);
    }

    fn on_put_gold_bank(&mut self, _obj_id: u32, m: pb::PutGoldBank) {
        self.fight.stamp();
        // the move of penya itself is silent: the message carries the wallet after it
        let wallet = self.bank.on_put_gold(&m);
        let frame = self.world.sim.frame();
        self.items.on_gold(wallet as i32, frame); // BOUNDS: the wallet is at most GOLD_MAX (i32)
    }

    fn on_query_mail_box_ntf(&mut self, _obj_id: u32, m: pb::QueryMailBoxNtf) {
        self.fight.stamp();
        self.mailbox.on_box(&m);
    }

    fn on_post_mail(&mut self, _obj_id: u32, m: pb::PostMail) {
        self.fight.stamp();
        self.mailbox.on_post(&m);
    }

    fn on_remove_mail(&mut self, _obj_id: u32, m: pb::RemoveMail) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.mailbox.on_remove(&m, seq, frame);
    }

    fn on_smelt_safety_ntf(&mut self, _obj_id: u32, m: pb::SmeltSafetyNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.smelt.on_result(&m, seq, frame);
    }

    fn on_pet_call(&mut self, obj_id: u32, m: pb::PetCall) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.pet.on_call(self.me.obj_id, obj_id, &m, seq, frame);
    }

    fn on_pet_release_ntf(&mut self, obj_id: u32, _m: pb::PetReleaseNtf) {
        let seq = self.fight.stamp();
        self.pet.on_release(self.me.obj_id, obj_id, seq);
    }

    fn on_pet(&mut self, _obj_id: u32, m: pb::Pet) {
        let seq = self.fight.stamp();
        self.pet.on_pet(&m, seq);
    }

    fn on_pet_state(&mut self, _obj_id: u32, m: pb::PetState) {
        let seq = self.fight.stamp();
        self.pet.on_state(&m, seq);
    }

    fn on_pet_set_exp(&mut self, _obj_id: u32, m: pb::PetSetExp) {
        self.pet.on_set_exp(&m);
    }

    fn on_pet_levelup(&mut self, obj_id: u32, m: pb::PetLevelup) {
        let seq = self.fight.stamp();
        self.pet.on_levelup(obj_id, &m, seq);
    }

    // ---- skills, jobs and the stat ledger (WP-TEST-22) ----------------------------------------------------------------

    fn on_use_skill_ntf(&mut self, obj_id: u32, m: pb::UseSkillNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.skills.on_use(obj_id, &m, seq, frame);
        if obj_id == 0 || obj_id == self.me.obj_id {
            self.start_own_cast(&m);
        }
    }

    fn on_clear_use_skill(&mut self, _obj_id: u32, _m: pb::ClearUseSkill) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.skills.on_clear(seq, frame);
    }

    fn on_do_apply_use_skill(&mut self, obj_id: u32, m: pb::DoApplyUseSkill) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.skills.on_apply(obj_id, &m, seq, frame);
    }

    fn on_do_use_skill_point_ntf(&mut self, _obj_id: u32, m: pb::DoUseSkillPointNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.skills.on_table(&m, seq, frame);
    }

    fn on_init_skill_point(&mut self, _obj_id: u32, m: pb::InitSkillPoint) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.skills.on_reset(&m, seq, frame);
    }

    fn on_cmd_set_skill_level(&mut self, _obj_id: u32, m: pb::CmdSetSkillLevel) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.skills.on_level_set(&m, seq, frame);
    }

    fn on_job_changed(&mut self, obj_id: u32, m: pb::JobChanged) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.skills
            .on_job_changed(obj_id, self.me.obj_id, &m, seq, frame);
    }

    fn on_set_level(&mut self, obj_id: u32, m: pb::SetLevel) {
        self.world.set_level(obj_id, m.level);
        if obj_id == self.me.obj_id && self.me.obj_id != 0 {
            let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
            self.skills.levels.push((seq, frame, m.level));
        }
    }

    fn on_set_action_point(&mut self, _obj_id: u32, m: pb::SetActionPoint) {
        self.skills.on_action_point(&m);
    }

    fn on_end_skill_queue_ntf(&mut self, _obj_id: u32, _m: pb::EndSkillQueueNtf) {
        self.skills.queue_ends += 1;
    }

    fn on_set_dest_param(&mut self, obj_id: u32, m: pb::SetDestParam) {
        let (seq, frame, batch) = (
            self.fight.stamp(),
            self.world.sim.frame(),
            self.last_batch_frame,
        );
        self.dst.note(
            seq,
            frame,
            batch,
            obj_id,
            skills::DstKind::Set,
            m.dst,
            m.adj,
            m.chg,
            None,
        );
    }

    fn on_reset_dest_param(&mut self, obj_id: u32, m: pb::ResetDestParam) {
        let (seq, frame, batch) = (
            self.fight.stamp(),
            self.world.sim.frame(),
            self.last_batch_frame,
        );
        self.dst.note(
            seq,
            frame,
            batch,
            obj_id,
            skills::DstKind::Reset,
            m.dst,
            m.adj,
            0,
            None,
        );
    }

    fn on_reset_dest_param_sync(&mut self, obj_id: u32, m: pb::ResetDestParamSync) {
        let (seq, frame, batch) = (
            self.fight.stamp(),
            self.world.sim.frame(),
            self.last_batch_frame,
        );
        self.dst.note(
            seq,
            frame,
            batch,
            obj_id,
            skills::DstKind::ResetSync,
            m.dst,
            m.adj,
            0,
            Some(m.total),
        );
    }

    // ---- party (WP-TEST-22) ---------------------------------------------------------------------------------------------

    fn on_party_member(&mut self, _obj_id: u32, m: pb::PartyMember) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.party.on_member(&m, seq, frame);
    }

    fn on_party_map_info(&mut self, _obj_id: u32, m: pb::PartyMapInfo) {
        let frame = self.world.sim.frame();
        self.party.on_map_info(&m, frame);
    }

    fn on_party_request(&mut self, _obj_id: u32, m: pb::PartyRequest) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.party.on_request(&m, seq, frame);
    }

    fn on_party_request_cancel(&mut self, _obj_id: u32, m: pb::PartyRequestCancel) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.party.on_cancel(&m, seq, frame);
    }

    fn on_party_exp(&mut self, _obj_id: u32, m: pb::PartyExp) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.party.on_exp(&m, seq, frame);
    }

    fn on_error_party(&mut self, _obj_id: u32, m: pb::ErrorParty) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.party.on_error(&m, seq, frame);
    }

    fn on_set_party_mode(&mut self, _obj_id: u32, m: pb::SetPartyMode) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.party.on_mode(&m, seq, frame);
    }

    fn on_party_change_exp_mode_ntf(&mut self, _obj_id: u32, m: pb::PartyChangeExpModeNtf) {
        let seq = self.fight.stamp();
        self.party.on_exp_mode(&m, seq);
    }

    fn on_add_party_change_leader(&mut self, _obj_id: u32, m: pb::AddPartyChangeLeader) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.party.on_leader(&m, seq, frame);
    }

    // ---- duels (WP-TEST-22) ---------------------------------------------------------------------------------------------

    fn on_duel_request_ntf(&mut self, _obj_id: u32, m: pb::DuelRequestNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.duel.on_request(&m, seq, frame);
    }

    fn on_duel_no_ntf(&mut self, _obj_id: u32, m: pb::DuelNoNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.duel.on_no(&m, seq, frame);
    }

    fn on_duel_start(&mut self, _obj_id: u32, m: pb::DuelStart) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.duel.on_start(&m, seq, frame);
    }

    fn on_duel_count(&mut self, _obj_id: u32, m: pb::DuelCount) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.duel.on_count(&m, seq, frame);
    }

    fn on_duel_cancel(&mut self, _obj_id: u32, m: pb::DuelCancel) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.duel.on_cancel(&m, seq, frame);
    }

    fn on_set_duel(&mut self, _obj_id: u32, m: pb::SetDuel) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        let me = self.me.obj_id;
        self.duel.on_set(&m, me, seq, frame);
    }

    // ---- flight (WP-TEST-22) -------------------------------------------------------------------------------------------

    fn on_set_fuel(&mut self, _obj_id: u32, m: pb::SetFuel) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        // `SetFuel` is addressed to the own session: the sim of the bot stores it for the active mover
        let me = self.me.obj_id;
        if me != 0 {
            let _ = self.world.sim.submit(Cmd::SetFuel {
                id: flyff_common::ObjId(me),
                fuel: m.fuel,
                acc_fuel: i32::try_from(m.acc_fuel).unwrap_or(i32::MAX),
            });
        }
        self.flight.on_fuel(&m, seq, frame);
    }

    fn on_set_fxp(&mut self, _obj_id: u32, m: pb::SetFxp) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.flight.on_fxp(&m, seq, frame);
    }

    fn on_set_flight_level(&mut self, obj_id: u32, m: pb::SetFlightLevel) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.flight.on_level(obj_id, &m, seq, frame);
    }

    // ---- party extras (task tests-m6) -----------------------------------------------------------------------------------

    fn on_party_change_item_mode_ntf(&mut self, _obj_id: u32, m: pb::PartyChangeItemModeNtf) {
        let seq = self.fight.stamp();
        self.party.on_item_mode(&m, seq);
    }

    fn on_party_change_troup(&mut self, _obj_id: u32, m: pb::PartyChangeTroup) {
        let seq = self.fight.stamp();
        self.party.on_troup(&m, seq);
    }

    fn on_party_change_name(&mut self, _obj_id: u32, m: pb::PartyChangeName) {
        let seq = self.fight.stamp();
        self.party.on_name(&m, seq);
    }

    // ---- chat (task tests-m6) ----------------------------------------------------------------------------------------------

    fn on_say(&mut self, obj_id: u32, m: pb::Say) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.chat.on_say(obj_id, &m, seq, frame);
    }

    fn on_shout(&mut self, obj_id: u32, m: pb::Shout) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.chat.on_shout(obj_id, &m, seq, frame);
    }

    fn on_whisper(&mut self, obj_id: u32, m: pb::Whisper) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.chat.on_whisper(obj_id, &m, seq, frame);
    }

    fn on_return_say(&mut self, obj_id: u32, m: pb::ReturnSay) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.chat.on_return_say(obj_id, &m, seq, frame);
    }

    fn on_party_chat(&mut self, obj_id: u32, m: pb::PartyChat) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.chat.on_party(obj_id, &m, seq, frame);
    }

    fn on_guild_chat(&mut self, obj_id: u32, m: pb::GuildChat) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.chat.on_guild(obj_id, &m, seq, frame);
    }

    fn on_chat_ntf(&mut self, obj_id: u32, m: pb::ChatNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.chat.on_ntf(obj_id, &m, seq, frame);
    }

    fn on_system_notice(&mut self, _obj_id: u32, m: pb::SystemNotice) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.chat.on_notice(&m, seq, frame);
    }

    fn on_block_ntf(&mut self, _obj_id: u32, m: pb::BlockNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.chat.on_block(&m, seq, frame);
    }

    fn on_chat_settings_ntf(&mut self, _obj_id: u32, m: pb::ChatSettingsNtf) {
        let seq = self.fight.stamp();
        self.chat.on_settings(&m, seq);
    }

    // ---- guilds (task tests-m6) -------------------------------------------------------------------------------------------

    fn on_guild_invite_ntf(&mut self, _obj_id: u32, m: pb::GuildInviteNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_invite(&m, seq, frame);
    }

    fn on_create_guild(&mut self, _obj_id: u32, m: pb::CreateGuild) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        let me = self.me.id_player;
        self.guild.on_create(&m, me, seq, frame);
    }

    fn on_destroy_guild_ntf(&mut self, _obj_id: u32, m: pb::DestroyGuildNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_destroy(&m, seq, frame);
    }

    fn on_set_guild(&mut self, obj_id: u32, m: pb::SetGuild) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        let me = self.me.obj_id;
        self.guild.on_set_guild(obj_id, &m, me, seq, frame);
    }

    fn on_guild(&mut self, _obj_id: u32, m: pb::Guild) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_full(&m, seq, frame);
    }

    fn on_all_guilds(&mut self, _obj_id: u32, m: pb::AllGuilds) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_all(&m, seq, frame);
    }

    fn on_add_guild_member_ntf(&mut self, _obj_id: u32, m: pb::AddGuildMemberNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_added(&m, seq, frame);
    }

    fn on_remove_guild_member_ntf(&mut self, _obj_id: u32, m: pb::RemoveGuildMemberNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_removed(&m, seq, frame);
    }

    fn on_guild_member_level_ntf(&mut self, _obj_id: u32, m: pb::GuildMemberLevelNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_rank(&m, seq, frame);
    }

    fn on_guild_class_ntf(&mut self, _obj_id: u32, m: pb::GuildClassNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_class(&m, seq, frame);
    }

    fn on_guild_nickname_ntf(&mut self, _obj_id: u32, m: pb::GuildNicknameNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_nickname(&m, seq, frame);
    }

    fn on_chg_master_ntf(&mut self, _obj_id: u32, m: pb::ChgMasterNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_master(&m, seq, frame);
    }

    fn on_guild_authority_ntf(&mut self, _obj_id: u32, m: pb::GuildAuthorityNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_authority(&m, seq, frame);
    }

    fn on_guild_penya_ntf(&mut self, _obj_id: u32, m: pb::GuildPenyaNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_salary(&m, seq, frame);
    }

    fn on_guild_set_name_ntf(&mut self, _obj_id: u32, m: pb::GuildSetNameNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_named(&m, seq, frame);
    }

    fn on_guild_logo_ntf(&mut self, _obj_id: u32, m: pb::GuildLogoNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_logo(&m, seq, frame);
    }

    fn on_guild_contribution_ntf(&mut self, _obj_id: u32, m: pb::GuildContributionNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_contribution(&m, seq, frame);
    }

    fn on_guild_notice_ntf(&mut self, _obj_id: u32, m: pb::GuildNoticeNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_notice(&m, seq, frame);
    }

    fn on_guild_real_penya(&mut self, _obj_id: u32, m: pb::GuildRealPenya) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_real_penya(&m, seq, frame);
    }

    fn on_guild_game_login(&mut self, _obj_id: u32, m: pb::GuildGameLogin) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_login(&m, seq, frame);
    }

    fn on_guild_game_join(&mut self, _obj_id: u32, m: pb::GuildGameJoin) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_join(&m, seq, frame);
    }

    fn on_guild_error(&mut self, _obj_id: u32, m: pb::GuildError) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guild.on_error(&m, seq, frame);
    }

    // ---- the guild bank (task tests-m6) ------------------------------------------------------------------------------------

    fn on_guild_bank_wnd_ntf(&mut self, _obj_id: u32, m: pb::GuildBankWndNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guildbank.on_window(&m, seq, frame);
        if m.mode == 0 {
            self.guild.set_own_gold(m.gold);
        }
    }

    fn on_put_item_guild_bank_ntf(&mut self, obj_id: u32, m: pb::PutItemGuildBankNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guildbank.on_put(obj_id, &m, &*self.shared, seq, frame);
    }

    fn on_get_item_guild_bank_ntf(&mut self, _obj_id: u32, m: pb::GetItemGuildBankNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guildbank.on_get(&m, seq, frame);
        // the actor's side is the CLIENT's own work: the penya join the purse, the item the bag (no `SetPointParam`, no `CreateItem`)
        match m.sub.as_ref() {
            Some(pb::get_item_guild_bank_ntf::Sub::PenyaAll(p)) => {
                self.guild.take_own_gold(p.gold, p.id_player, p.cloak);
            }
            Some(pb::get_item_guild_bank_ntf::Sub::PenyaMine(p)) => {
                self.guild.take_own_gold(p.gold, p.id_player, p.cloak);
                let wallet = self.items.gold().saturating_add(i64::from(p.gold));
                self.items
                    .on_gold(i32::try_from(wallet).unwrap_or(i32::MAX), frame);
            }
            Some(pb::get_item_guild_bank_ntf::Sub::ItemMine(i)) => {
                if let Some(it) = i.item.as_ref() {
                    let pack_max =
                        crate::bot::items::ItemRules::pack_max(&*self.shared, it.item_id);
                    self.items.client_add(it, pack_max, frame);
                }
            }
            _ => {}
        }
    }

    fn on_remove_guild_bank_item(&mut self, _obj_id: u32, m: pb::RemoveGuildBankItem) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guildbank.on_removed(&m, seq, frame);
        if m.item_obj_id == crate::bot::guildbank::NULL_ID {
            self.guild.take_own_gold(m.num, 0, true);
        }
    }

    fn on_guild_log_view_ntf(&mut self, _obj_id: u32, m: pb::GuildLogViewNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.guildbank.on_log(&m, seq, frame);
    }

    // ---- guild wars and the siege (task tests-m6) -------------------------------------------------------------------------

    fn on_war(&mut self, _obj_id: u32, m: pb::War) {
        self.fight.stamp();
        self.war.on_war(&m);
    }

    fn on_set_war(&mut self, obj_id: u32, m: pb::SetWar) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.war.on_set_war(obj_id, &m, seq, frame);
    }

    fn on_decl_guild_war_ntf(&mut self, _obj_id: u32, m: pb::DeclGuildWarNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.war.on_decl(&m, seq, frame);
    }

    fn on_acpt_guild_war_ntf(&mut self, _obj_id: u32, m: pb::AcptGuildWarNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.war.on_acpt(&m, seq, frame);
    }

    fn on_surrender_ntf(&mut self, _obj_id: u32, m: pb::SurrenderNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.war.on_surrender(&m, seq, frame);
    }

    fn on_query_truce_ntf(&mut self, _obj_id: u32, _m: pb::QueryTruceNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.war.on_truce(seq, frame);
    }

    fn on_war_dead(&mut self, _obj_id: u32, m: pb::WarDead) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.war.on_dead(&m, seq, frame);
    }

    fn on_war_end(&mut self, _obj_id: u32, m: pb::WarEnd) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.war.on_end(&m, seq, frame);
    }

    fn on_guild_combat(&mut self, _obj_id: u32, m: pb::GuildCombat) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.siege.on_msg(&m, seq, frame);
    }

    // ---- tax (task tax-tower) -----------------------------------------------------------------------------------------------------

    fn on_tax_all_info(&mut self, _obj_id: u32, m: pb::TaxAllInfo) {
        self.fight.stamp();
        self.tax_info = Some(m);
    }

    fn on_tax_set_tax_rate_open_wnd(&mut self, _obj_id: u32, m: pb::TaxSetTaxRateOpenWnd) {
        self.fight.stamp();
        self.tax_rate_wnd = Some(m);
    }

    // ---- events, the lord, the secret room and the quiz (task tests-m7) -------------------------------------------------------

    fn on_flyff_event(&mut self, _obj_id: u32, m: pb::FlyffEvent) {
        self.fight.stamp();
        self.events.on_flyff_event(&m);
    }

    fn on_set_local_event(&mut self, _obj_id: u32, m: pb::SetLocalEvent) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.events.on_set_local_event(&m, seq, frame);
    }

    fn on_event_lua_desc(&mut self, _obj_id: u32, m: pb::EventLuaDesc) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.events.on_lua_desc(&m, seq, frame);
    }

    fn on_game_rate(&mut self, _obj_id: u32, m: pb::GameRate) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.events.on_game_rate(&m, seq, frame);
    }

    fn on_event_coupon(&mut self, _obj_id: u32, m: pb::EventCoupon) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.events.on_coupon(&m, seq, frame);
    }

    fn on_call_the_roll(&mut self, _obj_id: u32, m: pb::CallTheRoll) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.events.on_call_the_roll(&m, seq, frame);
    }

    fn on_caption(&mut self, _obj_id: u32, m: pb::Caption) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.events.on_caption(&m, seq, frame);
    }

    fn on_world_msg(&mut self, _obj_id: u32, m: pb::WorldMsg) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.events.on_world_msg(&m, seq, frame);
    }

    fn on_event_message(&mut self, _obj_id: u32, m: pb::EventMessage) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.events.on_event_message(&m, seq, frame);
    }

    fn on_lord(&mut self, _obj_id: u32, m: pb::Lord) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.lord.on_lord(&m, seq, frame);
    }

    fn on_election_begin_candidacy(&mut self, _obj_id: u32, _m: pb::ElectionBeginCandidacy) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.lord.on_begin_candidacy(seq, frame);
    }

    fn on_election_add_deposit_ntf(&mut self, _obj_id: u32, m: pb::ElectionAddDepositNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.lord.on_add_deposit(&m, seq, frame);
    }

    fn on_election_set_pledge_ntf(&mut self, _obj_id: u32, m: pb::ElectionSetPledgeNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.lord.on_set_pledge(&m, seq, frame);
    }

    fn on_election_begin_vote(&mut self, _obj_id: u32, m: pb::ElectionBeginVote) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.lord.on_begin_vote(&m, seq, frame);
    }

    fn on_election_inc_vote_ntf(&mut self, _obj_id: u32, m: pb::ElectionIncVoteNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.lord.on_inc_vote(&m, seq, frame);
    }

    fn on_election_end_vote(&mut self, _obj_id: u32, m: pb::ElectionEndVote) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.lord.on_end_vote(&m, seq, frame);
    }

    fn on_l_event_create_ntf(&mut self, _obj_id: u32, m: pb::LEventCreateNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.lord.on_event_create(&m, seq, frame);
    }

    fn on_l_event_initialize(&mut self, _obj_id: u32, _m: pb::LEventInitialize) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.lord.on_event_initialize(seq, frame);
    }

    fn on_l_event_tick(&mut self, _obj_id: u32, m: pb::LEventTick) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.lord.on_event_tick(&m, seq, frame);
    }

    fn on_lord_skill_tick(&mut self, _obj_id: u32, m: pb::LordSkillTick) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.lord.on_skill_tick(&m, seq, frame);
    }

    fn on_lord_skill_use_ntf(&mut self, _obj_id: u32, m: pb::LordSkillUseNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.lord.on_skill_use(&m, seq, frame);
    }

    fn on_secret_room_mng_state(&mut self, _obj_id: u32, m: pb::SecretRoomMngState) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.secret_room.on_state(&m, seq, frame);
    }

    fn on_secret_room_tender_open_wnd_ntf(
        &mut self,
        _obj_id: u32,
        m: pb::SecretRoomTenderOpenWndNtf,
    ) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.secret_room.on_tender_window(&m, seq, frame);
    }

    fn on_secret_room_tender_view_ntf(&mut self, _obj_id: u32, m: pb::SecretRoomTenderViewNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.secret_room.on_tender_view(&m, seq, frame);
    }

    fn on_secret_room_line_up_open_wnd_ntf(
        &mut self,
        _obj_id: u32,
        m: pb::SecretRoomLineUpOpenWndNtf,
    ) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.secret_room.on_lineup_window(&m, seq, frame);
    }

    fn on_secret_room_info(&mut self, _obj_id: u32, m: pb::SecretRoomInfo) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.secret_room.on_info(&m, seq, frame);
    }

    fn on_quiz_state(&mut self, _obj_id: u32, m: pb::QuizState) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.quiz.on_state(&m, seq, frame);
    }

    fn on_quiz_message(&mut self, _obj_id: u32, m: pb::QuizMessage) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.quiz.on_message(&m, seq, frame);
    }

    fn on_quiz_question(&mut self, _obj_id: u32, m: pb::QuizQuestion) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.quiz.on_question(&m, seq, frame);
    }

    fn on_quiz_notice(&mut self, _obj_id: u32, m: pb::QuizNotice) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.quiz.on_notice(&m, seq, frame);
    }

    // ---- the messenger and the player data (task tests-m6) --------------------------------------------------------------------

    fn on_add_friend_game_join(&mut self, _obj_id: u32, m: pb::AddFriendGameJoin) {
        self.fight.stamp();
        self.messenger.on_game_join(&m);
    }

    fn on_add_friend_request_ntf(&mut self, _obj_id: u32, m: pb::AddFriendRequestNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.messenger.on_request(&m, seq, frame);
    }

    fn on_add_friend_name_request_ntf(&mut self, _obj_id: u32, m: pb::AddFriendNameRequestNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.messenger.on_name_request(&m, seq, frame);
    }

    fn on_add_friend_cancel_ntf(&mut self, _obj_id: u32, _m: pb::AddFriendCancelNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.messenger.on_cancel(seq, frame);
    }

    fn on_add_friend_name_not_found(&mut self, _obj_id: u32, m: pb::AddFriendNameNotFound) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.messenger.on_not_found(&m, seq, frame);
    }

    fn on_add_friend_error(&mut self, _obj_id: u32, m: pb::AddFriendError) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.messenger.on_error(&m, seq, frame);
    }

    fn on_add_friend_ntf(&mut self, _obj_id: u32, m: pb::AddFriendNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.messenger.on_added(&m, seq, frame);
    }

    fn on_set_friend_state_ntf(&mut self, _obj_id: u32, m: pb::SetFriendStateNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.messenger.on_state(m.id_player, m.state, seq, frame);
    }

    fn on_one_friend_state(&mut self, _obj_id: u32, m: pb::OneFriendState) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.messenger.on_state(m.id_player, m.state, seq, frame);
    }

    fn on_friend_intercept_state_ntf(&mut self, _obj_id: u32, m: pb::FriendInterceptStateNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        let me = self.me.id_player;
        self.messenger.on_intercept(&m, me, seq, frame);
    }

    fn on_friend_no_intercept(&mut self, _obj_id: u32, m: pb::FriendNoIntercept) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.messenger.on_no_intercept(&m, seq, frame);
    }

    fn on_remove_friend_ntf(&mut self, _obj_id: u32, m: pb::RemoveFriendNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.messenger.on_removed(&m, seq, frame);
    }

    fn on_remove_friend_state(&mut self, _obj_id: u32, m: pb::RemoveFriendState) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.messenger.on_removed_by(&m, seq, frame);
    }

    fn on_add_friend_join(&mut self, _obj_id: u32, m: pb::AddFriendJoin) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.messenger.on_join(&m, seq, frame);
    }

    fn on_add_friend_logout(&mut self, _obj_id: u32, m: pb::AddFriendLogout) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.messenger.on_logout(&m, seq, frame);
    }

    fn on_get_friend_state_ntf(&mut self, _obj_id: u32, m: pb::GetFriendStateNtf) {
        let seq = self.fight.stamp();
        self.messenger.on_friend_states(&m, seq);
    }

    fn on_tag(&mut self, _obj_id: u32, m: pb::Tag) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.messenger.on_tag(&m, seq, frame);
    }

    fn on_insert_tag_result(&mut self, _obj_id: u32, m: pb::InsertTagResult) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.messenger.on_tag_result(&m, seq, frame);
    }

    fn on_summon(&mut self, _obj_id: u32, m: pb::Summon) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.messenger.on_summon(&m, seq, frame);
    }

    fn on_query_player_data_ntf(&mut self, _obj_id: u32, m: pb::QueryPlayerDataNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.playerdata.on_query(&m, seq, frame);
    }

    fn on_update_player_data(&mut self, _obj_id: u32, m: pb::UpdatePlayerData) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.playerdata.on_update(&m, seq, frame);
    }

    fn on_presence_logout(&mut self, _obj_id: u32, m: pb::PresenceLogout) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.playerdata.on_logout(&m, seq, frame);
    }

    fn on_query_set_player_name_ntf(&mut self, _obj_id: u32, m: pb::QuerySetPlayerNameNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.playerdata.on_rename(&m, seq, frame);
    }

    // ---- couples, campus, honor, cheering (task tests-m6) ----------------------------------------------------------------------

    fn on_couple_ntf(&mut self, _obj_id: u32, m: pb::CoupleNtf) {
        self.fight.stamp();
        self.relation.on_couple(&m);
    }

    fn on_propose_result(&mut self, _obj_id: u32, m: pb::ProposeResult) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.relation.on_propose(&m, seq, frame);
    }

    fn on_couple_result(&mut self, _obj_id: u32, m: pb::CoupleResult) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        let me = self.me.id_player;
        self.relation.on_couple_result(&m, me, seq, frame);
    }

    fn on_decouple_result(&mut self, _obj_id: u32, _m: pb::DecoupleResult) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.relation.on_decouple(seq, frame);
    }

    fn on_add_couple_experience(&mut self, _obj_id: u32, m: pb::AddCoupleExperience) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.relation.on_couple_exp(&m, seq, frame);
    }

    fn on_campus_invite_ntf(&mut self, _obj_id: u32, m: pb::CampusInviteNtf) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.relation.on_campus_invite(&m, seq, frame);
    }

    fn on_campus_update(&mut self, _obj_id: u32, m: pb::CampusUpdate) {
        self.fight.stamp();
        self.relation.on_campus(&m);
    }

    fn on_campus_remove(&mut self, _obj_id: u32, m: pb::CampusRemove) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.relation.on_campus_remove(&m, seq, frame);
    }

    fn on_campus_update_point(&mut self, _obj_id: u32, m: pb::CampusUpdatePoint) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.relation.on_campus_point(&m, seq, frame);
    }

    fn on_honor_list_ack(&mut self, _obj_id: u32, m: pb::HonorListAck) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.relation.on_honor_list(&m, seq, frame);
    }

    fn on_honor_change_ack(&mut self, obj_id: u32, m: pb::HonorChangeAck) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.relation.on_honor_change(obj_id, &m, seq, frame);
    }

    fn on_set_cheer_param(&mut self, _obj_id: u32, m: pb::SetCheerParam) {
        let (seq, frame) = (self.fight.stamp(), self.world.sim.frame());
        self.relation.on_cheer(&m, seq, frame);
    }
}

impl Bot {
    /// A `SET_CLOCK` for the sim when the estimate moved by a whole frame.
    pub(crate) fn add_clock_sample(
        &mut self,
        echo: u32,
        server_frame: u64,
        perf: Option<(f64, f64)>,
    ) {
        let now = self.world.sim.frame() as u32; // BOUNDS: the wire carries the low 32 bits of the frame
        self.clock.add_sample(crate::bot::clock::ClockSample {
            client_frame_echo: echo,
            client_frame_now: now,
            server_frame,
            perf_ms: perf,
        });
        let off = self.clock.offset_frames();
        if off != self.world.sim.clock_offset() {
            let _ = self.world.sim.submit(Cmd::SetClock(off));
        }
    }
}

/// `PUT /admin/api/accounts/{name}/authority` (`level` is `gm1`, `gm2`, ..., `admin`).
pub async fn set_authority(
    addr: SocketAddr,
    admin_token: &str,
    name: &str,
    level: &str,
) -> Result<()> {
    let body = serde_json::json!({ "level": level, "by": "flyff-bot" }).to_string();
    let auth = format!("Bearer {admin_token}");
    let path = format!("/admin/api/accounts/{name}/authority");
    let resp = tokio::task::spawn_blocking(move || {
        crate::http::json_request("PUT", addr, &path, &body, &[("Authorization", &auth)])
    })
    .await??;
    anyhow::ensure!(
        resp.status == 200,
        "PUT authority: HTTP {}: {}",
        resp.status,
        resp.text()
    );
    Ok(())
}

/// The socket address of `http://host:port` (or `ws://host:port/ws`).
pub fn parse_base(base_url: &str) -> Result<SocketAddr, BotErrorKind> {
    super::parse_addr(base_url)
}

/// `POST /admin/api/kick {account}`: the server closes the session of `account` (a `Kick` reaches the bot).
pub async fn kick_account(addr: SocketAddr, admin_token: &str, account: &str) -> Result<()> {
    let body = serde_json::json!({ "account": account, "reason": "flyff-bot test" }).to_string();
    let auth = format!("Bearer {admin_token}");
    let resp = http_post_json(addr, "/admin/api/kick", &body, &[("Authorization", &auth)]).await?;
    anyhow::ensure!(
        resp.status == 200,
        "POST kick: HTTP {}: {}",
        resp.status,
        resp.text()
    );
    Ok(())
}

/// `POST /admin/api/console {line}` with the bearer token of `data/admin.token`: one console / game-master line (`as <character> /ci 2800 5`, `as <character>
/// /gg 1000`, `as <character> /te 1 6958 3200`) run as the administrator on behalf of an online character, without touching the account's authority. The
/// answer's JSON (`{lines, result}`) is returned; a status other than 200 is an error.
pub async fn admin_console(
    addr: SocketAddr,
    admin_token: &str,
    line: &str,
) -> Result<serde_json::Value> {
    let body = serde_json::json!({ "line": line }).to_string();
    let auth = format!("Bearer {admin_token}");
    let resp = http_post_json(
        addr,
        "/admin/api/console",
        &body,
        &[("Authorization", &auth)],
    )
    .await?;
    anyhow::ensure!(
        resp.status == 200,
        "console line {line:?}: HTTP {}: {}",
        resp.status,
        resp.text()
    );
    serde_json::from_slice(&resp.body)
        .map_err(|e| anyhow::anyhow!("console line {line:?}: the answer is not JSON ({e})"))
}

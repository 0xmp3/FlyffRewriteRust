//! The EXP box (`CI_EXPBOX`; `CreateExpBox`, src:WORLDSERVER/DPSrvr.cpp:9970-10033, `CCommonCtrl::Process`,
//! src:_Common/CommonCtrl.cpp:337-370): a death that cost EXP leaves a box where the character died; its owner gets
//! 30 % of the loss back by opening it.
//!
//! * **When:** at the lodestar revival (DPSrvr.cpp:1074) and when a dead character leaves (User.cpp:4006), only when EXP
//!   was lost (an exempt death, no EXP or a Scroll of Blessing leaves none).
//! * **What:** `(i64)(loss * 0.3f)`, for its owner only, 10 s to open (`arrival`, `UA_PLAYER_ID`), gone after 30 minutes.
//!   In memory: a server restart loses it.
//! * **Versions:** before v9. The V15 source has the v9 `return NULL` commented out (`__S_9_ADD`); the January 2006 data and
//!   the v5 source lack the box, players remember it and a video of about 2006 shows it (profiles/v6/README.md).

use super::{CI_EXPBOX, Ctrl, UA_PLAYER_ID};
use crate::chat::ingress::notice;
use crate::ctx::{GameCtx, PlayerRef, Services};
use crate::outbox::Audience;
use crate::stats::progression::{ExpGrant, grant_experience};
use flyff_common::defs::obj::XI_SYS_EXCHAN01;
use flyff_common::defs::text::{TID_GAME_EXPBOX_EAT, TID_GAME_EXPBOX_INFO_MSG};
use flyff_common::math::Vec3;
use flyff_common::{GameMs, LayerId, WorldId};
use flyff_data::worlds::CtrlElemDef;
use flyff_db::audit::ev;
use flyff_proto::pb;
use serde_json::json;

/// `m_dwDelete`: the box stays 30 minutes.
pub const LIFETIME_MS: u64 = 30 * 60 * 1000;
/// The part of the lost EXP in the box.
pub const PART: f32 = 0.3;

/// The place of a death, taken before the revival moves the character.
#[derive(Clone, Copy, Debug)]
pub struct DeathPlace {
    world: WorldId,
    layer: LayerId,
    pos: Vec3,
    exp: i64,
}

/// What [`create`] needs of the dead character before its penalty is paid.
pub fn before_penalty(ctx: &GameCtx<'_>, who: PlayerRef) -> Option<DeathPlace> {
    let m = ctx.worlds.player(who.0)?;
    Some(DeathPlace {
        world: m.core.world,
        layer: m.core.layer,
        pos: m.core.pos,
        exp: m.player()?.progression.exp,
    })
}

/// The EXP in the box after a loss.
pub fn contents(lost: i64) -> i64 {
    (lost as f32 * PART) as i64
}

/// `CreateExpBox`, after the penalty: the loss is what the penalty really took (the level never goes down).
pub fn create(ctx: &mut GameCtx<'_>, who: PlayerRef, death: Option<DeathPlace>) {
    let Some(d) = death else { return };
    // the v6 death (`gameplay.v6_death`, or before v9: `early::has_exp_box`)
    if !flyff_rules::v6::V6Systems::from_config(&ctx.cfg.rules).death {
        return;
    }
    let Some((exp, owner, name)) = ctx.worlds.player(who.0).and_then(|m| {
        let p = m.player()?;
        Some((
            p.progression.exp,
            p.ident.character_id,
            p.ident.name.to_string(),
        ))
    }) else {
        return;
    };
    let lost = d.exp.saturating_sub(exp);
    if lost <= 0 || ctx.data.ctrls.get(CI_EXPBOX).is_none() {
        return;
    }
    let elem = CtrlElemDef {
        set: UA_PLAYER_ID,
        ..CtrlElemDef::default()
    };
    let mut c = Ctrl::new(CI_EXPBOX, d.pos, 0.0, elem, false);
    c.exp_player = Some(owner);
    c.exp_name = name;
    c.exp = contents(lost);
    c.delete_at = Some(GameMs(ctx.clock.game_ms.0.saturating_add(LIFETIME_MS)));
    let part = c.exp;
    if let Err(e) = ctx.worlds.spawn_ctrl(d.world, d.layer, c) {
        tracing::warn!(player = who.0.0, ?e, "the EXP box could not be placed");
        return;
    }
    notice::defined(ctx, who, TID_GAME_EXPBOX_INFO_MSG, Vec::new());
    crate::audit::emit_for(
        ctx,
        who,
        ev::EXP_BOX_CREATE,
        json!({ "exp": part, "lost": lost }),
    );
}

/// Pays the boxes the world phase opened (`AddExperience(m_nExpBox, TRUE, FALSE)`, the effect and the text).
pub fn drain(svc: &mut Services, ctx: &mut GameCtx<'_>) {
    for (player, exp) in std::mem::take(&mut ctx.worlds.exp_boxes_opened) {
        let who = PlayerRef(player);
        if grant_experience(
            svc,
            ctx,
            who,
            ExpGrant::reward(exp, false),
            Default::default(),
        )
        .is_none()
        {
            continue;
        }
        ctx.broadcast(
            Some(svc),
            player,
            Audience::NearInclSelf,
            pb::CreateSfxObj {
                sfx_id: XI_SYS_EXCHAN01,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                flag: false,
            },
        );
        notice::defined(ctx, who, TID_GAME_EXPBOX_EAT, Vec::new());
        crate::audit::emit_for(ctx, who, ev::EXP_BOX_TAKE, json!({ "exp": exp }));
    }
}

/// The owner's name and the time left of an EXP box (`EXPBOXINFO`: the client asked for it, here it comes with the spawn).
pub fn info(c: &Ctrl, now: GameMs) -> (String, u32) {
    if c.exp_player.is_none() {
        return (String::new(), 0);
    }
    let left = c.delete_at.map_or(0, |t| t.0.saturating_sub(now.0));
    (c.exp_name.clone(), u32::try_from(left).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thirty_percent() {
        assert_eq!(contents(1000), 300);
        assert_eq!(contents(0), 0);
        assert_eq!(contents(3), 0);
    }
}

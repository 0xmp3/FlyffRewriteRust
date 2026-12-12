//! The old collecting (`__XCOLLECT0705`, v5 src:WORLDSERVER/userlux.cpp; the v6 system `gameplay.v6_collecting`, always before v7;
//! beside V15's collecting of the parent module): the supplements come out of a killed catcher
//! (`RANK_MATERIAL`: MineCatcher, EronsCatcher, KrasecCatcher, GuruCatcher). The v11 collecting of the parent module shares only the name.
//!
//! * **The corpse** stays for the mover's `dwHoldingTime` (180 s) or until its `dwMaterialAmount` (2000) is gone ([`on_died`], [`tick`]).
//!   For the first 40 s only the killer and the killer's party may collect (`TID_COLLECT_ERROROTHER`); when the killer is gone, anybody.
//! * **`DoCollectReq`** ([`on_request`]): a standing player with one of the four collectors (`IK3_COLLECTER`) in the hand enters
//!   `OBJSTA_COLLECT` (`SendActMsg{OBJMSG_COLLECT, 1}` to everybody around; unlike v11's collector the player can still walk, which
//!   ends it: the sim does that on every machine). FIX: the server checks the distance (the client walked to 3 m), and it begins once the
//!   character stands on the server too (the request comes with the last step).
//! * **Every second** the tool adds `dwLoadingTime` (20) and takes it from the corpse; at `dwShellQuantity` (50, 40, 30 or 20 by tool) one
//!   `dwSourceMaterial` comes into the bag, the rest is carried on, and the corpse shrinks (`SetScale`). It ends when the corpse is empty
//!   (`TID_COLLECT_EMPTY`) or gone, when the tool is taken off, or by walking. FIX: a full bag ends it with `TID_GAME_LACKSPACE` (the
//!   original lost the supplement without a word).

use crate::combat::SimFx;
use crate::combat::hooks::KillCtx;
use crate::ctx::{GameCtx, PlayerRef, Services};
use crate::follow::Followup;
use crate::item::fx::Fx;
use crate::item::model::Item;
use crate::item::ops::{ItemOrigin, core as ops};
use crate::mover::Mover;
use flyff_common::defs::attribute::RANK_MATERIAL;
use flyff_common::defs::itemkind::IK3_COLLECTER;
use flyff_common::defs::neuz::PARTS_RWEAPON;
use flyff_common::defs::text::{TID_COLLECT_EMPTY, TID_COLLECT_ERROROTHER, TID_GAME_LACKSPACE};
use flyff_common::{GameMs, ObjId};
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use flyff_proto::pb;
use flyff_sim::types::OBJMSG_COLLECT;
use std::collections::BTreeMap;

/// `PROCESS_COUNT * 40`: the killer's right to the corpse, in milliseconds.
const OWN_MS: u64 = 40_000;
/// How often a collector takes from the corpse, in milliseconds.
const STEP_MS: u64 = 1_000;
/// How long a request waits for the character to stand, in milliseconds.
const ARRIVE_MS: u64 = 2_000;
/// Right after the start the client's last movement report, made before it knew, still says "standing" and the server adopts it: for
/// so long the collecting is taken up again, in milliseconds (a walk ends it all the same).
const SETTLE_MS: u64 = 1_500;
/// The walk of the client ends 3 m from the corpse; the server allows for the last step.
const RANGE: f32 = 5.0;
/// `p1` of `OBJMSG_COLLECT`: the old collecting starts / ends (0 is v11's).
pub const ACT_START: i32 = 1;
/// See [`ACT_START`].
pub const ACT_STOP: i32 = 2;

/// A catcher's corpse.
#[derive(Clone, Copy, Debug)]
pub struct Corpse {
    /// `m_nResource`: what is left.
    left: i32,
    /// `m_idCollecter`: the killer.
    killer: ObjId,
    /// `m_nCollectOwnCnt`: until then it is the killer's.
    owned_until: GameMs,
    /// `m_nDeadCnt`: then it disappears.
    gone_at: GameMs,
}

/// The corpses that can be collected, by object id (`Services.items`).
pub type Corpses = BTreeMap<ObjId, Corpse>;

/// What a player is taking from (`m_idTargetCollect`, `m_nCollect`, `m_tmCollect`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Taking {
    /// The corpse.
    target: ObjId,
    /// The units since the last supplement.
    amount: i32,
    /// The next step; while `waiting` the moment the request is given up.
    next: GameMs,
    /// Accepted, but the character still walks on the server (the client sends the request when it arrives).
    waiting: bool,
    /// When it began.
    began: GameMs,
}

/// The old collecting works on this server (`V6Systems::collecting`: `gameplay.v6_collecting`, always before v7).
pub fn active(svc: &Services) -> bool {
    svc.stats.core().cfg.v6.collecting
}

/// The collector in the right hand: one of the four 2006 tools (V15's own collector, also `IK3_COLLECTER`, belongs to
/// V15's collecting, which runs beside this one).
fn tool<'a>(m: &Mover, data: &'a GameData) -> Option<&'a ItemProp> {
    let it = m.player()?.items.inventory.get_equip(PARTS_RWEAPON)?;
    data.item(it.item_id)
        .filter(|p| p.item_kind3 == IK3_COLLECTER && flyff_data::v6_collect::TOOLS.contains(&p.id))
}

/// The death of a mover (`OBJMSG_DIE` of a material monster).
pub fn on_died(svc: &mut Services, ctx: &mut GameCtx<'_>, k: &KillCtx) {
    if !active(svc) {
        return;
    }
    let Some(prop) = ctx
        .worlds
        .mover(k.victim)
        .filter(|m| !m.is_player())
        .and_then(|m| ctx.data.mover(m.prop_id()))
        .filter(|p| p.class == RANK_MATERIAL)
    else {
        return;
    };
    let now = ctx.clock.game_ms;
    svc.items.corpses.insert(
        k.victim,
        Corpse {
            left: i32::try_from(prop.material_amount).unwrap_or(0),
            killer: k.attacker,
            owned_until: GameMs(now.0 + OWN_MS),
            gone_at: GameMs(now.0 + u64::from(prop.holding_time.min(600_000))),
        },
    );
}

/// `CUser::DoCollect`: may `who` take from the corpse of `killer`?
fn allowed(svc: &Services, ctx: &GameCtx<'_>, who: PlayerRef, c: &Corpse) -> bool {
    if ctx.clock.game_ms.0 >= c.owned_until.0
        || c.killer == who.0
        || ctx.worlds.mover(c.killer).is_none()
    {
        return true;
    }
    let party = |p: ObjId| {
        crate::social::party::handlers::party_of_player(svc, ctx, PlayerRef(p)).map(|r| r.id)
    };
    party(who.0).is_some_and(|mine| party(c.killer) == Some(mine))
}

fn message(start: bool) -> pb::SendActMsg {
    pb::SendActMsg {
        obj_msg: OBJMSG_COLLECT as i32,
        is_fly: false,
        p1: if start { ACT_START } else { ACT_STOP },
        p2: 0,
        p3: 0,
    }
}

fn act(m: &Mover, start: bool, fx: &mut Fx) {
    fx.then(Followup::Sim {
        mover: m.id(),
        fx: SimFx::EarlyCollect { start },
    });
    fx.out.near(message(start));
}

/// The start again for the server and the viewers; the player's own client is collecting already.
fn resume(m: &Mover, fx: &mut Fx) {
    fx.then(Followup::Sim {
        mover: m.id(),
        fx: SimFx::EarlyCollect { start: true },
    });
    fx.out.near_excl(message(true));
}

/// `DoCollectReq`.
pub fn on_request(
    svc: &mut Services,
    ctx: &mut GameCtx<'_>,
    who: PlayerRef,
    msg: &pb::DoCollectReq,
) {
    if !active(svc) {
        return;
    }
    let target = ObjId(msg.target);
    let Some(c) = svc.items.corpses.get(&target).copied() else {
        return;
    };
    let (Some(m), Some(t)) = (ctx.worlds.player(who.0), ctx.worlds.mover(target)) else {
        return;
    };
    let st = m.sim.act.state;
    let radius = |m: &Mover| flyff_sim::bounds::radius(&m.sim.params.bounds, m.sim.params.scale);
    let reach = RANGE + radius(m) + radius(t);
    let ready = m.core.world == t.core.world
        && m.core.layer == t.core.layer
        && (m.core.pos - t.core.pos).length_squared() < reach * reach
        && m.mv.disguise.is_none()
        && tool(m, ctx.data).is_some()
        && !m.sim.act.flags.fly()
        && !m.sim.act.flags.sit()
        && !(st.is_die() || st.is_action() || st.is_act_jump() || st.is_act_attack())
        && !st.is_act_damage()
        && c.left > 0;
    if !ready {
        return;
    }
    let mut fx = Fx::new();
    if allowed(svc, ctx, who, &c) {
        let next = GameMs(ctx.clock.game_ms.0 + ARRIVE_MS);
        if let Some(p) = ctx.worlds.player_mut(who.0).and_then(Mover::player_mut) {
            p.items.collect.taking = Some(Taking {
                target,
                amount: 0,
                next,
                waiting: true,
                began: ctx.clock.game_ms,
            });
        }
    } else {
        fx.text(TID_COLLECT_ERROROTHER);
    }
    fx.flush(svc, ctx, who);
}

/// One tick: the corpses, then the players who collect.
pub fn tick(svc: &mut Services, ctx: &mut GameCtx<'_>) {
    let now = ctx.clock.game_ms;
    let players: Vec<_> = ctx.sessions.iter().map(|e| e.player).collect();
    for id in players {
        step(svc, ctx, PlayerRef(id), now);
    }
    svc.items.corpses.retain(|id, c| {
        let Some(m) = ctx.worlds.mover_mut(*id) else {
            return false;
        };
        let stays = c.left > 0 && now.0 < c.gone_at.0;
        // the sim's corpse counter (frames) is held up while there is something to take, then it runs out
        m.sim.act.dead_cnt = if stays { 180 } else { 1 };
        stays
    });
}

/// `CUser::OnActCollecting` and the end of `OBJSTA_COLLECT`.
fn step(svc: &mut Services, ctx: &mut GameCtx<'_>, who: PlayerRef, now: GameMs) {
    let Some(m) = ctx.worlds.player(who.0) else {
        return;
    };
    let Some(taking) = m.player().and_then(|p| p.items.collect.taking) else {
        return;
    };
    let mut fx = Fx::new();
    if taking.waiting {
        let moving = m.sim.act.state.is_move();
        let Some(m) = ctx.worlds.player_mut(who.0) else {
            return;
        };
        let begins = !moving && now.0 < taking.next.0;
        if let Some(p) = m.player_mut()
            && (begins || now.0 >= taking.next.0)
        {
            p.items.collect.taking = begins.then_some(Taking {
                next: GameMs(now.0 + STEP_MS),
                waiting: false,
                began: now,
                ..taking
            });
        }
        if begins {
            act(m, true, &mut fx);
        }
        return fx.flush(svc, ctx, who);
    }
    if !super::is_collecting(m) && now.0 < taking.began.0 + SETTLE_MS {
        let st = m.sim.act.state;
        if !(st.is_move() || st.is_die() || st.is_action() || st.is_act_damage()) {
            if let Some(m) = ctx.worlds.player_mut(who.0) {
                resume(m, &mut fx);
            }
            return fx.flush(svc, ctx, who);
        }
    }
    let mut end = !super::is_collecting(m);
    // the state is gone (walked, died, stunned): everybody's sim did the same
    let silent = end;
    let hand = tool(m, ctx.data).map(|p| (p.loading_time as i32, p.shell_quantity)); // BOUNDS: 20
    if !end && !svc.items.corpses.contains_key(&taking.target) {
        // somebody else took the last of it, or its time is over
        fx.text(TID_COLLECT_EMPTY);
        end = true;
    }
    end |= hand.is_none();
    if !end && now.0 < taking.next.0 {
        return;
    }
    let mut taking = taking;
    if let Some((speed, full)) = hand.filter(|_| !end) {
        taking.next = GameMs(now.0 + STEP_MS);
        let left = match svc.items.corpses.get_mut(&taking.target) {
            Some(c) => {
                // FIX: no more than there is (the original always added the full speed)
                let take = speed.min(c.left);
                taking.amount += take;
                c.left -= take;
                c.left
            }
            None => 0,
        };
        if taking.amount >= full.max(1) {
            taking.amount -= full.max(1);
            if !give(svc, ctx, who, taking.target, &mut fx) {
                fx.text(TID_GAME_LACKSPACE);
                end = true;
            }
            shrink(ctx, taking.target, left);
        }
        if left == 0 {
            fx.text(TID_COLLECT_EMPTY);
            end = true;
        }
    }
    if let Some(m) = ctx.worlds.player_mut(who.0) {
        if let Some(p) = m.player_mut() {
            p.items.collect.taking = (!end).then_some(taking);
        }
        if end && !silent {
            act(m, false, &mut fx);
        }
    }
    fx.flush(svc, ctx, who);
}

/// One supplement (`dwSourceMaterial`) into the bag; `false` when it does not fit.
fn give(
    svc: &mut Services,
    ctx: &mut GameCtx<'_>,
    who: PlayerRef,
    target: ObjId,
    fx: &mut Fx,
) -> bool {
    let Some(item) = ctx
        .worlds
        .mover(target)
        .and_then(|t| ctx.data.mover(t.prop_id()))
        .map(|p| p.source_material)
        .filter(|i| *i != 0 && *i != u32::MAX)
    else {
        return true;
    };
    let core = svc.items.handle();
    let env = core.env(ctx.clock.unix_ms.to_unix_time());
    let mut serials = crate::item::ops::CtxSerials::new(&mut svc.serials, ctx.persist, ctx.tickets);
    let Some(m) = ctx.worlds.player_mut(who.0) else {
        return false;
    };
    ops::create_item(
        m,
        &env,
        &mut serials,
        Item::new(item, 1),
        ItemOrigin::Collect,
        fx,
    )
    .is_ok()
}

/// `__X0811`: the corpse is as large as what is left of it.
fn shrink(ctx: &mut GameCtx<'_>, target: ObjId, left: i32) {
    let Some(t) = ctx.worlds.mover_mut(target) else {
        return;
    };
    let Some(prop) = ctx.data.mover(t.prop_id()) else {
        return;
    };
    let factor = (left as f32 / prop.material_amount.max(1) as f32).min(1.0);
    let scale = crate::mover::model_scale(ctx.data, t.prop_id()) * factor;
    t.core.scale = scale;
    t.sim.params.scale = scale;
    let mut out = crate::stats::out::Out::new();
    out.near(pb::SetScale { factor });
    out.flush(ctx, target);
}

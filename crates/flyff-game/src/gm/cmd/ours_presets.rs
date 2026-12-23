//! ours: `/preset <name>` and `/kit <name>` (notes/harness-basics-plan.md, step 3): a character state
//! or an item set from `content/presets.toml` (crate `ours-presets`, compiled in), applied in ONE command, so in one
//! tick: each step runs upstream's own command (`/level`, `/stat`, `/skilllevelAll`, `/getgold`, `/createitem`,
//! `/BeginQuest`, `/EndQuest`, `/teleport`) through the normal dispatch; worn gear is created and put on with the
//! equip code of `DoEquipReq`. Defines (`II_...`, `QUEST_...`) are resolved against the loaded data. The first step
//! that fails fails the line and names the step. Without a name, the command lists what exists.
//!
//! The commands the server runs for a playerbot are in [`bot_commands`].

use crate::gm::{
    CmdArgs, CmdCtx, CmdDone, CmdError, CmdResult, CmdSide, CmdStatus, CommandSpec, Dec,
    DispatchOutcome, dispatch_line,
};
use crate::item::container::StorageId;
use flyff_common::gm::Authority;
use ours_presets::{Presets, Step};
use std::sync::{Arc, OnceLock};

pub mod bot_commands;

/// Our rows, appended to upstream's table by [`with_ours`].
pub static OURS: [CommandSpec; 5] = [
    CommandSpec {
        row: 0,
        name: "preset",
        aliases: &[],
        min_auth: Authority::ADMINISTRATOR,
        side: CmdSide::Server,
        status: CmdStatus::Port,
        dec: Dec::New,
        needs_self: true,
        item_ok: false,
        usage: "[name]",
        help: "ours: set yourself to a preset (job, level, stats, skills, gold, kits, gear, quests, place) in one go; \
               without a name, the list",
        milestone: 0,
        handler: Some(preset),
    },
    CommandSpec {
        row: 0,
        name: "kit",
        aliases: &[],
        min_auth: Authority::ADMINISTRATOR,
        side: CmdSide::Server,
        status: CmdStatus::Port,
        dec: Dec::New,
        needs_self: true,
        item_ok: false,
        usage: "[name]",
        help: "ours: give yourself a kit (a set of items); without a name, the list",
        milestone: 0,
        handler: Some(kit),
    },
    bot_commands::NPC_JOB,
    bot_commands::EXP_CEILING,
    bot_commands::GIVE_EXP,
];

/// Upstream's table plus [`OURS`] (the registry hook in `gm/mod.rs`).
pub fn with_ours(base: &'static [CommandSpec]) -> &'static [CommandSpec] {
    static ALL: OnceLock<Vec<CommandSpec>> = OnceLock::new();
    ALL.get_or_init(|| base.iter().chain(OURS.iter()).copied().collect())
        .as_slice()
}

fn presets() -> Result<&'static Presets, CmdError> {
    ours_presets::builtin().map_err(CmdError::Internal)
}

/// `/preset [name]`.
pub fn preset(cx: &mut CmdCtx<'_, '_>, args: &mut CmdArgs<'_>) -> CmdResult {
    let p = presets()?;
    let name = args.token().to_owned();
    if name.is_empty() {
        for (n, v) in &p.preset {
            cx.out.chat_text(format!("{n}: {}", v.help));
        }
        return Ok(CmdDone::default());
    }
    let steps = p.preset_steps(&name).map_err(CmdError::Refused)?;
    run(cx, &steps)?;
    cx.out
        .text(format!("preset {name} applied ({} steps)", steps.len()));
    Ok(CmdDone::on(name))
}

/// `/kit [name]`.
pub fn kit(cx: &mut CmdCtx<'_, '_>, args: &mut CmdArgs<'_>) -> CmdResult {
    let p = presets()?;
    let name = args.token().to_owned();
    if name.is_empty() {
        for (n, v) in &p.kit {
            cx.out.chat_text(format!("{n}: {}", v.help));
        }
        return Ok(CmdDone::default());
    }
    let steps = p.kit_steps(&name).map_err(CmdError::Refused)?;
    run(cx, &steps)?;
    cx.out
        .text(format!("kit {name} given ({} items)", steps.len()));
    Ok(CmdDone::on(name))
}

/// The id of define `name` in the loaded data.
fn define(cx: &CmdCtx<'_, '_>, name: &str) -> Result<u32, CmdError> {
    cx.ctx
        .data
        .defines
        .value_u32(name)
        .ok_or_else(|| CmdError::Refused(format!("no define {name} in the loaded data")))
}

/// Runs the steps in order; the first that fails ends the line.
fn run(cx: &mut CmdCtx<'_, '_>, steps: &[Step]) -> Result<(), CmdError> {
    for step in steps {
        match step {
            Step::Line(l) => line(cx, l)?,
            Step::Item { item, count } => {
                let id = define(cx, item)?;
                line(cx, &format!("/createitem {id} {count}"))?;
            }
            Step::Wear(item) => {
                let id = define(cx, item)?;
                wear(cx, id, item)?;
            }
            Step::Starter => starter(cx)?,
            Step::BeginQuest(q) => {
                let id = define(cx, q)?;
                line(cx, &format!("/BeginQuest {id}"))?;
            }
            Step::EndQuest(q) => {
                let id = define(cx, q)?;
                line(cx, &format!("/EndQuest {id}"))?;
            }
        }
    }
    Ok(())
}

/// One GM line through the normal dispatch, as the same issuer; its failure (the B89 result) is this step's.
fn line(cx: &mut CmdCtx<'_, '_>, l: &str) -> Result<(), CmdError> {
    let reg = Arc::clone(&cx.svc.gm.registry);
    let before = cx.out.lines.len();
    cx.out.ours_failed = None;
    let outcome = dispatch_line(cx, &reg, l);
    let failed = cx.out.ours_failed.take();
    if outcome == DispatchOutcome::NotACommand || failed.is_some() {
        let said: Vec<String> = cx.out.lines[before..]
            .iter()
            .map(|o| o.render(&cx.ctx.data.texts))
            .collect();
        return Err(CmdError::Refused(format!(
            "{l}: {} {}",
            failed.unwrap_or("unknown"),
            said.join(" / ")
        )));
    }
    Ok(())
}

/// The storage ids of item `id` in the bag (not worn).
fn in_bag(cx: &CmdCtx<'_, '_>, who: crate::ctx::PlayerRef, id: u32) -> Vec<StorageId> {
    let Some(p) = cx.ctx.worlds.player(who.0).and_then(|m| m.player()) else {
        return Vec::new();
    };
    let inv = &p.items.inventory;
    (0..inv.index_num())
        .filter_map(|slot| inv.obj_at_slot(slot))
        .filter(|&s| inv.get_at_id(s).is_some_and(|it| it.item_id == id))
        .collect()
}

/// The new-character starter kit: upstream's template (the embedded default resolved against the loaded data,
/// what a new character gets when the home has no `new_character.toml` override; an override is not read here),
/// the gear of the character's sex worn, the bag items given.
fn starter(cx: &mut CmdCtx<'_, '_>) -> Result<(), CmdError> {
    let who = cx.self_player.ok_or(CmdError::NeedsSelf)?;
    let t = crate::persist::new_character::NewCharacterTemplate::load(None, cx.ctx.data)
        .map_err(|e| CmdError::Internal(format!("new-character template: {e}")))?;
    let sex = cx
        .ctx
        .worlds
        .player(who.0)
        .and_then(|m| m.player())
        .map_or(0, |p| p.appearance.sex);
    let gear: Vec<u32> = if sex == 0 {
        &t.equip_male
    } else {
        &t.equip_female
    }
    .iter()
    .map(|e| e.item)
    .collect();
    for b in &t.bag {
        line(cx, &format!("/createitem {} {}", b.item, b.count))?;
    }
    for item in gear {
        wear(cx, item, &format!("starter item {item}"))?;
    }
    Ok(())
}

/// Creates item `id` and wears it (the equip code of `DoEquipReq`); `define_name` names it in a refusal.
fn wear(cx: &mut CmdCtx<'_, '_>, id: u32, define_name: &str) -> Result<(), CmdError> {
    let who = cx.self_player.ok_or(CmdError::NeedsSelf)?;
    let before = in_bag(cx, who, id);
    line(cx, &format!("/createitem {id} 1"))?;
    let Some(new) = in_bag(cx, who, id)
        .into_iter()
        .find(|s| !before.contains(s))
    else {
        return Err(CmdError::Refused(format!(
            "{define_name}: created, but not found in the bag"
        )));
    };
    crate::item::handlers::equip_toggle(cx.svc, cx.ctx, who, new, -1);
    let worn = cx
        .ctx
        .worlds
        .player(who.0)
        .and_then(|m| m.player())
        .is_some_and(|p| p.items.inventory.is_equip(new));
    if !worn {
        return Err(CmdError::Refused(format!(
            "{define_name}: cannot be worn (level, job or sex)"
        )));
    }
    Ok(())
}

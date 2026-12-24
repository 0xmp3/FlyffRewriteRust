//! ours: the commands the server runs for a playerbot (#176), on the character the line runs as:
//!
//! * `/npcjob <job>`: the first or second job change as the job NPC's script does it (`ChangeJob`, and for a first job
//!   `InitStat`), with the skill points of the job quest that it skips;
//! * `/expceiling <level | off>`: the EXP ceiling (`stats/ours_ceiling.rs`), gone at the next login;
//! * `/giveexp <amount>`: EXP for time spent logged out, with level-ups, without the EXP rates.
//!
//! All need an administrator. A bot has no rights of its own: the server sends the line for it
//! (`AdminCmd::RunLine` with `as_character`), and a refusal comes back as `AdminOutput::Error`.

use crate::ctx::PlayerRef;
use crate::gm::{
    CmdArgs, CmdCtx, CmdDone, CmdError, CmdHandler, CmdResult, CmdSide, CmdStatus, CommandSpec, Dec,
};
use crate::stats::ours_ceiling::MAX_CEILING;
use crate::stats::progression::{ExpGrant, add_skill_points, emit_experience, grant_experience};
use crate::stats::{Out, jobs, points};
use flyff_common::gm::Authority;
use flyff_rules::consts::{MAX_EXP_LEVEL, MAX_JOB_LEVEL};
use flyff_rules::jobs::{fast_job_targets, is_base, sp_init_for};
use flyff_rules::progression::RESTAT_BASE;

/// The most EXP one line gives: far above any EXP bar, and far from an overflow when it is added to one.
const MAX_GIFT: i64 = i64::MAX / 2;

const fn row(
    name: &'static str,
    usage: &'static str,
    help: &'static str,
    handler: CmdHandler,
) -> CommandSpec {
    CommandSpec {
        row: 0,
        name,
        aliases: &[],
        min_auth: Authority::ADMINISTRATOR,
        side: CmdSide::Server,
        status: CmdStatus::Port,
        dec: Dec::New,
        needs_self: true,
        item_ok: false,
        usage,
        help,
        milestone: 0,
        handler: Some(handler),
    }
}

/// `/npcjob`.
pub const NPC_JOB: CommandSpec = row(
    "npcjob",
    "<job>",
    "ours: change to a first job at level 15 (stats back to 15) or a second job at 60 (stats stay) as the job NPC does, the job quest's skill points given",
    npc_job,
);

/// `/expceiling`.
pub const EXP_CEILING: CommandSpec = row(
    "expceiling",
    "<level | off>",
    "ours: stop your EXP at the start of a level, until the next login",
    exp_ceiling,
);

/// `/giveexp`.
pub const GIVE_EXP: CommandSpec = row(
    "giveexp",
    "<amount>",
    "ours: give yourself EXP, with level-ups, without the EXP rates",
    give_exp,
);

/// The only argument of a line.
fn only(args: &mut CmdArgs<'_>) -> Result<String, CmdError> {
    let arg = args.token().to_owned();
    if arg.is_empty() || !args.token().is_empty() {
        return Err(CmdError::Usage);
    }
    Ok(arg)
}

/// `off` is `None`.
fn ceiling_arg(args: &mut CmdArgs<'_>) -> Result<Option<i32>, CmdError> {
    let arg = only(args)?;
    if arg.eq_ignore_ascii_case("off") {
        return Ok(None);
    }
    match arg.parse() {
        Ok(level) if (1..=MAX_CEILING).contains(&level) => Ok(Some(level)),
        _ => Err(CmdError::Usage),
    }
}

fn amount_arg(args: &mut CmdArgs<'_>) -> Result<i64, CmdError> {
    match only(args)?.parse() {
        Ok(n) if (1..=MAX_GIFT).contains(&n) => Ok(n),
        _ => Err(CmdError::Usage),
    }
}

/// The character, alive: neither an NPC nor an EXP grant does anything for a dead one.
fn living(cx: &CmdCtx<'_, '_>) -> Result<PlayerRef, CmdError> {
    let who = cx.self_player.ok_or(CmdError::NeedsSelf)?;
    let m = cx.ctx.player(who).ok_or(CmdError::NeedsSelf)?;
    if m.mv.hp <= 0 {
        return Err(CmdError::Refused("the character is dead".to_owned()));
    }
    Ok(who)
}

/// `/npcjob <job>`: the scripts of the job NPCs. A first job (`mafl_hyuit_8`) is `ChangeJob(job); InitStat();`, so
/// (level - 1) * 2 stat points; a second job (`mada_boneper_8`) is `ChangeJob(job);` alone: stats and points stay. Master
/// and hero have other steps and are refused here.
///
/// The quest before it pays skill points (`SetEndRewardSkillPoint` of `QUEST_VOC*_TRN3`: Mercenary 40, Acrobat 50, Assist
/// 60, Magician 90; of the `QUEST_HERO*` chains: Knight and Blade 80, Jester, Ranger and Ringmaster 100, Billposter 120,
/// Psykeeper 90, Elementor 300), so they are given here too, as what `InitLevel` counts for the job. Who did the quest
/// gets them twice. Its items are not given.
fn npc_job(cx: &mut CmdCtx<'_, '_>, args: &mut CmdArgs<'_>) -> CmdResult {
    let name = only(args)?;
    let job = crate::gm::lookup::job(cx.ctx.data, &name)
        .and_then(|j| u32::try_from(j).ok())
        .ok_or_else(|| CmdError::Refused(format!("no job {name}")))?;
    let who = living(cx)?;
    let core = cx.svc.stats.handle();
    let (level, now) = cx
        .ctx
        .player(who)
        .map(|m| (m.mv.level, m.mv.job))
        .ok_or(CmdError::NeedsSelf)?;
    let first = is_base(&core.rules, now);
    let needs = if first {
        MAX_JOB_LEVEL
    } else {
        MAX_JOB_LEVEL + MAX_EXP_LEVEL
    };
    if !fast_job_targets(&core.rules, needs, now).contains(&job) {
        return Err(CmdError::Refused(format!(
            "{name} is not a first or second job for job {now}"
        )));
    }
    if level < needs {
        return Err(CmdError::Refused(format!(
            "level {level}, the job change needs {needs}"
        )));
    }
    let mut out = Out::new();
    if let Some(m) = cx.ctx.worlds.player_mut(who.0) {
        let quest = sp_init_for(level, job as i32) - sp_init_for(level, now);
        add_skill_points(m, &core, quest);
        emit_experience(m, &mut out);
    }
    out.flush(cx.ctx, who.0);
    if !jobs::change_job(cx.svc, cx.ctx, who, job as i32) {
        return Err(CmdError::Internal(format!("job {job} was rejected")));
    }
    if first {
        // `InitStat` (`npc/helpers.rs`), told with `SetState`: there is no dialog window to tell it
        let mut out = Out::new();
        if let Some(m) = cx.ctx.worlds.player_mut(who.0) {
            m.mv.base.str = RESTAT_BASE;
            m.mv.base.sta = RESTAT_BASE;
            m.mv.base.dex = RESTAT_BASE;
            m.mv.base.int = RESTAT_BASE;
            if let Some(p) = m.player_mut() {
                p.progression.stat_points = (level - 1) * 2;
            }
            points::stats_changed(m, &core);
            points::emit_state(m, &mut out);
        }
        out.flush(cx.ctx, who.0);
    }
    cx.out.text(format!("job {now} -> {job}"));
    Ok(CmdDone::default())
}

/// `/expceiling <level | off>`.
fn exp_ceiling(cx: &mut CmdCtx<'_, '_>, args: &mut CmdArgs<'_>) -> CmdResult {
    let ceiling = ceiling_arg(args)?;
    let who = cx.self_player.ok_or(CmdError::NeedsSelf)?;
    cx.ctx
        .worlds
        .player_mut(who.0)
        .and_then(|m| m.player_mut())
        .ok_or(CmdError::NeedsSelf)?
        .progression
        .ours_exp_ceiling = ceiling;
    cx.out.text(match ceiling {
        Some(level) => format!("EXP ceiling: level {level}"),
        None => "EXP ceiling: off".to_owned(),
    });
    Ok(CmdDone::default())
}

/// `/giveexp <amount>`: the grant of a script reward (`AddExp`: no EXP rate). A master or hero gets half of it, as of
/// every gain. At the ceiling it gives nothing, which is not an error; the answer says where the character stands.
fn give_exp(cx: &mut CmdCtx<'_, '_>, args: &mut CmdArgs<'_>) -> CmdResult {
    let n = amount_arg(args)?;
    let who = living(cx)?;
    let before = grant_experience(cx.svc, cx.ctx, who, ExpGrant::reward(n, false), Out::new())
        .ok_or(CmdError::NeedsSelf)?
        .level_before;
    let (level, exp) = cx
        .ctx
        .player(who)
        .and_then(|m| Some((m.mv.level, m.player()?.progression.exp)))
        .ok_or(CmdError::NeedsSelf)?;
    cx.out
        .text(format!("level {before} -> {level}, {exp} EXP in it"));
    Ok(CmdDone::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gm::CommandRegistry;

    /// The arguments of `line`, read as the dispatcher does.
    fn after_name(line: &str) -> CmdArgs<'_> {
        let mut args = CmdArgs::new(line);
        args.token();
        args.token();
        args
    }

    #[test]
    fn the_ceiling_takes_a_level_or_off() {
        let read = |l: &str| ceiling_arg(&mut after_name(l));
        assert_eq!(read("/expceiling 1"), Ok(Some(1)));
        assert_eq!(read("/expceiling 18"), Ok(Some(18)));
        assert_eq!(read("/expceiling 130"), Ok(Some(130)));
        assert_eq!(read("/expceiling OFF"), Ok(None));
        for bad in [
            "",
            " 0",
            " -5",
            " 131",
            " 9999999999",
            " 1.5",
            " on",
            " 18 19",
        ] {
            let line = format!("/expceiling{bad}");
            assert_eq!(read(&line), Err(CmdError::Usage), "{line}");
        }
    }

    #[test]
    fn the_gift_takes_a_positive_amount() {
        let read = |l: &str| amount_arg(&mut after_name(l));
        assert_eq!(read("/giveexp 1"), Ok(1));
        // more than 32 bits
        assert_eq!(read("/giveexp 22353256174"), Ok(22_353_256_174));
        for bad in [
            "",
            " 0",
            " -5",
            " 9223372036854775807",
            " 1.5",
            " all",
            " 5 5",
        ] {
            let line = format!("/giveexp{bad}");
            assert_eq!(read(&line), Err(CmdError::Usage), "{line}");
        }
    }

    #[test]
    fn the_commands_are_registered_for_administrators() {
        let reg = CommandRegistry::build();
        for name in ["npcjob", "expceiling", "giveexp"] {
            let spec = reg.lookup(name).expect(name);
            assert_eq!(spec.min_auth, Authority::ADMINISTRATOR, "{name}");
            assert!(spec.needs_self && !spec.item_ok, "{name}");
        }
        // our rows clash with none of upstream's (a clash empties the table)
        assert!(reg.lookup("level").is_some());
    }
}

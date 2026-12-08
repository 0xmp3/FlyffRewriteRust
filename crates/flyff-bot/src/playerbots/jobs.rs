//! The first job change of a playerbot (`Documents/Flyff/notes/playerbots.md`, session 33): at level 15 a vagrant bot becomes a
//! Mercenary, Assist, Acrobat or Magician by its stat build, **automatically for now** (the user, 2026-12-04; by the quests once the
//! bots are quest aware). The host does it through the admin API: `edit-character` calls the same `change_job` as the quest script's
//! `ChangeJob`, and a grant hands out what the v6 quests give at their end. Only the yoyo of the Acrobat is ours: its quests give no
//! weapon, and a bot needs one (a bow needs arrows: later, with the shops). The second job comes at 60 the same way
//! ([`change_second`], the user 2026-12-07): the archetype's job and what the guardians give, no stat reset.

use super::names::{Archetype, Personality};
use crate::bot::assets::BotShared;
use crate::bot::transport::http_post_json;
use anyhow::{Result, bail};
use flyff_common::defs::itemkind::{IK3_KNUCKLEHAMMER, IK3_SHIELD, IK3_STAFF, IK3_YOYO};
use flyff_common::defs::job::{
    JOB_ACROBAT, JOB_ASSIST, JOB_MAGICIAN, JOB_MERCENARY, MAX_EXPERT, MAX_PROFESSIONAL,
};
use std::net::SocketAddr;

/// The level of the first job change.
pub const FIRST_JOB_LEVEL: u32 = 15;
/// The level of the second job change: an expert's levels end at 60 (`MAX_EXP_LEVEL`), the guardians change it there.
pub const SECOND_JOB_LEVEL: u32 = 60;

/// `job` is a first job (an expert: Mercenary, Acrobat, Assist, Magician).
pub fn is_expert(job: u32) -> bool {
    (JOB_MERCENARY..=JOB_MAGICIAN).contains(&job)
}

/// `job` is a second job (a pro: Knight .. Elementor).
pub fn is_pro(job: u32) -> bool {
    (MAX_EXPERT..MAX_PROFESSIONAL).contains(&job)
}

/// What the second job's NPCs give (`.dev-v6/npc/mada_guardian0*.lua`, `mada_heingard.lua`, `mada_kailreard.lua`, quests
/// 41-45, 57-66): the guardians of "Path of Heroes" the job's level-60 weapon (`CreateItem` before `ChangeJob`); the Jester and
/// Ranger chains no weapon but 500 000 (quest 57 / 62) and 3 500 000 penya (61 / 66). No stat reset: the guardians call no
/// `InitStat`. The chains' own quest items (Traces of Hero, the Nominated of Master, ...) are left out.
pub fn second_reward_of(a: Archetype) -> (&'static [(u32, u16)], u64) {
    match a {
        // PreBastardSword (two-handed), PreShyer Sword
        Archetype::Knight => (&[(10255, 1)], 0),
        Archetype::Blade => (&[(10256, 1)], 0),
        // PreNecrynzi Knuckle, PreShabere Stick
        Archetype::Billposter => (&[(10257, 1)], 0),
        Archetype::Ringmaster | Archetype::FullAssist => (&[(10258, 1)], 0),
        // PreNeplus Wand, PreBirdin Staff
        Archetype::Psykeeper => (&[(10259, 1)], 0),
        Archetype::Elementor => (&[(10260, 1)], 0),
        Archetype::Jester | Archetype::Ranger => (&[], 4_000_000),
    }
}

/// The job of a bot: its archetype's.
pub fn job_for(p: &Personality) -> u32 {
    p.archetype.job()
}

/// What the job's quests give at their end (`.dev-v6/agent/gamedata/quests.json`): `(item, count)` and penya.
pub fn reward_of(job: u32) -> (&'static [(u32, u16)], u64) {
    match job {
        // Promote Mercenary (quest 1, Valin): SowrdBravery
        JOB_MERCENARY => (&[(8008, 1)], 0),
        // Promote Assist (3, Rooney): CheerStickDevotion
        JOB_ASSIST => (&[(8010, 1)], 0),
        // Promote Magician (4, Mule): WandMule
        JOB_MAGICIAN => (&[(8011, 1)], 0),
        // the Acrobat chain (54-56): 1500 penya each, a Blinkwing of Flaris, a Label of Technique, a Blinkwing of Darkon
        JOB_ACROBAT => (&[(4803, 1), (10388, 1), (4806, 1)], 4500),
        _ => (&[], 0),
    }
}

/// Ours, on top of the quest's reward: the weapon of the archetype where the quest gives another one (or none), and the shield of
/// the shield builds, as item kinds (`dwItemKind3`): a yoyo, a staff, knuckles, a shield. [`extra_for`] finds them in the data.
pub fn extra_kinds_of(a: Archetype) -> &'static [u32] {
    match a {
        Archetype::Ranger | Archetype::Jester => &[IK3_YOYO],
        Archetype::Elementor => &[IK3_STAFF],
        Archetype::Billposter => &[IK3_KNUCKLEHAMMER, IK3_SHIELD],
        Archetype::Knight | Archetype::Psykeeper => &[IK3_SHIELD],
        _ => &[],
    }
}

/// The extras of [`extra_kinds_of`] in the server's item data: of each kind the plainest one the first job may use at
/// [`FIRST_JOB_LEVEL`] (the highest level limit up to 15, then the cheapest). On v6 that is Iron Yoyo (380), Cron Staff (280), Cram
/// Knuckle (330) and Guard Shield (2004), the ids this list held until session 40; V15 has none of these four (its low-level gear
/// was redone), so the ids are looked up instead of fixed (`tests/playerbot_jobs.rs` `extras_of_both_profiles`).
pub fn extra_for(shared: &BotShared, a: Archetype) -> Vec<(u32, u16)> {
    let job = a.job();
    extra_kinds_of(a)
        .iter()
        .filter_map(|&kind3| {
            shared
                .items()
                .filter(|r| {
                    r.kind3 == kind3
                        && r.limit_level.is_some_and(|l| l <= FIRST_JOB_LEVEL)
                        && r.cost > 0
                        && r.cost != u32::MAX
                        && r.sex == u32::MAX
                        && r.job.is_none_or(|j| j == job || j == 0)
                })
                .max_by_key(|r| {
                    (
                        r.limit_level,
                        std::cmp::Reverse(r.cost),
                        std::cmp::Reverse(r.id),
                    )
                })
                .map(|r| (r.id, 1))
        })
        .collect()
}

/// A key the admin API takes once (`Idempotency-Key`).
pub(super) fn idem(what: &str, character: u32) -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("pbot-{what}-{character}-{t}")
}

pub(super) async fn admin_post(
    addr: SocketAddr,
    token: &str,
    path: &str,
    body: &serde_json::Value,
    key: &str,
) -> Result<String> {
    let auth = format!("Bearer {token}");
    let mut waited = 0;
    loop {
        let r = http_post_json(
            addr,
            path,
            &body.to_string(),
            &[("Authorization", &auth), ("Idempotency-Key", key)],
        )
        .await?;
        match r.status {
            200..=299 => return Ok(r.text()),
            // the admin API's rate limit: wait for the bucket (up to a minute: hundreds of bots log in at once)
            429 if waited < 240 => {
                waited += 1;
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            s => bail!("POST {path}: HTTP {s}: {}", r.text()),
        }
    }
}

/// Changes the job of `character` (named `name`) to its archetype's job and grants the job's reward and the archetype's extras
/// (`extra`, from [`extra_for`]).
pub async fn change(
    addr: SocketAddr,
    token: &str,
    character: u32,
    name: &str,
    archetype: Archetype,
    extra: &[(u32, u16)],
) -> Result<()> {
    let job = archetype.job();
    set_job(
        addr,
        token,
        character,
        job,
        "playerbot: first job change at level 15",
    )
    .await?;
    // the quests' scripts reset the stats right after `ChangeJob` (`InitStat()`, v5 dialogs of Valin, Rooney, Mule, Tailer): the
    // vagrant's points (all strength) come back for the job's build. The admin edit is the reset scroll's (`ReState`): its points
    // come from the level table, `InitStat`'s are `(level - 1) * 2`; at 15 both are 28.
    let reset = serde_json::json!({
        "body": { "character": character, "edit": "restat" },
        "reason": { "text": "playerbot: the job change resets the stats (InitStat)" },
    });
    admin_post(
        addr,
        token,
        "/admin/api/actions/edit-character",
        &reset,
        &idem("restat", character),
    )
    .await?;
    let (items, gold) = reward_of(job);
    let items: Vec<(u32, u16)> = items.iter().chain(extra).copied().collect();
    grant(
        addr,
        token,
        character,
        name,
        &items,
        gold,
        "playerbot: the job change's quest reward",
    )
    .await
}

/// The second job change at level 60 (the user, 2026-12-07; automatic like the first): the archetype's second job
/// ([`Archetype::second_job`]) and what its NPCs give ([`second_reward_of`]); the stats stay.
pub async fn change_second(
    addr: SocketAddr,
    token: &str,
    character: u32,
    name: &str,
    archetype: Archetype,
) -> Result<()> {
    set_job(
        addr,
        token,
        character,
        archetype.second_job(),
        "playerbot: second job change at level 60",
    )
    .await?;
    let (items, gold) = second_reward_of(archetype);
    grant(
        addr,
        token,
        character,
        name,
        items,
        gold,
        "playerbot: the second job change's reward",
    )
    .await
}

/// The admin edit of the job (`change_job`, the quest script's `ChangeJob`).
async fn set_job(addr: SocketAddr, token: &str, character: u32, job: u32, why: &str) -> Result<()> {
    let edit = serde_json::json!({
        "body": { "character": character, "edit": { "job": job } },
        "reason": { "text": why },
    });
    let answer = admin_post(
        addr,
        token,
        "/admin/api/actions/edit-character",
        &edit,
        &idem("job", character),
    )
    .await?;
    // `{"ok": n, "failed": n, "results": [...]}`: the one target must be ok
    let ok = serde_json::from_str::<serde_json::Value>(&answer)
        .ok()
        .and_then(|v| v.get("ok").and_then(serde_json::Value::as_u64))
        == Some(1);
    if !ok {
        bail!("the job change was refused: {answer}");
    }
    Ok(())
}

/// Items and penya for `character` (named `name`); nothing is sent when both are empty.
async fn grant(
    addr: SocketAddr,
    token: &str,
    character: u32,
    name: &str,
    items: &[(u32, u16)],
    gold: u64,
    why: &str,
) -> Result<()> {
    if items.is_empty() && gold == 0 {
        return Ok(());
    }
    let items: Vec<serde_json::Value> = items
        .iter()
        .map(|(id, n)| {
            serde_json::json!({
                "item_id": id, "count": n, "upgrade": 0, "element_level": 0, "keep_until": "item",
            })
        })
        .collect();
    let grant = serde_json::json!({
        "body": {
            "recipients": { "characters": [character] },
            "items": items,
            "gold": gold,
            "mode": "auto",
        },
        "reason": { "text": why },
        "confirm": name,
    });
    admin_post(
        addr,
        token,
        "/admin/api/grants/v2",
        &grant,
        &idem("reward", character),
    )
    .await?;
    Ok(())
}

/// Sets the level of `character` (its job stays; the admin edit's `init_level`, as the GM's `/level`). Above 15 it must have a job.
pub async fn set_level(addr: SocketAddr, token: &str, character: u32, level: u32) -> Result<()> {
    let edit = serde_json::json!({
        "body": { "character": character, "edit": { "level": { "level": level } } },
        "reason": { "text": "playerbot: bots.min_level" },
    });
    let answer = admin_post(
        addr,
        token,
        "/admin/api/actions/edit-character",
        &edit,
        &idem("level", character),
    )
    .await?;
    let ok = serde_json::from_str::<serde_json::Value>(&answer)
        .ok()
        .and_then(|v| v.get("ok").and_then(serde_json::Value::as_u64))
        == Some(1);
    if !ok {
        bail!("the level was refused: {answer}");
    }
    Ok(())
}

/// Penya for `character` (named `name`).
pub async fn grant_gold(
    addr: SocketAddr,
    token: &str,
    character: u32,
    name: &str,
    gold: u64,
) -> Result<()> {
    let grant = serde_json::json!({
        "body": {
            "recipients": { "characters": [character] },
            "items": [],
            "gold": gold,
            "mode": "auto",
        },
        "reason": { "text": "playerbot: the penya of its level (bots.min_level)" },
        "confirm": name,
    });
    admin_post(
        addr,
        token,
        "/admin/api/grants/v2",
        &grant,
        &idem("gold", character),
    )
    .await?;
    Ok(())
}

/// Unlocks the skills of `character`'s level (the admin edit `unlock_skills`: every prerequisite of a skill the level allows is
/// raised to what it needs; the user, 2026-12-06: bots get their skills on level instead of levelling each by use first).
pub async fn unlock_skills(addr: SocketAddr, token: &str, character: u32) -> Result<()> {
    bot_edit(addr, token, character, "unlock_skills").await
}

/// Skills cost `character` no MP and FP until its next login (the admin edit `free_casting`; the user, 2026-12-06).
pub async fn free_casting(addr: SocketAddr, token: &str, character: u32) -> Result<()> {
    bot_edit(addr, token, character, "free_casting").await
}

/// One of the playerbots' own character edits (`unlock_skills`, `free_casting`).
pub async fn bot_edit(addr: SocketAddr, token: &str, character: u32, what: &str) -> Result<()> {
    let edit = serde_json::json!({
        "body": { "character": character, "edit": what },
        "reason": { "text": "playerbot: skills of its level" },
    });
    let answer = admin_post(
        addr,
        token,
        "/admin/api/actions/edit-character",
        &edit,
        &idem(what, character),
    )
    .await?;
    let ok = serde_json::from_str::<serde_json::Value>(&answer)
        .ok()
        .and_then(|v| v.get("ok").and_then(serde_json::Value::as_u64))
        == Some(1);
    if !ok {
        bail!("{what} was refused: {answer}");
    }
    Ok(())
}

/// Sets the level at which `character`'s EXP stops until its next login (the admin edit `exp_ceiling`, 0: none): the level bands
/// ([`super::band`]).
pub async fn set_exp_ceiling(
    addr: SocketAddr,
    token: &str,
    character: u32,
    level: u32,
) -> Result<()> {
    let edit = serde_json::json!({
        "body": { "character": character, "edit": { "exp_ceiling": level } },
        "reason": { "text": "playerbot: level band" },
    });
    let answer = admin_post(
        addr,
        token,
        "/admin/api/actions/edit-character",
        &edit,
        &idem("exp_ceiling", character),
    )
    .await?;
    let ok = serde_json::from_str::<serde_json::Value>(&answer)
        .ok()
        .and_then(|v| v.get("ok").and_then(serde_json::Value::as_u64))
        == Some(1);
    if !ok {
        bail!("the EXP ceiling was refused: {answer}");
    }
    Ok(())
}

/// Raises each `(skill, level)` of `character` to at least that level (the admin edit `skill_floors`: the practised support skills,
/// [`super::skills::practised`]).
pub async fn skill_floors(
    addr: SocketAddr,
    token: &str,
    character: u32,
    floors: &[(u32, u32)],
) -> Result<()> {
    let list: Vec<[u32; 2]> = floors.iter().map(|&(s, l)| [s, l]).collect();
    let edit = serde_json::json!({
        "body": { "character": character, "edit": { "skill_floors": list } },
        "reason": { "text": "playerbot: practised support skills" },
    });
    let answer = admin_post(
        addr,
        token,
        "/admin/api/actions/edit-character",
        &edit,
        &idem("skill_floors", character),
    )
    .await?;
    let ok = serde_json::from_str::<serde_json::Value>(&answer)
        .ok()
        .and_then(|v| v.get("ok").and_then(serde_json::Value::as_u64))
        == Some(1);
    if !ok {
        bail!("the skill floors were refused: {answer}");
    }
    Ok(())
}

/// Adds `exp` to `character` through the game's normal grant (level-ups included; the admin edit `add_exp`, as `/addexp`): the
/// activity gating's catch-up for the time a bot was out of every player's sight ([`super::gate`]).
pub async fn add_exp(addr: SocketAddr, token: &str, character: u32, exp: i64) -> Result<()> {
    let edit = serde_json::json!({
        "body": { "character": character, "edit": { "add_exp": exp } },
        "reason": { "text": "playerbot: catch-up for the time out of sight" },
    });
    let answer = admin_post(
        addr,
        token,
        "/admin/api/actions/edit-character",
        &edit,
        &idem("add_exp", character),
    )
    .await?;
    let ok = serde_json::from_str::<serde_json::Value>(&answer)
        .ok()
        .and_then(|v| v.get("ok").and_then(serde_json::Value::as_u64))
        == Some(1);
    if !ok {
        bail!("the EXP was refused: {answer}");
    }
    Ok(())
}

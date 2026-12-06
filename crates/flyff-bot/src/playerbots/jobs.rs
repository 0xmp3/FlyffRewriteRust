//! The first job change of a playerbot (`Documents/Flyff/notes/playerbots.md`, session 33): at level 15 a vagrant bot becomes a
//! Mercenary, Assist, Acrobat or Magician by its stat build, **automatically for now** (the user, 2026-12-04; by the quests once the
//! bots are quest aware). The host does it through the admin API: `edit-character` calls the same `change_job` as the quest script's
//! `ChangeJob`, and a grant hands out what the v6 quests give at their end. Only the yoyo of the Acrobat is ours: its quests give no
//! weapon, and a bot needs one (a bow needs arrows: later, with the shops).

use super::names::{Archetype, Personality};
use crate::bot::transport::http_post_json;
use anyhow::{Result, bail};
use flyff_common::defs::job::{JOB_ACROBAT, JOB_ASSIST, JOB_MAGICIAN, JOB_MERCENARY};
use std::net::SocketAddr;

/// The level of the first job change.
pub const FIRST_JOB_LEVEL: u32 = 15;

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
/// the shield builds. All of level 15, the plainest of their kind: Iron Yoyo (380), Cron Staff (280), Cram Knuckle (330), Guard
/// Shield (2004).
pub fn extra_of(a: Archetype) -> &'static [(u32, u16)] {
    match a {
        Archetype::Ranger | Archetype::Jester => &[(380, 1)],
        Archetype::Elementor => &[(280, 1)],
        Archetype::Billposter => &[(330, 1), (2004, 1)],
        Archetype::Knight => &[(2004, 1)],
        _ => &[],
    }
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
            // the admin API's rate limit: wait for the bucket
            429 if waited < 60 => {
                waited += 1;
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            s => bail!("POST {path}: HTTP {s}: {}", r.text()),
        }
    }
}

/// Changes the job of `character` (named `name`) to its archetype's job and grants the job's reward and the archetype's extras.
pub async fn change(
    addr: SocketAddr,
    token: &str,
    character: u32,
    name: &str,
    archetype: Archetype,
) -> Result<()> {
    let job = archetype.job();
    let edit = serde_json::json!({
        "body": { "character": character, "edit": { "job": job } },
        "reason": { "text": "playerbot: first job change at level 15" },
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
    let extra = extra_of(archetype);
    if items.is_empty() && extra.is_empty() && gold == 0 {
        return Ok(());
    }
    let items: Vec<serde_json::Value> = items
        .iter()
        .chain(extra)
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
        "reason": { "text": "playerbot: the job change's quest reward" },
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

//! The first job change of a playerbot (`Documents/Flyff/notes/playerbots.md`, session 33): at level 15 a vagrant bot becomes a
//! Mercenary, Assist, Acrobat or Magician by its stat build, **automatically for now** (the user, 2026-12-04; by the quests once the
//! bots are quest aware). The host does it through the admin API: `edit-character` calls the same `change_job` as the quest script's
//! `ChangeJob`, and a grant hands out what the v6 quests give at their end. Only the yoyo of the Acrobat is ours: its quests give no
//! weapon, and a bot needs one (a bow needs arrows: later, with the shops).

use super::names::Personality;
use crate::bot::transport::http_post_json;
use anyhow::{Result, bail};
use flyff_common::defs::job::{JOB_ACROBAT, JOB_ASSIST, JOB_MAGICIAN, JOB_MERCENARY};
use std::net::SocketAddr;

/// The level of the first job change.
pub const FIRST_JOB_LEVEL: u32 = 15;

/// The job of a bot's build: strength Mercenary, stamina Assist, dexterity Acrobat, intelligence Magician (the highest weight; a tie
/// of strength and stamina, the sturdy melee build, makes an Assist: the future Ringmasters).
pub fn job_for(p: &Personality) -> u32 {
    let [s, t, d, i] = p.build;
    let top = s.max(t).max(d).max(i);
    if t == top {
        JOB_ASSIST
    } else if s == top {
        JOB_MERCENARY
    } else if i == top {
        JOB_MAGICIAN
    } else {
        JOB_ACROBAT
    }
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
        // the Acrobat chain (54-56): 1500 penya each, a Blinkwing of Flaris, a Label of Technique, a Blinkwing of Darkon; plus our
        // Iron Yoyo (380)
        JOB_ACROBAT => (&[(4803, 1), (10388, 1), (4806, 1), (380, 1)], 4500),
        _ => (&[], 0),
    }
}

/// A key the admin API takes once (`Idempotency-Key`).
fn idem(what: &str, character: u32) -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("pbot-{what}-{character}-{t}")
}

async fn admin_post(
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

/// Changes the job of `character` (named `name`) to `job` and grants the job's reward.
pub async fn change(
    addr: SocketAddr,
    token: &str,
    character: u32,
    name: &str,
    job: u32,
) -> Result<()> {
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
    let (items, gold) = reward_of(job);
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

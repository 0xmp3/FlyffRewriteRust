//! The playerbots' reset (`bots.reset`, the user's toggle, 2026-12-04; AzerothCore deletes its random bots by a config switch too):
//! before the server starts, every character of a bot account (`<prefix>` and four digits) is removed for good, so the host creates
//! them anew at level 1. Offline: it takes the instance lock and the single writer connection, so it must run before the server
//! opens the database (the game's name directory is built at start and would not see the removal).

use crate::config::PersistenceConfig;
use crate::error::DbError;
use crate::repo::characters;
use flyff_common::{CharacterId, UnixTime};
use std::path::Path;

/// Removes every character of the accounts named `prefix` and four digits; returns how many. A missing database removes nothing.
pub fn reset_playerbots(
    cfg: &PersistenceConfig,
    base_dir: &Path,
    prefix: &str,
    now: UnixTime,
) -> Result<usize, DbError> {
    cfg.validate()?;
    let db_path = base_dir.join(&cfg.database.path);
    if !db_path.exists() || prefix.is_empty() {
        return Ok(0);
    }
    let _lock = crate::lock::InstanceLock::acquire(&db_path)?;
    let mut conn = crate::conn::open_writer(&db_path, &cfg.database)?.conn;
    // GLOB: the prefix as it is, then exactly four digits (a player's account never matches by accident)
    let pattern = format!(
        "{}[0-9][0-9][0-9][0-9]",
        prefix.replace(['[', ']', '*', '?'], "")
    );
    let tx = conn.transaction()?;
    let ids: Vec<CharacterId> = tx
        .prepare(
            "SELECT c.id FROM characters c JOIN accounts a ON a.id = c.account_id WHERE a.name GLOB ?1",
        )?
        .query_map([&pattern], |r| r.get::<_, u32>(0))?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .map(CharacterId)
        .collect();
    for id in &ids {
        tx.prepare_cached("UPDATE characters SET state = 1, deleted_at = ?2 WHERE id = ?1")?
            .execute(rusqlite::params![id.0, now.0])?;
    }
    let purged = characters::purge(&tx, &ids)?;
    tx.commit()?;
    Ok(purged)
}

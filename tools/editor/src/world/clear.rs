//! "Delete all objects" (ATools' `CObjectDeleteCommand::DeleteAll`, `WorldEditor/ObjectEdition.cpp`): every static
//! object and / or static effect of a world's `.lnd` files, or only those whose pivot lies in a box, as ONE undo
//! step. ATools also deletes the `.dyo` NPCs and ctrls with it; ours keeps them (they have their own tools), so a
//! "clear the place and build again" does not lose its shopkeepers.

use super::WorldTools;
use super::place::{parse_land, table_of};
use anyhow::{Result, anyhow, bail};
use flyff_formats::objects::Placement;
use flyff_formats::writer::{LndTable, lnd_keep_records};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// What `objects_delete_all` removes: the tables and an optional box `[x1, z1, x2, z2]` (world metres, pivots).
#[derive(Clone, Copy, Debug)]
pub struct DeleteAll {
    pub objects: bool,
    pub sfx: bool,
    pub area: Option<[f32; 4]>,
}

/// Removes the static objects and / or effects of `world` (all, or those with their pivot inside `area`). A dry run
/// unless `save`: the answer counts them per land and per model. Each land file is parsed again: its heights, water,
/// layers and untouched table must be unchanged and its table must hold exactly the records that stay.
pub fn objects_delete_all(
    t: &WorldTools,
    profile: &str,
    world: &str,
    what: DeleteAll,
    save: bool,
) -> Result<Value> {
    use flyff_assets::build::collision as coll;
    if !what.objects && !what.sfx {
        bail!("nothing to delete: kind is object, sfx or all");
    }
    let area = match what.area {
        Some(a) if a.iter().any(|v| !v.is_finite()) => bail!("area {a:?} is not a number"),
        Some([x1, z1, x2, z2]) => Some([x1.min(x2), z1.min(z2), x1.max(x2), z1.max(z2)]),
        None => None,
    };
    let pd = t.profile(profile)?;
    let layer = pd
        .paths
        .layer
        .clone()
        .ok_or_else(|| anyhow!("profile {profile} has no editor layer"))?;
    let (key, _) = pd.folder_key(world)?;
    let dims = coll::world_dims(&pd.game, &key).map_err(|e| anyhow!("{e}"))?;
    let span = 128.0 * f32::from(dims.mpu);
    let mut tables = Vec::new();
    if what.objects {
        tables.push(LndTable::Objects);
    }
    if what.sfx {
        tables.push(LndTable::Sfx);
    }

    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut per_land = Vec::new();
    let mut per_model: BTreeMap<String, usize> = BTreeMap::new();
    let (mut n_obj, mut n_sfx) = (0usize, 0usize);
    for lz in 0..dims.lands_h {
        for lx in 0..dims.lands_w {
            let (x0, z0) = (f32::from(lx) * span, f32::from(lz) * span);
            if let Some([ax1, az1, ax2, az2]) = area
                && (ax2 < x0 || ax1 > x0 + span || az2 < z0 || az1 > z0 + span)
            {
                continue;
            }
            let path = coll::lnd_path(&key, lx, lz);
            let Some(bytes) = layer.read(&pd.vfs, &path)? else {
                continue;
            };
            let old = parse_land(&bytes).map_err(|e| anyhow!("{path}: {e}"))?;
            let pl = Placement {
                land_x: i32::from(lx),
                land_z: i32::from(lz),
                mpu: u32::from(dims.mpu),
            };
            let mut out = bytes.clone();
            let mut wants = Vec::new();
            let (mut lo, mut ls) = (0usize, 0usize);
            for &table in &tables {
                let recs = table_of(&old, table);
                let keep: Vec<bool> = recs
                    .iter()
                    .map(|r| match area {
                        None => false,
                        Some([x1, z1, x2, z2]) => {
                            let [x, _, z] = r.base.absolute_position(Some(&pl));
                            !(x >= x1 && x <= x2 && z >= z1 && z <= z2)
                        }
                    })
                    .collect();
                let gone = keep.iter().filter(|k| !**k).count();
                for (r, k) in recs.iter().zip(&keep) {
                    if !k {
                        *per_model
                            .entry(pd.object_name(r.obj_type, r.base.index))
                            .or_default() += 1;
                    }
                }
                if gone > 0 {
                    out =
                        lnd_keep_records(&out, table, &keep).map_err(|e| anyhow!("{path}: {e}"))?;
                }
                match table {
                    LndTable::Objects => lo = gone,
                    LndTable::Sfx => ls = gone,
                }
                let want: Vec<_> = recs
                    .into_iter()
                    .zip(&keep)
                    .filter(|(_, k)| **k)
                    .map(|(r, _)| r)
                    .collect();
                wants.push((table, want));
            }
            if lo + ls == 0 {
                continue;
            }
            // the check: the land as before but for the records that went
            let after = parse_land(&out).map_err(|e| {
                anyhow!("internal check failed: {path} does not parse: {e} (nothing written)")
            })?;
            let mut ok = after.heights == old.heights
                && after.water == old.water
                && after.layers == old.layers;
            for table in [LndTable::Objects, LndTable::Sfx] {
                let want = wants
                    .iter()
                    .find(|(t, _)| *t == table)
                    .map_or_else(|| table_of(&old, table), |(_, w)| w.clone());
                ok &= table_of(&after, table) == want;
            }
            if !ok {
                bail!(
                    "internal check failed: {path} does not parse back to the deletion (nothing written)"
                );
            }
            n_obj += lo;
            n_sfx += ls;
            per_land.push(json!({"land": [lx, lz], "objects": lo, "sfx": ls}));
            files.push((path, out));
        }
    }
    let mut models: Vec<(String, usize)> = per_model.into_iter().collect();
    models.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut out = json!({
        "profile": pd.paths.name,
        "world": key,
        "area": area,
        "deleted_objects": n_obj,
        "deleted_sfx": n_sfx,
        "lands": per_land,
        "files": files.iter().map(|(p, _)| p).collect::<Vec<_>>(),
        "models": models.iter().take(20).map(|(m, n)| json!({"model": m, "count": n})).collect::<Vec<_>>(),
        "kept": "NPCs, ctrls, spawns and regions (.dyo / .rgn) are not touched",
    });
    if files.is_empty() {
        out["unchanged"] = json!(true);
        return Ok(out);
    }
    if !save {
        out["dry_run"] = json!(true);
        out["note"] = json!(
            "nothing written; call again with save=true to write it to the editor layer (one undo step)"
        );
        return Ok(out);
    }
    let label = match area {
        None => format!("delete all: {n_obj} objects, {n_sfx} sfx"),
        Some(a) => format!(
            "delete all in [{:.0}, {:.0}, {:.0}, {:.0}]: {n_obj} objects, {n_sfx} sfx",
            a[0], a[1], a[2], a[3]
        ),
    };
    let reps = layer.save_group(&pd.vfs, &label, &files)?;
    let pname = pd.paths.name.clone();
    drop(pd);
    t.forget(&pname);
    out["saved"] = json!({
        "files": reps.len(),
        "note": "one undo step; restart the game server to see it in game (collision included)",
    });
    Ok(out)
}

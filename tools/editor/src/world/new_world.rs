//! `world_new`: a brand-new world, entirely in the editor layer (ATools' `File > New world`, `World::Create`; the
//! user's "can it actually do this", 2026-12-06). No game code knows it: the server and the client find it the way
//! they find every world, from three kinds of files.
//!
//! - **`World.inc`**: one new line `<id> "<Folder>"` (a plain number is a valid id there, so no `defineWorld.h`
//!   entry is needed), inserted after the last world line of the file the profile reads (the v6 override's copy
//!   for v6); every other byte stays.
//! - **`World/<Folder>/<Folder>.wld`**: the template world's own `.wld` text with the new `size` and without its
//!   `revival` line (that names a key of the template world); its MPU, light, fog and sky stay.
//! - **`World/<Folder>/<Folder>XX-ZZ.lnd`** for every land: built in memory, written with `write_lnd`: flat at
//!   `height`, no water, no objects, one texture layer (`texture`, full alpha, on every patch) with the colour of
//!   the template's own first layer; the version and the sfx table as the template's lands have them.
//!
//! The new world has no `.dyo` (no NPCs), `.rgn` (no spawns), `.wld.cnt` (one implicit continent) or title (the
//! world list shows its folder); the other tools add them. Everything goes in as one undo step; undo removes it.
//! The game server reads it at its next start.

use super::WorldTools;
use anyhow::{Result, anyhow, bail};
use flyff_formats::lnd::{LandFile, LandLayer, LandOptions, LayerMode, Layers, WaterPatch};
use flyff_formats::world_text::rgn_patch::{insert_line_after, line_text};
use serde_json::{Value, json};

/// What `world_new` makes.
#[derive(Clone, Debug)]
pub struct WorldNew {
    /// The folder name (`WdTest2`): letters and digits, a letter first, at most 32.
    pub folder: String,
    /// The world id; the lowest free one above the profile's highest when `None`.
    pub id: Option<u32>,
    /// Lands across (x) and down (z), 1 to 16 each here (the game allows 256).
    pub size: (u32, u32),
    /// The world whose `.wld` and land format are copied.
    pub template: String,
    /// The ground's height (y) everywhere.
    pub height: f32,
    /// The `Terrain.inc` texture id of the one layer; the template land's first layer's texture when `None`.
    pub texture: Option<u16>,
}

fn land_name(folder: &str, x: u32, z: u32) -> String {
    format!("World/{folder}/{folder}{x:02}-{z:02}.lnd")
}

/// The most common value of a texel list (the template layer's colour).
fn most_common(v: &[u32]) -> u32 {
    let mut counts = std::collections::HashMap::new();
    for &x in v {
        *counts.entry(x).or_insert(0usize) += 1;
    }
    counts
        .into_iter()
        .max_by_key(|&(x, n)| (n, x))
        .map_or(0xFFFF_FFFF, |(x, _)| x)
}

/// A new, flat land of the template's format.
fn blank_land(
    template: &LandFile,
    x: u32,
    z: u32,
    height: f32,
    texture: u16,
    colour: u32,
) -> LandFile {
    LandFile {
        version: template.version,
        land_xz: template
            .land_xz
            .map(|_| (i32::try_from(x).unwrap_or(0), i32::try_from(z).unwrap_or(0))),
        heights: vec![height; 129 * 129],
        water: vec![WaterPatch { height: 0, tex: 0 }; 256],
        location: template.location.map(|_| [0u8; 256]),
        layers: Layers::Loaded(vec![LandLayer {
            texture_id: texture,
            patch_enable: vec![1; 256],
            // full alpha, the template's colour
            light_map: vec![0xFF00_0000 | (colour & 0x00FF_FFFF); 128 * 128],
        }]),
        objects: Vec::new(),
        sfx: template.sfx.as_ref().map(|_| Vec::new()),
    }
}

pub fn world_new(t: &WorldTools, profile: &str, w: &WorldNew, save: bool) -> Result<Value> {
    let pd = t.profile(profile)?;
    let layer = pd
        .paths
        .layer
        .clone()
        .ok_or_else(|| anyhow!("profile {profile} has no editor layer"))?;
    let folder = w.folder.trim();
    if folder.is_empty()
        || folder.len() > 32
        || !folder
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        || !folder.chars().all(|c| c.is_ascii_alphanumeric())
    {
        bail!("folder {folder:?}: letters and digits, a letter first, at most 32 characters");
    }
    let reg = &pd.game.worlds;
    if reg.folders.contains_key(&folder.to_ascii_lowercase())
        || reg
            .worlds
            .values()
            .any(|d| d.folder.eq_ignore_ascii_case(folder))
    {
        bail!("a world folder {folder} exists already");
    }
    let (sx, sz) = w.size;
    if !(1..=16).contains(&sx) || !(1..=16).contains(&sz) {
        bail!("size {sx} x {sz}: 1 to 16 lands each way");
    }
    if !w.height.is_finite() || !(-500.0..=2000.0).contains(&w.height) {
        bail!("height {}: -500 to 2000", w.height);
    }
    let max_id = reg.worlds.keys().copied().max().unwrap_or(0);
    let id = match w.id {
        Some(id) if reg.worlds.contains_key(&id) => bail!("world id {id} is taken"),
        Some(0) => bail!("world id 0 is not a world"),
        Some(id) => id,
        None => max_id + 1,
    };

    // the template: its .wld text and one of its lands
    let (tkey, _) = pd.folder_key(&w.template)?;
    let tdef = reg
        .folders
        .get(&tkey)
        .ok_or_else(|| anyhow!("{} is not a loadable world folder", w.template))?;
    let tname = tdef.name.clone();
    let mpu = tdef.settings.mpu;
    let wld_path = format!("World/{tname}/{tname}.wld");
    let wld_bytes = layer
        .read(&pd.vfs, &wld_path)?
        .ok_or_else(|| anyhow!("{wld_path} does not exist"))?;
    let wld_text = flyff_vfs::decode_text(&wld_bytes, flyff_vfs::EncodingHint::Auto, false).text;
    let mut wld_lines = Vec::new();
    let mut had_size = false;
    for l in wld_text.lines() {
        let key = l.split_whitespace().next().unwrap_or("");
        match key {
            "size" => {
                wld_lines.push(format!("size {sx}, {sz}"));
                had_size = true;
            }
            "revival" => {}
            _ => wld_lines.push(l.to_owned()),
        }
    }
    if !had_size {
        bail!("{wld_path} has no size line to copy");
    }
    let new_wld = format!("{}\r\n", wld_lines.join("\r\n")).into_bytes();
    let parsed = {
        let ctx = flyff_script::ScriptCtx::empty(flyff_script::ScriptVariant::Server);
        let mut diags = flyff_script::Diagnostics::default();
        let text = String::from_utf8_lossy(&new_wld);
        flyff_formats::world_text::wld::parse_wld(&text, "new.wld", &ctx, &mut diags)
    };
    if parsed.size != (sx, sz) {
        bail!(
            "internal check failed: the new .wld reads as size {:?}",
            parsed.size
        );
    }

    let tland = (0..tdef.settings.size.1)
        .flat_map(|z| (0..tdef.settings.size.0).map(move |x| (x, z)))
        .find_map(|(x, z)| layer.read(&pd.vfs, &land_name(&tname, x, z)).ok().flatten())
        .ok_or_else(|| anyhow!("{tname} has no land to copy the format from"))?;
    let tland = flyff_formats::lnd::parse(
        &tland,
        &LandOptions {
            layers: LayerMode::Load,
        },
    )
    .map_err(|e| anyhow!("{tname}'s land: {e}"))?
    .value;
    let (t_tex, t_colour) = match &tland.layers {
        Layers::Loaded(v) => v.first().map_or((1, 0xFFFF_FFFF), |l| {
            (l.texture_id, most_common(&l.light_map))
        }),
        Layers::Skipped { .. } => (1, 0xFFFF_FFFF),
    };
    let texture = w.texture.unwrap_or(t_tex);

    // the files
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    files.push((format!("World/{folder}/{folder}.wld"), new_wld));
    for z in 0..sz {
        for x in 0..sx {
            let land = blank_land(&tland, x, z, w.height, texture, t_colour);
            let bytes = flyff_formats::writer::write_lnd(&land)
                .map_err(|e| anyhow!("land {x}-{z}: {e}"))?;
            let back = flyff_formats::lnd::parse(
                &bytes,
                &LandOptions {
                    layers: LayerMode::Load,
                },
            )
            .map_err(|e| anyhow!("internal check failed: land {x}-{z} does not parse: {e}"))?
            .value;
            if back != land {
                bail!("internal check failed: land {x}-{z} does not read back (nothing written)");
            }
            files.push((land_name(folder, x, z), bytes));
        }
    }
    // World.inc: one line after the last world line
    let inc_path = "World.inc";
    let inc = layer
        .read(&pd.vfs, inc_path)?
        .ok_or_else(|| anyhow!("{inc_path} does not exist"))?;
    let inc_text = flyff_vfs::decode_text(&inc, flyff_vfs::EncodingHint::Auto, false).text;
    let last_world_line = inc_text
        .lines()
        .enumerate()
        .filter(|(_, l)| {
            let mut it = l.split_whitespace();
            matches!((it.next(), it.next()), (Some(k), Some(f)) if !k.starts_with("//") && f.starts_with('"'))
        })
        .map(|(i, _)| i + 1)
        .last()
        .ok_or_else(|| anyhow!("{inc_path}: no world line found"))?;
    let new_line = format!("{id}\t\"{folder}\"");
    let new_inc = insert_line_after(&inc, u32::try_from(last_world_line)?, &new_line)
        .map_err(|e| anyhow!("{inc_path}: {e}"))?;
    if line_text(&new_inc, u32::try_from(last_world_line + 1)?).as_deref()
        != Some(new_line.as_str())
    {
        bail!(
            "internal check failed: the new {inc_path} line is not where it was put (nothing written)"
        );
    }
    files.push((inc_path.to_owned(), new_inc));

    let size_m = [sx * 128 * mpu, sz * 128 * mpu];
    let mut out = json!({
        "profile": pd.paths.name,
        "world": folder,
        "id": id,
        "size_lands": [sx, sz],
        "size_m": size_m,
        "mpu": mpu,
        "template": tname,
        "height": w.height,
        "texture": texture,
        "files": files.iter().map(|(p, b)| json!({"file": p, "bytes": b.len()})).collect::<Vec<_>>(),
        "world_inc_line": new_line,
        "centre": [size_m[0] / 2, size_m[1] / 2],
        "not_made": "no .dyo (NPCs), .rgn (spawns), .wld.cnt (continents) or title: add them with the other tools",
    });
    if !save {
        out["dry_run"] = json!(true);
        out["note"] =
            json!("nothing written; call again with save=true to write it to the editor layer");
        return Ok(out);
    }
    let reps = layer.save_group(&pd.vfs, &format!("new world {folder} ({id})"), &files)?;
    let name = pd.paths.name.clone();
    drop(pd);
    t.forget(&name);
    // the game's own loader reads it back
    let pd = t.profile(&name)?;
    let loaded = pd
        .game
        .worlds
        .worlds
        .get(&id)
        .is_some_and(|d| d.folder.eq_ignore_ascii_case(folder) && d.loadable);
    out["saved"] = json!({
        "files": reps.len(),
        "loaded_by_the_game_loader": loaded,
        "note": "restart the game server to enter it (GM: /teleport <id> <x> <z>)",
    });
    if !loaded {
        out["warnings"] =
            json!(["the game's loader does not list the new world as loadable: undo it and look"]);
    }
    Ok(out)
}

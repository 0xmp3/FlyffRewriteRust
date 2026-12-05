//! The editor's first full loop reaches the game (`notes/editor-tools.md`, step 3): `flyff-editor`'s `respawn_edit`
//! moves the Small Aibatt respawn west of Flaris into the town centre, saved into a temporary editor layer; a v6
//! server started with `paths.editor_dir` on that layer spawns them there, a server without it does not. Lockstep
//! v6, seconds. `edited_npc_stands_in_game` does the same for an NPC moved with `npc_edit` (step 5);
//! `edited_monster_hp_in_game` for a monster's HP changed in `propMover.txt` with `data_edit` (the data editor). Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME` (only read: the layer is a temporary folder).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Context, Result, ensure};
use flyff_e2e::bot::WalkMode;
use flyff_e2e::bot::actions::combat::{AttackOpts, monsters_in_view};
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_editor::layer::EditorLayer;
use flyff_editor::{ProfilePaths, WorldTools, mcp};
use flyff_sim::num::Vec3;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The town centre of Flaris: about 100 m from the nearest Small Aibatt area.
const TARGET: [f32; 2] = [7000.0, 3300.0];

fn call(t: &WorldTools, name: &str, a: Value) -> Result<Value> {
    let c = mcp::call_tool(t, name, &a)?;
    Ok(serde_json::from_str(
        c[0]["text"].as_str().context("text")?,
    )?)
}

/// Moves the respawn under (6855, 3330) to a 20 m square around [`TARGET`] in a layer under `home`; returns the
/// layer's `data/` folder and the monster's prop id.
fn edit_layer(home: &Path) -> Result<(PathBuf, u32)> {
    let v6_home = PathBuf::from(std::env::var_os("FLYFF_V6_HOME").context("FLYFF_V6_HOME")?);
    let resource = PathBuf::from(std::env::var_os("FLYFF_RESOURCE").context("FLYFF_RESOURCE")?);
    let layer = EditorLayer::new(home, "main")?;
    let t = WorldTools::new(
        vec![ProfilePaths {
            name: "v6".into(),
            resource,
            overrides: Some(v6_home.join("overrides")),
            layer: Some(layer.clone()),
        }],
        home.join("maps"),
    );
    let p = call(&t, "point", json!({"x": 6855, "z": 3330}))?;
    let r = &p["respawns"][0];
    ensure!(r["what"] == "Small Aibatt", "unexpected respawn {r}");
    let (x, z) = (TARGET[0] as i32, TARGET[1] as i32);
    let out = call(
        &t,
        "respawn_edit",
        json!({"id": r["id"], "rect": [x - 10, z - 10, x + 10, z + 10], "pos": [TARGET[0], 100.0, TARGET[1]], "save": true}),
    )?;
    println!("editor: {}", out["diff"]);
    ensure!(out["saved"]["first_edit"] == true, "not saved: {out}");
    // `respawn3 5 <prop> ...`
    let prop = out["diff"]["+"]
        .as_str()
        .and_then(|l| l.split_whitespace().nth(2))
        .and_then(|s| s.parse().ok())
        .context("prop id")?;
    Ok((layer.data_dir(), prop))
}

/// Small Aibatts (`prop`) within 25 m of the bot at [`TARGET`] after some seconds there.
async fn aibatts_at_target(layer_data: Option<PathBuf>, prop: u32) -> Result<usize> {
    let label = if layer_data.is_some() {
        "with the layer"
    } else {
        "without"
    };
    let rig = Rig::v6_with(1, 1, |o| {
        if let Some(d) = layer_data {
            o.config_overrides.push((
                "paths.editor_dir".to_owned(),
                toml::Value::String(d.display().to_string()),
            ));
        }
    })
    .await?;
    let mut b = rig.bot(0).await?;
    b.expect_teleport();
    gm(
        &mut b,
        &format!("teleport 1 {:.0} {:.0}", TARGET[0], TARGET[1]),
        60,
    )
    .await?;
    b.wait_until(std::time::Duration::from_secs(30), |b| b.world_ready())
        .await?;
    b.run_frames(600).await?;
    let near: Vec<_> = monsters_in_view(&b)
        .into_iter()
        .filter(|m| m.prop == prop && m.dist < 25.0)
        .collect();
    println!("{label}: Small Aibatts within 25 m: {}", near.len());
    Ok(near.len())
}

#[test]
fn edited_respawn_spawns_in_game() {
    let home = tempfile::tempdir().unwrap();
    let (data, prop) = edit_layer(home.path()).unwrap();
    run_test(180, async move {
        let with = aibatts_at_target(Some(data), prop).await?;
        let without = aibatts_at_target(None, prop).await?;
        println!("with the layer: {with}, without: {without}");
        ensure!(with >= 5, "the edited respawn did not spawn at the target");
        ensure!(without == 0, "Small Aibatts at the target without the edit");
        Ok(())
    })
    .unwrap();
}

/// Step 5: `npc_edit` moves Juria (Flaris) 20 m east and turns her, in a layer under `home`; returns the layer's
/// `data/` folder, her old and her new position.
fn move_juria(home: &Path) -> Result<(PathBuf, [f32; 3], [f32; 3])> {
    let v6_home = PathBuf::from(std::env::var_os("FLYFF_V6_HOME").context("FLYFF_V6_HOME")?);
    let resource = PathBuf::from(std::env::var_os("FLYFF_RESOURCE").context("FLYFF_RESOURCE")?);
    let layer = EditorLayer::new(home, "main")?;
    let t = WorldTools::new(
        vec![ProfilePaths {
            name: "v6".into(),
            resource,
            overrides: Some(v6_home.join("overrides")),
            layer: Some(layer.clone()),
        }],
        home.join("maps"),
    );
    let f = call(&t, "find", json!({"text": "Juria"}))?;
    let j = &f["npcs_and_ctrls"][0];
    ensure!(j["character_key"] == "MaFl_Juria", "unexpected NPC {j}");
    let old: [f32; 3] = serde_json::from_value(j["pos"].clone())?;
    let new = [old[0] + 20.0, old[1], old[2]];
    let out = call(
        &t,
        "npc_edit",
        json!({"id": j["id"], "pos": new, "angle": 90, "save": true}),
    )?;
    println!("editor: {} -> {}", out["before"], out["after"]);
    ensure!(out["saved"]["first_edit"] == true, "not saved: {out}");
    Ok((layer.data_dir(), old, new))
}

#[test]
fn edited_npc_stands_in_game() {
    let home = tempfile::tempdir().unwrap();
    let (data, old, new) = move_juria(home.path()).unwrap();
    run_test(120, async move {
        let rig = Rig::v6_with(1, 1, |o| {
            o.config_overrides.push((
                "paths.editor_dir".to_owned(),
                toml::Value::String(data.display().to_string()),
            ));
        })
        .await?;
        let mut b = rig.bot(0).await?;
        b.expect_teleport();
        gm(
            &mut b,
            &format!("teleport 1 {:.0} {:.0}", new[0], new[2] + 10.0),
            60,
        )
        .await?;
        b.wait_until(std::time::Duration::from_secs(30), |b| b.world_ready())
            .await?;
        b.run_frames(120).await?;
        let juria = b
            .npcs_in_view()
            .into_iter()
            .find(|n| n.key == "MaFl_Juria")
            .context("Juria is not in view")?;
        let d_new = ((juria.pos.x - new[0]).powi(2) + (juria.pos.z - new[2]).powi(2)).sqrt();
        let d_old = ((juria.pos.x - old[0]).powi(2) + (juria.pos.z - old[2]).powi(2)).sqrt();
        println!(
            "Juria at {:?}: {d_new:.2} m from the edit, {d_old:.2} m from the original",
            juria.pos
        );
        ensure!(d_new < 0.5, "Juria is not where the edit put her");
        Ok(())
    })
    .unwrap();
}

/// Step 5: `terrain_edit` raises the corner of Madrigal's lands 12-5 / 13-6 (6656, 3072) by 5 m in a layer under
/// `home`; returns the layer's `data/` folder and the height before.
fn raise_corner(home: &Path) -> Result<(PathBuf, f64)> {
    let v6_home = PathBuf::from(std::env::var_os("FLYFF_V6_HOME").context("FLYFF_V6_HOME")?);
    let resource = PathBuf::from(std::env::var_os("FLYFF_RESOURCE").context("FLYFF_RESOURCE")?);
    let layer = EditorLayer::new(home, "main")?;
    let t = WorldTools::new(
        vec![ProfilePaths {
            name: "v6".into(),
            resource,
            overrides: Some(v6_home.join("overrides")),
            layer: Some(layer.clone()),
        }],
        home.join("maps"),
    );
    let before = call(&t, "point", json!({"x": 6656, "z": 3072}))?["terrain_height"]
        .as_f64()
        .context("terrain_height")?;
    let out = call(
        &t,
        "terrain_edit",
        json!({"x": 6656, "z": 3072, "radius": 20, "mode": "raise", "amount": 5, "hardness": 0.5, "save": true}),
    )?;
    println!(
        "editor: {} vertices, lands {}",
        out["vertices_changed"], out["lands"]
    );
    ensure!(
        out["saved"]["files"]
            .as_array()
            .is_some_and(|f| f.len() == 4),
        "not saved: {out}"
    );
    Ok((layer.data_dir(), before))
}

#[test]
fn raised_terrain_stands_in_game() {
    let home = tempfile::tempdir().unwrap();
    let (data, before) = raise_corner(home.path()).unwrap();
    run_test(120, async move {
        let rig = Rig::v6_with(1, 1, |o| {
            o.config_overrides.push((
                "paths.editor_dir".to_owned(),
                toml::Value::String(data.display().to_string()),
            ));
        })
        .await?;
        let mut b = rig.bot(0).await?;
        b.expect_teleport();
        gm(&mut b, "teleport 1 6656 3072", 60).await?;
        b.wait_until(std::time::Duration::from_secs(30), |b| b.world_ready())
            .await?;
        b.run_frames(120).await?;
        let y = f64::from(b.pos().context("no position")?.y);
        println!("the bot stands at y {y:.2} on the corner (the data's height {before:.2})");
        ensure!(
            (y - before - 5.0).abs() < 0.3,
            "the bot does not stand on the raised ground"
        );
        Ok(())
    })
    .unwrap();
}

/// Round 2: `respawn_add` writes a new Small Aibatt spawn at [`TARGET`] and `npc_add` a second Juria 8 m east of
/// it, in a layer under `home`; returns the layer's `data/` folder, the monster's prop id and the new NPC's place.
fn add_spawn_and_npc(home: &Path) -> Result<(PathBuf, u32, [f32; 2])> {
    let v6_home = PathBuf::from(std::env::var_os("FLYFF_V6_HOME").context("FLYFF_V6_HOME")?);
    let resource = PathBuf::from(std::env::var_os("FLYFF_RESOURCE").context("FLYFF_RESOURCE")?);
    let layer = EditorLayer::new(home, "main")?;
    let t = WorldTools::new(
        vec![ProfilePaths {
            name: "v6".into(),
            resource,
            overrides: Some(v6_home.join("overrides")),
            layer: Some(layer.clone()),
        }],
        home.join("maps"),
    );
    let r = call(
        &t,
        "respawn_add",
        json!({"what": "Small Aibatt", "x": TARGET[0], "z": TARGET[1], "count": 8, "half": 10, "save": true}),
    )?;
    println!("editor: {}", r["line"]);
    ensure!(r["saved"]["first_edit"] == true, "not saved: {r}");
    let prop = r["added"]["index"].as_u64().context("prop")? as u32;
    let at = [TARGET[0] + 8.0, TARGET[1]];
    let n = call(
        &t,
        "npc_add",
        json!({"key": "MaFl_Juria", "x": at[0], "z": at[1], "angle": 270, "save": true}),
    )?;
    println!("editor: NPC #{} {}", n["id"], n["from"]);
    ensure!(n.get("saved").is_some(), "not saved: {n}");
    Ok((layer.data_dir(), prop, at))
}

#[test]
fn added_spawn_and_npc_appear_in_game() {
    let home = tempfile::tempdir().unwrap();
    let (data, prop, at) = add_spawn_and_npc(home.path()).unwrap();
    run_test(120, async move {
        let aibatts = aibatts_at_target(Some(data.clone()), prop).await?;
        ensure!(aibatts >= 5, "the added respawn did not spawn: {aibatts}");
        let rig = Rig::v6_with(1, 1, |o| {
            o.config_overrides.push((
                "paths.editor_dir".to_owned(),
                toml::Value::String(data.display().to_string()),
            ));
        })
        .await?;
        let mut b = rig.bot(0).await?;
        b.expect_teleport();
        gm(
            &mut b,
            &format!("teleport 1 {:.0} {:.0}", at[0], at[1] + 10.0),
            60,
        )
        .await?;
        b.wait_until(std::time::Duration::from_secs(30), |b| b.world_ready())
            .await?;
        b.run_frames(120).await?;
        let jurias: Vec<_> = b
            .npcs_in_view()
            .into_iter()
            .filter(|n| n.key == "MaFl_Juria")
            .collect();
        let added = jurias
            .iter()
            .find(|n| ((n.pos.x - at[0]).powi(2) + (n.pos.z - at[1]).powi(2)).sqrt() < 0.5);
        println!(
            "Jurias in view: {}, the added one: {:?}",
            jurias.len(),
            added.map(|n| n.pos)
        );
        ensure!(
            added.is_some(),
            "the added Juria is not where npc_add put her"
        );
        Ok(())
    })
    .unwrap();
}

/// The data editor: `data_edit` sets the Small Aibatt's `dwAddHp` (171) to 5000 in `propMover.txt`, in a layer under
/// `home`; returns the layer's `data/` folder.
fn tough_aibatts(home: &Path) -> Result<PathBuf> {
    let v6_home = PathBuf::from(std::env::var_os("FLYFF_V6_HOME").context("FLYFF_V6_HOME")?);
    let resource = PathBuf::from(std::env::var_os("FLYFF_RESOURCE").context("FLYFF_RESOURCE")?);
    let layer = EditorLayer::new(home, "main")?;
    let t = WorldTools::new(
        vec![ProfilePaths {
            name: "v6".into(),
            resource,
            overrides: Some(v6_home.join("overrides")),
            layer: Some(layer.clone()),
        }],
        home.join("maps"),
    );
    let out = call(
        &t,
        "data_edit",
        json!({"file": "propMover.txt", "row": "MI_AIBATT1", "set": {"dwAddHp": 5000}, "save": true}),
    )?;
    println!("editor: {}", out["game"]["changes"]);
    ensure!(out["saved"]["first_edit"] == true, "not saved: {out}");
    Ok(layer.data_dir())
}

/// The highest HP a Small Aibatt (prop 20) shows after the bot's hits within 8 s of fighting one near the spawn
/// west of Flaris.
async fn aibatt_hp_after_hits(layer_data: Option<PathBuf>) -> Result<i32> {
    let rig = Rig::v6_with(1, 1, |o| {
        if let Some(d) = layer_data {
            o.config_overrides.push((
                "paths.editor_dir".to_owned(),
                toml::Value::String(d.display().to_string()),
            ));
        }
    })
    .await?;
    let mut b = rig.bot(0).await?;
    b.expect_teleport();
    gm(&mut b, "teleport 1 6855 3330", 60).await?;
    b.wait_until(std::time::Duration::from_secs(30), |b| b.world_ready())
        .await?;
    b.run_frames(300).await?;
    let mon = monsters_in_view(&b)
        .into_iter()
        .filter(|m| m.prop == 20)
        .min_by(|a, c| a.dist.total_cmp(&c.dist))
        .context("no Small Aibatt in view")?;
    let mut opts = AttackOpts::melee();
    opts.within = std::time::Duration::from_secs(8);
    let o = b.attack_until_dead(mon.id, mon.pos, opts).await?;
    let hps: Vec<i32> = b
        .fight()
        .dealt
        .iter()
        .filter(|h| h.defender == mon.id && h.damage > 0)
        .map(|h| h.hp_after)
        .collect();
    println!(
        "hits on the Small Aibatt: {} (killed {}), HP after them: {hps:?}",
        hps.len(),
        o.killed
    );
    hps.into_iter().max().context("no hit landed")
}

#[test]
fn edited_monster_hp_in_game() {
    let home = tempfile::tempdir().unwrap();
    let data = tough_aibatts(home.path()).unwrap();
    run_test(180, async move {
        let with = aibatt_hp_after_hits(Some(data)).await?;
        let without = aibatt_hp_after_hits(None).await?;
        println!("highest HP after a hit: with the layer {with}, without {without}");
        ensure!(with > 4000, "the edited HP is not in game: {with}");
        ensure!(
            without < 171,
            "a Small Aibatt has more than 171 HP without the edit: {without}"
        );
        Ok(())
    })
    .unwrap();
}

/// Attribute painting: `terrain_edit` mode `attribute` makes the ground under the Small Aibatt spawn west of Flaris
/// (rect 6812..6860 x 3304..3352) no-walk, in a layer under `home`; returns the layer's `data/` folder.
fn nowalk_spawn(home: &Path) -> Result<PathBuf> {
    let v6_home = PathBuf::from(std::env::var_os("FLYFF_V6_HOME").context("FLYFF_V6_HOME")?);
    let resource = PathBuf::from(std::env::var_os("FLYFF_RESOURCE").context("FLYFF_RESOURCE")?);
    let layer = EditorLayer::new(home, "main")?;
    let t = WorldTools::new(
        vec![ProfilePaths {
            name: "v6".into(),
            resource,
            overrides: Some(v6_home.join("overrides")),
            layer: Some(layer.clone()),
        }],
        home.join("maps"),
    );
    let out = call(
        &t,
        "terrain_edit",
        json!({"x": 6836, "z": 3328, "radius": 40, "mode": "attribute", "attribute": "nowalk", "shape": "square", "save": true}),
    )?;
    println!(
        "editor: {} vertices made {}",
        out["vertices_changed"], out["attribute"]
    );
    ensure!(
        out["saved"]["files"]
            .as_array()
            .is_some_and(|f| !f.is_empty()),
        "not saved: {out}"
    );
    let p = call(&t, "point", json!({"x": 6836, "z": 3328}))?;
    println!("point after the edit: attribute {}", p["height_attribute"]);
    ensure!(
        p["height_attribute"] != "none",
        "point still reads no attribute: {}",
        p["height_attribute"]
    );
    Ok(layer.data_dir())
}

/// Small Aibatts (prop 20) within 40 m of the spawn's centre after some seconds there.
async fn aibatts_at_spawn(layer_data: Option<PathBuf>) -> Result<usize> {
    let rig = Rig::v6_with(1, 1, |o| {
        if let Some(d) = layer_data {
            o.config_overrides.push((
                "paths.editor_dir".to_owned(),
                toml::Value::String(d.display().to_string()),
            ));
        }
    })
    .await?;
    let mut b = rig.bot(0).await?;
    b.expect_teleport();
    gm(&mut b, "teleport 1 6836 3328", 60).await?;
    b.wait_until(std::time::Duration::from_secs(30), |b| b.world_ready())
        .await?;
    b.run_frames(600).await?;
    Ok(monsters_in_view(&b)
        .into_iter()
        .filter(|m| m.prop == 20 && m.dist < 40.0)
        .count())
}

#[test]
fn painted_nowalk_ground_stops_the_spawn() {
    let home = tempfile::tempdir().unwrap();
    let data = nowalk_spawn(home.path()).unwrap();
    run_test(180, async move {
        let with = aibatts_at_spawn(Some(data)).await?;
        let without = aibatts_at_spawn(None).await?;
        println!("Small Aibatts at the spawn: with the no-walk paint {with}, without {without}");
        ensure!(
            without >= 3,
            "no Small Aibatts at their spawn without the edit: {without}"
        );
        ensure!(with == 0, "Small Aibatts spawned on no-walk ground: {with}");
        Ok(())
    })
    .unwrap();
}

/// Ctrls and items as new placements: `npc_add ctrl` puts a new Small Treasure Chest at [`TARGET`] and
/// `respawn_add kind item` four Remantis Laccottes on the ground 10 m west of it, in a layer under `home`; returns
/// the layer's `data/` folder, the chest's prop and the item spot.
fn add_chest_and_items(home: &Path) -> Result<(PathBuf, u32, [f32; 2])> {
    let v6_home = PathBuf::from(std::env::var_os("FLYFF_V6_HOME").context("FLYFF_V6_HOME")?);
    let resource = PathBuf::from(std::env::var_os("FLYFF_RESOURCE").context("FLYFF_RESOURCE")?);
    let layer = EditorLayer::new(home, "main")?;
    let t = WorldTools::new(
        vec![ProfilePaths {
            name: "v6".into(),
            resource,
            overrides: Some(v6_home.join("overrides")),
            layer: Some(layer.clone()),
        }],
        home.join("maps"),
    );
    let c = call(
        &t,
        "npc_add",
        json!({"ctrl": "Small Treasure Chest", "x": TARGET[0], "z": TARGET[1], "save": true}),
    )?;
    println!("editor: ctrl #{} {}", c["id"], c["from"]);
    ensure!(c.get("saved").is_some(), "not saved: {c}");
    let models = call(
        &t,
        "models",
        json!({"kind": "ctrl", "query": "Small Treasure Chest"}),
    )?;
    let prop = models["models"][0]["index"].as_u64().context("ctrl prop")? as u32;
    let at = [TARGET[0] - 10.0, TARGET[1]];
    let i = call(
        &t,
        "respawn_add",
        json!({"kind": "item", "what": "Remantis Laccotte", "x": at[0], "z": at[1], "count": 4, "half": 3, "save": true}),
    )?;
    println!("editor: {}", i["line"]);
    ensure!(i.get("saved").is_some(), "not saved: {i}");
    Ok((layer.data_dir(), prop, at))
}

#[test]
fn added_chest_and_ground_items_appear_in_game() {
    let home = tempfile::tempdir().unwrap();
    let (data, prop, at) = add_chest_and_items(home.path()).unwrap();
    run_test(120, async move {
        let rig = Rig::v6_with(1, 1, |o| {
            o.config_overrides.push((
                "paths.editor_dir".to_owned(),
                toml::Value::String(data.display().to_string()),
            ));
        })
        .await?;
        let mut b = rig.bot(0).await?;
        b.expect_teleport();
        gm(
            &mut b,
            &format!("teleport 1 {:.0} {:.0}", TARGET[0] - 5.0, TARGET[1] + 5.0),
            60,
        )
        .await?;
        b.wait_until(std::time::Duration::from_secs(30), |b| b.world_ready())
            .await?;
        b.run_frames(600).await?;
        let chest = b.ctrls_in_view().into_iter().find(|c| {
            c.prop == prop
                && ((c.pos.x - TARGET[0]).powi(2) + (c.pos.z - TARGET[1]).powi(2)).sqrt() < 0.5
        });
        let items: Vec<_> = b
            .ground_items_within(30.0)
            .into_iter()
            .filter(|(_, p)| (p.x - at[0]).abs() <= 3.5 && (p.z - at[1]).abs() <= 3.5)
            .collect();
        println!(
            "the added chest: {:?}; ground items in the item rect: {}",
            chest.as_ref().map(|c| c.pos),
            items.len()
        );
        ensure!(
            chest.is_some(),
            "the added chest is not where npc_add put it"
        );
        ensure!(items.len() >= 4, "the item spawn put {} items", items.len());
        Ok(())
    })
    .unwrap();
}

/// `world_new` ("can it actually do this", 2026-12-06): a brand-new 2 x 2 world `WdSandbox`, flat at y 120, made in a
/// layer under `home`; returns the layer's `data/` folder and the new world's id.
fn new_world(home: &Path) -> Result<(PathBuf, u32)> {
    let v6_home = PathBuf::from(std::env::var_os("FLYFF_V6_HOME").context("FLYFF_V6_HOME")?);
    let resource = PathBuf::from(std::env::var_os("FLYFF_RESOURCE").context("FLYFF_RESOURCE")?);
    let layer = EditorLayer::new(home, "main")?;
    let t = WorldTools::new(
        vec![ProfilePaths {
            name: "v6".into(),
            resource,
            overrides: Some(v6_home.join("overrides")),
            layer: Some(layer.clone()),
        }],
        home.join("maps"),
    );
    let w = call(
        &t,
        "world_new",
        json!({"folder": "WdSandbox", "width": 2, "length": 2, "height": 120, "template": "WdMadrigal", "save": true}),
    )?;
    println!("editor: world {} {}", w["id"], w["world_inc_line"]);
    ensure!(
        w["saved"]["loaded_by_the_game_loader"] == true,
        "not loaded: {w}"
    );
    Ok((layer.data_dir(), w["id"].as_u64().context("id")? as u32))
}

#[test]
fn a_new_world_can_be_entered() {
    let home = tempfile::tempdir().unwrap();
    let (data, id) = new_world(home.path()).unwrap();
    run_test(120, async move {
        let rig = Rig::v6_with(1, 1, |o| {
            o.config_overrides.push((
                "paths.editor_dir".to_owned(),
                toml::Value::String(data.display().to_string()),
            ));
        })
        .await?;
        let mut b = rig.bot(0).await?;
        b.expect_teleport();
        gm(&mut b, &format!("teleport {id} 500 520"), 60).await?;
        b.wait_until(std::time::Duration::from_secs(30), |b| {
            b.world_ready() && b.world().world.as_ref().is_some_and(|w| w.id == id)
        })
        .await?;
        b.run_frames(180).await?;
        let w = b.world().world.clone().context("no world")?;
        let pos = b.pos().context("no position")?;
        println!(
            "in world {} ({}, {:?} lands): standing at {pos:?}",
            w.id, w.folder, w.lands
        );
        ensure!(w.folder == "wdsandbox", "entered {}", w.folder);
        ensure!(
            (pos.y - 120.0).abs() < 0.5,
            "not on the new ground (y 120): {pos:?}"
        );
        // and it walks on it
        let start = pos;
        b.walk_to(
            Vec3::new(start.x + 20.0, start.y, start.z),
            WalkMode::Click,
            1.5,
        )
        .await?;
        let end = b.pos().context("no position")?;
        println!("walked to {end:?}");
        ensure!((end.x - start.x).abs() > 15.0, "did not walk: {end:?}");
        ensure!((end.y - 120.0).abs() < 0.5, "left the ground: {end:?}");
        Ok(())
    })
    .unwrap();
}

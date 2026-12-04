//! The editor's first full loop reaches the game (`notes/editor-tools.md`, step 3): `flyff-editor`'s `respawn_edit`
//! moves the Small Aibatt respawn west of Flaris into the town centre, saved into a temporary editor layer; a v6
//! server started with `paths.editor_dir` on that layer spawns them there, a server without it does not. Lockstep
//! v6, seconds. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME` (only read: the layer is a temporary folder).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Context, Result, ensure};
use flyff_e2e::bot::actions::combat::monsters_in_view;
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_editor::layer::EditorLayer;
use flyff_editor::{ProfilePaths, WorldTools, mcp};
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

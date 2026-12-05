//! Round 4 of the world editor feature plan: the colour brush, the water brush and the land layers. The rules on
//! synthetic lands, then the loop on a temporary editor layer over the v6 data: dry run, save, only the asked part
//! of each land changes (parsed back and compared), revert.
//! `cargo test --profile fasttest -p flyff-editor --test surface_edit -- --nocapture`

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use flyff_editor::layer::EditorLayer;
use flyff_editor::world::surface::{
    Colour, LandAt, WaterKind, WaterStroke, colour_land, layer_stats, parse_rgb, water_land,
};
use flyff_editor::{ProfilePaths, WorldTools, default_profiles, mcp, repo_root};
use flyff_formats::lnd::{LandFile, LandLayer, LandOptions, LayerMode, Layers, WaterPatch};
use serde_json::{Value, json};

fn layer(tex: u16, a: u32, enable: i32) -> LandLayer {
    LandLayer {
        texture_id: tex,
        patch_enable: vec![enable; 256],
        light_map: vec![(a << 24) | 0x007F_7F7F; 128 * 128],
    }
}

const LAND: LandAt = LandAt {
    origin: [0.0, 0.0],
    span: 512.0,
};

#[test]
fn colour_rule() {
    assert_eq!(parse_rgb("#ff8000").unwrap(), [255, 128, 0]);
    assert_eq!(parse_rgb("7f7f7f").unwrap(), [127, 127, 127]);
    assert!(parse_rgb("#fff").is_err() && parse_rgb("#gg0000").is_err());
    let mut layers = vec![layer(1, 255, 1), layer(2, 90, 1)];
    let at = 10.0 * 512.0 / 112.0;
    let c = Colour {
        x: at,
        z: at,
        radius: 3.0,
        hardness: 1.0,
        strength: 1.0,
        rgb: [255, 0, 0],
    };
    let n = colour_land(&mut layers, &LAND, &c);
    assert!(n >= 1);
    let i = 10 * 128 + 10;
    // every layer gets the colour, each keeps its alpha
    assert_eq!(layers[0].light_map[i], 0xFFFF_0000);
    assert_eq!(layers[1].light_map[i], (90 << 24) | 0x00FF_0000);
    assert_eq!(
        layers[1].light_map[0],
        (90 << 24) | 0x007F_7F7F,
        "a texel outside the brush changed"
    );
    // half strength goes half way
    let mut l2 = vec![layer(1, 255, 1)];
    colour_land(
        &mut l2,
        &LAND,
        &Colour {
            strength: 0.5,
            rgb: [255, 255, 255],
            ..c
        },
    );
    assert_eq!(l2[0].light_map[i] & 0xff, 191);
}

#[test]
fn water_rule() {
    let mut water = vec![WaterPatch { height: 7, tex: 0 }; 256];
    // a patch is 32 m; the point inside patch (2, 3), radius 0: that one patch only
    let mut w = WaterStroke {
        x: 2.5 * 32.0,
        z: 3.2 * 32.0,
        radius: 0.0,
        kind: WaterKind::Water,
        height: 120,
        set: 1,
    };
    assert_eq!(water_land(&mut water, &LAND, &w), 1);
    assert_eq!(
        water[3 * 16 + 2],
        WaterPatch {
            height: 120,
            tex: 2 | (1 << 2)
        }
    );
    assert_eq!(
        water_land(&mut water, &LAND, &w),
        0,
        "the same stroke twice changed something"
    );
    // radius 40 m around a patch centre: that patch and its 4 edge neighbours (centres 32 m away), not the diagonals
    w.x = 8.5 * 32.0;
    w.z = 8.5 * 32.0;
    w.radius = 40.0;
    w.kind = WaterKind::Cloud;
    assert_eq!(water_land(&mut water, &LAND, &w), 5);
    assert_eq!(
        water[8 * 16 + 8],
        WaterPatch { height: 7, tex: 1 },
        "cloud must keep the height byte"
    );
    w.kind = WaterKind::None;
    assert_eq!(water_land(&mut water, &LAND, &w), 5);
    assert_eq!(water[8 * 16 + 9], WaterPatch { height: 7, tex: 0 });
}

#[test]
fn layer_stats_rule() {
    // layer 0 everywhere, layer 1 at alpha 255 on patch 0 only
    let mut top = layer(2, 0, 0);
    top.patch_enable[0] = 1;
    for tz in 0..7 {
        for tx in 0..7 {
            top.light_map[tz * 128 + tx] = 0xFF7F_7F7F;
        }
    }
    let s = layer_stats(&[layer(1, 0, 1), top]);
    // layer 0 draws in full where it is a patch's first layer, whatever its alpha
    assert_eq!(s[0]["covers"], 113 * 113);
    assert_eq!(s[1]["covers"], 49);
    assert_eq!(s[1]["on_top"], 49);
    assert_eq!(s[0]["on_top"], 113 * 113 - 49);
    assert_eq!(s[1]["patches"], 1);
}

fn call(t: &WorldTools, name: &str, a: Value) -> Value {
    let c = mcp::call_tool(t, name, &a).unwrap();
    serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap()
}

fn parse(bytes: &[u8]) -> LandFile {
    flyff_formats::lnd::parse(
        bytes,
        &LandOptions {
            layers: LayerMode::Load,
        },
    )
    .unwrap()
    .value
}

fn loaded(f: &LandFile) -> &[LandLayer] {
    match &f.layers {
        Layers::Loaded(l) => l,
        _ => panic!("layers not loaded"),
    }
}

#[test]
fn surface_loop_on_madrigal() {
    let repo = repo_root(None);
    let v6 = default_profiles(&repo).remove(0);
    if !v6.resource.join("Masquerade.prj").is_file() {
        eprintln!("skipped: no v6 data at {}", v6.resource.display());
        return;
    }
    let Some(overrides) = v6.overrides.clone().filter(|o| o.is_dir()) else {
        eprintln!("skipped: no v6 overrides (set FLYFF_V6_HOME)");
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let layer_dir = EditorLayer::new(home.path(), "main").unwrap();
    let t = WorldTools::new(
        vec![ProfilePaths {
            name: "v6".into(),
            resource: v6.resource.clone(),
            overrides: Some(overrides.clone()),
            layer: Some(layer_dir.clone()),
        }],
        home.path().join("maps"),
    );
    let base = |rel: &str| -> Vec<u8> {
        let o = overrides.join(rel);
        std::fs::read(if o.is_file() {
            o
        } else {
            v6.resource.join(rel)
        })
        .unwrap()
    };
    let edited = |rel: &str| std::fs::read(layer_dir.data_dir().join(rel)).unwrap();

    // ---- colour on the corner of lands 12-5, 13-5, 12-6, 13-6
    let (x, z) = (6656.0, 3072.0);
    let args =
        json!({"x": x, "z": z, "radius": 20, "rgb": "#c04020", "strength": 1, "hardness": 0.5});
    let dry = call(&t, "terrain_colour", args.clone());
    println!("{}", serde_json::to_string_pretty(&dry).unwrap());
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["lands"].as_array().unwrap().len(), 4);
    assert!(!layer_dir.data_dir().exists(), "a dry run wrote something");
    let mut save = args.clone();
    save["save"] = json!(true);
    let saved = call(&t, "terrain_colour", save);
    assert_eq!(saved["saved"]["files"].as_array().unwrap().len(), 4);
    let mut corner = Vec::new();
    for (lx, lz) in [(12usize, 5usize), (13, 5), (12, 6), (13, 6)] {
        let rel = format!("world/wdmadrigal/wdmadrigal{lx:02}-{lz:02}.lnd");
        let (a, b) = (parse(&base(&rel)), parse(&edited(&rel)));
        assert!(
            a.heights == b.heights
                && a.water == b.water
                && a.objects == b.objects
                && a.sfx == b.sfx
        );
        let (la, lb) = (loaded(&a), loaded(&b));
        assert_eq!(la.len(), lb.len());
        for (x, y) in la.iter().zip(lb) {
            assert_eq!(x.texture_id, y.texture_id);
            assert_eq!(x.patch_enable, y.patch_enable);
            assert!(
                x.light_map
                    .iter()
                    .zip(&y.light_map)
                    .all(|(p, q)| p >> 24 == q >> 24),
                "{rel}: an alpha changed"
            );
        }
        // the corner texel: (0 or 112) on each axis, full weight, the asked colour in every layer
        let tx = if lx == 12 { 112 } else { 0 };
        let tz = if lz == 5 { 112 } else { 0 };
        let rgbs: Vec<u32> = lb
            .iter()
            .map(|l| l.light_map[tz * 128 + tx] & 0x00FF_FFFF)
            .collect();
        assert!(rgbs.iter().all(|c| *c == 0x00C0_4020), "{rel}: {rgbs:x?}");
        corner.push(rgbs[0]);
    }
    println!("the corner texel in the four lands: {corner:x?}");

    // ---- water: the patch under a point of land 13-6 and its neighbours
    let wargs =
        json!({"x": 6800, "z": 3200, "radius": 40, "kind": "water", "height": 90, "set": 0});
    let wdry = call(&t, "water_edit", wargs.clone());
    println!("{}", serde_json::to_string_pretty(&wdry).unwrap());
    assert_eq!(wdry["dry_run"], true);
    let mut ws = wargs.clone();
    ws["save"] = json!(true);
    let wsaved = call(&t, "water_edit", ws);
    let n = wsaved["patches_changed"].as_u64().unwrap();
    assert!(n >= 1, "{wsaved}");
    let rel = "world/wdmadrigal/wdmadrigal13-06.lnd";
    let (a, b) = (parse(&edited(rel)), parse(&base(rel)));
    let under = b.water_at(
        ((6800 - 13 * 512) / 32) as usize,
        ((3200 - 6 * 512) / 32) as usize,
    );
    assert!(under.is_some());
    let now = a
        .water_at(
            ((6800 - 13 * 512) / 32) as usize,
            ((3200 - 6 * 512) / 32) as usize,
        )
        .unwrap();
    assert_eq!(now, WaterPatch { height: 90, tex: 2 });
    // the colour of this land stays (its layers came from the colour stroke), only water changed since
    assert!(a.heights == b.heights && a.objects == b.objects);
    // the same stroke again changes nothing
    let again = call(&t, "water_edit", wargs);
    assert_eq!(again["unchanged"], true);

    // ---- the layers of a land, and a delete (dry run only: the land keeps them)
    let list = call(&t, "land_layers", json!({"land": [13, 6]}));
    println!("{}", serde_json::to_string_pretty(&list).unwrap());
    let layers = list["layers"].as_array().unwrap();
    assert!(!layers.is_empty());
    let shown: u64 = layers.iter().map(|l| l["on_top"].as_u64().unwrap()).sum();
    assert!(shown <= 113 * 113);
    // some layer of a few nearby lands can be deleted without holes; and the bottom one usually not
    let mut deleted = false;
    'lands: for (lx, lz) in [(13u16, 6u16), (12, 6), (13, 5), (12, 5), (10, 10)] {
        let list = call(&t, "land_layers", json!({"land": [lx, lz]}));
        let n = list["layers"].as_array().unwrap().len();
        for i in (1..n).rev() {
            if let Ok(c) = mcp::call_tool(
                &t,
                "land_layer_delete",
                &json!({"land": [lx, lz], "index": i}),
            ) {
                let v: Value = serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap();
                println!("delete layer {i} of {lx}-{lz}: {v}");
                assert_eq!(v["dry_run"], true);
                assert_eq!(v["lands"][0]["layers_left"], n - 1);
                deleted = true;
                break 'lands;
            }
        }
    }
    assert!(deleted, "no layer of the lands tried could be deleted");
    let before = call(&t, "layer", json!({"action": "list"}))["files"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(before, 4, "a dry run wrote a file");

    // ---- refusals
    for (tool, bad) in [
        (
            "terrain_colour",
            json!({"x": x, "z": z, "radius": 0, "rgb": "#ffffff"}),
        ),
        (
            "terrain_colour",
            json!({"x": x, "z": z, "radius": 10, "rgb": "white"}),
        ),
        ("water_edit", json!({"x": x, "z": z, "kind": "water"})),
        (
            "water_edit",
            json!({"x": x, "z": z, "kind": "lava", "height": 3}),
        ),
        (
            "water_edit",
            json!({"x": x, "z": z, "kind": "water", "height": 300}),
        ),
        ("land_layers", json!({"land": [999, 0]})),
        ("land_layer_delete", json!({"land": [13, 6], "index": 99})),
    ] {
        assert!(
            mcp::call_tool(&t, tool, &bad).is_err(),
            "{tool} accepted {bad}"
        );
    }

    // ---- revert
    for f in call(&t, "layer", json!({"action": "list"}))["files"]
        .as_array()
        .unwrap()
    {
        call(
            &t,
            "layer",
            json!({"action": "revert", "path": f["path"].as_str().unwrap()}),
        );
    }
    assert!(
        call(&t, "layer", json!({"action": "list"}))["files"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

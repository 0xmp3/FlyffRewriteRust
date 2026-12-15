//! The VS19 port's loader fixes (`Documents\Flyff\notes\vs19-port-plan.md`, session 1): each check runs on the
//! retail V15 Resource (VS19, `FLYFF_RESOURCE_VS19`) with retail's exact values, and on VS22 (`FLYFF_RESOURCE`)
//! unchanged. Both the server's data and what the client receives (the data bundles) are checked.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::float_cmp)]

use ours_testbot::{Bot, get_json};
use ours_testkit::{TestServer, TestServerOptions, require_both_resources};
use serde_json::Value;
use std::path::PathBuf;

fn start(resource: PathBuf) -> TestServer {
    TestServer::start(TestServerOptions {
        resource: Some(resource),
        ..Default::default()
    })
    .unwrap()
}

/// A data bundle as the client fetches it: `/data/manifest.json`, then the bundle's file.
fn bundle(server: &TestServer, name: &str) -> Value {
    let (status, manifest) = get_json(server.addr(), "/data/manifest.json").unwrap();
    assert_eq!(status, 200, "{manifest}");
    let url = find_url(&manifest, name).unwrap_or_else(|| panic!("no bundle {name} in {manifest}"));
    let path = url.trim_start_matches("http://").to_owned();
    let path = if path.starts_with('/') {
        path
    } else {
        format!("/data/{path}")
    };
    let (status, body) = get_json(server.addr(), &path).unwrap();
    assert_eq!(status, 200, "{path}");
    body
}

/// The file of bundle `name` in the manifest, whatever its exact shape (a map or a list of entries).
fn find_url(manifest: &Value, name: &str) -> Option<String> {
    let entries: Vec<&Value> = match manifest.get("bundles")? {
        Value::Object(m) => vec![m.get(name)?],
        Value::Array(a) => a
            .iter()
            .filter(|e| e.get("name").and_then(Value::as_str) == Some(name))
            .collect(),
        _ => return None,
    };
    let e = entries.first()?;
    for key in ["url", "file", "path"] {
        if let Some(s) = e.get(key).and_then(Value::as_str) {
            return Some(s.to_owned());
        }
    }
    e.as_str().map(str::to_owned)
}

/// `(attack_speed, max_hp, blocking, yoyo, critical, bow)` of `job` in the client's `tables` bundle.
fn client_job(tables: &Value, job: u64) -> [f64; 6] {
    let row = tables["data"]["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"].as_u64() == Some(job))
        .unwrap_or_else(|| panic!("job {job} missing from the tables bundle"));
    let p = &row["prop"];
    let f = |k: &str| {
        p[k].as_f64()
            .unwrap_or_else(|| panic!("job {job} prop.{k}: {p}"))
    };
    [
        f("attack_speed"),
        f("factor_max_hp"),
        f("blocking"),
        f("melee_yoyo"),
        f("critical"),
        f("melee_bow"),
    ]
}

/// B84: retail rows have 17 values (`... WAND, BLOCKING, YOYO, CRITICAL`), VS22's 18 (`... YOYO, BOW, BLOCK, CRITICAL`).
#[test]
fn job_table_reads_both_layouts() {
    let (vs19, vs22) = require_both_resources!();

    // VS19 `propJob.inc`: JOB_VAGRANT 75.0 0.9 0.3 0.3 1.0 1.2 0.5 0.5 4.5 5.5 0.8 3.0 5.0 6.0 0.2 4.2 1.0,
    // JOB_MERCENARY 80.0 1.5 ... 6.0 0.8 4.2 1.0, JOB_KNIGHT_MASTER (16) 60.0 2.0 ... 1.0 4.2 1.0.
    let server = start(vs19);
    let data = server.handle().data();
    let all = (0..32).filter(|&j| data.jobs.prop(j).is_some()).count();
    assert_eq!(all, 32, "VS19: every job has its row");
    let v = data.jobs.prop(0).unwrap();
    assert_eq!(
        (
            v.attack_speed,
            v.factor_max_hp,
            v.factor_max_mp,
            v.factor_max_fp
        ),
        (75.0, 0.9, 0.3, 0.3)
    );
    assert_eq!(
        (
            v.melee_swd,
            v.melee_axe,
            v.melee_staff,
            v.melee_stick,
            v.melee_knuckle,
            v.magic_wand
        ),
        (4.5, 5.5, 0.8, 3.0, 5.0, 6.0)
    );
    assert_eq!(
        (v.blocking, v.melee_yoyo, v.critical, v.melee_bow),
        (0.2, 4.2, 1.0, 5.0)
    );
    let m = data.jobs.prop(1).unwrap();
    assert_eq!(
        (m.attack_speed, m.factor_def, m.blocking),
        (80.0, 1.35, 0.8)
    );
    let km = data.jobs.prop(16).unwrap();
    assert_eq!(
        (km.attack_speed, km.factor_max_hp, km.blocking),
        (60.0, 2.0, 1.0)
    );
    let tables = bundle(&server, "tables");
    assert_eq!(client_job(&tables, 0), [75.0, 0.9, 0.2, 4.2, 1.0, 5.0]);
    assert_eq!(client_job(&tables, 1), [80.0, 1.5, 0.8, 4.2, 1.0, 5.0]);
    drop(data);
    assert_eq!(server.shutdown(), 0);

    // VS22 `propJob.inc` unchanged: JOB_VAGRANT 50.0 2.0 ... YOYO 5.0 BOW 5.0 BLOCK 0.0 CRITICAL 0.0,
    // JOB_MERCENARY 75.0.
    let server = start(vs22);
    let data = server.handle().data();
    let all = (0..32).filter(|&j| data.jobs.prop(j).is_some()).count();
    assert_eq!(all, 32, "VS22: every job has its row");
    let v = data.jobs.prop(0).unwrap();
    assert_eq!(
        (v.attack_speed, v.factor_max_hp, v.melee_knuckle),
        (50.0, 2.0, 7.0)
    );
    assert_eq!(
        (v.melee_yoyo, v.melee_bow, v.blocking, v.critical),
        (5.0, 5.0, 0.0, 0.0)
    );
    let tables = bundle(&server, "tables");
    assert_eq!(client_job(&tables, 0), [50.0, 2.0, 0.0, 5.0, 0.0, 5.0]);
    assert_eq!(client_job(&tables, 1)[0], 75.0);
    drop(data);
    assert_eq!(server.shutdown(), 0);
}

/// `(day, hour, minute)` of every Guild Siege auto-open line the server loaded.
fn siege_opens(server: &TestServer) -> Vec<(i32, i32, i32)> {
    let data = server.handle().data();
    data.guild
        .combat
        .auto_open
        .iter()
        .map(|l| (l.day, l.hour, l.minute))
        .collect()
}

/// B85: the main server reads only `AUTO_OPEN_IDC`. VS19's `GuildCombat.txt` has IDC `7 18 30` and a TEST block
/// of seven `d 17 00` lines; VS22's has IDC `7 18 00` only (the other days commented out).
#[test]
fn guild_siege_reads_only_the_main_server_block() {
    let (vs19, vs22) = require_both_resources!();
    let server = start(vs19);
    assert_eq!(
        siege_opens(&server),
        vec![(7, 18, 30)],
        "VS19: Saturday 18:30 only"
    );
    assert_eq!(server.handle().data().guild.combat.last_open_day, 7);
    assert_eq!(server.shutdown(), 0);
    let server = start(vs22);
    assert_eq!(siege_opens(&server), vec![(7, 18, 0)], "VS22 unchanged");
    assert_eq!(server.shutdown(), 0);
}

/// The texture of every atlas in the client's `ui-atlases` bundle, by the atlas's `.inc` key.
fn atlas_textures(server: &TestServer) -> Vec<(String, String)> {
    let b = bundle(server, "ui-atlases");
    b["data"]["atlases"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v["texture"].as_str().unwrap_or("").to_owned()))
        .collect()
}

/// B83: retail keeps window art and atlases in `Theme\Default\` (+ `Theme\English\`) and its `.inc` files name
/// `Theme\Default\x`; `/res` serves only flat `theme/`. On VS19 with NO overrides every atlas must load from a flat
/// path; VS22 (flat already) keeps the same 39 atlases on the same textures.
#[test]
fn theme_atlases_resolve_flat_on_both() {
    let (vs19, vs22) = require_both_resources!();
    let server = start(vs19);
    let t = atlas_textures(&server);
    assert_eq!(server.shutdown(), 0);
    eprintln!("VS19: {} atlases", t.len());
    for (k, tex) in &t {
        // the two non-atlas texts of Theme/ have no texture (upstream's `atlas.rs` header)
        let text_only = k == "theme/openning.inc" || k == "theme/texbannerlist.inc";
        assert!(text_only || !tex.is_empty(), "VS19 {k}: no texture found");
        assert!(
            !tex.starts_with("theme/default/") && !tex.starts_with("theme/english/"),
            "VS19 {k}: texture {tex} is under a folder /res never serves"
        );
    }
    let get = |k: &str| t.iter().find(|(a, _)| a == k).map(|(_, b)| b.as_str());
    assert_eq!(
        get("theme/texdialogbox.inc"),
        Some("theme/texdialogbox.bmp")
    );
    assert!(
        get("theme/texchatemoticon.inc").is_some(),
        "the UTF-16 emoticon atlas"
    );

    let server = start(vs22);
    let t22 = atlas_textures(&server);
    assert_eq!(server.shutdown(), 0);
    assert_eq!(t22.len(), 39, "VS22: upstream's 39 atlases");
    let get22 = |k: &str| t22.iter().find(|(a, _)| a == k).map(|(_, b)| b.as_str());
    assert_eq!(
        get22("theme/texdialogbox.inc"),
        Some("theme/texdialogbox.bmp")
    );
}

/// Sends a `CreatePlayer` with `hair` / `head`; `true` when the character list then shows it.
fn create_with(
    bot: &mut Bot,
    server: &TestServer,
    slot: u32,
    name: &str,
    hair: u32,
    head: u32,
) -> bool {
    bot.char_list = None;
    bot.send(flyff_proto::pb::client_envelope::Msg::CreatePlayer(
        flyff_proto::pb::CreatePlayer {
            slot,
            name: name.to_owned(),
            skin_set: 0,
            hair_mesh: hair,
            sex: 1,
            head_mesh: head,
            bank_pin: "1234".to_owned(),
        },
    ))
    .unwrap();
    let want = name.to_owned();
    bot.wait_until(server, 60, "the new character", |b| {
        b.closed().is_some()
            || b.char_list
                .as_ref()
                .is_some_and(|c| c.slots.iter().any(|s| s.name == want))
    })
    .is_ok()
        && bot.closed().is_none()
}

/// Plan 1.4: character creation takes `MAX_BASE_HAIR` / `MAX_DEFAULT_HEAD` from the loaded `defineNeuz.h`
/// (VS19 5 / 5, VS22 10 / 11): the client's `tables.creation` and the lobby's check.
#[test]
fn creation_ranges_come_from_the_data() {
    let (vs19, vs22) = require_both_resources!();
    let server = start(vs19);
    let tables = bundle(&server, "tables");
    assert_eq!(tables["data"]["creation"]["hair"], 5);
    assert_eq!(tables["data"]["creation"]["head"], 5);
    let mut bot = Bot::connect(&server, "nineteena").unwrap();
    assert!(
        !create_with(&mut bot, &server, 0, "HairSix", 5, 0),
        "VS19: hair 5 refused"
    );
    let mut bot = Bot::connect(&server, "nineteenb").unwrap();
    assert!(
        !create_with(&mut bot, &server, 0, "HeadSix", 0, 5),
        "VS19: head 5 refused"
    );
    let mut bot = Bot::connect(&server, "nineteenc").unwrap();
    assert!(
        create_with(&mut bot, &server, 0, "HairFive", 4, 4),
        "VS19: hair 4, head 4 allowed"
    );
    drop(bot);
    assert_eq!(server.shutdown(), 0);

    let server = start(vs22);
    let tables = bundle(&server, "tables");
    assert_eq!(tables["data"]["creation"]["hair"], 10);
    assert_eq!(tables["data"]["creation"]["head"], 11);
    let mut bot = Bot::connect(&server, "twentytwoa").unwrap();
    assert!(
        create_with(&mut bot, &server, 0, "HairTen", 9, 10),
        "VS22: hair 9, head 10 allowed"
    );
    let mut bot = Bot::connect(&server, "twentytwob").unwrap();
    assert!(
        !create_with(&mut bot, &server, 1, "HairEleven", 10, 0),
        "VS22: hair 10 refused"
    );
    drop(bot);
    assert_eq!(server.shutdown(), 0);
}

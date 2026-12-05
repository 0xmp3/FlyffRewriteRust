//! The read-only queries. Each returns JSON for the MCP answer. Coordinates are world metres: `x` east, `z`
//! north, `y` up (the game's own).

use super::{FolderView, ProfileData, obb_aabb, obb_contains};
use anyhow::{Result, bail};
use flyff_common::defs::define::{OT_CTRL, OT_MOVER};
use flyff_common::math::Vec3;
use flyff_data::worlds::{ContinentDef, RegionDef, RespawnDef};
use flyff_sim::CollisionWorld;
use flyff_sim::collision::client_query::{
    RAY_KIND_CTRL, RAY_KIND_STATIC, RAY_KIND_TERRAIN, RAY_STATIC, RAY_TERRAIN, RayHit,
};
use flyff_sim::collision::dynamic::DynamicColliders;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Rounds to centimetres for the answers.
pub(crate) fn r2(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0
}

fn v3(p: [f32; 3]) -> Value {
    json!([r2(p[0]), r2(p[1]), r2(p[2])])
}

fn dist2(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// The top surface at `(x, z)`: the highest of the terrain and the static objects. The engine's `GetFullHeight`
/// (`full_height`) answers with the static hit nearest its start even when that hit lies under the terrain (a
/// buried rock foot), so it is never used alone for "the top".
pub fn top_height(c: &CollisionWorld, x: f32, z: f32) -> f32 {
    let lh = c.land_height(x, z);
    c.full_height(Vec3::new(x, lh + 300.0, z)).max(lh)
}

/// The level of mover `index`, `None` when the data has none (-1, read as `u32::MAX`).
pub fn mover_level(pd: &ProfileData, index: u32) -> Option<u32> {
    pd.game
        .movers
        .get(index)
        .map(|m| m.level)
        .filter(|&l| i32::try_from(l).is_ok_and(|l| l >= 0))
}

/// `HATTR_*` names (`.lnd` height attributes).
pub fn attr_name(a: i32) -> &'static str {
    match a {
        i32::MIN..=-1 => "outside the world",
        0 => "none",
        1 => "NOWALK",
        2 => "NOFLY",
        3 => "NOMOVE",
        _ => "DIE",
    }
}

/// `RI_*` names.
pub fn region_kind(index: u32) -> &'static str {
    match index {
        10 => "trigger",
        11 => "attribute",
        12 => "begin",
        13 => "revival",
        14 => "structure",
        15 => "place",
        _ => "other",
    }
}

fn rect_contains(r: [i32; 4], x: f32, z: f32) -> bool {
    let (x0, x1) = (r[0].min(r[2]) as f32, r[0].max(r[2]) as f32);
    let (z0, z1) = (r[1].min(r[3]) as f32, r[1].max(r[3]) as f32);
    x >= x0 && x <= x1 && z >= z0 && z <= z1
}

fn rect_overlaps(r: [i32; 4], b: [f32; 4]) -> bool {
    let (x0, x1) = (r[0].min(r[2]) as f32, r[0].max(r[2]) as f32);
    let (z0, z1) = (r[1].min(r[3]) as f32, r[1].max(r[3]) as f32);
    x1 >= b[0] && x0 <= b[2] && z1 >= b[1] && z0 <= b[3]
}

fn rect_centre(r: [i32; 4]) -> [f32; 2] {
    [(r[0] + r[2]) as f32 / 2.0, (r[1] + r[3]) as f32 / 2.0]
}

/// Even-odd point in polygon over the xz of the continent's vertices.
pub fn continent_contains(c: &ContinentDef, x: f32, z: f32) -> bool {
    let v = &c.vertices;
    if v.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = v.len() - 1;
    for i in 0..v.len() {
        let (xi, zi) = (v[i][0], v[i][2]);
        let (xj, zj) = (v[j][0], v[j][2]);
        if (zi > z) != (zj > z) && x < (xj - xi) * (z - zi) / (zj - zi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// `[xmin, zmin, xmax, zmax]` of a continent's vertices.
pub fn continent_bounds(c: &ContinentDef) -> [f32; 4] {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for v in &c.vertices {
        b[0] = b[0].min(v[0]);
        b[1] = b[1].min(v[2]);
        b[2] = b[2].max(v[0]);
        b[3] = b[3].max(v[2]);
    }
    b
}

/// A region record; `id` is its place among the `.rgn`'s regions (file order), the handle of `region_edit`.
pub(crate) fn region_json(id: usize, r: &RegionDef) -> Value {
    let mut o = json!({
        "id": id,
        "kind": region_kind(r.index),
        "rect": r.rect,
        "pos": v3(r.pos),
    });
    if !r.key.is_empty() {
        o["key"] = json!(r.key);
        if r.target_key {
            o["lodestar_target"] = json!(true);
        }
    }
    if let Some(t) = r.title.as_deref().map(str::trim)
        && !t.is_empty()
    {
        o["title"] = json!(t);
    }
    // the string-table keys of the title and description (their texts are in the world's `.txt.txt`; `data_edit`)
    if let Some(k) = &r.title_key {
        o["title_key"] = json!(k);
    }
    if let Some(k) = &r.desc_key {
        o["desc_key"] = json!(k);
    }
    if let Some(d) = r.desc.as_deref().map(str::trim)
        && !d.is_empty()
    {
        o["desc"] = json!(d);
    }
    if r.attribute != 0 {
        o["attribute"] = json!(format!("{:#x}", r.attribute));
    }
    // the Region tab's other fields (always present: the page shows them)
    o["music"] = json!(r.music);
    o["direct_music"] = json!(r.direct_music);
    o["script"] = json!(r.script);
    o["sound"] = json!(r.sound);
    o["target_key"] = json!(r.target_key);
    o["version"] = json!(r.version);
    if let Some(q) = &r.req {
        o["req"] = super::edit::req_json_data(q);
    }
    // a stored teleport position without a world also shows (some trigger regions keep one)
    if r.tele_world != 0 || r.tele_pos != [0.0; 3] {
        o["teleport"] = json!({"world": r.tele_world, "pos": v3(r.tele_pos)});
    }
    o
}

/// A respawn record; `id` is its place in the `.rgn` (file order), the handle of `respawn_edit`.
pub(crate) fn respawn_json(pd: &ProfileData, id: usize, r: &RespawnDef) -> Value {
    let mut o = json!({
        "id": id,
        "what": pd.object_name(r.obj_type, r.index),
        "type": type_name(r.obj_type),
        "index": r.index,
        "rect": r.rect,
        "pos": v3(r.pos),
        "y": r2(r.pos[1]),
        "max_count": r.max_count,
        "respawn_s": r.time_s,
    });
    if r.obj_type == OT_MOVER
        && let Some(l) = mover_level(pd, r.index)
    {
        o["level"] = json!(l);
    }
    if r.max_attack_num > 0 {
        o["aggressive"] = json!(r.max_attack_num);
    }
    // the fields of the editor's Spawn tab
    o["version"] = json!(r.version);
    if r.version >= 2 {
        o["day"] = json!([r.day.0, r.day.1]);
        o["hour"] = json!([r.hour.0, r.hour.1]);
        o["item"] = json!([r.item.0, r.item.1]);
    }
    if r.version >= 4 {
        o["ai_state"] = json!(r.ai_state);
        o["angle"] = json!(r2(r.angle));
    }
    o
}

fn type_name(t: u32) -> &'static str {
    match t {
        0 => "obj",
        1 => "ani",
        2 => "ctrl",
        3 => "sfx",
        4 => "item",
        5 => "mover",
        6 => "region",
        7 => "ship",
        8 => "path",
        _ => "?",
    }
}

fn continent_json(c: &ContinentDef) -> Value {
    let b = continent_bounds(c);
    json!({
        "name": c.name, "id": c.id, "town": c.town, "gameplay": c.use_real_data,
        "bounds": [r2(b[0]), r2(b[1]), r2(b[2]), r2(b[3])],
        "centre": [r2((b[0] + b[2]) / 2.0), r2((b[1] + b[3]) / 2.0)],
    })
}

/// A `.lnd` object as JSON (name, position, scale, collision box).
fn land_object_json(pd: &ProfileData, f: &FolderView, i: usize, from: Option<(f32, f32)>) -> Value {
    let o = &f.objects[i];
    let b = &o.rec.base;
    let mut v = json!({
        "model": pd.object_name(o.rec.obj_type, b.index),
        "index": b.index,
        "type": type_name(o.rec.obj_type),
        "pos": v3(o.pos),
        "angle": r2(b.angle),
        "scale": v3(b.scale),
        "land": [o.land.0, o.land.1],
        "ordinal": o.ordinal,
    });
    if o.sfx {
        v["table"] = json!("sfx");
    }
    // pitch and roll only when set (most records are upright)
    if b.axis[0] != 0.0 {
        v["pitch"] = json!(r2(b.axis[0]));
    }
    if b.axis[2] != 0.0 {
        v["roll"] = json!(r2(b.axis[2]));
    }
    if let Some(obb) = f.collider(o) {
        let (lo, hi) = obb_aabb(obb);
        v["collision_box"] = json!({"min": v3(lo), "max": v3(hi)});
    } else {
        v["collision_box"] = Value::Null;
    }
    if let Some((x, z)) = from {
        v["dist"] = json!(r2(dist2([o.pos[0], o.pos[2]], [x, z])));
    }
    v
}

/// The short form of a `.lnd` object: model, distance, position, the top of its collision box (null: none).
fn land_object_short(pd: &ProfileData, f: &FolderView, i: usize, from: (f32, f32)) -> Value {
    let o = &f.objects[i];
    let top = f.collider(o).map(|b| r2(obb_aabb(b).1[1]));
    json!({
        "model": pd.object_name(o.rec.obj_type, o.rec.base.index),
        "dist": r2(dist2([o.pos[0], o.pos[2]], [from.0, from.1])),
        "pos": v3(o.pos),
        "box_top": top,
    })
}

/// The name of a `.dyo` record: the NPC's display name, the ctrl's name, the mover's name.
fn dyo_name(pd: &ProfileData, f: &FolderView, i: usize) -> String {
    let r = &f.dyo.records[i];
    if let Some(m) = r.mover() {
        let key = String::from_utf8_lossy(m.character_key.as_bytes()).into_owned();
        pd.game
            .npc(&key)
            .map(|n| n.name.clone())
            .unwrap_or_else(|| pd.object_name(OT_MOVER, r.base.index))
    } else {
        pd.object_name(r.obj_type, r.base.index)
    }
}

/// A `.dyo` record as JSON (NPC or ctrl).
fn dyo_json(pd: &ProfileData, f: &FolderView, i: usize, from: Option<(f32, f32)>) -> Value {
    let r = &f.dyo.records[i];
    let pos = r.base.absolute_position(None);
    let mut v = json!({
        "type": type_name(r.obj_type),
        "index": r.base.index,
        "pos": v3(pos),
        "angle": r2(r.base.angle),
        "id": i,
        "dyo_record": i,
        "name": dyo_name(pd, f, i),
    });
    if let Some(m) = r.mover() {
        v["character_key"] = json!(String::from_utf8_lossy(m.character_key.as_bytes()));
        v["mover"] = json!(pd.object_name(OT_MOVER, r.base.index));
    } else if r.obj_type == OT_CTRL
        && let Some((_, c)) = r.ctrl()
        && !c.ctrl_key.is_empty()
    {
        v["ctrl_key"] = json!(String::from_utf8_lossy(c.ctrl_key.as_bytes()));
    }
    if let Some((x, z)) = from {
        v["dist"] = json!(r2(dist2([pos[0], pos[2]], [x, z])));
    }
    v
}

/// The short form of a `.dyo` record.
fn dyo_short(pd: &ProfileData, f: &FolderView, i: usize, from: (f32, f32)) -> Value {
    let r = &f.dyo.records[i];
    let pos = r.base.absolute_position(None);
    let mut v = json!({
        "id": i,
        "name": dyo_name(pd, f, i),
        "type": if r.mover().is_some() { "npc" } else { type_name(r.obj_type) },
        "pos": v3(pos),
        "angle": r2(r.base.angle),
        "dist": r2(dist2([pos[0], pos[2]], [from.0, from.1])),
    });
    // the words of the editor's Mover tab
    if let Some(m) = r.mover() {
        v["mover"] = json!({
            "key": String::from_utf8_lossy(m.character_key.as_bytes()),
            "index": r.base.index,
            "motion": r.base.motion,
            "ai": r.base.ai_interface,
            "ai_state": r.base.ai2,
            "belligerence": m.belligerence,
        });
    }
    v
}

/// Describes a ray hit, with the static object it belongs to. `with_dist`: the hit's distance from the ray's
/// start (for `ray`; the surface stack gives absolute heights only).
fn hit_json(pd: &ProfileData, f: &FolderView, h: &RayHit, with_dist: bool, full: bool) -> Value {
    let kind = match h.kind {
        RAY_KIND_TERRAIN => "terrain",
        RAY_KIND_STATIC => "static object",
        RAY_KIND_CTRL => "ctrl",
        _ => "none",
    };
    let mut v = json!({
        "kind": kind,
        "y": r2(h.pos.y),
        "slope_deg": r2(h.normal.y.clamp(-1.0, 1.0).acos().to_degrees()),
    });
    if with_dist {
        v["pos"] = v3([h.pos.x, h.pos.y, h.pos.z]);
        v["dist"] = json!(r2(h.t));
        v["normal"] = v3([h.normal.x, h.normal.y, h.normal.z]);
    }
    if h.kind == RAY_KIND_STATIC
        && let Some(o) = static_of_hit(f, h.id)
    {
        v["object"] = if full {
            land_object_json(pd, f, o, None)
        } else {
            let ob = &f.objects[o];
            json!({"model": pd.object_name(ob.rec.obj_type, ob.rec.base.index), "pos": v3(ob.pos)})
        };
    }
    v
}

/// The index in `f.objects` of the static object of a ray hit id (`land_index * 65536 + instance`).
fn static_of_hit(f: &FolderView, id: u32) -> Option<usize> {
    let land = id / 65536;
    let inst = (id % 65536) as usize;
    let c = &f.collision;
    let (lx, lz) = (land % c.lands_w, land / c.lands_w);
    let chunk = c.chunk(lx, lz)?;
    let i = chunk.instances.get(inst)?;
    let key = (i.src_land_x, i.src_land_z, i.src_ordinal);
    f.objects
        .iter()
        .position(|o| !o.sfx && (o.land.0, o.land.1, o.ordinal) == key)
}

/// The model of the static object whose surface is the top at `(x, z)`, if one is above the terrain.
pub fn top_object(pd: &ProfileData, f: &FolderView, x: f32, z: f32) -> Option<String> {
    let lh = f.collision.land_height(x, z);
    let h = f.collision.ray_cast(
        &DynamicColliders::new(),
        Vec3::new(x, lh + 300.0, z),
        Vec3::new(0.0, -1.0, 0.0),
        4000.0,
        RAY_STATIC,
    )?;
    if h.pos.y <= lh + 0.01 {
        return None;
    }
    let o = &f.objects[static_of_hit(f, h.id)?];
    Some(pd.object_name(o.rec.obj_type, o.rec.base.index))
}

/// Every surface straight below `(x, z)` from `top` down to the terrain: roofs, bridges, floors, ground.
pub fn surfaces(
    pd: &ProfileData,
    f: &FolderView,
    x: f32,
    z: f32,
    top: f32,
    full: bool,
) -> Vec<Value> {
    let dynamic = DynamicColliders::new();
    let mut out = Vec::new();
    let mut y = top;
    for _ in 0..16 {
        let Some(h) = f.collision.ray_cast(
            &dynamic,
            Vec3::new(x, y, z),
            Vec3::new(0.0, -1.0, 0.0),
            4000.0,
            RAY_TERRAIN | RAY_STATIC,
        ) else {
            break;
        };
        let terrain = h.kind == RAY_KIND_TERRAIN;
        out.push(hit_json(pd, f, &h, false, full));
        if terrain {
            break;
        }
        y = h.pos.y - 0.05;
    }
    out
}

/// `point`: everything at `(x, z)` (and `y` when given). `full`: whole object records instead of the short form.
pub fn point(
    pd: &ProfileData,
    world: &str,
    x: f32,
    z: f32,
    y: Option<f32>,
    radius: f32,
    full: bool,
) -> Result<Value> {
    let (key, world_id) = pd.folder_key(world)?;
    let f = pd.folder(world)?;
    let c = &f.collision;
    let land_m = 128.0 * c.mpu as f32;
    let in_world = c.vec_in_world(x, z);
    let land_h = c.land_height(x, z);
    let top_y = land_h.max(y.unwrap_or(land_h)) + 300.0;
    let mut v = json!({
        "profile": pd.paths.name,
        "world": {"folder": f.name, "key": key, "id": world_id},
        "at": {"x": x, "z": z, "y": y},
        "in_world": in_world,
        "land": [ (x / land_m).floor() as i32, (z / land_m).floor() as i32 ],
        "terrain_height": r2(land_h),
        "height_attribute": attr_name(c.height_attr(x, z)),
        "top_surface_height": r2(top_height(c, x, z)),
        "surfaces_top_down": surfaces(pd, &f, x, z, top_y, full),
        "surfaces_note": "absolute heights (y), highest first, down to the terrain",
    });
    if let Some((wh, wt)) = c.water_at(Vec3::new(x, land_h, z))
        && (wt & 3 != 0 || wt == 1)
    {
        v["water"] = json!({"height": wh, "texture": wt, "cloud": wt == 1});
    }
    if let Some(y) = y {
        let p = Vec3::new(x, y, z);
        let inside: Vec<String> = f
            .objects
            .iter()
            .filter(|o| f.collider(o).is_some_and(|b| obb_contains(b, p)))
            .map(|o| pd.object_name(o.rec.obj_type, o.rec.base.index))
            .collect();
        let mut fy = json!({
            "full_height": r2(c.full_height(p)),
            "under_height": r2(c.under_height(p)),
            "over_height": r2(c.over_height(p)),
            "below_terrain": y < land_h,
            "note": "full_height: the ground a mover at y stands on (the engine's GetFullHeight, statics included); over_height: the ceiling above (65535 = none)",
        });
        if !inside.is_empty() {
            fy["inside_collision_box_of"] = json!(inside);
        }
        v["from_y"] = fy;
    }
    let folder = pd.game.worlds.folders.get(&key);
    if let Some(folder) = folder {
        let conts: Vec<Value> = folder
            .continents
            .iter()
            .filter(|ct| continent_contains(ct, x, z))
            .map(|ct| json!({"name": ct.name, "id": ct.id, "town": ct.town}))
            .collect();
        v["continents"] = json!(conts);
        let regs: Vec<Value> = folder
            .regions
            .iter()
            .enumerate()
            .filter(|(_, r)| rect_contains(r.rect, x, z))
            .map(|(i, r)| region_json(i, r))
            .collect();
        v["regions"] = json!(regs);
        let resp: Vec<Value> = folder
            .respawns
            .iter()
            .enumerate()
            .filter(|(_, r)| rect_contains(r.rect, x, z))
            .map(|(i, r)| respawn_json(pd, i, r))
            .collect();
        v["respawns"] = json!(resp);
    }
    let mut near: Vec<(f32, usize)> = f
        .objects
        .iter()
        .enumerate()
        .filter_map(|(i, o)| {
            let d = dist2([o.pos[0], o.pos[2]], [x, z]);
            let boxed = f.collider(o).is_some_and(|b| {
                let (lo, hi) = obb_aabb(b);
                x >= lo[0] && x <= hi[0] && z >= lo[2] && z <= hi[2]
            });
            (d <= radius || boxed).then_some((d, i))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let cap = if full { 40 } else { 12 };
    v["objects_near"] = json!(
        near.iter()
            .take(cap)
            .map(|&(_, i)| if full {
                land_object_json(pd, &f, i, Some((x, z)))
            } else {
                land_object_short(pd, &f, i, (x, z))
            })
            .collect::<Vec<_>>()
    );
    if near.len() > cap {
        v["objects_near_more"] = json!(near.len() - cap);
    }
    let mut dn: Vec<(f32, usize)> = f
        .dyo
        .records
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let p = r.base.absolute_position(None);
            let d = dist2([p[0], p[2]], [x, z]);
            (d <= radius.max(30.0)).then_some((d, i))
        })
        .collect();
    dn.sort_by(|a, b| a.0.total_cmp(&b.0));
    let cap = if full { 20 } else { 8 };
    v["npcs_and_ctrls_near"] = json!(
        dn.iter()
            .take(cap)
            .map(|&(_, i)| if full {
                dyo_json(pd, &f, i, Some((x, z)))
            } else {
                dyo_short(pd, &f, i, (x, z))
            })
            .collect::<Vec<_>>()
    );
    v["radius"] = json!(radius);
    if !full {
        v["detail"] = json!("short: pass detail=full for whole object records");
    }
    Ok(v)
}

/// What `area` lists.
#[derive(Clone, Debug)]
pub struct AreaOptions {
    /// `false`: objects summed up per model; `true`: each object (nearest the centre first).
    pub full: bool,
    /// Sections to answer (`terrain`, `objects`, `npcs`, `respawns`, `regions`, `continents`); empty = all.
    pub types: Vec<String>,
    /// Only objects with a collision body.
    pub colliding_only: bool,
    /// Only objects whose model contains this (case-insensitive).
    pub model: Option<String>,
    /// List cap.
    pub limit: usize,
}

/// `area`: everything inside the box `[x0, z0, x1, z1]`.
pub fn area(pd: &ProfileData, world: &str, b: [f32; 4], o: &AreaOptions) -> Result<Value> {
    let b = [
        b[0].min(b[2]),
        b[1].min(b[3]),
        b[0].max(b[2]),
        b[1].max(b[3]),
    ];
    if (b[2] - b[0]) * (b[3] - b[1]) > 4.0e6 {
        bail!("the box is larger than 2 km x 2 km: use map for an overview");
    }
    const KNOWN: [&str; 6] = [
        "terrain",
        "objects",
        "npcs",
        "respawns",
        "regions",
        "continents",
    ];
    for t in &o.types {
        if !KNOWN.contains(&t.as_str()) {
            bail!("unknown type {t:?} (known: {KNOWN:?})");
        }
    }
    let want = |t: &str| o.types.is_empty() || o.types.iter().any(|x| x == t);
    let (key, _) = pd.folder_key(world)?;
    let f = pd.folder(world)?;
    let c = &f.collision;
    let centre = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    let inside = |p: [f32; 3]| p[0] >= b[0] && p[0] <= b[2] && p[2] >= b[1] && p[2] <= b[3];
    let mut v = json!({
        "profile": pd.paths.name,
        "world": f.name,
        "box": b,
        "centre": [centre.0, centre.1],
    });
    if want("terrain") {
        // Height statistics on a grid of 64 x 64 samples.
        let n = 64usize;
        let (mut lo, mut hi, mut sum, mut cnt) = (f32::MAX, f32::MIN, 0.0f64, 0u32);
        let mut nowalk = 0u32;
        for j in 0..n {
            for i in 0..n {
                let x = b[0] + (b[2] - b[0]) * (i as f32 + 0.5) / n as f32;
                let z = b[1] + (b[3] - b[1]) * (j as f32 + 0.5) / n as f32;
                let h = c.land_height(x, z);
                lo = lo.min(h);
                hi = hi.max(h);
                sum += f64::from(h);
                cnt += 1;
                if c.height_attr(x, z) != 0 {
                    nowalk += 1;
                }
            }
        }
        v["terrain"] = json!({
            "min": r2(lo), "max": r2(hi), "mean": (sum / f64::from(cnt.max(1)) * 100.0).round() / 100.0,
            "blocked_attr_share": (f64::from(nowalk) / f64::from(cnt.max(1)) * 1000.0).round() / 1000.0,
        });
    }
    if want("objects") {
        let model = o.model.as_deref().map(str::to_ascii_lowercase);
        let mut objs: Vec<(f32, usize)> = f
            .objects
            .iter()
            .enumerate()
            .filter(|(_, ob)| inside(ob.pos))
            .filter(|(_, ob)| !o.colliding_only || f.collider(ob).is_some())
            .filter(|(_, ob)| {
                model.as_deref().is_none_or(|m| {
                    pd.object_name(ob.rec.obj_type, ob.rec.base.index)
                        .to_ascii_lowercase()
                        .contains(m)
                })
            })
            .map(|(i, ob)| (dist2([ob.pos[0], ob.pos[2]], [centre.0, centre.1]), i))
            .collect();
        objs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let colliding = objs
            .iter()
            .filter(|&&(_, i)| {
                let ob = &f.objects[i];
                f.collider(ob).is_some()
            })
            .count();
        if o.full {
            v["objects"] = json!({
                "total": objs.len(),
                "colliding": colliding,
                "nearest_centre_first": objs.iter().take(o.limit).map(|&(_, i)| land_object_json(pd, &f, i, Some(centre))).collect::<Vec<_>>(),
            });
            if objs.len() > o.limit {
                v["objects"]["cut_at"] = json!(o.limit);
            }
        } else {
            // per model: count, colliding count, the one nearest the centre
            let mut per: BTreeMap<String, (usize, usize, f32, [f32; 3])> = BTreeMap::new();
            for &(d, i) in &objs {
                let ob = &f.objects[i];
                let name = pd.object_name(ob.rec.obj_type, ob.rec.base.index);
                let col = usize::from(f.collider(ob).is_some());
                let e = per.entry(name).or_insert((0, 0, f32::MAX, ob.pos));
                e.0 += 1;
                e.1 += col;
                if d < e.2 {
                    e.2 = d;
                    e.3 = ob.pos;
                }
            }
            let mut rows: Vec<_> = per.into_iter().collect();
            rows.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(a.0.cmp(&b.0)));
            let models = rows.len();
            v["objects"] = json!({
                "total": objs.len(),
                "colliding": colliding,
                "models": models,
                "by_model": rows.iter().take(o.limit).map(|(m, (n, col, _, p))| json!({
                    "model": m, "count": n, "colliding": col, "nearest_centre": v3(*p),
                })).collect::<Vec<_>>(),
                "note": "summed up per model, most frequent first; detail=full lists each object (nearest the centre first), model=<text> filters",
            });
            if models > o.limit {
                v["objects"]["cut_at"] = json!(o.limit);
            }
        }
    }
    if want("npcs") {
        let mut dyo: Vec<(f32, usize)> = (0..f.dyo.records.len())
            .filter_map(|i| {
                let p = f.dyo.records[i].base.absolute_position(None);
                inside(p).then(|| (dist2([p[0], p[2]], [centre.0, centre.1]), i))
            })
            .collect();
        dyo.sort_by(|a, b| a.0.total_cmp(&b.0));
        v["npcs_and_ctrls"] = json!(
            dyo.iter()
                .take(o.limit)
                .map(|&(_, i)| if o.full {
                    dyo_json(pd, &f, i, Some(centre))
                } else {
                    dyo_short(pd, &f, i, centre)
                })
                .collect::<Vec<_>>()
        );
        if dyo.len() > o.limit {
            v["npcs_and_ctrls_total"] = json!(dyo.len());
        }
    }
    if let Some(folder) = pd.game.worlds.folders.get(&key) {
        if want("respawns") {
            v["respawns"] = json!(
                folder
                    .respawns
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| rect_overlaps(r.rect, b))
                    .map(|(i, r)| respawn_json(pd, i, r))
                    .collect::<Vec<_>>()
            );
        }
        if want("regions") {
            v["regions"] = json!(
                folder
                    .regions
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| rect_overlaps(r.rect, b))
                    .map(|(i, r)| region_json(i, r))
                    .collect::<Vec<_>>()
            );
        }
        if want("continents") {
            v["continents"] = json!(
                folder
                    .continents
                    .iter()
                    .filter(|ct| {
                        let cb = continent_bounds(ct);
                        cb[2] >= b[0] && cb[0] <= b[2] && cb[3] >= b[1] && cb[1] <= b[3]
                    })
                    .map(|ct| json!({"name": ct.name, "id": ct.id, "town": ct.town}))
                    .collect::<Vec<_>>()
            );
        }
    }
    Ok(v)
}

/// `ray`: the first terrain or static hit on the segment `from -> to`.
pub fn ray(pd: &ProfileData, world: &str, from: [f32; 3], to: [f32; 3]) -> Result<Value> {
    let f = pd.folder(world)?;
    let a = Vec3::from_array(from);
    let d = Vec3::from_array(to) - a;
    let len = d.length();
    if len <= 0.0 {
        bail!("from and to are the same point");
    }
    let dynamic = DynamicColliders::new();
    let hit = f
        .collision
        .ray_cast(&dynamic, a, d / len, len, RAY_TERRAIN | RAY_STATIC);
    Ok(json!({
        "profile": pd.paths.name,
        "world": f.name,
        "from": v3(from), "to": v3(to), "length": r2(len),
        "hit": hit.map(|h| hit_json(pd, &f, &h, true, true)),
        "note": "terrain and static objects only; doors and other ctrls are dynamic and not in this view",
    }))
}

/// `line`: terrain height, top surface and attribute every `step` metres from `(x0, z0)` to `(x1, z1)`, the
/// object that makes the top where it is not the terrain, and the largest rise between two rows.
pub fn line(pd: &ProfileData, world: &str, a: [f32; 2], b: [f32; 2], step: f32) -> Result<Value> {
    let f = pd.folder(world)?;
    let c = &f.collision;
    let len = dist2(a, b);
    let step = step.max(0.25);
    let n = ((len / step).ceil() as usize).clamp(1, 400);
    let mut rows = Vec::new();
    let mut prev: Option<f32> = None;
    let (mut max_rise, mut max_rise_at, mut max_drop) = (0.0f32, 0.0f32, 0.0f32);
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let (x, z) = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t);
        let lh = c.land_height(x, z);
        let top = top_height(c, x, z);
        let obj = if top > lh + 0.01 {
            top_object(pd, &f, x, z)
        } else {
            None
        };
        if let Some(p) = prev {
            if top - p > max_rise {
                max_rise = top - p;
                max_rise_at = t * len;
            }
            max_drop = max_drop.max(p - top);
        }
        prev = Some(top);
        rows.push(json!([
            r2(t * len),
            r2(x),
            r2(z),
            r2(lh),
            r2(top),
            attr_name(c.height_attr(x, z)),
            obj
        ]));
    }
    Ok(json!({
        "profile": pd.paths.name,
        "world": f.name,
        "columns": ["dist", "x", "z", "terrain", "top_surface", "attribute", "top_object"],
        "rows": rows,
        "step_m": r2(len / n as f32),
        "largest_rise": {"m": r2(max_rise), "at_dist": r2(max_rise_at)},
        "largest_drop_m": r2(max_drop),
    }))
}

/// `worlds`: the loadable worlds of the profile.
pub fn worlds(pd: &ProfileData) -> Value {
    let reg = &pd.game.worlds;
    let list: Vec<Value> = reg
        .folders
        .values()
        .map(|f| {
            let ids: Vec<Value> = f
                .world_ids
                .iter()
                .map(|id| {
                    let d = reg.worlds.get(id);
                    let title = d.map(|d| d.title.trim().to_owned()).filter(|t| !t.is_empty());
                    json!({"id": id, "define": d.map(|d| d.define_name.clone()), "title": title})
                })
                .collect();
            json!({
                "folder": f.name,
                "ids": ids,
                "lands": [f.settings.size.0, f.settings.size.1],
                "mpu": f.settings.mpu,
                "size_m": [f.settings.size.0 * 128 * f.settings.mpu, f.settings.size.1 * 128 * f.settings.mpu],
                "indoor": f.settings.indoor,
                "fly": f.settings.fly,
                "regions": f.regions.len(),
                "respawns": f.respawns.len(),
                "continents": f.continents.iter().map(|c| c.name.clone()).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({"profile": pd.paths.name, "worlds": list})
}

/// Names players use for a place that the data spells otherwise (the revival keys and continent names of the
/// data: `flaris`, `saintmorning`, `darkon`, `Saint`, `Darkon12`).
const PLACE_ALIASES: [(&str, &str); 4] = [
    ("flarine", "flaris"),
    ("saint morning", "saintmorning"),
    ("saintmorning", "saint"),
    ("darken", "darkon"),
];

/// The towns of a world folder: the revival regions grouped by key, with the lodestar target (`m_bTargetKey`)
/// as the town's point, and the continent the point lies in.
pub fn towns(pd: &ProfileData, key: &str) -> Vec<Value> {
    let Some(folder) = pd.game.worlds.folders.get(key) else {
        return Vec::new();
    };
    let mut by: BTreeMap<String, Vec<&RegionDef>> = BTreeMap::new();
    for r in &folder.regions {
        if !r.key.is_empty() {
            by.entry(r.key.to_ascii_lowercase()).or_default().push(r);
        }
    }
    by.into_iter()
        .map(|(k, rs)| {
            let target = rs.iter().find(|r| r.target_key).unwrap_or(&rs[0]);
            let mut bb = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
            for r in &rs {
                bb[0] = bb[0].min(r.rect[0].min(r.rect[2]));
                bb[1] = bb[1].min(r.rect[1].min(r.rect[3]));
                bb[2] = bb[2].max(r.rect[0].max(r.rect[2]));
                bb[3] = bb[3].max(r.rect[1].max(r.rect[3]));
            }
            let cont: Vec<&str> = folder
                .continents
                .iter()
                .filter(|c| continent_contains(c, target.pos[0], target.pos[2]))
                .map(|c| c.name.as_str())
                .collect();
            json!({
                "town": k,
                "point": v3(target.pos),
                "regions": rs.len(),
                "bounds_of_regions": bb,
                "continent": cont,
                "how": "a revival key of the .rgn: the lodestar target region's point (the town names of the game's texts are not in the world data)",
            })
        })
        .collect()
}

/// `find`: NPCs (by name or character key), respawns (by monster name), places (towns, region keys and titles,
/// continents) and object models whose name contains `text`, case-insensitive. Each NPC says which field matched;
/// name hits come first. `near`: every list nearest that point first, with `dist`.
pub fn find(
    pd: &ProfileData,
    world: &str,
    text: &str,
    limit: usize,
    near: Option<[f32; 2]>,
) -> Result<Value> {
    let (key, _) = pd.folder_key(world)?;
    let f = pd.folder(world)?;
    let t = text.trim().to_ascii_lowercase();
    if t.is_empty() {
        bail!("`text` is empty");
    }
    let squash = |s: &str| s.to_ascii_lowercase().replace([' ', '_', '-'], "");
    let mut needles = vec![t.clone(), squash(&t)];
    let q = squash(&t);
    for (from, to) in PLACE_ALIASES {
        let a = squash(from);
        if (q.len() >= 4 && a.starts_with(&q)) || q.contains(&a) {
            needles.push(to.to_owned());
        }
    }
    needles.dedup();
    let has = |s: &str| {
        let l = s.to_ascii_lowercase();
        let q = squash(s);
        needles
            .iter()
            .any(|n| l.contains(n.as_str()) || q.contains(n.as_str()))
    };
    let d_of = |p: [f32; 2]| near.map(|n| dist2(p, n));
    let sort_near = |l: &mut Vec<(f32, u8, Value)>| {
        l.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.total_cmp(&b.0)));
    };

    // NPCs and ctrls: rank 0 name, 1 character / ctrl key, 2 only the body model
    let mut npcs = Vec::new();
    for i in 0..f.dyo.records.len() {
        let mut j = dyo_json(pd, &f, i, near.map(|n| (n[0], n[1])));
        let matched: Vec<&str> = ["name", "character_key", "ctrl_key", "mover"]
            .into_iter()
            .filter(|k| j.get(*k).and_then(Value::as_str).is_some_and(has))
            .collect();
        if matched.is_empty() {
            continue;
        }
        let rank = if matched.contains(&"name") {
            0
        } else if matched.len() > 1 || matched[0] != "mover" {
            1
        } else {
            2
        };
        let p = f.dyo.records[i].base.absolute_position(None);
        j["matched"] = json!(matched);
        npcs.push((d_of([p[0], p[2]]).unwrap_or(0.0), rank, j));
    }
    sort_near(&mut npcs);
    let body_only = npcs.iter().filter(|n| n.1 == 2).count();

    let mut spawns = Vec::new();
    let mut places = Vec::new();
    let mut town_list = Vec::new();
    if let Some(folder) = pd.game.worlds.folders.get(&key) {
        for (i, r) in folder.respawns.iter().enumerate() {
            if has(&pd.object_name(r.obj_type, r.index)) {
                let mut j = respawn_json(pd, i, r);
                let d = d_of(rect_centre(r.rect));
                if let Some(d) = d {
                    j["dist"] = json!(r2(d));
                }
                spawns.push((d.unwrap_or(0.0), 0, j));
            }
        }
        for t in towns(pd, &key) {
            if t["town"].as_str().is_some_and(has) {
                town_list.push(t);
            }
        }
        for (i, r) in folder.regions.iter().enumerate() {
            if has(&r.key) || r.title.as_deref().is_some_and(has) {
                let mut j = region_json(i, r);
                let d = d_of(rect_centre(r.rect));
                if let Some(d) = d {
                    j["dist"] = json!(r2(d));
                }
                places.push((d.unwrap_or(0.0), 1, j));
            }
        }
        for ct in &folder.continents {
            if has(&ct.name) {
                let j = json!({"continent": continent_json(ct)});
                let b = continent_bounds(ct);
                let d = d_of([(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]);
                places.push((d.unwrap_or(0.0), 0, j));
            }
        }
    }
    sort_near(&mut spawns);
    sort_near(&mut places);
    let mut models: Vec<(f32, u8, Value)> = Vec::new();
    for (i, o) in f.objects.iter().enumerate() {
        if near.is_none() && models.len() >= limit {
            break;
        }
        if has(&pd.object_name(o.rec.obj_type, o.rec.base.index)) {
            let d = d_of([o.pos[0], o.pos[2]]);
            models.push((
                d.unwrap_or(0.0),
                0,
                land_object_json(pd, &f, i, near.map(|n| (n[0], n[1]))),
            ));
        }
    }
    sort_near(&mut models);
    let take = |l: Vec<(f32, u8, Value)>| -> Vec<Value> {
        l.into_iter().take(limit).map(|e| e.2).collect()
    };
    let total = (npcs.len(), spawns.len(), places.len(), models.len());
    let mut v = json!({
        "profile": pd.paths.name, "world": f.name,
        "searched_for": needles,
        "towns": town_list,
        "npcs_and_ctrls": take(npcs),
        "respawns": take(spawns),
        "places": take(places),
        "objects": take(models),
        "totals": {"npcs_and_ctrls": total.0, "respawns": total.1, "places": total.2, "objects": total.3},
        "order": if near.is_some() { "best match first (name before key before body model), then nearest `near`" } else { "best match first (name before key before body model)" },
    });
    if body_only > 0 {
        v["npcs_matched_only_by_body_model"] = json!(body_only);
    }
    Ok(v)
}

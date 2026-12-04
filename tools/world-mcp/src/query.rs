//! The read-only queries. Each returns JSON for the MCP answer. Coordinates are world metres: `x` east, `z`
//! north, `y` up (the game's own).

use crate::{FolderView, ProfileData, obb_aabb};
use anyhow::{Result, bail};
use flyff_common::defs::define::{OT_CTRL, OT_MOVER};
use flyff_common::math::Vec3;
use flyff_data::worlds::{ContinentDef, RegionDef, RespawnDef};
use flyff_sim::collision::client_query::{
    RAY_KIND_CTRL, RAY_KIND_STATIC, RAY_KIND_TERRAIN, RAY_STATIC, RAY_TERRAIN, RayHit,
};
use flyff_sim::collision::dynamic::DynamicColliders;
use serde_json::{Value, json};

/// Rounds to centimetres for the answers.
fn r2(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0
}

fn v3(p: [f32; 3]) -> Value {
    json!([r2(p[0]), r2(p[1]), r2(p[2])])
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

fn region_json(pd: &ProfileData, r: &RegionDef) -> Value {
    let mut o = json!({
        "kind": region_kind(r.index),
        "rect": r.rect,
        "pos": v3(r.pos),
    });
    if !r.key.is_empty() {
        o["key"] = json!(r.key);
    }
    if let Some(t) = &r.title {
        o["title"] = json!(t);
    }
    if r.attribute != 0 {
        o["attribute"] = json!(format!("{:#x}", r.attribute));
    }
    if r.tele_world != 0 {
        o["teleport"] = json!({"world": r.tele_world, "pos": v3(r.tele_pos)});
    }
    let _ = pd;
    o
}

fn respawn_json(pd: &ProfileData, r: &RespawnDef) -> Value {
    let mut o = json!({
        "what": pd.object_name(r.obj_type, r.index),
        "type": type_name(r.obj_type),
        "index": r.index,
        "rect": r.rect,
        "y": r2(r.pos[1]),
        "max_count": r.max_count,
        "respawn_s": r.time_s,
    });
    if r.obj_type == OT_MOVER
        && let Some(m) = pd.game.movers.get(r.index)
    {
        o["level"] = json!(m.level);
    }
    if r.max_attack_num > 0 {
        o["aggressive"] = json!(r.max_attack_num);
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
    json!({"name": c.name, "id": c.id, "town": c.town, "gameplay": c.use_real_data})
}

/// A `.lnd` object as JSON (name, position, scale, collision box).
fn land_object_json(pd: &ProfileData, f: &FolderView, i: usize, from: Option<(f32, f32)>) -> Value {
    let o = &f.objects[i];
    let b = &o.rec.base;
    let mut v = json!({
        "model": pd.object_name(o.rec.obj_type, b.index),
        "type": type_name(o.rec.obj_type),
        "pos": v3(o.pos),
        "angle": r2(b.angle),
        "scale": v3(b.scale),
        "land": [o.land.0, o.land.1],
        "ordinal": o.ordinal,
    });
    if let Some(obb) = f.colliding.get(&(o.land.0, o.land.1, o.ordinal)) {
        let (lo, hi) = obb_aabb(obb);
        v["collision_box"] = json!({"min": v3(lo), "max": v3(hi)});
    } else {
        v["collision_box"] = Value::Null;
    }
    if let Some((x, z)) = from {
        v["dist"] = json!(r2(((o.pos[0] - x).powi(2) + (o.pos[2] - z).powi(2)).sqrt()));
    }
    v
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
        "dyo_record": i,
    });
    if let Some(m) = r.mover() {
        let key = String::from_utf8_lossy(m.character_key.as_bytes()).into_owned();
        let npc_name = pd.game.npc(&key).map(|n| n.name.clone());
        v["character_key"] = json!(key);
        v["name"] = json!(npc_name.unwrap_or_else(|| pd.object_name(OT_MOVER, r.base.index)));
        v["mover"] = json!(pd.object_name(OT_MOVER, r.base.index));
    } else if r.obj_type == OT_CTRL {
        v["name"] = json!(pd.object_name(OT_CTRL, r.base.index));
        if let Some((_, c)) = r.ctrl()
            && !c.ctrl_key.is_empty()
        {
            v["ctrl_key"] = json!(String::from_utf8_lossy(c.ctrl_key.as_bytes()));
        }
    }
    if let Some((x, z)) = from {
        v["dist"] = json!(r2(((pos[0] - x).powi(2) + (pos[2] - z).powi(2)).sqrt()));
    }
    v
}

/// Describes a ray hit, with the static object it belongs to.
fn hit_json(pd: &ProfileData, f: &FolderView, h: &RayHit) -> Value {
    let kind = match h.kind {
        RAY_KIND_TERRAIN => "terrain",
        RAY_KIND_STATIC => "static object",
        RAY_KIND_CTRL => "ctrl",
        _ => "none",
    };
    let mut v = json!({
        "kind": kind,
        "pos": v3([h.pos.x, h.pos.y, h.pos.z]),
        "dist": r2(h.t),
        "normal": v3([h.normal.x, h.normal.y, h.normal.z]),
        "slope_deg": r2(h.normal.y.clamp(-1.0, 1.0).acos().to_degrees()),
    });
    if h.kind == RAY_KIND_STATIC
        && let Some(o) = static_of_hit(f, h.id)
    {
        v["object"] = land_object_json(pd, f, o, None);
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
        .position(|o| (o.land.0, o.land.1, o.ordinal) == key)
}

/// Every surface straight below `(x, z)` from `top` down to the terrain: roofs, bridges, floors, ground.
pub fn surfaces(pd: &ProfileData, f: &FolderView, x: f32, z: f32, top: f32) -> Vec<Value> {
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
        out.push(hit_json(pd, f, &h));
        if terrain {
            break;
        }
        y = h.pos.y - 0.05;
    }
    out
}

/// `point`: everything at `(x, z)` (and `y` when given).
pub fn point(
    pd: &ProfileData,
    world: &str,
    x: f32,
    z: f32,
    y: Option<f32>,
    radius: f32,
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
        "top_surface_height": r2(c.full_height(Vec3::new(x, top_y, z))),
        "surfaces_top_down": surfaces(pd, &f, x, z, top_y),
    });
    if let Some((wh, wt)) = c.water_at(Vec3::new(x, land_h, z))
        && (wt & 3 != 0 || wt == 1)
    {
        v["water"] = json!({"height": wh, "texture": wt, "cloud": wt == 1});
    }
    if let Some(y) = y {
        let p = Vec3::new(x, y, z);
        v["from_y"] = json!({
            "full_height": r2(c.full_height(p)),
            "under_height": r2(c.under_height(p)),
            "over_height": r2(c.over_height(p)),
            "note": "full_height: the ground a mover at y stands on (statics included); over_height: the ceiling above (65535 = none)",
        });
    }
    let folder = pd.game.worlds.folders.get(&key);
    if let Some(folder) = folder {
        let conts: Vec<Value> = folder
            .continents
            .iter()
            .filter(|ct| continent_contains(ct, x, z))
            .map(continent_json)
            .collect();
        v["continents"] = json!(conts);
        let regs: Vec<Value> = folder
            .regions
            .iter()
            .filter(|r| rect_contains(r.rect, x, z))
            .map(|r| region_json(pd, r))
            .collect();
        v["regions"] = json!(regs);
        let resp: Vec<Value> = folder
            .respawns
            .iter()
            .filter(|r| rect_contains(r.rect, x, z))
            .map(|r| respawn_json(pd, r))
            .collect();
        v["respawns"] = json!(resp);
    }
    let mut near: Vec<(f32, usize)> = f
        .objects
        .iter()
        .enumerate()
        .filter_map(|(i, o)| {
            let d = ((o.pos[0] - x).powi(2) + (o.pos[2] - z).powi(2)).sqrt();
            let boxed = f
                .colliding
                .get(&(o.land.0, o.land.1, o.ordinal))
                .is_some_and(|b| {
                    let (lo, hi) = obb_aabb(b);
                    x >= lo[0] && x <= hi[0] && z >= lo[2] && z <= hi[2]
                });
            (d <= radius || boxed).then_some((d, i))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    v["objects_near"] = json!(
        near.iter()
            .take(40)
            .map(|&(_, i)| land_object_json(pd, &f, i, Some((x, z))))
            .collect::<Vec<_>>()
    );
    let mut dn: Vec<(f32, usize)> = f
        .dyo
        .records
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let p = r.base.absolute_position(None);
            let d = ((p[0] - x).powi(2) + (p[2] - z).powi(2)).sqrt();
            (d <= radius.max(30.0)).then_some((d, i))
        })
        .collect();
    dn.sort_by(|a, b| a.0.total_cmp(&b.0));
    v["npcs_and_ctrls_near"] = json!(
        dn.iter()
            .take(20)
            .map(|&(_, i)| dyo_json(pd, &f, i, Some((x, z))))
            .collect::<Vec<_>>()
    );
    v["radius"] = json!(radius);
    Ok(v)
}

/// `area`: everything inside the box `[x0, z0, x1, z1]`.
pub fn area(pd: &ProfileData, world: &str, b: [f32; 4], limit: usize) -> Result<Value> {
    let b = [
        b[0].min(b[2]),
        b[1].min(b[3]),
        b[0].max(b[2]),
        b[1].max(b[3]),
    ];
    if (b[2] - b[0]) * (b[3] - b[1]) > 4.0e6 {
        bail!("the box is larger than 2 km x 2 km: use map for an overview");
    }
    let (key, _) = pd.folder_key(world)?;
    let f = pd.folder(world)?;
    let c = &f.collision;
    let inside = |p: [f32; 3]| p[0] >= b[0] && p[0] <= b[2] && p[2] >= b[1] && p[2] <= b[3];
    // Height statistics on a grid of at most 64 x 64 samples.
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
    let objs: Vec<usize> = (0..f.objects.len())
        .filter(|&i| inside(f.objects[i].pos))
        .collect();
    let dyo: Vec<usize> = (0..f.dyo.records.len())
        .filter(|&i| inside(f.dyo.records[i].base.absolute_position(None)))
        .collect();
    let mut v = json!({
        "profile": pd.paths.name,
        "world": f.name,
        "box": b,
        "terrain": {
            "min": r2(lo), "max": r2(hi), "mean": (sum / f64::from(cnt.max(1)) * 100.0).round() / 100.0,
            "blocked_attr_share": f64::from(nowalk) / f64::from(cnt.max(1)),
        },
        "objects_total": objs.len(),
        "objects_colliding": objs.iter().filter(|&&i| {
            let o = &f.objects[i];
            f.colliding.contains_key(&(o.land.0, o.land.1, o.ordinal))
        }).count(),
        "objects": objs.iter().take(limit).map(|&i| land_object_json(pd, &f, i, None)).collect::<Vec<_>>(),
        "npcs_and_ctrls": dyo.iter().take(limit).map(|&i| dyo_json(pd, &f, i, None)).collect::<Vec<_>>(),
    });
    if objs.len() > limit || dyo.len() > limit {
        v["truncated"] = json!(format!(
            "lists cut at {limit}; raise `limit` or shrink the box"
        ));
    }
    if let Some(folder) = pd.game.worlds.folders.get(&key) {
        v["respawns"] = json!(
            folder
                .respawns
                .iter()
                .filter(|r| rect_overlaps(r.rect, b))
                .map(|r| respawn_json(pd, r))
                .collect::<Vec<_>>()
        );
        v["regions"] = json!(
            folder
                .regions
                .iter()
                .filter(|r| rect_overlaps(r.rect, b))
                .map(|r| region_json(pd, r))
                .collect::<Vec<_>>()
        );
        v["continents"] = json!(
            folder
                .continents
                .iter()
                .filter(|ct| {
                    ct.vertices
                        .iter()
                        .any(|p| p[0] >= b[0] && p[0] <= b[2] && p[2] >= b[1] && p[2] <= b[3])
                        || [(b[0], b[1]), (b[2], b[1]), (b[0], b[3]), (b[2], b[3])]
                            .iter()
                            .any(|&(x, z)| continent_contains(ct, x, z))
                })
                .map(continent_json)
                .collect::<Vec<_>>()
        );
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
        "hit": hit.map(|h| hit_json(pd, &f, &h)),
        "note": "terrain and static objects only; doors and other ctrls are dynamic and not in this view",
    }))
}

/// `line`: terrain height, top surface and attribute every `step` metres from `(x0, z0)` to `(x1, z1)`.
pub fn line(pd: &ProfileData, world: &str, a: [f32; 2], b: [f32; 2], step: f32) -> Result<Value> {
    let f = pd.folder(world)?;
    let c = &f.collision;
    let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    let step = step.max(0.25);
    let n = ((len / step).ceil() as usize).clamp(1, 400);
    let mut rows = Vec::new();
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let (x, z) = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t);
        let lh = c.land_height(x, z);
        let top = c.full_height(Vec3::new(x, lh + 300.0, z));
        rows.push(json!([
            r2(t * len),
            r2(x),
            r2(z),
            r2(lh),
            r2(top),
            attr_name(c.height_attr(x, z))
        ]));
    }
    Ok(json!({
        "profile": pd.paths.name,
        "world": f.name,
        "columns": ["dist", "x", "z", "terrain", "top_surface", "attribute"],
        "rows": rows,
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
                    json!({"id": id, "define": d.map(|d| d.define_name.clone()), "title": d.map(|d| d.title.clone())})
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

/// `find`: NPCs (by name or character key), respawns (by monster name) and places (region keys and titles) whose
/// name contains `text`, case-insensitive.
pub fn find(pd: &ProfileData, world: &str, text: &str, limit: usize) -> Result<Value> {
    let (key, _) = pd.folder_key(world)?;
    let f = pd.folder(world)?;
    let t = text.to_ascii_lowercase();
    let has = |s: &str| s.to_ascii_lowercase().contains(&t);
    let mut npcs = Vec::new();
    for i in 0..f.dyo.records.len() {
        let j = dyo_json(pd, &f, i, None);
        let hit = ["name", "character_key", "mover", "ctrl_key"]
            .iter()
            .any(|k| j.get(*k).and_then(Value::as_str).is_some_and(has));
        if hit {
            npcs.push(j);
        }
    }
    let mut spawns = Vec::new();
    let mut places = Vec::new();
    if let Some(folder) = pd.game.worlds.folders.get(&key) {
        for r in &folder.respawns {
            if has(&pd.object_name(r.obj_type, r.index)) {
                spawns.push(respawn_json(pd, r));
            }
        }
        for r in &folder.regions {
            if has(&r.key) || r.title.as_deref().is_some_and(has) {
                places.push(region_json(pd, r));
            }
        }
        for ct in &folder.continents {
            if has(&ct.name) {
                places
                    .push(json!({"continent": continent_json(ct), "vertices": ct.vertices.len()}));
            }
        }
    }
    let mut models = Vec::new();
    for (i, o) in f.objects.iter().enumerate() {
        if models.len() >= limit {
            break;
        }
        if has(&pd.object_name(o.rec.obj_type, o.rec.base.index)) {
            models.push(land_object_json(pd, &f, i, None));
        }
    }
    npcs.truncate(limit);
    spawns.truncate(limit);
    places.truncate(limit);
    Ok(
        json!({"profile": pd.paths.name, "world": f.name, "npcs_and_ctrls": npcs, "respawns": spawns, "places": places, "objects": models}),
    )
}

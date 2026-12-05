//! The MCP side: JSON-RPC 2.0 over stdio, one message per line (the `stdio` transport of the Model Context
//! Protocol). Tools only: the view tools read; `respawn_edit`, `region_edit`, `npc_edit`, `object_edit`, `terrain_edit`, `terrain_paint`, `data_edit` and `layer` change the editor layer (never the
//! original data), each edit first as a dry run with a diff.

use crate::WorldTools;
use crate::world::edit;
use crate::world::query;
use crate::world::render::{MapRequest, map};
use anyhow::{Result, anyhow, bail};
use base64::Engine;
use serde_json::{Value, json};
use std::io::{BufRead, Write};

const PROTOCOL: &str = "2025-06-18";

fn profile_prop() -> Value {
    json!({"type": "string", "enum": ["v6", "v15"], "description": "Data profile: v6 (January 2006 client + .dev-v6/overrides) or v15 (VS22 V15 data + .dev/overrides). Default v6."})
}

fn world_prop() -> Value {
    json!({"type": "string", "description": "World: id (1 = Madrigal), WI_ define or folder name (WdMadrigal). Default 1."})
}

fn kind_prop() -> Value {
    json!({"type": "string", "enum": ["object", "sfx"], "description": "object (the land's nObj table, default) or sfx (its static effects, `table: sfx` in point / area)."})
}

fn opt_u32(a: &Value, k: &str) -> Result<Option<u32>> {
    opt_int(a, k)?
        .map(|v| u32::try_from(v).map_err(|_| anyhow!("`{k}` is out of range")))
        .transpose()
}

fn u32_pair(a: &Value, k: &str) -> Result<Option<(u32, u32)>> {
    int_array::<2>(a, k)?
        .map(|[lo, hi]| -> Result<(u32, u32)> {
            Ok((
                u32::try_from(lo).map_err(|_| anyhow!("`{k}` is out of range"))?,
                u32::try_from(hi).map_err(|_| anyhow!("`{k}` is out of range"))?,
            ))
        })
        .transpose()
}

fn land_ordinal(a: &Value) -> Result<((u16, u16), usize)> {
    let land = int_array::<2>(a, "land")?.ok_or_else(|| anyhow!("`land` [x, z] is required"))?;
    let land = (
        u16::try_from(land[0]).map_err(|_| anyhow!("`land` is out of range"))?,
        u16::try_from(land[1]).map_err(|_| anyhow!("`land` is out of range"))?,
    );
    let ordinal = opt_int(a, "ordinal")?.ok_or_else(|| anyhow!("`ordinal` is required"))?;
    let ordinal = usize::try_from(ordinal).map_err(|_| anyhow!("`ordinal` is negative"))?;
    Ok((land, ordinal))
}

fn detail_prop() -> Value {
    json!({"type": "string", "enum": ["short", "full"], "description": "short (default) or full records."})
}

/// The tool list for `tools/list`.
pub fn tool_list() -> Value {
    json!([
        {
            "name": "worlds",
            "description": "List the loadable worlds of a profile: ids, folder, size in lands and metres, MPU, continents, region and respawn counts.",
            "inputSchema": {"type": "object", "properties": {"profile": profile_prop()}},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "point",
            "description": "Everything at one world point (x east, z north, metres): terrain height and attribute, the top surface (max of terrain and objects), water, every surface straight down (roofs, bridges, rocks, ground; absolute heights) with the static object it belongs to, the continent / town, regions, monster respawn areas, the static objects within `radius` and the NPCs / ctrls nearby. With `y`: the height a mover at y stands on (the engine's full_height), the under and over heights, whether y is below the terrain or inside an object's collision box. Short object entries by default; detail=full for whole records.",
            "inputSchema": {"type": "object", "required": ["x", "z"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "x": {"type": "number"}, "z": {"type": "number"}, "y": {"type": "number"},
                "radius": {"type": "number", "description": "Metres for the nearby object list, default 8."},
                "detail": detail_prop()}},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "area",
            "description": "Everything inside a box [x0, z0, x1, z1] (at most 2 km x 2 km): terrain min / max / mean, the static objects (by default summed up per model; detail=full lists each, nearest the centre first), NPCs and ctrls (nearest the centre first), respawns, regions and continents that touch it. `types` picks sections, `colliding_only` and `model` filter the objects.",
            "inputSchema": {"type": "object", "required": ["x0", "z0", "x1", "z1"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "x0": {"type": "number"}, "z0": {"type": "number"}, "x1": {"type": "number"}, "z1": {"type": "number"},
                "detail": detail_prop(),
                "types": {"type": "array", "items": {"type": "string", "enum": ["terrain", "objects", "npcs", "respawns", "regions", "continents"]}, "description": "Sections to answer; default all."},
                "colliding_only": {"type": "boolean", "description": "Only objects with a collision body."},
                "model": {"type": "string", "description": "Only objects whose model name contains this."},
                "limit": {"type": "integer", "description": "List cap, default 40 (summary rows) or 50 (detail=full)."}}},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "ray",
            "description": "Collision along a segment (the client sim's ray_cast over terrain and static objects): the first hit, its distance, normal, slope and the object. Doors and other ctrls are not included.",
            "inputSchema": {"type": "object", "required": ["from", "to"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "from": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": "[x, y, z]"},
                "to": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": "[x, y, z]"}}},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "line",
            "description": "A height profile along a line on the ground: terrain height, top surface (objects included), attribute and the object making the top every `step` metres from (x0, z0) to (x1, z1), plus the largest rise and drop between rows. Shows walls, steps and ledges a walker meets.",
            "inputSchema": {"type": "object", "required": ["x0", "z0", "x1", "z1"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "x0": {"type": "number"}, "z0": {"type": "number"}, "x1": {"type": "number"}, "z1": {"type": "number"},
                "step": {"type": "number", "description": "Metres, default 1."}}},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "find",
            "description": "Search a world by name (case-insensitive substring; spaces ignored; Flarine finds Flaris): towns (the revival keys with their lodestar point), NPCs and ctrls of the .dyo (each says which field matched: name, character key or only the shared body model; name hits first), monster respawns (monster name), places (region keys and titles, continents with bounds), static object models. `near: [x, z]` sorts each list nearest first.",
            "inputSchema": {"type": "object", "required": ["text"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "text": {"type": "string"}, "limit": {"type": "integer", "description": "Per list, default 30."},
                "near": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": "[x, z]: nearest first, with dist."}}},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "map",
            "description": "A top-down PNG of a square area, shaded by height (top surface with objects, or terrain only), with collision boxes, blocked terrain, water and the cloud sea, continents, numbered regions (R1...), respawns and NPCs, a grid with its coordinates on the edges, a scale bar and your marks (A, B...). Labels that would cover others are left out (the legend says which). Returns the image, a legend (what each number is, the heights at your marks) and the saved file path. Top = north (+z).",
            "inputSchema": {"type": "object", "required": ["x", "z"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "x": {"type": "number", "description": "Centre x"}, "z": {"type": "number", "description": "Centre z"},
                "size": {"type": "number", "description": "Side in metres, default 200 (1 to 8000)."},
                "pixels": {"type": "integer", "description": "Side in pixels, default 512 (64 to 1024)."},
                "heights": {"type": "string", "enum": ["top", "terrain"], "description": "Default top (only up to 1500 m)."},
                "marks": {"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}, "description": "Points [x, z] to mark, lettered from A."},
                "boxes": {"type": "boolean", "description": "Draw the collision boxes of static objects (default true)."},
                "highlight": {"type": "string", "description": "Draw the objects whose model contains this in thick white, and list them."}}},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "respawn_edit",
            "description": "Change one monster / item / ctrl respawn of a world's .rgn: position, count, respawn time, aggressive count, the spawn rect, the monster (`index`), the day / hour / item ranges, and on respawn4+ lines (V15; every v6 line is respawn3) the starting AI state and angle. `id` is the respawn's id from point, area or find. Without save=true it is a dry run: the answer shows the line before and after, the values and warnings, and writes nothing. With save=true the file goes to the profile's editor layer (<home>/editor/main/data; the original data never changes; the replaced version is kept under history/). Only the changed numbers of that one line change. The game server reads the layer at start: restart it to see the edit in game.",
            "inputSchema": {"type": "object", "required": ["id"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "id": {"type": "integer", "description": "The respawn's id (its place in the .rgn) from point, area or find."},
                "pos": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": "[x, y, z] world metres."},
                "count": {"type": "integer", "description": "How many are alive at once (m_nMaxcb)."},
                "time": {"type": "integer", "description": "Respawn time in seconds."},
                "aggressive": {"type": "integer", "description": "How many of them attack first (m_nMaxAttackNum)."},
                "rect": {"type": "array", "items": {"type": "integer"}, "minItems": 4, "maxItems": 4, "description": "Spawn area [x1, z1, x2, z2] in world metres."},
                "index": {"type": "integer", "description": "Another monster (item, ctrl) index for the line (MI_*)."},
                "day": {"type": "array", "items": {"type": "integer"}, "minItems": 2, "maxItems": 2, "description": "[min, max] game day of the month it spawns on (1..30; respawn2+)."},
                "hour": {"type": "array", "items": {"type": "integer"}, "minItems": 2, "maxItems": 2, "description": "[min, max] game hour it spawns in (1..24; respawn2+)."},
                "item": {"type": "array", "items": {"type": "integer"}, "minItems": 2, "maxItems": 2, "description": "[min, max] items per spawn (item lines; respawn2+)."},
                "ai_state": {"type": "integer", "description": "Starting AI state (respawn4+ only; AIMonster.cpp: 1 INIT, 2 IDLE, 3 WANDER, 4 PURSUE, 5 EVADE, 6 RUNAWAY, 7 RAGE, 8 STAND, 9 PATROL, 10 RAGE_PATROL; 8 and 9 pin a one-monster line to its position and angle)."},
                "angle": {"type": "number", "description": "Yaw of a pinned one-monster line (respawn4+ only)."},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        },
        {
            "name": "region_edit",
            "description": "Change one region (town, revival point, trigger, portal ...) of a world's .rgn: its spawn position, rect, attribute flags (RA_*), teleport target, music, sound, script, key and the entry conditions (req; region3 lines). `id` is the region's id from point, area or find. Without save=true it is a dry run: the record's line before and after, the values and warnings; nothing is written. With save=true the file goes to the profile's editor layer (the original data never changes; the replaced version is kept under history/). Only the changed numbers of the record's first line change; the title and description blocks stay. Restart the game server to see it in game.",
            "inputSchema": {"type": "object", "required": ["id"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "id": {"type": "integer", "description": "The region's id (its place among the .rgn's regions) from point, area or find."},
                "pos": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": "[x, y, z] world metres: the point a revival region puts the player."},
                "rect": {"type": "array", "items": {"type": "integer"}, "minItems": 4, "maxItems": 4, "description": "[x1, z1, x2, z2] world metres."},
                "attribute": {"description": "RA_* flags: a number or a hex string such as \"0x410\"."},
                "tele_world": {"type": "integer", "description": "Portal destination world id (0 = not a portal)."},
                "tele_pos": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": "Portal destination [x, y, z]."},
                "music": {"type": "integer", "description": "BGM_* id played inside (0 = none)."},
                "direct_music": {"type": "boolean"},
                "script": {"type": "string", "description": "At most 31 ASCII characters, no quote."},
                "sound": {"type": "string"},
                "key": {"type": "string", "description": "The region's key (a revival point's name, e.g. flaris; a lodestar target)."},
                "target_key": {"type": "boolean", "description": "The key is a lodestar target."},
                "req": {"type": "object", "description": "Entry conditions (region3): item, item_count, min_level, max_level, quest, quest_flag, job, gender (a number, or null for none), check_party, check_guild, chao_key (booleans)."},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        },
        {
            "name": "object_edit",
            "description": "Move, turn or scale one static object (tree, rock, house, fence ...) of a world's .lnd land files. The object is named by its `land` [x, z] and `ordinal`, as point and area (detail=full) list them. Without save=true it is a dry run (the placement before and after); with save=true the land file goes to the profile's editor layer (the original data never changes; the replaced version is kept under history/). Only that record's yaw, pitch, roll, position and scale bytes change. A position on another land moves the record from its land file's table to the other land's (both files, one undo step; the answer gives its new land and ordinal). Restart the game server to see it in game (its collision moves with it).",
            "inputSchema": {"type": "object", "required": ["land", "ordinal"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "land": {"type": "array", "items": {"type": "integer"}, "minItems": 2, "maxItems": 2, "description": "[land_x, land_z] from point or area."},
                "ordinal": {"type": "integer", "description": "The object's place in its land's object table, from point or area."},
                "kind": kind_prop(),
                "pos": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": "[x, y, z] world metres."},
                "angle": {"type": "number", "description": "Yaw in degrees."},
                "pitch": {"type": "number", "description": "Pitch in degrees, -180 to 180 (the record's vAxis.x: a tilt about the world x axis, applied before the yaw)."},
                "roll": {"type": "number", "description": "Roll in degrees, -180 to 180 (the record's vAxis.z: a tilt about the world z axis, applied first)."},
                "scale": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": "[x, y, z] scale factors (above 0)."},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        },
        {
            "name": "models",
            "description": "The model catalog of static objects (kind object, mdlObj.inc type obj) or static effects (kind sfx): index, name, the folders it is filed under, the default scale and the model file. `query` filters by name or folder (substring). The index or name is what object_add takes.",
            "inputSchema": {"type": "object", "properties": {
                "profile": profile_prop(),
                "kind": {"type": "string", "enum": ["object", "sfx", "npc", "monster", "ctrl", "item"], "description": "object (default) / sfx: mdlObj models for object_add; npc: character.inc keys for npc_add; monster: movers for respawn_add (filed by level when some respawn spawns them); ctrl: propCtrl ctrls with a model for npc_add's ctrl; item: propItem items for respawn_add kind item."},
                "query": {"type": "string"},
                "limit": {"type": "integer", "description": "List cap, default 100."}}},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "names",
            "description": "The define names of the profile's headers that start with `prefix`, sorted by value: AII_ (AI interfaces), BELLI_ (belligerence), MTI_ (motions), MI_ (movers) ...; STATE_ gives the monster AI states (an enum of AIMonster.cpp). What npc_edit and respawn_edit take as numbers.",
            "inputSchema": {"type": "object", "required": ["prefix"], "properties": {
                "profile": profile_prop(), "prefix": {"type": "string"}}},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "object_add",
            "description": "Place a new static object (or sfx) in a world: appended to the object table of the land under (x, z). y defaults to the terrain height there (on_top=true: the top surface, objects included), angle to 0, scale to the model's own. Without save=true it is a dry run (the new record, its land and ordinal); with save=true the land file goes to the editor layer. Restart the game server to see it in game (its collision too).",
            "inputSchema": {"type": "object", "required": ["model", "x", "z"], "properties": {
                "profile": profile_prop(), "world": world_prop(), "kind": kind_prop(),
                "model": {"type": ["string", "integer"], "description": "Model index or name (from models)."},
                "x": {"type": "number"}, "z": {"type": "number"}, "y": {"type": "number"},
                "on_top": {"type": "boolean"},
                "angle": {"type": "number", "description": "Yaw in degrees."},
                "scale": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        },
        {
            "name": "object_delete",
            "description": "Delete one static object (or sfx) of a land, named by `land` [x, z] and `ordinal` as point / area (detail=full) list them. The objects after it on that land move down one ordinal. Without save=true it is a dry run; with save=true the land file goes to the editor layer (undo with layer undo).",
            "inputSchema": {"type": "object", "required": ["land", "ordinal"], "properties": {
                "profile": profile_prop(), "world": world_prop(), "kind": kind_prop(),
                "land": {"type": "array", "items": {"type": "integer"}, "minItems": 2, "maxItems": 2},
                "ordinal": {"type": "integer"},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": true},
        },
        {
            "name": "objects_batch",
            "description": "Many static object edits as ONE undo step (multi-select, copy / paste, duplicate, building a place): `ops` is a list of {op: edit, land: [x, z], ordinal, kind?, pos?: [x, y, z], angle?, pitch?, roll?, scale?: [x, y, z]} (a pos on another land moves the record there), {op: delete, land, ordinal, kind?} and {op: add, kind?, model, x, z, y?, on_top?, angle?, pitch?, roll?, scale?}; angles in degrees (pitch and roll -180 to 180, as object_edit). Every land / ordinal names the object as it is BEFORE the batch (no ordinal shifting to follow). At most 500 ops. A dry run unless save=true; the answer lists the counts, the files and the new records' land and ordinal.",
            "inputSchema": {"type": "object", "required": ["ops"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "ops": {"type": "array", "items": {"type": "object"}},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": true},
        },
        {
            "name": "objects_delete_all",
            "description": "Deletes every static object and / or static effect of a world's .lnd files (ATools' \"delete all objects\"), or only those whose pivot lies in `area` [x1, z1, x2, z2] (world metres), as ONE undo step. NPCs, ctrls, spawns and regions (.dyo / .rgn) stay, unlike ATools. A dry run unless save=true: the answer counts them per land and per model. Undo (layer action undo) brings them all back. Restart the game server to see it in game.",
            "inputSchema": {"type": "object", "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "kind": {"type": "string", "enum": ["object", "sfx", "all"], "description": "What goes: static objects, static effects or both (default all)."},
                "area": {"type": "array", "items": {"type": "number"}, "minItems": 4, "maxItems": 4, "description": "[x1, z1, x2, z2] world metres; absent: the whole world."},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": true},
        },
        {
            "name": "terrain_edit",
            "description": "A round terrain height brush at (x, z): mode raise / lower (by `amount` metres at full weight), flatten (towards the height `amount`) or smooth (towards the 3 x 3 average). `radius` metres (at most 128); `hardness` 0..1 is the part of the radius at full weight, the weight falls to 0 at the rim (default 0.5). Edge vertices shared by two or four land files get the same value in each; the walk / fly attribute of each vertex stays; heights are clamped to 0..999. Without save=true it is a dry run (vertices changed, lands, the change range, the centre before and after); with save=true each touched land file goes to the editor layer. Restart the game server to see it in game.",
            "inputSchema": {"type": "object", "required": ["x", "z", "radius", "mode"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "x": {"type": "number"}, "z": {"type": "number"},
                "radius": {"type": "number", "description": "Metres, at most 128."},
                "mode": {"type": "string", "enum": ["raise", "lower", "flatten", "smooth", "noise", "attribute"], "description": "noise: a random offset of up to `amount` m; attribute: paints `attribute` on every vertex inside the brush (heights stay)."},
                "shape": {"type": "string", "enum": ["round", "square"], "description": "Default round."},
                "attribute": {"type": "string", "enum": ["none", "nowalk", "nofly", "nomove", "die"], "description": "Mode attribute: what the ground becomes. nowalk: no walking (flying allowed; no monster spawns there); nofly: no flying; nomove: neither; die: entering kills; none clears it."},
                "amount": {"type": "number", "description": "Metres for raise / lower (0 to 100), the target height for flatten."},
                "hardness": {"type": "number", "description": "0..1, default 0.5."},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        },
        {
            "name": "attributes",
            "description": "The ground attributes inside a box [x0, z0, x1, z1] (at most 1024 m a side): every height vertex that is nowalk (1), nofly (2), nomove (3) or die (4), as [x, z, attribute], and the counts. As the game reads them (the editor layer on top). Paint them with terrain_edit mode attribute.",
            "inputSchema": {"type": "object", "required": ["box"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "box": {"type": "array", "items": {"type": "number"}, "minItems": 4, "maxItems": 4}}},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "terrain_paint",
            "description": "Paint a terrain texture (a Terrain.inc id; the client's `terrain` bundle lists them) with a round brush at (x, z): the texture's splat layer of each land goes up by the weight, the layers above it down by the same factor (they composite over each other in file order); a land without that texture gets a new layer on top (at most 64). `radius` metres (at most 128), `hardness` 0..1 (default 0.5), `strength` 0..1 (default 0.5). Each land is re-written with the byte-exact writer and only its layers change. Without save=true it is a dry run; with save=true each touched land goes to the editor layer. Restart the game server to see it in game.",
            "inputSchema": {"type": "object", "required": ["x", "z", "radius", "texture"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "x": {"type": "number"}, "z": {"type": "number"},
                "radius": {"type": "number", "description": "Metres, at most 128."},
                "texture": {"type": "integer", "description": "The terrain texture id (Terrain.inc)."},
                "strength": {"type": "number", "description": "0..1, default 0.5."},
                "erase": {"type": "boolean", "description": "Erase the texture instead: its layer goes down by the weight, the layers under it show again (default false)."},
                "hardness": {"type": "number", "description": "0..1, default 0.5."},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        },
        {
            "name": "terrain_colour",
            "description": "Paint the land colour (the RGB of the lands' light maps, multiplied x2 over the textures: #7f7f7f is neutral, darker shades, lighter brightens or tints) with a round brush at (x, z): each texel goes towards `rgb` by the weight. Every layer of a land gets the same RGB. Only the layers' light maps change; each land is re-written with the byte-exact writer. Without save=true it is a dry run. The game client shows it after a game server restart (the server itself does not use it).",
            "inputSchema": {"type": "object", "required": ["x", "z", "radius", "rgb"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "x": {"type": "number"}, "z": {"type": "number"},
                "radius": {"type": "number", "description": "Metres, at most 128."},
                "rgb": {"type": "string", "description": "#rrggbb; #7f7f7f is neutral."},
                "strength": {"type": "number", "description": "0..1, default 0.5."},
                "hardness": {"type": "number", "description": "0..1, default 0.5."},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        },
        {
            "name": "water_edit",
            "description": "Set the water of the 8 x 8-cell patches (16 x 16 per land) whose centre is within `radius` of (x, z), and of the patch under the point: `kind` water (a flat animated surface at world y `height`, animation `set` 0 river or 1 Harmonin), cloud (the cloud sea: two cloud layers at y 40 and 80) or none. None and cloud keep the stored height byte. Only the land's water section changes. Without save=true it is a dry run. The game client shows it after a game server restart.",
            "inputSchema": {"type": "object", "required": ["x", "z", "kind"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "x": {"type": "number"}, "z": {"type": "number"},
                "radius": {"type": "number", "description": "Metres, 0 to 128 (default 0: the one patch under the point)."},
                "kind": {"type": "string", "enum": ["water", "cloud", "none"]},
                "height": {"type": "integer", "description": "Water: the surface's world y, 0 to 255."},
                "set": {"type": "integer", "description": "Water: the animation set (default 0, river; 1 Harmonin)."},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        },
        {
            "name": "land_layers",
            "description": "The texture layers of one land in file order (later ones draw over earlier ones): texture id, patches enabled, texels covered, texels where the layer is the one on top (and its share), the mean alpha where it covers.",
            "inputSchema": {"type": "object", "required": ["land"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "land": {"type": "array", "items": {"type": "integer"}, "description": "[x, z] land index."}}},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "land_layer_delete",
            "description": "Delete one texture layer of a land (`index` from land_layers): the layers under it show where it was. Refused for the land's only layer and when a patch would be left with no layer (a hole in the ground). Without save=true it is a dry run.",
            "inputSchema": {"type": "object", "required": ["land", "index"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "land": {"type": "array", "items": {"type": "integer"}, "description": "[x, z] land index."},
                "index": {"type": "integer"},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": true},
        },
        {
            "name": "npc_edit",
            "description": "Move or turn one NPC or ctrl (door, chest, trigger) of a world's .dyo: its position and / or its yaw. `id` is the record's id from point, area or find (NPCs and ctrls carry it). Without save=true it is a dry run: the answer shows the placement before and after and writes nothing. With save=true the file goes to the profile's editor layer (the original data never changes; the replaced version is kept under history/). Only that record's yaw and position bytes change. The game server reads the layer at start: restart it to see the edit in game.",
            "inputSchema": {"type": "object", "required": ["id"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "id": {"type": "integer", "description": "The NPC's or ctrl's id (its place in the .dyo) from point, area or find."},
                "pos": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": "[x, y, z] world metres (y: the height it stands at)."},
                "angle": {"type": "number", "description": "Yaw in degrees (0 to 360)."},
                "key": {"type": "string", "description": "Mover: the character.inc key (who the NPC is: name, dialog, shop)."},
                "mover": {"type": "integer", "description": "Mover: the mover prop (MI_*, its body)."},
                "motion": {"type": "integer", "description": "Mover: the start motion (MTI_*; 0xFFFFFFFF or 0 = none). Our server ignores it (the original's InitMotion)."},
                "ai": {"type": "integer", "description": "Mover: the AI interface (AII_*: 0 NONE, 1 MOVER, 2 MONSTER, 3 HUMAN, 4 CLOCKWORKS, 5 PET ...). Our server ignores it: a .dyo mover is always an NPC."},
                "ai_state": {"type": "integer", "description": "Mover: the AI interface's state (dwAI2). Our server ignores it."},
                "belligerence": {"type": "integer", "description": "Mover: BELLI_* (1 PEACEFUL ... 13 RANGE). Our server uses it (a peaceful NPC cannot be attacked)."},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        },
        {
            "name": "ctrl_edit",
            "description": "The Control tab of a ctrl (chest, door, trap, trigger) placed in a world's .dyo: without `set` its element (432 bytes, every field by name with its meaning, the UA_* bits of `set`); with `set` (field: value) the record is written again in its own on-disk layout and the file parsed back (only this record may change). Fields: set (UA_ITEM 1, UA_LEVEL 2, UA_QUEST 4, UA_CLASS 8, UA_GENDER 16, UA_TELEPORT 32, UA_QUEST_END 64, UA_PLAYER_ID 128), set_item, set_item_count, set_level, set_quest_num / set_flag_num, set_gender, set_job (32 flags), set_endu (hits to open), min / max_item_num, inside_item_kind / inside_item_per (4 each), mon_res_kind / mon_res_num / mon_act_attack (3 each), trap_oper_type / trap_random_per / trap_delay, trap_kind / trap_level (3 each), link_ctrl_key, ctrl_key, set_quest_num1 / 2, set_flag_num1 / 2, tele_world_id, tele_x / y / z. `id` is the record's id from point, area or find (npcs_and_ctrls); or `respawn`, the id of a ctrl respawn of the world's .rgn (respawns): its element is on the line and only the changed numbers are rewritten; the line has no keys, 16 jobs before respawn7, and no key item count / quests advanced / teleport under marker 1 (`not_stored`). A dry run unless save=true.",
            "inputSchema": {"type": "object", "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "id": {"type": "integer", "description": "A .dyo record id."},
                "respawn": {"type": "integer", "description": "Or an .rgn respawn id (a ctrl respawn)."},
                "set": {"type": "object", "description": "field: value (numbers, \"0x..\" hex, arrays for the array fields, strings for the keys)."},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        },
        {
            "name": "npc_add",
            "description": "Place a new NPC or ctrl in a world's .dyo: `copy` an existing record of this world by id (an NPC, a door, a chest ...), or name a character.inc `key` (MaFl_Juria): a copy of its first placement in any world, or for a key never placed a new record (its figure's mover, or `mover`); or a new `ctrl` (a propCtrl id or name from models kind ctrl: a chest, door, trigger) with an empty element, filled afterwards with ctrl_edit. At (x, z), y on the ground unless given, yaw `angle`. Without save=true a dry run. The game server reads it at start.",
            "inputSchema": {"type": "object", "required": ["x", "z"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "copy": {"type": "integer", "description": "A record id of this world's .dyo to copy."},
                "key": {"type": "string", "description": "A character.inc key."},
                "ctrl": {"type": ["string", "integer"], "description": "A new ctrl: its propCtrl id or name."},
                "mover": {"type": "integer", "description": "Mover index (MI_*) to use instead of the template's."},
                "x": {"type": "number"}, "z": {"type": "number"}, "y": {"type": "number"},
                "angle": {"type": "number", "description": "Yaw in degrees."},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        },
        {
            "name": "npc_delete",
            "description": "Delete one NPC or ctrl of a world's .dyo by its id (from point, area or find). The later ids move down by one. Without save=true a dry run.",
            "inputSchema": {"type": "object", "required": ["id"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "id": {"type": "integer"},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": true},
        },
        {
            "name": "respawn_add",
            "description": "Add a respawn (a monster, or kind item) to a world's .rgn: a new line after the last respawn, in the file's own layout (version and tail fields of a respawn of the same file). `what` is the monster's (item's) index or name. Spawn point (x, z), y on the ground unless given; `rect` [x1, z1, x2, z2], or a square of `half` metres around the point (default 20). `count` (default 5), `time` seconds (default 60), `aggressive` (default 0). Without save=true a dry run.",
            "inputSchema": {"type": "object", "required": ["what", "x", "z"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "kind": {"type": "string", "enum": ["mover", "item"]},
                "what": {"type": ["string", "integer"]},
                "x": {"type": "number"}, "z": {"type": "number"}, "y": {"type": "number"},
                "rect": {"type": "array", "items": {"type": "integer"}, "minItems": 4, "maxItems": 4},
                "half": {"type": "integer"},
                "count": {"type": "integer"}, "time": {"type": "integer"}, "aggressive": {"type": "integer"},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        },
        {
            "name": "respawn_delete",
            "description": "Delete one respawn of a world's .rgn by its id (from point, area or find). The later ids move down by one. Without save=true a dry run.",
            "inputSchema": {"type": "object", "required": ["id"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "id": {"type": "integer"},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": true},
        },
        {
            "name": "data_files",
            "description": "The editable data files of a profile: prop tables (propItem.txt, propMover.txt, propSkill.txt, propSkillAdd.csv ...), string tables (*.txt.txt) and define headers (*.h), with the layer each is read from (editor / overrides / resource).",
            "inputSchema": {"type": "object", "properties": {"profile": profile_prop()}},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "data_rows",
            "description": "Rows of a data file as the game reads it (the editor layer, else overrides, else Resource). A prop table answers each row's line, key (its dwID) and named cells (the `=` cells left out unless `columns` names them; IDS_ keys with their text); a string table its keys and texts; a define header its names and values. Pick rows by `row` (a key such as MI_AIBATT1 / IDS_PROPMOVER_TXT_000006 / II_WEA_SWO_WOODEN, or a line number) or by `find` (a part of the key or of a row's text, e.g. a monster's name).",
            "inputSchema": {"type": "object", "required": ["file"], "properties": {
                "profile": profile_prop(),
                "file": {"type": "string", "description": "e.g. propMover.txt, propItem.txt, propMover.txt.txt, defineItem.h."},
                "row": {"description": "A row's key (string) or line number (integer)."},
                "find": {"type": "string", "description": "Case-insensitive part of the key or of a text of the row."},
                "columns": {"type": "array", "items": {"type": "string"}, "description": "Only these columns (header names such as dwAddHp, or c<i>)."},
                "offset": {"type": "integer"},
                "limit": {"type": "integer", "description": "Default 20."}}},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "data_edit",
            "description": "Change one row of a prop table (`set`: column: value), one text of a string table (`text`) or one define (`value`), by line patching: only the edited cell's characters change, the file keeps its encoding and every other byte. The result is loaded by the game's own loader before anything is shown or written: the answer lists what the game reads differently (game.changes, e.g. movers.20 (Aibatt).hp), the loader warnings or errors it adds, and refuses an edit that adds an error. Without save=true it is a dry run. With save=true the file goes to the profile's editor layer (the original data never changes; the replaced version is kept under history/; one undo step). Restart the game server to see it in game.",
            "inputSchema": {"type": "object", "required": ["file", "row"], "properties": {
                "profile": profile_prop(),
                "file": {"type": "string", "description": "e.g. propMover.txt, propItem.txt, propMover.txt.txt, defineItem.h."},
                "row": {"description": "Table: the row's key (dwID, e.g. MI_AIBATT1) or line number. Strings: the IDS key. Defines: the define's name."},
                "set": {"type": "object", "description": "Table only: column (header name or c<i>) to new value; numbers or define names; `=` for no value."},
                "text": {"type": "string", "description": "String table only: the new text."},
                "value": {"type": "string", "description": "Define header only: the new value (decimal or 0x hex)."},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        },
        {
            "name": "world_settings",
            "description": "A world's own settings (its .wld, ATools' World menu): without `set` the settings as the game reads them and the editable keys; with `set` (key: value) a line-patched edit checked by the game's loader (the answer lists what the game reads differently), a dry run unless save=true. Keys: indoor, fly (true / false), ambient and diffuse (0xAARRGGBB or #rrggbb), lightDir [x, y, z], fogSetting [start, end, density], bgm, pkmode (numbers), revival [world id, \"key\"], sky and cloud [day, evening, night] texture names, sun, moon. size and MPU are refused.",
            "inputSchema": {"type": "object", "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "set": {"type": "object", "description": "key: value, e.g. {\"fogSetting\": [40, 250, 0], \"ambient\": \"#a0a0b0\"}."},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        },
        {
            "name": "continent_edit",
            "description": "Change one continent of a world's .wld.cnt (the areas with their own name, town flag and, with use_envir, light, fog, weather and sky; `worlds` and `area` list them): `set` (town, name, use_envir, use_real_data, weather, ambient [r, g, b], diffuse [r, g, b], fog [start, end], sky / cloud [on, texture]) and / or `vertices` (the new outline, 3 to 100 points [x, z] or [x, y, z]). Line-patched in its block, checked by the game's loader; a dry run unless save=true.",
            "inputSchema": {"type": "object", "required": ["id"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "id": {"type": "integer", "description": "The continent's C_id."},
                "set": {"type": "object"},
                "vertices": {"type": "array", "items": {"type": "array", "items": {"type": "number"}}},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        },
        {
            "name": "continent_add",
            "description": "Add a continent to a world's .wld.cnt (ATools' continent dialog, new): a block at the end of the file (made when the world has none). `id` (C_id, 1 to 255; the game gives some a meaning in ContinentDef.h, CONT_FLARIS = 1 ...) defaults to the lowest free one; `set` takes continent_edit's keys (name defaults to Continent<id>; town 0, use_envir 0, use_real_data 1 as the data's blocks); `vertices` is the outline, 3 to 100 points [x, z] or [x, y, z]. Checked by the game's loader; a dry run unless save=true.",
            "inputSchema": {"type": "object", "required": ["vertices"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "id": {"type": "integer", "description": "C_id, 1 to 255; default the lowest free one."},
                "set": {"type": "object"},
                "vertices": {"type": "array", "items": {"type": "array", "items": {"type": "number"}}},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        },
        {
            "name": "world_new",
            "description": "Make a brand-new world in the editor layer (ATools' New world): `width` x `length` flat lands (1 to 16 each, default 2 x 2) at `height` (default 100) with one texture layer (`texture`, a Terrain.inc id; default the template land's first), the `template` world's .wld (light, fog, sky, MPU; new size, no revival line), and one line in World.inc with the id (`id`, default one above the highest). No NPCs, spawns, continents or title: add them with the other tools. One undo step; the game's loader reads it back; the game server sees it at its next start (GM teleport to the id).",
            "inputSchema": {"type": "object", "required": ["folder"], "properties": {
                "profile": profile_prop(),
                "folder": {"type": "string", "description": "The new folder name, e.g. WdSandbox (letters and digits)."},
                "id": {"type": "integer"},
                "width": {"type": "integer"}, "length": {"type": "integer"},
                "height": {"type": "number"},
                "texture": {"type": "integer"},
                "template": {"type": "string", "description": "The world to copy the .wld and land format from (default the `world` argument / default world)."},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false},
        },
        {
            "name": "continent_delete",
            "description": "Delete a continent from a world's .wld.cnt (ATools' continent dialog, delete): its block and the blank line before it, every other byte kept. Checked by the game's loader; a dry run unless save=true; undo brings it back.",
            "inputSchema": {"type": "object", "required": ["id"], "properties": {
                "profile": profile_prop(), "world": world_prop(),
                "id": {"type": "integer", "description": "The continent's C_id."},
                "save": {"type": "boolean", "description": "Write it (default false: dry run)."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": true},
        },
        {
            "name": "layer",
            "description": "The profile's editor layer: list the edited files (with a warning when the original below changed since the first edit) and the undo / redo steps, undo or redo the last edit (one step per edit, all its files), or revert one file (this also clears the undo steps) (the game reads the original again; the dropped version is kept under history/).",
            "inputSchema": {"type": "object", "required": ["action"], "properties": {
                "profile": profile_prop(),
                "action": {"type": "string", "enum": ["list", "revert", "undo", "redo"]},
                "path": {"type": "string", "description": "For revert: the file, e.g. World/WdMadrigal/WdMadrigal.rgn."}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": true},
        },
    ])
}

fn num(a: &Value, k: &str) -> Result<f32> {
    a.get(k)
        .and_then(Value::as_f64)
        .map(|v| v as f32)
        .ok_or_else(|| anyhow!("`{k}` (a number) is required"))
}

fn opt_num(a: &Value, k: &str) -> Option<f32> {
    a.get(k).and_then(Value::as_f64).map(|v| v as f32)
}

fn vec3(a: &Value, k: &str) -> Result<[f32; 3]> {
    let v = a
        .get(k)
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("`{k}` ([x, y, z]) is required"))?;
    if v.len() != 3 {
        return Err(anyhow!("`{k}` must have 3 numbers"));
    }
    let g = |i: usize| {
        v[i].as_f64()
            .map(|f| f as f32)
            .ok_or_else(|| anyhow!("`{k}`: not a number"))
    };
    Ok([g(0)?, g(1)?, g(2)?])
}

fn pair(a: &Value, k: &str) -> Result<Option<[f32; 2]>> {
    let Some(v) = a.get(k) else { return Ok(None) };
    let l = v
        .as_array()
        .filter(|l| l.len() == 2)
        .ok_or_else(|| anyhow!("`{k}` must be [x, z]"))?;
    let g = |i: usize| {
        l[i].as_f64()
            .map(|f| f as f32)
            .ok_or_else(|| anyhow!("`{k}`: not a number"))
    };
    Ok(Some([g(0)?, g(1)?]))
}

fn int_array<const N: usize>(a: &Value, k: &str) -> Result<Option<[i32; N]>> {
    let Some(v) = a.get(k) else { return Ok(None) };
    let l = v
        .as_array()
        .filter(|l| l.len() == N)
        .ok_or_else(|| anyhow!("`{k}` must be {N} integers"))?;
    let mut out = [0i32; N];
    for (o, x) in out.iter_mut().zip(l) {
        *o = x
            .as_f64()
            .filter(|f| f.fract() == 0.0 && f.abs() < 1e9)
            .ok_or_else(|| anyhow!("`{k}`: not an integer"))? as i32;
    }
    Ok(Some(out))
}

fn opt_int(a: &Value, k: &str) -> Result<Option<i64>> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_i64()
            .map(Some)
            .ok_or_else(|| anyhow!("`{k}` must be an integer")),
    }
}

/// Runs one tool; returns the MCP `content` array.
pub fn call_tool(t: &WorldTools, name: &str, a: &Value) -> Result<Vec<Value>> {
    let profile = a.get("profile").and_then(Value::as_str).unwrap_or("v6");
    let world = match a.get("world") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => "1".to_owned(),
    };
    let text = |v: Value| -> Vec<Value> {
        vec![json!({"type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default()})]
    };
    // The edit tools load the profile themselves (a save drops it).
    match name {
        "respawn_edit" => {
            let id = opt_int(a, "id")?.ok_or_else(|| anyhow!("`id` is required"))?;
            let to_i32 = |k: &str| -> Result<Option<i32>> {
                opt_int(a, k)?
                    .map(|v| i32::try_from(v).map_err(|_| anyhow!("`{k}` is out of range")))
                    .transpose()
            };
            let e = edit::RespawnEdit {
                pos: if a.get("pos").is_some() {
                    Some(vec3(a, "pos")?)
                } else {
                    None
                },
                max_count: to_i32("count")?,
                time_s: opt_int(a, "time")?
                    .map(|v| u32::try_from(v).map_err(|_| anyhow!("`time` is out of range")))
                    .transpose()?,
                max_attack_num: to_i32("aggressive")?,
                rect: int_array::<4>(a, "rect")?,
                index: opt_int(a, "index")?
                    .map(|v| u32::try_from(v).map_err(|_| anyhow!("`index` is out of range")))
                    .transpose()?,
                day: u32_pair(a, "day")?,
                hour: u32_pair(a, "hour")?,
                item: u32_pair(a, "item")?,
                ai_state: opt_int(a, "ai_state")?
                    .map(|v| u32::try_from(v).map_err(|_| anyhow!("`ai_state` is out of range")))
                    .transpose()?,
                angle: opt_num(a, "angle"),
            };
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            let id = usize::try_from(id).map_err(|_| anyhow!("`id` is negative"))?;
            return Ok(text(edit::respawn_edit(t, profile, &world, id, &e, save)?));
        }
        "region_edit" => {
            let id = opt_int(a, "id")?.ok_or_else(|| anyhow!("`id` is required"))?;
            let id = usize::try_from(id).map_err(|_| anyhow!("`id` is negative"))?;
            let attribute = match a.get("attribute") {
                None | Some(Value::Null) => None,
                Some(Value::String(t)) => {
                    let h = t.trim();
                    let v = match h.strip_prefix("0x").or_else(|| h.strip_prefix("0X")) {
                        Some(x) => u32::from_str_radix(x, 16),
                        None => h.parse::<u32>(),
                    };
                    Some(v.map_err(|_| anyhow!("`attribute` {t:?} is not a number"))?)
                }
                Some(v) => Some(
                    v.as_u64()
                        .and_then(|n| u32::try_from(n).ok())
                        .ok_or_else(|| anyhow!("`attribute` is not a 32-bit number"))?,
                ),
            };
            let e = edit::RegionEdit {
                pos: if a.get("pos").is_some() {
                    Some(vec3(a, "pos")?)
                } else {
                    None
                },
                rect: int_array::<4>(a, "rect")?,
                attribute,
                tele_world: opt_int(a, "tele_world")?
                    .map(|v| u32::try_from(v).map_err(|_| anyhow!("`tele_world` is out of range")))
                    .transpose()?,
                tele_pos: if a.get("tele_pos").is_some() {
                    Some(vec3(a, "tele_pos")?)
                } else {
                    None
                },
                music: opt_u32(a, "music")?,
                direct_music: a.get("direct_music").and_then(Value::as_bool),
                script: a.get("script").and_then(Value::as_str).map(str::to_owned),
                sound: a.get("sound").and_then(Value::as_str).map(str::to_owned),
                key: a.get("key").and_then(Value::as_str).map(str::to_owned),
                target_key: a.get("target_key").and_then(Value::as_bool),
                ..Default::default()
            };
            let mut e = e;
            if let Some(q) = a.get("req").and_then(Value::as_object) {
                // null (or -1) = none: u32::MAX for the unsigned fields, -1 for the signed ones
                let u = |k: &str| -> Result<Option<u32>> {
                    match q.get(k) {
                        None => Ok(None),
                        Some(Value::Null) => Ok(Some(u32::MAX)),
                        Some(v) => match v.as_i64() {
                            Some(-1) => Ok(Some(u32::MAX)),
                            Some(n) => u32::try_from(n)
                                .map(Some)
                                .map_err(|_| anyhow!("req.{k}: {n} is out of range")),
                            None => bail!("req.{k}: a number or null"),
                        },
                    }
                };
                let i = |k: &str| -> Result<Option<i32>> {
                    match q.get(k) {
                        None => Ok(None),
                        Some(Value::Null) => Ok(Some(-1)),
                        Some(v) => v
                            .as_i64()
                            .and_then(|n| i32::try_from(n).ok())
                            .map(Some)
                            .ok_or_else(|| anyhow!("req.{k}: a number or null")),
                    }
                };
                let b = |k: &str| q.get(k).and_then(Value::as_bool);
                for k in q.keys() {
                    if ![
                        "item",
                        "item_count",
                        "min_level",
                        "max_level",
                        "quest",
                        "quest_flag",
                        "job",
                        "gender",
                        "check_party",
                        "check_guild",
                        "chao_key",
                    ]
                    .contains(&k.as_str())
                    {
                        bail!("req.{k}: unknown field");
                    }
                }
                e.req_item = u("item")?;
                e.req_item_count = u("item_count")?;
                e.req_min_level = u("min_level")?;
                e.req_max_level = u("max_level")?;
                e.req_quest = i("quest")?;
                e.req_quest_flag = i("quest_flag")?;
                e.req_job = i("job")?;
                e.req_gender = i("gender")?;
                e.req_check_party = b("check_party");
                e.req_check_guild = b("check_guild");
                e.req_chao_key = b("chao_key");
            }
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            return Ok(text(edit::region_edit(t, profile, &world, id, &e, save)?));
        }
        "models" => {
            let kind = a.get("kind").and_then(Value::as_str).unwrap_or("object");
            let limit = a.get("limit").and_then(Value::as_u64).unwrap_or(100) as usize;
            let q = a.get("query").and_then(Value::as_str);
            return Ok(text(crate::world::place::models(
                t, profile, kind, q, limit,
            )?));
        }
        "names" => {
            let prefix = a.get("prefix").and_then(Value::as_str).unwrap_or("");
            return Ok(text(crate::world::place::names(t, profile, prefix)?));
        }
        "object_add" => {
            let model = match a.get("model") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Number(n)) => n.to_string(),
                _ => bail!("`model` (index or name) is required"),
            };
            let add = crate::world::place::ObjectAdd {
                kind: a
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("object")
                    .to_owned(),
                model,
                pos: [num(a, "x")?, num(a, "z")?],
                y: opt_num(a, "y"),
                on_top: a.get("on_top").and_then(Value::as_bool).unwrap_or(false),
                angle: opt_num(a, "angle").unwrap_or(0.0),
                scale: if a.get("scale").is_some() {
                    Some(vec3(a, "scale")?)
                } else {
                    None
                },
            };
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            return Ok(text(crate::world::place::object_add(
                t, profile, &world, &add, save,
            )?));
        }
        "object_delete" => {
            let (land, ordinal) = land_ordinal(a)?;
            let kind = a.get("kind").and_then(Value::as_str).unwrap_or("object");
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            return Ok(text(crate::world::place::object_delete(
                t, profile, &world, land, ordinal, kind, save,
            )?));
        }
        "object_edit" => {
            let (land, ordinal) = land_ordinal(a)?;
            let kind = a.get("kind").and_then(Value::as_str).unwrap_or("object");
            let e = edit::ObjectEdit {
                pos: if a.get("pos").is_some() {
                    Some(vec3(a, "pos")?)
                } else {
                    None
                },
                angle: opt_num(a, "angle"),
                pitch: opt_num(a, "pitch"),
                roll: opt_num(a, "roll"),
                scale: if a.get("scale").is_some() {
                    Some(vec3(a, "scale")?)
                } else {
                    None
                },
            };
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            return Ok(text(edit::object_edit(
                t, profile, &world, land, ordinal, kind, e, save,
            )?));
        }
        "ctrl_edit" => {
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            if let Some(r) = opt_int(a, "respawn")? {
                let r = usize::try_from(r).map_err(|_| anyhow!("`respawn` is negative"))?;
                return Ok(text(crate::world::ctrl::ctrl_edit_respawn(
                    t,
                    profile,
                    &world,
                    r,
                    a.get("set").and_then(Value::as_object),
                    save,
                )?));
            }
            let id = opt_int(a, "id")?
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| {
                    anyhow!("`id` (a .dyo record) or `respawn` (an .rgn respawn) is required")
                })?;
            return Ok(text(crate::world::ctrl::ctrl_edit(
                t,
                profile,
                &world,
                id,
                a.get("set").and_then(Value::as_object),
                save,
            )?));
        }
        "objects_batch" => {
            let ops = a
                .get("ops")
                .and_then(Value::as_array)
                .ok_or_else(|| anyhow!("`ops` (a list) is required"))?;
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            return Ok(text(crate::world::batch::objects_batch(
                t, profile, &world, ops, save,
            )?));
        }
        "objects_delete_all" => {
            let kind = a.get("kind").and_then(Value::as_str).unwrap_or("all");
            let (objects, sfx) = match kind {
                "object" => (true, false),
                "sfx" => (false, true),
                "all" => (true, true),
                k => bail!("kind {k:?}: object, sfx or all"),
            };
            let area = match a.get("area") {
                None | Some(Value::Null) => None,
                Some(v) => {
                    let n: Vec<f32> = v
                        .as_array()
                        .ok_or_else(|| anyhow!("`area` is [x1, z1, x2, z2]"))?
                        .iter()
                        .map(|x| x.as_f64().map(|f| f as f32))
                        .collect::<Option<_>>()
                        .ok_or_else(|| anyhow!("`area` holds numbers"))?;
                    let arr: [f32; 4] = n
                        .try_into()
                        .map_err(|_| anyhow!("`area` is [x1, z1, x2, z2]"))?;
                    Some(arr)
                }
            };
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            let what = crate::world::clear::DeleteAll { objects, sfx, area };
            return Ok(text(crate::world::clear::objects_delete_all(
                t, profile, &world, what, save,
            )?));
        }
        "terrain_edit" => {
            let mode = a
                .get("mode")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("`mode` is required"))?;
            let b = crate::world::terrain::Brush {
                x: num(a, "x")?,
                z: num(a, "z")?,
                radius: num(a, "radius")?,
                mode: crate::world::terrain::BrushMode::parse(mode)?,
                amount: opt_num(a, "amount").unwrap_or(0.0),
                hardness: opt_num(a, "hardness").unwrap_or(0.5),
                square: a.get("shape").and_then(Value::as_str) == Some("square"),
                attribute: match a.get("attribute") {
                    Some(Value::String(s)) => crate::world::terrain::attribute_offset(s)?,
                    Some(Value::Number(n)) => {
                        crate::world::terrain::attribute_offset(&n.to_string())?
                    }
                    _ => 0.0,
                },
            };
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            return Ok(text(crate::world::terrain::terrain_edit(
                t, profile, &world, &b, save,
            )?));
        }
        "attributes" => {
            let v: Vec<f32> = a
                .get("box")
                .and_then(Value::as_array)
                .map(|b| {
                    b.iter()
                        .filter_map(Value::as_f64)
                        .map(|x| x as f32)
                        .collect()
                })
                .unwrap_or_default();
            let b: [f32; 4] = v
                .try_into()
                .map_err(|_| anyhow!("`box` is [x0, z0, x1, z1]"))?;
            return Ok(text(crate::world::terrain::ground_attributes(
                t, profile, &world, b,
            )?));
        }
        "terrain_paint" => {
            let tex = opt_int(a, "texture")?.ok_or_else(|| anyhow!("`texture` is required"))?;
            let p = crate::world::terrain::Paint {
                x: num(a, "x")?,
                z: num(a, "z")?,
                radius: num(a, "radius")?,
                hardness: opt_num(a, "hardness").unwrap_or(0.5),
                strength: opt_num(a, "strength").unwrap_or(0.5),
                texture: u16::try_from(tex).map_err(|_| anyhow!("`texture` is out of range"))?,
                erase: a.get("erase").and_then(Value::as_bool).unwrap_or(false),
            };
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            return Ok(text(crate::world::terrain::terrain_paint(
                t, profile, &world, &p, save,
            )?));
        }
        "terrain_colour" => {
            use crate::world::surface;
            let rgb = a
                .get("rgb")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("`rgb` (#rrggbb) is required"))?;
            let c = surface::Colour {
                x: num(a, "x")?,
                z: num(a, "z")?,
                radius: num(a, "radius")?,
                hardness: opt_num(a, "hardness").unwrap_or(0.5),
                strength: opt_num(a, "strength").unwrap_or(0.5),
                rgb: surface::parse_rgb(rgb)?,
            };
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            return Ok(text(surface::terrain_colour(t, profile, &world, &c, save)?));
        }
        "water_edit" => {
            use crate::world::surface;
            let kind = a
                .get("kind")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("`kind` is required"))?;
            let kind = surface::WaterKind::parse(kind)?;
            let height = opt_int(a, "height")?;
            if kind == surface::WaterKind::Water && height.is_none() {
                bail!("`height` (the surface's world y) is required for water");
            }
            let w = surface::WaterStroke {
                x: num(a, "x")?,
                z: num(a, "z")?,
                radius: opt_num(a, "radius").unwrap_or(0.0),
                kind,
                height: u8::try_from(height.unwrap_or(0))
                    .map_err(|_| anyhow!("`height` must be 0 to 255"))?,
                set: u8::try_from(opt_int(a, "set")?.unwrap_or(0))
                    .map_err(|_| anyhow!("`set` must be 0 to 63"))?,
            };
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            return Ok(text(surface::water_edit(t, profile, &world, &w, save)?));
        }
        "land_layers" | "land_layer_delete" => {
            use crate::world::surface;
            let land =
                int_array::<2>(a, "land")?.ok_or_else(|| anyhow!("`land` [x, z] is required"))?;
            let land = (
                u16::try_from(land[0]).map_err(|_| anyhow!("`land` is out of range"))?,
                u16::try_from(land[1]).map_err(|_| anyhow!("`land` is out of range"))?,
            );
            if name == "land_layers" {
                return Ok(text(surface::land_layers(t, profile, &world, land)?));
            }
            let index = opt_int(a, "index")?.ok_or_else(|| anyhow!("`index` is required"))?;
            let index = usize::try_from(index).map_err(|_| anyhow!("`index` is negative"))?;
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            return Ok(text(surface::land_layer_delete(
                t, profile, &world, land, index, save,
            )?));
        }
        "npc_add" | "npc_delete" | "respawn_add" | "respawn_delete" => {
            use crate::world::spawn;
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            let id = || -> Result<usize> {
                let i = opt_int(a, "id")?.ok_or_else(|| anyhow!("`id` is required"))?;
                usize::try_from(i).map_err(|_| anyhow!("`id` is negative"))
            };
            let out = match name {
                "npc_delete" => spawn::npc_delete(t, profile, &world, id()?, save)?,
                "respawn_delete" => spawn::respawn_delete(t, profile, &world, id()?, save)?,
                "npc_add" => {
                    let add = spawn::NpcAdd {
                        copy: opt_int(a, "copy")?
                            .map(|c| usize::try_from(c).map_err(|_| anyhow!("`copy` is negative")))
                            .transpose()?,
                        key: a.get("key").and_then(Value::as_str).map(str::to_owned),
                        ctrl: match a.get("ctrl") {
                            Some(Value::String(s)) => Some(s.clone()),
                            Some(Value::Number(n)) => Some(n.to_string()),
                            _ => None,
                        },
                        mover: opt_int(a, "mover")?
                            .map(|m| {
                                u32::try_from(m).map_err(|_| anyhow!("`mover` is out of range"))
                            })
                            .transpose()?,
                        pos: [num(a, "x")?, num(a, "z")?],
                        y: opt_num(a, "y"),
                        angle: opt_num(a, "angle").unwrap_or(0.0),
                    };
                    spawn::npc_add(t, profile, &world, &add, save)?
                }
                _ => {
                    let what = match a.get("what") {
                        Some(Value::String(s)) => s.clone(),
                        Some(Value::Number(n)) => n.to_string(),
                        _ => bail!("`what` (index or name) is required"),
                    };
                    let int = |k: &str, d: i64| -> Result<i64> { Ok(opt_int(a, k)?.unwrap_or(d)) };
                    let add = spawn::RespawnAdd {
                        kind: a
                            .get("kind")
                            .and_then(Value::as_str)
                            .unwrap_or("mover")
                            .to_owned(),
                        what,
                        pos: [num(a, "x")?, num(a, "z")?],
                        y: opt_num(a, "y"),
                        count: i32::try_from(int("count", 5)?)
                            .map_err(|_| anyhow!("`count` is out of range"))?,
                        time_s: u32::try_from(int("time", 60)?)
                            .map_err(|_| anyhow!("`time` is out of range"))?,
                        aggressive: i32::try_from(int("aggressive", 0)?)
                            .map_err(|_| anyhow!("`aggressive` is out of range"))?,
                        rect: int_array::<4>(a, "rect")?,
                        half: i32::try_from(int("half", 20)?)
                            .map_err(|_| anyhow!("`half` is out of range"))?,
                    };
                    spawn::respawn_add(t, profile, &world, &add, save)?
                }
            };
            return Ok(text(out));
        }
        "npc_edit" => {
            let id = opt_int(a, "id")?.ok_or_else(|| anyhow!("`id` is required"))?;
            let id = usize::try_from(id).map_err(|_| anyhow!("`id` is negative"))?;
            let e = edit::PlacementEdit {
                pos: if a.get("pos").is_some() {
                    Some(vec3(a, "pos")?)
                } else {
                    None
                },
                angle: opt_num(a, "angle"),
                key: a.get("key").and_then(Value::as_str).map(str::to_owned),
                mover: opt_u32(a, "mover")?,
                motion: opt_u32(a, "motion")?,
                ai: opt_u32(a, "ai")?,
                ai_state: opt_u32(a, "ai_state")?,
                belligerence: opt_u32(a, "belligerence")?,
            };
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            return Ok(text(edit::npc_edit(t, profile, &world, id, e, save)?));
        }
        "data_files" => return Ok(text(crate::data::data_files(t, profile)?)),
        "data_rows" => {
            let file = a
                .get("file")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("`file` is required"))?;
            let columns = match a.get("columns") {
                Some(Value::Array(c)) => Some(
                    c.iter()
                        .map(|v| match v {
                            Value::String(s) => s.clone(),
                            other => other.to_string(),
                        })
                        .collect(),
                ),
                _ => None,
            };
            let to_usize = |k: &str, d: usize| -> Result<usize> {
                Ok(opt_int(a, k)?
                    .map(|v| usize::try_from(v).map_err(|_| anyhow!("`{k}` is out of range")))
                    .transpose()?
                    .unwrap_or(d))
            };
            return Ok(text(crate::data::data_rows(
                t,
                profile,
                file,
                a.get("row"),
                a.get("find").and_then(Value::as_str),
                columns,
                to_usize("offset", 0)?,
                to_usize("limit", 20)?,
            )?));
        }
        "data_edit" => {
            let file = a
                .get("file")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("`file` is required"))?;
            let row = a.get("row").ok_or_else(|| anyhow!("`row` is required"))?;
            let change = if let Some(Value::Object(set)) = a.get("set") {
                crate::data::DataChange::Cells(
                    set.iter()
                        .map(|(k, v)| {
                            (
                                k.clone(),
                                match v {
                                    Value::String(s) => s.clone(),
                                    other => other.to_string(),
                                },
                            )
                        })
                        .collect(),
                )
            } else if let Some(s) = a.get("text").and_then(Value::as_str) {
                crate::data::DataChange::Text(s.to_owned())
            } else if let Some(v) = a.get("value") {
                crate::data::DataChange::Value(match v {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
            } else {
                bail!("give `set` (a table), `text` (a string table) or `value` (a define)");
            };
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            return Ok(text(crate::data::data_edit(
                t, profile, file, row, &change, save,
            )?));
        }
        "continent_edit" => {
            let id = opt_u32(a, "id")?.ok_or_else(|| anyhow!("`id` is required"))?;
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            return Ok(text(crate::world::settings::continent_edit(
                t,
                profile,
                &world,
                id,
                a.get("set").and_then(Value::as_object),
                a.get("vertices")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice),
                save,
            )?));
        }
        "continent_add" => {
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            let vs = a
                .get("vertices")
                .and_then(Value::as_array)
                .ok_or_else(|| anyhow!("`vertices` (the outline) is required"))?;
            return Ok(text(crate::world::settings::continent_add(
                t,
                profile,
                &world,
                opt_u32(a, "id")?,
                a.get("set").and_then(Value::as_object),
                vs,
                save,
            )?));
        }
        "world_new" => {
            let folder = a
                .get("folder")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("`folder` (the new world's folder name) is required"))?;
            let size = |k: &str| -> Result<u32> { Ok(opt_u32(a, k)?.unwrap_or(2)) };
            let w = crate::world::new_world::WorldNew {
                folder: folder.to_owned(),
                id: opt_u32(a, "id")?,
                size: (size("width")?, size("length")?),
                template: a
                    .get("template")
                    .and_then(Value::as_str)
                    .map_or_else(|| world.clone(), str::to_owned),
                height: opt_num(a, "height").unwrap_or(100.0),
                texture: opt_u32(a, "texture")?
                    .map(|v| u16::try_from(v).map_err(|_| anyhow!("`texture` is too big")))
                    .transpose()?,
            };
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            return Ok(text(crate::world::new_world::world_new(
                t, profile, &w, save,
            )?));
        }
        "continent_delete" => {
            let id = opt_u32(a, "id")?.ok_or_else(|| anyhow!("`id` is required"))?;
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            return Ok(text(crate::world::settings::continent_delete(
                t, profile, &world, id, save,
            )?));
        }
        "world_settings" => {
            let save = a.get("save").and_then(Value::as_bool).unwrap_or(false);
            return Ok(text(crate::world::settings::world_settings(
                t,
                profile,
                &world,
                a.get("set").and_then(Value::as_object),
                save,
            )?));
        }
        "layer" => {
            let action = a
                .get("action")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("`action` is required"))?;
            return Ok(text(edit::layer_tool(
                t,
                profile,
                action,
                a.get("path").and_then(Value::as_str),
            )?));
        }
        _ => {}
    }
    let pd = t.profile(profile)?;
    let full = a.get("detail").and_then(Value::as_str) == Some("full");
    match name {
        "worlds" => Ok(text(query::worlds(&pd))),
        "point" => Ok(text(query::point(
            &pd,
            &world,
            num(a, "x")?,
            num(a, "z")?,
            opt_num(a, "y"),
            opt_num(a, "radius").unwrap_or(8.0),
            full,
        )?)),
        "area" => {
            let opts = query::AreaOptions {
                full,
                types: a
                    .get("types")
                    .and_then(Value::as_array)
                    .map(|l| {
                        l.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_ascii_lowercase)
                            .collect()
                    })
                    .unwrap_or_default(),
                colliding_only: a
                    .get("colliding_only")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                model: a.get("model").and_then(Value::as_str).map(str::to_owned),
                limit: a
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(if full { 50 } else { 40 }) as usize,
            };
            Ok(text(query::area(
                &pd,
                &world,
                [num(a, "x0")?, num(a, "z0")?, num(a, "x1")?, num(a, "z1")?],
                &opts,
            )?))
        }
        "ray" => Ok(text(query::ray(
            &pd,
            &world,
            vec3(a, "from")?,
            vec3(a, "to")?,
        )?)),
        "line" => Ok(text(query::line(
            &pd,
            &world,
            [num(a, "x0")?, num(a, "z0")?],
            [num(a, "x1")?, num(a, "z1")?],
            opt_num(a, "step").unwrap_or(1.0),
        )?)),
        "find" => Ok(text(query::find(
            &pd,
            &world,
            a.get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("`text` is required"))?,
            a.get("limit").and_then(Value::as_u64).unwrap_or(30) as usize,
            pair(a, "near")?,
        )?)),
        "map" => {
            let marks = a
                .get("marks")
                .and_then(Value::as_array)
                .map(|l| {
                    l.iter()
                        .filter_map(|p| {
                            let p = p.as_array()?;
                            Some([p.first()?.as_f64()? as f32, p.get(1)?.as_f64()? as f32])
                        })
                        .collect()
                })
                .unwrap_or_default();
            let req = MapRequest {
                world: world.clone(),
                center: [num(a, "x")?, num(a, "z")?],
                size_m: opt_num(a, "size").unwrap_or(200.0),
                px: a.get("pixels").and_then(Value::as_u64).unwrap_or(512) as u32,
                heights_top: a.get("heights").and_then(Value::as_str) != Some("terrain"),
                marks,
                boxes: a.get("boxes").and_then(Value::as_bool).unwrap_or(true),
                highlight: a
                    .get("highlight")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            };
            let (png, mut legend) = map(&pd, &req)?;
            std::fs::create_dir_all(&t.out_dir)?;
            let file = t.out_dir.join(format!(
                "{}-{}-{}-{}-{}m.png",
                pd.paths.name,
                world.to_ascii_lowercase(),
                req.center[0].round(),
                req.center[1].round(),
                req.size_m.round()
            ));
            std::fs::write(&file, &png)?;
            legend["file"] = json!(file.display().to_string());
            let b64 = base64::engine::general_purpose::STANDARD.encode(&png);
            Ok(vec![
                json!({"type": "image", "data": b64, "mimeType": "image/png"}),
                json!({"type": "text", "text": serde_json::to_string_pretty(&legend).unwrap_or_default()}),
            ])
        }
        _ => Err(anyhow!("unknown tool {name:?}")),
    }
}

fn reply(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn error(id: &Value, code: i64, msg: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": msg}})
}

/// Handles one JSON-RPC message; `None` for notifications.
pub fn handle(t: &WorldTools, msg: &Value) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    Some(match method {
        "initialize" => {
            let ver = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOL)
                .to_owned();
            reply(
                &id,
                json!({
                    "protocolVersion": ver,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "flyff-world", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": "View and edit a FlyffRewriteRust world (heights, static objects, NPCs, spawns, regions, collision, top-down map; respawn_edit changes spawns through the editor layer, dry run first). Coordinates are world metres: x east, z north, y up. Profiles v6 and v15; the first call of a profile loads its data (some seconds), the first call on a world builds its collision (Madrigal: some seconds more).",
                }),
            )
        }
        "ping" => reply(&id, json!({})),
        "tools/list" => reply(&id, json!({"tools": tool_list()})),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match call_tool(t, name, &args) {
                Ok(content) => reply(&id, json!({"content": content})),
                Err(e) => reply(
                    &id,
                    json!({"content": [{"type": "text", "text": format!("error: {e:#}")}], "isError": true}),
                ),
            }
        }
        _ => error(&id, -32601, &format!("method not found: {method}")),
    })
}

/// Serves MCP on stdin / stdout until stdin closes.
pub fn serve(t: &WorldTools) -> Result<()> {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(t, &msg),
            Err(e) => Some(error(&Value::Null, -32700, &format!("parse error: {e}"))),
        };
        if let Some(r) = resp {
            writeln!(out, "{r}")?;
            out.flush()?;
        }
    }
    Ok(())
}

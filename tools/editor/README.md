# flyff-editor: the editor tools (MCP for Claude, web page for the user)

Our rebuild of ATools' five editors (world, model, sfx, GUI, res) on our own Rust code: the map of the job, the
decisions and the execution plan are in `Documents/Flyff/notes/editor-tools.md`. One local program, three faces on one
core:

| Module | What |
| --- | --- |
| `src/layer.rs` | the core's editor layer: where every edit goes (below) |
| `src/world/` | the core's world part: profile data, worlds, collision; `query.rs` (point, area, ray, line, find), `render.rs` (the map PNG), `edit.rs` (the edit operations) |
| `src/mcp.rs` | the MCP server on stdio, for Claude |
| `src/http.rs` | the page and its API on 127.0.0.1, for the user (today the 2D viewer `src/viewer.html`) |

The front ends only call the core. The view tools read only (the one thing they write is the map PNGs,
`target/editor/maps/`); the edit tools (`respawn_edit`, `layer`, below) write only through the editor layer.

## The editor layer

Every edit goes to a layer in the profile home, never into `Resource` or `overrides/`:

```text
<home>/editor/<layer>/          .dev-v6/editor/main, .dev/editor/main (git-ignored)
    data/                       the edited files, at the base's spelling
    history/<stamp>/<path>      the version each save replaced (UTC stamp, 2026-12-05_143000.123Z)
    bases.json                  per edited file: copied from resource / override / none, size, xxh3
```

- The game server reads `data/` above `overrides/` (`paths.editor_dir`, default `editor/main/data`; a missing folder
  means no layer). Restart the server to see an edit. The editor's own views read it too.
- Copy on first edit, a snapshot per save, atomic writes (temp file and rename), and a warning when the base changed
  since the first edit (`base_status`: the v6 converter rewrites `overrides/`). `revert` drops a file from the layer.
- Throwing a layer away undoes all of it. Tests: `tests/layer.rs` (a fake data tree, no game data).

Built on our own crates, like the server: `flyff-data` (worlds, regions, respawns, continents, names, models),
`flyff-formats` (`.lnd` object tables, `.dyo`), `flyff-assets` (the server's collision build) and `flyff-sim` (the
client sim's collision queries: `ray_cast`, `full_height`, `under_height`, `over_height`).

## Profiles

| Profile | Data | Overrides |
| --- | --- | --- |
| `v6` (default) | `E:\Flyff\_extracted\v6-client-060119\Resource` | `.dev-v6/overrides` (the converter's output) |
| `v15` | `E:\Flyff\_extracted\VS22-Stable-Base\V15 - Stable Base\Resource` | `.dev/overrides` |

`FLYFF_V6_RESOURCE`, `FLYFF_V15_RESOURCE`, `FLYFF_V6_HOME`, `FLYFF_V15_HOME` replace them. A profile loads on its
first call (0.2 s warm, about 3 s cold), a world's collision on its first query (Madrigal 0.2 s warm, about 6 s cold).
Run `node profiles/v6/convert.mjs` first if the v6 overrides are stale; restart the server after data changes.

## MCP tools (world, view)

Coordinates are world metres: `x` east, `z` north, `y` up. `world` is an id (`1` = Madrigal, the default), a
`WI_` define or a folder name.

| Tool | Answers |
| --- | --- |
| `worlds` | the loadable worlds: ids, folder, size, MPU, continents, region and respawn counts |
| `point` | at `(x, z)` (and `y`): terrain height and attribute, the top surface (never below the terrain), water, every surface straight down with its object and slope (absolute heights); the continent, regions and respawn areas; static objects within `radius` and NPCs / ctrls nearby (short entries; `detail: "full"` for whole records). With `y`: `full_height` (the engine's: what a mover at y stands on), `under_height`, `over_height`, whether y is below the terrain or inside a collision box |
| `area` | a box `[x0, z0, x1, z1]` (at most 2 x 2 km): terrain min / max / mean, objects summed up per model (`detail: "full"`: each, nearest the centre first), NPCs and ctrls, respawns, regions, continents. `types`, `colliding_only`, `model`, `limit` |
| `ray` | the first terrain or static hit from `from` to `to`, with distance, normal, slope and object (doors and other ctrls are dynamic and not included) |
| `line` | a height profile on the ground: terrain, top surface, attribute and the top's object every `step` metres; the largest rise and drop |
| `find` | towns (revival keys with their lodestar point; "Flarine" finds flaris), NPCs / ctrls (with the field that matched, name hits first), monster respawns, places (continents with bounds) and object models by name; `near: [x, z]` sorts nearest first |
| `map` | a top-down PNG (centre, `size` m, `pixels`), shaded by height, with collision boxes (`boxes`, `highlight`), blocked terrain, water and the cloud sea, continents, regions (R1...), numbered respawns and NPCs (labels that would cover others are left out), a grid with coordinates, a scale bar and lettered `marks`; returns the image, a legend and the file path |

Each respawn in `point`, `area` and `find` carries its `id` (its place in the `.rgn`), the handle of `respawn_edit`;
each NPC and ctrl its `id` (its place in the `.dyo`), the handle of `npc_edit`.

## MCP tools (world, edit)

| Tool | Does |
| --- | --- |
| `respawn_edit` | one respawn of a world's `.rgn`: `pos`, `count`, `time` (s), `aggressive`, `rect` `[x1, z1, x2, z2]`. A dry run by default (the line before and after, the values, warnings); `save: true` writes it into the layer. Refused: a rect or position outside the world, a negative count, time 0. Warned: a monster count over the server's cap of 80, a time over a `short`, the position outside the rect |
| `region_edit` | one region (town, revival point, trigger, portal) of a world's `.rgn`: `pos`, `rect`, `attribute` (`RA_*`, a number or `"0x410"`), `tele_world`, `tele_pos`. Dry run by default; only the changed numbers of the record's first line change (title and description blocks stay). Older `region` / `region2` records (three in v6 WdEvent01) are refused. Also `music`, `direct_music`, `script`, `sound`, `key`, `target_key` and the entry conditions `req` (item, item_count, min / max level, quest, quest_flag, job, gender: a number or null for none; check_party, check_guild, chao_key), each only its own tokens (the region panel's Region tab). Our server checks the conditions on entering (`world/region.rs`) and the chao key and key on revival; music goes to the client; script and sound are only read. The title and description are string-table texts: the read tools answer each region's `title_key` / `desc_key` (and `desc`), `data_edit` on `World/<folder>/<folder>.txt.txt` changes them, and the region panel has the two fields |
| `object_edit` | one static object of a `.lnd`, named by `land` `[x, z]` and `ordinal` (as `point` / `area detail=full` list them): `pos`, `angle` (yaw), `pitch`, `roll` (degrees, written into -180..180), `scale`; `kind: "sfx"` for a record of the land's sfx table (listed with `table: "sfx"`; `pitch` / `roll` are listed only when not 0). Only that record's yaw, pitch, roll, position and scale bytes change. A position on another land moves the record between the two land files' tables (`moved_land`, the new `land` and `ordinal`; one undo step) |
| `models` | the catalog for `kind` object (754 `mdlObj.inc` models in v6) or sfx (464): index, name, folders, default scale, model file; `npc`: the `character.inc` keys (188), by key prefix; `monster`: the movers, by level when some respawn spawns them; `ctrl`: the `propCtrl` ctrls with a model, by kind (v6 18, V15 75); `item`: the `propItem` items, by kind. `query` filters |
| `object_add` | places a new object (or sfx) at `x`, `z`: appended to the table of the land under it; `y` on the terrain (or `on_top`: the top surface) unless given; `angle`; `scale` defaults to the model's own. The base words as every record of the data has them (pitch / roll 0, `type_dup` = type, motion `0xFFFFFFFF`, AI 0; ATools' `CObjectCreateCommand`) |
| `object_delete` | removes object (or sfx) `ordinal` of `land`; the later ordinals of that land move down by one |
| `objects_batch` | many static object edits as ONE undo step: `ops` of `edit` (land, ordinal, pos / angle / pitch / roll / scale; a pos on another land moves the record there), `delete` (land, ordinal) and `add` (model, x, z, y / on_top, angle, pitch, roll, scale; copy / paste and Duplicate keep the tilt), every object named by its land and ordinal BEFORE the batch; at most 500. Per land: in-place patches, removals from the back, appends; each land parsed again against the expected table. The page's multi-select uses it: Ctrl + click adds or removes, Shift + drag on empty ground selects a box, drag a white mark to move the group, an exact offset and a turn, Duplicate, Ctrl + C / Ctrl + V (at the mouse) / Ctrl + D, Delete |
| `objects_delete_all` | ATools' "delete all objects": every static object and / or effect (`kind` object / sfx / all) of a world, or only those whose pivot lies in `area` `[x1, z1, x2, z2]`, as ONE undo step. NPCs, ctrls, spawns and regions stay (ATools deletes the `.dyo` records too). One splice per land table (`flyff_formats::writer::lnd_keep_records`); each land parsed again: heights, water, layers and the other table unchanged, the table exactly the records that stay. Dry run by default (counts per land and per model) |
| `terrain_edit` | a round height brush at `x`, `z`: `radius` (at most 128 m), `mode` raise / lower (`amount` m) / flatten (towards the height `amount`) / smooth, `hardness` 0..1. A vertex on a land edge is written into every land file holding it; each land keeps its own walk / fly flag of the vertex; heights clamped to 0..999; only height bytes change. Also `mode` noise (a random offset of up to `amount` m, seeded by the vertex and the stroke) and attribute (`attribute` none / nowalk / nofly / nomove / die on every vertex inside the brush, in every land holding it, the height kept; ATools' mode 4), and `shape` square. The file stores height + attribute (1000s) in one f32, so a vertex with an attribute keeps its height to about 0.5 mm (the original's format); undo restores the exact bytes |
| `attributes` | the flagged ground vertices inside a box (at most 1024 m a side) as `[x, z, HATTR]` with counts; the page's View switch "ground attributes" draws them as crosses (orange no walk, cyan no fly, red no move, magenta die) |
| `terrain_paint` | paints a `Terrain.inc` texture (`texture` id) with a round brush (`radius`, `hardness`, `strength` 0..1): the texture's splat layer up, the layers above it down; a land without it gets a layer on top (at most 64). Only the land's layers change |
| `terrain_colour` | paints the land colour (`rgb` `#rrggbb`; the RGB of the lands' light maps, x2 over the textures, so `#7f7f7f` is neutral) with the same round brush (`radius`, `hardness`, `strength`); every layer of a land gets the same RGB, the alphas stay. Only the layers' light maps change |
| `water_edit` | the water of the 32 m patches (8 x 8 cells, 16 x 16 per land) whose centre is within `radius` of `x`, `z`, and of the patch under the point: `kind` water (`height` the surface's world y 0..255, `set` 0 river / 1 Harmonin), cloud (the cloud sea, drawn at y 40 and 80) or none; none and cloud keep the stored height byte. Only the water section changes |
| `land_layers` | the texture layers of `land` `[x, z]` in file order: texture, patches enabled, texels covered, texels and share where it is the one on top, mean alpha |
| `land_layer_delete` | deletes layer `index` of `land`; refused for the only layer and when a patch would keep no enabled layer (a hole in the ground) |
| `npc_edit` | one NPC or ctrl (door, chest, trigger) of a world's `.dyo`: `pos` `[x, y, z]` and / or `angle` (yaw, degrees). Dry run by default (the placement before and after), `save: true` writes it into the layer. Refused: a position outside the world, an unknown id. Only that record's yaw and position bytes change (`flyff_formats::writer::patch_dyo_placement`); the result is parsed again and must differ in exactly those fields |
| `respawn_add` | a new respawn line after the file's last one, in the file's own layout (version and tail fields of a respawn of the same file): `what` (monster or, `kind: item`, item; index or name), `x`, `z` (y on the ground), `rect` or a square of `half` m, `count`, `time`, `aggressive` |
| `respawn_delete` | removes respawn `id` (its lines); later ids move down by one |
| `names` | the define names of a prefix from the profile's headers, by value (`AII_`, `BELLI_`, `MTI_`, `MI_` ...); `STATE_` gives the monster AI states of `AIMonster.cpp` |
| `ctrl_edit` | the Control tab of a ctrl placed in the `.dyo` (chest, door, trap, trigger): without `set` its element (432 bytes) by field with meanings, the `UA_*` bits of `set`, the names of the key item, the items and monsters; with `set` the record is written again in its own on-disk layout (full, 16 jobs, or the oldest) and the file parsed back (only that record may change). What a layout cannot store is refused (jobs 16 to 31 in the 16-job layout; the second / third quest, item count and teleport in the oldest). The 3D page's NPC panel has the tab for a ctrl. Our server reads every field (`flyff-game/src/world/ctrl/`). Not covered: ctrls spawned by `.rgn` control respawns; `respawn` instead of `id`: a ctrl spawned by an `.rgn` line, only the changed numbers of the line rewritten (no keys on a line, 16 jobs before `respawn7`, no key item count / quests / teleport under marker 1: `not_stored`) |
| `npc_add` | a new `.dyo` record before the terminator: a `copy` of a record of this world (NPC, door, chest ...), or a character `key` (a copy of its first placement in any world, else a new mover record from its figure or `mover`), or a new `ctrl` (a `propCtrl` id or name: an empty element in the variant of the file's ctrls, filled with `ctrl_edit`); `x`, `z`, `angle` |
| `npc_delete` | removes record `id`; later ids move down by one |
| `world_settings` | a world's `.wld` (ATools' World menu): without `set` the settings as the game reads them, its continents and the editable keys; `set` patches lines (indoor, fly, ambient, diffuse, lightDir, fogSetting, bgm, pkmode, revival, sky, cloud, sun, moon; a missing key's line is added; `size` and `MPU` refused), checked by the game's loader like a data edit. The page's "World settings and continents" panel |
| `continent_edit` | one continent of the `.wld.cnt` by its `C_id`: `set` (town, name, use_envir, use_real_data, weather, ambient, diffuse, fog, sky, cloud; a missing line is added in its block) and / or `vertices` (3 to 100 points replace the block's `VERTEX` run); the other blocks keep their bytes; checked by the loader. The page shows the picked continent's outline and its fields; "Edit the outline" edits the points by mouse (drag a point, click the ground to add one on the nearest side, Alt + click removes one), "New continent" draws a new one by clicks, "Delete continent" takes two clicks |
| `continent_add` / `continent_delete` | ATools' continent dialog, new and delete: `continent_add` appends a block to the world's `.wld.cnt` (made when the world has none: `WORLD <folder>.wld`), `id` 1 to 255 (default the lowest free; the game names some in `ContinentDef.h`), `set` as `continent_edit` (name defaults to `Continent<id>`; town 0, own environment 0, real data 1), `vertices` 3 to 100 points; `continent_delete` removes a block and the blank line before it. Both checked by the game's loader, dry run by default, one undo step |
| `world_new` | a brand-new world in the layer (ATools' New world): `folder`, `width` x `length` flat lands (1 to 16) at `height` with one texture layer, the `template` world's `.wld` (new size, no revival), one numeric-id line in `World.inc`; no NPCs, spawns, continents or title; one undo step, read back by the game's loader; the server sees it at its next start |
| `layer` | `undo` / `redo` the last edit (one step per edit, all its files; `layer/undo/`, 100 kept, a revert clears them); `list` the edited files and the undo / redo labels (with the changed-base warning), `revert` one (`path`, e.g. `World/WdMadrigal/WdMadrigal.rgn`) |

How an edit is written (`flyff_formats::world_text::rgn_patch`): the record's own line is patched token by token
(only the changed numbers; V15's irregular spacing stays), the file's other bytes never change, and the result is
parsed again: only that record may differ and it must hold the edit, else nothing is written. After a save the
editor drops the loaded profile, so its views read the edit. **Restart the game server to see it in game.** Both
edit tools keep an axis's stored value when the new one is within 0.006 m of it (the read tools round to 0.01 m, so
a front end that moves a thing along one axis sends the others rounded).

A buried object (a rock foot under the ground) makes the engine's `GetFullHeight` answer below the terrain; the tools
show the top as the max of the two and keep the engine value under `from_y`.

## MCP tools (data: props, string tables, defines)

The second editor of the order (`src/data/`): the prop tables (`prop*.txt`, `prop*.csv`), string tables
(`*.txt.txt`) and define headers (`*.h`) the game reads, each at the top of its layers (editor layer, overrides,
Resource).

| Tool | Does |
| --- | --- |
| `data_files` | the editable files of the profile, with their kind and the layer each is read from |
| `data_rows` | rows of a file: `row` (a key such as `MI_AIBATT1`, `IDS_PROPMOVER_TXT_000006`, a define name, or a line number) or `find` (part of the key or of a row's text, e.g. a monster's name), `columns`, `offset`, `limit`. A table row answers its named cells (the header comment's names when they match the row width, else `c0`, `c1` ...; `=` cells only when asked), the text of its `IDS_` keys and its numeric `id` (the value of its key define) |
| `data_edit` | one table row (`set`: column to value), one string (`text`) or one define (`value`); dry run by default, `save: true` into the layer (one undo step) |

How an edit is written and checked: the file is decoded so that it encodes back byte for byte (UTF-16 with or without
its mark, or a byte file read as Latin-1, so CP949 comments survive); only the edited cell's characters change, a byte
file takes ASCII only. Then **the game's own loader** (`flyff_data::load_all`, as the server at start) loads the
profile with the patched file on top of a copy of the layer, and the answer lists what the game reads differently
(`game.changes`, e.g. `movers.20 (Small Aibatt).add_hp: 171 -> 500`; about 1 s), the loader warnings and errors the
edit adds or removes. An edit that adds a loader error (an unknown define, say) is refused.

**The page:** `flyff-editor --http 5390 --repo ../FlyffRewriteRust`, then `http://127.0.0.1:5390/data` (no game
server or Vite needed): files, a find box, a row's cells in file order with the texts of its `IDS_` keys, Check (the
dry run with the game's verdict), Save, and the layer's Undo / Redo (shared with the world editor: the button's
tooltip names the step).

**The page with 3D:** `web/editor-data.html` (`web/src/editor/data/`), the same tools plus the selected row's model:
an item of `propItem.txt` as its item model, a mover of `propMover.txt` as its monster or NPC playing MTI_STAND, in the
game's own preview renderer (the `modelView` preset, orbited around the model's bounds; drag turns, the wheel zooms,
a double click resets). It boots the client like the 3D editor, so it needs the same three processes (below, "The
editor page"); open `http://127.0.0.1:5175/editor-data.html`. Not yet: ctrls, skills' effects, NPC figures (a mover row
has no `character.inc` key, so an NPC shows its bare mover). Block comments
(`/* ... */`) are skipped as the game's scanner does. Not yet: adding or deleting rows, strings or defines, the
`.inc` script files.

Checked: `tests/data_edit.rs` (every prop table, string table and define header of both data sets decoded and
encoded back byte for byte; every row, string and define patched at once and parsed again; the strings and defines
also read by `StringTable::load_text` and `Defines::scan_header` before and after; the `data_edit` loop on a
temporary layer for v6 and V15); in game, `tests/tests/editor_layer_spawn.rs` `edited_monster_hp_in_game` (a Small
Aibatt with `dwAddHp` 5000 shows 4986 HP after the bot's first hit; 157 without the layer).

## The editor page (3D, step 4)

`web/editor.html` (code in `web/src/editor/`): the game client's own renderer showing a world, with the respawn rects
draped over the terrain (orange monsters, yellow items, cyan ctrls; violet regions on request). Click a rect (or a row
of the list, or a search hit) to select it; the right panel shows its values. Edit with the mouse (drag a corner
handle to resize, drag inside the rect to move rect and position together, Shift + click to put the position) or in
the fields; the draft is drawn green. NPCs (pink) and ctrls (cyan) of the `.dyo` stand as posts with a diamond; click
one (it wins over a rect around it), drag it (it stays on the ground) or Shift + click to put it, set its yaw in the
panel (step 5). Regions: the list, or on the ground with "show regions"; the same drags as spawns, fields for the
flags and the teleport. "show static objects": the objects of a 240 m box as small marks; click, drag (they keep
their height above the ground), yaw and scale. "terrain brush": a ring follows the mouse, a click is a dry run of one
stroke (or, with "save each click at once", a saved stroke), and "paint texture" paints one of the client's
`Terrain.inc` textures. The page loads its lands from the editor program (`GET /file/<path>?profile=`, `.lnd`
and world minimaps only; Vite's `/editor-file/` proxy), so after a save or revert the view reloads with the new ground, textures and
object places at once; the game shows them after a server restart. "place objects" opens the object browser
(`placer.ts`): the catalog as a tree by its `mdlObj.inc` folders (English glosses beside the Korean names) with a
search, random or fixed yaw, a random scale range, a grid snap and "stand on objects"; the chosen model follows the
mouse as a ghost with the yaw and scale the next click places, and a click saves it (`object_add`). A selected object
is deleted with its Delete button or the Delete key, twice. The browser's kinds "NPCs" and "monster spawns" place an
NPC by its key (`npc_add`) or a spawn with count, time, aggressive count and a square rect (`respawn_add`); "ctrls"
places a new chest, door or trigger (`npc_add ctrl`, empty: fill its Control tab) and "item spawns" items lying on
the ground (`respawn_add` kind item); a selected NPC, ctrl or spawn is deleted the same way. Each kind has favourites (the star on a row) and the recently chosen ones on top of its tree (ATools' "Favoris" folder; per browser and profile, localStorage). A selected ctrl spawn of the `.rgn` gets the Control tab too (`ctrl_edit respawn`; the fields its line cannot hold are greyed out). A selected object gets handles (`gizmo.ts`, three.js TransformControls): move
(G), turn (R: yaw, pitch and roll rings in world axes; the fields under Rotation give exact values), scale (T), with axis locks, uniform scale and a snap; **L** locks the selection (object, group or NPC; ATools' lock): clicks keep it and a left drag anywhere moves it; **Ctrl + X** cuts (copy, then delete, one undo step); "Delete all objects" under the hiding tools clears the world or a square around the view (Check counts first, then a red button saves; `objects_delete_all`); the draft shows as a ghost of
the model where it will go, and Save writes it like the fields. Dragged onto another land, the object moves to that
land file. The paint brush picks its texture from a tree (`texturePicker.ts`: folders with English glosses, a search,
favourites and recent ones kept per browser); Alt + click on the ground picks the texture there. A selected NPC has a Mover tab (character key, mover body,
belligerence, start motion, AI interface, AI state; `npc_edit`) and a selected respawn a Spawn tab (the monster, day /
hour / item ranges, AI state and yaw on respawn4+ lines; `respawn_edit`), as dropdowns of the real define names
(`propsTabs.ts`); fields our server does not use say so. The NPCs and up to 4 monsters per spawn rect (200 nearest the camera) are
drawn as their game models, animated: the page runs a local wasm sim like the character-select previews
(`movers.ts`, `SimPreviewHost`) and hands its render view and an entity table to the renderer; a mover without a
skeleton stands in its default pose, and if the sim cannot start the marks stay (View: "monster / NPC models") (the app's browser pane suppresses `confirm()`).
The brush has three more modes (`surfaceTools.ts`, round 4): "land colour" (a colour input and "neutral"; Alt + click
picks the colour there; `terrain_colour`), "water / cloud sea" (kind, surface height, animation set; Alt + click picks
the patch there, or the ground height on dry land; `water_edit`) and "land layers": a click opens the Layers panel of
that land (top of the draw order first, the share where each is on top; "paint with" hands its texture to the paint
brush; delete, twice; `land_layers`, `land_layer_delete`).
The three land brushes and the layer delete share one rewrite (`world::surface::rewrite_lands`): the land is written
with the byte-exact writer, parsed back, and must equal the original except in its layers or its water.
Placing and deleting splice one record into or out of the land's table (`lnd_append_record` /
`lnd_remove_record`): every other byte stays, and the result must parse back to exactly the edit. Undo / redo: the buttons in the layer box or Ctrl+Z / Ctrl+Y.
The status line under the mouse shows x, y, z, the land, the walk / fly flag, the texture on top and the spawn or
NPC there; the View switches hide the 3D objects, spawn rects, NPC marks and names. **Seeing into interiors**
(View section, `web/src/editor/hiding.ts`, nothing written): "cut away all above y" cuts every model at a height
(through the geometry: a dungeon tunnel carries its ceiling in the same model as its floor), with a slider and "to the
selection"; **H** hides the selected objects, **Shift + H** the objects above the selection (ATools' "objects above":
pivots higher than the selection's centre within 100 m), **Alt + H** shows them all again (the cut stays as its
switch says). Hidden objects cannot be picked. **Check** runs `respawn_edit` as a dry run and shows the line before and after;
**Save to layer** writes it; the layer list on the left reverts a file. Camera: left drag pans, right drag turns,
wheel zooms, WASD / arrows, Q / E. The address keeps `#<profile>/<world>/<x>/<z>`.

**View switches** (the View section, ATools' View menu): collision boxes (red: the box around each static object's
collision, the objects near the view), the land / patch / cell grids draped on the ground (land 128 cells, patch 16,
cell = MPU metres; the cell grid only near the view), fog, sky, an editing light (bright, the same at every hour),
wireframe (every world material; the handles keep their look), the game hour (1 to 24: the day cycle's light, fog
colour, sky and night lights), and top / front / 45° camera buttons. Fog and the editing light go through
`WorldRenderer.envFilter` (null in the game).

**Navigator** (top left, ATools' navigator): the world's land minimaps (`<folder>XX-ZZ.dds` through the program's
`/file/` route, so the editor layer's copy wins; grey for a land without one), the continents' outlines and the camera
(point, view direction, reach). Click or drag moves the camera; the wheel zooms 1x to 8x (zoomed, the map follows the
camera); N or its button hides it.

It needs three processes (development; embedding the built page in the exe comes later):

```bash
# 1. the profile's game server (the data and the renderer's files; the page decides the profile from it)
bash scripts/serve.sh v6 server
# 2. the editor program (queries and edits)
target/editor/flyff-editor-viewer.exe --http 5390 --repo .
# 3. Vite with both proxies: /editor-api/<tool> -> the program's /api/<tool>, the rest -> the game server
cd web && FLYFF_DEV_PORT=18089 FLYFF_EDITOR_PORT=5390 npx vite --port 5174
```

Then open http://127.0.0.1:5174/editor.html. The page is a development entry only: it is not part of the game's
production build (`vite build` inputs), so it never ships with the game client. It boots like the game (bootstrap,
manifests, wasm, decode workers, bundles) but opens no socket and has no sim, movers or effects
(`web/src/editor/world.ts`). Picking marches the mouse ray over the renderer's terrain height field
(`web/src/editor/pick.ts`); static objects are not hit. Not yet: an edit by Claude over MCP does not show on an open
page until the view moves to a new area or the page reloads (the MCP and the page are separate processes).

## The 2D viewer

`flyff-editor --http 5390` serves http://127.0.0.1:5390/ (local only): the same map with pan (drag), zoom (wheel)
and a click that shows what `point` answers, a search box over `find` (a hit centres the map), the world list, and
the profile, height and box switches. The state is in the URL hash. Read only; it calls the same code as the MCP
(`POST /api/<tool>` with the tool's arguments). The page is `src/viewer.html`, compiled into the binary. Run it from a copy
(`target/editor/flyff-editor-viewer.exe`, as `Documents/Flyff/.claude/launch.json` does) so a running viewer never
locks the build.

## Build, install, register

```bash
cargo build --profile fasttest -p flyff-editor
cp target/fasttest/flyff-editor.exe target/editor/flyff-editor.exe   # Claude Code runs this copy
```

Claude Code holds the copy open while it runs the server, so a rebuild never fails on a locked file. To install a new
build while a session runs it: Windows lets a running exe be renamed, so move the old copy aside
(`flyff-editor-old.exe`), copy the new one in, and start a new session (or `/mcp`). Registered in `Documents/Flyff/.mcp.json` as `flyff-editor`
(the tools show up as `mcp__flyff-editor__point` and so on).

By hand, without MCP:

```bash
target/fasttest/flyff-editor.exe call point '{"x":6855,"z":3330,"y":110}'
target/fasttest/flyff-editor.exe call map '{"x":6855,"z":3330,"size":120,"marks":[[6855,3330]]}'
```

Tests (each skips itself when its data is missing; the edit loop needs the v6 overrides of `FLYFF_V6_HOME`):

```bash
export FLYFF_V6_HOME='C:\Users\Neo\Documents\Flyff\FlyffRewriteRust\.dev-v6'
cargo test --profile fasttest -p flyff-editor -- --nocapture
```

- `tests/rgn_edit.rs`: every respawn of both data sets (v6 852, V15 1579) written whole and patched in place parses
  back to the edit; the loop (dry run, save, reload, revert) on a temporary layer.
- `tests/region_edit.rs`: every region3 record of both data sets (v6 78, V15 190) patched in five fields parses back
  to the edit; the loop on a temporary layer.
- `tests/object_edit.rs`: every static object of both data sets (v6 31 698, V15 68 987) turned, moved and scaled
  parses back with no other byte changed; the loop (the Flaris rock; its collision moves along).
- `tests/terrain_edit.rs`: the brush rules; a raise on a corner of four lands (same height in all four, flags kept,
  only height bytes), revert.
- `tests/dyo_edit.rs`: every record of every `.dyo` of both data sets (v6 193, V15 274) moved and turned in place
  parses back to exactly that with no other byte changed; the `npc_edit` loop on a temporary layer (Juria).
- `tests/tests/editor_layer_spawn.rs` (crate `flyff-e2e`, needs `FLYFF_RESOURCE` too): the edit reaches the game. A
  v6 server with `paths.editor_dir` on a temporary layer spawns the moved respawn; without it, nothing there. Juria
  moved 20 m with `npc_edit` stands there in game; a bot stands 5 m higher on a corner raised with `terrain_edit`.

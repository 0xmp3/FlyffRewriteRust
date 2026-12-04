# flyff-editor: the editor tools (MCP for Claude, web page for the user)

Our rebuild of ATools' five editors (world, model, sfx, GUI, res) on our own Rust code: the map of the job, the
decisions and the execution plan are in `Documents/Flyff/notes/editor-tools.md`. One local program, three faces on one
core:

| Module | What |
| --- | --- |
| `src/layer.rs` | the core's editor layer: where every edit goes (below) |
| `src/world/` | the core's world part (read side): profile data, worlds, collision; `query.rs` (point, area, ray, line, find), `render.rs` (the map PNG) |
| `src/mcp.rs` | the MCP server on stdio, for Claude |
| `src/http.rs` | the page and its API on 127.0.0.1, for the user (today the 2D viewer `src/viewer.html`) |

The front ends only call the core. The MCP tools and the viewer still **read only** (the one thing they write is
the map PNGs, `target/editor/maps/`); the first edit tools come with step 3 (spawns).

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

## MCP tools (world, read only)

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

A buried object (a rock foot under the ground) makes the engine's `GetFullHeight` answer below the terrain; the tools
show the top as the max of the two and keep the engine value under `from_y`.

## The web viewer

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

Tests (the known point skips itself when the v6 data is missing):

```bash
cargo test --profile fasttest -p flyff-editor -- --nocapture
```

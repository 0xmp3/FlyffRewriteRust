# flyff-world-mcp: a read-only world viewer for Claude

Step 1 of the world tools (`Documents/Flyff/notes/world-tools.md`): an MCP server (stdio) that lets Claude look at a
world the way a world editor shows it. It **reads only**; the one thing it writes is the map PNGs
(`target/world-mcp/maps/`).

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

## Tools

Coordinates are world metres: `x` east, `z` north, `y` up. `world` is an id (`1` = Madrigal, the default), a
`WI_` define or a folder name.

| Tool | Answers |
| --- | --- |
| `worlds` | the loadable worlds: ids, folder, size, MPU, continents, region and respawn counts |
| `point` | at `(x, z)` (and `y`): terrain height and attribute, water, every surface straight down (roofs, bridges, rocks, ground) with its object, slope and normal; the continent, regions and respawn areas; static objects within `radius` (model, position, scale, collision box); NPCs and ctrls nearby. With `y`: `full_height` (what a mover at y stands on), `under_height`, `over_height` |
| `area` | a box `[x0, z0, x1, z1]` (at most 2 x 2 km): terrain min / max / mean, objects, NPCs and ctrls, respawns, regions, continents |
| `ray` | the first terrain or static hit from `from` to `to`, with distance, normal, slope and object (doors and other ctrls are dynamic and not included) |
| `line` | a height profile on the ground: terrain, top surface and attribute every `step` metres |
| `find` | NPCs / ctrls, monster respawns, places and object models by name |
| `map` | a top-down PNG (centre, `size` m, `pixels`), shaded by height, with collision boxes, blocked terrain, water, continents, regions, numbered respawns and NPCs, a grid and numbered `marks`; returns the image, a legend and the file path |

## Build, install, register

```bash
cargo build --profile fasttest -p flyff-world-mcp
cp target/fasttest/flyff-world-mcp.exe target/world-mcp/flyff-world-mcp.exe   # Claude Code runs this copy
```

Claude Code holds the copy open while it runs the server, so a rebuild never fails on a locked file; copy again and
restart the session (or `/mcp`) to take a new build. Registered in `Documents/Flyff/.mcp.json` as `flyff-world`.

By hand, without MCP:

```bash
target/fasttest/flyff-world-mcp.exe call point '{"x":6855,"z":3330,"y":110}'
target/fasttest/flyff-world-mcp.exe call map '{"x":6855,"z":3330,"size":120,"marks":[[6855,3330]]}'
```

Tests (the known point skips itself when the v6 data is missing):

```bash
cargo test --profile fasttest -p flyff-world-mcp -- --nocapture
```

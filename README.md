# SketchEvacuation (Rust)

Evacuation modelling for buildings, by AES (Artificial Engineering Solution). One Rust code base builds the
Windows desktop app and the web app (WebAssembly), and opens the same project files as the SketchEvacuation web app.

## Workspace
| Crate | What it holds |
|---|---|
| `crates/core` (`es-core`) | Project model (same JSON as the web app), geometry, occupant loads (area, fixed count, stadium seating), SFPE relations (k table, stair speed, specific flow), high-rise quick setup |
| `crates/engines` (`es-engines`) | Engines: `network` (openings joined through rooms), `hydraulic` (SFPE hand calculation over the network), `agents` (SFPE agents and steering agents, ported line by line from the web app's engine.js, lifts included) |
| `crates/cli` (`sketchevacuation-cli`) | `sketchevacuation-cli project.json [--engine hydraulic\|sfpe\|steering] [--max seconds] [--json]`: run an engine on a saved project |
| `crates/app` (`sketchevacuation`) | egui app: 2D plan with tools (rooms, doors, exits, stairs, obstructions, furniture, walls), 3D view with walls and furniture shapes, widths table, high-rise quick setup, results |

## Engines
- **SFPE agents** and **Steering agents** (`agents.rs`): the web app's two agent engines, same grid, cost fields,
  random sequence (mulberry32), 32-bit storage and JavaScript rounding, so a project gives the same result in both
  apps. `tests/agents.rs` runs the web app's own test cases and requires the same time, average time and longest walk
  to 0.05: sample building 172.7 s (SFPE) / 160.4 s (steering); stairwell 82.2 s, 80.8 s, 92.6 s; hall of 200
  159.7 s; escalator 48.5 s; lift only 97.0 s. The 20-storey office: 927.0 s SFPE (web 927.0 s) and 906 s steering
  (web 906 s). Steering figures are from 0.3.0 (17 Dec 2026: blocking judged by progress, stair entry capped at the SFPE maximum flow). In the app the run steps a little every frame with people drawn live on the plan and in 3D
  (green walking, amber slowed, red queuing, blue not moving off yet), then replays with a time slider.
- **SFPE hydraulic (hand calculation)**: people walk from each room's centre to the nearest exit by the shortest
  route at the reference speed (stair speed from the SFPE k table on flights) and queue at every opening, which passes
  `flow × (width − 2 × boundary layer)` people per second (`flow` 1.32 p/s/m on the level, scaled by the stair k on a
  flight). Not modelled: slowing with density while walking, room density limits, route changes to avoid queues,
  walls inside a room. Checked against the web app's SFPE agent engine: sample building 178.5 s vs 172.7 s; a
  20-storey office with two stairs 936 s vs 927 s.

## Optional features (same project keys as the web app)

Set up on the **Set-up** tab, or in the web app and opened here. `crates/engines/tests/features.rs` (9 projects) and
`features2.rs` (11 projects) hold web-saved projects with the web engine's results; the Rust engine must match them.

- Behaviours: go to an exit, listed exits, a room or a point; wait; wait until a time; stay; leave; switch behaviour;
  change profile; change speed; join a queue; take or give up a place; go back to what a trigger interrupted.
- Assisted evacuation, groups, lognormal pre-movement, alarms by floor with awareness spread, arrivals over time.
- Queues (service points and a line), places (one person each), triggers (who notices, when, how many respond, rank).
- Doors and exits on a timetable (closed, open, one way). Routes are replanned when a door shuts or opens.
- Smoke from an FDS run (devices), FED, slower walking in smoke. Scenarios and repeated runs.
- Plan import: DXF drawings (layers into rooms or obstructions) and IFC models from Revit (storeys, rooms, doors, final
  exits, stairs, walls as a background; room uses guessed from names). `crates/core/tests/ifc.rs` checks the IFC reader
  and the project it builds against the web app's.
- People tool: place people one by one or in a block (how many, spacing, profile) inside a room; they are added to the
  room's own count. `crates/core/tests/people.rs` checks the same clicks give the same people as the web app.
- Exit-width report (Widths tab): the minimum exit width for everyone to be out within a target time, by the SFPE hand
  calculation, before a run (totals) and after one (a row per exit and stair). `crates/engines/tests/exit_need.rs`
  checks it against the web app's report.
- Results: per-door and per-exit counts each second, people in each room each second, queue and trigger use.

## Logo
`assets/`: the SketchEvacuation mark (SE monogram: the S is an exit route ending in an arrow, the E is three floors), app icon (SVG, PNG, Windows .ico) and name lockup. Colours: navy #14304F, exit green #12A05C. The app paints the mark in its top bar, uses the PNG as the window icon, `crates/app/build.rs` embeds the .ico in the Windows .exe, and the web build uses the SVG as its tab icon.

## Build
```
cargo test --release --workspace          # all tests
cargo run --release -p es-app             # desktop app
cargo run --release -p es-cli -- project.json
cd crates/app && trunk serve              # web app (needs: rustup target add wasm32-unknown-unknown; cargo install trunk)
```
GitHub Actions (`.github/workflows/build.yml`) runs the tests, then builds `SketchEvacuation-windows` (exe) and
`SketchEvacuation-web` (static site) as downloadable artifacts. The Windows and web builds are proven only once that run is green.

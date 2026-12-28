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
- Stadium (ported from the web app's `stadium.js` and `sketch.js`; same project keys, so a stadium saved by either
  app opens in the other):
  - **Stadium sketch** view (beside 2D plan and 3D, also Model > Stadium sketch): draw a field and stands with the
    Select, Field, Stand and Gate tools; blocks, aisles, seat rows and exits follow the design rule (FIFA / Green
    Guide, NCC 2022, NFPA 101 / IBC) and each stand's settings; warnings for clearway, rake, aisle flow, overlaps
    and stands with no exits; Build the model / Build and run. The sketch is saved in the project under `sketch`.
  - **Stadium setup** (Model > Stadium setup): seating schedule and the generator (a stadium from a capacity, a
    number of stands and the seats between aisles). File > Load the stadium example.
  - 3D shows the stands raked, seat rows on their steps and people at their height on the rake.
  - A run of a stadium starts with each person at a seat, as the web app does (`crates/engines/src/seated.rs`,
    beside the engine; `agents.rs` is unchanged). This is done only for a plain stadium model; one that also uses
    optional features (behaviours, placed people, alarms, smoke, timetabled doors) starts as any other model and
    the results carry a warning. One small stand: 294.4 s seated (web 294.4 s), 242.1 s not seated.
    The hand calculation leaves seats out (198.2 s for that stand), so for any model where people start seated its
    time carries a caution on the screen, in the command line and in its JSON; so do the exit widths before a run.
  - `crates/core/tests/stadium.rs` (7 tests) opens five stadium projects written by the web app's own code and
    requires the same plan, seats, warnings, rooms, doors, exits, seat rows, people per room, seat positions and
    rake heights, and 96 generator inputs against the web app's answers; `crates/engines/tests/stadium.rs` (3) the
    run times; the app's own tests (2) drive the sketch view with pointer events.
  - Not ported yet: the per-room "Stadium seating" editor (seats, rows, bench, standing terrace with the code
    tables) and "Add a stand" on the Stadium setup page; rooms that carry such seating are still counted.
- 3D figures (a start; `crates/app/src/figures.rs`): in the 3D view people are drawn as simple figures by their
  profile's **3D figure** (adult, youth, child, older adult with a cane, wheelchair user, walking-aid user, patient
  in a bed with a porter and drip stand, patient walking with a drip stand, staff, maintenance worker), facing the
  way they walk, with a stride that follows the distance walked. Figures / Dots switch above the 3D view; people
  too small to read on screen, and any beyond 1,500, stay dots. The kinds, heights and the rule that picks a kind
  from a profile are the web app's (table written by `tools/figure_kinds.js`); the shapes are plain blocks and
  limbs drawn for this app, simpler than the web app's. Visual only: a test runs the sample building with figures
  drawn and requires the same result as the engine alone. Not done: imported .glb/.gltf/.obj models (drawn as an
  adult; the model stays in the project), figures for people placed before a run, shadows, figures on the plan.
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

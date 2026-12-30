# Metrum Rise — Docs Guide

This directory stays intentionally flat for now. Each file should have one clear role.

## Core Roles

| File | Role |
|------|------|
| [`project.md`](project.md) | Current dashboard: shipped status, current focus, recent changes, and links to the owning docs. |
| [`roadmap.md`](roadmap.md) | Active tracked work, stable IDs, validated bugs, and later priorities. |
| `code_audit.md` | Cross-system source audit coverage, confirmed findings, and verification evidence (`AUDIT-01`). |
| [`reference.md`](reference.md) | Stable lookup tables, data formats, memory budgets, and vocabulary. |
| [`simulation.md`](simulation.md) | Simulation engine contract: game clock, scheduler, entity handles, timed events, snapshot rules, sim-frame budget and simulation tiers (`SIM-02`). |
| [`entrance_and_exit.md`](entrance_and_exit.md) | Building entrance/exit and trip-planning spec. |
| [`traffic.md`](traffic.md) | Lane-bound vehicle movement, car following, junction traversal, lane changes, overtaking, traffic debug, and parking: supply, kerbside lanes, parked cars and resident trips. |
| [`vehicles.md`](vehicles.md) | Vehicles as things: the model contract the models repository builds to, body classes and sizes, lamps and glass, vehicle pack assets, and how vehicles are loaded and drawn. Movement and parking stay in `traffic.md`. |
| [`economy.md`](economy.md) | Current economy specification: money and fiscal policy, households, funding census, labor, production, utilities, freight, bankruptcy, and validation recipes. |
| [`happiness.md`](happiness.md) | A household's happiness: the score, the causes with their points and words, and how to add a cause with the questions a new feature's design answers. |
| [`demand.md`](demand.md) | Current growth specification: household admission and removal, private construction, level changes, failed-site clearance, and growth diagnostics. |
| [`zoning.md`](zoning.md) | Zone families, zone profiles and the road no-build flag. Zoned land is [`parcels.md`](parcels.md). |
| [`parcels.md`](parcels.md) | Parcel system contract (planned, `PARCEL-01` to `PARCEL-20`): painted land split into parcels by strips and by the box split, the building rectangle, built parcels, joined plots, exact geometry and determinism, and the inventory of what it replaces in `zoning.md`. Not implemented; `zoning.md` stays the contract of the shipped game. |
| [`building_allocator.md`](building_allocator.md) | Building placement, removal, frontage attachment, and allocator ownership boundaries. |
| [`buildings.md`](buildings.md) | Buildings as things: the model contract the models repository builds to, the facts sidecar (versions 1, 4 and 7), the ground rules between model and game, lot and site layout conventions, and the catalogue of the reference set. The editor and draft workflow stay in `asset_editor.md`; business types and levels in `economy.md` and `demand.md`. |
| [`asset_editor.md`](asset_editor.md) | Asset-editor workflow and content contract. |
| [`roads.md`](roads.md) | Live roadbed contract: profiles, junction layout, road meshes and queries, the road side of terrain, preview/commit/undo, and the `ROAD-68` plan. |
| [`earthworks.md`](earthworks.md) | Shared engineered-ground / cut-fill / local terrain-override contract for roads and terrain pads; building construction lifecycle is owned by `economy.md` / `demand.md`. |
| [`terrain.md`](terrain.md) | Terrain source ingest, chunked terrain runtime, large-world terrain ownership, and the graded terrain surface around roads and sites (`TERRAIN-07`). |
| [`ui.md`](ui.md) | UI paradigm, surface ownership, style conventions, and migration plan. |
| [`release.md`](release.md) | Release builds: the GitHub Actions workflow, versions, packages, exported-game rules and the smoke test (`TOOLS-16`). |
| [`debug.md`](debug.md) | Debug channels, log format, shared log, events, the `MetrumDebug` bridge, the in-game debug console, and `run.sh` debug flags (`DEBUG-01`). |
| [`agent_tools.md`](agent_tools.md) | The command-line tools for agents: which tool for which task, the `metrum-game` and `metrum-asset` references, `tools/game.py`, and how rounds extend them (`TOOLS-52`, `TOOLS-54`). |

## Working Rules

- Do not use positional backlog references like `item 30` or `bug B14` in new docs.
- Use stable IDs from [`roadmap.md`](roadmap.md) for active work.
- Keep detailed subsystem behavior in the owning spec, not in [`project.md`](project.md).
- Put retired plans or superseded ledgers in [`archive/`](archive/) instead of leaving them half-live.
- Do not cite local-only paths: `/tmp`, `rust/target/` artifact folders or personal home directories. Record lasting evidence in the owning doc itself. In commands, `$ARTIFACTS` is a caller-chosen local output directory, `$TEST_BINARY` the bridge's release library test executable printed by `cargo test --release --lib --no-run` (`metrum_rise-…`), `$ECONOMY_TEST_BINARY` and `$SIM_TEST_BINARY` the economy's and the simulation's from the same command (`metrum_rise_economy-…`, `metrum_rise_sim-…`), which between them hold every test whose path does not begin with `nodes::`, also where a record from before the crate split (`CODE-43`, `CODE-44`) writes `$TEST_BINARY` or `$SIM_TEST_BINARY`, `$BENCH_BINARY` the benchmark executable printed by `cargo bench -p metrum_rise_checks --no-run`, and `$HOME` the user's home.

## Archive

- [`archive/project_legacy_2026-04-09.md`](archive/project_legacy_2026-04-09.md) preserves the old monolithic project ledger and numbered backlog for historical reference only. It is not the live planning source anymore.
- [`archive/roads_hardcut_history_2026-05-31.md`](archive/roads_hardcut_history_2026-05-31.md) preserves the old full roadbed hardcut spec for historical reference only. [`roads.md`](roads.md) is the live road contract.
- [`archive/roads_legacy_surface_2026-10-23.md`](archive/roads_legacy_surface_2026-10-23.md) preserves the complete road document for the retired legacy surface compiler, including the `ROAD-01`–`ROAD-67` history, measurements and the `ROAD-67-A` baseline method. The constructive roadbed (`ROAD-68`) in [`roads.md`](roads.md) replaces it.
- [`archive/terrain_legacy_surface_2026-10-25.md`](archive/terrain_legacy_surface_2026-10-25.md) preserves the legacy terrain surface sections of [`terrain.md`](terrain.md) and the constrained-Delaunay parts of [`earthworks.md`](earthworks.md) (visual terrain buffer, refined CDT patches, pads in the patch buffers, the stitched seam contract), retired by the graded terrain surface (`TERRAIN-07`); since `TERRAIN-07-G` (2026-10-28) also the legacy seam contract left in `earthworks.md` and the road side of the exact cut from [`roads.md`](roads.md), "Footprint and terrain".
- [`archive/economy_history_2026-10-10.md`](archive/economy_history_2026-10-10.md) and [`archive/demand_history_2026-10-10.md`](archive/demand_history_2026-10-10.md) preserve the economy and demand documents up to 2026-10-10, including the `ECON-14`/`DEM-02` diagnoses, implementation logs and dated measurements. [`economy.md`](economy.md) and [`demand.md`](demand.md) are the live specifications.
- [`archive/zoning_cells_2026-12-17.md`](archive/zoning_cells_2026-12-17.md) preserves the whole zoning document as it stood before `PARCEL-12` removed the rectangle parcels and the road-generated zoning cells (`ZONE-01` to `ZONE-30`), with its build records. [`zoning.md`](zoning.md) keeps the profiles and the road no-build flag; [`parcels.md`](parcels.md) is the live contract of zoned land.

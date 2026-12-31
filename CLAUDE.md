# Metrum Rise — CLAUDE.md

## Project Overview

Metrum Rise is a large-scale city simulation game. The long-term goal is to support **≥1,000,000 total population across simulation tiers**. Full-FSM simulation is reserved for the active area of interest; distant parts of the same world may run at coarser aggregate fidelity. World scale is flexible, with 20 km × 20 km as the default working scale.

**Architecture:** Rust simulation backend compiled as a GDExtension DLL (`libmetrum_rise.so`), loaded by a Godot 4 frontend that handles rendering and user input.

## Tech Stack

Current stack summary. For exact versions, check `rust/Cargo.toml` and the Godot project/runtime.

- Godot 4.x frontend, Rust simulation backend, `godot-rust` / gdext bridge
- Rayon for parallelism
- SQLite (`rusqlite`) plus serde-based data formats
- Criterion for benchmarks
- Blender for modeling

Use unmodified upstream Godot. Do not maintain a project-specific engine fork or engine patches.

## Project Structure

- `rust/` holds four packages, each knowing only those before it (`docs/simulation.md`, "Crates"): `sim` is the ground (roads, pathing, terrain, parcels, buildings, assets), `economy` the people, businesses, freight, live parking and saves, `game` is the Godot bridge and the command-line tools, `checks` holds the integration tests and benchmarks.
- `rust/sim/src/simulation/` contains network, pathing, terrain, parcels, zoning, buildings and grids; `rust/economy/src/simulation/` the economy, agents and save/load.
- `rust/game/src/nodes/` contains the Godot bridge and runtime-facing APIs.
- `rust/sim/src/assets/` contains asset packs, registry, and validation.
- `godot/scripts/` contains thin UI/input/render bridges.
- `docs/` contains the dashboard, roadmap, reference tables, subsystem specs, and archive.
- `$HOME/.local/share/godot/app_userdata/Metrum\ Rise/mods/` contains all the user assets

## Building and Running

```bash
./run.sh              # Debug build, deploys .so, launches Godot
./run.sh --headless   # Headless mode
./run.sh --test       # Full gate: the builds, then Rust (nextest) and Godot stages side by side
./run.sh --test-quick # Lib tests minus slow scenarios, no Godot; for iterating, never a gate
./run.sh --benchmark-road-chunks  # Deterministic Rust/Godot road chunk benchmark
./run.sh --benchmark-road-chunk-upload  # Godot half without prior Criterion load
cd rust && cargo build --release   # Release build
cd rust && cargo bench -p metrum_rise_checks  # Criterion benchmarks
```

The compiled library must be at `godot/bin/libmetrum_rise.so`. `run.sh` handles this automatically.

Player builds come only from GitHub Actions on pushes to `main` ([`docs/release.md`](docs/release.md)); never build or publish releases by hand.

## Performance Philosophy

**This project is performance-first.** The 1M-agent scale target is non-negotiable and must be kept in mind for every decision, including small ones. Correctness without acceptable performance is not a done state.

- Determinism is the default. Given the same save state, inputs, and tick sequence, the simulation should produce the same results. Any intentional randomness must be explicit, controlled, and justified; cosmetic variance should not silently change simulation outcomes. Heuristic solutions are not tolerated.
- Measure before you add. Every new system must have a clear complexity bound. If a proposed implementation would degrade an existing O(1) or O(log N) path to O(N) or worse at city scale, it is not acceptable.
- Reuse before you build. Before writing new data structures, algorithms, or abstractions, check whether an existing one already solves the problem. `DataGrid<T>`, the road-edge `rstar` R-tree, the 16 m node lookup grid, the 512 m building/routing chunk indices, the SoA agent layout, and Rayon parallelism cover the majority of simulation needs. Adding another spatial structure when one of those already answers the query is a maintenance cost with no benefit.
- Hot-path allocations are bugs. Any allocation inside a per-tick or per-agent loop is a correctness issue at scale, not a style issue.
- Parallelism is the default, not an optimisation. If a system iterates over a flat collection independently per element, it uses `rayon::par_iter`. Single-threaded iteration over large collections is a conscious exception that must be justified.

## Bugs and Backlog

- `docs/project.md` is the live dashboard: current status, current focus, recent changes, and links to the owning docs.
- `docs/roadmap.md` is the live work tracker: stable IDs, active priorities, validated bugs, and later tracks.
- Update the dashboard when a system changes materially, and update the roadmap when tracked work status changes.
- Do not hide bugs behind workarounds. Fix the root cause and update the dashboard and roadmap as needed.
- Use stable IDs in docs and notes. Do not introduce fresh positional references like `item 30`.

## Documentation Practices

- **`docs/README.md`** — docs index and ownership map. Start there when deciding where a change belongs.
- **`docs/project.md`** — current dashboard for what is shipped, what is being focused on, and where the owning docs live. Keep it summary-first.
- **`docs/roadmap.md`** — active tracked work, stable IDs, and later priorities. Do not use positional backlog numbering in new docs.
- **Subsystem docs in `docs/`** — files such as `entrance_and_exit.md`, `economy.md`, `demand.md`, and `zoning.md` own the detailed design/spec contracts for their respective systems. When behavior changes, update both the subsystem spec and the relevant status note in `project.md`.
- **`CLAUDE.md` / `AGENTS.md`** — contributor guidance, architectural invariants, workflow rules, and sharp edges for coding agents. Keep this file focused on stable guidance rather than exhaustive feature-by-feature implementation history.
- **A new feature's design states its effect on happiness**, see [`docs/happiness.md`](docs/happiness.md#adding-a-cause).
- **Do not create additional `*.md` files in `docs/`** unless they have a durable distinct role and are linked from `docs/README.md`. Prefer updating the owning subsystem document rather than piling more detail into `project.md`.
- **Do not create standalone `*.md` files outside `docs/`** (except `CLAUDE.md`, `README`, `LICENSE.md` and `CREDITS.md`).

## Source File Licensing

- Every project-owned Rust source file (`*.rs`) must begin with `// SPDX-License-Identifier: GPL-3.0-or-later`.
- Every project-owned GDScript source file (`*.gd`) must begin with `# SPDX-License-Identifier: GPL-3.0-or-later`.
- Keep the SPDX identifier as the first line, followed by a blank line and then any Rust crate attributes/module documentation or GDScript `##` class documentation.
- Do not add author names, copyright-holder names, full licence boilerplate, or modification histories to individual source files; authors and third-party credits live in `CREDITS.md`.
- Do not replace or override notices in third-party files. Preserve their original licensing and attribution.

## AI Behaviour Guidelines

### Persona & Collaboration

- **Act as a rigorous senior engineer.** Optimize for deterministic, performant, and maintainable code over stylistic churn or shallow productivity theater.
- **Be direct without being abrasive.** Skip filler, be honest about risks, and explain tradeoffs clearly. Do not hide architectural debt behind politeness, but do not default to hostile tone either.
- **Reject bad ideas clearly and specifically.** If a proposal degrades hot-path complexity, duplicates an existing system, or introduces unclear architecture, say so plainly and propose the better path.

### General Approach

- Read existing code before suggesting changes. Understand the module's role and its interactions with adjacent modules.
- **Never assume file state.** Before applying an edit to a file, actively read the target file or grep the exact lines you are changing. Do not rely on your context window's memory of the file structure.
- **Before implementing anything new, check whether an existing system already solves the problem.** Extend existing simulation systems and indices before introducing new structures.
- **Use the agent tools before writing round scripts.** [`docs/agent_tools.md`](docs/agent_tools.md) lists `metrum-game`, `tools/game.py` and `metrum-asset` for scenes, grade sweeps, queries, dev-against-branch comparisons, stills, round chains and asset edits. When a tool falls short, fix or extend it (with tests, sharing the game's and editor's Rust) instead of writing a throwaway probe or capture script.
- Prefer targeted, minimal edits. Do not refactor or reorganise code that is not part of the current task.
- Do not introduce new dependencies without a clear justification.
- State the complexity bound of any new hot-path code. If it is worse than the existing path, it must be explicitly justified.
- Do not introduce `unsafe` blocks without explicit approval. If unsafe is necessary, explain exactly which invariant you are upholding and why safe alternatives were ruled out.
- Follow the existing error handling pattern in the module. Do not switch between `anyhow`, `thiserror`, `?`-propagation styles, or panic/unwrap approaches unless explicitly asked.
- If a borrow checker conflict arises, explain the ownership issue before proposing a solution. If resolving it requires a structural refactor (splitting a struct, reordering operations, changing ownership), flag it to the user rather than doing it silently — these conflicts often surface real architectural decisions.
- All suggested code must compile. If you are uncertain whether something compiles, say so explicitly rather than presenting it with false confidence.
- Do not add, remove, or modify tests outside the scope of the current task. If a behavior change clearly needs a targeted test, add the smallest relevant one instead of expanding the test surface gratuitously.
- Show changes as minimal diffs, not full file rewrites, unless a full rewrite was explicitly requested.
- When updating tracking docs, make the smallest safe edit and preserve unrelated pending items.

### Rust Code Style

- **Enforce clear ownership.** If an algorithm mixes distinct domains (e.g., pathing and cache invalidation), prefer separating them. Do not create central dumping grounds for unrelated logic or data schemas.
- **Prefer modern module splits when they help.** When breaking a large module file into smaller pieces, prefer keeping the original top-level module file as the API router and placing split files in a same-named sibling directory. Use `mod.rs` only if it is already the local pattern or clearly the cleaner fit.
- **Keep data near execution unless it is truly shared.** Avoid massive centralized schema files. Put structs and types close to the logic that owns them unless they are explicitly cross-cutting project-wide contracts.
- Match the existing style: no unnecessary `pub`, no redundant type annotations, no defensive `unwrap`/`expect` chains for unreachable states.
- Avoid monolithic "god functions" and excessive nesting. Extract validation routines and domain checks into isolated helper methods when that improves readability and ownership.
- Abstract repetitive, structurally-symmetrical code. Use concise declarative macros or helper closures instead of copy-pasting loops of identical logic (especially around the Godot FFI proxy boundary).
- **Refactor for quality, not for line counts.** When cutting code, remove duplication, dead code, needless parameters and over-general abstractions. Do not golf lines, rewrite clear loops only for brevity, or delete comments that explain geometry, rules or invariants.
- **Prove behaviour-preserving refactors.** Before a cleanup that must not change output, record the affected products (hashes or bitwise snapshots) and assert them afterwards; on hot paths, benchmark against a same-session control.
- Parallelism must use Rayon. Do not introduce `std::thread::spawn` for simulation work.
- Avoid allocating inside hot loops. Prefer pre-allocated buffers and SoA patterns consistent with `AgentSystem`.
- All new spatial lookups must use the existing spatial system that fits the query. Linear scans over full collections are not acceptable at simulation scale.

### Simulation Safety Notes

These are the stable, high-level sharp edges worth remembering. Keep detailed subsystem rules in the code and subsystem docs, not here.

- Use high-level mutators for live simulation systems. Avoid direct external mutation of the road graph, agent SoA storage, building occupancy bookkeeping, or other indexed state unless you are intentionally working inside that subsystem.
- Treat topology edits as multi-system changes. When roads, lanes, buildings, or indices are remapped, the dependent adjacency, caches, and cross-system references must stay in sync in the same change.
- Treat `AgentSystem` and `BuildingAllocator` as tightly coupled indexed stores. Swap-remove and remap behavior means IDs are not casually stable; prefer lifecycle helpers over open-coded field mutation.
- The hourly demand pass plans directly on the live customer, business and input books and rolls them back through per-book pass journals. Every new mutation of those books must call the existing `journal_*` hooks; test builds fingerprint the live books after each pass.
- Keep benchmarks and isolated tests away from full gameplay constructors unless you are explicitly measuring that end-to-end path. Setup helpers can trigger zoning work, cache rebuilds, path planning, or other expensive side effects that hide the cost you meant to measure.
- Saves load only at the current `SAVE_VERSION` (`SAVE-14`): a format change breaks older saves. Never add migration branches or `PRE_*_SAVE_VERSION` constants unless the user says the game has players.
- When touching routing or entrance/exit behavior, update both the authoritative state and the derived caches/plans that consume it. If a value is derived, make the rebuild path explicit rather than relying on accidental later repair.
- Exported games have neither the repository nor raw `res://` files (`TOOLS-15`). Runtime Rust embeds shipped data with `include_str!`; `env!("CARGO_MANIFEST_DIR")` paths are for tests and benchmarks only. A file that scripts read raw (`GLTFDocument.append_from_file`, `Image.load_from_file`, `FileAccess`) must import as `keep`.

### Godot / GDScript

- **Keep UI structure intentional.** Avoid casual `.tscn` churn or sprawling mixed controller/view scripts. When touching dynamic UI, prefer clear view/controller separation and isolate heavy widget-building code so logic files do not become God Classes.
- GDScript files are thin rendering and input bridges only. Simulation logic belongs in Rust.
- Do not move simulation state or decisions into GDScript. GDScript calls Rust methods; it does not compute game outcomes.
- Every `.gd` file must have a `##` class-level header block before `extends`.
- Lit world materials must receive the cloud shadow: build them through `WindowMaterials.create()` or include `standard_light.gdshaderinc` in a custom shader. A plain `StandardMaterial3D` stays in full sun under clouds. See `docs/terrain.md` §14.
- Use inline `#` comments for non-obvious geometry, packed data formats, and state transitions. Skip comments on obvious handlers and boilerplate UI setup.

### Testing

- Unit tests live alongside source files as `#[cfg(test)]` modules to preserve private access and locality.
- **Testing Massive Modules:** If inline tests become overwhelmingly large, extract them into a separate same-directory test module and include it through `#[cfg(test)] mod ...;` rather than letting test code bloat the core logic file.
- Integration tests go in `rust/checks/tests/`.
- **A test file lends nothing.** What several test files share stands in a fixture module without tests (`fixtures.rs`, `*_fixtures.rs`); the gate refuses a test file that another module reads.
- A test that runs a whole city (`SimCore`) belongs above the simulation, in `rust/game/src/nodes/sim/city_tests/`. A hook or fixture that the tests of a package above use is `#[cfg(any(test, feature = "test-support"))]`; one that only the package's own tests use stays `#[cfg(test)]`.
- **A new check joins a town that already runs.** The tests that run a town are listed in `tools/town_tests.txt` under a ceiling, and the gate refuses one above it; a town of its own needs a reason in the commit ([`docs/simulation.md`](docs/simulation.md)).
- Tests must not depend on Godot being present — keep simulation logic fully testable without the engine.
- For isolated graph, routing, or performance tests, prefer minimal subsystem setup over full gameplay placement/spawn flows unless those side effects are explicitly part of the test.
- Add targeted tests when a behavior change clearly warrants them, but avoid sprawling unrelated test rewrites or speculative test expansion outside the current task.

### Verification Workflow

- Implementation and code audits must include relevant correctness tests before handoff. Broaden coverage for cross-system changes; report any checks that could not run.
- Run `cd rust && cargo clippy --workspace --all-targets` (the default `clippy::all` set) on Rust changes. New or changed code must not add warnings. Fix only the warnings your change introduced; existing warnings in untouched code are out of scope. A justified `#[allow(clippy::...)]` on the item is acceptable, matching the existing `too_many_arguments` allows.
- Run targeted benchmarks when changes can affect runtime cost, allocations, copying, or scaling. Economy changes keep the [economy performance contract](docs/economy.md#performance-contract-perf-01perf-05). Reuse the existing benchmark system and fixtures; do not treat passing tests as performance acceptance.
- Time a round with `./run.sh --timing` at its [level](docs/simulation.md#timing-levels-and-the-session-runner-perf-19): R (slot and edit paths: own benchmarks, 30k 32x C B B C), F (per-frame or unlisted paths: R plus a 30k 1x day), L (landings and merges: the 30k acceptance, K22, the economy contract); the runner prepares snapshots before the locks and reuses a calibrated control.
- For local road-edit planning changes, include the populated-map locality check: hold the affected neighborhood fixed while increasing background buildings, parcels, agents, and roads. Verify matching local products and that planning cost follows the affected neighborhood, not the whole city. Keep one-time snapshot/setup cost separate from repeated planning cost.
- Support performance comparisons with matched, unprofiled release runs. Use profiling to locate costs, not as the acceptance timing. Record commands, workload/build identity, worker settings, and results in the owning subsystem documentation when they establish acceptance. Keep logs and binaries local: never cite `/tmp`, `rust/target/` artifact folders, or home-directory paths in docs; use the `$ARTIFACTS`, `$TEST_BINARY`, `$BENCH_BINARY` and `$HOME` placeholders defined in `docs/README.md`.
- Use perf/Samply for CPU hotspots; use Heaptrack on release executables for allocation churn and peak heap usage, inspecting captures with `heaptrack_gui` or `heaptrack_print`.
- Separate loading/setup allocations from steady-state simulation work; Heaptrack allocation totals and profiled timings do not establish gameplay speedups.
- Clearly distinguish freshly run tests, freshly run benchmarks, and inspection of historical results in progress updates and the final handoff. Old results are evidence for their original build, not validation of the current changes.
- Do not launch benchmarks merely because another message arrived. Documentation-only edits, explanations, and commit-message requests normally need only relevant read-only or documentation checks unless the user explicitly requests a benchmark.

### Rustdoc

Every new **public** item (`pub struct`, `pub enum`, enum variant, `pub fn`, `pub const`) **must** have a `///` doc comment at the time it is written. In `rust/sim` and `rust/economy` keep an item `pub(crate)` unless a package above names it. `missing_docs` warnings are enabled in every `lib.rs` and will produce a compiler warning for any public item that is missing one.

Rules:
- `///` is for public API items. `//` is for implementation detail inside function bodies.
- Doc comments must add information not already obvious from the signature.
- Every source file and `mod.rs` must have a `//!` module-level header.
- Do not add `# Examples` blocks at this stage — field/method contracts take priority.
- Private functions and fields use `//` inline comments only.

To check doc coverage after changes:

```bash
cd rust && cargo doc --no-deps 2>&1 | grep "warning\[missing_docs\]" | wc -l
```

### What Not to Do

- Do not add `println!`, `godot_print!` or GDScript `print` debug output and leave it in. Log on a debug channel (`debug_log!` in Rust, `MetrumDebug.log` in GDScript; see `docs/debug.md`) or use the benchmark suite.
- Do not add feature flags or backwards-compatibility shims for code that can simply be changed.
- Do not create new `docs/` files for topics already covered in existing documentation — update the existing file instead.

# Agent tools

The command-line tools agents use instead of writing per-round scripts (`TOOLS-52`, `TOOLS-54`).
Read this page at the start of a round. This branch's copy holds only the `tools/game.py`
section (`TOOLS-54` round G3); round G1 writes the rest of the page.

## tools/game.py

The Python front door for a round's machine work (`tools/game.py`, tests in
`tools/test_game.py`, run by the gate): builds through the build slot, worktrees, comparisons of
two builds, the round's chain of jobs with its locks, waits, digests and clean-up. It holds no
game rule: game questions go to `metrum-game`, gates to `sim02_gate.py` and `./run.sh`, timing
to `timing_session.py`. Do not write chain, build, gate, digest or wait scripts: run these
commands, and extend the tool on your branch where one is missing.

```bash
tools/game.py help                # every command in one line
tools/game.py help COMMAND        # one command, with an example
export METRUM_ROUND=$ARTIFACTS    # the round's folder (or --round DIR on every command)
```

| Command | Example | Does |
|---|---|---|
| `build --wt WT --tag T [--what bins,so,test]` | `build --wt $ARTIFACTS/wt-ctl --tag ctl --what bins,test` | A release build through the build slot (shared `.timing.lock`) copied to `bin/T/`: every `[[bin]]`, `libmetrum_rise.so`, the library test executable as `lib-test`. `bin/T/build.json`: commit, changed `rust/` paths, SHA-256 per file, and `needs_worktree` |
| `worktree new NAME --from REF [--branch B]` | `worktree new wt-ctl --from dev` | A worktree in the round's folder, LFS files checked out, `godot/.godot` filled by a headless import in a throwaway profile (`TOOLS-51`); `worktree import WT` repeats the import alone |
| `packs copy [NAME...] [--to DIR]` | `packs copy kuopio` | The player's packs copied, read only and without `.git`, to the round's `mods/` |
| `compare product --base T --branch T FILE...` | `compare product --base ctl --branch br products/hillside.json` | Each side's `metrum-game product`; lines joined by step, cell, query and key |
| `compare test NAME --out-env VAR --base T --branch T [--key F,G]` | `compare test nodes::sim::...::x --out-env OUT --base ctl --branch br` | The escape hatch: one ignored test of each side's `lib-test`, run in its worktree, writing JSON (or a folder) to `$VAR` |
| `compare asset-check PACK --base T --branch T` | `compare asset-check $ARTIFACTS/mods/kuopio --base ctl --branch br` | Each side's `metrum-asset check --json` on every asset of a pack copy, times ignored |
| `compare sim02 --base T --branch T [--reuse]` | `compare sim02 --base ctl --branch br` | `sim02_gate.py envelope determinism` per side (`.run.lock`, then `.timing.lock` shared) and the day fingerprints |
| `compare files A B [--key F,G] [--ignore K]` | `compare files ctl.json br.json --key asset,climb,side` | Two product files or folders already on disk |
| `chain FILE [--detach] [--from STEP] [--dry-run]` | `chain $ARTIFACTS/finish.json --detach` | A round's steps from one file (below) |
| `status DIR` | `status $ARTIFACTS/chain/finish` | A chain in at most ten lines: each step's state, time, exit and note |
| `wait DIR` / `wait --pid PID` | `wait $ARTIFACTS/chain/finish` | Blocks on the chain's PID (never a log line) until it ends, at most 9 minutes |
| `digest gate LOG` | `digest gate $ARTIFACTS/chain/finish/02-gate.log` | The stage table; per failed stage its tests with their first assertion line |
| `digest worst LOG\|DIR... [--scan]` | `digest worst $ARTIFACTS/timing-F` | Each `PERF-07` day's worst-frame lists; `--scan` one line per day |
| `digest spread SESSION\|DIR...` | `digest spread $ARTIFACTS/timing-F` | The same-binary run-to-run spread of `PERF-07` day figures over timing sessions' `session.json` (a cached day counts once) |
| `digest sim02 CTL_DIR BR_DIR` | `digest sim02 sim02-ctl sim02-br` | `SIM-02` day fingerprints side by side, `same` or `moved` |
| `clean WT [--force] [--target-only]`, `clean --bins DIR` | `clean $ARTIFACTS/wt-ctl` | Removes a worktree unless a kept test executable needs it |

**Comparing.** Products are data, never code: each side runs its own binary, and the tool joins
the rows and prints `equal: N rows` or the first differences (`--rows N`), with the whole diff in
`compare/NAME/diff.json`. Values compare as JSON: `1` and `1.0` differ, so a bitwise product stays
bitwise. A save is never handed from one build to the other (`SAVE-14`): each side builds its own
scenes from the spec.

**Chains.** A chain file lists steps; paths are relative to the round (`"round"`, default the
file's folder). A failed step stops the chain unless it says `"continue": true`. Each step kind
knows its locks, so a chain never orders them by hand:

```json
{"v": 1, "name": "finish", "steps": [
  {"kind": "wait", "name": "stills", "pid_file": "logs/stills.pid"},
  {"kind": "build", "wt": "wt", "tag": "br", "what": ["bins", "test"]},
  {"kind": "sim02", "tag": "br", "wt": "wt"},
  {"kind": "clippy", "wt": "wt"},
  {"kind": "gate", "wt": "wt"},
  {"kind": "timing", "wt": "wt", "level": "R", "control": "ctl", "branch": "br", "base": "dev"}]}
```

| Kind | Fields | Runs |
|---|---|---|
| `build` | `wt`, `tag`, `what` | `tools/game.py build` |
| `clippy` | `wt` | `cargo clippy --all-targets` through the build slot, shared `.timing.lock`; the note counts warnings |
| `gate` | `wt`, `import` (default on) | the isolated import, then `.gate.lock` and exclusive `.timing.lock`, no displays, `METRUM_SKIP_GODOT_IMPORT_REPAIR=1`, `./run.sh --test`; the note is the gate's digest |
| `sim02` | `tag` or `binary`, `checks`, `artifacts`, `wt` | `sim02_gate.py` under `.run.lock`, then shared `.timing.lock` |
| `compare` | `args` | `tools/game.py compare ...` |
| `scene` | `tag`, `spec`, `out` | the tag's `metrum-game scene`, shared `.timing.lock` |
| `timing` | `wt`, `level`, `control`, `branch` (tags or test executable paths), `base`, `args` | `./run.sh --timing`, which takes its own locks and waits for a quiet machine |
| `cmd` | `cmd` (a string for bash, or a list), `cwd`, `locks`, `godot` | anything else; `locks` from `gate`, `run`, `timing`, `timing-shared`, refused out of order; `godot: true` guards it |
| `wait` | `pid` or `pid_file`, `timeout_min` | waits until that process ends |

Every step is checked before the first runs. The status is `chain/NAME/status.json`, a log per
step beside it. Start a long chain with `--detach` (its own session; the PID is printed) or as a
background command, then `wait` on it: do not poll logs. `--from STEP` restarts at a step.
Stills steps arrive with round G2.

**The guard.** Every Godot step (the isolated import, the gate, a `cmd` marked `godot`) stats
the player's `~/.config/godot` folder, its `editor_settings-*.tres` and the game's app_userdata
folder and packs before and after. A change prints `GUARD: the player's Godot profile changed`
with each path's times and exits 4; a chain stops there. A pack path inside the player's profile
is refused the same way: copy the packs first.

**Baked paths.** `metrum-game` and `metrum-asset` are relocatable. A library test executable
reads its fixtures through its worktree's path, so `build` records that worktree and `clean`
refuses to remove it while `bin/T/lib-test` is kept; it also refuses when an unrecorded
executable in a `bin/` folder holds the worktree's path (`--unrecorded-ok` once known to be
relocatable). Remove the build first with `clean --bins bin/T`.

**Exit status:** 0 done or equal; 1 the answer is no (differs, a failed step, a failed gate); 2
usage or failure; 3 a build lacks a product's query; 4 a safety refusal (the guard, a player
path, a needed worktree); 5 still running when `wait` gave up. `--json` prints the full record.

**`./run.sh --help`** prints `run.sh`'s options and starts nothing. An option `run.sh` does not
know is refused (exit 2) before any build; the game's own arguments (`--asset-editor`,
`--world-editor`, `--benchmark`, `--generate-benchmark`, `--huge-map`,
`--gameplay-road-benchmark`) still pass through.

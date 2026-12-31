#!/bin/bash
# Metrum Rise Run Script
#
#   --help, -h           Print this text; builds and launches nothing. An option this script does
#                        not know is refused before any build (exit 2). Game arguments it passes
#                        on: --asset-editor, --world-editor, --benchmark, --generate-benchmark,
#                        --huge-map, --gameplay-road-benchmark.
#
# Verification:
#   --perf-contract [--diff BASE | --phase PHASE | --agents | --prepare]
#                        Run short saved-city/agent release performance contracts
#   --timing --level R|F|L --control BIN --branch BIN --base REV --artifacts DIR
#                        A round's timing session (tools/timing_session.py; docs/simulation.md,
#                        timing levels): prepares snapshots, then times the level's rows
#   --test               The full gate. Serial: Python unit tests, the crate licence check,
#                        `cargo check` of the benchmarks, the
#                        two test builds: the unit tests, then rust/checks, whose library, without
#                        the unit tests' hooks, is the one Godot loads (test profile:
#                        opt-level 1, debug assertions); with
#                        --release it builds and loads the release library. A later plain
#                        ./run.sh rebuilds the dev library once. Then six stages side by
#                        side: the Rust unit tests (at nice 10) and the integration tests under
#                        cargo-nextest with RAYON_NUM_THREADS=2 (settings and the longest-first
#                        order in rust/.config/nextest.toml) and four chains of Godot regressions
#                        (godot-vehicle, godot-terrain, godot-bridge, godot-rendered), each in its
#                        own throwaway profile; a Godot test that hits a SCRIPT ERROR or runs
#                        past 300 s is stopped and fails its chain by name (docs/debug.md, Godot
#                        Test Guard). Each stage logs to logs/test/<time>/<stage>.log;
#                        a summary gives every stage's result and wall time, and a failed
#                        stage's log tail. Exits non-zero if any stage failed. Needs cargo-nextest.
#   --test-quick         Library tests without the slow scenarios (nextest profile `quick`); no
#                        integration tests, Godot, dev library build or bench check. An
#                        iteration aid, never a gate: run --test before landing.
#   --benchmark-road-chunks
#                        Run deterministic Rust generation and Godot upload benchmarks
#   --benchmark-road-chunk-upload
#                        Run only the deterministic Godot upload benchmark
#   --benchmark-stream   Release build, then the rendered camera-move benchmark (PERF-23,
#                        tools/stream_benchmark.py): gamescope headless at 1000 Hz, isolated
#                        profile, timing CPUs and locks. METRUM_STREAM_SAVE loads a save (else
#                        Kuopio), METRUM_STREAM_LABEL / METRUM_STREAM_OUT name the output,
#                        METRUM_STREAM_DETAIL=1 records the perf channel (shares, not times)
#   --benchmark-gameplay-roads / --benchmark-gameplay-roads-headless
#                        Measure the gameplay workload without profiler overhead
#   --profile-gameplay-roads
#                        Profile the windowed controlled road workload with Samply
#   --profile-gameplay-roads-headless
#                        Profile the same workload with Godot's CPU-only headless renderer
#   --gpu-profile        Add Godot GPU stage diagnostics to a windowed gameplay road workload
#   --replay-road-terrain / --replay-road-terrain-headless
#                        Replay pinned Kuopio terrain cases and audit road profiles (diagnostic)
#
# Debug modes:
#   These set the startup state of the debug channels and visual modes. In game, the key
#   left of "1" (§ on Nordic layouts) opens the debug console: switch channels and visual
#   modes (terrain-visual, visuals, pedestrian VAT, terrain-lod1,
#   terrain-full) at runtime, read, filter, copy, or dump the log to user://debug/.
#   The options below only pick the starting value of a visual mode. See docs/debug.md.
#   --debug              General debug channels (stdout); terrain, buildings, perf,
#                        traffic, sim and lighting are opt-in
#   --debug <category>   Only the named channels (stdout), comma-separated
#                        Channels: road, economy, economy_phases, economy_workplace, spawn, save,
#                        world-editor, asset-editor, isect, init, terrain, buildings, perf
#   --debug road         Road placement timings, committed-road geometry dumps,
#                        terrain/water patch diagnostics (METRUM_DEBUG_SURFACE=1 adds overlay)
#   --debug terrain      Terrain + water patch residency/perf summaries (stdout)
#                        Shows resident patch counts, desired bounds, cull distance, patch
#                        create/remove/upload churn, and average renderer timings while flying.
#   --debug terrain-verbose
#                        Same as terrain plus residency-change logs whenever the patch window moves.
#   --debug terrain-full
#                        Same as terrain plus forced full-world terrain/water residency to compare
#                        steady-state full-map cost against camera-driven patch churn.
#   --debug terrain-lod1
#                        Terrain + water diagnostics with all resident patch meshes forced to LOD1.
#   --debug terrain-full-lod1
#                        Forced full-world terrain/water residency and all patch meshes forced to LOD1.
#   --debug terrain-visual <mode>
#                        Terrain/water material diagnostics. Modes:
#                        patch, lod, height, relief, shore, water-depth, water-lod, water-patch,
#                        water-material, lighting
#   --debug perf         Frame CPU diagnostics by renderer. Emits [DEBUG:perf]
#                        summaries every 0.5 s.
#   --debug buildings    Building diagnostics on the buildings channel (log only).
#   --debug site-grading
#                        Best combo for building/road yard seams: road geometry dump and
#                        the buildings channel.
#   --debug traffic      Traffic/routing + road-network connectivity ([DEBUG:traffic], stdout)
#   --debug-traffic      Alias for --debug traffic
#                        Shows per-road-placement split details, CCH rebuild connectivity
#                        reports, agent routing decisions, and visual traffic overlay labels.
#   --pedestrian-vat-debug <mode>
#   --pedestrian-vat-debug=<mode>
#                        Pedestrian VAT material debug. Modes:
#                        rest = no VAT animation, uv = vertex IDs,
#                        offsets = VAT offset magnitude overlay.
#   --debug-world-editor Alias for --debug world-editor
#                        Shows world-editor create/open/save/tool activity (stdout)
#   --debug-sim          Hourly simulation summaries (stdout)
#   --debug visuals      Terrain grass visual debug; defaults to material composite.
#   --debug visual       Alias for --debug visuals.
#   --debug visuals <mode>
#                        Terrain grass visual debug mode. Modes:
#                        raw, macro, mid, micro, fades, material, height, mask,
#                        luminance, footprint
#   --visuals [mode]     Alias for --debug visuals [mode]
#
# Display driver (Linux):
#   --display-driver <x11|wayland>
#                        The game's display driver (`RENDER-62`). Default: the project's, x11 (on a
#                        Wayland session through Xwayland). wayland is opt-in until Godot's driver
#                        quits cleanly (godot#123059: about one quit in ten hangs after the window
#                        closes). --benchmark-stream passes it to its row; every other tool and test
#                        launch names x11.
#
# Release crash diagnostics:
#   --release defaults METRUM_CRASH_DIAGNOSTICS=1 and writes panic/hang dumps to logs/
#   Interactive --release launches also default METRUM_HANG_ABORT=1 so a hang leaves a core
#   Tests, headless runs, benchmarks/profilers and packaged launches remain dump-only
#   METRUM_CRASH_DIAGNOSTICS=0 ./run.sh --release disables the background recorder
#   METRUM_HANG_WATCHDOG_MS=0 disables the hang watchdog only
#   METRUM_HANG_ABORT=0 keeps any release launch dump-only
#
# Godot import cache:
#   Missing/stale imported resources are repaired once per asset-source state.
#   METRUM_SKIP_GODOT_IMPORT_REPAIR=1 skips the repair pass.
#   METRUM_VEGETATION_PACK names the vegetation pack folder the game and the tests draw (VEG-54);
#   unset, a built ../metrum_vegetation/packs/vegetation-high is used when there is one, then
#   $XDG_DATA_HOME/metrum_rise/vegetation-high ($HOME/.local/share/... when XDG_DATA_HOME is
#   unset). With neither, the game draws its installed pack and --test stops before it builds.
#   METRUM_FORCE_GODOT_IMPORT_REPAIR=1 retries even after a previous attempt.
#
# Git LFS assets:
#   A clone made without Git LFS holds pointer stubs. Every run fetches them (git lfs pull),
#   restores the .import metadata Godot invalidated on them, and replaces stubs that a first
#   launch seeded into the player's mods with the bundled originals.

PROJECT_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# Performance contracts are engine-independent and must not build/deploy the GDExtension.
if [ "${1:-}" = "--perf-contract" ]; then
    shift
    exec python3 "$PROJECT_ROOT/tools/perf_contract.py" "$@"
fi
if [ "${1:-}" = "--timing" ]; then
    shift
    exec python3 "$PROJECT_ROOT/tools/timing_session.py" "$@"
fi
# Help builds nothing (`TOOLS-54`): before it, `--help` fell through to a debug build and a game
# launch, as every unknown option still would without the refusal in the argument loop below.
for arg in "$@"; do
    if [ "$arg" = "--help" ] || [ "$arg" = "-h" ]; then
        sed -n '2,/^[^#]/{/^#/s/^# \{0,1\}//p;}' "${BASH_SOURCE[0]}"
        exit 0
    fi
done
GODOT_DIR="$PROJECT_ROOT/godot"
# The vegetation art is a pack built in its own repository (VEG-54, docs/terrain.md): a checkout of
# it beside this one, or a copy of the pack in the user's data folder, which every worktree finds.
VEGETATION_PACK_HOME="${XDG_DATA_HOME:-$HOME/.local/share}/metrum_rise/vegetation-high"
if [ -z "${METRUM_VEGETATION_PACK:-}" ]; then
    for pack in "$PROJECT_ROOT/../metrum_vegetation/packs/vegetation-high" "$VEGETATION_PACK_HOME"; do
        if [ -f "$pack/vegetation.toml" ]; then
            export METRUM_VEGETATION_PACK
            METRUM_VEGETATION_PACK="$(cd "$pack" && pwd)"
            break
        fi
    done
fi
case "$(uname -s)" in
    Linux)
        METRUM_PLATFORM="linux"
        METRUM_LIBRARY_SUFFIX="so"
        ;;
    Darwin)
        METRUM_PLATFORM="darwin"
        METRUM_LIBRARY_SUFFIX="dylib"
        ;;
    *)
        echo "Error: unsupported platform '$(uname -s)'; Metrum Rise supports Linux and macOS." >&2
        exit 2
        ;;
esac
RELEASE=0
TEST=0
TEST_QUICK=0
ROAD_CHUNK_BENCHMARK=0
ROAD_CHUNK_UPLOAD_BENCHMARK=0
STREAM_BENCHMARK=0
DISPLAY_DRIVER=""
ROAD_REPLAY_DUMP=""
GAMEPLAY_ROAD_PROFILE_MODE=""
GAMEPLAY_ROAD_USE_PROFILER=0
GAMEPLAY_ROAD_GPU_PROFILE=0
DEBUG=0
DEBUG_TRAFFIC=0
DEBUG_SIM=0
DEBUG_BUILDINGS=0
VISUAL_DEBUG=0
VISUAL_DEBUG_MODE="material"
TERRAIN_VISUAL_DEBUG=0
TERRAIN_VISUAL_DEBUG_MODE="patch"
PEDESTRIAN_VAT_DEBUG_MODE=""
DEBUG_CATEGORY=""
GODOT_ENGINE_ARGS=()
GODOT_ARGS=()
export RUST_BACKTRACE=1
# Panics keep their backtraces; library captures stay off. With them on, gdext's
# borrow tracker in the test-profile library captures a stack trace on every
# bind, several times the cost of the call it guards (TOOLS-45).
export RUST_LIB_BACKTRACE=0

require_command() {
    local command_name="$1"
    if ! command -v "$command_name" >/dev/null 2>&1; then
        echo "Error: required command '$command_name' is not on PATH." >&2
        return 1
    fi
}

hash_stdin() {
    local hash_output
    local digest
    if [ "$METRUM_PLATFORM" = "linux" ]; then
        if ! require_command sha256sum; then
            return 1
        fi
        if ! hash_output="$(sha256sum)"; then
            echo "Error: sha256sum failed." >&2
            return 1
        fi
    else
        if ! require_command shasum; then
            return 1
        fi
        if ! hash_output="$(shasum -a 256)"; then
            echo "Error: shasum -a 256 failed." >&2
            return 1
        fi
    fi
    digest="${hash_output%%[[:space:]]*}"
    case "$digest" in
        ""|*[!0-9a-f]*)
            echo "Error: SHA-256 command produced an invalid digest." >&2
            return 1
            ;;
    esac
    if [ "${#digest}" -ne 64 ]; then
        echo "Error: SHA-256 command produced an invalid digest." >&2
        return 1
    fi
    printf '%s\n' "$digest"
}

# One `relative/path<TAB>mtime:size` record per import source, from one stat per batch of
# sources rather than a fork per asset (TOOLS-25). Paths print raw; asset names need no quoting.
godot_import_signature_records() {
    local roots=()
    local root
    # tests/fixtures: fixtures a rendered test loads as imported resources (the garden plants).
    for root in assets bootstrap tests/fixtures; do
        if [ -d "$GODOT_DIR/$root" ]; then
            roots+=("$root")
        fi
    done
    if [ ${#roots[@]} -eq 0 ]; then
        return 0
    fi
    # GNU stat answers --version; BSD and macOS stat reject it. Testing the tool rather than the
    # platform also covers GNU coreutils first on PATH on macOS.
    local format
    if stat --version >/dev/null 2>&1; then
        format=(-c "%n"$'\t'"%Y:%s")
    else
        format=(-f "%N"$'\t'"%m:%z")
    fi
    if ! (
        cd "$GODOT_DIR" && find "${roots[@]}" -type f \
            \( -iname '*.png' -o -iname '*.jpg' -o -iname '*.jpeg' \
            -o -iname '*.exr' -o -iname '*.hdr' -o -iname '*.svg' \
            -o -iname '*.glb' -o -iname '*.gltf' \) \
            -exec stat "${format[@]}" {} +
    ); then
        echo "Error: could not read the modification state of the Godot import sources." >&2
        return 1
    fi
}

deploy_native_library() {
    local source_library="$1"
    local destination_library="$2"
    local temporary_library
    if [ ! -f "$source_library" ]; then
        echo "Error: Rust build succeeded but did not produce $source_library." >&2
        return 1
    fi
    if ! mkdir -p "$(dirname "$destination_library")"; then
        echo "Error: could not create $(dirname "$destination_library")." >&2
        return 1
    fi
    temporary_library="$(mktemp "${destination_library}.tmp.XXXXXX")" || {
        echo "Error: could not create a temporary GDExtension library." >&2
        return 1
    }
    if ! cp "$source_library" "$temporary_library"; then
        rm -f "$temporary_library"
        echo "Error: could not copy the GDExtension library." >&2
        return 1
    fi
    # Rename within godot/bin so a running Godot process retains its old inode.
    if ! mv -f "$temporary_library" "$destination_library"; then
        rm -f "$temporary_library"
        echo "Error: could not deploy the GDExtension library." >&2
        return 1
    fi
}

run_with_test_timeout() {
    if command -v timeout >/dev/null 2>&1; then
        timeout --kill-after=2s 15s "$@"
        return $?
    fi
    if command -v gtimeout >/dev/null 2>&1; then
        gtimeout --kill-after=2s 15s "$@"
        return $?
    fi
    if ! require_command python3; then
        echo "Error: simulation_speed_input_test needs GNU timeout, gtimeout, or Python 3 for its timeout guard." >&2
        return 127
    fi
    python3 - "$@" <<'PY'
import os
import signal
import subprocess
import sys

command = sys.argv[1:]
try:
    child = subprocess.Popen(command, start_new_session=True)
except OSError as error:
    print("Error: could not start timeout-guarded command: {}".format(error), file=sys.stderr)
    sys.exit(127)

interrupted = []

def forward_signal(signum, _frame):
    if not interrupted:
        interrupted.append(signum)
        try:
            os.killpg(child.pid, signum)
        except ProcessLookupError:
            pass

signal.signal(signal.SIGINT, forward_signal)
signal.signal(signal.SIGTERM, forward_signal)

try:
    status = child.wait(timeout=15)
except subprocess.TimeoutExpired:
    try:
        os.killpg(child.pid, signal.SIGTERM)
    except ProcessLookupError:
        pass
    try:
        child.wait(timeout=2)
    except subprocess.TimeoutExpired:
        try:
            os.killpg(child.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        child.wait()
    sys.exit(124)

if interrupted:
    sys.exit(128 + interrupted[0])
sys.exit(status)
PY
}

# Every Godot regression runs in a throwaway profile. Several of them install content packs and
# rewrite the active pack selection, so pointing them at the player's real user:// would change
# which packs their game loads and strand fixture packs behind an interrupted run. The profile is
# tools/godot_isolated.py's (`TOOLS-19`): absolute data, config and cache homes (Godot ignores a
# relative XDG path and falls back to the home profile), and a project copy with a unique name,
# which also isolates user:// on macOS, which ignores XDG. Imported resources are reused through
# links, without copying assets or changing the project. An optional directory of packs is copied
# into the profile's user://mods. Sets asset_test_profile, asset_test_project and
# godot_test_profile_name, and exports XDG_DATA_HOME / XDG_CONFIG_HOME / XDG_CACHE_HOME.
create_isolated_godot_profile() {
    local assignments
    local mods_args=()
    # `checkout`: the checkout's city packs, enabled (`TOOLS-57`); a folder: a copy of its packs.
    { [ "${1:-}" = checkout ] || { [ -n "${1:-}" ] && [ -d "$1" ]; }; } && mods_args=(--mods "$1")
    assignments=$(python3 "$PROJECT_ROOT/tools/godot_isolated.py" profile --prefix metrum-godot-tests. \
        --name-prefix MetrumGodotTests --godot-dir "$GODOT_DIR" "${mods_args[@]}") || return 1
    eval "$assignments"
    asset_test_profile=$METRUM_GODOT_PROFILE
    asset_test_project=$METRUM_GODOT_PROJECT
    godot_test_profile_name=$METRUM_GODOT_PROFILE_NAME
    export XDG_DATA_HOME XDG_CONFIG_HOME XDG_CACHE_HOME
}

# The Godot half of the road-chunk benchmark, in a throwaway profile (`TOOLS-19`).
run_road_chunk_upload_benchmark() {
    local status
    create_isolated_godot_profile || return 1
    godot --headless --path "$asset_test_project" --script res://tests/road_chunk_renderer_benchmark.gd
    status=$?
    rm -rf "$asset_test_profile"
    return $status
}

# Rendered Godot tests need a real renderer. They run in gamescope's headless backend, which
# renders offscreen on the GPU and takes no display, with DISPLAY unset and, for Godot,
# WAYLAND_DISPLAY naming a socket that cannot exist (unset, libwayland tries `wayland-0`, the
# session's on many machines; gamescope itself runs with it unset, since it connects to any it
# sees), so nothing can fall back to the session; on $DISPLAY only without gamescope. Every test runs on
# the x11 driver, named here (`RENDER-62`): its frames and exits are the ones on record. Never
# xvfb-run: without DRI3 Godot's x11 driver fails there and falls back to the session's display.
# gamescope exits 0 whatever its child returns, so the test's status comes back through a file.
# Usage: run_rendered_godot_test <width> <height> <godot arguments...>. Fails when nothing can
# render.
run_rendered_godot_test() {
    local width="$1" height="$2" status_file status
    shift 2
    if command -v gamescope >/dev/null 2>&1; then
        status_file=$(mktemp "$asset_test_profile/rendered-test.XXXXXX") || return 1
        run_guarded_godot_test env -u DISPLAY -u WAYLAND_DISPLAY \
            gamescope --backend headless -W "$width" -H "$height" -- \
            sh -c '"$@"; echo $? > "$0"' "$status_file" \
            env WAYLAND_DISPLAY=metrum-isolated-no-wayland godot --display-driver x11 "$@"
        status=$(cat "$status_file" 2>/dev/null)
        rm -f "$status_file"
        [ "$status" = 0 ] && return 0
        echo "Rendered Godot test failed (status ${status:-none}): $*" >&2
        return 1
    fi
    if [ -n "${DISPLAY:-}" ]; then
        run_guarded_godot_test godot --display-driver x11 "$@"
        return $?
    fi
    echo "Rendered Godot tests need gamescope or a display: $*" >&2
    return 1
}

# --test and --test-quick run the Rust tests under cargo-nextest, with no libtest fallback. Plain
# `cargo test` still runs every test; no test depends on nextest.
require_cargo_nextest() {
    require_command cargo || return 1
    if ! cargo nextest --version >/dev/null 2>&1; then
        echo "Error: --test and --test-quick need cargo-nextest. Install it with the system package" >&2
        echo "manager (pacman -S cargo-nextest, brew install cargo-nextest) or" >&2
        echo "cargo install --locked cargo-nextest." >&2
        return 1
    fi
}

# Godot keeps running after a GDScript error: a test whose coroutine dies on one never quits, and
# its chain would hang (`CODE-20`). So every Godot test of the gate runs under this guard. It
# passes the test's output through, stops the test (and gamescope's children) at its first
# `SCRIPT ERROR:` line or once it has run GODOT_TEST_LIMIT_S seconds, about four times the
# slowest test's time in a gate, and names the test when it fails. Pass or fail, it ends with the
# line `godot-test NAME SECONDS`, from which the chains are balanced (`CODE-45`). Usage:
# run_guarded_godot_test <command...>, the command holding the test's `res://tests/<name>.gd`.
GODOT_TEST_LIMIT_S=300
run_guarded_godot_test() {
    python3 - "$GODOT_TEST_LIMIT_S" "$@" <<'PY'
import os
import re
import signal
import subprocess
import sys
import threading
import time

limit_s = int(sys.argv[1])
command = sys.argv[2:]
name = next((arg[len("res://tests/"):-len(".gd")] for arg in command
             if arg.startswith("res://tests/") and arg.endswith(".gd")), " ".join(command))
script_error = re.compile(rb"^(\x1b\[[0-9;]*m)*SCRIPT ERROR:")
started = time.monotonic()
# Its own session, so a stop reaches every process the command started.
child = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                         stderr=subprocess.STDOUT, start_new_session=True)
stopped = []

def signal_group(signum):
    try:
        os.killpg(child.pid, signum)
    except ProcessLookupError:
        pass

# Ends the test: TERM, then KILL if it is still there 5 s later.
def stop(reason):
    if stopped:
        return
    stopped.append(reason)
    signal_group(signal.SIGTERM)
    killer = threading.Timer(5.0, signal_group, (signal.SIGKILL,))
    killer.daemon = True
    killer.start()

def interrupted(signum, _frame):
    signal_group(signum)
    sys.exit(128 + signum)

signal.signal(signal.SIGINT, interrupted)
signal.signal(signal.SIGTERM, interrupted)

# Straight to the descriptor: this thread outlives the test when a process it left behind keeps the
# pipe open, and Python aborts at exit if a thread still holds the lock of `sys.stdout`.
def pass_through():
    for line in child.stdout:
        rest = line
        while rest:
            rest = rest[os.write(1, rest):]
        if script_error.match(line):
            stop("hit a SCRIPT ERROR, after which Godot keeps running")

reader = threading.Thread(target=pass_through, daemon=True)
reader.start()
try:
    status = child.wait(timeout=limit_s)
except subprocess.TimeoutExpired:
    stop("was still running after {} s".format(limit_s))
    status = child.wait()
seconds = time.monotonic() - started
reader.join(timeout=5.0)
print("godot-test {} {:.1f}".format(name, seconds), flush=True)
if stopped:
    print("Godot test {} FAILED: it {}; stopped it.".format(name, stopped[0]), flush=True)
    sys.exit(1)
if status != 0:
    print("Godot test {} FAILED with exit status {}.".format(name, status), flush=True)
sys.exit(status if status >= 0 else 128 - status)
PY
}

# One headless bridge regression. simulation_speed_input_test probes inputs that previously
# stalled the simulation thread, so it runs under its own 15 s timeout instead of the guard.
run_godot_bridge_test() {
    local bridge_test_command=(godot --headless --path "$asset_test_project" --script "res://tests/$1.gd")
    if [ "$1" = simulation_speed_input_test ]; then
        local started=$SECONDS status
        run_with_test_timeout "${bridge_test_command[@]}"
        status=$?
        echo "godot-test $1 $((SECONDS - started))"
        [ $status -eq 0 ] && return 0
        echo "Godot test $1 FAILED (status $status; 124 is its 15 s timeout)."
        return 1
    fi
    run_guarded_godot_test "${bridge_test_command[@]}"
}

# An asset-editor regression. Its log must carry no engine or script error, besides its status.
run_godot_asset_test() {
    if ! run_guarded_godot_test godot --headless --path "$asset_test_project" --script "res://tests/$1.gd" \
        --log-file "$asset_test_profile/$1.log" -- --asset-editor; then
        return 1
    fi
    if grep -Eq '^(ERROR:|SCRIPT ERROR:)' "$asset_test_profile/$1.log"; then
        echo "Asset regression reported an engine/script error: $1"
        return 1
    fi
}

# Writes a Godot test's fixture with an ignored Rust test, run straight from the library test
# binary built before the stages start, so no stage runs cargo beside the Rust stage.
run_rust_fixture_generator() {
    (cd "$PROJECT_ROOT/rust" && "$lib_test_binary" "$1" --ignored)
}

# The gate's Godot tests run in four chains side by side, each in its own profile. By the tests'
# `godot-test` lines each is to stay under 300 s in a gate (`CODE-45`): any headless test may move to the
# shortest chain: it waits on the condition it needs, not on frames, so where it falls beside the
# Rust stage does not matter (`CODE-20`). Three things stay together: a fixture generator stands
# directly before its readers, a trace recorder with its replay, and every rendered test in
# godot_rendered_chain. A terrain or loading test holds up to 2 GB, so those share one chain.
#
# Headless bridge tests of the roads, vehicles, people and buildings.
godot_vehicle_chain() {
    local script
    for script in \
        vehicle_ground_support_test road_turn_lanes_test road_walkway_preset_test road_types_test \
        road_builder_test road_junction_preview_test \
        road_tunnels_test road_batch_preview_test road_height_handles_test agent_inspector_test \
        core_busy_input_test biome_map_api_test bicycle_test build_menu_test \
        building_card_test building_signs_test building_textures_test building_vertex_shading_test car_dirt_test car_wash_test \
        cargo_crew_test drive_crossings_test drive_doors_sound_test drive_taxi_test \
        driver_seat_test floor_handoff_test garbage_round_test grass_tracks_test gym_people_test \
        hearse_round_test helicopter_test kiosk_people_test on_foot_test rain_sound_test ride_sound_test \
        road_card_view_test scooter_test shore_float_wind_test site_people_test solar_panels_test \
        standing_helicopter_test street_sand_test sun_shadow_grid_test taxi_seat_test window_rooms_test \
        stills_streets_test city_cars_test city_people_test city_phone_test \
        home_lamps_test phone_light_test puddles_test roadside_ditch_test street_litter_test \
        water_beds_under_test water_scooter_test; do
        run_godot_bridge_test "$script" || return 1
    done
    # Record and replay (`RENDER-32-I`): the zoning reference test's graded renderers record their
    # traces, which must replay through the renderer bit for bit.
    METRUM_GRADED_TRACE="$asset_test_profile/graded-trace" run_godot_bridge_test zoning_reference_test || return 1
    local traces
    traces=$(find "$asset_test_profile" -maxdepth 1 -name 'graded-trace.*' | sort | tr '\n' ';')
    [ -n "$traces" ] || { echo "graded_replay: zoning_reference_test recorded no trace"; return 1; }
    METRUM_GRADED_REPLAY="$traces" run_godot_bridge_test graded_replay || return 1
    # The tracked goldens (the zoning reference's and the bridge test's traces, recorded on
    # `RENDER-32-K` part 5): they pin the renderer's outputs across builds, which a trace this
    # build records and replays cannot. A change that moves them is re-recorded as a reviewed step.
    traces=$(find "$PROJECT_ROOT/godot/tests/fixtures/graded_traces" -name '*.trace' | sort | tr '\n' ';')
    [ -n "$traces" ] || { echo "graded_replay: no golden trace"; return 1; }
    METRUM_GRADED_REPLAY="$traces" run_godot_bridge_test graded_replay || return 1
}

# The graded tile renderer test, its production renderer recording a trace through the bridge's
# wall faces (`TERRAIN-24`), which must draw a wall and replay through the renderer bit for bit.
run_graded_bridge_trace_test() {
    local trace="$asset_test_profile/graded-bridge-trace"
    METRUM_GRADED_BRIDGE_TRACE="$trace" run_godot_bridge_test graded_tile_renderer_test || return 1
    if ! grep -qE '^> walls -?[0-9]+ -?[0-9]+ [1-9]' "$trace.1"; then
        echo "graded_replay: the bridge trace draws no wall face"
        return 1
    fi
    METRUM_GRADED_REPLAY="$trace.1" run_godot_bridge_test graded_replay
}

# The test guard's refusal (`TOOLS-19` part 2): profile_guard_test.gd writes its marker in the
# gate's isolated profile, and is refused (exit 3, before it runs) in a copy of that project that
# keeps the player's project name, under a throwaway HOME with the XDG homes unset, whose default
# data directory stands in for the player's profile.
run_profile_refusal_test() {
    local copy="$asset_test_profile/refusal" entry output status
    local markers=("$copy/home/.local/share/godot/app_userdata/Metrum Rise/profile_guard_marker"
        "$copy/home/Library/Application Support/Godot/app_userdata/Metrum Rise/profile_guard_marker")
    run_guarded_godot_test godot --headless --path "$asset_test_project" \
        --script res://tests/profile_guard_test.gd || return 1
    if [ "$METRUM_PLATFORM" = linux ] && [ ! -f "$XDG_DATA_HOME/godot/app_userdata/$godot_test_profile_name/profile_guard_marker" ]; then
        echo "Godot test profile_guard_test FAILED: no marker in the isolated profile" >&2
        return 1
    fi
    mkdir -p "$copy/project" "$copy/home" || return 1
    # Every entry but the copy's override.cfg, which renames the project.
    for entry in "$asset_test_project"/* "$asset_test_project"/.godot; do
        [ "${entry##*/}" = override.cfg ] && continue
        [ -e "$entry" ] && ln -s "$entry" "$copy/project/"
    done
    output=$(env -u XDG_DATA_HOME -u XDG_CONFIG_HOME -u XDG_CACHE_HOME HOME="$copy/home" \
        godot --headless --path "$copy/project" --script res://tests/profile_guard_test.gd 2>&1)
    status=$?
    if [ $status -ne 3 ] || ! grep -q "refusing to run the test script" <<<"$output" || [ -e "${markers[0]}" ] || [ -e "${markers[1]}" ]; then
        echo "$output" >&2
        echo "Godot test profile_guard_test FAILED: the player's profile was not refused (exit $status)" >&2
        return 1
    fi
    echo "profile_guard_test: refused in the player's profile (exit 3), marker absent"
}

# Headless terrain and water tests, and the loading screen, which loads the same worlds.
godot_terrain_chain() {
    local script
    for script in \
        loading_screen_test terrain_payload_request_test terrain_budget_save_test terrain_memory_setting_test \
        terrain_backdrop_handover_test terrain_preload_test water_mesh_upgrade_return_test water_kept_mesh_test; do
        run_godot_bridge_test "$script" || return 1
    done
}

# Every other headless bridge test that reads no written fixture.
godot_bridge_chain() {
    local script
    run_profile_refusal_test || return 1
    for script in \
        economy_machinery_test growth_meter_test field_edit_tool_test building_asset_reload_test \
        environment_overlay_test view_legend_test surface_patch_debug_test simulation_speed_input_test \
        selection_gesture_test inspect_lifecycle_test crosswalk_toggle_test road_lane_edit_test road_cross_section_test road_turn_arrows_test road_pocket_test road_roundabouts_test road_mixed_junction_test ui_settings_test \
        network_tool_chunk_renderer_test road_benchmark_metrics_test road_preview_metrics_test \
        stream_benchmark_report_test \
        vegetation_pack_test \
        vegetation_edit_test vegetation_appearance_test vegetation_land_cover_test \
        new_game_dialog_test user_data_bootstrap_test menu_back_button_test save_browser_refusal_test asset_menu_icon_test day_cycle_test weather_menu_test camera_save_load_test camera_motion_test wayland_input_test \
        zoning_stock_test debug_console_test sound_bank_test music_player_test \
        paint_tool_test parcel_paint_palette_test parcel_paint_rest_test parcel_zoning_face_test \
        junction_debug_overlay_test road_rejection_report_test \
        street_lights_test graded_tile_renderer_test graded_page_publication_test road_render_publication_test parking_test lot_fence_test yard_props_test; do
        if [ "$script" = graded_tile_renderer_test ]; then
            run_graded_bridge_trace_test || return 1
            continue
        fi
        run_godot_bridge_test "$script" || return 1
    done
}

# The tests that read a fixture written by Rust, each directly after its generator, the asset
# editor's, the model draft command's and every rendered test, so one gamescope runs at a time.
godot_rendered_chain() {
    local script
    # Headless tests that would take another chain over 300 s.
    for script in \
        road_preview_stream_test drive_mode_test terrain_work_area_mask_test terrain_relief_setting_test \
        water_reflection_math_test; do
        run_godot_bridge_test "$script" || return 1
    done
    # The sloping street with a house on each side the terrain brush test strokes with Roads
    # follow (`TERRAIN-75`), written by Rust; its headless and rendered runs both read it.
    export METRUM_TERRAIN_BRUSH_FIXTURE="$asset_test_profile/terrain-brush-street.sqlite"
    run_rust_fixture_generator record_terrain_brush_street_fixture || return 1
    run_godot_bridge_test terrain_brush_tool_test || return 1
    # The locked ring city the gridlock notice test loads (`TRAFFIC-14`), written by Rust.
    export METRUM_GRIDLOCK_FIXTURE="$asset_test_profile/gridlock-ring.sqlite"
    run_rust_fixture_generator record_gridlock_saturation_fixture || return 1
    run_guarded_godot_test godot --headless --path "$asset_test_project" \
        --script res://tests/gridlock_notice_test.gd || return 1
    # The stranded block city the stranded-walker notice test loads (`ROAD-74`), written by Rust.
    export METRUM_STRANDED_FIXTURE="$asset_test_profile/stranded-block.sqlite"
    run_rust_fixture_generator record_stranded_walkers_fixture || return 1
    run_guarded_godot_test godot --headless --path "$asset_test_project" \
        --script res://tests/stranded_notice_test.gd || return 1
    # The parcel town (houses on built parcels of a painted grid town) the road demolition test
    # strokes (`ZONE-09`, `PARCEL-10`), written by Rust with its strokes and a parking lot's point.
    export METRUM_ROAD_DEMOLITION_FIXTURE="$asset_test_profile/road-demolition.sqlite"
    run_rust_fixture_generator record_road_demolition_fixture || return 1
    run_guarded_godot_test godot --headless --path "$asset_test_project" \
        --script res://tests/road_tool_demolition_test.gd || return 1
    # The same parcel town: a refused undo's notice and the paint tool's reason line
    # (`PARCEL-09` round X1).
    run_guarded_godot_test godot --headless --path "$asset_test_project" \
        --script res://tests/parcel_paint_notice_test.gd || return 1
    # The T junction with houses on built parcels along its street the in-place edit demolition
    # test edits (`ZONE-10`), written by Rust with the junction and the widened arm.
    export METRUM_ROAD_EDIT_DEMOLITION_FIXTURE="$asset_test_profile/road-edit-demolition.sqlite"
    run_rust_fixture_generator record_road_edit_demolition_fixture || return 1
    run_guarded_godot_test godot --headless --path "$asset_test_project" \
        --script res://tests/road_edit_demolition_test.gd || return 1
    # The street with houses on built parcels the placement demolition test places a parking lot,
    # a field and an extraction area over (`ZONE-11`), written by Rust with the houses' front line
    # and pointers.
    export METRUM_PLACEMENT_DEMOLITION_FIXTURE="$asset_test_profile/placement-demolition.sqlite"
    run_rust_fixture_generator record_placement_demolition_fixture || return 1
    run_guarded_godot_test godot --headless --path "$asset_test_project" \
        --script res://tests/placement_demolition_test.gd || return 1
    # The street under forest the forest road offer test places a landing on (`ECON-82` round F5).
    export METRUM_FOREST_ROADS_FIXTURE="$asset_test_profile/forest-roads.sqlite"
    run_rust_fixture_generator record_forest_roads_fixture || return 1
    run_guarded_godot_test godot --headless --path "$asset_test_project" \
        --script res://tests/forest_roads_tool_test.gd || return 1
    export METRUM_BUILDING_LOD_FIXTURE_DIR="$asset_test_profile/building-lod-saves"
    run_rust_fixture_generator generate_building_lod_fixtures || return 1
    # Intentional bad-tier import exercises fallback and emits an expected importer error.
    # The test's exit status owns its assertions; ordinary asset tests below forbid errors.
    run_guarded_godot_test godot --headless --path "$asset_test_project" \
        --script res://tests/building_lod_test.gd \
        --log-file "$asset_test_profile/building_lod_test.log" -- --asset-editor || return 1
    for script in asset_document_test asset_authoring_test asset_workspace_test asset_layout_test asset_selection_test asset_browser_test asset_editor_preview_test asset_passage_test asset_car_route_test asset_waypoint_test asset_site_tools_test asset_parcel_page_test asset_colour_schemes_test asset_pack_export_test pack_import_test pack_actions_test; do
        run_godot_asset_test "$script" || return 1
    done
    # The model draft command end to end (`TOOLS-33`): a generated model drafted, written and
    # reported stale through Godot, each run in its own throwaway profile, into temporary packs.
    METRUM_MODEL_DRAFT_GODOT=1 python3 "$PROJECT_ROOT/tools/test_model_draft.py" GodotDraftTests || return 1
    if [ "$METRUM_PLATFORM" != "linux" ]; then
        echo "Rendered Godot tests skipped on macOS: the gamescope path is Linux-only and a direct macOS renderer path is not yet validated."
        return 0
    fi
    # Rendered tests: the terrain shaders (the relief light's default, RENDER-78; the backdrop
    # variant, TERRAIN-41 D2), the debug-view shader globals and the graded page
    # growth's drawn bytes (TERRAIN-22) on the compatibility renderer, the vegetation comparisons,
    # the terrain variants on tangent-less cell meshes, the graded cells' instance data under FSR 2
    # (TERRAIN-10), the menu's paced pipeline prewarm (RENDER-43), the gameplay brush's disc
    # globals (TERRAIN-67; its headless run above skips that probe), the lots' kerbs lit alike
    # in every direction (RENDER-83), the fence's chain link at every distance (PARCEL-13 P13w)
    # and the plot and paving lighting (RENDER-13) and the windows' looks (RENDER-118) on Forward+,
    # which the compatibility backend does not draw. They all
    # stay in this chain, so only one gamescope runs at a time.
    for script in terrain_overlay_shader_test terrain_relief_light_test terrain_backdrop_shader_test graded_cells_shader_test debug_visual_modes_test graded_page_growth_test; do
        echo "Running rendered $script..."
        run_rendered_godot_test 128 128 --path "$asset_test_project" \
            --rendering-method gl_compatibility --audio-driver Dummy --resolution 128x128 \
            --script "res://tests/${script}.gd" || return 1
    done
    for script in vegetation_level_match_test vegetation_wind_gate_test garden_plant_test terrain_tangent_test \
        graded_tile_renderer_test graded_page_publication_test road_render_publication_test \
        menu_pipeline_prewarm_test terrain_brush_tool_test lot_edge_lighting_test lot_fence_coverage_test parcel_draw_test window_interior_test; do
        echo "Running rendered $script..."
        run_rendered_godot_test 640 480 --path "$asset_test_project" --audio-driver Dummy \
            --resolution 640x480 --script "res://tests/${script}.gd" || return 1
    done
    for script in plot_material_lighting_test plot_dawn_lighting_test; do
        echo "Running rendered $script..."
        run_rendered_godot_test 640 480 --path "$asset_test_project" --audio-driver Dummy \
            --resolution 640x480 --script "res://tests/${script}.gd" -- --asset-editor || return 1
    done
}

# Runs a Godot chain in a throwaway profile of its own. A chain stops at its first failure. A
# passed chain's profile is deleted; a failed chain's is kept for its fixtures and logs.
run_godot_chain() {
    local status
    create_isolated_godot_profile || return 1
    echo "Godot regression fixtures and logs: $asset_test_profile"
    if [ "$METRUM_PLATFORM" = "darwin" ]; then
        echo "macOS fixtures: ~/Library/Application Support/Godot/app_userdata/$godot_test_profile_name"
    fi
    cd "$GODOT_DIR" || return 1
    "$1"
    status=$?
    if [ $status -eq 0 ]; then
        rm -rf "$asset_test_profile"
    else
        echo "Godot chain failed; its profile is kept: $asset_test_profile"
    fi
    return $status
}

# The gate's serial part, in rust/: the Python unit tests, the bench check, then the test build.
# Every build happens here, one at a time: two crate builds at once need too much memory. Sets
# lib_test_binary (the bridge's unit tests, for the fixture generators) and gate_library: the
# test profile's own cdylib, which the Godot stages load. A dev `cargo build` here would rebuild
# the bridge twice per gate: the dev and test-profile cdylibs share one output, and each build
# finds the other's profile there (`CODE-27`). Cargo leaves that cdylib in target/debug/deps
# without copying it to target/debug, so its path comes from cargo's build messages.
build_gate_targets() {
    local test_build_json
    if ! python3 -m unittest discover -s "$PROJECT_ROOT/tools" -p test_road_terrain_replay.py; then
        return 1
    fi
    if ! python3 -m unittest discover -s "$PROJECT_ROOT/tools" -p test_import_dem_world_definition.py; then
        return 1
    fi
    if ! python3 -m unittest discover -s "$PROJECT_ROOT/tools" -p test_import_biome_map.py; then
        return 1
    fi
    if ! python3 -m unittest discover -s "$PROJECT_ROOT/tools" -p test_road_benchmark_report.py; then
        return 1
    fi
    if ! python3 -m unittest discover -s "$PROJECT_ROOT/tools" -p test_timing_session.py; then
        return 1
    fi
    if ! python3 -m unittest discover -s "$PROJECT_ROOT/tools" -p test_stream_benchmark.py; then
        return 1
    fi
    if ! python3 -m unittest discover -s "$PROJECT_ROOT/tools" -p test_godot_isolated.py; then
        return 1
    fi
    if ! python3 -m unittest discover -s "$PROJECT_ROOT/tools" -p test_graded_drag_probe.py; then
        return 1
    fi
    if ! python3 -m unittest discover -s "$PROJECT_ROOT/tools" -p test_model_draft.py; then
        return 1
    fi
    if ! python3 -m unittest discover -s "$PROJECT_ROOT/tools" -p test_game.py; then
        return 1
    fi
    # No Rust test file lends to another module, and every test that runs a town is listed
    # (docs/simulation.md, "Crates").
    if ! python3 -m unittest discover -s "$PROJECT_ROOT/tools" -p test_rust_test_modules.py; then
        return 1
    fi
    # A linked crate whose licence cannot be combined with the game's fails here, not at release
    # time (`TOOLS-31`, docs/release.md).
    if ! python3 "$PROJECT_ROOT/tools/ci/third_party_licenses.py" --check "$PROJECT_ROOT/rust"; then
        return 1
    fi
    echo "Checking benchmark targets for API drift..."
    # `--bench '*'`, not `--benches`: the latter also checks the library as a bench harness,
    # which the test build compiles anyway.
    if ! cargo check -p metrum_rise_checks --bench '*'; then
        return 1
    fi
    # Listing the test binaries builds them all. Cargo's own JSON messages come first on stdout,
    # one per line, then nextest's list. Two builds, because the unit tests turn on the
    # simulation's `test-support` hooks and cargo gives a feature to everything one command
    # builds: the integration tests and the library Godot loads are to be what ships.
    echo "Building Rust unit tests..."
    if ! test_build_json="$(cargo nextest list --list-type binaries-only --message-format json \
        --cargo-message-format json-render-diagnostics)"; then
        echo "Rust test build failed!"
        return 1
    fi
    if ! lib_test_binary="$(printf '%s\n' "$test_build_json" | python3 -c \
        'import json, sys; print(json.loads(sys.stdin.readlines()[-1])["rust-binaries"]["metrum_rise"]["binary-path"])')" || \
        [ ! -x "$lib_test_binary" ]; then
        echo "Error: could not find the library test binary in cargo-nextest's list." >&2
        return 1
    fi
    echo "Building Rust integration tests and the library Godot loads..."
    if ! test_build_json="$(cargo nextest list -p metrum_rise_checks --list-type binaries-only \
        --message-format json --cargo-message-format json-render-diagnostics)"; then
        echo "Rust integration test build failed!"
        return 1
    fi
    if ! gate_library="$(printf '%s\n' "$test_build_json" | python3 -c '
import json, sys
suffix = "." + sys.argv[1]
paths = set()
for line in sys.stdin:
    message = json.loads(line)
    target = message.get("target", {})
    if message.get("reason") == "compiler-artifact" and target.get("name") == "metrum_rise" \
            and "cdylib" in target.get("kind", []) and not message["profile"]["test"]:
        paths.update(path for path in message["filenames"] if path.endswith(suffix))
if len(paths) != 1:
    sys.exit("expected one metrum_rise cdylib in the test build, found {}".format(sorted(paths)))
print(paths.pop())' "$METRUM_LIBRARY_SUFFIX")" || [ ! -f "$gate_library" ]; then
        echo "Error: could not find the test build's GDExtension library in cargo's build messages." >&2
        return 1
    fi
}

# The unit tests, or with `-p metrum_rise_checks` the integration tests, under nextest. No doc
# comment holds a runnable example. Two Rayon workers per test process: at the default size the
# small test towns spend most of a frame in pool overhead, and no result depends on the pool size.
# Usage: run_rust_test_stage <niceness> [cargo nextest run arguments...]
run_rust_test_stage() {
    local niceness="$1"
    shift
    cd "$PROJECT_ROOT/rust" || return 1
    RAYON_NUM_THREADS=2 nice -n "$niceness" cargo nextest run "$@"
}

# Starts a test stage in the background. Its output goes to <name>.log in $test_log_dir, its exit
# status and wall seconds to <name>.result when it ends.
start_test_stage() {
    local name="$1"
    shift
    (
        stage_start=$(date +%s)
        "$@" > "$test_log_dir/$name.log" 2>&1 < /dev/null
        stage_status=$?
        echo "$stage_status $(($(date +%s) - stage_start))" > "$test_log_dir/$name.result"
        exit $stage_status
    ) &
    test_stage_pids+=("$!")
    test_stage_names+=("$name")
}

format_seconds() {
    printf '%dm%02ds' $(($1 / 60)) $(($1 % 60))
}

# Prints each stage's result and wall time, then each failed stage's log and its tail. Fails if a
# stage failed or left no result.
report_test_stages() {
    local stages_seconds="$1" name status seconds failed=()
    echo
    echo "Test stages (logs in $test_log_dir):"
    for name in "${test_stage_names[@]}"; do
        status=""
        seconds=0
        read -r status seconds 2>/dev/null < "$test_log_dir/$name.result"
        if [ "$status" = 0 ]; then
            printf '  %-14s PASS  %s\n' "$name" "$(format_seconds "$seconds")"
        else
            printf '  %-14s FAIL  %s  (status %s)\n' "$name" "$(format_seconds "${seconds:-0}")" "${status:-none}"
            failed+=("$name")
        fi
    done
    for name in "${failed[@]}"; do
        echo
        echo "--- $name failed; last 40 lines of $test_log_dir/$name.log ---"
        tail -n 40 "$test_log_dir/$name.log"
    done
    echo
    if [ ${#failed[@]} -eq 0 ]; then
        echo "Tests PASSED: stages $(format_seconds "$stages_seconds"), overall $(format_seconds "$SECONDS")."
        return 0
    fi
    echo "Tests FAILED (${failed[*]}): stages $(format_seconds "$stages_seconds"), overall $(format_seconds "$SECONDS")."
    return 1
}

# Import-cache helpers run once per asset: no process substitution (`< <(...)`) and no fork in
# them. bash 3.2 (macOS /bin/bash) never closes a process substitution's descriptor inside a
# function, so one leaked per asset until, past 255 descriptors, bash overran its own table and
# corrupted the heap; ./run.sh then died before Godot started (TOOLS-25).

# True when any `res://.godot/imported/...` path (up to the next quote; several may share a line)
# in the .import file is not a regular file. Builtins only.
godot_import_metadata_has_missing_outputs() {
    local import_file="$1"
    local marker='res://.godot/imported/'
    local line rest dest
    while IFS= read -r line || [ -n "$line" ]; do
        rest="$line"
        while [ "$rest" != "${rest#*"$marker"}" ]; do
            rest="${rest#*"$marker"}"
            dest="${rest%%\"*}"
            rest="${rest#"$dest"}"
            if [ ! -f "$GODOT_DIR/.godot/imported/$dest" ]; then
                return 0
            fi
        done
    done < "$import_file"
    return 1
}

# Sets godot_import_recorded_md5 to the md5 Godot recorded for the source at its last import
# (`source_md5` in `.godot/imported/<name>-<md5 of the res:// path>.md5`, the hash read from the
# .import's first output path), to "keep" for a keep or skip importer (Godot never imports those),
# or to "" when there is no record. Builtins only.
godot_import_recorded_source_md5() {
    local source_file="$1" import_file="$2"
    local name="${source_file##*/}"
    local marker="res://.godot/imported/$name-"
    local line hash=""
    godot_import_recorded_md5=""
    {
        while IFS= read -r line || [ -n "$line" ]; do
            case "$line" in
                'importer="keep"'|'importer="skip"')
                    godot_import_recorded_md5="keep"
                    return
                    ;;
                *"$marker"*)
                    line="${line#*"$marker"}"
                    hash="${line:0:32}"
                    break
                    ;;
            esac
        done < "$import_file"
    } 2>/dev/null
    local md5_file="$GODOT_DIR/.godot/imported/$name-$hash.md5"
    if [ -z "$hash" ]; then
        # A failed import (valid=false) names no output; its record is the only
        # `<name>-<32 hex>.md5`. Two sources of one name leave it ambiguous: no record.
        local match
        md5_file=""
        for match in "$GODOT_DIR/.godot/imported/$name-"*.md5; do
            hash="${match##*/"$name"-}"
            hash="${hash%.md5}"
            case "$hash" in
                *[!0-9a-f]*) continue ;;
            esac
            if [ "${#hash}" -ne 32 ] || [ ! -f "$match" ]; then
                continue
            fi
            if [ -n "$md5_file" ]; then
                return
            fi
            md5_file="$match"
        done
        if [ -z "$md5_file" ]; then
            return
        fi
    else
        case "$hash" in
            *[!0-9a-f]*) return ;;
        esac
        if [ "${#hash}" -ne 32 ] || [ ! -f "$md5_file" ]; then
            return
        fi
    fi
    {
        while IFS= read -r line || [ -n "$line" ]; do
            case "$line" in
                source_md5=\"*\")
                    line="${line#source_md5=\"}"
                    line="${line%\"}"
                    case "$line" in
                        *[!0-9a-f]*) ;;
                        *) [ "${#line}" -eq 32 ] && godot_import_recorded_md5="$line" ;;
                    esac
                    return
                    ;;
            esac
        done < "$md5_file"
    } 2>/dev/null
}

# Arguments: "<recorded md5> <relative path>" per touched source, in find order. Hashes them all
# in one batch (one command substitution, at most four process creations) and prints the stale
# message for the first whose content differs from Godot's record; returns 1 when all match.
# Without an md5 tool, or when a source cannot be hashed, the mtime decides as before.
godot_import_report_changed_source() {
    if [ $# -eq 0 ]; then
        return 1
    fi
    local entry tool=() files=()
    for entry in "$@"; do
        files+=("${entry:33}")
    done
    if command -v md5sum >/dev/null 2>&1; then
        tool=(md5sum)
    elif command -v md5 >/dev/null 2>&1; then
        tool=(md5 -r)
    fi
    local sums=""
    if [ ${#tool[@]} -gt 0 ]; then
        sums="$(cd "$GODOT_DIR" && printf '%s\0' "${files[@]}" | xargs -0 "${tool[@]}" 2>/dev/null)"
    fi
    # One line per source: "<md5> <path>" (GNU md5sum prefixes a "\" to an escaped name).
    local noglob_was_set=0
    case "$-" in
        *f*) noglob_was_set=1 ;;
    esac
    local IFS=$'\n'
    set -f
    local lines=($sums)
    if [ "$noglob_was_set" -eq 0 ]; then
        set +f
    fi
    if [ ${#lines[@]} -ne $# ]; then
        echo "Godot import metadata stale for ${1:33}"
        return 0
    fi
    local index=0 line
    for entry in "$@"; do
        line="${lines[$index]#\\}"
        if [ "${line:0:32}" != "${entry:0:32}" ]; then
            echo "Godot import metadata stale for ${entry:33}"
            return 0
        fi
        index=$((index + 1))
    done
    return 1
}

# A source newer than its .import is stale only when its content differs from the md5 Godot
# recorded at its last import: Godot settles a touched but unchanged source in its own filesystem
# cache and never rewrites the .import (TOOLS-26). Such sources are deferred and hashed in one
# batch, before any later defect is reported and at the end, so the first defect in find order
# still wins.
godot_import_cache_needs_repair() {
    local root godot_import_recorded_md5
    local touched=()
    for root in "$GODOT_DIR/assets" "$GODOT_DIR/bootstrap" "$GODOT_DIR/tests/fixtures"; do
        if [ ! -d "$root" ]; then
            continue
        fi
        while IFS= read -r -d '' source_file; do
            local import_file="${source_file}.import"
            local relative_path="${source_file#"$GODOT_DIR"/}"
            if [ ! -f "$import_file" ]; then
                godot_import_report_changed_source "${touched[@]}" \
                    || echo "Godot import metadata missing for $relative_path"
                return 0
            fi
            if [ "$source_file" -nt "$import_file" ]; then
                godot_import_recorded_source_md5 "$source_file" "$import_file"
                case "$godot_import_recorded_md5" in
                    keep) ;;
                    "")
                        godot_import_report_changed_source "${touched[@]}" \
                            || echo "Godot import metadata stale for $relative_path"
                        return 0
                        ;;
                    *) touched+=("$godot_import_recorded_md5 $relative_path") ;;
                esac
            fi
            if godot_import_metadata_has_missing_outputs "$import_file"; then
                godot_import_report_changed_source "${touched[@]}" \
                    || echo "Godot imported output missing for $relative_path"
                return 0
            fi
        done < <(
            find "$root" -type f \
                \( -iname '*.png' -o -iname '*.jpg' -o -iname '*.jpeg' \
                -o -iname '*.exr' -o -iname '*.hdr' -o -iname '*.svg' \
                -o -iname '*.glb' -o -iname '*.gltf' \) \
                -print0
        )
    done
    godot_import_report_changed_source "${touched[@]}"
}

godot_import_repair_signature() {
    (
        set -o pipefail
        godot_import_signature_records | LC_ALL=C sort | hash_stdin
    )
}

repair_godot_import_cache_if_needed() {
    if [ "${METRUM_SKIP_GODOT_IMPORT_REPAIR:-0}" = "1" ]; then
        echo "Skipping Godot import cache repair (METRUM_SKIP_GODOT_IMPORT_REPAIR=1)."
        return
    fi
    if godot_import_cache_needs_repair; then
        local signature
        if ! signature="$(godot_import_repair_signature)"; then
            echo "Error: could not create the Godot import repair signature." >&2
            return 1
        fi
        local stamp_file="$GODOT_DIR/.godot/import_repair_attempt.sha256"
        if [ "${METRUM_FORCE_GODOT_IMPORT_REPAIR:-0}" != "1" ] && [ -f "$stamp_file" ] && [ "$(cat "$stamp_file")" = "$signature" ]; then
            echo "Godot import cache still incomplete after previous repair attempt; continuing."
            return
        fi
        echo "Repairing Godot import cache..."
        if godot --headless --path "$GODOT_DIR" --import; then
            printf '%s\n' "$signature" > "$stamp_file"
            if godot_import_cache_needs_repair; then
                echo "Godot import cache is still incomplete; runtime source loaders will be used where available."
            fi
        else
            printf '%s\n' "$signature" > "$stamp_file"
            echo "Godot import cache repair failed; continuing with runtime source loaders where available."
        fi
    fi
}

# The player's installed packs, the bundled ones seeded from godot/bootstrap/mods on first launch
# (no test pack is seeded since `TOOLS-57`).
player_mods_dir() {
    if [ "$METRUM_PLATFORM" = "darwin" ]; then
        printf '%s\n' "$HOME/Library/Application Support/Godot/app_userdata/Metrum Rise/mods"
    else
        printf '%s\n' "${XDG_DATA_HOME:-$HOME/.local/share}/godot/app_userdata/Metrum Rise/mods"
    fi
}

LFS_POINTER_HEADER="version https://git-lfs.github.com/spec/v1"

# Reads NUL-separated paths and prints, NUL-separated, those that are Git LFS pointer stubs.
# -I skips binary files after their first buffer, so real assets cost almost nothing.
filter_lfs_pointer_stubs() {
    xargs -0 grep -l --null -x -F -I -m1 -- "$LFS_POINTER_HEADER" 2>/dev/null
}

# A clone made before `git lfs install` checks every LFS asset out as a pointer stub: Godot then
# fails each model and texture import, marks its .import metadata invalid, and the first launch
# seeds the stubs into the player's mods. Fetch the assets and undo what the stubs left behind.
ensure_lfs_assets() {
    if ! command -v git >/dev/null 2>&1 || \
       ! git -C "$PROJECT_ROOT" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
        return 0
    fi
    local stubs=()
    local path
    while IFS= read -r -d '' path; do
        stubs+=("$path")
    done < <(cd "$PROJECT_ROOT" && git ls-files -z ':(attr:filter=lfs)' | filter_lfs_pointer_stubs)
    if [ ${#stubs[@]} -gt 0 ]; then
        echo "${#stubs[@]} Git LFS assets are pointer stubs; fetching them..."
        if ! git -C "$PROJECT_ROOT" lfs version >/dev/null 2>&1; then
            echo "Error: Git LFS is not installed. Install git-lfs and rerun ./run.sh." >&2
            return 2
        fi
        # Without the LFS filters, git would report every fetched asset as modified.
        if [ -z "$(git -C "$PROJECT_ROOT" config filter.lfs.process)" ] && \
           ! git -C "$PROJECT_ROOT" lfs install --local; then
            echo "Error: could not enable Git LFS for this repository." >&2
            return 1
        fi
        if ! git -C "$PROJECT_ROOT" lfs pull; then
            echo "Error: git lfs pull failed." >&2
            return 1
        fi
        local remaining
        remaining="$(cd "$PROJECT_ROOT" && git ls-files -z ':(attr:filter=lfs)' | filter_lfs_pointer_stubs | tr -cd '\0' | wc -c)"
        if [ "$remaining" -gt 0 ]; then
            echo "Error: $remaining Git LFS assets are still pointer stubs after git lfs pull." >&2
            return 1
        fi
        # Restore the committed import metadata Godot invalidated; the import cache repair
        # then reimports the real assets.
        local invalid_imports=()
        for path in "${stubs[@]}"; do
            if grep -q -x -F 'valid=false' "$PROJECT_ROOT/$path.import" 2>/dev/null && \
               ! git -C "$PROJECT_ROOT" diff --quiet -- "$path.import"; then
                invalid_imports+=("$path.import")
            fi
        done
        if [ ${#invalid_imports[@]} -gt 0 ] && \
           ! git -C "$PROJECT_ROOT" checkout -- "${invalid_imports[@]}"; then
            echo "Error: could not restore Godot import metadata for the fetched assets." >&2
            return 1
        fi
    fi
    repair_seeded_mod_stubs
}

# Seeding never overwrites the player's files, so stubs seeded before the assets were fetched
# stay broken. Replace each with its fetched original, bundled (bootstrap/mods) or the development
# seed older profiles hold (tests/mods, seeded before `TOOLS-57`); packs without one are left alone.
repair_seeded_mod_stubs() {
    local mods_dir
    mods_dir="$(player_mods_dir)"
    if [ ! -d "$mods_dir" ]; then
        return 0
    fi
    local stub relative_path seed repaired=0
    # LFS pointers are about 130 bytes, so only files under 1 KiB need reading.
    while IFS= read -r -d '' stub; do
        relative_path="${stub#"$mods_dir"/}"
        seed="$GODOT_DIR/bootstrap/mods/$relative_path"
        [ -f "$seed" ] || seed="$GODOT_DIR/tests/mods/$relative_path"
        if [ -f "$seed" ] && ! grep -q -x -F -I -m1 -- "$LFS_POINTER_HEADER" "$seed"; then
            if ! cp "$seed" "$stub"; then
                echo "Error: could not replace the pointer stub $stub." >&2
                return 1
            fi
            repaired=$((repaired + 1))
        fi
    done < <(
        find "$mods_dir" -type f -size -2k \
            \( -iname '*.png' -o -iname '*.jpg' -o -iname '*.exr' -o -iname '*.dds' \
            -o -iname '*.glb' -o -iname '*.gltf' -o -iname '*.bin' \) \
            -print0 | filter_lfs_pointer_stubs
    )
    if [ $repaired -gt 0 ]; then
        echo "Replaced $repaired pointer stubs in $mods_dir with the bundled assets."
    fi
}

# The arguments the game itself reads after `--` (launch_router.gd, simulation_node.rs); run.sh
# passes them on unchanged.
is_game_user_arg() {
    case "$1" in
        --asset-editor|--world-editor|--benchmark|--generate-benchmark|--huge-map|--gameplay-road-benchmark)
            return 0 ;;
    esac
    return 1
}

i=1
while [ $i -le $# ]; do
    arg="${!i}"
    if [ "$arg" = "--release" ]; then
        RELEASE=1
    elif [ "$arg" = "--test" ]; then
        TEST=1
    elif [ "$arg" = "--test-quick" ]; then
        TEST_QUICK=1
    elif [ "$arg" = "--benchmark-road-chunks" ]; then
        ROAD_CHUNK_BENCHMARK=1
        RELEASE=1
    elif [ "$arg" = "--benchmark-road-chunk-upload" ]; then
        ROAD_CHUNK_UPLOAD_BENCHMARK=1
        RELEASE=1
    elif [ "$arg" = "--benchmark-stream" ]; then
        STREAM_BENCHMARK=1
        RELEASE=1
    elif [ "$arg" = "--replay-road-terrain" ] || [ "$arg" = "--replay-road-terrain-headless" ]; then
        GAMEPLAY_ROAD_PROFILE_MODE="windowed"
        if [ "$arg" = "--replay-road-terrain-headless" ]; then
            GAMEPLAY_ROAD_PROFILE_MODE="headless"
        fi
        export METRUM_GAMEPLAY_BENCHMARK_MATRIX="terrain"
        RELEASE=1
    elif [ "$arg" = "--replay-road-attempts" ]; then
        next_index=$((i + 1))
        if [ $next_index -gt $# ]; then
            echo "Error: --replay-road-attempts needs a debug dump path." >&2
            exit 2
        fi
        ROAD_REPLAY_DUMP="${!next_index}"
        if [ ! -f "$ROAD_REPLAY_DUMP" ]; then
            echo "Error: debug dump '$ROAD_REPLAY_DUMP' not found." >&2
            exit 2
        fi
        # Godot runs from another directory, so pass an absolute path.
        ROAD_REPLAY_DUMP="$(cd "$(dirname "$ROAD_REPLAY_DUMP")" && pwd)/$(basename "$ROAD_REPLAY_DUMP")"
        i=$((i + 1))
    elif [ "$arg" = "--gpu-profile" ]; then
        GAMEPLAY_ROAD_GPU_PROFILE=1
    elif [ "$arg" = "--profile-gameplay-roads" ]; then
        GAMEPLAY_ROAD_PROFILE_MODE="windowed"
        GAMEPLAY_ROAD_USE_PROFILER=1
        RELEASE=1
    elif [ "$arg" = "--profile-gameplay-roads-headless" ]; then
        GAMEPLAY_ROAD_PROFILE_MODE="headless"
        GAMEPLAY_ROAD_USE_PROFILER=1
        RELEASE=1
    elif [ "$arg" = "--benchmark-gameplay-roads" ]; then
        GAMEPLAY_ROAD_PROFILE_MODE="windowed"
        RELEASE=1
    elif [ "$arg" = "--benchmark-gameplay-roads-headless" ]; then
        GAMEPLAY_ROAD_PROFILE_MODE="headless"
        RELEASE=1
    elif [[ "$arg" == --visuals=* ]]; then
        VISUAL_DEBUG=1
        VISUAL_DEBUG_MODE="${arg#--visuals=}"
    elif [ "$arg" = "--visuals" ]; then
        VISUAL_DEBUG=1
        next_index=$((i + 1))
        if [ $next_index -le $# ]; then
            next_arg="${!next_index}"
            if [[ "$next_arg" != --* ]]; then
                VISUAL_DEBUG_MODE="$next_arg"
                i=$((i + 1))
            fi
        fi
    elif [ "$arg" = "--debug-sim" ]; then
        DEBUG_SIM=1
    elif [ "$arg" = "--headless" ]; then
        GODOT_ENGINE_ARGS+=("$arg")
    elif [ "$arg" = "--quit-after" ]; then
        GODOT_ENGINE_ARGS+=("$arg")
        next_index=$((i + 1))
        if [ $next_index -le $# ]; then
            GODOT_ENGINE_ARGS+=("${!next_index}")
            i=$((i + 1))
        fi
    elif [[ "$arg" == --quit-after=* ]]; then
        GODOT_ENGINE_ARGS+=("$arg")
    elif [ "$arg" = "--display-driver" ] || [[ "$arg" == --display-driver=* ]]; then
        if [ "$arg" = "--display-driver" ]; then
            next_index=$((i + 1))
            DISPLAY_DRIVER="${!next_index:-}"
            i=$((i + 1))
        else
            DISPLAY_DRIVER="${arg#--display-driver=}"
        fi
        if [ -z "$DISPLAY_DRIVER" ]; then
            echo "Error: --display-driver needs a driver name (x11 or wayland)." >&2
            exit 2
        fi
        GODOT_ENGINE_ARGS+=(--display-driver "$DISPLAY_DRIVER")
    elif [ "$arg" = "--debug-traffic" ]; then
        DEBUG_TRAFFIC=1
    elif [ "$arg" = "--pedestrian-vat-debug" ]; then
        next_index=$((i + 1))
        if [ $next_index -le $# ]; then
            PEDESTRIAN_VAT_DEBUG_MODE="${!next_index}"
            i=$((i + 1))
        else
            PEDESTRIAN_VAT_DEBUG_MODE="rest"
        fi
    elif [[ "$arg" == --pedestrian-vat-debug=* ]]; then
        PEDESTRIAN_VAT_DEBUG_MODE="${arg#--pedestrian-vat-debug=}"
    elif [ "$arg" = "--debug-world-editor" ]; then
        DEBUG=1
        DEBUG_CATEGORY="world-editor"
    elif [ "$arg" = "--debug" ]; then
        next_index=$((i + 1))
        if [ $next_index -le $# ]; then
            next_arg="${!next_index}"
            if [[ "$next_arg" != --* ]]; then
                if [ "$next_arg" = "traffic" ]; then
                    DEBUG_TRAFFIC=1
                elif [ "$next_arg" = "site-grading" ] || [ "$next_arg" = "building-site-grading" ]; then
                    DEBUG=1
                    DEBUG_BUILDINGS=1
                    DEBUG_CATEGORY="road"
                elif [ "$next_arg" = "buildings" ] || [ "$next_arg" = "building-sites" ]; then
                    DEBUG=1
                    DEBUG_BUILDINGS=1
                    DEBUG_CATEGORY="buildings"
                elif [ "$next_arg" = "visuals" ] || [ "$next_arg" = "visual" ]; then
                    VISUAL_DEBUG=1
                    mode_index=$((i + 2))
                    if [ $mode_index -le $# ]; then
                        mode_arg="${!mode_index}"
                        if [[ "$mode_arg" != --* ]]; then
                            VISUAL_DEBUG_MODE="$mode_arg"
                            i=$((i + 1))
                        fi
                    fi
                elif [[ "$next_arg" == visuals=* ]] || [[ "$next_arg" == visual=* ]]; then
                    VISUAL_DEBUG=1
                    VISUAL_DEBUG_MODE="${next_arg#visuals=}"
                    VISUAL_DEBUG_MODE="${VISUAL_DEBUG_MODE#visual=}"
                elif [ "$next_arg" = "terrain-visual" ]; then
                    DEBUG=1
                    if [ -z "$DEBUG_CATEGORY" ]; then
                        DEBUG_CATEGORY="terrain"
                    fi
                    TERRAIN_VISUAL_DEBUG=1
                    mode_index=$((i + 2))
                    if [ $mode_index -le $# ]; then
                        mode_arg="${!mode_index}"
                        if [[ "$mode_arg" != --* ]]; then
                            TERRAIN_VISUAL_DEBUG_MODE="$mode_arg"
                            i=$((i + 1))
                        fi
                    fi
                elif [[ "$next_arg" == terrain-visual=* ]]; then
                    DEBUG=1
                    if [ -z "$DEBUG_CATEGORY" ]; then
                        DEBUG_CATEGORY="terrain"
                    fi
                    TERRAIN_VISUAL_DEBUG=1
                    TERRAIN_VISUAL_DEBUG_MODE="${next_arg#terrain-visual=}"
                else
                    DEBUG=1
                    DEBUG_CATEGORY="$next_arg"
                fi
                i=$((i + 1))
            else
                DEBUG=1
            fi
        else
            DEBUG=1
        fi
    elif [[ "$arg" == -* ]] && ! is_game_user_arg "$arg"; then
        echo "Error: unknown option '$arg'; ./run.sh --help lists the options. Nothing was built." >&2
        exit 2
    else
        GODOT_ARGS+=("$arg")
    fi
    i=$((i + 1))
done

if [ "$GAMEPLAY_ROAD_GPU_PROFILE" -eq 1 ] && [ "$GAMEPLAY_ROAD_PROFILE_MODE" != "windowed" ]; then
    echo "Error: --gpu-profile requires a windowed gameplay road workload (for example --benchmark-gameplay-roads)." >&2
    exit 2
fi

if [ $TEST -eq 1 ] || [ $TEST_QUICK -eq 1 ]; then
    if [ $TEST -eq 1 ] && [ $TEST_QUICK -eq 1 ]; then
        echo "Error: --test and --test-quick exclude each other." >&2
        exit 2
    fi
    if ! require_cargo_nextest; then
        exit 2
    fi
    # The Godot stages read the art; without it they would fail only after the whole build.
    if [ $TEST -eq 1 ] && [ ! -f "${METRUM_VEGETATION_PACK:-}/vegetation.toml" ]; then
        echo "Error: --test needs a vegetation pack, and METRUM_VEGETATION_PACK" \
            "${METRUM_VEGETATION_PACK:+($METRUM_VEGETATION_PACK) }names none." >&2
        echo "Set it to a pack folder, or put the pack in $VEGETATION_PACK_HOME (docs/terrain.md, VEG-54)." >&2
        exit 2
    fi
fi

# Rust tests read bundled packs and Godot imports the assets, so fetch them before either.
ensure_lfs_assets
lfs_status=$?
if [ $lfs_status -ne 0 ]; then
    exit $lfs_status
fi

# Quick mode builds and runs only the library tests: no dev library, bench check or Godot.
if [ $TEST_QUICK -eq 1 ]; then
    echo "Quick tests: library tests without the slow scenarios of the nextest profile 'quick'."
    echo "An iteration aid, never a gate: run ./run.sh --test before landing."
    cd "$PROJECT_ROOT/rust" || exit 1
    RAYON_NUM_THREADS=2 cargo nextest run --profile quick --lib
    exit $?
fi

case "$VISUAL_DEBUG_MODE" in
    raw|albedo)
        VISUAL_DEBUG_MODE="raw"
        ;;
    macro|mid|micro|fades|fade|visibility|material|composite|height|mask|grass-mask|luminance|luma|brightness|footprint|footprints)
        ;;
    "")
        VISUAL_DEBUG_MODE="material"
        ;;
    *)
        echo "Error: unknown visual debug mode '$VISUAL_DEBUG_MODE'." >&2
        echo "Valid modes: raw, macro, mid, micro, fades, material, height, mask, luminance, footprint" >&2
        exit 2
        ;;
esac

if [ "$VISUAL_DEBUG_MODE" = "fade" ] || [ "$VISUAL_DEBUG_MODE" = "visibility" ]; then
    VISUAL_DEBUG_MODE="fades"
elif [ "$VISUAL_DEBUG_MODE" = "composite" ]; then
    VISUAL_DEBUG_MODE="material"
elif [ "$VISUAL_DEBUG_MODE" = "grass-mask" ]; then
    VISUAL_DEBUG_MODE="mask"
elif [ "$VISUAL_DEBUG_MODE" = "luma" ] || [ "$VISUAL_DEBUG_MODE" = "brightness" ]; then
    VISUAL_DEBUG_MODE="luminance"
elif [ "$VISUAL_DEBUG_MODE" = "footprints" ]; then
    VISUAL_DEBUG_MODE="footprint"
fi

case "$TERRAIN_VISUAL_DEBUG_MODE" in
    patch|patches)
        TERRAIN_VISUAL_DEBUG_MODE="patch"
        ;;
    lod|lods)
        TERRAIN_VISUAL_DEBUG_MODE="lod"
        ;;
    height|relief|shore)
        ;;
    shoreline)
        TERRAIN_VISUAL_DEBUG_MODE="shore"
        ;;
    water|depth|water-depth)
        TERRAIN_VISUAL_DEBUG_MODE="water-depth"
        ;;
    water-lod|water-patch|water-material|water-mat|material-water)
        if [ "$TERRAIN_VISUAL_DEBUG_MODE" = "water-mat" ] || [ "$TERRAIN_VISUAL_DEBUG_MODE" = "material-water" ]; then
            TERRAIN_VISUAL_DEBUG_MODE="water-material"
        fi
        ;;
    lighting|light|sun)
        TERRAIN_VISUAL_DEBUG_MODE="lighting"
        ;;
    "")
        TERRAIN_VISUAL_DEBUG_MODE="patch"
        ;;
    *)
        echo "Error: unknown terrain visual debug mode '$TERRAIN_VISUAL_DEBUG_MODE'." >&2
        echo "Valid modes: patch, lod, height, relief, shore, water-depth, water-lod, water-patch, water-material, lighting" >&2
        exit 2
        ;;
esac

case "$PEDESTRIAN_VAT_DEBUG_MODE" in
    rest|uv|offsets|off|"")
        ;;
    offset)
        PEDESTRIAN_VAT_DEBUG_MODE="offsets"
        ;;
    *)
        echo "Error: unknown pedestrian VAT debug mode '$PEDESTRIAN_VAT_DEBUG_MODE'." >&2
        echo "Valid modes: rest, uv, offsets, off" >&2
        exit 2
        ;;
esac

if [ "$DEBUG_CATEGORY" = "road-geometry" ]; then
    echo "Error: --debug road-geometry was removed. Use --debug road." >&2
    exit 2
fi

if [ -z "${METRUM_CRASH_LOG_DIR:-}" ]; then
    export METRUM_CRASH_LOG_DIR="$PROJECT_ROOT/logs"
fi

if [ -n "$GAMEPLAY_ROAD_PROFILE_MODE" ] && [ -z "${METRUM_CRASH_DIAGNOSTICS+x}" ]; then
    export METRUM_CRASH_DIAGNOSTICS=0
fi

if [ $RELEASE -eq 1 ] && [ -z "${METRUM_CRASH_DIAGNOSTICS+x}" ]; then
    export METRUM_CRASH_DIAGNOSTICS=1
fi

# A developer playing the release build benefits from an all-thread core after a fatal stall.
# Automated modes must report their own failure and debugger/package launches do not enter here.
INTERACTIVE_RELEASE=0
if [ $RELEASE -eq 1 ] && [ $TEST -eq 0 ] && \
   [ $ROAD_CHUNK_BENCHMARK -eq 0 ] && [ $ROAD_CHUNK_UPLOAD_BENCHMARK -eq 0 ] && \
   [ $STREAM_BENCHMARK -eq 0 ] && [ -z "$GAMEPLAY_ROAD_PROFILE_MODE" ] && [ -z "$ROAD_REPLAY_DUMP" ]; then
    INTERACTIVE_RELEASE=1
    for engine_arg in "${GODOT_ENGINE_ARGS[@]}"; do
        case "$engine_arg" in
            --headless|--quit-after|--quit-after=*)
                INTERACTIVE_RELEASE=0
                ;;
        esac
    done
fi
if [ $INTERACTIVE_RELEASE -eq 1 ] && \
   [ -n "${METRUM_CRASH_DIAGNOSTICS:-}" ] && [ "${METRUM_CRASH_DIAGNOSTICS}" != "0" ] && \
   [ -z "${METRUM_HANG_ABORT+x}" ]; then
    export METRUM_HANG_ABORT=1
fi

if [ -n "${METRUM_CRASH_DIAGNOSTICS:-}" ] && [ "${METRUM_CRASH_DIAGNOSTICS}" != "0" ]; then
    mkdir -p "$METRUM_CRASH_LOG_DIR"
    echo "Crash diagnostics enabled (panic/hang dumps go to $METRUM_CRASH_LOG_DIR)"
    if [ "${METRUM_HANG_ABORT:-0}" != "0" ]; then
        echo "Hang abort enabled (the first watchdog dump is followed by SIGABRT for a core dump)"
    fi
fi

if [ $DEBUG -eq 0 ] && [ -n "${METRUM_DEBUG_FILTER:-}" ]; then
    DEBUG=1
    DEBUG_CATEGORY="$METRUM_DEBUG_FILTER"
fi

if [ $DEBUG -eq 1 ]; then
    export METRUM_DEBUG=1
    if [ -n "$DEBUG_CATEGORY" ]; then
        if [ "$DEBUG_CATEGORY" = "road" ]; then
            export METRUM_DEBUG_FILTER="road"
            export METRUM_DEBUG_ROAD_GEOMETRY_DUMP=1
        else
            export METRUM_DEBUG_FILTER="$DEBUG_CATEGORY"
        fi
        echo "Debug logging enabled for category '$DEBUG_CATEGORY' (output goes to stdout)"
        if [ "$DEBUG_CATEGORY" = "road" ]; then
            echo "  Road placement timing summaries enabled."
            echo "  After each committed road refresh: [DEBUG:road] ROAD_GEOMETRY_DUMP_BEGIN ... ROAD_GEOMETRY_DUMP_END"
            echo "  Includes edge geometry, node class/throat diagnostics, compiled loops, and source/visual terrain samples."
            echo "  Also prints terrain/water patch clip, mesh, baseline water diagnostics, and authored fill contributors for road-touched patches."
            echo "  Set METRUM_DEBUG_SURFACE=1 to add the compiled road-surface overlay."
        elif [ "$DEBUG_CATEGORY" = "terrain" ]; then
            export METRUM_DEBUG_TERRAIN=1
            echo "  Terrain flight diagnostics enabled: [DEBUG:terrain] summaries every 0.5 s"
            echo "  Includes resident patch counts, desired bounds, cull distance, and terrain/water timing."
        elif [ "$DEBUG_CATEGORY" = "terrain-verbose" ]; then
            export METRUM_DEBUG_TERRAIN=1
            export METRUM_DEBUG_TERRAIN_VERBOSE=1
            echo "  Terrain flight diagnostics enabled: summaries + residency-change logs."
        elif [ "$DEBUG_CATEGORY" = "terrain-full" ]; then
            export METRUM_DEBUG_TERRAIN=1
            export METRUM_DEBUG_TERRAIN_FORCE_FULL_WORLD=1
            echo "  Terrain flight diagnostics enabled with forced full-world terrain/water residency."
            echo "  Use this to compare steady-state full-map cost against camera-driven patch churn."
        elif [ "$DEBUG_CATEGORY" = "terrain-lod1" ]; then
            export METRUM_DEBUG_TERRAIN=1
            export METRUM_DEBUG_TERRAIN_FORCE_LOD1=1
            echo "  Terrain flight diagnostics enabled with all resident terrain/water meshes forced to LOD1."
            echo "  Use this to isolate mesh LOD stitching from material/texture issues."
        elif [ "$DEBUG_CATEGORY" = "terrain-full-lod1" ]; then
            export METRUM_DEBUG_TERRAIN=1
            export METRUM_DEBUG_TERRAIN_FORCE_FULL_WORLD=1
            export METRUM_DEBUG_TERRAIN_FORCE_LOD1=1
            echo "  Terrain flight diagnostics enabled with full-world residency and forced LOD1 meshes."
            echo "  Use this to reproduce seam artifacts without camera residency or LOD churn."
        elif [ "$DEBUG_CATEGORY" = "perf" ]; then
            export METRUM_DEBUG_PERF=1
            echo "  Frame CPU perf diagnostics enabled: [DEBUG:perf] summaries every 0.5 s"
            echo "  Reports total renderer CPU per completed frame plus per-renderer averages/maxes."
        elif [ "$DEBUG_CATEGORY" = "buildings" ]; then
            DEBUG_BUILDINGS=1
            echo "  Building diagnostics enabled: [DEBUG:buildings]."
        fi
    else
        echo "Debug logging enabled (output goes to stdout)"
    fi
fi
if [ $DEBUG_TRAFFIC -eq 1 ]; then
    export METRUM_DEBUG_TRAFFIC=1
    echo "Traffic/routing + road-network debug logging enabled (output goes to stdout as [DEBUG:traffic])"
    echo "  Per road placement: [ROAD] split details"
    echo "  After CCH rebuild:  [ROAD_NET] connectivity report (1 line if OK, component list if disconnected)"
    echo "  Visual overlay: car lane/connector debug auto-enabled; press P to toggle."
    echo "  Junction logs: [JUNCTION_ENTER], [JUNCTION_EXIT], [JUNCTION_WAIT], [JUNCTION_MISSING_CONN]"
fi
if [ -n "$PEDESTRIAN_VAT_DEBUG_MODE" ]; then
    export METRUM_DEBUG_PEDESTRIAN_VAT="$PEDESTRIAN_VAT_DEBUG_MODE"
    echo "Pedestrian VAT visual debug enabled: '$PEDESTRIAN_VAT_DEBUG_MODE'"
    echo "  rest disables animation/VAT offsets; rigid sliding is expected."
    echo "  uv colors vertex-id UVs; off/offset shows VAT offset magnitude while applying offsets."
    echo "  Use no --pedestrian-vat-debug flag for normal animated character colors."
fi
if [ $DEBUG_SIM -eq 1 ]; then
    export METRUM_DEBUG_SIM=1
    echo "Simulation console debug enabled (hourly summaries go to stdout)"
fi
if [ $DEBUG_BUILDINGS -eq 1 ]; then
    export METRUM_DEBUG_BUILDINGS=1
    if [ "$DEBUG_CATEGORY" != "buildings" ]; then
        echo "Building diagnostics enabled: [DEBUG:buildings]."
    fi
fi
if [ $VISUAL_DEBUG -eq 1 ]; then
    export METRUM_DEBUG_TERRAIN_GRASS="$VISUAL_DEBUG_MODE"
    echo "Terrain grass visual debug enabled: '$VISUAL_DEBUG_MODE'"
    echo "  Modes:"
    echo "    raw      Direct Grass002 albedo at terrain UV scale"
    echo "    macro    Large stochastic grass layer"
    echo "    mid      Mid-distance stochastic layer"
    echo "    micro    Close-up grass layer"
    echo "    fades    RGB = macro/mid/micro visibility"
    echo "    material Grass material composite before hillshade/contours"
    echo "    height   Grass002 height map"
    echo "    mask     Where grass detail is allowed"
    echo "    luminance Base/macro/mid/micro/final brightness bands"
    echo "    footprint RGB = footprint, micro visibility, grass mask"
fi
if [ $TERRAIN_VISUAL_DEBUG -eq 1 ]; then
    export METRUM_DEBUG_TERRAIN=1
    export METRUM_DEBUG_TERRAIN_VISUAL="$TERRAIN_VISUAL_DEBUG_MODE"
    echo "Terrain/water visual debug enabled: '$TERRAIN_VISUAL_DEBUG_MODE'"
    echo "  Modes:"
    echo "    patch       Terrain patch identity colors with patch borders"
    echo "    lod         Terrain mesh LOD colors with patch borders"
    echo "    height      Terrain height field"
    echo "    relief      Local terrain relief"
    echo "    shore       Terrain-side shore mask from water depth"
    echo "    water-depth Water depth field on terrain and water"
    echo "    water-lod   Water mesh LOD colors"
    echo "    water-patch Water patch identity colors"
    echo "    water-material Water material bands: tint, alpha, Fresnel, foam, normals"
    echo "    lighting    Sun-facing strength, cascade bands, and water specular mask"
fi

cd "$PROJECT_ROOT/rust"
if ! require_command cargo; then
    exit 2
fi
if [ $TEST -eq 1 ] && ! build_gate_targets; then
    exit 1
fi
if [ $TEST -eq 1 ] && [ $RELEASE -eq 0 ]; then
    # The gate's Godot stages load the library the test build just made.
    LIB="$gate_library"
elif [ $RELEASE -eq 1 ]; then
    echo "Building Rust library..."
    if ! cargo build --release; then
        echo "Rust build failed!"
        exit 1
    fi
    LIB="target/release/libmetrum_rise.$METRUM_LIBRARY_SUFFIX"
else
    echo "Building Rust library..."
    if ! cargo build; then
        echo "Rust build failed!"
        exit 1
    fi
    LIB="target/debug/libmetrum_rise.$METRUM_LIBRARY_SUFFIX"
fi

echo "Deploying library..."
if ! deploy_native_library "$LIB" "$GODOT_DIR/bin/libmetrum_rise.$METRUM_LIBRARY_SUFFIX"; then
    exit 1
fi

echo "Registering GDExtension..."
if ! mkdir -p "$GODOT_DIR/.godot" || \
   ! printf 'res://bin/metrum_rise.gdextension\n' > "$GODOT_DIR/.godot/extension_list.cfg"; then
    echo "Error: could not register the GDExtension with Godot." >&2
    exit 1
fi
if ! require_command godot; then
    exit 2
fi

if ! repair_godot_import_cache_if_needed; then
    exit 1
fi

if [ -n "$GAMEPLAY_ROAD_PROFILE_MODE" ]; then
    if [ "$GAMEPLAY_ROAD_USE_PROFILER" -eq 1 ] && ! command -v samply >/dev/null 2>&1; then
        echo "Error: samply is not installed or not on PATH." >&2
        exit 2
    fi
    # perf_event_paranoid is a Linux perf permission gate; macOS Samply does not use it.
    if [ "$METRUM_PLATFORM" = "linux" ] && [ "$GAMEPLAY_ROAD_USE_PROFILER" -eq 1 ] && [ -r /proc/sys/kernel/perf_event_paranoid ]; then
        PERF_EVENT_PARANOID="$(< /proc/sys/kernel/perf_event_paranoid)"
        if [ "$PERF_EVENT_PARANOID" -gt 1 ]; then
            echo "Error: kernel.perf_event_paranoid=$PERF_EVENT_PARANOID; Samply needs 1 or lower." >&2
            exit 2
        fi
    fi

    GAMEPLAY_RESULTS_DIR="${METRUM_GAMEPLAY_BENCHMARK_OUTPUT_DIR:-$PROJECT_ROOT/benchmark-results}"
    GAMEPLAY_RUN_ID="${METRUM_GAMEPLAY_BENCHMARK_RUN_ID:-$(date -u +%Y%m%dT%H%M%SZ)}"
    GAMEPLAY_BASE="$GAMEPLAY_RESULTS_DIR/gameplay-roads-$GAMEPLAY_ROAD_PROFILE_MODE-$GAMEPLAY_RUN_ID"
    GAMEPLAY_PROFILE_PATH="${METRUM_GAMEPLAY_BENCHMARK_PROFILE_PATH:-$GAMEPLAY_BASE.profile.json.gz}"
    GAMEPLAY_SYMBOLS_PATH="${GAMEPLAY_PROFILE_PATH%.gz}.syms.json"
    GAMEPLAY_METRICS_PATH="${METRUM_GAMEPLAY_BENCHMARK_METRICS_PATH:-$GAMEPLAY_BASE.metrics.json}"
    GAMEPLAY_LOG_PATH="${METRUM_GAMEPLAY_BENCHMARK_LOG_PATH:-$GAMEPLAY_BASE.godot.log}"
    GAMEPLAY_WORLD_PATH="${METRUM_GAMEPLAY_BENCHMARK_WORLD_PATH:-$PROJECT_ROOT/godot/bootstrap/worlds/kuopio_18432m_8m.sqlite}"
    GAMEPLAY_SAMPLE_RATE="${METRUM_GAMEPLAY_BENCHMARK_SAMPLE_RATE:-1000}"

    if [ "${METRUM_GAMEPLAY_BENCHMARK_MATRIX:-paired}" != "paired" ] && \
       [ "${METRUM_GAMEPLAY_BENCHMARK_MATRIX:-paired}" != "scaling" ] && \
       [ "${METRUM_GAMEPLAY_BENCHMARK_MATRIX:-paired}" != "interaction" ] && \
       [ "${METRUM_GAMEPLAY_BENCHMARK_MATRIX:-paired}" != "saved" ] && \
       [ "${METRUM_GAMEPLAY_BENCHMARK_MATRIX:-paired}" != "terrain" ] && \
       [ "${METRUM_GAMEPLAY_BENCHMARK_MATRIX:-paired}" != "preview" ] && \
       [ ! -f "$GAMEPLAY_WORLD_PATH" ]; then
        echo "Error: Kuopio world definition not found at $GAMEPLAY_WORLD_PATH" >&2
        exit 2
    fi
    mkdir -p "$GAMEPLAY_RESULTS_DIR" "$(dirname "$GAMEPLAY_PROFILE_PATH")" "$(dirname "$GAMEPLAY_METRICS_PATH")" "$(dirname "$GAMEPLAY_LOG_PATH")"
    export METRUM_GAMEPLAY_BENCHMARK_MODE="$GAMEPLAY_ROAD_PROFILE_MODE"
    export METRUM_GAMEPLAY_BENCHMARK_RUN_ID="$GAMEPLAY_RUN_ID"
    export METRUM_GAMEPLAY_BENCHMARK_WORLD_PATH="$GAMEPLAY_WORLD_PATH"
    export METRUM_GAMEPLAY_BENCHMARK_METRICS_PATH="$GAMEPLAY_METRICS_PATH"
    export METRUM_GAMEPLAY_BENCHMARK_PROFILED="$((GAMEPLAY_ROAD_USE_PROFILER || GAMEPLAY_ROAD_GPU_PROFILE))"
    export METRUM_GAMEPLAY_BENCHMARK_GPU_PROFILED="$GAMEPLAY_ROAD_GPU_PROFILE"
    export METRUM_GAMEPLAY_BENCHMARK_GIT_REVISION="$(git -C "$PROJECT_ROOT" rev-parse HEAD)"
    export METRUM_GAMEPLAY_BENCHMARK_GIT_DIRTY="$(git -C "$PROJECT_ROOT" status --porcelain --untracked-files=no | wc -l)"
    if ! GAMEPLAY_DIFF_SHA256="$(set -o pipefail; git -C "$PROJECT_ROOT" diff --binary HEAD | hash_stdin)"; then
        echo "Error: could not hash the benchmark working-tree diff." >&2
        exit 1
    fi
    export METRUM_GAMEPLAY_BENCHMARK_DIFF_SHA256="$GAMEPLAY_DIFF_SHA256"
    # Never let an old success document authorize this run, or overwrite a saved capture.
    if [ -e "$GAMEPLAY_METRICS_PATH" ] || [ -e "$GAMEPLAY_LOG_PATH" ] || \
       { [ "$GAMEPLAY_ROAD_USE_PROFILER" -eq 1 ] && [ -e "$GAMEPLAY_PROFILE_PATH" ]; }; then
        echo "Error: benchmark output already exists; choose a new METRUM_GAMEPLAY_BENCHMARK_RUN_ID." >&2
        exit 2
    fi

    echo "Running deterministic $GAMEPLAY_ROAD_PROFILE_MODE gameplay road workload (cpu_profile=$GAMEPLAY_ROAD_USE_PROFILER gpu_profile=$GAMEPLAY_ROAD_GPU_PROFILE)..."
    echo "  Matrix:  ${METRUM_GAMEPLAY_BENCHMARK_MATRIX:-paired}"
    if [ "$GAMEPLAY_ROAD_USE_PROFILER" -eq 1 ]; then
        echo "  Profile: $GAMEPLAY_PROFILE_PATH"
    fi
    echo "  Metrics: $GAMEPLAY_METRICS_PATH"
    echo "  Log:     $GAMEPLAY_LOG_PATH"
    # An isolated profile (`TOOLS-19`) with the checkout's city packs (`TOOLS-57`): the workload's
    # buildings are the test cities', never the player's packs.
    create_isolated_godot_profile checkout || exit 1
    cd "$GODOT_DIR"
    GAMEPLAY_COMMAND=(godot --path "$asset_test_project" --log-file "$GAMEPLAY_LOG_PATH")
    if [ "$GAMEPLAY_ROAD_PROFILE_MODE" = "headless" ]; then
        GAMEPLAY_COMMAND+=(--headless)
    else
        GAMEPLAY_COMMAND+=(--windowed --resolution 1920x1080 --display-driver "${DISPLAY_DRIVER:-x11}")
    fi
    if [ "$GAMEPLAY_ROAD_GPU_PROFILE" -eq 1 ]; then
        GAMEPLAY_COMMAND+=(--gpu-profile)
    fi
    GAMEPLAY_COMMAND+=(-- --gameplay-road-benchmark)
    if [ "$GAMEPLAY_ROAD_USE_PROFILER" -eq 1 ]; then
        samply record --rate "$GAMEPLAY_SAMPLE_RATE" --save-only --unstable-presymbolicate \
            --profile-name "Metrum Rise gameplay roads ($GAMEPLAY_ROAD_PROFILE_MODE)" \
            --output "$GAMEPLAY_PROFILE_PATH" "${GAMEPLAY_COMMAND[@]}"
    else
        "${GAMEPLAY_COMMAND[@]}"
    fi
    PROFILE_STATUS=$?
    rm -rf "$asset_test_profile"
    if [ $PROFILE_STATUS -eq 0 ] && [ "$GAMEPLAY_ROAD_USE_PROFILER" -eq 1 ]; then
        if [ ! -s "$GAMEPLAY_PROFILE_PATH" ] || ! gzip -t "$GAMEPLAY_PROFILE_PATH" 2>/dev/null; then
            echo "Error: Samply did not produce a readable profile at $GAMEPLAY_PROFILE_PATH" >&2
            PROFILE_STATUS=1
        elif [ ! -s "$GAMEPLAY_SYMBOLS_PATH" ]; then
            echo "Error: Samply did not produce symbol data at $GAMEPLAY_SYMBOLS_PATH" >&2
            PROFILE_STATUS=1
        fi
    fi
    if [ "${METRUM_GAMEPLAY_BENCHMARK_MATRIX:-paired}" = "terrain" ]; then
        if [ -s "$GAMEPLAY_METRICS_PATH" ]; then
            python3 "$PROJECT_ROOT/tools/road_terrain_replay.py" --report "$GAMEPLAY_METRICS_PATH" \
                --output "$GAMEPLAY_BASE.terrain-audit.json"
            TERRAIN_AUDIT_STATUS=$?
            if [ $PROFILE_STATUS -eq 0 ]; then
                PROFILE_STATUS=$TERRAIN_AUDIT_STATUS
            fi
        else
            echo "Error: terrain replay produced no capture." >&2
            PROFILE_STATUS=1
        fi
    elif [ $PROFILE_STATUS -eq 0 ]; then
        if ! python3 "$PROJECT_ROOT/tools/road_benchmark_report.py" --validate "$GAMEPLAY_METRICS_PATH"; then
            echo "Error: gameplay benchmark did not produce a complete valid capture." >&2
            PROFILE_STATUS=1
        fi
    fi
    echo "Gameplay road benchmark finished with status $PROFILE_STATUS."
    exit $PROFILE_STATUS
fi

if [ $STREAM_BENCHMARK -eq 1 ]; then
    stream_args=(run --label "${METRUM_STREAM_LABEL:-stream-$(date -u +%Y%m%dT%H%M%SZ)}"
        --out "${METRUM_STREAM_OUT:-$PROJECT_ROOT/benchmark-results}" --godot-dir "$GODOT_DIR")
    [ -n "${METRUM_STREAM_SAVE:-}" ] && stream_args+=(--save "$METRUM_STREAM_SAVE")
    [ "${METRUM_STREAM_DETAIL:-0}" = 1 ] && stream_args+=(--detail)
    [ -n "$DISPLAY_DRIVER" ] && stream_args+=(--display-driver "$DISPLAY_DRIVER")
    exec python3 "$PROJECT_ROOT/tools/stream_benchmark.py" "${stream_args[@]}"
fi

if [ $ROAD_CHUNK_UPLOAD_BENCHMARK -eq 1 ]; then
    echo "Running deterministic Godot road-chunk upload benchmark..."
    run_road_chunk_upload_benchmark
    exit $?
fi

if [ $ROAD_CHUNK_BENCHMARK -eq 1 ]; then
    echo "Running deterministic Rust road-chunk benchmark..."
    if ! cargo bench -p metrum_rise_checks --bench road_chunk_benchmark; then
        echo "Rust road-chunk benchmark failed!"
        exit 1
    fi
    echo "Running deterministic Godot road-chunk upload benchmark..."
    run_road_chunk_upload_benchmark
    exit $?
fi

if [ -n "$ROAD_REPLAY_DUMP" ]; then
    # The player's installed packs, read before the isolated profile replaces XDG_DATA_HOME.
    road_replay_packs="$(player_mods_dir)"
    road_replay_packs="${METRUM_ROAD_REPLAY_PACKS:-$road_replay_packs}"
    # The replay loads the save and edits only that loaded copy; the profile is thrown away.
    create_isolated_godot_profile || exit 1
    road_replay_command=(godot --headless --path "$asset_test_project"
        --script res://tests/replay_road_attempts.gd -- --dump "$ROAD_REPLAY_DUMP")
    if [ -n "${METRUM_ROAD_REPLAY_SAVE:-}" ]; then
        road_replay_command+=(--save "$METRUM_ROAD_REPLAY_SAVE")
    fi
    if [ -d "$road_replay_packs" ]; then
        road_replay_command+=(--packs "$road_replay_packs")
    else
        echo "No asset packs at $road_replay_packs; replaying without buildings' assets."
    fi
    "${road_replay_command[@]}"
    road_replay_status=$?
    rm -rf "$asset_test_profile"
    exit $road_replay_status
fi

if [ $TEST -eq 1 ]; then
    # build_gate_targets built everything before the library was deployed.
    test_log_dir="$PROJECT_ROOT/logs/test/$(date +%Y%m%d-%H%M%S)-$$"
    if ! mkdir -p "$test_log_dir"; then
        echo "Error: could not create $test_log_dir." >&2
        exit 1
    fi
    echo "Running the Rust unit tests, the integration tests and four Godot chains side by side; logs in $test_log_dir"
    # Background stages ignore SIGINT in a script, so an interrupt stops them explicitly.
    trap 'trap - INT TERM; echo "Interrupted: stopping the test stages." >&2; kill -TERM 0' INT TERM
    test_stage_pids=()
    test_stage_names=()
    stages_start=$(date +%s)
    # The unit tests yield: the two-year towns and the Godot chains run one long test after another
    # and need a full core each, while the many short unit tests fill whatever is left (`CODE-45`).
    start_test_stage rust run_rust_test_stage 10
    start_test_stage rust-checks run_rust_test_stage 0 -p metrum_rise_checks
    start_test_stage godot-vehicle run_godot_chain godot_vehicle_chain
    start_test_stage godot-terrain run_godot_chain godot_terrain_chain
    start_test_stage godot-bridge run_godot_chain godot_bridge_chain
    start_test_stage godot-rendered run_godot_chain godot_rendered_chain
    # Every stage runs to its end, whatever the others do; the report reads their result files.
    for test_stage_pid in "${test_stage_pids[@]}"; do
        wait "$test_stage_pid"
    done
    trap - INT TERM
    report_test_stages $(($(date +%s) - stages_start))
    exit $?
fi

echo "Launching Metrum Rise..."
cd ../godot && godot "${GODOT_ENGINE_ARGS[@]}" -- "${GODOT_ARGS[@]}"

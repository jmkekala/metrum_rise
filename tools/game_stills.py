# SPDX-License-Identifier: GPL-3.0-or-later
"""Stills and the real asset editor through Godot, for `tools/game.py` (`TOOLS-54` round G2,
docs/agent_tools.md "Stills" and "editor").

`stills shoot JOB` builds each side's scenes with its own `metrum-game` (a save is never handed
from one build to the other, `SAVE-14`), asks it for the camera views, and shoots every save of a
side in one Godot launch through the committed capture script
(`godot/scripts/benchmarks/stills_capture.gd`, this tree's copy on every side): an isolated profile
with a copy of the packs, gamescope headless, the P-cores, `.run.lock` then `.timing.lock`
exclusive, the player's profile guarded. `stills sheet` makes the labelled sheets, `INDEX.txt`
and phone JPEGs; `stills diff` counts changed pixels and draws the difference. `editor
validate|export` opens assets of a pack copy in the real asset editor (headless, isolated,
`-- --asset-editor`), lists Validate & export's entries and, exporting, compares the written files
with the copy byte for byte. This file holds no game rule: views come from `metrum-game`, verdicts
from the scene and the editor.
"""

import datetime
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import time

import game
from game import FAIL, NO, OK, Failure, Missing
import godot_isolated

ROOT = game.ROOT
CAPTURE = ROOT / "godot/scripts/benchmarks/stills_capture.gd"
EDITOR = ROOT / "godot/scripts/benchmarks/editor_check.gd"
P_CORES = "0,2,4,6,8,10,12,14"
WEATHER = {"clear": 0, "cumulus": 1, "overcast": 2, "storm": 3}
PANEL = (800, 500)
# A view this far from its target (metres) gets a row of its centre enlarged by the factor.
ENLARGE = [[100.0, 2], [200.0, 4]]
PHONE_SIDE = 1600
# `stills sheet DIR --by images`: panels a plan image is fitted into, and panels to a row.
IMAGE_PANEL = (800, 800)
IMAGE_COLUMNS = 3
LOCKS_TAKEN = "STILLS locks taken at"


# ---------------------------------------------------------------------------------------------
# The job file

def load_job(path):
    """The job file, checked, its paths absolute (relative ones are the file's folder's)."""
    path = Path(path).resolve()
    try:
        job = json.loads(path.read_text())
    except (OSError, ValueError) as error:
        raise Failure(f"{path}: {error}")
    if job.get("v") != 1:
        raise Failure(f"{path}: stills job version {job.get('v')} (this tool reads 1)")
    base = path.parent

    def at(value):
        value = Path(os.path.expandvars(str(value)))
        return value if value.is_absolute() else (base / value).resolve()
    job["file"] = str(path)
    job["name"] = job.get("name") or path.stem
    sides = []
    for side in job.get("sides") or []:
        side = {"tag": side} if isinstance(side, str) else dict(side)
        if "tag" not in side:
            raise Failure(f"{path}: a side needs a build tag ({side})")
        side.setdefault("label", side["tag"])
        sides.append(side)
    if not sides:
        raise Failure(f"{path}: name the builds to shoot: \"sides\": [\"ctl\", \"br\"]")
    if len({s["tag"] for s in sides}) != len(sides):
        raise Failure(f"{path}: sides repeat a tag")
    job["sides"] = sides
    mods = at(job.get("mods", "mods"))
    game.refuse_player_path(mods)
    if not mods.is_dir():
        raise Failure(f"{path}: no pack copy at {mods} (tools/game.py packs copy)")
    job["mods"] = str(mods)
    job["packs"] = job.get("packs") or sorted(p.name for p in mods.iterdir() if (p / "pack.toml").is_file())
    for side in sides:
        # A side's own pack copy (an asset round's packs before and after, one build): its
        # Godot profile holds it, and its scenes read it in place of the job's.
        if "mods" in side:
            side["mods"] = str(at(side["mods"]))
            game.refuse_player_path(side["mods"])
            if not Path(side["mods"]).is_dir():
                raise Failure(f"{path}: no pack copy at {side['mods']} for side {side['tag']}")
        # A side's asset ids in place of the specs' (a removed asset's replacement beside it).
        if not isinstance(side.get("assets", {}), dict):
            raise Failure(f"{path}: a side's assets map ids to ids ({side['tag']})")
    # Environment variables for every `metrum-game` call and Godot launch of the job (a build's
    # switches read at start-up, round X2's capture variants), recorded in `shoot.json`.
    env = job.get("env", {})
    if not isinstance(env, dict) or not all(isinstance(k, str) and isinstance(v, str) for k, v in env.items()):
        raise Failure(f"{path}: env maps variable names to strings")
    weather = job.get("weather", "clear")
    if weather not in WEATHER:
        raise Failure(f"{path}: weather {weather!r}; choose from {', '.join(WEATHER)}")
    if job.get("walls", "textured") not in ("textured", "plain", "both"):
        raise Failure(f"{path}: walls is textured, plain or both")
    names = set()
    for scene in job.get("scenes") or []:
        if not scene.get("name") or scene["name"] in names:
            raise Failure(f"{path}: every scene needs its own name ({scene})")
        names.add(scene["name"])
        if ("spec" in scene) == ("save" in scene):
            raise Failure(f"{path}: scene {scene['name']} names a spec or a save, not both")
        for key in ("spec", "save"):
            if key in scene:
                scene[key] = str(at(scene[key]))
                game.refuse_player_path(scene[key])
        if "packs" in scene:
            # A save's packs for `metrum-game views` (else those of its side file).
            scene["packs"] = [p if p == "test" or p.startswith("test:") else str(at(p)) for p in scene["packs"]]
            for pack in scene["packs"]:
                if not pack.startswith("test"):
                    game.refuse_player_path(pack)
        scene.setdefault("views", job.get("views") or [{"preset": "street,oblique"}])
        scene["views"] = [dict(v, file=str(at(v["file"]))) if "file" in v else v for v in scene["views"]]
        for view in scene["views"]:
            if isinstance(view.get("trial"), dict) and "script" in view["trial"]:
                view["trial"] = dict(view["trial"], script=str(at(view["trial"]["script"])))
            check_trial_view(path, view)
            check_tool_view(path, view)
            check_window_view(path, view)
            check_roundabout_view(path, view)
            check_area_view(path, view)
            check_play_view(path, view)
            check_overlay_view(path, view)
            check_stood_vehicles(path, view)
    if not names:
        raise Failure(f"{path}: no scenes")
    return job


def check_trial_view(path, view):
    """A view with a look the game does not have yet (`trial`: {"script": FILE, ...}, `CIV-07`): a script
    of the round's folder adds its nodes for the shot. A named camera."""
    if "trial" not in view:
        return
    where = f"{path}: view {view.get('name', view)}"
    if "preset" in view or not view.get("name") or not ("eye" in view or "h" in view):
        raise Failure(f"{where}: a view with trial is a named camera (eye and target, or h)")
    trial = view["trial"]
    if not isinstance(trial, dict) or not str(trial.get("script", "")).endswith(".gd"):
        raise Failure(f"{where}: trial is {{\"script\": FILE.gd, ...}}")
    if not Path(trial["script"]).is_file():
        raise Failure(f"{where}: no trial script at {trial['script']}")


def check_roundabout_view(path, view):
    """A view with the Roundabout tool held over a ground point (`roundabout`: [X, Z]): a named
    camera, without the zoning tool's keys or a window."""
    if "roundabout" not in view:
        return
    where = f"{path}: view {view.get('name', view)}"
    if "preset" in view or not view.get("name") or not ("eye" in view or "h" in view):
        raise Failure(f"{where}: a view with roundabout is a named camera (eye and target, or h)")
    if any(key in view for key in ("pointer", "ui", "tooltip", "window")):
        raise Failure(f"{where}: roundabout goes without pointer, ui, tooltip and window")
    point = view["roundabout"]
    if not (isinstance(point, list) and len(point) == 2 and all(isinstance(v, (int, float)) for v in point)):
        raise Failure(f"{where}: roundabout is a ground point [x, z]")


def check_overlay_view(path, view):
    """A view with one of the View menu's map views open (`overlay`: smoke, noise or deposits), the
    interface and its legend with it: a named camera, without a tool or a window."""
    if "overlay" not in view:
        return
    where = f"{path}: view {view.get('name', view)}"
    if "preset" in view or not view.get("name"):
        raise Failure(f"{where}: a view with overlay is a named camera")
    if any(key in view for key in ("pointer", "ui", "tooltip", "window", "roundabout", "area")):
        raise Failure(f"{where}: overlay goes without pointer, ui, tooltip, window, roundabout and area")
    if view["overlay"] not in ("smoke", "noise", "deposits"):
        raise Failure(f"{where}: overlay is smoke, noise or deposits")


def check_area_view(path, view):
    """A view with a work area drawn and not yet closed (`area`: {"building": I, "polygon": [[X, Z], ...]}):
    a named camera, without another tool or a window."""
    if "area" not in view:
        return
    where = f"{path}: view {view.get('name', view)}"
    if "preset" in view or not view.get("name") or not ("eye" in view or "h" in view):
        raise Failure(f"{where}: a view with area is a named camera (eye and target, or h)")
    if any(key in view for key in ("pointer", "ui", "tooltip", "window", "roundabout")):
        raise Failure(f"{where}: area goes without pointer, ui, tooltip, window and roundabout")
    area = view["area"]
    if not isinstance(area, dict) or set(area) != {"building", "polygon"} or type(area["building"]) is not int:
        raise Failure(f"{where}: area is {{\"building\": I, \"polygon\": [[x, z], ...]}}")
    polygon = area["polygon"]
    if not (isinstance(polygon, list) and len(polygon) >= 3 and all(
            isinstance(p, list) and len(p) == 2 and all(isinstance(v, (int, float)) for v in p) for p in polygon)):
        raise Failure(f"{where}: area's polygon is three ground points [x, z] or more")


def check_play_view(path, view):
    """A view taken after the save has been played on for `play` seconds at the game's normal speed,
    after the views before it: what the picture shows of a moving vehicle that no save holds (a
    drawn trailer's angle)."""
    if "play" not in view:
        return
    where = f"{path}: view {view.get('name', view)}"
    if "preset" in view or not view.get("name"):
        raise Failure(f"{where}: a view with play is a named camera")
    seconds = view["play"]
    if isinstance(seconds, bool) or not isinstance(seconds, (int, float)) or not 0 < seconds <= 600:
        raise Failure(f"{where}: play is seconds, more than 0 and at most 600")


def check_stood_vehicles(path, view):
    """A view's `vehicles`: models of the packs stood parked at ground points for the shot, whether or not
    the game draws them: [{"asset": "PACK:ID", "at": [X, Z], "turn": DEGREES, "empty": BOOL, "paint": N,
    "lamps": BITS, "closeup": BOOL}]."""
    if "vehicles" not in view:
        return
    where = f"{path}: view {view.get('name', view)}"
    number = lambda v: isinstance(v, (int, float)) and not isinstance(v, bool)
    if "preset" in view or not view.get("name") or not ("eye" in view or "h" in view):
        raise Failure(f"{where}: a view with vehicles is a named camera (eye and target, or h)")
    if not isinstance(view["vehicles"], list) or not view["vehicles"]:
        raise Failure(f"{where}: vehicles is a list of {{asset, at, turn, empty, paint, lamps, closeup}}")
    for stood in view["vehicles"]:
        at = stood.get("at") if isinstance(stood, dict) else None
        if not (isinstance(at, list) and len(at) == 2 and all(number(v) for v in at)
                and re.fullmatch(r"[^:]+:[^:]+", str(stood.get("asset")))
                and set(stood) <= {"asset", "at", "turn", "empty", "paint", "lamps", "closeup"}
                and number(stood.get("turn", 0)) and isinstance(stood.get("empty", False), bool)
                and isinstance(stood.get("closeup", False), bool)
                and stood.get("paint", 0) in range(64) and stood.get("lamps", 0) in range(128)):
            raise Failure(f"{where}: a vehicle is {{asset: PACK:ID, at: [x, z], turn, empty, paint, lamps, closeup}}, not {stood}")


def check_window_view(path, view):
    """A view's open `window`: a building's inspector ({"building": [X, Z]}, the ground point clicked) or
    a page of the Economy Overview ({"economy": NAME}); a named camera, without the zoning tool's keys."""
    window = view.get("window")
    if window is None:
        return
    where = f"{path}: view {view.get('name', view)}"
    if "preset" in view or not view.get("name") or not ("eye" in view or "h" in view):
        raise Failure(f"{where}: a view with a window is a named camera (eye and target, or h)")
    if any(key in view for key in ("pointer", "ui", "tooltip")):
        raise Failure(f"{where}: a window goes without pointer, ui and tooltip")
    if not isinstance(window, dict) or len(window) != 1:
        raise Failure(f"{where}: window is one of building and economy")
    point = window.get("building")
    if "building" in window and not (isinstance(point, list) and len(point) == 2
                                     and all(isinstance(v, (int, float)) for v in point)):
        raise Failure(f"{where}: window's building is a ground point [x, z]")
    if "economy" in window and window["economy"] not in ("Budget", "Services", "Policy", "Population", "Education"):
        raise Failure(f"{where}: window's economy is Budget, Services, Policy, Population or Education")
    if not {"building", "economy"} & set(window):
        raise Failure(f"{where}: window is one of building and economy")


def check_tool_view(path, view):
    """A view that drives the zoning tool (`pointer`) or shows the interface (`ui`, `tooltip`):
    a named camera as it stands (a preset's views carry no pointer), a control, a value code
    (0 erase, 1 to 9 the land uses, 10 keep empty) and one gesture, the hover's ground point or
    the drag's points (held open at the shot, or committed with `release`); a tooltip names `tool`, `control:N` or `value:N`."""
    if not any(key in view for key in ("pointer", "ui", "tooltip")):
        return
    where = f"{path}: view {view.get('name', view)}"
    if "preset" in view or not view.get("name") or not ("eye" in view or "h" in view):
        raise Failure(f"{where}: a pointer or interface view is a named camera (eye and target, or h)")
    point = lambda p: isinstance(p, list) and len(p) == 2 and all(isinstance(v, (int, float)) for v in p)
    pointer = view.get("pointer")
    if pointer is not None:
        if not isinstance(pointer, dict) or pointer.get("control", "street") not in ("street", "block"):
            raise Failure(f"{where}: pointer is {{control: street|block, value, hover or drag}}")
        if not isinstance(pointer.get("value", 1), int) or not 0 <= pointer.get("value", 1) <= 10:
            raise Failure(f"{where}: the pointer's value is a code from 0 to 10")
        if ("hover" in pointer) == ("drag" in pointer):
            raise Failure(f"{where}: the pointer hovers or drags, one of the two")
        if "hover" in pointer and not point(pointer["hover"]):
            raise Failure(f"{where}: hover is a ground point [x, z]")
        if "drag" in pointer and not (isinstance(pointer["drag"], list) and len(pointer["drag"]) >= 2
                                      and all(point(p) for p in pointer["drag"])):
            raise Failure(f"{where}: drag is two or more ground points [[x, z], ...]")
        if not isinstance(pointer.get("release", False), bool) or ("release" in pointer and "drag" not in pointer):
            raise Failure(f"{where}: release (true or false) ends a drag")
    if not isinstance(view.get("ui", False), bool):
        raise Failure(f"{where}: ui is true or false")
    tooltip = view.get("tooltip")
    if tooltip is not None and not re.fullmatch(r"tool|control:[01]|value:(10|[0-9])", str(tooltip)):
        raise Failure(f"{where}: tooltip is tool, control:N or value:N")


def derived_spec(scene, folder, mods=None, assets=None):
    """The scene's spec with its `world` override (a climb sweep from one spec) and, for a side
    with its own pack copy, every pack inside the job's `mods` (`mods` = (job's, side's)) read
    from the side's and its lots' asset ids renamed by `assets`: written to `folder` with its
    pack paths made absolute, since they are the spec file's relative paths."""
    if "world" not in scene and mods is None and not assets:
        return Path(scene["spec"])
    source = Path(scene["spec"])
    spec = json.loads(source.read_text())
    spec["world"] = dict(spec.get("world", {}), **scene.get("world", {}))
    spec["packs"] = [p if p == "test" or p.startswith("test:") or Path(p).is_absolute()
                     else str((source.parent / p).resolve()) for p in spec.get("packs", [])]
    if mods is not None:
        job_mods, side_mods = (Path(m).resolve() for m in mods)
        spec["packs"] = [str(side_mods / Path(p).relative_to(job_mods))
                         if not p.startswith("test") and Path(p).is_relative_to(job_mods) else p
                         for p in spec["packs"]]
    for lot in spec.get("lots", []) if assets else []:
        if "asset" in lot:
            lot["asset"] = assets.get(lot["asset"], lot["asset"])
        if "row" in lot:
            lot["row"] = [assets.get(a, a) for a in lot["row"]]
    target = folder / f"{scene['name']}.json"
    game.write_json(target, spec)
    return target


def renamed_views(views, spec_file, assets):
    """A side's views of lots whose asset it renamed (`assets`) take the spec's asset name, so
    the sheets set them beside the other sides' views of the same lot."""
    lots = []
    for lot in json.loads(Path(spec_file).read_text()).get("lots", []):
        lots += lot["row"] if "row" in lot else [lot["asset"]]
    short = lambda asset: asset.rsplit(".", 1)[-1]
    out = []
    for view in views:
        lot = view.get("lot")
        if isinstance(lot, int) and lot < len(lots) and lots[lot] in assets:
            ours, theirs = short(assets[lots[lot]]), short(lots[lot])
            if view["name"].startswith(ours):
                # `views` names a lot whose asset repeats in the scene `<asset>_<lot>_<view>`; the
                # spec's asset is the other sides' own name, without the lot.
                rest = view["name"][len(ours):]
                rest = rest[len(f"_{lot}"):] if rest.startswith(f"_{lot}_") else rest
                view = dict(view, name=theirs + rest)
                if "h" in view and ":" in view["h"]:
                    view["h"] = view["name"] + view["h"][view["h"].index(":"):]
        out.append(view)
    return out


def as_list(value):
    if value is None:
        return []
    return [value] if isinstance(value, (str, int)) else list(value)


def scene_views(binary, save, groups, log, packs=None, env=None):
    """The views of a save: each group a `metrum-game views` call (`preset`, `buildings`,
    `where`), a rounds' views `file` (`name:cx,cz,eye,tx,tz,at;...`), or one view as it stands
    (`eye` and `target` in world metres, `h` the rounds' form, or `saved`)."""
    rows = []
    for group in groups:
        if "file" in group:
            # The rounds' views files: `name:cx,cz,eye,tx,tz,at;...` (heights above the ground).
            for entry in Path(group["file"]).read_text().strip().split(";"):
                name, h = entry.split(":", 1)
                rows.append({"name": name, "h": h})
            continue
        if "preset" not in group:
            if not group.get("name") or not ("eye" in group or "h" in group or group["name"] == "saved"):
                raise Failure(f"a view needs a preset, or a name with eye and target (or h): {group}")
            rows.append(dict(group))
            continue
        command = [str(binary), "views", str(save), "--json", "--preset", group["preset"]]
        if packs:
            command += ["--packs", ",".join(packs)]
        if "buildings" in group:
            command += ["--buildings", ",".join(str(b) for b in as_list(group["buildings"]))]
        for where in as_list(group.get("where")):
            command += ["--where", where]
        result = subprocess.run(command, capture_output=True, text=True, cwd=Path(save).parent, env=env)
        with open(log, "a") as out:
            out.write(f"$ {' '.join(command)}\n{result.stderr}")
        if result.returncode:
            raise Failure(f"views of {save} exited {result.returncode}: {result.stderr.strip()[-300:]}")
        rows += json.loads(result.stdout)["rows"]
    seen, unique = set(), []
    for row in rows:
        if row["name"] not in seen:
            seen.add(row["name"])
            unique.append(row)
    return unique


# ---------------------------------------------------------------------------------------------
# stills shoot

def side_build(rnd, tag, need_game):
    """The side's library, metrum-game (when scenes or presets need it), worktree and record."""
    library, record = game.build_file(rnd, tag, "libmetrum_rise.so")
    binary = game.build_file(rnd, tag, "metrum-game")[0] if need_game else None
    godot_dir = Path(record["worktree"]) / "godot"
    if not (godot_dir / ".godot").is_dir():
        raise Failure(f"{tag}'s worktree {godot_dir.parent} has no imported godot/.godot "
                      "(tools/game.py worktree import WT)")
    return library, binary, godot_dir, record


def launch_command(machine, size, project, script, timeout_s, headless=False, user_args=(), untimed=False):
    """Godot under the locks (`.run.lock`, then `.timing.lock` exclusive) on the P-cores: in
    gamescope's headless backend at `size`, or `--headless` for the editor. `untimed` (stills
    shoot --untimed, a round beside a player or another round's builds): `.timing.lock` shared
    and no pin, as the builds hold it; the images are the same, their launch times no record."""
    w, h = size
    godot = ["godot"] + (["--headless"] if headless else ["--display-driver", "x11"]) + [
        "--path", str(project), "--audio-driver", "Dummy"] + (
        [] if headless else ["--resolution", f"{w}x{h}"]) + ["--script", script]
    if user_args:
        godot += ["--", *user_args]
    inner = godot if headless else godot_isolated.gamescope_command(
        ["--backend", "headless", "-W", str(w), "-H", str(h)], godot)
    # The line marks when the locks were taken, so a launch's time splits into waiting and running.
    pin = [] if untimed else ["taskset", "-c", P_CORES]
    return game.locked(machine, ["run", "timing-shared" if untimed else "timing"],
                       ["sh", "-c", f'echo "{LOCKS_TAKEN} $(date +%s.%N)"; exec "$@"', "sh",
                        "timeout", str(int(timeout_s)), *pin, *inner])


def launch(machine, rnd, label, godot_dir, library, script_source, script_name, job_env, job_value,
           log, size, timeout_s, mods=None, headless=False, user_args=(), keep=False, after=None, extra_env=None,
           untimed=False):
    """One isolated Godot launch of `script_source` (copied into the profile's project), guarded.
    `after(profile, project, name)` runs before the profile is deleted. Returns the exit status."""
    profiles = rnd / "profiles"
    profiles.mkdir(parents=True, exist_ok=True)
    profile, project, name, env = godot_isolated.create(
        root=profiles, prefix=f"{label}.", godot_dir=godot_dir, library=library, mods=mods)
    try:
        shutil.copy2(script_source, project / script_name)
        job_file = profile / "job.json"
        job_file.write_text(json.dumps(job_value, indent=1, sort_keys=True))
        env.update({job_env: str(job_file), "RAYON_NUM_THREADS": "8", **(extra_env or {})})
        command = launch_command(machine, size, project, f"res://{script_name}", timeout_s, headless, user_args, untimed)
        with game.Guarded(f"{label}'s Godot launch"):
            began = time.time()
            status = game.run_logged(command, log, cwd=project, env=env)
            ended = time.time()
        if after:
            after(profile, project, name)
    except BaseException:
        with open(log, "a") as out:
            out.write(f"profile kept: {profile}\n")
        raise
    if status == 0 and not keep:
        shutil.rmtree(profile, ignore_errors=True)
    else:
        with open(log, "a") as out:
            out.write(f"profile kept: {profile}\n")
    taken = next((float(line.split()[-1]) for line in Path(log).read_text(errors="replace").splitlines()
                  if line.startswith(LOCKS_TAKEN)), began)
    return status, round(taken - began, 1), round(ended - taken, 1)


def chunks(items, size):
    size = size or len(items) or 1
    return [items[i:i + size] for i in range(0, len(items), size)]


def command_shoot(args, machine):
    rnd = game.round_dir(args.round)
    job = load_job(args.job)
    only = set(game.split(args.only)) if args.only else None
    scenes = [s for s in job["scenes"] if only is None or s["name"] in only]
    sides = [s for s in job["sides"] if not args.sides or s["tag"] in game.split(args.sides)]
    if not scenes or not sides:
        raise Failure("no scene or side left to shoot (--only, --sides)")
    folder = rnd / "stills" / job["name"]
    logs = folder / "logs"
    logs.mkdir(parents=True, exist_ok=True)
    need_game = any("spec" in s or any("preset" in g for g in s["views"]) for s in scenes)
    size = job.get("size", [1600, 1000])
    capture = {"size": size, "packs": job["packs"], "hours": job.get("hours", [10.0]),
               "weather": WEATHER[job.get("weather", "clear")], "grass": job.get("grass", True),
               "fill_parking": job.get("fill_parking", True), "walls": job.get("walls", "textured"),
               "fov": job.get("fov", 60.0), "zoom_steps": job.get("zoom_steps", 0),
               "parcels": job.get("parcels", False), "kerbs": job.get("kerbs", True),
               "env": job.get("env", {})}
    if "far" in job:
        capture["far"] = job["far"]  # the camera's far plane, metres (the script's 3000 without it)
    env = dict(os.environ, **capture["env"])
    started = time.monotonic()
    record = {"v": 1, "job": job["file"], "name": job["name"], "started": game.now(), "capture": capture,
              "mods": job["mods"], "sides": [], "launches": 0, "notes": job.get("notes", ""),
              "title": job.get("title", ""), "sheet": job.get("sheet", {})}
    plans = []
    # Scenes and views first, under the shared timing lock, then the launches (each takes the
    # exclusive one, or the shared one with --untimed).
    with game.Held(machine):
        for side in sides:
            tag = side["tag"]
            library, binary, godot_dir, build = side_build(rnd, tag, need_game)
            shots, entries = [], []
            for scene in scenes:
                log = logs / f"scene-{tag}.log"
                if "spec" in scene:
                    own = (job["mods"], side["mods"]) if "mods" in side else None
                    renames = side.get("assets")
                    spec = derived_spec(scene, folder / "specs" / tag if own or renames else folder / "specs", own, renames)
                    saves = folder / "saves" / tag
                    status = game.run_logged([binary, "scene", spec, "--out", saves, "--name", scene["name"]],
                                             log, append=True, env=env)
                    if status:
                        raise Failure(f"{tag}: metrum-game scene {spec} exited {status}; see {log}")
                    save = saves / f"{scene['name']}.sqlite"
                else:
                    save = Path(scene["save"])
                views = scene_views(binary, save, scene["views"], log, scene.get("packs"), env)
                if "spec" in scene and side.get("assets"):
                    views = renamed_views(views, Path(scene["spec"]), side["assets"])
                game.write_json(folder / "views" / tag / f"{scene['name']}.json", views)
                out = folder / "raw" / tag / scene["name"]
                # The capture script reads a camera from `eye` and `target`, or else from `h`.
                shot = {"save": str(save), "out": str(out),
                        "views": [{k: v for k, v in view.items() if k != "h" or "eye" not in view} for view in views]}
                for key in ("hours", "walls", "grass", "parcels", "kerbs"):
                    if key in scene:
                        shot[key] = scene[key]
                shots.append(shot)
                entries.append({"scene": scene["name"], "save": str(save), "views": len(views), "hours": scene.get("hours"),
                                "scene_json": str(save.with_suffix("").with_suffix(".scene.json"))
                                if save.with_suffix("").with_suffix(".scene.json").is_file() else None})
            plans.append((side, library, godot_dir, build, shots, entries))
    if args.dry_run:
        text = [f"stills {job['name']}: {len(sides)} side(s), {len(scenes)} scene(s)"]
        for side, library, godot_dir, build, shots, _ in plans:
            groups = chunks(shots, job.get("saves_per_launch", 0))
            text.append(f"  {side['tag']}: {len(groups)} launch(es) of {', '.join(str(len(g)) for g in groups)} "
                        f"save(s), {sum(len(s['views']) for s in shots)} views, godot {godot_dir}")
        return OK, {"plans": [[p[0], p[4]] for p in plans]}, text
    failures = []
    for side, library, godot_dir, build, shots, entries in plans:
        tag = side["tag"]
        for shot in shots:
            if Path(shot["out"]).is_dir():
                shutil.rmtree(shot["out"])  # an earlier shoot's images never stand in for this one's
        side_record = {"tag": tag, "label": side["label"], "mods": side.get("mods", job["mods"]), "commit": build["commit"], "dirty": build.get("dirty", []),
                       "worktree": build["worktree"], "library_sha256": build["files"]["libmetrum_rise.so"].get("sha256"),
                       "scenes": entries, "launches": []}
        for number, group in enumerate(chunks(shots, job.get("saves_per_launch", 0))):
            log = logs / f"shoot-{tag}-{number}.log"
            images = sum(len(s["views"]) for s in group) * len(as_list(capture["hours"])) * (
                2 if capture["walls"] == "both" else 1)
            status, waited, ran = launch(machine, rnd, f"stills-{tag}", godot_dir, library, CAPTURE, "metrum_stills_capture.gd",
                            "METRUM_STILLS_JOB", dict(capture, shots=group), log, size,
                            timeout_s=300 + 90 * images, mods=Path(side.get("mods", job["mods"])),
                            extra_env=capture["env"], untimed=args.untimed)
            record["launches"] += 1
            side_record["launches"].append({"saves": [Path(s["save"]).name for s in group], "exit": status,
                                            "waited_s": waited, "ran_s": ran, "log": str(log)})
            if status:
                failures.append(f"{tag} launch {number} exited {status}; see {log}")
        unsettled = []
        for shot in shots:
            capture_file = Path(shot["out"]) / "capture.json"
            if not capture_file.is_file():
                failures.append(f"{tag}: no images of {shot['save']}")
                continue
            done = json.loads(capture_file.read_text())
            unsettled += [f"{Path(shot['out']).name}/{i['image']}" for i in done["images"] if not i["settled"]]
            missing = [i["image"] for i in done["images"] if not i["saved"]]
            if missing:
                failures.append(f"{tag}: not saved: {', '.join(missing)}")
        side_record["unsettled"] = unsettled
        record["sides"].append(side_record)
    record.update(ended=game.now(), seconds=round(time.monotonic() - started, 1), failures=failures)
    game.write_json(folder / "shoot.json", record)
    ran = sum(launch["ran_s"] for side in record["sides"] for launch in side["launches"])
    waited = sum(launch["waited_s"] for side in record["sides"] for launch in side["launches"])
    record.update(ran_s=round(ran, 1), waited_s=round(waited, 1))
    game.write_json(folder / "shoot.json", record)
    text = [f"stills {job['name']}: {record['launches']} launch(es), Godot {duration(ran)} (locks waited "
            f"{duration(waited)}), -> {folder}"]
    for side in record["sides"]:
        count = sum(len(list((folder / "raw" / side["tag"] / e["scene"]).glob("*.png"))) for e in side["scenes"])
        text.append(f"  {side['label']} ({side['tag']}, {side['commit'][:10]}): {count} images"
                    + (f", {len(side['unsettled'])} not settled" if side["unsettled"] else ""))
    text += [f"  FAILED: {f}" for f in failures]
    if failures:
        return NO, record, text
    if not args.no_sheet:
        status, sheet_record, sheet_text = make_sheets(folder, args.by or job.get("sheet", {}).get("by", "side"))
        record["sheets"] = sheet_record
        text += sheet_text
    return OK, record, text


def duration(seconds):
    return game.duration(seconds)


# ---------------------------------------------------------------------------------------------
# stills sheet

def font(size=16):
    from PIL import ImageFont
    try:
        return ImageFont.load_default(size=size)
    except TypeError:
        return ImageFont.load_default()


def panel(path, label, crop=1, size=PANEL):
    """One labelled panel: the image (or a dark stand-in when missing), its centre enlarged
    `crop` times."""
    from PIL import Image
    if path is None or not Path(path).is_file():
        image = Image.new("RGB", size, (40, 40, 40))
        label += " (none)"
    else:
        with Image.open(path) as source:
            image = source.convert("RGB")
        if crop > 1:
            w, h = image.size
            cw, ch = w // (2 * crop), h // (2 * crop)
            image = image.crop((w // 2 - cw, h // 2 - ch, w // 2 + cw, h // 2 + ch))
        image = image.resize(size, Image.LANCZOS)
    return panel_label(image, label)


def panel_label(image, label):
    """`image` with `label` on a black box at its top left."""
    from PIL import ImageDraw
    draw = ImageDraw.Draw(image)
    face = font()
    box = draw.textbbox((6, 4), label, font=face)
    draw.rectangle((0, 0, box[2] + 6, box[3] + 4), fill=(0, 0, 0))
    draw.text((6, 4), label, fill=(255, 255, 255), font=face)
    return image


def compose(rows, size=PANEL):
    """A sheet of panel rows (each a list of panels), 8 px apart."""
    from PIL import Image
    gap = 8
    width = max(len(r) for r in rows) * (size[0] + gap) - gap
    sheet = Image.new("RGB", (width, len(rows) * (size[1] + gap) - gap), (255, 255, 255))
    for r, row in enumerate(rows):
        for c, image in enumerate(row):
            sheet.paste(image, (c * (size[0] + gap), r * (size[1] + gap)))
    return sheet


def view_distance(view):
    """The camera's distance from its target; for the rounds' `h` form, in plan and height above
    the ground (the ground's own rise left out)."""
    if "h" in view and "eye" not in view:
        cx, cz, eye, tx, tz, at = (float(v) for v in str(view["h"]).rsplit(":", 1)[-1].split(","))
        return ((cx - tx) ** 2 + (cz - tz) ** 2 + (eye - at) ** 2) ** 0.5
    if "eye" not in view or "target" not in view:
        return 0.0
    return sum((a - b) ** 2 for a, b in zip(view["eye"], view["target"])) ** 0.5


def enlargements(distance, rules):
    factors = [int(f) for d, f in rules if distance >= float(d)]
    return [1] + factors[-1:]


def image_key(stem):
    """(the view's name, the hour suffix, plain) of an image's file stem."""
    plain = stem.endswith("_plain")
    stem = stem[:-6] if plain else stem
    hour = ""
    if len(stem) > 4 and stem[-4:-2] == "_h" and stem[-2:].isdigit():
        stem, hour = stem[:-4], stem[-4:]
    return stem, hour, plain


def lot_label(scene, lot):
    """A lot's verdict for its panel: `built, pad 0.48 m` or `REFUSED: reason`."""
    if lot is None:
        return ""
    if lot.get("verdict") == "built":
        return f"built, pad {lot['pad']:.2f} m" if isinstance(lot.get("pad"), (int, float)) else "built"
    return f"REFUSED: {lot.get('reason', lot.get('verdict', '?'))}"


def read_json(path, default=None):
    try:
        return json.loads(Path(path).read_text())
    except (OSError, ValueError):
        return default


def sheet_plan(folder, by):
    """[(sheet name, [[(image path, label, crop)]], note)] for the shoot in `folder`: `side`
    puts each view's sides (and walls variants) side by side; `lot` puts a scene's lots' views of
    one kind side by side, a row per side, labelled with their verdicts; `scene` makes one sheet
    of a scene, a row per lot with its views' sides side by side."""
    record = read_json(folder / "shoot.json")
    if record is None:
        raise Failure(f"{folder} holds no shoot.json (tools/game.py stills shoot JOB)")
    rules = record.get("sheet", {}).get("enlarge", ENLARGE)
    sides = record["sides"]
    scenes = [e["scene"] for e in sides[0]["scenes"]] if sides else []
    plan = []
    for scene in scenes:
        views = {}
        lots = {}
        for side in sides:
            for view in read_json(folder / "views" / side["tag"] / f"{scene}.json", []):
                views.setdefault(view["name"], view)
            entry = next((e for e in side["scenes"] if e["scene"] == scene), {})
            if entry.get("scene_json"):
                for lot in read_json(entry["scene_json"], {}).get("lots", []):
                    lots.setdefault(side["tag"], {})[lot["lot"]] = lot
        images = {}
        for side in sides:
            for path in sorted((folder / "raw" / side["tag"] / scene).glob("*.png")):
                name, hour, plain = image_key(path.stem)
                images.setdefault((name, hour), {}).setdefault(side["tag"], {})[plain] = path
        order = list(views) + sorted({n for n, _ in images} - set(views))
        keys = sorted(images, key=lambda k: (order.index(k[0]) if k[0] in order else len(order), k[1]))
        if by == "lot":
            plan += lot_sheets(scene, keys, images, views, lots, sides, rules)
            continue
        if by == "scene":
            plan.append(scene_sheet(scene, keys, images, views, lots, sides))
            continue
        for name, hour in keys:
            crops = enlargements(view_distance(views.get(name, {})), rules)
            row = []
            for side in sides:
                variants = images[(name, hour)].get(side["tag"], {})
                for plain in sorted(variants, reverse=True):
                    row.append((variants[plain], f"{scene} {name}{hour}: {side['label']}" + (", plain" if plain else "")))
                if not variants:
                    row.append((None, f"{scene} {name}{hour}: {side['label']}"))
            rows = [[(p, label + (f", centre x{c}" if c > 1 else ""), c) for p, label in row] for c in crops]
            plan.append((f"{scene}_{name}{hour}", rows, ""))
    return record, plan


def lot_sheets(scene, keys, images, views, lots, sides, rules):
    plan, grouped = [], {}
    for name, hour in keys:
        view = views.get(name, {})
        if "lot" in view:
            grouped.setdefault((view.get("kind", name), hour), []).append(name)
    used = set()
    for (kind, hour), names in grouped.items():
        if len(names) < 2:
            continue
        names = sorted(names, key=lambda n: views[n]["lot"])
        rows = []
        for side in sides:
            row = []
            for name in names:
                lot = lots.get(side["tag"], {}).get(views[name]["lot"])
                label = f"{scene} {name[:-len(kind) - 1] if name.endswith('_' + kind) else name}: {lot_label(scene, lot)}"
                if len(sides) > 1:
                    label += f" ({side['label']})"
                variants = images[(name, hour)].get(side["tag"], {})
                row.append((variants.get(False) or variants.get(True), label, 1))
            rows.append(row)
            used.update((name, hour) for name in names)
        plan.append((f"{scene}_{kind}{hour}", rows, ""))
    for name, hour in keys:
        if (name, hour) in used:
            continue
        view = views.get(name, {})
        crops = enlargements(view_distance(view), rules)
        rows = []
        for crop in crops:
            row = []
            for side in sides:
                variants = images[(name, hour)].get(side["tag"], {})
                lot = lots.get(side["tag"], {}).get(view.get("lot")) if "lot" in view else None
                label = f"{scene} {name}{hour}: " + (lot_label(scene, lot) if lot else side["label"])
                if len(sides) > 1 and lot:
                    label += f" ({side['label']})"
                row.append((variants.get(False) or variants.get(True), label + (f", centre x{crop}" if crop > 1 else ""), crop))
            rows.append(row)
        plan.append((f"{scene}_{name}{hour}", rows, ""))
    return plan


def scene_sheet(scene, keys, images, views, lots, sides):
    """One sheet for the scene: a row per lot, its views in order, each view's sides side by side
    (the first panel labelled with the lot's verdict); a view of no lot is a row of its own."""
    rows, by_lot = [], {}
    for name, hour in keys:
        lot = views.get(name, {}).get("lot")
        if lot is None:
            rows.append([(name, hour)])
        else:
            if lot not in by_lot:
                by_lot[lot] = []
                rows.append(by_lot[lot])
            by_lot[lot].append((name, hour))
    sheet = []
    for row in rows:
        panels = []
        for name, hour in row:
            for side in sides:
                variants = images[(name, hour)].get(side["tag"], {})
                lot = lots.get(side["tag"], {}).get(views.get(name, {}).get("lot"))
                label = f"{name}{hour}: {side['label']}"
                if lot and not panels:
                    label += f", {lot_label(scene, lot)}"
                panels.append((variants.get(False) or variants.get(True), label, 1))
        sheet.append(panels)
    return (scene, sheet, "")


def image_panel(path, label, size=IMAGE_PANEL):
    """One labelled panel of `path` fitted whole into `size`, its aspect kept, on white."""
    from PIL import Image
    with Image.open(path) as source:
        image = source.convert("RGB")
    image.thumbnail(size, Image.LANCZOS)
    framed = Image.new("RGB", size, (255, 255, 255))
    framed.paste(image, ((size[0] - image.width) // 2, (size[1] - image.height) // 2))
    return panel_label(framed, label)


def image_sheets(folder, columns=None):
    """`stills sheet DIR --by images`: a sheet of any images, such as `metrum-asset plan`
    PNGs: one sheet per subfolder holding PNGs (and one of the folder's own), each image fitted
    whole into its panel with its file name, `columns` (`IMAGE_COLUMNS`) to a row; then phone
    JPEGs."""
    from PIL import Image
    folder = Path(folder)
    if not folder.is_dir():
        raise Failure(f"{folder}: not a folder of images")
    groups = [(d.name, sorted(d.glob("*.png"))) for d in sorted(p for p in folder.iterdir() if p.is_dir())]
    groups = [(folder.name, sorted(folder.glob("*.png")))] + groups
    groups = [(name, images) for name, images in groups if images and name not in ("sheets", "phone")]
    if not groups:
        raise Failure(f"{folder}: no PNG images in it or its subfolders")
    sheets, phone = folder / "sheets", folder / "phone"
    for target in (sheets, phone):
        if target.is_dir():
            shutil.rmtree(target)
        target.mkdir(parents=True)
    lines = []
    for name, images in groups:
        panels = [image_panel(path, path.stem) for path in images]
        sheet = compose(list(chunks(panels, columns or IMAGE_COLUMNS)), IMAGE_PANEL)
        sheet.save(sheets / f"{name}.png")
        small = sheet.copy()
        small.thumbnail((PHONE_SIDE, PHONE_SIDE), Image.LANCZOS)
        small.save(phone / f"{name}.jpg", quality=82)
        lines.append({"sheet": f"{name}.png", "images": [path.name for path in images]})
    said = [f"{line['sheet'][:-4]}: {len(line['images'])} image(s)" for line in lines]
    return OK, lines, said + [f"{len(groups)} sheets in {sheets}; phone JPEGs in {phone}"]


def make_sheets(folder, by="side"):
    from PIL import Image
    folder = Path(folder)
    record, plan = sheet_plan(folder, by)
    sheets, phone = folder / "sheets", folder / "phone"
    for target in (sheets, phone):
        if target.is_dir():
            shutil.rmtree(target)
        target.mkdir(parents=True)
    written = []
    for name, rows, _ in plan:
        sheet = compose([[panel(path, label, crop) for path, label, crop in row] for row in rows])
        sheet.save(sheets / f"{name}.png")
        small = sheet.copy()
        small.thumbnail((PHONE_SIDE, PHONE_SIDE), Image.LANCZOS)
        small.save(phone / f"{name}.jpg", quality=82)
        written.append({"sheet": f"{name}.png", "panels": [label for row in rows[:1] for _, label, _ in row]})
    (folder / "INDEX.txt").write_text(index_text(folder, record, written, by))
    return OK, written, [f"{len(written)} sheets ({by}) in {sheets}; phone JPEGs in {phone}; {folder / 'INDEX.txt'}"]


def index_text(folder, record, written, by):
    """INDEX.txt in the rounds' form: what was shot with what, the scenes and their lots, each
    sheet's panels and where the raw frames are."""
    capture = record["capture"]
    hours = ", ".join(f"{int(h):02d}:{int(round((float(h) % 1) * 60)):02d}" for h in as_list(capture["hours"]))
    weather = next((k for k, v in WEATHER.items() if v == capture["weather"]), capture["weather"])
    lines = [f"{record.get('title') or 'Stills ' + record['name']}, {record['started'][:10]}", ""]
    lines.append("Builds:")
    for side in record["sides"]:
        dirty = f", {len(side['dirty'])} changed rust/ path(s)" if side.get("dirty") else ""
        lines.append(f"  {side['label']} ({side['tag']}): commit {side['commit'][:10]}{dirty}, "
                     f"library sha256 {str(side.get('library_sha256'))[:12]}")
    w, h = capture["size"]
    lines += ["", f"Rendered by tools/game.py stills shoot (the committed stills_capture.gd) in gamescope "
                  f"headless {w}x{h}, isolated profile, a copy of the packs {', '.join(capture['packs'])}; "
                  f"weather {weather}, grass {'on' if capture['grass'] else 'off'}, parking "
                  f"{'filled' if capture['fill_parking'] else 'empty'}, walls {capture['walls']}, camera FOV "
                  f"{capture['fov']}; hour {hours}. {record['launches']} Godot launch(es), "
                  f"{duration(record.get('ran_s', 0))} in Godot."]
    if capture.get("parcels"):
        lines.append("The parcel system's paint tint and parcel outlines shown, as the paint tool shows them.")
    if not capture.get("kerbs", True):
        lines.append("The kerbs of the lots' paving not drawn.")
    if capture.get("env"):
        lines.append("Environment: " + " ".join(f"{k}={v}" for k, v in sorted(capture["env"].items())) + ".")
    if record.get("notes"):
        lines += ["", record["notes"].rstrip()]
    lines += ["", "Scenes:"]
    for entry in record["sides"][0]["scenes"] if record["sides"] else []:
        hours_note = f", hour {', '.join(str(h) for h in entry['hours'])}" if entry.get("hours") else ""
        lines.append(f"  {entry['scene']}: {Path(entry['save']).name}, {entry['views']} views{hours_note}")
        lots = read_json(entry["scene_json"], {}).get("lots", []) if entry.get("scene_json") else []
        for lot in lots:
            lines.append(f"    lot {lot['lot']} {str(lot['asset']).rsplit('.', 1)[-1]}: {lot_label(entry['scene'], lot)}")
    unsettled = [f"{s['tag']}/{u}" for s in record["sides"] for u in s.get("unsettled", [])]
    lines += ["", f"Sheets (sheets/<name>.png, phone/<name>.jpg; by {by}):"]
    for sheet in written:
        lines.append(f"  {sheet['sheet']}: {' | '.join(sheet['panels'])}")
    lines += ["", "Not settled before the shot: " + (", ".join(unsettled) if unsettled else "none"),
              "", "Raw frames: raw/<tag>/<scene>/<view>[_h<hour>][_plain].png; views views/<tag>/<scene>.json; "
                  "saves saves/<tag>/; launch logs logs/; the record shoot.json."]
    return "\n".join(lines) + "\n"


# ---------------------------------------------------------------------------------------------
# stills diff

def png_pairs(a, b):
    a, b = Path(a), Path(b)
    if a.is_file() and b.is_file():
        return [(a.name, a, b)]
    if not (a.is_dir() and b.is_dir()):
        raise Failure(f"diff two PNG files or two folders: {a}, {b}")
    names = sorted({p.relative_to(a) for p in a.rglob("*.png")} | {p.relative_to(b) for p in b.rglob("*.png")})
    return [(str(n), a / n, b / n) for n in names]


def diff_image(a, b, out=None):
    """The changed pixels of two images (any channel differs), their share, the largest channel
    change, and (to `out`) B in grey with changed pixels yellow (up to 2 % of full scale), orange
    (to 5 %) or red."""
    from PIL import Image, ImageChops
    with Image.open(a) as one, Image.open(b) as two:
        first, second = one.convert("RGB"), two.convert("RGB")
    if first.size != second.size:
        return {"size": [first.size, second.size], "changed": None}
    delta = ImageChops.difference(first, second)
    r, g, bl = delta.split()
    peak = ImageChops.lighter(ImageChops.lighter(r, g), bl)
    histogram = peak.histogram()
    total = first.size[0] * first.size[1]
    changed = total - histogram[0]
    result = {"changed": changed, "pixels": total, "share": changed / total,
              "max": max((v for v, n in enumerate(histogram) if n), default=0),
              "over_2pc": sum(histogram[6:]), "over_5pc": sum(histogram[13:])}
    if out is not None and changed:
        Path(out).parent.mkdir(parents=True, exist_ok=True)
        base = second.convert("L").point(lambda v: v // 3).convert("RGB")
        for low, colour in ((1, (255, 255, 0)), (6, (255, 140, 0)), (13, (255, 0, 0))):
            mask = peak.point(lambda v, low=low: 255 if v >= low else 0)
            base.paste(Image.new("RGB", base.size, colour), mask=mask)
        base.save(out)
    return result


def command_diff(args, machine):
    inputs = list(args.inputs)
    if args.base or args.branch:
        if len(inputs) != 1 or not (args.base and args.branch):
            raise Failure("stills diff NAME|DIR --base TAG --branch TAG")
        rnd = game.round_dir(args.round)
        folder = Path(inputs[0]) if Path(inputs[0]).is_dir() else rnd / "stills" / inputs[0]
        inputs = [folder / "raw" / args.base, folder / "raw" / args.branch]
        out = Path(args.out).resolve() if args.out else folder / "diff" / f"{args.base}-{args.branch}"
    else:
        if len(inputs) != 2:
            raise Failure("stills diff A B (two PNG files or folders)")
        out = Path(args.out).resolve() if args.out else None
    rows = []
    for name, a, b in png_pairs(*inputs):
        if not a.is_file() or not b.is_file():
            rows.append({"image": name, "only": "base" if a.is_file() else "branch"})
            continue
        result = diff_image(a, b, out / name if out else None)
        rows.append(dict(result, image=name))
    differ = [r for r in rows if r.get("changed") or r.get("only") or r.get("changed", 0) is None]
    text = [f"{'equal' if not differ else 'differs'}: {len(rows) - len(differ)} of {len(rows)} images identical"
            + (f"; difference images in {out}" if out and differ else "")]
    for row in sorted(differ, key=lambda r: -(r.get("changed") or 0))[:args.rows]:
        if row.get("only"):
            text.append(f"  {row['image']}: only in {row['only']}")
        elif row.get("changed") is None:
            text.append(f"  {row['image']}: sizes differ {row['size']}")
        else:
            text.append(f"  {row['image']}: {row['changed']} px ({100 * row['share']:.3f} %), max {row['max']}/255, "
                        f"{row['over_2pc']} px over 2 %, {row['over_5pc']} over 5 %")
    if out:
        game.write_json(out / "diff.json", rows)
    return (NO if differ else OK), {"rows": rows, "out": str(out) if out else None}, text


def command_stills(args, machine):
    if args.action == "edits":
        if len(args.inputs) != 1:
            raise Failure("stills edits DIR [--base DIR]")
        import game_edits
        results = game_edits.report(Path(args.inputs[0]), Path(args.base) if args.base else None)
        if not results:
            raise Failure("no edit frames.json found")
        return OK, {"edits": results}, [str(result) for result in results]
    if args.action == "zoom":
        if len(args.inputs) != 1:
            raise Failure("stills zoom DIR [--base DIR]")
        import game_zoom
        results = game_zoom.report(Path(args.inputs[0]), Path(args.base) if args.base else None)
        if not results:
            raise Failure("no zoom frames.json found")
        return OK, {"flights": results}, [str(result) for result in results]
    action = args.action
    if action == "shoot":
        if not args.inputs:
            raise Failure("stills shoot JOB")
        args.job = args.inputs[0]
        return command_shoot(args, machine)
    if action == "sheet":
        if len(args.inputs) != 1:
            raise Failure("stills sheet NAME|DIR [--by side|lot|images]")
        folder = Path(args.inputs[0])
        if args.by == "images":
            return image_sheets(folder, args.columns or IMAGE_COLUMNS)
        if not (folder / "shoot.json").is_file():
            folder = game.round_dir(args.round) / "stills" / args.inputs[0]
        record = read_json(folder / "shoot.json", {}) or {}
        return make_sheets(folder, args.by or record.get("sheet", {}).get("by", "side"))
    if action == "diff":
        return command_diff(args, machine)
    raise Failure("stills shoot JOB | sheet NAME | diff A B")


# ---------------------------------------------------------------------------------------------
# editor validate|export

def pack_id(pack):
    text = (Path(pack) / "pack.toml").read_text()
    for line in text.splitlines():
        if line.strip().startswith("id") and "=" in line:
            return line.split("=", 1)[1].strip().strip('"')
    return Path(pack).name


def files_differ(a, b):
    """The files of folder `b` (written) that differ from or are missing in `a` (the copy), and
    the copy's files the export did not write."""
    a, b = Path(a), Path(b)
    names = sorted({p.relative_to(a) for p in a.rglob("*") if p.is_file()} |
                   {p.relative_to(b) for p in b.rglob("*") if p.is_file()})
    out = []
    for name in names:
        first, second = a / name, b / name
        if not second.is_file():
            out.append({"file": str(name), "state": "not written"})
        elif not first.is_file():
            out.append({"file": str(name), "state": "added"})
        elif first.read_bytes() != second.read_bytes():
            out.append({"file": str(name), "state": "differs"})
    return out


def entries_text(entries):
    return sorted(str(e.get("message", e)) for e in entries)


def bounds_differ(editor, tool, tolerance=1e-4):
    """The parts whose box the editor imported (six floats a part, flat) and `metrum-asset`'s
    `glb_bounds` box (a list of six) differ by more than `tolerance` metres: [part, editor, tool]."""
    out = []
    for part, box in enumerate(tool):
        mine = [round(v, 4) for v in editor[6 * part:6 * part + 6]]
        if len(mine) != 6 or any(abs(a - b) > tolerance for a, b in zip(mine, box)):
            out.append([part, mine, [round(v, 4) for v in box]])
    return out


EDITOR_USAGE = "editor validate|export|thumbnail --pack PACK_COPY --tag T [--ids A,B] [--frame model|site]"
# The window of a thumbnail launch: its preview pane must be at least the thumbnail's 1024 px
# wide, or the editor upscales the capture (and says so).
THUMBNAIL_WINDOW = (2560, 1440)


def command_editor(args, machine):
    action = args.action
    if action not in ("validate", "export", "thumbnail"):
        raise Failure(EDITOR_USAGE)
    if args.frame and (action != "thumbnail" or args.frame not in ("site", "model")):
        raise Failure("--frame site|model goes with editor thumbnail")
    if not (args.pack and args.tag):
        raise Failure(EDITOR_USAGE)
    rnd = game.round_dir(args.round)
    pack = Path(args.pack).resolve()
    game.refuse_player_path(pack)
    if not (pack / "pack.toml").is_file():
        raise Failure(f"{pack} is not a pack (no pack.toml)")
    pid = pack_id(pack)
    ids = [i.split(":")[-1] for i in game.split(args.ids)] if args.ids else [d.name for d in game.asset_dirs(pack)]
    missing = [i for i in ids if not (pack / "assets" / i / "asset.toml").is_file()]
    if missing:
        raise Failure(f"{pack} has no asset {', '.join(missing)}")
    library, record = game.build_file(rnd, args.tag, "libmetrum_rise.so")
    godot_dir = Path(record["worktree"]) / "godot"
    if not (godot_dir / ".godot").is_dir():
        raise Failure(f"{args.tag}'s worktree has no imported godot/.godot (tools/game.py worktree import WT)")
    out = Path(args.out).resolve() if args.out else rnd / "editor" / f"{pack.name}-{args.tag}"
    if out.is_dir():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    exported = {}

    def collect(profile, project, name):
        # The export wrote into the profile's pack copy: keep what it wrote for the comparison.
        written = godot_isolated.user_dir(profile, name) / "mods" / pack.name / "assets"
        for asset in ids:
            if (written / asset).is_dir():
                shutil.copytree(written / asset, out / "written" / asset)
                exported[asset] = out / "written" / asset

    (rnd / "profiles").mkdir(parents=True, exist_ok=True)
    log = out / "editor.log"
    thumbnail = action == "thumbnail"
    if thumbnail:
        # The thumbnails the copy holds now, to tell how the new ones differ.
        for asset in ids:
            old = pack / "assets" / asset / "thumbnail.webp"
            if old.is_file():
                (out / "before").mkdir(exist_ok=True)
                shutil.copy2(old, out / "before" / f"{asset}.webp")
    status = launch_editor(machine, rnd, godot_dir, library, pack, {"ids": [f"{pid}:{i}" for i in ids], "out": str(out),
                                                                     "export": action != "validate",
                                                                     "thumbnail": thumbnail,
                                                                     "frame": args.frame or "model"}, log, collect,
                           size=THUMBNAIL_WINDOW if thumbnail else None)
    if thumbnail:
        return finish_thumbnails(args, pack, ids, out, log, status, record, exported)
    asset_tool = rnd / "bin" / args.tag / "metrum-asset"
    rows, bad = [], False
    for asset in ids:
        report = read_json(out / f"{asset}.json")
        if report is None:
            rows.append({"asset": asset, "opened": False})
            bad = True
            continue
        row = {"asset": asset, "opened": report["opened"], "issues": entries_text(report["issues"]),
               "warnings": entries_text(report["warnings"]), "access_list": report["access_list"],
               "exported": report["exported"], "export_result": report["export_result"]}
        if action == "export" and report["exported"]:
            row["files"] = files_differ(pack / "assets" / asset, exported.get(asset, out / "missing"))
            row["identical"] = not row["files"]
        if asset_tool.is_file():
            check = subprocess.run([str(asset_tool), "check", str(pack / "assets" / asset), "--json"],
                                   capture_output=True, text=True)
            try:
                tool = json.loads(check.stdout)
                row["metrum_asset"] = {"issues": entries_text(tool.get("issues", [])),
                                       "warnings": entries_text(tool.get("warnings", []))}
                row["metrum_asset_agrees"] = (row["metrum_asset"]["issues"] == row["issues"]
                                              and row["metrum_asset"]["warnings"] == row["warnings"])
                row["bounds_differ"] = bounds_differ(report.get("bounds", []), tool.get("bounds", []))
            except ValueError:
                row["metrum_asset"] = {"error": check.stderr.strip()[-200:]}
                row["metrum_asset_agrees"] = False
        bad = bad or not report["opened"] or bool(row["issues"]) or row.get("identical") is False or (
            action == "export" and not report["exported"])
        rows.append(row)
    errors = [line for line in log.read_text(errors="replace").splitlines() if line.startswith("ERROR:")]
    game.write_json(out / "editor.json", {"v": 1, "action": action, "pack": str(pack), "tag": args.tag,
                                          "status": status, "errors": errors, "rows": rows})
    text = [f"editor {action} {pack.name} ({args.tag}, {record['commit'][:10]}): {len(rows)} asset(s), Godot exit "
            f"{status}, {len(errors)} ERROR line(s) -> {out}"]
    if errors:
        text.append(f"  first: {errors[0][:120]}")
    for row in rows[:args.rows]:
        if not row.get("opened"):
            text.append(f"  {row['asset']}: NOT OPENED (see {log})")
            continue
        line = (f"  {row['asset']}: {'ready' if not row['issues'] else 'BLOCKED'}, {len(row['issues'])} issue(s), "
                f"{len(row['warnings'])} warning(s)")
        if action == "export":
            if not row["exported"]:
                line += f"; not exported ({row['export_result'] or 'no result'})"
            else:
                line += "; export byte-identical" if row["identical"] else \
                    f"; export differs: {', '.join(f['file'] + ' ' + f['state'] for f in row['files'][:4])}"
        if "metrum_asset_agrees" in row:
            line += "; metrum-asset agrees" if row["metrum_asset_agrees"] else "; metrum-asset DISAGREES"
            if row["bounds_differ"]:
                line += f"; {len(row['bounds_differ'])} part box(es) differ from glb_bounds"
        text.append(line)
        for part, mine, tool in row.get("bounds_differ", [])[:2]:
            text.append(f"    part {part}: editor {mine}, glb_bounds {tool}")
        for issue in row["issues"][:3]:
            text.append(f"    issue: {game.short(issue, 110)}")
    return (NO if bad or status else OK), {"rows": rows, "out": str(out), "status": status}, text


def webp_png(source, target):
    """`source` (the thumbnail's WebP) decoded to a PNG, for sheets and `stills diff`."""
    from PIL import Image
    with Image.open(source) as image:
        image.convert("RGB").save(target)


def finish_thumbnails(args, pack, ids, out, log, status, record, exported):
    """`editor thumbnail`: each asset's folder as the editor's Validate & export wrote it, with its
    new thumbnail, replaces the asset's folder in the pack copy (publication writes exactly the
    files the document references); the thumbnail is decoded to `<asset>.thumbnail.png` and
    compared with the capture frame (`<asset>.render.png`; `.render.webp` is that frame encoded as
    the capture encodes it, so equal bytes mean the thumbnail is that frame) and with the copy's
    thumbnail before."""
    rows, bad = [], bool(status)
    for asset in ids:
        report = read_json(out / f"{asset}.json") or {"opened": False}
        capture = report.get("thumbnail", {})
        written = exported.get(asset)
        row = {"asset": asset, "opened": report["opened"], "captured": capture.get("captured", False),
               "exported": report.get("exported", False), "issues": entries_text(report.get("issues", [])),
               "status": capture.get("status", ""), "region": capture.get("region")}
        webp = written / "thumbnail.webp" if written else None
        if not (row["captured"] and row["exported"] and webp and webp.is_file()):
            row["error"] = report.get("export_result") or "no thumbnail captured or exported"
            rows.append(row)
            bad = True
            continue
        row["files"] = files_differ(pack / "assets" / asset, written)
        shutil.rmtree(pack / "assets" / asset)
        shutil.copytree(written, pack / "assets" / asset)
        png = out / f"{asset}.thumbnail.png"
        webp_png(webp, png)
        render = out / f"{asset}.render.png"
        if render.is_file():
            row["against_render"] = diff_image(render, png)
            encoded = out / f"{asset}.render.webp"
            row["render_webp_identical"] = encoded.is_file() and encoded.read_bytes() == webp.read_bytes()
        before = out / "before" / f"{asset}.webp"
        if before.is_file():
            webp_png(before, out / "before" / f"{asset}.png")
            row["against_before"] = diff_image(out / "before" / f"{asset}.png", png)
        rows.append(row)
    errors = [line for line in log.read_text(errors="replace").splitlines() if line.startswith("ERROR:")]
    text = [f"editor thumbnail {pack.name} ({args.tag}, {record['commit'][:10]}): {len(rows)} asset(s), Godot exit "
            f"{status}, {len(errors)} ERROR line(s) -> {out}"]
    if errors:
        text.append(f"  first: {errors[0][:120]}")
    game.write_json(out / "editor.json", {"v": 1, "action": "thumbnail", "pack": str(pack), "tag": args.tag,
                                          "status": status, "errors": errors, "rows": rows})

    def share(result):
        if not result or result.get("changed") is None:
            return "n/a"
        return (f"{result['changed']} px ({100 * result['share']:.2f} %), {result['over_2pc']} over 2 %, "
                f"max {result['max']}/255")
    for row in rows[:args.rows]:
        if row.get("error"):
            text.append(f"  {row['asset']}: NO THUMBNAIL ({row['error']}; see {log})")
            continue
        changed = ", ".join(f["file"] + " " + f["state"] for f in row["files"][:4]) or "nothing"
        text.append(f"  {row['asset']}: thumbnail.webp written to the copy (changed: {changed}); "
                    f"the capture frame encoded as the editor encodes it "
                    f"{'is byte-identical' if row.get('render_webp_identical') else 'DIFFERS'}, "
                    f"lossless frame against it {share(row.get('against_render'))}; "
                    f"against the copy's thumbnail before {share(row.get('against_before'))}")
        if row["status"]:
            text.append(f"    editor: {row['status'].replace(chr(10), ' / ')}")
    return (NO if bad else OK), {"rows": rows, "out": str(out), "status": status}, text


def launch_editor(machine, rnd, godot_dir, library, pack, job_value, log, after, size=None):
    """The editor script in a profile holding only a copy of `pack`, `-- --asset-editor` (a user
    argument: an engine argument leaves the editor out of its mode): headless, or with `size`
    rendered in gamescope's headless backend at that window size as the stills are (`.run.lock`
    then `.timing.lock` exclusive, the P-cores) for a thumbnail capture."""
    profiles = rnd / "profiles"
    profile, project, name, env = godot_isolated.create(root=profiles, prefix="editor.", godot_dir=godot_dir,
                                                        library=library)
    try:
        mods = godot_isolated.user_dir(profile, name) / "mods"
        shutil.copytree(pack, mods / pack.name, symlinks=True, ignore=godot_isolated.without_git(pack, 0))
        shutil.copy2(EDITOR, project / "metrum_editor_check.gd")
        job_file = profile / "job.json"
        job_file.write_text(json.dumps(job_value, indent=1))
        env.update({"METRUM_EDITOR_JOB": str(job_file), "RAYON_NUM_THREADS": "8"})
        if size:
            command = launch_command(machine, size, project, "res://metrum_editor_check.gd", 900,
                                     user_args=("--asset-editor",))
        else:
            command = game.locked(machine, ["timing-shared"], [
                "timeout", "900", "godot", "--headless", "--path", str(project), "--audio-driver", "Dummy",
                "--script", "res://metrum_editor_check.gd", "--", "--asset-editor"])
        with game.Guarded("the editor's Godot launch"):
            status = game.run_logged(command, log, cwd=project, env=env)
        after(profile, project, name)
    except BaseException:
        with open(log, "a") as out:
            out.write(f"profile kept: {profile}\n")
        raise
    if status == 0:
        shutil.rmtree(profile, ignore_errors=True)
    else:
        with open(log, "a") as out:
            out.write(f"profile kept: {profile}\n")
    return status

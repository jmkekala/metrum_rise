#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Run the resident parking capture in a uniquely named, isolated Godot profile.

Its buildings come from the checkout's frozen test pack (`kuopio-test`, `TOOLS-57`), or from a
copy of packs (`--mods`, e.g. a round's `tools/game.py packs copy`), never the player's profile."""

import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import godot_isolated  # noqa: E402

ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "captures/parking")
    parser.add_argument("--headless", action="store_true", help="Validate setup without rendered PNGs")
    parser.add_argument("--mods", type=Path, help="a folder of pack copies to capture instead of the frozen test pack")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    # An isolated profile (`TOOLS-19`): absolute XDG homes and a project copy of its own name.
    profile, project, name, env = godot_isolated.create(prefix="metrum-parking-capture-", display=True,
                                                        name_prefix="MetrumParkingCapture")
    if sys.platform == "darwin":
        user = Path.home() / "Library/Application Support/Godot/app_userdata" / name
    else:
        user = godot_isolated.user_dir(profile, name)
    mods = user / "mods"
    mods.mkdir(parents=True)
    # The packs are copied; all fixture edits stay in these private copies.
    if args.mods:
        source = args.mods.resolve()
        if source.is_relative_to(godot_isolated.player_mods().parent.resolve()):
            print("capture_parking: --mods is inside the player's profile: copy the packs first", file=sys.stderr)
            return 4
        packs = sorted(p.name for p in source.iterdir() if p.is_dir() and p.name != "parking")
        for pack in packs:
            shutil.copytree(source / pack, mods / pack, ignore=godot_isolated.without_git(source / pack, 0))
    else:
        packs = ["kuopio-test"]
        shutil.copytree(ROOT / "godot/tests/mods/kuopio-test", mods / "kuopio-test",
                        ignore=lambda folder, names: {n for n in names if n.endswith(".import")})
    shutil.copytree(ROOT / "godot/bootstrap/mods/parking", mods / "parking",
                    ignore=lambda folder, names: {n for n in names if n.endswith(".import")})
    selected = {
        "building.residential.lamelli_8", "building.residential.pistetalo_12",
        "building.residential.house_1", "building.residential.house_2",
        "building.residential.house_3", "building.residential.house_4",
    }
    for manifest in mods.rglob("asset.toml"):
        if manifest.parent.name not in selected:
            continue
        text = manifest.read_text()
        text = text.replace('placement_mode = "zoned_private"', 'placement_mode = "explicit"\nservice_class = "parking_capture"')
        text = re.sub(r"^(?:zone_type|density|economy_profile)\s*=.*\n", "", text, flags=re.M)
        text = re.sub(r"^worker_capacity\s*=.*\n", "", text, flags=re.M)
        if not re.search(r"^household_capacity\s*=", text, flags=re.M):
            text = text.replace('[building]', '[building]\nhousehold_capacity = 8')
        manifest.write_text(text)
    (user / "active_packs.cfg").write_text(f'[packs]\nenabled={json.dumps(["parking"] + packs)}\n')
    env["METRUM_PARKING_CAPTURE_DIR"] = str(output)
    command = ["perl", "-e", "alarm 900; exec @ARGV", "godot", "--path", str(project)]
    command += ["--headless"] if args.headless else ["--windowed", "--resolution", "1600x900", "--position", "80,80"]
    command += ["--script", "res://tests/parking_capture.gd"]
    (output / "profile.json").write_text(json.dumps({"project": str(project), "user": str(user)}, indent=2))
    with (output / "capture.log").open("w") as log:
        result = subprocess.run(command, env=env, stdout=log, stderr=subprocess.STDOUT)
    log_text = (output / "capture.log").read_text()
    if result.returncode or "SCRIPT ERROR:" in log_text or "ERROR:" in log_text:
        print(log_text[-12000:], file=sys.stderr)
        return result.returncode or 1
    print(f"Parking capture: {output}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

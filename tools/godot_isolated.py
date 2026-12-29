#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Runs a Godot test, benchmark, probe or import in a throwaway profile (`TOOLS-19`, docs/debug.md
"Godot Test Guard").

Godot ignores a relative `XDG_DATA_HOME` / `XDG_CONFIG_HOME` and falls back to the home profile,
where a test rewrites the player's logs, editor settings or packs. This launcher makes an
absolute profile directory with its own data, config and cache homes and a project copy of its
own name (every entry of `godot/` linked, `project.godot` copied, an `override.cfg` naming it), so
user:// is the profile's on every platform. It refuses an environment whose XDG homes are
relative or are the home profile's. `run` deletes a passed run's profile and keeps a failed
one's; `profile` only makes one and prints its paths for a shell to `eval`.

    tools/godot_isolated.py run -- godot --headless --path {project} --script res://tests/x.gd
    tools/godot_isolated.py run --library <.so> -- godot --headless --path {project} --import
    tools/godot_isolated.py run --mods checkout -- gamescope --backend headless -- godot --path {project}
    eval "$(tools/godot_isolated.py profile)"   # METRUM_GODOT_PROJECT, XDG_* for a shell's runs

`{project}` and `{profile}` in the command are replaced by the project copy and profile paths.
Without `--display`, `DISPLAY` is unset and `WAYLAND_DISPLAY` names a socket that cannot exist:
unset, libwayland would try `wayland-0`, the real session's socket on many machines (`RENDER-62`).
gamescope itself must not see that name (it connects to any `WAYLAND_DISPLAY` and exits when it
cannot), so a tool builds its gamescope launch with `gamescope_command`. The project copy plays no
sound (Godot's `Dummy` audio driver), or a rendered run would start the game's music and city on
the user's speakers; one that is to be heard passes `--audio-driver PulseAudio`. A rendered run names its
driver too (`--display-driver x11`, docs/debug.md "Godot Test Guard").
"""

import argparse
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parent.parent
XDG_HOMES = {"XDG_DATA_HOME": "data", "XDG_CONFIG_HOME": "config", "XDG_CACHE_HOME": "cache"}
# An isolated run's WAYLAND_DISPLAY: a relative name libwayland looks for in XDG_RUNTIME_DIR, where
# no compositor makes it. Unset, libwayland would fall back to `wayland-0` (`RENDER-62`).
NO_WAYLAND_DISPLAY = "metrum-isolated-no-wayland"
# The home profile's Godot directories, by the XDG variable that would move them.
HOME_DEFAULTS = {"XDG_DATA_HOME": ".local/share", "XDG_CONFIG_HOME": ".config", "XDG_CACHE_HOME": ".cache"}


class NotIsolated(Exception):
    """An environment whose Godot run would read or write the home profile."""


def home_godot_dirs(home=None):
    home = Path(home or Path.home())
    return {name: home / default / "godot" for name, default in HOME_DEFAULTS.items()}


def check_isolated(env, home=None):
    """Raises `NotIsolated` unless every XDG home in `env` is set, absolute, and neither the home
    profile's nor inside one of its Godot directories."""
    real = [path.resolve() for path in home_godot_dirs(home).values()]
    for name in XDG_HOMES:
        value = env.get(name, "")
        if not value:
            raise NotIsolated(f"{name} is unset: Godot would use the home profile")
        path = Path(value)
        if not path.is_absolute():
            raise NotIsolated(f"{name}={value} refused: not absolute, so Godot would ignore it "
                              "and use the home profile")
        godot = (path / "godot").resolve()
        for directory in real:
            if godot == directory or path.resolve().is_relative_to(directory):
                raise NotIsolated(f"{name}={value} refused: it is the home profile's ({directory})")


def isolated_env(profile, base=None, display=False, home=None):
    """`base` (default the process environment) with the XDG homes in `profile`, checked. Unless
    `display`: `DISPLAY` removed, `WAYLAND_DISPLAY` set to a socket that cannot exist."""
    env = dict(os.environ if base is None else base)
    for name, sub in XDG_HOMES.items():
        env[name] = str(Path(profile) / sub)
    if not display:
        env.pop("DISPLAY", None)
        env["WAYLAND_DISPLAY"] = NO_WAYLAND_DISPLAY
    check_isolated(env, home)
    return env


def gamescope_command(gamescope_args, godot_command, expose_wayland=False):
    """`gamescope <gamescope_args> -- <godot_command>` for an isolated environment: gamescope
    runs with `WAYLAND_DISPLAY` unset (it would connect to the isolated name and exit), Godot
    inside it with the isolated name back, or with gamescope's own socket when `expose_wayland`."""
    inner = list(godot_command) if expose_wayland else ["env", f"WAYLAND_DISPLAY={NO_WAYLAND_DISPLAY}"] + list(godot_command)
    return (["env", "-u", "WAYLAND_DISPLAY", "gamescope"] + list(gamescope_args)
            + (["--expose-wayland"] if expose_wayland else []) + ["--"] + inner)


def player_mods():
    """The player's installed packs (read only, to copy them into a profile)."""
    if sys.platform == "darwin":
        return Path.home() / "Library/Application Support/Godot/app_userdata/Metrum Rise/mods"
    # Godot itself ignores a relative XDG_DATA_HOME, so the packs it loads are the home's then.
    data = os.environ.get("XDG_DATA_HOME", "")
    if not data or not Path(data).is_absolute():
        data = str(Path.home() / ".local/share")
    return Path(data) / "godot/app_userdata/Metrum Rise/mods"


def city_packs(godot_dir):
    """The city packs (`godot/tests/city_packs.txt`, `TOOLS-57`) and the city stock's pack folders
    (`godot/tests/city_stock.txt`, TP3: a folder a line, its asset ids indented under it): the
    folders under `godot_dir` the test and benchmark cities register, each once in the order
    read, so a rendered run draws the buildings those cities were built from."""
    folders = []
    for name in ("city_packs.txt", "city_stock.txt"):
        path = Path(godot_dir) / "tests" / name
        lines = path.read_text().splitlines() if path.is_file() else []
        for line in lines:
            # An indented line is an asset id of the stock's folder above it.
            if line.strip() and not line.startswith("#") and not line[0].isspace():
                folder = Path(godot_dir) / line.strip()
                if folder not in folders:
                    folders.append(folder)
    return folders


def copy_city_packs(godot_dir, user):
    """Copies the checkout's city packs into the profile's `user://mods` as the game seeds a
    bundled pack (no hidden entry, no `.import` sidecar: `TOOLS-15`) and enables exactly them in
    `user://active_packs.cfg`: the rendered tools' packs, never the player's (`TOOLS-57`)."""
    skip = lambda folder, names: {n for n in names if n.startswith(".") or n.endswith(".import")}
    (Path(user) / "mods").mkdir(parents=True, exist_ok=True)
    ids = []
    for folder in city_packs(godot_dir):
        shutil.copytree(folder, Path(user) / "mods" / folder.name, ignore=skip)
        ids.append(folder.name)
    quoted = ", ".join(f'"{pack}"' for pack in ids)
    (Path(user) / "active_packs.cfg").write_text(
        f'[packs]\n\nenabled=[{quoted}]\nbundled_offered=["aviation", "healthcare", "leisure", "music", "parking", "upkeep", "vehicles"]\n')
    return ids


def without_git(source, depth):
    """A `shutil.copytree` ignore for `source` that leaves out the `.git` entry (file or folder)
    of `source` itself and of every folder up to `depth` levels below it: a pack keeps its git data
    outside the folder behind a `.git` pointer file (docs/asset_editor.md Q1), and a copy holding
    that pointer would let a git command in the copy act on the real repository. Neither the pack
    scan nor the export needs the entry."""
    source = Path(source)

    def ignore(folder, names):
        inside = Path(folder).relative_to(source)
        return {".git"} & set(names) if len(inside.parts) <= depth else set()
    return ignore


def make_project(profile, godot_dir, library=None, scripts=None, mods=None, name_prefix="MetrumIsolated",
                 own_scripts=()):
    """An isolated copy of the project in `profile`: every entry of `godot_dir` linked,
    `project.godot` copied, an `override.cfg` naming it `<name_prefix>-<profile name>`, and the
    repo's other entries linked beside it (scripts reach them through `res://../<dir>`).
    `library` copies another build's library into a `bin/` of its own (default: `bin/` linked);
    `scripts` copies another tree's scripts with `own_scripts` (paths under scripts/) taken from
    `godot_dir`; `mods` copies those packs into the profile's user://mods, without the `.git`
    entry of the packs folder or of a pack (`without_git`), or, `"checkout"`, the checkout's city
    packs (`copy_city_packs`)."""
    profile = Path(profile)
    godot_dir = Path(godot_dir)
    project = profile / "project"
    project.mkdir()
    for entry in list(godot_dir.iterdir()):
        if entry.name in ("project.godot", "override.cfg"):
            continue
        if entry.name == "bin" and library is not None:
            (project / "bin").mkdir()
            shutil.copy2(godot_dir / "bin/metrum_rise.gdextension", project / "bin/metrum_rise.gdextension")
            shutil.copy2(library, project / "bin/libmetrum_rise.so")
            continue
        if entry.name == "scripts" and scripts is not None:
            shutil.copytree(scripts, project / "scripts", symlinks=True)
            for name in own_scripts:
                shutil.copy2(godot_dir / "scripts" / name, project / "scripts" / name)
            continue
        (project / entry.name).symlink_to(entry)
    for entry in godot_dir.parent.iterdir():
        if entry != godot_dir:
            (profile / entry.name).symlink_to(entry)
    shutil.copy2(godot_dir / "project.godot", project / "project.godot")
    name = f"{name_prefix}-{profile.name}"
    (project / "override.cfg").write_text(
        f'[application]\nconfig/name="{name}"\nconfig/use_custom_user_dir=false\n'
        '\n[audio]\n\ndriver/driver="Dummy"\n')
    if mods == "checkout":
        copy_city_packs(godot_dir, user_dir(profile, name))
    elif mods is not None and Path(mods).is_dir():
        shutil.copytree(mods, user_dir(profile, name) / "mods", symlinks=True, ignore=without_git(mods, 1))
    return project


def user_dir(profile, name):
    """user:// of project `name` in `profile` (Linux and the BSDs: the data home's)."""
    return Path(profile) / XDG_HOMES["XDG_DATA_HOME"] / "godot/app_userdata" / name


def create(root=None, prefix="metrum-godot.", display=False, **project):
    """Makes a profile under `root` (default the temporary directory) with its project copy;
    returns `(profile, project, name, env)`, `env` as `isolated_env` gives it."""
    profile = Path(tempfile.mkdtemp(prefix=prefix, dir=root)).resolve()
    try:
        env = isolated_env(profile, display=display)
        path = make_project(profile, project.pop("godot_dir", ROOT / "godot"), **project)
    except BaseException:
        shutil.rmtree(profile, ignore_errors=True)
        raise
    return profile, path, f"{project.get('name_prefix', 'MetrumIsolated')}-{profile.name}", env


def substitute(command, profile, project):
    return [part.replace("{project}", str(project)).replace("{profile}", str(profile)) for part in command]


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("run", "profile"):
        sub = commands.add_parser(name)
        sub.add_argument("--root", help="where the profile is made (default: the temporary directory)")
        sub.add_argument("--prefix", default="metrum-godot.", help="the profile directory's name prefix")
        sub.add_argument("--name-prefix", default="MetrumIsolated", help="the project name's prefix")
        sub.add_argument("--godot-dir", default=str(ROOT / "godot"))
        sub.add_argument("--library", help="another build's library (default: the godot directory's bin/)")
        sub.add_argument("--scripts", help="another tree's godot/scripts")
        sub.add_argument("--mods", help="packs to copy into user://mods: a directory, `checkout` (the city packs, "
                         "enabled) or `player`")
        if name == "run":
            sub.add_argument("--display", action="store_true", help="keep DISPLAY and WAYLAND_DISPLAY")
            sub.add_argument("--keep", action="store_true", help="keep the profile of a passed run too")
            sub.add_argument("cmd", nargs=argparse.REMAINDER, help="-- the command ({project}, {profile})")
    args = parser.parse_args(argv)
    mods = {"player": player_mods(), "checkout": "checkout"}.get(args.mods) or (Path(args.mods).resolve() if args.mods else None)
    try:
        profile, project, name, env = create(
            Path(args.root).resolve() if args.root else None, args.prefix, getattr(args, "display", False),
            godot_dir=Path(args.godot_dir).resolve(), name_prefix=args.name_prefix, mods=mods,
            library=Path(args.library).resolve() if args.library else None,
            scripts=Path(args.scripts).resolve() if args.scripts else None)
    except NotIsolated as error:
        print(f"godot_isolated: {error}", file=sys.stderr)
        return 2
    if args.command == "profile":
        values = {"METRUM_GODOT_PROFILE": profile, "METRUM_GODOT_PROJECT": project,
                  "METRUM_GODOT_PROFILE_NAME": name, **{key: env[key] for key in XDG_HOMES}}
        print("\n".join(f"{key}={shlex.quote(str(value))}" for key, value in values.items()))
        return 0
    command = args.cmd[1:] if args.cmd[:1] == ["--"] else args.cmd
    if not command:
        print("godot_isolated: no command after --", file=sys.stderr)
        shutil.rmtree(profile, ignore_errors=True)
        return 2
    status = subprocess.run(substitute(command, profile, project), env=env).returncode
    if status == 0 and not args.keep:
        shutil.rmtree(profile, ignore_errors=True)
    else:
        print(f"godot_isolated: profile kept: {profile}", file=sys.stderr)
    return status


if __name__ == "__main__":
    sys.exit(main())

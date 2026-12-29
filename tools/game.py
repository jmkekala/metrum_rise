#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""The round runner for agents (`TOOLS-54`, docs/agent_tools.md "tools/game.py").

One front door for a round's machine work: builds through the build slot, worktrees with the
isolated Godot import, comparisons of two builds, a round's chain of jobs with its locks, waits
on PIDs, digests of gate, timing and SIM-02 logs, and a clean-up that keeps the worktrees kept
test executables need; stills and the real asset editor through Godot live in
`game_stills.py`. Game questions go to `metrum-game`; this file holds no game rule.

    tools/game.py help                      every command in one line
    tools/game.py help COMMAND              one command, with an example

Locks (`TOOLS-29`): `.gate.lock` or `.run.lock` before `.timing.lock`, never the other way.
Builds (once they have their slot) and untimed work hold `.timing.lock` shared, the gate holds it exclusive, a timing
session takes its own. Every Godot step stats the player's editor settings and app_userdata
before and after; a change is exit status 4 and a loud line.

Exit status: 0 done or equal; 1 the answer is no (differs, a failed step or check); 2 usage or
failure; 3 a build lacks the query; 4 a safety refusal; 5 still running when `wait` gave up.
Output is short text; `--json` prints JSON.
"""

import argparse
import datetime
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import tomllib

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import godot_isolated  # noqa: E402
from perf_contract import TEST_EXECUTABLES, executable_of  # noqa: E402

OK, NO, FAIL, MISSING, GUARD, RUNNING = 0, 1, 2, 3, 4, 5
DEFAULT_ROWS = 10
WAIT_MINUTES = 9.0
POLL_S = 5.0


class Failure(Exception):
    """A command's failure; `status` is its exit status."""

    status = FAIL


class Missing(Failure):
    status = MISSING


class Refusal(Failure):
    status = GUARD


# ---------------------------------------------------------------------------------------------
# The machine: locks, the build slot, the player's profile.

def main_checkout(root=ROOT):
    """The main checkout of the repository `root` belongs to (a worktree's common git dir's
    parent): the machine-wide locks and the build slot live in its `rust/target`."""
    common = subprocess.run(["git", "-C", str(root), "rev-parse", "--path-format=absolute",
                             "--git-common-dir"], capture_output=True, text=True)
    if common.returncode:
        return Path(root)
    return Path(common.stdout.strip()).parent


class Machine:
    """The lock files and the build slot under `target` (default the main checkout's
    `rust/target`, or `$METRUM_GAME_TARGET`)."""

    def __init__(self, target=None):
        target = target or os.environ.get("METRUM_GAME_TARGET") or main_checkout() / "rust/target"
        self.target = Path(target)
        self.build_slot = self.target / "build-slot.sh"

    def lock(self, name):
        return self.target / {"gate": ".gate.lock", "run": ".run.lock", "timing": ".timing.lock",
                              "timing-shared": ".timing.lock"}[name]


# The machine-wide lock files `locks` reports.
LOCK_FILES = (".gate.lock", ".run.lock", ".timing.lock", ".build.lock", ".build.lock.2", ".suite.lock")


def lock_table(machine, proc_locks="/proc/locks"):
    """Who holds and who waits on each machine-wide lock file: rows of (file, holds|waits,
    shared|exclusive, pid), from the kernel's flock table."""
    files = {}
    for name in LOCK_FILES:
        # The build slot keeps its own lock files in a folder of the target directory.
        for path in filter(Path.exists, (machine.target / name, machine.target / "parcels" / name)):
            st = path.stat()
            files[(f"{os.major(st.st_dev):02x}:{os.minor(st.st_dev):02x}", st.st_ino)] = name
    rows = []
    for line in Path(proc_locks).read_text().splitlines():
        parts = line.split()
        waiting = len(parts) > 1 and parts[1] == "->"
        if waiting:
            parts = parts[:1] + parts[2:]
        if len(parts) < 6 or parts[1] != "FLOCK":
            continue
        device, _, inode = parts[5].rpartition(":")
        name = files.get((device, int(inode))) if inode.isdigit() else None
        if name:
            rows.append((name, "waits" if waiting else "holds", "shared" if parts[3] == "READ" else "exclusive",
                         int(parts[4])))
    return sorted(rows, key=lambda r: (LOCK_FILES.index(r[0]), r[1], r[3]))


def command_locks(machine, proc_locks="/proc/locks"):
    rows = lock_table(machine, proc_locks)
    lines, record = [], []
    for name, state, mode, pid in rows:
        try:
            info = subprocess.run(["ps", "-o", "etime=,args=", "-p", str(pid)], capture_output=True,
                                  text=True).stdout.strip()
        except OSError:
            info = ""
        record.append({"file": name, "state": state, "mode": mode, "pid": pid, "ps": info})
        lines.append(f"{name} {state} {mode} pid {pid}  {short(info, 100)}")
    return OK, {"locks": record}, lines or ["no lock held or waited on"]


# A lock's flock arguments. `.gate.lock` and `.run.lock` come before `.timing.lock`.
LOCK_FLAGS = {"gate": [], "run": [], "timing": ["-x"], "timing-shared": ["-s"]}
LOCK_RANK = {"gate": 0, "run": 0, "timing": 1, "timing-shared": 1}


def locked(machine, locks, command):
    """`command` under `locks`, outermost first. Refuses an order that takes `.timing.lock`
    before another lock (a deadlock against a timing session, 2026-11-19 and 11-27)."""
    ranks = [LOCK_RANK[name] for name in locks]
    if ranks != sorted(ranks) or ranks.count(1) > 1 or ranks.count(0) > 1:
        raise Failure(f"lock order {locks} refused: .gate.lock or .run.lock first, then one "
                      ".timing.lock")
    prefix = []
    for name in locks:
        prefix += ["flock", *LOCK_FLAGS[name], str(machine.lock(name))]
    return prefix + [str(part) for part in command]


class Held:
    """Holds the shared `.timing.lock` in this process (for a loop of short runs that would
    otherwise queue for it once each)."""

    def __init__(self, machine):
        self.path = machine.lock("timing-shared")

    def __enter__(self):
        import fcntl
        self.file = open(self.path, "a")
        fcntl.flock(self.file, fcntl.LOCK_SH)
        return self

    def __exit__(self, *exc):
        self.file.close()
        return False


def slot(machine, cargo_args):
    """A cargo command through the build slot, which takes the shared timing lock itself once it has
    a slot. Never under that lock from here: a build waiting for a slot would hold it against the
    quiet window that holds the slots (a deadlock, 2026-12-24)."""
    return [str(part) for part in (machine.build_slot, "cargo", *cargo_args)]


def guard_paths(home=None):
    """The player's Godot files whose modification times a Godot step must not change: the
    editor settings, their folder, and the game's app_userdata folder and packs."""
    home = Path(home or Path.home())
    config = home / ".config/godot"
    if sys.platform == "darwin":
        userdata = home / "Library/Application Support/Godot/app_userdata/Metrum Rise"
        config = home / "Library/Application Support/Godot"
    else:
        userdata = home / ".local/share/godot/app_userdata/Metrum Rise"
    settings = sorted(config.glob("editor_settings-*.tres")) if config.is_dir() else []
    return [config, *settings, userdata, userdata / "mods"]


def guard_snapshot(paths):
    """Each path's (mtime in ns, size), or None when it does not exist."""
    snapshot = {}
    for path in paths:
        try:
            stat = Path(path).stat()
            snapshot[str(path)] = [stat.st_mtime_ns, stat.st_size]
        except FileNotFoundError:
            snapshot[str(path)] = None
    return snapshot


def guard_changes(before, after):
    """The paths whose snapshot moved, with both values."""
    return [(path, before.get(path), after.get(path)) for path in sorted(set(before) | set(after))
            if before.get(path) != after.get(path)]


def stamp(value):
    if value is None:
        return "missing"
    return datetime.datetime.fromtimestamp(value[0] / 1e9).strftime("%Y-%m-%d %H:%M:%S.%f")


def guard_report(what, changes):
    """The loud line for a changed profile."""
    lines = [f"GUARD: the player's Godot profile changed during {what}:"]
    lines += [f"GUARD:   {path}: {stamp(a)} -> {stamp(b)}" for path, a, b in changes]
    return "\n".join(lines)


class Guarded:
    """A context that raises `Refusal` (status 4) when a guard path changed inside it."""

    def __init__(self, what, paths=None):
        self.what = what
        self.paths = guard_paths() if paths is None else paths

    def __enter__(self):
        self.before = guard_snapshot(self.paths)
        return self

    def __exit__(self, kind, value, trace):
        changes = guard_changes(self.before, guard_snapshot(self.paths))
        if changes:
            report = guard_report(self.what, changes)
            print(report, file=sys.stderr, flush=True)
            raise Refusal(report)
        return False


def refuse_player_path(path):
    """Refuses a path inside the player's Godot profile: tools work on copies."""
    path = Path(path).resolve()
    for real in guard_paths():
        real = real.resolve() if real.exists() else real
        if real.suffix != ".tres" and (path == real or path.is_relative_to(real)):
            raise Refusal(f"{path} is inside the player's Godot profile ({real}): copy it first")


# ---------------------------------------------------------------------------------------------
# Small helpers.

def run_logged(command, log, cwd=None, env=None, append=False):
    """Runs `command` with its output to `log`; returns the exit status."""
    log = Path(log)
    log.parent.mkdir(parents=True, exist_ok=True)
    with log.open("a" if append else "w") as out:
        out.write(f"$ {shlex.join(str(part) for part in command)}\n")
        out.flush()
        return subprocess.run([str(part) for part in command], cwd=cwd, env=env, stdout=out,
                              stderr=subprocess.STDOUT).returncode


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as source:
        for block in iter(lambda: source.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def write_json(path, value):
    """Writes `value` atomically (a reader never sees half a file)."""
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    temp = path.with_name(f".{path.name}.{os.getpid()}.tmp")
    temp.write_text(json.dumps(value, indent=1, sort_keys=True) + "\n")
    temp.replace(path)


def now():
    return datetime.datetime.now().isoformat(timespec="seconds")


def duration(seconds):
    seconds = int(seconds)
    if seconds >= 3600:
        return f"{seconds // 3600}h{seconds % 3600 // 60:02d}m"
    return f"{seconds // 60}m{seconds % 60:02d}s"


def pid_alive(pid):
    """Whether `pid` runs; a zombie (ended, not yet reaped by its parent) has ended."""
    try:
        os.kill(int(pid), 0)
    except (ProcessLookupError, ValueError, TypeError):
        return False
    except PermissionError:
        return True
    try:
        # An ended child of ours stays a zombie until reaped, and only /proc (Linux) tells a
        # zombie from a running process: reap it here (a running child answers 0).
        if os.waitpid(int(pid), os.WNOHANG)[0] != 0:
            return False
    except ChildProcessError:
        pass  # not our child: its own parent reaps it
    try:
        # The state follows the command name in parentheses, which may hold spaces.
        state = Path(f"/proc/{int(pid)}/stat").read_text().rsplit(")", 1)[1].split()[0]
        return state not in ("Z", "X")
    except (OSError, IndexError):
        return True


# What marks a folder as a round's: its friction log, chains, recorded builds or Godot profiles.
ROUND_MARKS = ("TOOL-LOG.md", "chain", "profiles")


def is_round(folder):
    """Whether `folder` is a round's folder: it holds a mark of `ROUND_MARKS` or a build's
    `bin/<tag>/build.json`. A checkout or the folder of many rounds holds none."""
    folder = Path(folder)
    return any((folder / mark).exists() for mark in ROUND_MARKS) or any(folder.glob("bin/*/build.json"))


def round_dir(value):
    """The round's folder: `--round`, else `METRUM_ROUND`, else the current folder when it is a
    round's (`is_round`)."""
    value = value or os.environ.get("METRUM_ROUND")
    if not value:
        if not is_round(Path.cwd()):
            raise Failure("name the round's directory: --round DIR or METRUM_ROUND (the current folder "
                          f"holds none of {', '.join(ROUND_MARKS)} or bin/<tag>/build.json)")
        value = Path.cwd()
    path = Path(value).resolve()
    path.mkdir(parents=True, exist_ok=True)
    return path


def git(wt, *args):
    result = subprocess.run(["git", "-C", str(wt), *args], capture_output=True, text=True)
    if result.returncode:
        raise Failure(f"git {' '.join(args)}: {result.stderr.strip()}")
    return result.stdout


def short(value, width=60):
    text = json.dumps(value, sort_keys=True) if not isinstance(value, str) else value
    return text if len(text) <= width else text[:width - 3] + "..."


# ---------------------------------------------------------------------------------------------
# build

BUILD_KINDS = ("bins", "so", "test")

# Each build profile's cargo arguments; its files land in rust/target/<profile>.
BUILD_PROFILES = {"release": ["--release"], "quick": ["--profile", "quick"], "debug": []}


def bin_names(wt):
    """The `[[bin]]` names of `wt`'s bridge crate; a worktree from before the crate split has one crate."""
    split = Path(wt) / "rust/game/Cargo.toml"
    text = (split if split.is_file() else Path(wt) / "rust/Cargo.toml").read_text()
    return re.findall(r'\[\[bin\]\]\s*\nname\s*=\s*"([^"]+)"', text)


def built_test_executables(messages):
    """The library test executables in cargo's JSON build messages, by the name they are kept under."""
    found = {}
    for line in messages.splitlines():
        try:
            message = json.loads(line)
        except ValueError:
            continue
        if (message.get("reason") == "compiler-artifact" and message.get("executable")
                and message.get("profile", {}).get("test")
                # The library's kinds (["cdylib", "rlib"] here), not a [[bin]], [[test]] or bench.
                and {"lib", "rlib", "cdylib"} & set(message.get("target", {}).get("kind", []))):
            name = TEST_EXECUTABLES.get(message["target"].get("name"))
            if name:
                found[name] = message["executable"]
    return found


def rust_changes(wt):
    """Changed and untracked paths under rust/ (what a build compiles)."""
    lines = git(wt, "status", "--porcelain", "--", "rust").splitlines()
    return sorted(line[3:] for line in lines)


def command_build(args, machine):
    wt = Path(args.wt).resolve()
    if not (wt / "rust/Cargo.toml").is_file():
        raise Failure(f"{wt} is not a worktree of the game (no rust/Cargo.toml)")
    rnd = round_dir(args.round)
    what = [kind.strip() for kind in args.what.split(",") if kind.strip()]
    unknown = sorted(set(what) - set(BUILD_KINDS))
    if unknown:
        raise Failure(f"--what {','.join(unknown)}: choose from {','.join(BUILD_KINDS)}")
    out = rnd / "bin" / args.tag
    log = rnd / "logs" / f"build-{args.tag}.log"
    log.parent.mkdir(parents=True, exist_ok=True)  # a round's first build may be of the tests alone
    # `quick`: release code in 16 codegen units, for city runs, scenes, stills and editor jobs; the
    # timing runner and the benchmarks refuse it (`TOOLS-75`). `debug`: the worktree's warm debug
    # profile, for a round that shoots stills of its own tree (slower to run).
    profile = args.profile
    if args.debug:
        if profile not in (None, "debug"):
            raise Failure(f"--debug with --profile {profile}: choose one")
        profile = "debug"
    profile = profile or "release"
    if profile not in BUILD_PROFILES:
        raise Failure(f"--profile {profile}: choose from {', '.join(BUILD_PROFILES)}")
    flags = BUILD_PROFILES[profile]
    release = wt / "rust/target" / profile
    files = {}
    started = time.monotonic()
    if "bins" in what or "so" in what:
        cargo = ["build"] + flags + (["--bins"] if "bins" in what else []) + (["--lib"] if "so" in what else [])
        if run_logged(slot(machine, cargo), log, cwd=wt / "rust"):
            raise Failure(f"build failed; see {log}")
        if "bins" in what:
            files.update({name: release / name for name in bin_names(wt)})
        if "so" in what:
            files["libmetrum_rise.so"] = release / "libmetrum_rise.so"
    if "test" in what:
        messages = rnd / "logs" / f"build-{args.tag}-test.jsonl"
        command = slot(machine, ["test"] + flags + ["--lib", "--no-run", "--message-format=json"])
        with messages.open("w") as stdout, log.open("a") as stderr:
            if subprocess.run(command, cwd=wt / "rust", stdout=stdout, stderr=stderr).returncode:
                raise Failure(f"test build failed; see {log}")
        executables = built_test_executables(messages.read_text())
        if "lib-test" not in executables:
            raise Failure(f"no library test executable in {messages}")
        files.update({name: Path(path) for name, path in executables.items()})
    out.mkdir(parents=True, exist_ok=True)
    record = {"v": 1, "tag": args.tag, "worktree": str(wt), "commit": git(wt, "rev-parse", "HEAD").strip(),
              "dirty": rust_changes(wt), "profile": profile, "built": now(),
              "seconds": round(time.monotonic() - started, 1), "log": str(log), "files": {},
              # A test executable reads fixtures through its worktree's path (CARGO_MANIFEST_DIR);
              # `clean` keeps that worktree while the executable is kept.
              "needs_worktree": str(wt) if "lib-test" in files else None}
    for name, source in files.items():
        if not source.is_file():
            raise Failure(f"{source} was not built")
        shutil.copy2(source, out / name)
        record["files"][name] = {"sha256": sha256(out / name), "size": (out / name).stat().st_size}
    previous = out / "build.json"
    if previous.is_file():
        # Earlier kinds of the same tag stay listed (a tag built in two calls), of this profile only:
        # the record states one profile for all its files.
        old = json.loads(previous.read_text())
        if old.get("commit") == record["commit"] and old.get("profile", "release") == profile:
            for name, entry in old.get("files", {}).items():
                if name not in record["files"] and (out / name).is_file():
                    record["files"][name] = entry
            record["needs_worktree"] = record["needs_worktree"] or old.get("needs_worktree")
    write_json(out / "build.json", record)
    text = [f"built {args.tag}: {record['commit'][:10]}{' dirty' if record['dirty'] else ''}, {profile}, "
            f"{', '.join(sorted(record['files']))} in {duration(record['seconds'])} -> {out}"]
    if record["needs_worktree"]:
        text.append(f"lib-test needs {wt}: `clean` keeps it while {out}/lib-test is kept")
    return OK, record, text


def load_build(rnd, tag):
    path = rnd / "bin" / tag / "build.json"
    if not path.is_file():
        raise Failure(f"no build {tag}: {path} is missing (tools/game.py build --tag {tag})")
    return json.loads(path.read_text())


def build_file(rnd, tag, name):
    record = load_build(rnd, tag)
    path = rnd / "bin" / tag / name
    if name not in record["files"] or not path.is_file():
        raise Missing(f"build {tag} has no {name} (built: {', '.join(sorted(record['files']))})")
    return path, record


# ---------------------------------------------------------------------------------------------
# worktree new, and the isolated import (`TOOLS-51`)

def isolated_import(wt, rnd, machine, label="import"):
    """Fills `wt`'s godot/.godot with a headless import in a throwaway profile, the player's
    profile guarded. A first `./run.sh --test` would otherwise import on the real profile."""
    profiles = rnd / "profiles"
    profiles.mkdir(parents=True, exist_ok=True)
    profile = Path(tempfile.mkdtemp(prefix="import.", dir=profiles))
    env = godot_isolated.isolated_env(profile)
    env["HOME"] = str(profile)
    log = rnd / "logs" / f"{label}.log"
    command = locked(machine, ["timing-shared"], ["godot", "--headless", "--path", wt / "godot", "--import"])
    with Guarded(f"the isolated import of {wt}"):
        status = run_logged(command, log, cwd=wt / "godot", env=env)
    if not (wt / "godot/.godot").is_dir():
        raise Failure(f"the import left no {wt}/godot/.godot (exit {status}); see {log}, profile {profile}")
    shutil.rmtree(profile, ignore_errors=True)
    return status, log


def lfs_noise(wt):
    """The worktree's changed paths that are Git LFS files (`filter=lfs`), the checkout's noise
    (`TOOLS-54` G3: 12 `screenshots/` files show as modified in every worktree), and the other
    changed or untracked-but-staged paths."""
    changed = [line[3:].split(" -> ")[-1] for line in git(wt, "status", "--porcelain", "--untracked-files=no").splitlines()]
    if not changed:
        return [], []
    attrs = git(wt, "check-attr", "filter", "--", *changed).splitlines()
    lfs = {line.split(": ")[0] for line in attrs if line.endswith(": filter: lfs")}
    return [p for p in changed if p in lfs], [p for p in changed if p not in lfs]


def command_worktree_rebase(args, machine):
    """The worktree's branch replayed onto `--onto` (default dev) without `git rebase`, which
    refuses while the LFS noise shows as changes (and `git stash` is not used): `git replay`
    writes the new commits, the branch ref moves, and the worktree is reset to it. Refused with
    any other uncommitted change; a conflict leaves everything as it was."""
    wt = Path(args.name).resolve()
    onto = args.onto
    branch = git(wt, "symbolic-ref", "--quiet", "--short", "HEAD").strip()
    noise, real = lfs_noise(wt)
    if real:
        raise Failure(f"{wt} has uncommitted changes: {', '.join(real[:6])}: commit them first")
    old = git(wt, "rev-parse", "HEAD").strip()
    target = git(wt, "rev-parse", f"{onto}^{{commit}}").strip()
    if git(wt, "merge-base", old, target).strip() == target:
        return OK, {"worktree": str(wt), "branch": branch, "head": old}, [f"{branch} already contains {onto}"]
    # Older `git replay` prints the ref updates for `update-ref --stdin`; newer ones (2.52 on)
    # move the branch themselves unless told `--ref-action=print`.
    replay = subprocess.run(["git", "-C", str(wt), "replay", "--onto", target, f"{target}..{branch}"],
                            capture_output=True, text=True)
    if replay.returncode:
        raise Failure(f"git replay of {branch} onto {onto} stopped (nothing changed): "
                      f"{(replay.stderr or replay.stdout).strip()[:300]}; rebase by hand")
    if replay.stdout.strip():
        update = subprocess.run(["git", "-C", str(wt), "update-ref", "--stdin"], input=replay.stdout,
                                capture_output=True, text=True)
        if update.returncode:
            raise Failure(f"git update-ref: {update.stderr.strip()}")
    if git(wt, "rev-parse", f"refs/heads/{branch}").strip() == old:
        raise Failure(f"git replay left {branch} at {old[:10]}; rebase by hand")
    git(wt, "reset", "--quiet", "--hard", "HEAD")
    subprocess.run(["git", "lfs", "checkout", "godot"], cwd=wt, capture_output=True)
    new = git(wt, "rev-parse", "HEAD").strip()
    count = git(wt, "rev-list", "--count", f"{target}..{new}").strip()
    return OK, {"worktree": str(wt), "branch": branch, "old": old, "head": new, "onto": target, "noise": noise}, [
        f"{branch}: {count} commit(s) replayed onto {onto} {target[:10]}; head {old[:10]} -> {new[:10]}"
        + (f"; {len(noise)} LFS noise file(s) ignored" if noise else "")]


def command_worktree(args, machine):
    rnd = round_dir(args.round)
    path = Path(args.name) if "/" in args.name else rnd / args.name
    path = path.resolve()
    if path.exists():
        raise Failure(f"{path} exists")
    add = ["worktree", "add"] + (["-b", args.branch] if args.branch else ["--detach"]) + [str(path), args.ref]
    git(ROOT, *add)
    subprocess.run(["git", "lfs", "checkout", "godot"], cwd=path, capture_output=True)
    commit = git(path, "rev-parse", "HEAD").strip()
    record = {"v": 1, "worktree": str(path), "commit": commit, "branch": args.branch, "import": None}
    text = [f"worktree {path} at {commit[:10]}" + (f" on {args.branch}" if args.branch else " (detached)")]
    if not args.no_import:
        status, log = isolated_import(path, rnd, machine, f"import-{path.name}")
        record["import"] = {"status": status, "log": str(log)}
        text.append(f"isolated import done (exit {status}); godot/.godot filled; log {log}")
    return OK, record, text


# ---------------------------------------------------------------------------------------------
# packs copy, packs freeze

def source_record(source):
    """What a copy of the pack folder `source` came from: its Git commit, the commit's date and
    how many paths differ from it (`git status`, read only: `--no-optional-locks` keeps git from
    refreshing the index), or no commit for a folder outside Git."""
    record = {"v": 1, "pack": source.name, "copied": now(), "commit": None}
    if not (source / ".git").exists():
        return record
    read = lambda *args: subprocess.run(["git", "--no-optional-locks", "-C", str(source), *args],
                                        capture_output=True, text=True)
    head = read("log", "-1", "--format=%H %cI")
    status = read("status", "--porcelain")
    if head.returncode or status.returncode:
        return record
    commit, _, date = head.stdout.strip().partition(" ")
    return dict(record, commit=commit, commit_date=date, uncommitted=len(status.stdout.splitlines()))


def command_packs(args, machine):
    """Copies the player's packs (read only) into the round's `mods/`, without their `.git`
    entries, so the round's tools and Godot runs work on copies. Beside each copy,
    `<name>.source.json` records its source's commit (`source_record`), which `packs freeze`
    writes into the frozen pack's record."""
    rnd = round_dir(args.round)
    source = godot_isolated.player_mods()
    names = list(args.names) or sorted(p.name for p in source.iterdir() if p.is_dir())
    target = Path(args.to).resolve() if args.to else rnd / "mods"
    copied = []
    for name in names:
        if not (source / name).is_dir():
            raise Failure(f"the player has no pack {name} (packs: {', '.join(sorted(p.name for p in source.iterdir()))})")
        if (target / name).exists():
            raise Failure(f"{target / name} exists: a round keeps one copy; delete it to copy again")
        record = source_record(source / name)
        shutil.copytree(source / name, target / name, symlinks=True,
                        ignore=godot_isolated.without_git(source / name, 0))
        write_json(target / f"{name}.source.json", record)
        copied.append(name)
    return OK, {"copied": copied, "to": str(target)}, [f"copied {', '.join(copied)} to {target}"]


# The frozen test pack (`TOOLS-57`): its id and folder under godot/, the live Kuopio assets it
# holds, and the files beside it. The library's embedded list (`assets/test_pack.rs`) names
# the same assets; a library test checks the folder against it and against the digests.
FROZEN_PACK = "kuopio-test"
FROZEN_FOLDER = "tests/mods/" + FROZEN_PACK
FROZEN_ASSETS = (
    "building.residential.house_1", "building.residential.house_1_level_2",
    "building.residential.house_1_left", "building.residential.house_1_left_level_2",
    "building.residential.house_1_right", "building.residential.house_1_right_level_2",
    "building.residential.rowhouse_1", "building.commercial.kiosk_1", "building.commercial.barber_1",
    "building.commercial.pharmacy_1", "building.commercial.grocery_store_1",
    "building.industrial.food_processing_factory_1", "building.industrial.machinery_factory_1",
    "building.agricultural.grain_farm_1", "building.industrial.coal_mine_1", "building.power.power_plant_1",
    "building.industrial.steel_mill_1", "building.industrial.electronics_plant_1",
    "building.industrial.components_factory_1", "building.industrial.furniture_factory_1",
    "building.industrial.paper_mill_1", "building.commercial.office_1", "building.commercial.fuel_station_small_1",
    "building.commercial.restaurant_1", "building.commercial.clinic_1", "building.commercial.service_station_1",
    "building.commercial.home_goods_store_1")
# The bounds file holds every part's LOD0 bounds of the frozen pack and of the bundled parking
# pack, whose small lot the hillside fixture places beside it (folders under godot/).
BOUNDS_FILE = "tests/lod0_bounds.txt"
BOUNDS_PACKS = (FROZEN_FOLDER, "bootstrap/mods/parking")
# `<digest>  <path>` per guarded entry, paths under godot/tests (`frozen_pack_digests`).
DIGEST_FILE = "tests/frozen_pack.sha256"
FREEZE_RECORD = "freeze.toml"
# What Godot imports: such a pack file gets a `keep` sidecar, as the other packs' files have, so
# the editor never imports it (`TOOLS-15`); the list is run.sh's import check's.
IMPORTED_SUFFIXES = {".png", ".jpg", ".jpeg", ".exr", ".hdr", ".svg", ".glb", ".gltf"}
KEEP_IMPORT = '[remap]\n\nimporter="keep"\n'
LFS_POINTER = b"version https://git-lfs.github.com/spec/v1"


def seeded(name):
    """The bootstrap's rule for a pack's files (`assets::bundled::seeds`): no hidden entry and no
    `.import` sidecar."""
    return not name.startswith(".") and not name.endswith(".import")


def content_sha256(path):
    """A file's SHA-256, or, for a Git LFS pointer stub, the SHA-256 of the content it names (its
    `oid`), so a checkout without the LFS files gives the same digest."""
    with open(path, "rb") as handle:
        head = handle.read(len(LFS_POINTER))
    if head == LFS_POINTER:
        match = re.search(r"^oid sha256:([0-9a-f]{64})$", Path(path).read_text(), re.M)
        if match:
            return match.group(1)
    return sha256(path)


def folder_digest(root):
    """The SHA-256 of `<content_sha256>  <path>` lines over every seeded file under `root`,
    sorted by path: `assets::bundled::folder_digest`, with LFS stubs read through their oid."""
    files = sorted(str(path.relative_to(root)) for path in root.rglob("*")
                   if path.is_file() and not path.is_symlink()
                   and all(seeded(part) for part in path.relative_to(root).parts))
    lines = "".join(f"{content_sha256(root / relative)}  {relative}\n" for relative in files)
    return hashlib.sha256(lines.encode()).hexdigest()


def frozen_pack_digests(godot):
    """The digest file's text for the checkout's `godot/`: the frozen pack's folder digest and
    the bounds file's SHA-256, a `sha256sum` line each, sorted by path."""
    lines = [f"{sha256(godot / BOUNDS_FILE)}  {Path(BOUNDS_FILE).relative_to('tests')}",
             f"{folder_digest(godot / FROZEN_FOLDER)}  {Path(FROZEN_FOLDER).relative_to('tests')}"]
    return "".join(f"{line}\n" for line in sorted(lines, key=lambda line: line[66:]))


def raised_version(version):
    major, minor, _ = (int(part) for part in version.split("."))
    return f"{major}.{minor + 1}.0"


def frozen_pack_toml(source_text, version):
    """The live pack's `pack.toml` with the frozen pack's id, name, version and description; its
    author and licence kept."""
    fields = {"pack_id": FROZEN_PACK, "display_name": "Kuopio (frozen test pack)", "version": version,
              "description": "A frozen copy of Kuopio assets for the repository's tests (TOOLS-57), "
                             "not shipped: refreshed only by `tools/game.py packs freeze`."}
    text = source_text
    for key, value in fields.items():
        line = f"{key} = {json.dumps(value)}"
        text, count = re.subn(rf"^{key} = .*$", lambda _: line, text, count=1, flags=re.M)
        if not count:
            text = text.rstrip("\n") + f"\n{line}\n"
    return text


def freeze_record(source, version, assets):
    commit = source.get("commit")
    lines = ["# The freeze record of the frozen test pack (TOOLS-57), written by `tools/game.py packs freeze`:",
             "# the live pack it was copied from and when. Not read by the game.",
             f"source_pack = {json.dumps(source.get('pack', 'kuopio'))}",
             f"source_version = {json.dumps(source['version'])}",
             f"source_commit = {json.dumps(commit or 'none (not a Git folder)')}"]
    if commit:
        lines += [f"source_commit_date = {json.dumps(source.get('commit_date', ''))}",
                  f"source_uncommitted_paths = {source.get('uncommitted', 0)}"]
    lines += [f"copied = {json.dumps(source.get('copied', ''))}",
              f"frozen = {json.dumps(datetime.date.today().isoformat())}",
              f"version = {json.dumps(version)}",
              "assets = [", *(f"    {json.dumps(asset)}," for asset in assets), "]"]
    return "\n".join(lines) + "\n"


def bounds_lines(binary, folders):
    """`<pack:asset>\t<part>\t<min x y z>\t<max x y z>` per part of the pack `folders`, from
    `metrum-game bounds` (each part's LOD0 model through `glb_bounds`, the game's import's
    reader), the floats as the tool printed them (`f32` shortest text), sorted."""
    with tempfile.TemporaryDirectory() as scratch:
        out = Path(scratch) / "bounds.jsonl"
        done = subprocess.run([str(binary), "bounds", "--packs", ",".join(str(f) for f in folders), "--out", str(out),
                               "--quiet"], capture_output=True, text=True)
        if done.returncode:
            raise Failure(f"metrum-game bounds failed: {done.stderr.strip() or done.stdout.strip()}")
        rows = [json.loads(line, parse_float=str, parse_int=str) for line in out.read_text().splitlines() if line]
    summary = rows.pop() if rows and "part" not in rows[-1] else {}
    if summary.get("model_warnings") not in (None, 0, "0"):
        raise Failure(f"metrum-game bounds could not read every model: {summary}")
    lines = []
    for row in rows:
        asset, _, part = row["part"].partition("|")
        lines.append("\t".join([asset, part, " ".join(row["min"]), " ".join(row["max"])]))
    return sorted(lines)


def stage_frozen(copy, stage, assets):
    """The pack copy's `assets` and their ledgers under the staging folder `stage`: no thumbnail,
    a `keep` sidecar beside each file Godot imports."""
    shutil.rmtree(stage, ignore_errors=True)
    skip = lambda folder, names: {n for n in names if n == "thumbnail.webp" or not seeded(n)}
    for asset in assets:
        shutil.copytree(copy / "assets" / asset, stage / "assets" / asset, ignore=skip)
        ledger = copy / "model_sources" / f"{asset}.json"
        if ledger.is_file():
            (stage / "model_sources").mkdir(exist_ok=True)
            shutil.copy2(ledger, stage / "model_sources" / ledger.name)
    for path in sorted(stage.rglob("*")):
        if path.is_file() and path.suffix.lower() in IMPORTED_SUFFIXES:
            path.with_name(path.name + ".import").write_text(KEEP_IMPORT)


def added_record(text, source, version, assets):
    """The freeze record `text` with `assets` appended to its list and one `[[added]]` table; the
    whole freeze's own fields stay."""
    head, end, tail = text.partition("\n]\n")
    commit = source.get("commit")
    lines = ["[[added]]", f"assets = {json.dumps(assets)}", f"source_version = {json.dumps(source['version'])}",
             f"source_commit = {json.dumps(commit or 'none (not a Git folder)')}"]
    if commit:
        lines.append(f"source_commit_date = {json.dumps(source.get('commit_date', ''))}")
    lines += [f"copied = {json.dumps(source.get('copied', ''))}",
              f"frozen = {json.dumps(datetime.date.today().isoformat())}",
              f"version = {json.dumps(version)}"]
    return head + "".join(f"\n    {json.dumps(asset)}," for asset in assets) + end + tail + "\n" + "\n".join(lines) + "\n"


def freeze_add(copy, source, godot, binary, assets):
    """`packs freeze --add`: the copy's `assets` put into the frozen pack that stands. No file of
    an asset frozen before and no line of the bounds file changes: the new assets are staged
    alone, their parts' bounds read there and merged into the file."""
    target = godot / FROZEN_FOLDER
    if not (target / FREEZE_RECORD).is_file():
        raise Failure(f"no frozen pack in {target}: --add puts assets into one (freeze it whole first)")
    record = (target / FREEZE_RECORD).read_text()
    held = set(tomllib.loads(record)["assets"])
    held.update(path.name for path in (target / "assets").iterdir())
    again = [asset for asset in assets if asset in held]
    if again:
        raise Failure(f"already frozen: {', '.join(again)} (--add never freezes an asset again)")
    pack_toml = (target / "pack.toml").read_text()
    version = raised_version(tomllib.loads(pack_toml)["version"])
    stage = target.with_name(f".{FROZEN_PACK}.staging")
    stage_frozen(copy, stage, assets)
    pack_toml = re.sub(r"^version = .*$", f'version = "{version}"', pack_toml, count=1, flags=re.M)
    (stage / "pack.toml").write_text(pack_toml)
    bounds = bounds_lines(binary, [stage])
    foreign = [line for line in bounds if line.split("\t")[0].partition(":")[2] not in assets]
    if foreign:
        raise Failure(f"metrum-game bounds named a part of no added asset: {foreign[0]}")
    for part in ("assets", "model_sources"):
        for path in sorted((stage / part).iterdir()) if (stage / part).is_dir() else ():
            (target / part).mkdir(exist_ok=True)
            path.rename(target / part / path.name)
    shutil.rmtree(stage)
    (target / "pack.toml").write_text(pack_toml)
    (target / FREEZE_RECORD).write_text(added_record(record, source, version, assets))
    lines = (godot / BOUNDS_FILE).read_text().splitlines()
    header = [line for line in lines if line.startswith("#")]
    rows = sorted([line for line in lines if not line.startswith("#")] + bounds)
    (godot / BOUNDS_FILE).write_text("".join(f"{line}\n" for line in header + rows))
    (godot / DIGEST_FILE).write_text(frozen_pack_digests(godot))
    return OK, {"pack": FROZEN_PACK, "folder": str(target), "version": version, "added": assets,
                "parts": len(bounds), "source": source}, [
        f"added {', '.join(assets)} of {copy} ({source.get('commit') or 'no commit'}) to {FROZEN_PACK} {version} in "
        f"{target}: {len(bounds)} parts' bounds; digests in {godot / DIGEST_FILE}"]


def command_freeze(args, machine):
    """`packs freeze --from COPY --tag T`: the frozen test pack written from a copy of the live
    pack (`packs copy`, never the live folder): the `FROZEN_ASSETS` folders with their models
    and ledgers, no thumbnails, each imported file with a `keep` sidecar; `pack.toml` with the
    pack's own id and a raised version; the freeze record; the bounds file (build T's
    `metrum-game bounds`); the digest file. The folder is replaced whole; with `--add ID[,ID]` it
    stays and only the named assets are put into it (`freeze_add`)."""
    if not (args.source and args.tag) or args.names:
        raise Failure("packs freeze --from PACK_COPY --tag T [--add ID[,ID]] [--to GODOT_DIR]")
    copy = Path(args.source).resolve()
    refuse_player_path(copy)
    godot = Path(args.to).resolve() if args.to else ROOT / "godot"
    record_file = copy.parent / f"{copy.name}.source.json"
    if not record_file.is_file():
        raise Failure(f"no {record_file.name} beside {copy}: take the copy with `tools/game.py packs copy {copy.name}`, "
                      "which records the commit it came from")
    added = list(dict.fromkeys(asset.strip() for asset in (args.add or "").split(",") if asset.strip()))
    if args.add is not None and not added:
        raise Failure("packs freeze --add ID[,ID]: no asset named")
    missing = [asset for asset in added or FROZEN_ASSETS if not (copy / "assets" / asset / "asset.toml").is_file()]
    if missing:
        raise Failure(f"{copy} lacks {', '.join(missing)}")
    binary, _ = build_file(round_dir(args.round), args.tag, "metrum-game")
    source_toml = (copy / "pack.toml").read_text()
    source = dict(json.loads(record_file.read_text()), version=tomllib.loads(source_toml)["version"])
    if added:
        return freeze_add(copy, source, godot, binary, added)
    target = godot / FROZEN_FOLDER
    version = raised_version(tomllib.loads((target / "pack.toml").read_text())["version"]) \
        if (target / "pack.toml").is_file() else "1.0.0"
    stage = target.with_name(f".{FROZEN_PACK}.staging")
    stage_frozen(copy, stage, FROZEN_ASSETS)
    (stage / "pack.toml").write_text(frozen_pack_toml(source_toml, version))
    (stage / FREEZE_RECORD).write_text(freeze_record(source, version, FROZEN_ASSETS))
    bounds = bounds_lines(binary, [stage] + [godot / folder for folder in BOUNDS_PACKS[1:]])
    header = ("# LOD0 bounds of the frozen test pack's and the bundled parking pack's parts (TOOLS-57), written by\n"
              "# `tools/game.py packs freeze`: pack:asset, part, min x y z, max x y z (metres, f32, as glb_bounds reads them)\n")
    shutil.rmtree(target, ignore_errors=True)
    stage.rename(target)
    (godot / BOUNDS_FILE).write_text(header + "".join(f"{line}\n" for line in bounds))
    (godot / DIGEST_FILE).write_text(frozen_pack_digests(godot))
    files = [path for path in target.rglob("*") if path.is_file() and seeded(path.name)]
    unique = {sha256(path): path.stat().st_size for path in files}
    record = {"pack": FROZEN_PACK, "folder": str(target), "version": version, "assets": len(FROZEN_ASSETS),
              "files": len(files), "bytes": sum(path.stat().st_size for path in files),
              "unique_bytes": sum(unique.values()), "parts": len(bounds), "source": source}
    return OK, record, [
        f"froze {len(FROZEN_ASSETS)} assets of {copy} ({source.get('commit') or 'no commit'}) as {FROZEN_PACK} "
        f"{version} in {target}: {record['files']} files, {record['bytes'] / 2**20:.1f} MiB "
        f"({record['unique_bytes'] / 2**20:.1f} MiB unique); {len(bounds)} parts' bounds; digests in {godot / DIGEST_FILE}"]


# ---------------------------------------------------------------------------------------------
# Comparing JSON products

def strip_keys(value, ignore):
    if isinstance(value, dict):
        return {key: strip_keys(item, ignore) for key, item in value.items() if key not in ignore}
    if isinstance(value, list):
        return [strip_keys(item, ignore) for item in value]
    return value


def canonical(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"))


def field_diffs(a, b, path="", out=None, limit=8):
    """(path, a, b) of the leaves that differ; types count (1 and 1.0 differ)."""
    out = [] if out is None else out
    if len(out) >= limit:
        return out
    if isinstance(a, dict) and isinstance(b, dict):
        for key in sorted(set(a) | set(b)):
            sub = f"{path}.{key}" if path else str(key)
            if key not in a or key not in b:
                out.append((sub, a.get(key, "<absent>"), b.get(key, "<absent>")))
            else:
                field_diffs(a[key], b[key], sub, out, limit)
    elif isinstance(a, list) and isinstance(b, list) and len(a) == len(b):
        for index, (x, y) in enumerate(zip(a, b)):
            field_diffs(x, y, f"{path}[{index}]", out, limit)
    elif type(a) is not type(b) or a != b:
        out.append((path or ".", a, b))
    return out


def rows_of(value, key_fields=()):
    """A product's rows keyed for joining: product lines by everything but `row`, a list of
    objects by `key_fields` (else by position), anything else as one row."""
    if isinstance(value, list):
        rows = {}
        for index, item in enumerate(value):
            if isinstance(item, dict) and "row" in item and not key_fields:
                key = canonical({k: v for k, v in item.items() if k != "row"})
                rows[key] = item["row"]
            elif isinstance(item, dict) and key_fields:
                rows[canonical({field: item.get(field) for field in key_fields})] = item
            else:
                rows[f"#{index}"] = item
        return rows
    return {"": value}


def sqlite_tables(path):
    """A SQLite file's tables as product lines, one a table: its row count and the SHA-256 of its
    rows as a multiset (row order is storage, not content), so `compare files --tables` names the
    tables two saves differ in (`PERF-41`: two builds' benchmark cities)."""
    import sqlite3
    connection = sqlite3.connect(f"file:{path}?mode=ro", uri=True)
    try:
        names = [row[0] for row in connection.execute(
            "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")]
        lines = []
        for name in names:
            rows = connection.execute(f'SELECT * FROM "{name}"')
            digests = sorted(hashlib.sha256(repr(row).encode()).digest() for row in rows)
            lines.append({"table": name, "row": {"rows": len(digests),
                                                 "sha256": hashlib.sha256(b"".join(digests)).hexdigest()}})
    finally:
        connection.close()
    return lines


def read_product(path, tables=False):
    """A JSON file, a JSON-lines file as a list, a SQLite file's tables with `tables`, or any
    other file (a save, an image) as its SHA-256 and size."""
    path = Path(path)
    if tables and path.suffix == ".sqlite":
        return sqlite_tables(path)
    if path.suffix not in (".json", ".jsonl"):
        return {"sha256": sha256(path), "size": path.stat().st_size}
    text = path.read_text()
    if path.suffix == ".jsonl":
        return [json.loads(line) for line in text.splitlines() if line.strip()]
    try:
        return json.loads(text)
    except json.JSONDecodeError as error:
        # A test's `.json` product written as JSON lines (one object a line).
        if error.msg != "Extra data":
            raise
        return [json.loads(line) for line in text.splitlines() if line.strip()]


def worse_fields(base_row, branch_row, worse):
    """(field, base, branch) of the `worse` fields (lower is better) the branch's row raises."""
    number = lambda value: isinstance(value, (int, float)) and not isinstance(value, bool)
    if not (isinstance(base_row, dict) and isinstance(branch_row, dict)):
        return []
    return [(field, base_row.get(field), branch_row.get(field)) for field in worse
            if number(base_row.get(field)) and number(branch_row.get(field))
            and branch_row[field] > base_row[field]]


def compare_values(base, branch, key_fields=(), ignore=(), worse=()):
    base_rows = rows_of(strip_keys(base, set(ignore)), key_fields)
    branch_rows = rows_of(strip_keys(branch, set(ignore)), key_fields)
    differs, raised = [], []
    for key in base_rows:
        if key in branch_rows and canonical(base_rows[key]) != canonical(branch_rows[key]):
            differs.append({"key": key, "fields": field_diffs(base_rows[key], branch_rows[key])})
            fields = worse_fields(base_rows[key], branch_rows[key], worse)
            if fields:
                raised.append({"key": key, "fields": fields})
    result = {"rows": len(set(base_rows) | set(branch_rows)),
              "only_base": [key for key in base_rows if key not in branch_rows],
              "only_branch": [key for key in branch_rows if key not in base_rows],
              "differs": differs}
    if worse:
        result["worse"] = raised
    return result


def compare_paths(base, branch, key_fields=(), ignore=(), worse=(), tables=False):
    """Compares two product files, or two folders file by file (`.json`, `.jsonl`; `.sqlite`
    table by table with `tables`)."""
    base, branch = Path(base), Path(branch)
    if base.is_dir() and branch.is_dir():
        # Side files hold times and paths, logs and errors are not products.
        names = lambda folder: {p.relative_to(folder).as_posix() for p in folder.rglob("*")
                                if p.is_file() and p.name != "build.json" and p.suffix not in (".log", ".err")
                                and not p.name.endswith(".side.json")}
        result = {"files": 0, "rows": 0, "only_base": [], "only_branch": [], "differs": []}
        if worse:
            result["worse"] = []
        base_names, branch_names = names(base), names(branch)
        result["only_base"] += [f"{name}: the file" for name in sorted(base_names - branch_names)]
        result["only_branch"] += [f"{name}: the file" for name in sorted(branch_names - base_names)]
        for name in sorted(base_names & branch_names):
            one = compare_values(read_product(base / name, tables), read_product(branch / name, tables),
                                 key_fields, ignore, worse)
            result["files"] += 1
            result["rows"] += one["rows"]
            for field in ("only_base", "only_branch"):
                result[field] += [f"{name}: {key}" for key in one[field]]
            result["differs"] += [dict(entry, key=f"{name}: {entry['key']}") for entry in one["differs"]]
            result.get("worse", []).extend(dict(entry, key=f"{name}: {entry['key']}")
                                           for entry in one.get("worse", []))
        return result
    return compare_values(read_product(base, tables), read_product(branch, tables), key_fields, ignore,
                          worse)


def key_text(key):
    """A row key as `field=value` pairs (the join key of a product line or `--key` fields)."""
    prefix, _, body = key.rpartition(": ") if key.endswith("}") and ": {" in key else ("", "", key)
    try:
        value = json.loads(body)
    except ValueError:
        return key
    if not isinstance(value, dict):
        return key
    pairs = " ".join(f"{name}={short(item, 44) if not isinstance(item, str) else item.rsplit('.', 1)[-1]}"
                     for name, item in value.items())
    return f"{prefix}: {pairs}" if prefix else pairs


def compare_text(result, rows, diff_path=None):
    changed = len(result["differs"]) + len(result["only_base"]) + len(result["only_branch"])
    files = f" in {result['files']} files" if "files" in result else ""
    if not changed:
        return OK, [f"equal: {result['rows']} rows{files}"]
    text = [f"differs: {len(result['differs'])} of {result['rows']} rows{files} changed, "
            f"{len(result['only_base'])} only in base, {len(result['only_branch'])} only in branch"
            + (f"; full diff {diff_path}" if diff_path else "")]
    if "worse" in result:
        # `--worse`: the rows whose named fields the branch raises (lower is better), first.
        text.append(f"worse: {len(result['worse'])} rows raise a --worse field")
        for entry in result["worse"][:rows]:
            fields = "; ".join(f"{path} {short(a, 24)} -> {short(b, 24)}" for path, a, b in entry["fields"])
            text.append(f"  worse {short(key_text(entry['key']), 86)}: {fields}")
    for entry in result["differs"][:rows]:
        fields = "; ".join(f"{path} {short(a, 24)} -> {short(b, 24)}" for path, a, b in entry["fields"][:4])
        text.append(f"  {short(key_text(entry['key']), 90)}: {fields}")
    for field, label in (("only_base", "only in base"), ("only_branch", "only in branch")):
        for key in result[field][:max(0, rows - len(text) + 1)]:
            text.append(f"  {label}: {short(key_text(key), 90)}")
    return NO, text


# ---------------------------------------------------------------------------------------------
# compare

def run_product(rnd, tag, product, out, machine):
    binary, record = build_file(rnd, tag, "metrum-game")
    out.mkdir(parents=True, exist_ok=True)
    log = out / "product.log"
    status = run_logged(locked(machine, ["timing-shared"], [binary, "product", product, "--out", out]), log)
    if status == MISSING:
        raise Missing(f"build {tag} lacks a query of {product}: {log.read_text().strip().splitlines()[-1]}")
    if status:
        raise Failure(f"{tag}'s metrum-game product exited {status}; see {log}")
    return out / "product.jsonl"


def run_test_side(rnd, tag, name, var, out, machine, heavy):
    binary, record = build_file(rnd, tag, "lib-test")
    binary = executable_of(binary, name)
    wt = Path(record.get("needs_worktree") or record["worktree"])
    if not (wt / "rust").is_dir():
        raise Failure(f"{tag}'s test executable needs its worktree {wt}, which is gone")
    out.mkdir(parents=True, exist_ok=True)
    target = out / f"{name.rsplit('::', 1)[-1]}.json"
    # An earlier run's output never stands in for this one's.
    shutil.rmtree(target) if target.is_dir() else target.unlink(missing_ok=True)
    env = dict(os.environ, **{var: str(target)})
    command = [binary, name, "--exact", "--ignored", "--nocapture", "--test-threads=1"]
    status = run_logged(locked(machine, ["run", "timing-shared"] if heavy else ["timing-shared"], command),
                        out / "test.log", cwd=wt / "rust", env=env)
    text = (out / "test.log").read_text()
    if status or "1 passed" not in text:
        raise Failure(f"{tag}: {name} did not pass (exit {status}); see {out / 'test.log'}")
    if not target.exists():  # a file, or a folder of products (saves, views)
        raise Failure(f"{tag}: {name} wrote nothing to ${var}")
    return target


def asset_dirs(pack):
    pack = Path(pack)
    return [d for d in sorted((pack / "assets").glob("*/")) if (d / "asset.toml").is_file()]


def run_asset_check(rnd, tag, pack, out, machine):
    binary, _ = build_file(rnd, tag, "metrum-asset")
    out.mkdir(parents=True, exist_ok=True)
    with Held(machine):
        for folder in asset_dirs(pack):
            with (out / f"{folder.name}.json").open("w") as stdout, (out / f"{folder.name}.err").open("w") as err:
                subprocess.run([str(binary), "check", str(folder), "--json"], stdout=stdout, stderr=err)
    return out


def command_compare(args, machine):
    if args.what == "files":
        if len(args.inputs) != 2:
            raise Failure("compare files A B")
        base, branch = args.inputs
        out = Path(args.out).resolve() if args.out else None
        return finish_compare(compare_paths(base, branch, args.key_fields(), args.ignore_keys(),
                                            args.worse_keys(), args.tables), args, out)
    rnd = round_dir(args.round)
    if args.what == "asset-check" and len(args.inputs) == 2:
        return compare_two_packs(args, rnd, machine)
    if args.what == "place":
        return compare_place(args, rnd, machine)
    if not (args.base and args.branch):
        raise Failure("compare needs --base TAG and --branch TAG")
    if args.what == "sim02":
        sides = {}
        for tag in (args.base, args.branch):
            if tag == "recorded":
                sides[tag] = tag  # dev's recorded fingerprints: no build, no run
                continue
            artifacts = rnd / f"sim02-{tag}"
            if not (args.reuse and list(artifacts.glob("envelope-*.log"))):
                binary, _ = build_file(rnd, tag, "lib-test")
                command = locked(machine, ["run", "timing-shared"],
                                 [sys.executable, ROOT / "tools/sim02_gate.py", *args.checks.split(","),
                                  "--binary", binary, "--artifacts", artifacts])
                status = run_logged(command, rnd / "logs" / f"sim02-{tag}.log", cwd=ROOT)
                if status:
                    raise Failure(f"sim02 {tag} exited {status}; see {rnd / 'logs' / f'sim02-{tag}.log'}")
            sides[tag] = artifacts
        lines, record = digest_sim02(sides[args.base], sides[args.branch])
        moved = record["moved"]
        text = [record["summary"]] + [line for line in lines if " moved;" in line][:args.rows]
        if "recorded" in sides:
            recorded = json.loads(RECORDED_SIM02.read_text())
            record["recorded"] = {key: recorded.get(key) for key in ("commit", "recorded")}
            text.append(f"recorded: dev {recorded.get('commit')} ({recorded.get('recorded')})")
        return (NO if moved else OK), record, text
    names = args.inputs
    out = rnd / "compare" / (args.name or (Path(names[0].rsplit("::", 1)[-1]).stem if names else args.what))
    if args.what == "product":
        if not names:
            raise Failure("compare product needs product files")
        results = {}
        for product in names:
            folder = out if len(names) == 1 else out / Path(product).stem
            results[product] = [run_product(rnd, tag, Path(product).resolve(), folder / tag, machine)
                                for tag in (args.base, args.branch)]
        if len(names) == 1:
            return finish_compare(compare_paths(*results[names[0]], ignore=args.ignore_keys()), args, out)
        merged = {"rows": 0, "only_base": [], "only_branch": [], "differs": [], "files": len(names)}
        for product, (base, branch) in results.items():
            one = compare_paths(base, branch, ignore=args.ignore_keys())
            merged["rows"] += one["rows"]
            for field in ("only_base", "only_branch"):
                merged[field] += [f"{Path(product).stem}: {key}" for key in one[field]]
            merged["differs"] += [dict(e, key=f"{Path(product).stem}: {e['key']}") for e in one["differs"]]
        return finish_compare(merged, args, out)
    if args.what == "test":
        if len(names) != 1 or not args.out_env:
            raise Failure("compare test NAME --out-env VAR")
        sides = [run_test_side(rnd, tag, names[0], args.out_env, out / tag, machine, args.heavy)
                 for tag in (args.base, args.branch)]
        return finish_compare(compare_paths(*sides, args.key_fields(), args.ignore_keys(), args.worse_keys()),
                              args, out)
    if args.what == "asset-check":
        if len(names) != 1:
            raise Failure("compare asset-check PACK (a copy of a pack)")
        refuse_player_path(names[0])
        sides = [run_asset_check(rnd, tag, names[0], out / tag, machine) for tag in (args.base, args.branch)]
        ignore = args.ignore_keys() or ("elapsed_ms", "foot_ways_ms")
        return finish_compare(compare_paths(*sides, ignore=ignore), args, out)
    raise Failure(f"compare {args.what}: choose product, test, asset-check, sim02 or files")


def compare_two_packs(args, rnd, machine):
    """One build's `metrum-asset check --json` on two pack copies (before and after an edit),
    joined by asset folder."""
    tag = args.tag or args.branch or args.base
    if not tag:
        raise Failure("compare asset-check PACK_A PACK_B --tag T (one build, two pack copies)")
    for pack in args.inputs:
        refuse_player_path(pack)
    out = rnd / "compare" / (args.name or "asset-check-packs")
    sides = [run_asset_check(rnd, tag, pack, out / side, machine) for pack, side in zip(args.inputs, ("a", "b"))]
    ignore = args.ignore_keys() or ("elapsed_ms", "foot_ways_ms")
    status, record, text = finish_compare(compare_paths(*sides, ignore=ignore), args, out)
    # The ways table: every asset's door ways, spots, docks and place walks, A beside B, an
    # asset of A joined to its replacement in B by `--pair OLD=NEW` (a setback version).
    pairs = dict(pair.split("=", 1) for pair in args.pair)
    rows = ways_table(sides[0], sides[1], pairs)
    write_json(out / "ways.json", rows)
    lines = [ways_line(row) for row in rows]
    (out / "ways.txt").write_text("\n".join(lines) + "\n")
    record["ways"] = str(out / "ways.txt")
    text.append(f"ways: {sum(r['changed'] for r in rows)} of {len(rows)} assets' ways changed; {out / 'ways.txt'}")
    return status, record, text


PLACE_SWEEP = ["--climb", "0:0.26:0.01", "--across", "0,0.1"]


def compare_place(args, rnd, machine):
    """One build's `metrum-game place` grade sweep of every asset of two pack copies (before and
    after an asset edit), joined by asset folder or `--pair OLD=NEW`: per asset the cells built,
    the steepest street, and every cell A builds that B refuses, with B's reason."""
    tag = args.tag or args.branch
    if len(args.inputs) != 2 or not tag:
        raise Failure("compare place PACK_A PACK_B --tag T [--pair OLD=NEW]...")
    for pack in args.inputs:
        refuse_player_path(pack)
    binary, _ = build_file(rnd, tag, "metrum-game")
    out = rnd / "compare" / (args.name or "place-packs")
    sweep = shlex.split(args.sweep) if args.sweep else PLACE_SWEEP
    with Held(machine):
        for pack, side in zip(args.inputs, ("a", "b")):
            (out / side).mkdir(parents=True, exist_ok=True)
            for folder in asset_dirs(pack):
                with (out / side / f"{folder.name}.err").open("w") as err:
                    subprocess.run([str(binary), "place", "--asset", str(folder), *sweep, "--quiet",
                                    "--out", str(out / side / f"{folder.name}.jsonl")],
                                   stdout=subprocess.DEVNULL, stderr=err)
    pairs = {}
    for pair in args.pair:
        old, new = pair.split("=", 1)
        pairs.setdefault(old, []).append(new)
    names = sorted({p.stem for p in (out / "a").glob("*.jsonl")} | {p.stem for p in (out / "b").glob("*.jsonl")})
    replaced = {new for news in pairs.values() for new in news}
    in_a = {p.stem for p in (out / "a").glob("*.jsonl")}
    rows, lines = [], []
    for name in names:
        if name in replaced and name not in in_a:
            continue  # shown on its old asset's row
        for new in pairs.get(name, [name]):
            rows.append(place_row(out, name, new))
    for row in rows:
        lines.append(place_line(row))
    write_json(out / "place.json", rows)
    (out / "place.txt").write_text("\n".join(lines) + "\n")
    lost = [r for r in rows if r["lost"]]
    text = [f"place: {len(rows)} assets, {len(lost)} refuse cells A builds; {out / 'place.txt'}"]
    text += [place_line(r) for r in lost][:args.rows]
    return (NO if lost else OK), {"rows": rows, "table": str(out / "place.txt")}, text


def place_row(out, old, new):
    def load(path):
        if not path.is_file() or not path.stat().st_size:
            return None, None
        lines = [json.loads(line) for line in path.read_text().splitlines() if line.strip()]
        return {(r["climb"], r["across"], r["side"]): r for r in lines[:-1]}, lines[-1]
    (a, a_sum), (b, b_sum) = load(out / "a" / f"{old}.jsonl"), load(out / "b" / f"{new}.jsonl")
    row = {"asset": old, "as": new, "a": a_sum, "b": b_sum, "lost": [], "gained": 0}
    if a is None or b is None:
        return row
    for cell, before in a.items():
        after = b.get(cell, {})
        if before["verdict"] == "built" and after.get("verdict") != "built":
            row["lost"].append({"climb": cell[0], "across": cell[1], "side": cell[2], "reason": after.get("reason")})
    row["gained"] = sum(1 for c, r in b.items() if r["verdict"] == "built" and a.get(c, {}).get("verdict") != "built")
    return row


def place_line(row):
    name = row["asset"] if row["as"] == row["asset"] else f"{row['asset']} -> {row['as']}"
    summary = lambda s: "-" if s is None else f"{s['built']}/{s['cells']} built, steepest {round(s['steepest_built'], 3)}"
    text = f"{name}: {summary(row['a'])} -> {summary(row['b'])}"
    if row["lost"]:
        reasons = sorted({str(c["reason"]) for c in row["lost"]})
        first = min(c["climb"] for c in row["lost"])
        text += f"; refuses {len(row['lost'])} cells A builds, from climb {round(first, 3)} ({', '.join(reasons)})"
    if row["gained"]:
        text += f"; builds {row['gained']} cells A refuses"
    return text


def asset_ways(report):
    """An asset's ways from its `check --json`: each door way's length (None without a way),
    each spot's route kind and each dock's (None: rejected), and each place's walks to the door
    and the street, in metres to the centimetre."""
    if report is None:
        return None
    cm = lambda v: None if v is None else round(v, 2)
    foot = report.get("foot_ways") or {}
    doors = {e["label"]: cm((e.get("way") or {}).get("length_m")) for e in foot.get("entry_points", [])}
    access = report.get("access") or {}
    spots = {s["name"]: s.get("kind") if s.get("route") else None for s in access.get("spots", [])}
    docks = {d["name"]: "accepted" if d.get("route") else None for d in access.get("docks", [])}
    walks = {}
    for stop in foot.get("stops", []):
        to_door = [o.get("length_m") for o in stop.get("owners", [])]
        walks[stop["label"]] = [cm(min(to_door)) if to_door else None, cm((stop.get("street") or {}).get("length_m"))]
    return {"verdict": report.get("verdict"), "doors": doors, "spots": spots, "docks": docks, "walks": walks}


def ways_table(a_dir, b_dir, pairs):
    read = lambda folder, name: json.loads((folder / f"{name}.json").read_text()) \
        if (folder / f"{name}.json").is_file() and (folder / f"{name}.json").stat().st_size else None
    names = sorted({p.stem for p in Path(a_dir).glob("*.json")} | {p.stem for p in Path(b_dir).glob("*.json")})
    replaced = set(pairs.values())
    rows = []
    for name in names:
        if name in replaced and name not in pairs:
            continue  # shown on its old asset's row
        new = pairs.get(name, name)
        a, b = asset_ways(read(a_dir, name)), asset_ways(read(b_dir, new))
        rows.append({"asset": name, "as": new, "a": a, "b": b, "changed": a != b})
    return rows


def ways_line(row):
    def side(ways):
        if ways is None:
            return "-"
        doors = ", ".join(f"{k} {'none' if v is None else v}" for k, v in ways["doors"].items())
        spots = " ".join("rejected" if v is None else v for v in ways["spots"].values())
        docks = " ".join("rejected" if v is None else v for v in ways["docks"].values())
        walks = " ".join(f"{d}/{s}" for d, s in ways["walks"].values())
        return f"{ways['verdict']}; door {doors}; spots [{spots}]; docks [{docks}]; walks door/street [{walks}]"
    name = row["asset"] if row["as"] == row["asset"] else f"{row['asset']} -> {row['as']}"
    if not row["changed"]:
        return f"{name}: equal: {side(row['a'])}"
    return f"{name}:\n  A {side(row['a'])}\n  B {side(row['b'])}"


def finish_compare(result, args, out):
    diff_path = None
    if out is not None:
        out.mkdir(parents=True, exist_ok=True)
        diff_path = out / "diff.json"
        write_json(diff_path, result)
    status, text = compare_text(result, args.rows, diff_path)
    record = dict(result, equal=status == OK, diff=str(diff_path) if diff_path else None)
    return status, record, text


# ---------------------------------------------------------------------------------------------
# digest

ENVELOPE_LOG = re.compile(r"envelope-(?P<workload>[a-z_]+)-(?P<tier>\d+)\.log$")
WORKLOAD_ORDER = ("baseline", "fiscal_stress", "arrivals")


def envelope_runs(folder):
    runs = []
    for path in Path(folder).glob("envelope-*.log"):
        match = ENVELOPE_LOG.search(path.name)
        if match:
            workload, tier = match["workload"], int(match["tier"])
            order = WORKLOAD_ORDER.index(workload) if workload in WORKLOAD_ORDER else len(WORKLOAD_ORDER)
            runs.append((tier, order, workload, f"{workload}-{tier}"))
    return [run for *_, run in sorted(runs)]


def sim02_days(path):
    days = {}
    for line in Path(path).read_text(errors="replace").splitlines():
        if line.startswith("SIM02_DAY "):
            record = json.loads(line[10:])
            days[record["day"]] = record
    return days


# The day record fields a recorded fingerprint file keeps (`digest_sim02`'s line).
RECORD_FIELDS = ("day", "fingerprint", "households", "employed", "freight_deliveries", "trip_failures")
# Dev's recorded SIM-02 day fingerprints, refreshed at landings (`record sim02`).
RECORDED_SIM02 = ROOT / "tools/sim02_fingerprints.json"


def sim02_runs(source):
    """Each envelope run's days, {run: {day: record}}, from a SIM-02 artefact folder, a recorded
    fingerprint file, or `recorded` (dev's, `tools/sim02_fingerprints.json`)."""
    source = RECORDED_SIM02 if str(source) == "recorded" else Path(source)
    if source.is_file():
        recorded = json.loads(source.read_text())
        return {run: {record["day"]: record for record in days} for run, days in recorded["runs"].items()}
    return {run: sim02_days(source / f"envelope-{run}.log") for run in envelope_runs(source)}


def record_sim02(artifacts, to=None):
    """Writes a SIM-02 artefact folder's day fingerprints, with the build that made them, to the
    recorded file (`to`, default dev's `tools/sim02_fingerprints.json`)."""
    artifacts = Path(artifacts)
    report = artifacts / "report.json"
    identity = json.loads(report.read_text()).get("identity", {}) if report.is_file() else {}
    runs = {run: [{key: record[key] for key in RECORD_FIELDS} for _, record in sorted(days.items())]
            for run, days in sim02_runs(artifacts).items()}
    if not runs:
        raise Failure(f"no envelope-*.log in {artifacts}")
    target = Path(to) if to else RECORDED_SIM02
    write_json(target, {"v": 1, "commit": identity.get("git_head"), "binary_sha256": identity.get("binary_sha256"),
                        "recorded": now(), "runs": runs})
    days = sum(len(days) for days in runs.values())
    return OK, {"file": str(target), "runs": list(runs), "days": days}, [
        f"recorded {days} days of {len(runs)} runs from {identity.get('git_head') or artifacts} in {target}"]


def digest_sim02(ctl, br):
    """The day fingerprints of two SIM-02 sources (artefact folders, a recorded file or
    `recorded`) side by side, a line per day (the form of PARK-40 W2's digests)."""
    lines, same, moved = [], 0, 0
    ctl_runs, br_runs = sim02_runs(ctl), sim02_runs(br)
    for run in ctl_runs:
        if run not in br_runs:
            continue
        c_days, b_days = ctl_runs[run], br_runs[run]
        for day in sorted(set(c_days) & set(b_days)):
            c, b = c_days[day], b_days[day]
            equal = c["fingerprint"] == b["fingerprint"]
            same, moved = same + equal, moved + (not equal)
            lines.append(f"{run} day {day}: ctl {c['fingerprint']} br {b['fingerprint']} "
                         f"{'same' if equal else 'moved'}; households {c['households']}/{b['households']}, "
                         f"employed {c['employed']}/{b['employed']}, deliveries {c['freight_deliveries']}/{b['freight_deliveries']}, "
                         f"trip failures {c['trip_failures']}/{b['trip_failures']}")
    summary = f"{same + moved} days: {same} same, {moved} moved"
    return lines, {"days": same + moved, "same": same, "moved": moved, "summary": summary, "lines": lines}


def perf07_day(path):
    for line in open(path, errors="replace"):
        index = line.find("PERF07_DAY ")
        if index >= 0:
            return json.loads(line[index + 11:])
    return None


def perf07_logs(paths):
    found = []
    for path in map(Path, paths):
        found += sorted(path.rglob("perf07-*.log")) if path.is_dir() else [path]
    return found


def clock(minute):
    return f"{minute // 60:02d}:{minute % 60:02d}"


def digest_worst(paths):
    """Each day's worst-frame lists (the form of W3F's worst.py)."""
    lines = []
    for path in paths:
        day = perf07_day(path)
        if not day:
            lines.append(f"{path} no day")
            continue
        lines.append(f"== {path}\n speed {day['speed']} mean {day['mean_ms']:.3f} p99 {day['p99_ms']:.2f} "
                     f"p999 {day['p999_ms']:.2f} maxunp {day['max_unpreempted_ms']:.2f} max {day['max_ms']:.2f} "
                     f"max_agent {day['max_agent_ms']:.2f} max_snap {day['max_snapshot_ms']:.2f} "
                     f"preempted {day['preempted_frames']} boundary_max {day.get('boundary_max_ms', 0):.2f}")
        for key in ("worst_unpreempted", "worst"):
            lines.append(f"   {key}")
            for w in day[key]:
                lines.append(f"    {clock(w['minute'])} ms {w['ms']:.2f} agent {w['agent_ms']:.2f} "
                             f"snap {w['snapshot_ms']:.2f} minute {w['minute_ms']:.2f} hourly {w['hourly_ms']:.2f} "
                             f"spawn {w['pending_spawn_ms']:.2f} wait {w['wait_ms']:.2f} el {w['elapsed_minutes']}")
        classes = [(c["wait_below_ms"], c["frames"], round(c["max_ms"], 2)) for c in day["wait_classes"]]
        lines.append(f"   wait classes {classes}")
    return "\n".join(lines).splitlines()


def digest_scan(paths):
    """One line per day, oldest file first (the form of W3F's scan.py)."""
    rows = []
    for path in map(str, paths):
        try:
            day = perf07_day(path)
        except OSError:
            continue
        if not day or "worst_unpreempted" not in day:
            continue
        rows.append((os.path.getmtime(path), path, day))
    lines = []
    for mtime, path, day in sorted(rows, key=lambda row: (row[0], row[1])):
        worst = day["worst_unpreempted"]
        ms = [w["ms"] for w in worst]
        w0 = worst[0]
        lines.append(f"{time.strftime('%m-%d %H:%M', time.localtime(mtime))} {path[:62]:62s} mean {day['mean_ms']:.3f} "
                     f"unp1 {ms[0]:.2f} unp2 {ms[1]:.2f} unp3 {ms[2]:.2f} unp12 {ms[-1]:.2f} at {clock(w0['minute'])} "
                     f"ag {w0['agent_ms']:.2f} sn {w0['snapshot_ms']:.2f} min {w0['minute_ms']:.2f} "
                     f"wait {w0['wait_ms']:.2f} maxag {day['max_agent_ms']:.2f} pre {day['preempted_frames']}")
    return lines


def worst_day(value):
    """The first PERF-07 day (an object with `worst_unpreempted`) inside a session's result."""
    if isinstance(value, dict):
        if "worst_unpreempted" in value:
            return value
        values = value.values()
    elif isinstance(value, list):
        values = value
    else:
        return None
    for item in values:
        found = worst_day(item)
        if found:
            return found
    return None


SPREAD_KEYS = ("maxunp", "unp2", "unp3", "unp5", "unp12", "p999", "p99", "mean")


def digest_spread(paths, tier=30000):
    """The run-to-run spread of PERF-07 day figures for the same binary within a session, from
    timing sessions' `session.json` (the form of W3F's spread2.py): per figure the log standard
    deviation per run and the distribution of same-binary pair differences. A day cached into
    several sessions counts once (by its `run_s`)."""
    import collections
    import itertools
    import math
    lines = []
    for speed, label in ((1.0, "1x"), (32.0, "32x")):
        lines.append(f"{label}, same session and binary")
        by, seen = collections.defaultdict(dict), set()
        for path in sorted(map(str, paths), key=os.path.getmtime):
            try:
                session = json.load(open(path))
            except (OSError, ValueError):
                continue
            sha = session.get("binary_sha", {})
            for result in session.get("results", {}).values():
                if not isinstance(result, dict) or result.get("speed") != speed or result.get("tier") != tier:
                    continue
                day = worst_day(result)
                # A day listing fewer than five worst frames has no 5th-worst figure.
                if not day or day["run_s"] in seen or len(day["worst_unpreempted"]) < 5:
                    continue
                seen.add(day["run_s"])
                worst = day["worst_unpreempted"]
                by[(path, str(sha.get(result["side"], ""))[:8])][day["run_s"]] = dict(
                    maxunp=day["max_unpreempted_ms"], p999=day["p999_ms"], p99=day["p99_ms"], mean=day["mean_ms"],
                    unp2=worst[1]["ms"], unp3=worst[2]["ms"], unp5=worst[4]["ms"], unp12=worst[-1]["ms"])
        for key in SPREAD_KEYS:
            squares, df, pairs = 0, 0, []
            for runs in by.values():
                logs = [math.log(run[key]) for run in runs.values()]
                if len(logs) < 2:
                    continue
                mean = sum(logs) / len(logs)
                squares += sum((x - mean) ** 2 for x in logs)
                df += len(logs) - 1
                pairs += [abs(a - b) for a, b in itertools.combinations(logs, 2)]
            if not pairs:
                continue
            sigma, n = math.sqrt(squares / df), len(pairs)
            pairs.sort()
            over = lambda limit: sum(1 for x in pairs if x > math.log(limit)) * 100 // n
            lines.append(f"  {key:7s} df {df:3d} sigma/run {sigma * 100:4.1f}%  same-binary pair |diff|: "
                         f"median {100 * (math.exp(pairs[n // 2]) - 1):4.1f}% p90 {100 * (math.exp(pairs[int(n * .9)]) - 1):4.1f}%  "
                         f"over 8.5%: {over(1.085)}%  over 12%: {over(1.12)}% over 18.6%: {over(1.186)}% (pairs {n})")
    return lines


STAGE_LINE = re.compile(r"^\s+(?P<stage>[\w-]+)\s+(?P<result>PASS|FAIL)\s+(?P<time>\S+)")
STAGES_HEAD = re.compile(r"^Test stages \(logs in (?P<dir>.+)\):")
NEXTEST_FAIL = re.compile(r"^\s+FAIL \[\s*[\d.]+s\] (?:\(\d+/\d+\) )?\S+ (?P<test>\S+)")
GODOT_FAIL = re.compile(r"Godot test (?P<test>\S+) FAILED")


def first_assertion(lines, start):
    """The first panic's message, or the first ERROR line, at or after `start`."""
    for index in range(start, len(lines)):
        line = lines[index].strip()
        if "panicked at" in line:
            following = lines[index + 1].strip() if index + 1 < len(lines) else ""
            return f"{line.split('panicked at', 1)[1].strip()} {following}".strip()
        if line.startswith(("ERROR:", "SCRIPT ERROR:")) and "resources still in use" not in line:
            return line
    return ""


def backtrace(lines, at):
    """The indented lines under an ERROR line (Godot's `at:` and backtrace), joined."""
    following = []
    for line in lines[at + 1:at + 12]:
        if not line.startswith((" ", "\t")):
            break
        following.append(line)
    return "\n".join(following)


def stage_failures(stage, log_lines):
    """(test, first assertion) of a failed stage's log."""
    failures = []
    if stage == "rust":
        seen = set()
        for index, line in enumerate(log_lines):
            match = NEXTEST_FAIL.match(line)
            if match and match["test"] not in seen:
                seen.add(match["test"])
                failures.append((match["test"], first_assertion(log_lines, index)))
        return failures
    # A chain's log holds every test's output and no start markers, and passing tests print
    # expected errors too: a failed test's first ERROR is the first whose backtrace names its
    # script, else the last ERROR before its FAILED line.
    errors = []
    for index, line in enumerate(log_lines):
        stripped = line.strip()
        if stripped.startswith(("ERROR:", "SCRIPT ERROR:")) and "resources still in use" not in stripped:
            errors.append((index, stripped))
        match = GODOT_FAIL.search(line)
        if match:
            script = f"res://tests/{match['test']}.gd"
            own = [text for at, text in errors if script in backtrace(log_lines, at)]
            failures.append((match["test"], own[0] if own else errors[-1][1] if errors else ""))
            errors = []
    return failures


def digest_gate(path):
    """The gate's stage table, and per failed stage its failed tests with their first
    assertion line; a gate that ended before its stages gives its first error lines."""
    lines = Path(path).read_text(errors="replace").splitlines()
    stages, folder = [], None
    for line in lines:
        head = STAGES_HEAD.match(line)
        if head:
            folder, stages = Path(head["dir"]), []
            continue
        match = STAGE_LINE.match(line)
        if folder is not None and match:
            stages.append((match["stage"], match["result"], match["time"]))
    verdict = next((line for line in reversed(lines) if line.startswith("Tests ")), "")
    record = {"verdict": verdict, "stages": [], "early": []}
    text = [verdict or "no stage table: the gate ended before its stages"]
    for stage, result, took in stages:
        entry = {"stage": stage, "result": result, "time": took, "failures": []}
        if result == "FAIL":
            log = folder / f"{stage}.log" if folder else None
            # A removed stage log leaves the gate's own tail of it, without the assertions.
            entry["log"] = str(log) if log and log.is_file() else None
            stage_lines = log.read_text(errors="replace").splitlines() if entry["log"] else lines
            entry["failures"] = [{"test": test, "assertion": assertion}
                                 for test, assertion in stage_failures(stage, stage_lines)]
        record["stages"].append(entry)
        text.append(f"  {stage:14s} {result} {took}")
        for failure in entry["failures"][:8]:
            text.append(f"    {failure['test']}: {short(failure['assertion'], 110)}" if failure["assertion"]
                        else f"    {failure['test']}")
        if result == "FAIL" and not entry["log"]:
            text.append("    (the stage log is gone: no assertion lines)")
    if not stages:
        early = [line for line in lines if re.match(r"^(error(\[E\d+\])?:|FAIL:|ERROR:|Error:)", line)]
        record["early"] = early[:10] or lines[-5:]
        text += [f"  {short(line, 120)}" for line in record["early"]]
    status = OK if verdict.startswith("Tests PASSED") else NO
    return status, record, text


def command_digest(args, machine):
    if args.what == "sim02":
        if len(args.paths) != 2:
            raise Failure("digest sim02 CTL BR (SIM-02 artefact folders, recorded files or `recorded`)")
        lines, record = digest_sim02(*args.paths)
        return OK, record, lines + [record["summary"]]
    if args.what == "worst":
        logs = perf07_logs(args.paths)
        lines = digest_scan(logs) if args.scan else digest_worst(logs)
        return OK, {"logs": [str(p) for p in logs], "lines": lines}, lines
    if args.what == "spread":
        sessions = [p for path in map(Path, args.paths)
                    for p in (sorted(path.rglob("session.json")) if path.is_dir() else [path])]
        lines = digest_spread(sessions)
        return OK, {"sessions": [str(p) for p in sessions], "lines": lines}, lines
    if args.what == "gate":
        if len(args.paths) != 1:
            raise Failure("digest gate LOG")
        return digest_gate(args.paths[0])
    raise Failure(f"digest {args.what}: choose gate, worst, spread or sim02")


# ---------------------------------------------------------------------------------------------
# chain

STEP_KINDS = ("build", "gate", "clippy", "sim02", "compare", "scene", "timing", "cmd", "wait", "stills", "editor")


class Step:
    """One step of a chain: its command, locks, log and whether it guards the profile."""

    def __init__(self, spec, index, rnd, machine):
        self.spec = spec
        self.kind = spec.get("kind")
        if self.kind not in STEP_KINDS:
            raise Failure(f"step {index}: kind {self.kind!r}; choose from {', '.join(STEP_KINDS)}")
        self.name = spec.get("name") or f"{self.kind}-{index}"
        self.index = index
        self.rnd = rnd
        self.machine = machine
        self.cont = bool(spec.get("continue"))

    def path(self, value):
        path = Path(os.path.expandvars(str(value)))
        return path if path.is_absolute() else (self.rnd / path).resolve()

    def need(self, key):
        if key not in self.spec:
            raise Failure(f"step {self.name}: {self.kind} needs {key!r}")
        return self.spec[key]

    def game(self, *args):
        return [sys.executable, Path(__file__).resolve(), *args, "--round", self.rnd]

    def plan(self):
        """[(label, command, cwd, env, guarded)] the step runs, in order."""
        kind, spec = self.kind, self.spec
        if kind == "build":
            return [("build", self.game("build", "--wt", self.path(self.need("wt")), "--tag", self.need("tag"),
                                        "--what", ",".join(spec.get("what", ["bins"])),
                                        "--profile", spec.get("profile", "release")), self.rnd, None, False)]
        if kind == "clippy":
            wt = self.path(self.need("wt"))
            return [("clippy", slot(self.machine, ["clippy", "--workspace", "--all-targets"]), wt / "rust", None, False)]
        if kind == "gate":
            wt = self.path(self.need("wt"))
            steps = []
            if spec.get("import", True):
                steps.append(("import", self.game("worktree", "import", wt), None, None, True))
            # No display, and no import repair on the real profile (`TOOLS-51`).
            gate = ["env", "-u", "DISPLAY", "-u", "WAYLAND_DISPLAY", "METRUM_SKIP_GODOT_IMPORT_REPAIR=1",
                    "./run.sh", "--test"]
            steps.append(("gate", locked(self.machine, ["gate", "timing"], gate), wt, None, True))
            return steps
        if kind == "sim02":
            binary = self.path(spec["binary"]) if "binary" in spec else self.rnd / "bin" / self.need("tag") / "lib-test"
            artifacts = self.path(spec.get("artifacts", f"sim02-{spec.get('tag', 'run')}"))
            # The gate script and its baseline of the branch's worktree when named.
            tree = self.path(spec["wt"]) if "wt" in spec else ROOT
            command = locked(self.machine, ["run", "timing-shared"],
                             [sys.executable, tree / "tools/sim02_gate.py", *spec.get("checks", ["envelope", "determinism"]),
                              "--binary", binary, "--artifacts", artifacts, *spec.get("args", [])])
            return [("sim02", command, tree, None, False)]
        if kind == "compare":
            # Relative paths in the arguments are the round's.
            return [("compare", self.game("compare", *self.need("args")), self.rnd, None, False)]
        if kind == "scene":
            binary = self.rnd / "bin" / self.need("tag") / "metrum-game"
            command = locked(self.machine, ["timing-shared"],
                             [binary, "scene", self.path(self.need("spec")), "--out", self.path(self.need("out"))])
            return [("scene", command, None, None, False)]
        if kind == "timing":
            wt = self.path(self.need("wt"))
            # A tag of this round's builds, or a path to a test executable kept another way.
            control, branch = (self.path(self.need(side)) if "/" in self.need(side)
                               else self.rnd / "bin" / self.need(side) / "lib-test" for side in ("control", "branch"))
            command = ["./run.sh", "--timing", "--level", self.need("level"), "--control", control,
                       "--branch", branch, "--base", self.need("base"),
                       "--artifacts", self.path(spec.get("artifacts", f"timing-{spec['level']}")), *spec.get("args", [])]
            return [("timing", command, wt, None, False)]
        if kind == "cmd":
            command = self.need("cmd")
            command = ["bash", "-c", command] if isinstance(command, str) else command
            cwd = self.path(spec["cwd"]) if "cwd" in spec else self.rnd
            return [("cmd", locked(self.machine, spec.get("locks", []), command), cwd, None, bool(spec.get("godot")))]
        if kind == "wait":
            return [("wait", None, None, None, False)]
        if kind == "editor":
            # The editor command takes the shared timing lock for its launch itself.
            return [("editor", self.game("editor", *self.need("args")), self.rnd, None, True)]
        # stills: the command takes .run.lock, then .timing.lock exclusive, per launch itself.
        return [("stills", self.game("stills", "shoot", self.path(self.need("job")), *spec.get("args", [])),
                 self.rnd, None, True)]

    def wait_pid(self):
        spec = self.spec
        pid = spec.get("pid")
        if pid is None:
            pid = self.path(self.need("pid_file")).read_text().split()[0]
        deadline = time.monotonic() + 60 * float(spec.get("timeout_min", 24 * 60))
        while pid_alive(pid):
            if time.monotonic() > deadline:
                return NO, f"pid {pid} still running after {spec.get('timeout_min')} min"
            time.sleep(float(spec.get("poll_s", POLL_S)))
        return OK, f"pid {pid} ended"


def step_note(step, label, log):
    """A one-line result for the status table: the gate's digest, clippy's warning count."""
    try:
        if label == "gate":
            _, record, text = digest_gate(log)
            failed = [f"{s['stage']}: {', '.join(f['test'] for f in s['failures'][:3]) or 'see log'}"
                      for s in record["stages"] if s["result"] == "FAIL"]
            return "; ".join([text[0]] + failed)
        if label == "clippy":
            warnings = sum(1 for line in Path(log).read_text(errors="replace").splitlines()
                           if line.startswith("warning:") and "generated" not in line)
            return f"{warnings} warnings"
        lines = [line for line in Path(log).read_text(errors="replace").splitlines()
                 if line.strip() and not line.startswith("$ ")]
        if label == "build":
            lines = [line for line in lines if line.startswith("built ")] or lines
        if label in ("build", "compare", "stills", "editor"):
            return short(lines[0], 100) if lines else ""
        return short(lines[-1], 100) if lines else ""
    except (OSError, ValueError):
        return ""


class Chain:
    def __init__(self, file, machine, rnd=None):
        self.file = Path(file).resolve()
        spec = json.loads(self.file.read_text())
        if spec.get("v") != 1:
            raise Failure(f"{file}: chain file version {spec.get('v')} (this tool reads 1)")
        base = self.file.parent
        self.rnd = Path(rnd).resolve() if rnd else (base / spec.get("round", ".")).resolve()
        self.name = spec.get("name") or self.file.stem
        self.dir = self.rnd / "chain" / self.name
        self.steps = [Step(step, index, self.rnd, machine) for index, step in enumerate(spec["steps"])]
        names = [step.name for step in self.steps]
        if len(set(names)) != len(names):
            raise Failure(f"{file}: step names repeat: {names}")
        for step in self.steps:
            step.plan()  # every step is checked before the first runs
        self.status_path = self.dir / "status.json"
        # The stop signal seen by `run`, and whether a step is being started: a stop that
        # comes then is held until the step's process group is known (`run_step`).
        self._stop = {"signal": None}
        self._spawning = False

    def log(self, step):
        return self.dir / f"{step.index:02d}-{step.name}.log"

    def save(self, status):
        write_json(self.status_path, status)

    def run(self, start=None, guard=None):
        names = [step.name for step in self.steps]
        if start and start not in names:
            raise Failure(f"--from {start}: no such step ({', '.join(names)})")
        first = names.index(start) if start else 0
        self.dir.mkdir(parents=True, exist_ok=True)
        status = {"v": 1, "chain": self.name, "file": str(self.file), "round": str(self.rnd),
                  "pid": os.getpid(), "state": "running", "started": now(), "ended": None, "exit": None,
                  "steps": [{"name": s.name, "kind": s.kind, "state": "skipped" if s.index < first else "pending",
                             "exit": None, "seconds": None, "log": str(self.log(s)), "note": ""} for s in self.steps]}
        self.save(status)
        started, final = time.monotonic(), OK
        stop = self._stop = {"signal": None}

        def on_signal(number, frame):
            stop["signal"] = number
            if not self._spawning:
                raise KeyboardInterrupt
        previous = signal.signal(signal.SIGTERM, on_signal)
        try:
            for step in self.steps[first:]:
                entry = status["steps"][step.index]
                entry.update(state="running", started=now())
                self.save(status)
                try:
                    code, note = self.run_step(step, entry, status, guard)
                except (OSError, ValueError, Failure) as error:
                    # A missing PID file or folder fails the step, never the chain's bookkeeping.
                    code, note = FAIL, f"{type(error).__name__}: {error}"
                entry.update(exit=code, note=note, ended=now(),
                             state={OK: "ok", GUARD: "guard"}.get(code, "failed"))
                self.save(status)
                if code == GUARD:
                    final = GUARD
                    break
                if code != OK and not step.cont:
                    final = NO
                    break
                if code != OK:
                    final = NO
        except KeyboardInterrupt:
            final = FAIL
            for entry in status["steps"]:
                if entry["state"] == "running":
                    entry.update(state="killed", ended=now())
        finally:
            signal.signal(signal.SIGTERM, previous)
        for entry in status["steps"]:
            if entry["state"] == "pending":
                entry["state"] = "not run"
        status.update(state={OK: "done", GUARD: "guard"}.get(final, "failed"), ended=now(), exit=final,
                      seconds=round(time.monotonic() - started))
        self.save(status)
        return final, status

    def run_step(self, step, entry, status, guard):
        begun = time.monotonic()
        notes, code = [], OK
        log = self.log(step)
        log.write_text("")
        for label, command, cwd, env, guarded in step.plan():
            if label == "wait":
                code, note = step.wait_pid()
                log.write_text(note + "\n")
                notes.append(note)
                break
            paths = guard() if guard else None
            try:
                with Guarded(f"step {step.name} ({label})", paths) if guarded else _Nothing(), log.open("a") as out:
                    out.write(f"$ {shlex.join(str(part) for part in command)}\n")
                    out.flush()
                    # Its own process group, so a stopped chain stops the whole step (a gate's
                    # cargo and Godot children too), not only flock.
                    # A stop that comes while the step starts is held (the handler only
                    # records it) and raised inside the `try` below: raised here, between the
                    # start and the `try`, it would leave the step's group running.
                    self._spawning = True
                    try:
                        child = subprocess.Popen([str(part) for part in command], cwd=cwd, env=env,
                                                 stdout=out, stderr=subprocess.STDOUT,
                                                 start_new_session=True)
                    except BaseException:
                        self._spawning = False
                        raise
                    # A stop from here on stops the step's group: the signal can come while
                    # the status is saved, before the wait.
                    try:
                        self._spawning = False
                        if self._stop["signal"] is not None:
                            raise KeyboardInterrupt
                        entry["child"] = child.pid
                        self.save(status)
                        code = child.wait()
                    except KeyboardInterrupt:
                        os.killpg(child.pid, signal.SIGTERM)
                        child.wait()
                        raise
            except Refusal as refusal:
                with log.open("a") as out:
                    out.write(str(refusal) + "\n")
                code, notes = GUARD, [str(refusal).splitlines()[0]]
                break
            note = step_note(step, label, log)
            # A gate step's note is the gate's digest: its import shows only when it failed.
            if note and (code or label != "import"):
                notes.append(note)
            if code:
                break
        entry["seconds"] = round(time.monotonic() - begun)
        return code, "; ".join(notes)


class _Nothing:
    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False


def chain_process(pid):
    """Whether `pid` runs this tool's `chain` command (its command line names game.py and
    chain), so `chain stop` signals nothing else."""
    try:
        words = Path(f"/proc/{int(pid)}/cmdline").read_bytes().split(b"\0")
    except (OSError, ValueError):
        return False
    words = [w.decode(errors="replace") for w in words]
    return any(Path(w).name == "game.py" for w in words) and "chain" in words


def command_chain_stop(args, machine):
    """Stops a running chain: SIGTERM to its runner, which stops its running step's whole
    process group and records the step `killed`; then waits up to `--timeout-min` for it."""
    if not args.target:
        raise Failure("chain stop DIR (a chain's folder, or a round's with one running chain)")
    statuses = [(path, read_status(path)) for path in chain_statuses(args.target)]
    running = [(path, status) for path, status in statuses if status["state"] == "running"]
    if not running:
        raise Failure(f"no running chain under {args.target}")
    if len(running) > 1:
        raise Failure("several chains run: name one's folder (" +
                      ", ".join(str(path.parent) for path, _ in running) + ")")
    path, status = running[0]
    pid = status["pid"]
    if not chain_process(pid):
        raise Refusal(f"pid {pid} of {path} is not a tools/game.py chain: not signalled")
    os.kill(pid, signal.SIGTERM)
    deadline = time.monotonic() + 60 * args.timeout_min
    while pid_alive(pid) and time.monotonic() < deadline:
        time.sleep(0.2)
    if pid_alive(pid):
        return RUNNING, {"pid": pid}, [f"chain pid {pid} signalled, still running"]
    status = read_status(path)
    return OK, status, [f"chain {status['chain']} stopped (pid {pid})"] + status_lines(status)[1:]


def command_chain(args, machine):
    if args.file == "stop":
        return command_chain_stop(args, machine)
    if args.target:
        raise Failure(f"chain FILE takes no second argument ({args.target}); chain stop DIR stops one")
    chain = Chain(args.file, machine, args.round)
    if args.dry_run:
        text = [f"chain {chain.name}: {len(chain.steps)} steps, status in {chain.status_path}"]
        for step in chain.steps:
            for label, command, cwd, _, guarded in step.plan():
                shown = "wait on " + str(step.spec.get("pid") or step.spec.get("pid_file")) if command is None \
                    else shlex.join(str(part) for part in command)
                text.append(f"  {step.name}{'' if label == step.kind else '/' + label}"
                            f"{' [guarded]' if guarded else ''}: {shown}" + (f"  (in {cwd})" if cwd else ""))
        return OK, {"chain": chain.name, "steps": [s.spec for s in chain.steps]}, text
    if args.detach:
        chain.dir.mkdir(parents=True, exist_ok=True)
        command = [sys.executable, Path(__file__).resolve(), "chain", chain.file, "--round", chain.rnd]
        if args.start:
            command += ["--from", args.start]
        with (chain.dir / "chain.out").open("w") as out:
            child = subprocess.Popen([str(p) for p in command], stdout=out, stderr=subprocess.STDOUT,
                                     stdin=subprocess.DEVNULL, start_new_session=True)
        (chain.dir / "chain.pid").write_text(f"{child.pid}\n")
        return OK, {"pid": child.pid, "status": str(chain.status_path)}, [
            f"chain {chain.name} started, pid {child.pid}; tools/game.py wait {chain.dir}"]
    final, status = chain.run(args.start)
    return final, status, status_lines(status)


# ---------------------------------------------------------------------------------------------
# status, wait

def chain_statuses(path):
    path = Path(path).resolve()
    if (path / "status.json").is_file():
        return [path / "status.json"]
    if path.is_file() and path.name == "status.json":
        return [path]
    return sorted((path / "chain").glob("*/status.json")) if (path / "chain").is_dir() else []


def read_status(path):
    status = json.loads(Path(path).read_text())
    if status["state"] == "running" and not pid_alive(status["pid"]):
        status["state"] = "died"
    return status


def status_lines(status, limit=10):
    started = datetime.datetime.fromisoformat(status["started"])
    end = datetime.datetime.fromisoformat(status["ended"]) if status.get("ended") else datetime.datetime.now()
    steps = status["steps"]
    done = sum(1 for s in steps if s["state"] == "ok")
    head = (f"chain {status['chain']}: {status['state']}, {done}/{len(steps)} steps ok, "
            f"{duration((end - started).total_seconds())} (pid {status['pid']})")
    lines = [head]
    for entry in steps:
        took = duration(entry["seconds"]) if entry.get("seconds") is not None else ""
        if entry["state"] == "running" and entry.get("started"):
            took = duration((datetime.datetime.now() - datetime.datetime.fromisoformat(entry["started"])).total_seconds())
        exit_text = f"exit {entry['exit']}" if entry.get("exit") not in (None, 0) else ""
        lines.append(f"  {entry['state']:8s} {entry['name']:16s} {took:>7s} {exit_text} {short(entry.get('note') or '', 90)}".rstrip())
    failed = next((e for e in steps if e["state"] in ("failed", "guard", "killed")), None)
    if failed:
        lines.append(f"  log: {failed['log']}")
    return lines[:limit] if len(lines) <= limit else lines[:limit - 1] + [f"  ... {len(lines) - limit + 1} more"]


def command_status(args, machine):
    paths = chain_statuses(args.dir)
    if not paths:
        raise Failure(f"no chain status under {args.dir}")
    statuses = [read_status(path) for path in paths]
    # Of a round's several chains, a finished clean one takes its head line only.
    text = [line for status in statuses
            for line in (status_lines(status)[:1] if len(statuses) > 1 and status["state"] == "done"
                         else status_lines(status))]
    running = any(s["state"] == "running" for s in statuses)
    bad = any(s["state"] not in ("running", "done") for s in statuses)
    return (NO if bad else RUNNING if running else OK), {"chains": statuses}, text


def command_wait(args, machine):
    deadline = time.monotonic() + 60 * args.timeout_min
    if args.pid:
        while pid_alive(args.pid):
            if time.monotonic() > deadline:
                return RUNNING, {"pid": args.pid, "running": True}, [f"pid {args.pid} still running"]
            time.sleep(POLL_S)
        return OK, {"pid": args.pid, "running": False}, [f"pid {args.pid} ended"]
    if not args.dir:
        raise Failure("wait DIR (a chain's or round's folder) or wait --pid PID")
    while True:
        # Waits on the chain's PID only, never on a log line.
        paths = chain_statuses(args.dir)
        if not paths:
            raise Failure(f"no chain status under {args.dir}")
        statuses = [read_status(path) for path in paths]
        if not any(s["state"] == "running" for s in statuses) or time.monotonic() > deadline:
            break
        time.sleep(POLL_S)
    status, record, text = command_status(args, machine)
    return status, record, text


# ---------------------------------------------------------------------------------------------
# clean

PRUNE = {"debug", "release", "quick", "deps", "build", "incremental", ".fingerprint", "doc", "tmp", "nextest",
         "profiles", "mods", "saves", "stills", "logs", "chain", "art", "out"}


def build_records(roots, depth=6):
    """Every `bin/<tag>/build.json` under `roots`, skipping cargo outputs and worktrees."""
    found = []
    for root in roots:
        root = Path(root)
        for folder, dirs, files in os.walk(root):
            here = Path(folder)
            level = len(here.relative_to(root).parts)
            if "build.json" in files and here.parent.name == "bin":
                found.append(here / "build.json")
            dirs[:] = [d for d in dirs if level < depth and d not in PRUNE
                       and not (here / d / ".git").exists() and not (here / d / "CACHEDIR.TAG").exists()]
    return found


def unrecorded_binaries(roots, wt, depth=6):
    """Executables in a `bin/` folder with no build.json that hold the worktree's path: a test
    executable kept before `build` recorded them (it may be only debug info)."""
    needle = f"{wt}/".encode()  # with the slash: `wt` must not match `wt-ctl`
    found = []
    for root in roots:
        root = Path(root)
        for folder, dirs, files in os.walk(root):
            here = Path(folder)
            level = len(here.relative_to(root).parts)
            if here.name == "bin" or here.parent.name == "bin":
                if "build.json" not in files:
                    for name in files:
                        path = here / name
                        try:
                            if path.stat().st_size > 1 << 20 and os.access(path, os.X_OK) and contains(path, needle):
                                found.append(path)
                        except OSError:
                            pass
            dirs[:] = [d for d in dirs if level < depth and d not in PRUNE - {"bin"}
                       and not (here / d / ".git").exists() and not (here / d / "CACHEDIR.TAG").exists()]
    return found


def contains(path, needle):
    overlap = len(needle) - 1
    with open(path, "rb") as source:
        tail = b""
        for block in iter(lambda: source.read(1 << 24), b""):
            if needle in tail + block:
                return True
            tail = block[-overlap:] if overlap else b""
    return False


def command_clean(args, machine):
    wt = Path(args.wt).resolve()
    if wt == main_checkout().resolve():
        raise Refusal(f"{wt} is the main checkout")
    roots = [machine.target] + ([round_dir(args.round)] if args.round else [])
    blockers = []
    for record_path in build_records(roots):
        record = json.loads(record_path.read_text())
        needs = record.get("needs_worktree")
        if needs and Path(needs).resolve() == wt:
            kept = [record_path.parent / name for name in TEST_EXECUTABLES.values()]
            blockers += [path for path in kept if path.is_file()]
    if blockers:
        return GUARD, {"blockers": [str(b) for b in blockers]}, [
            f"refused: {len(blockers)} kept test executable(s) read fixtures through {wt}:"] + [
            f"  {path}" for path in blockers] + ["  delete them first (clean --bins DIR), or keep the worktree"]
    if not args.unrecorded_ok:
        loose = unrecorded_binaries(roots, wt)
        if loose:
            return GUARD, {"unrecorded": [str(p) for p in loose]}, [
                f"refused: {len(loose)} unrecorded executable(s) hold the path {wt} (a test executable "
                "bakes it; a relocatable binary may hold it only as debug info):"] + [
                f"  {path}" for path in loose[:8]] + ["  --unrecorded-ok once they are known to be relocatable"]
    if args.target_only:
        shutil.rmtree(wt / "rust/target", ignore_errors=True)
        return OK, {"removed": str(wt / "rust/target")}, [f"removed {wt}/rust/target"]
    result = subprocess.run(["git", "-C", str(ROOT), "worktree", "remove", *(["--force"] if args.force else []),
                             str(wt)], capture_output=True, text=True)
    if result.returncode:
        return NO, {"git": result.stderr.strip()}, [f"git kept {wt}: {result.stderr.strip()}",
                                                     "  --force removes it with its changes"]
    return OK, {"removed": str(wt)}, [f"removed worktree {wt}"]


def command_clean_bins(args, machine):
    folder = Path(args.bins).resolve()
    if not (folder / "build.json").is_file():
        raise Failure(f"{folder} holds no build.json: not a tools/game.py build")
    shutil.rmtree(folder)
    return OK, {"removed": str(folder)}, [f"removed {folder}"]


# ---------------------------------------------------------------------------------------------
# help and the command line

SUMMARY = """\
tools/game.py <command> [arguments] [--json]      (help COMMAND for one command)

  build --wt WT --tag T [--what bins,so,test]   release build through the build slot into <round>/bin/T
  worktree new NAME --from REF [--branch B]     a worktree, LFS checked out, the isolated import done
  worktree rebase WT [--onto REF]               the worktree's branch replayed onto REF (dev)
  worktree import WT                            the isolated import alone (TOOLS-51)
  packs copy [NAME...] [--to DIR]               the player's packs copied (read only) to <round>/mods
  packs freeze --from COPY --tag T [--add IDS]  the frozen test pack written from a pack copy (TOOLS-57)
  compare product|test|asset-check|sim02 ...    two builds' products, joined and compared
  compare files A B                             two product files or folders compared
  chain FILE [--detach] [--from STEP]           a round's steps from one file, locks and statuses
  chain stop DIR                                stops a running chain and its running step
  status DIR                                    a chain's state in ten lines
  wait DIR | --pid PID                          blocks until the chain or PID ends, at most 9 min
  digest gate LOG | worst LOG... | spread | sim02   a gate's failures, worst frames, spreads, SIM-02
  record sim02 DIR [--to FILE]                  a SIM-02 run's day fingerprints as dev's record
  locks                                         who holds and who waits on each machine lock
  stills shoot JOB | sheet NAME | diff A B      stills through Godot, sheets, INDEX.txt, pixel diffs
  editor validate|export --pack COPY --tag T    the real asset editor's Validate & export, headless
  editor thumbnail --pack COPY --tag T --ids A  the editor's own thumbnail capture, into the copy
  clean WT [--force] | --bins DIR               removes a worktree no kept test executable needs

A round's folder: --round DIR, METRUM_ROUND, or the current folder when it is one. Exit: 0 done/equal, 1 no/differs, 2 failure,
3 a build lacks the query, 4 safety refusal, 5 still running. Docs: docs/agent_tools.md."""

HELP = {
    "build": """\
build --wt WT --tag T [--what bins,so,test] [--profile release|quick|debug] [--round DIR]
  Builds the worktree in release, in quick (release code in 16 codegen units, for city runs,
  scenes, SIM-02, stills and editor jobs: minutes instead of a quarter of an hour, never timed:
  ./run.sh --timing and the benchmarks refuse it) or in debug (also --debug), through the build
  slot (shared .timing.lock), and copies into <round>/bin/T/: bins (every [[bin]]: metrum-game,
  metrum-asset), so (libmetrum_rise.so), test (the library test executables: the
  bridge's as lib-test, the economy's as economy-test, the simulation's as sim-test).
  build.json records the commit, the profile, the changed rust/ paths, each file's SHA-256 and `needs_worktree` (a test executable reads its fixtures
  through its worktree; `clean` keeps it). A tag built again at the same commit and
  profile keeps its files.
Example:
  tools/game.py build --round $R --wt $R/wt-ctl --tag ctl --what bins,test""",
    "worktree": """\
worktree new NAME --from REF [--branch B] [--no-import] [--round DIR]
worktree import WT [--round DIR]
worktree rebase WT [--onto REF]
  `new` adds <round>/NAME at REF (detached, or on a new branch B), checks out the LFS files
  and fills godot/.godot with a headless import in a throwaway profile (TOOLS-51), so the
  first gate never imports on the player's profile. The player's editor settings and
  app_userdata are stat'ed before and after: a change is exit 4.
  `rebase` replays the worktree's branch onto REF (default dev) with `git replay`, moves the
  branch and resets the worktree to it: `git rebase` refuses while the LFS files show as changed
  (the checkout's noise). Refused with any other uncommitted change; a conflict changes nothing.
Example:
  tools/game.py worktree new wt-ctl --from dev --round $R
  tools/game.py worktree rebase $R/wt --onto dev""",
    "packs": """\
packs copy [NAME...] [--to DIR] [--round DIR]
  Copies the player's installed packs (all, or the named ones) to <round>/mods, or DIR, without
  their .git entries: tools, products and Godot runs then read the copy, never the profile.
  The player's packs are only read.
packs freeze --from PACK_COPY --tag T [--add ID[,ID]] [--to GODOT_DIR] [--round DIR]
  Writes the frozen test pack kuopio-test (TOOLS-57) into godot/tests/mods/kuopio-test of this
  checkout (or GODOT_DIR) from a copy of the live Kuopio pack, never the live folder: its
  FROZEN_ASSETS with their models and ledgers, no thumbnails, a keep .import per imported file;
  pack.toml with the pack's own id and a raised version (1.0.0 the first time); freeze.toml,
  the copy's source commit (from `packs copy`'s <name>.source.json), version and date; every
  part's LOD0 bounds with the parking pack's in godot/tests/lod0_bounds.txt (build T's
  metrum-game bounds); the digests a library test checks in godot/tests/frozen_pack.sha256.
  The folder is replaced whole. A refresh is its own round, on the user's word.
  --add ID[,ID] leaves the folder and puts only the named assets of the copy into it, by the
  same rules: the version raised, the ids and an [[added]] table in freeze.toml, their bounds
  and the digests written; an id already frozen, or missing from the copy, is refused. Name
  the ids in FROZEN_ASSETS here and in the library's list (assets/test_pack.rs) too.
Example:
  tools/game.py packs copy kuopio --round $R
  tools/game.py packs freeze --from $R/mods/kuopio --tag br --round $R""",
    "compare": """\
compare product --base T --branch T PRODUCT.json... [--name N]
compare test NAME --out-env VAR --base T --branch T [--key F,G] [--worse F,G] [--heavy]
compare asset-check PACK_COPY --base T --branch T
compare asset-check PACK_A PACK_B --tag T [--pair OLD=NEW]...
compare place PACK_A PACK_B --tag T [--pair OLD=NEW]... [--sweep "ARGS"]
compare sim02 --base T|recorded --branch T [--checks envelope,determinism] [--reuse]
compare files A B [--key F,G] [--ignore K,L] [--worse F,G] [--tables] [--out DIR]
  Each side runs its own binary from <round>/bin/T: `metrum-game product` (lines joined by
  step, cell, query and key), one ignored library test writing JSON to $VAR (the escape hatch
  for a question the tool cannot answer yet; the test executable runs in its worktree),
  `metrum-asset check --json` on every asset of a pack copy (elapsed times ignored; with two
  pack copies, one build on both, joined by asset folder, plus the ways table ways.txt: each
  asset's door ways, spots, docks and place walks, A beside B, `--pair OLD=NEW` joining a
  removed asset to its replacement), `metrum-game place` grade sweeps of every asset of two
  pack copies (climb 0-26 %, level and 10 % across, both sides, or --sweep; place.txt: cells
  built, the steepest street and every cell A builds that B refuses, with its reason; a --pair
  OLD may name several NEW), or sim02_gate.py (.run.lock, then
  .timing.lock shared; `--base recorded` reads dev's recorded day fingerprints,
  tools/sim02_fingerprints.json, with no control build). Prints "equal: N rows" or the first
  differences (--rows); the full diff goes to <round>/compare/N/diff.json. `--worse F,G`
  (test, files) lists first the joined rows whose numeric fields F, G the branch raises (lower
  is better: a measure of misses). `--tables` (files) reads `.sqlite` files table by table:
  each table's row count and the digest of its rows, whatever their stored order. Exit 0
  equal, 1 differs, 3 a side lacks a query of the product.
Example:
  tools/game.py compare product --round $R --base ctl --branch br products/hillside.json""",
    "chain": """\
chain FILE [--detach] [--from STEP] [--dry-run] [--round DIR]
chain stop DIR [--timeout-min M]
  Runs a round's steps in order; a failed step stops the chain unless it says "continue".
  Status in <round>/chain/NAME/status.json, a log per step beside it. Kinds and their locks:
    build {wt, tag, what, profile} the build command (shared .timing.lock, build slot)
    clippy {wt}                    cargo clippy --all-targets (shared .timing.lock, build slot)
    gate {wt, import: true}        isolated import, then .gate.lock + exclusive .timing.lock,
                                   no displays, METRUM_SKIP_GODOT_IMPORT_REPAIR=1; guarded
    sim02 {tag|binary, checks, artifacts, wt}  .run.lock, then shared .timing.lock
    compare {args}  scene {tag, spec, out}
    timing {wt, level, control, branch, base}   ./run.sh --timing (its own locks and quiet
                                   wait); control and branch are tags or test executable paths
    cmd {cmd, cwd, locks: [gate|run|timing|timing-shared], godot: guard it}
    stills {job, args}             tools/game.py stills shoot (its own locks per launch); guarded
    editor {args}                  tools/game.py editor ARGS (validate|export ...); guarded
    wait {pid | pid_file, timeout_min}      waits on a PID, never on a log
  Paths are relative to the round (the file's "round", default its folder).
  --detach starts it in its own session and prints the PID; `wait` then blocks on it.
  `stop` signals the running chain under DIR (its runner only), which stops its step's
  process group and records the step `killed`; the gate step's note is the gate's digest.
Example:
  {"v":1,"steps":[{"kind":"clippy","wt":"wt"},{"kind":"gate","wt":"wt"}]}
  tools/game.py chain $R/finish.json --detach && tools/game.py wait $R/chain/finish""",
    "status": """\
status DIR
  A chain's state (DIR its folder, or a round folder for all its chains): each step's state,
  time, exit and note (the gate's digest, clippy's warnings). A running chain whose PID is
  gone shows as died. Exit 0 done, 1 failed, 5 running.
Example:
  tools/game.py status $R/chain/finish""",
    "wait": """\
wait DIR [--timeout-min 9] | wait --pid PID
  Blocks until the chain's PID (or PID) ends, or the timeout passes, then prints the status.
  Exit as `status`; 5 when still running.
Example:
  tools/game.py wait $R/chain/finish""",
    "digest": """\
digest gate LOG              the stage table; each failed stage's tests with the first
                             assertion line (from the stage logs the gate names)
digest worst LOG|DIR... [--scan]   each PERF-07 day's worst-frame lists (a timing session's
                             perf07-*.log files); --scan one line per day, oldest first
digest spread SESSION|DIR...  the same-binary run-to-run spread of PERF-07 day figures from
                             timing sessions' session.json (a day cached twice counts once)
digest sim02 CTL BR          SIM-02 day fingerprints side by side, `same` or `moved`; each
                             side an artefact folder, a recorded file or `recorded` (dev's)
Example:
  tools/game.py digest worst $R/timing-F""",
    "record": """\
record sim02 ARTIFACTS [--to FILE] [--round DIR]
  Writes a sim02_gate.py artefact folder's day fingerprints (each envelope run's days: the
  fingerprint, households, employed, deliveries, trip failures) and its build identity to
  tools/sim02_fingerprints.json (or FILE): dev's record, which `compare sim02 --base recorded`
  and `digest sim02 recorded DIR` read. Refresh it at a landing from dev's own SIM-02 run.
Example:
  tools/game.py record sim02 $R/sim02-dev""",
    "locks": """\
locks
  Each machine-wide lock file (.gate.lock, .run.lock, .timing.lock, the build slots): the
  processes holding it (shared or exclusive) and those waiting, with their age and command,
  from the kernel's flock table. Answers "why is my build waiting?" without fuser or ps.
Example:
  tools/game.py locks""",
    "stills": """\
stills shoot JOB [--only SCENE,..] [--sides T,..] [--by side|lot|scene] [--no-sheet] [--dry-run] [--untimed]
stills edits DIR [--base DIR]  score fixed-camera edit sequences and pair baseline sheets
stills zoom DIR [--base DIR]   score zoom_steps flights and pair with scored baseline sheets
stills sheet NAME|DIR [--by side|lot|scene|images [--columns N]]
stills diff A B [--out DIR]  |  stills diff NAME --base T --branch T
  shoot: per side (a build tag with libmetrum_rise.so and metrum-game), its own scenes from the
  job's specs and its own views (`metrum-game views` presets), then every save of the side in one
  Godot launch: the committed stills_capture.gd, isolated profile with the job's pack copy,
  gamescope headless, P-cores, .run.lock then exclusive .timing.lock (--untimed: shared, no
  pin, beside a player or another round's builds); the player's profile is guarded (exit 4). Out: <round>/stills/NAME/raw/<tag>/<scene>/<view>.png, shoot.json, then the
  sheets. sheet: per view the sides side by side (by side), a scene's lots side by side with
  their verdicts (by lot), or one sheet a scene, a row per lot of its views' sides (by scene);
  far views add their centre enlarged (not by scene); INDEX.txt; phone/*.jpg.
  --by images: any folder of PNGs (e.g. `metrum-asset plan` images), a sheet per subfolder,
  each image whole in its panel with its file name, N (3) to a row; sheets/ and phone/*.jpg.
  diff: changed pixels per image (exit 1 when any differ) and difference images.
  Job: {"v":1,"name":"l3","sides":["ctl","br"],"mods":"mods","hours":[10],"weather":"clear",
        "walls":"textured","views":[{"preset":"street,oblique"}],
        "scenes":[{"name":"c08","spec":"specs/l3.json","world":{"climb":0.08}},{"name":"x","save":"x.sqlite"}]}
Example:
  tools/game.py stills shoot $R/jobs/l3.json --round $R && tools/game.py stills diff l3 --base ctl --branch br""",
    "editor": """\
editor validate|export --pack PACK_COPY --tag T [--ids A,B] [--out DIR]
  Opens each asset (default all) of a copy of one pack in the real asset editor of build T
  (headless, isolated profile holding only that copy, `-- --asset-editor`) and runs Validate &
  export's check; `export` also publishes through the editor's own Validate & export and compares
  every written file with the copy byte for byte. With bin/T/metrum-asset, its check's issues
  and warnings are compared too. Out: <round>/editor/<pack>-T/<asset>.json, editor.json, written/.
  Exit 0 all ready (and identical), 1 an issue, a difference or an asset not opened.
editor thumbnail --pack PACK_COPY --tag T [--ids A,B] [--frame model|site]
  The editor rendered (gamescope headless, 2560x1440, the stills' locks): each asset opened,
  Frame entire asset (`model`: its mesh parts framed, as Frame selection frames them),
  "Capture thumbnail from preview…", "Take snapshot", then Validate &
  export; the folder it wrote replaces the asset's folder in the copy (a copy-asset copy gets its
  own thumbnail.webp). Out also: <asset>.thumbnail.png, <asset>.render.png (the capture frame),
  each compared in changed pixels with the thumbnail, and with the copy's thumbnail before.
Example:
  tools/game.py editor export --round $R --pack $R/mods/kuopio --tag br --ids building.x_setback
  tools/game.py editor thumbnail --round $R --pack $R/mods/kuopio --tag br --ids building.x_setback""",
    "clean": """\
clean WT [--force] [--target-only] [--unrecorded-ok] [--round DIR]
clean --bins DIR
  Removes a worktree (git worktree remove; --force with changes) unless a kept test
  executable needs it: every build.json under rust/target and the round is read, and
  unrecorded executables in bin/ folders holding the worktree's path also refuse (exit 4).
  --target-only deletes only WT/rust/target. --bins deletes one build's folder.
Example:
  tools/game.py clean $R/wt-ctl""",
}


def parser():
    top = argparse.ArgumentParser(prog="tools/game.py", add_help=False)
    commands = top.add_subparsers(dest="command")

    def sub(name):
        command = commands.add_parser(name, add_help=False)
        command.add_argument("-h", "--help", action="store_true")
        command.add_argument("--json", action="store_true")
        command.add_argument("--round")
        command.add_argument("--rows", type=int, default=DEFAULT_ROWS)
        return command

    help_ = commands.add_parser("help", add_help=False)
    help_.add_argument("topic", nargs="?")
    build = sub("build")
    build.add_argument("--wt")
    build.add_argument("--tag")
    build.add_argument("--what", default="bins")
    build.add_argument("--profile")
    build.add_argument("--debug", action="store_true")
    worktree = sub("worktree")
    worktree.add_argument("action", nargs="?", choices=("new", "import", "rebase"))
    worktree.add_argument("name", nargs="?")
    worktree.add_argument("--from", dest="ref", default="dev")
    worktree.add_argument("--branch")
    worktree.add_argument("--no-import", action="store_true")
    worktree.add_argument("--onto", default="dev")
    compare = sub("compare")
    compare.add_argument("what", nargs="?")
    compare.add_argument("inputs", nargs="*")
    compare.add_argument("--base")
    compare.add_argument("--branch")
    compare.add_argument("--name")
    compare.add_argument("--out")
    compare.add_argument("--out-env")
    compare.add_argument("--key", default="")
    compare.add_argument("--ignore", default="")
    compare.add_argument("--worse", default="")
    compare.add_argument("--checks", default="envelope,determinism")
    compare.add_argument("--reuse", action="store_true")
    compare.add_argument("--heavy", action="store_true")
    compare.add_argument("--tables", action="store_true")
    compare.add_argument("--tag")
    compare.add_argument("--pair", action="append", default=[])
    compare.add_argument("--sweep")
    sub("locks")
    record = sub("record")
    record.add_argument("what", nargs="?")
    record.add_argument("source", nargs="?")
    record.add_argument("--to")
    chain = sub("chain")
    chain.add_argument("file", nargs="?")
    chain.add_argument("target", nargs="?")
    chain.add_argument("--timeout-min", type=float, default=1.0)
    chain.add_argument("--detach", action="store_true")
    chain.add_argument("--from", dest="start")
    chain.add_argument("--dry-run", action="store_true")
    packs = sub("packs")
    packs.add_argument("action", nargs="?")
    packs.add_argument("names", nargs="*")
    packs.add_argument("--to")
    packs.add_argument("--from", dest="source")
    packs.add_argument("--tag")
    packs.add_argument("--add")
    status = sub("status")
    status.add_argument("dir", nargs="?")
    wait = sub("wait")
    wait.add_argument("dir", nargs="?")
    wait.add_argument("--pid", type=int)
    wait.add_argument("--timeout-min", type=float, default=WAIT_MINUTES)
    digest = sub("digest")
    digest.add_argument("what", nargs="?")
    digest.add_argument("paths", nargs="*")
    digest.add_argument("--scan", action="store_true")
    stills = sub("stills")
    stills.add_argument("action", nargs="?")
    stills.add_argument("inputs", nargs="*")
    stills.add_argument("--only")
    stills.add_argument("--sides")
    stills.add_argument("--by", choices=("side", "lot", "scene", "images"))
    stills.add_argument("--columns", type=int)
    stills.add_argument("--no-sheet", action="store_true")
    stills.add_argument("--dry-run", action="store_true")
    stills.add_argument("--untimed", action="store_true")
    stills.add_argument("--out")
    stills.add_argument("--base")
    stills.add_argument("--branch")
    editor = sub("editor")
    editor.add_argument("action", nargs="?")
    editor.add_argument("--pack")
    editor.add_argument("--tag")
    editor.add_argument("--ids")
    editor.add_argument("--out")
    editor.add_argument("--frame")
    clean = sub("clean")
    clean.add_argument("wt", nargs="?")
    clean.add_argument("--bins")
    clean.add_argument("--force", action="store_true")
    clean.add_argument("--target-only", action="store_true")
    clean.add_argument("--unrecorded-ok", action="store_true")
    return top


def split(value):
    return tuple(part for part in value.split(",") if part)


def dispatch(args, machine):
    command = args.command
    if command == "build":
        if not (args.wt and args.tag):
            raise Failure("build --wt WT --tag T")
        return command_build(args, machine)
    if command == "worktree":
        if args.action == "import" and args.name:
            wt = Path(args.name).resolve()
            status, log = isolated_import(wt, round_dir(args.round), machine, f"import-{wt.name}")
            return OK, {"worktree": str(wt), "status": status, "log": str(log)}, [
                f"isolated import of {wt} done (exit {status}); log {log}"]
        if args.action == "rebase" and args.name:
            return command_worktree_rebase(args, machine)
        if args.action != "new" or not args.name:
            raise Failure("worktree new NAME --from REF, worktree import WT, or worktree rebase WT --onto REF")
        return command_worktree(args, machine)
    if command == "compare":
        args.key_fields = lambda: split(args.key)
        args.ignore_keys = lambda: split(args.ignore)
        args.worse_keys = lambda: split(getattr(args, "worse", ""))
        if not args.what:
            raise Failure("compare product|test|asset-check|sim02|files ...")
        return command_compare(args, machine)
    if command == "locks":
        return command_locks(machine)
    if command == "record":
        if args.what != "sim02" or not args.source:
            raise Failure("record sim02 ARTIFACTS [--to FILE]")
        return record_sim02(args.source, args.to)
    if command == "chain":
        if not args.file:
            raise Failure("chain FILE")
        return command_chain(args, machine)
    if command == "packs":
        if args.action == "freeze":
            return command_freeze(args, machine)
        if args.action != "copy":
            raise Failure("packs copy [NAME...] [--to DIR] | packs freeze --from COPY --tag T [--add ID[,ID]]")
        return command_packs(args, machine)
    if command == "status":
        if not args.dir:
            raise Failure("status DIR")
        return command_status(args, machine)
    if command == "wait":
        return command_wait(args, machine)
    if command == "digest":
        return command_digest(args, machine)
    if command in ("stills", "editor"):
        import game_stills
        return (game_stills.command_stills if command == "stills" else game_stills.command_editor)(args, machine)
    if command == "clean":
        if args.bins:
            return command_clean_bins(args, machine)
        if not args.wt:
            raise Failure("clean WT, or clean --bins DIR")
        return command_clean(args, machine)
    raise Failure(f"unknown command {command}")


def main(argv=None, machine=None):
    argv = sys.argv[1:] if argv is None else argv
    try:
        args, extra = parser().parse_known_args(argv)
    except SystemExit:
        print(SUMMARY, file=sys.stderr)
        return FAIL
    if not args.command or args.command == "help" or (args.command and getattr(args, "help", False)):
        topic = getattr(args, "topic", None) or (args.command if args.command not in (None, "help") else None)
        print(HELP.get(topic, SUMMARY))
        return OK if topic in (None, *HELP) else FAIL
    if extra:
        print(f"tools/game.py {args.command}: unknown arguments {' '.join(extra)}\n\n{HELP.get(args.command, SUMMARY)}",
              file=sys.stderr)
        return FAIL
    try:
        status, record, text = dispatch(args, machine or Machine())
    except Failure as failure:
        print(f"tools/game.py {args.command}: {failure}", file=sys.stderr)
        return failure.status
    if args.json:
        print(json.dumps(record, indent=1, sort_keys=True, default=str))
    else:
        print("\n".join(text))
    return status


if __name__ == "__main__":
    # Run as the module `game`, so game_stills.py shares its classes (Failure and the rest).
    import game
    sys.exit(game.main())

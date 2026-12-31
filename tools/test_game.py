"""The round runner (`TOOLS-54` G3): lock order, the profile guard, chains, comparisons of two
builds, digests, `clean`'s refusal and `run.sh --help`. Every binary is a fake: no build, no
Godot, no game run."""

import contextlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import textwrap
import time
import unittest

import game

ROOT = Path(__file__).resolve().parent.parent


def script(path, body):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("#!/bin/bash\n" + textwrap.dedent(body))
    path.chmod(0o755)
    return path


def run_main(argv, machine):
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        status = game.main(argv, machine)
    return status, out.getvalue(), err.getvalue()


class Temp(unittest.TestCase):
    def setUp(self):
        self._temp = tempfile.TemporaryDirectory()
        self.temp = Path(self._temp.name).resolve()
        self.machine = game.Machine(self.temp / "target")
        self.machine.target.mkdir()
        # The build slot runs its command, as the real one does once it has a slot.
        script(self.machine.build_slot, 'exec "$@"\n')
        self.round = self.temp / "round"
        self.round.mkdir()

    def tearDown(self):
        self._temp.cleanup()

    def fake_build(self, tag, files, worktree=None, needs=None):
        folder = self.round / "bin" / tag
        folder.mkdir(parents=True)
        for name, body in files.items():
            script(folder / name, body)
        game.write_json(folder / "build.json", {
            "v": 1, "tag": tag, "worktree": str(worktree or self.temp), "commit": "0" * 40,
            "files": {name: {} for name in files}, "needs_worktree": str(needs) if needs else None})
        return folder


def lock_positions(command):
    """The order in which `command` takes its lock files."""
    return [Path(part).name for part in command if str(part).endswith(".lock")]


class PidTests(unittest.TestCase):
    def test_an_ended_unreaped_child_is_not_alive_and_a_running_one_is(self):
        ended = subprocess.Popen(["true"])
        time.sleep(0.3)  # ended, not reaped: a zombie
        self.assertFalse(game.pid_alive(ended.pid))
        ended.wait()
        running = subprocess.Popen(["sleep", "30"])
        try:
            self.assertTrue(game.pid_alive(running.pid))
        finally:
            running.kill()
            running.wait()


class LockOrderTests(Temp):
    def test_timing_lock_comes_last(self):
        self.assertEqual(lock_positions(game.locked(self.machine, ["run", "timing-shared"], ["x"])),
                         [".run.lock", ".timing.lock"])
        for order in (["timing-shared", "run"], ["timing", "gate"], ["timing", "timing-shared"], ["gate", "run"]):
            with self.assertRaises(game.Failure, msg=order):
                game.locked(self.machine, order, ["x"])

    def test_every_chain_kind_takes_run_or_gate_before_timing(self):
        wt = self.temp / "wt"
        (wt / "rust").mkdir(parents=True)
        spec = {"v": 1, "steps": [
            {"kind": "build", "wt": str(wt), "tag": "br"},
            {"kind": "clippy", "wt": str(wt)},
            {"kind": "gate", "wt": str(wt)},
            {"kind": "sim02", "tag": "br"},
            {"kind": "scene", "tag": "br", "spec": "s.json", "out": "saves"},
            {"kind": "compare", "args": ["sim02", "--base", "ctl", "--branch", "br"]},
            {"kind": "timing", "wt": str(wt), "level": "R", "control": "ctl", "branch": "br", "base": "dev"},
            {"kind": "cmd", "cmd": "true", "locks": ["run", "timing-shared"]},
            {"kind": "wait", "pid": 1}]}
        file = self.round / "chain.json"
        file.write_text(json.dumps(spec))
        chain = game.Chain(file, self.machine)
        seen = {}
        for step in chain.steps:
            for label, command, *_ in step.plan():
                if command is None:
                    continue
                order = lock_positions(command)
                seen[label] = order
                if ".timing.lock" in order:
                    self.assertEqual(order[-1], ".timing.lock", label)
                    self.assertEqual(order.count(".timing.lock"), 1, label)
        self.assertEqual(seen["gate"], [".gate.lock", ".timing.lock"])
        self.assertEqual(seen["sim02"], [".run.lock", ".timing.lock"])
        # The build slot takes the timing lock after its slot: a waiting build holds nothing (`TOOLS-75`).
        self.assertEqual(seen["clippy"], [])
        self.assertEqual(game.slot(self.machine, ["build"]), [str(self.machine.build_slot), "cargo", "build"])
        gate = game.Chain(file, self.machine).steps[2].plan()
        self.assertEqual([label for label, *_ in gate], ["import", "gate"])
        self.assertIn("-x", gate[1][1])
        self.assertTrue(all(guarded for *_, guarded in gate))
        # The gate never sees a display and never repairs imports on the real profile.
        command = [str(part) for part in gate[1][1]]
        self.assertEqual(command[command.index("env"):], ["env", "-u", "DISPLAY", "-u", "WAYLAND_DISPLAY",
                                                         "METRUM_SKIP_GODOT_IMPORT_REPAIR=1", "./run.sh", "--test"])

    def test_a_bad_step_stops_the_chain_before_it_runs(self):
        file = self.round / "chain.json"
        file.write_text(json.dumps({"v": 1, "steps": [{"kind": "cmd", "cmd": "touch ran"}, {"kind": "stills"}]}))
        with self.assertRaises(game.Failure):  # a stills step needs its job
            game.Chain(file, self.machine)
        self.assertFalse((self.round / "ran").exists())

    def test_stills_and_editor_steps_run_their_commands_guarded(self):
        file = self.round / "chain.json"
        file.write_text(json.dumps({"v": 1, "steps": [{"kind": "stills", "job": "jobs/l3.json", "args": ["--by", "lot"]}]}))
        [(label, command, cwd, env, guarded)] = game.Chain(file, self.machine).steps[0].plan()
        self.assertTrue(guarded)
        command = [str(part) for part in command]
        self.assertEqual(command[2:5], ["stills", "shoot", str(self.round / "jobs/l3.json")])
        self.assertIn("lot", command)
        file.write_text(json.dumps({"v": 1, "steps": [{"kind": "editor", "args": ["validate", "--pack", "mods/k", "--tag", "br"]}]}))
        [(label, command, cwd, env, guarded)] = game.Chain(file, self.machine).steps[0].plan()
        self.assertTrue(guarded)
        self.assertEqual([str(part) for part in command][2:4], ["editor", "validate"])


class GuardTests(Temp):
    def settings(self):
        home = self.temp / "home"
        settings = home / ".config/godot/editor_settings-4.7.tres"
        settings.parent.mkdir(parents=True)
        settings.write_text("settings")
        return home, settings

    def test_a_touched_settings_file_is_a_refusal(self):
        home, settings = self.settings()
        paths = game.guard_paths(home)
        self.assertIn(settings, paths)
        with self.assertRaises(game.Refusal) as caught, contextlib.redirect_stderr(io.StringIO()):
            with game.Guarded("a fake launch", paths):
                os.utime(settings, ns=(1, 1))
        self.assertEqual(caught.exception.status, game.GUARD)
        self.assertIn("editor_settings-4.7.tres", str(caught.exception))
        with game.Guarded("a quiet launch", paths):
            pass

    def test_a_chain_step_that_touches_the_settings_stops_with_status_4(self):
        home, settings = self.settings()
        file = self.round / "chain.json"
        file.write_text(json.dumps({"v": 1, "name": "g", "steps": [
            {"kind": "cmd", "name": "launch", "godot": True, "cmd": f"touch -d '2001-01-01' '{settings}'"},
            {"kind": "cmd", "name": "after", "cmd": "touch after"}]}))
        with contextlib.redirect_stderr(io.StringIO()) as err:
            status, record = game.Chain(file, self.machine).run(guard=lambda: game.guard_paths(home))
        self.assertEqual(status, game.GUARD)
        self.assertEqual([s["state"] for s in record["steps"]], ["guard", "not run"])
        self.assertIn("GUARD", err.getvalue())
        self.assertFalse((self.round / "after").exists())

    def test_the_isolated_import_is_guarded_end_to_end(self):
        # A fake godot that fills .godot and, like the 2026-11-29 bare import, rewrites the
        # player's settings: the command exits 4 with the loud line.
        home, settings = self.settings()
        bin_dir = self.temp / "path"
        script(bin_dir / "godot", 'mkdir -p "$3/.godot"; touch -d 2001-01-01 "$FAKE_SETTINGS"\n')
        wt = self.temp / "wt"
        (wt / "godot").mkdir(parents=True)
        env = dict(os.environ, HOME=str(home), FAKE_SETTINGS=str(settings),
                   PATH=f"{bin_dir}:{os.environ['PATH']}", METRUM_GAME_TARGET=str(self.machine.target))
        result = subprocess.run([sys.executable, ROOT / "tools/game.py", "worktree", "import", wt,
                                 "--round", self.round], env=env, capture_output=True, text=True)
        self.assertEqual(result.returncode, game.GUARD, result.stderr)
        self.assertIn("GUARD: the player's Godot profile changed", result.stderr)
        # Untouched, the same import passes.
        script(bin_dir / "godot", 'mkdir -p "$3/.godot"\n')
        result = subprocess.run([sys.executable, ROOT / "tools/game.py", "worktree", "import", wt,
                                 "--round", self.round], env=env, capture_output=True, text=True)
        self.assertEqual(result.returncode, game.OK, result.stderr)

    def test_a_pack_inside_the_players_profile_is_refused(self):
        mods = Path.home() / ".local/share/godot/app_userdata/Metrum Rise/mods/kuopio"
        with self.assertRaises(game.Refusal):
            game.refuse_player_path(mods)
        game.refuse_player_path(self.temp)


class ChainTests(Temp):
    def fake_worktree(self):
        wt = self.temp / "wt"
        script(wt / "run.sh", """\
            env > "$(dirname "$0")/gate.env"
            echo "Test stages (logs in $(dirname "$0")/logs):"
            echo "  rust           PASS  0m01s"
            echo "  godot-main     PASS  0m01s"
            echo
            echo "Tests PASSED: stages 0m01s, overall 0m02s."
            """)
        return wt

    def chain(self, steps, name="r"):
        file = self.round / f"{name}.json"
        file.write_text(json.dumps({"v": 1, "name": name, "steps": steps}))
        return game.Chain(file, self.machine)

    def test_a_chain_runs_its_steps_waits_on_a_pid_and_records_statuses(self):
        wt = self.fake_worktree()
        sleeper = subprocess.Popen(["sleep", "0.3"])
        (self.round / "stills.pid").write_text(f"{sleeper.pid}\n")
        chain = self.chain([
            {"kind": "wait", "name": "stills", "pid_file": "stills.pid", "poll_s": 0.05},
            {"kind": "cmd", "name": "check", "cmd": "echo first > order"},
            {"kind": "gate", "wt": str(wt), "import": False},
            {"kind": "cmd", "name": "last", "cmd": "echo last >> order"}])
        status, record = chain.run(guard=lambda: [])
        sleeper.wait()
        self.assertEqual(status, game.OK)
        self.assertEqual([s["state"] for s in record["steps"]], ["ok"] * 4)
        self.assertEqual((self.round / "order").read_text(), "first\nlast\n")
        self.assertIn("Tests PASSED", record["steps"][2]["note"])
        env = (wt / "gate.env").read_text()
        self.assertIn("METRUM_SKIP_GODOT_IMPORT_REPAIR=1", env)
        self.assertNotIn("\nDISPLAY=", "\n" + env)
        saved = json.loads((self.round / "chain/r/status.json").read_text())
        self.assertEqual(saved["state"], "done")
        status, out, _ = run_main(["status", str(self.round / "chain/r")], self.machine)
        self.assertEqual(status, game.OK)
        self.assertLessEqual(len(out.splitlines()), 10)
        self.assertIn("done, 4/4 steps ok", out)

    def test_a_failed_step_stops_the_chain_unless_it_continues(self):
        chain = self.chain([
            {"kind": "cmd", "name": "soft", "cmd": "exit 3", "continue": True},
            {"kind": "cmd", "name": "hard", "cmd": "exit 1"},
            {"kind": "cmd", "name": "never", "cmd": "touch never"}])
        status, record = chain.run()
        self.assertEqual(status, game.NO)
        self.assertEqual([(s["state"], s["exit"]) for s in record["steps"]],
                         [("failed", 3), ("failed", 1), ("not run", None)])
        self.assertFalse((self.round / "never").exists())
        status, out, _ = run_main(["status", str(self.round)], self.machine)
        self.assertEqual(status, game.NO)
        self.assertIn("log:", out)
        # --from restarts at a step; the earlier ones are skipped.
        status, record = chain.run(start="never")
        self.assertEqual(status, game.OK)
        self.assertEqual([s["state"] for s in record["steps"]], ["skipped", "skipped", "ok"])

    def test_a_missing_pid_file_fails_its_step_not_the_runner(self):
        status, record = self.chain([{"kind": "wait", "pid_file": "nothing.pid"},
                                     {"kind": "cmd", "cmd": "true"}]).run()
        self.assertEqual(status, game.NO)
        self.assertEqual([s["state"] for s in record["steps"]], ["failed", "not run"])
        self.assertIn("FileNotFoundError", record["steps"][0]["note"])

    def test_a_stop_while_a_step_starts_still_stops_its_children(self):
        # The stop arrives inside the start itself, before the runner knows the step's group:
        # the runner holds it and stops the group once it does.
        started, real = [], subprocess.Popen

        def popen_then_stop(*args, **kwargs):
            child = real(*args, **kwargs)
            started.append(child.pid)
            os.kill(os.getpid(), 15)
            return child
        chain = self.chain([{"kind": "cmd", "cmd": "sleep 60"}, {"kind": "cmd", "cmd": "true"}])
        game.subprocess.Popen = popen_then_stop
        try:
            status, record = chain.run()
        finally:
            game.subprocess.Popen = real
        self.assertEqual(status, game.FAIL)
        self.assertEqual([s["state"] for s in record["steps"]], ["killed", "not run"])
        self.assertEqual(len(started), 1)
        deadline = time.monotonic() + 5
        while game.pid_alive(started[0]) and time.monotonic() < deadline:
            time.sleep(0.02)
        self.assertFalse(game.pid_alive(started[0]))

    def test_a_stopped_chain_stops_its_steps_children(self):
        file = self.round / "k.json"
        file.write_text(json.dumps({"v": 1, "steps": [
            {"kind": "cmd", "cmd": "sleep 60 & echo $! > child.pid; wait"}]}))
        status, out, _ = run_main(["chain", str(file), "--detach"], self.machine)
        chain_pid = int((self.round / "chain/k/chain.pid").read_text())
        deadline = time.monotonic() + 10
        while not (self.round / "child.pid").exists() and time.monotonic() < deadline:
            time.sleep(0.05)
        grandchild = int((self.round / "child.pid").read_text())
        os.kill(chain_pid, 15)
        while game.pid_alive(grandchild) and time.monotonic() < deadline:
            time.sleep(0.05)
        self.assertFalse(game.pid_alive(grandchild))
        while game.pid_alive(chain_pid) and time.monotonic() < deadline:
            time.sleep(0.05)
        record = game.read_status(self.round / "chain/k/status.json")
        self.assertEqual((record["state"], record["steps"][0]["state"]), ("failed", "killed"))

    def test_chain_stop_signals_the_runner_which_stops_its_step(self):
        file = self.round / "s.json"
        file.write_text(json.dumps({"v": 1, "steps": [
            {"kind": "cmd", "cmd": "sleep 60 & echo $! > child.pid; wait"}, {"kind": "cmd", "cmd": "touch never"}]}))
        status, out, _ = run_main(["chain", str(file), "--detach"], self.machine)
        deadline = time.monotonic() + 10
        while not (self.round / "child.pid").exists() and time.monotonic() < deadline:
            time.sleep(0.05)
        grandchild = int((self.round / "child.pid").read_text())
        status, out, _ = run_main(["chain", "stop", str(self.round)], self.machine)
        self.assertEqual(status, game.OK, out)
        self.assertIn("chain s stopped", out)
        self.assertFalse(game.pid_alive(grandchild))
        record = game.read_status(self.round / "chain/s/status.json")
        self.assertEqual([s["state"] for s in record["steps"]], ["killed", "not run"])
        self.assertFalse((self.round / "never").exists())
        # Nothing runs now; and a PID that is no chain runner is never signalled.
        status, out, err = run_main(["chain", "stop", str(self.round)], self.machine)
        self.assertEqual(status, game.FAIL)
        sleeper = subprocess.Popen(["sleep", "30"])
        try:
            record.update(state="running", pid=sleeper.pid)
            game.write_json(self.round / "chain/s/status.json", record)
            status, out, err = run_main(["chain", "stop", str(self.round / "chain/s")], self.machine)
            self.assertEqual(status, game.GUARD, err)
            self.assertTrue(game.pid_alive(sleeper.pid))
        finally:
            sleeper.kill()
            sleeper.wait()

    def test_a_gate_steps_note_is_the_gates_digest_not_the_imports_line(self):
        wt = self.fake_worktree()
        (wt / "godot").mkdir()
        path = self.temp / "path"
        script(path / "godot", 'mkdir -p "$3/.godot"\n')
        env = dict(os.environ)
        os.environ.update(PATH=f"{path}:{os.environ['PATH']}", METRUM_GAME_TARGET=str(self.machine.target))
        try:
            status, record = self.chain([{"kind": "gate", "wt": str(wt)}], name="g").run(guard=lambda: [])
        finally:
            os.environ.clear()
            os.environ.update(env)
        self.assertEqual(status, game.OK, record)
        self.assertTrue(record["steps"][0]["note"].startswith("Tests PASSED"), record["steps"][0]["note"])

    def test_detach_and_wait_on_the_chains_pid(self):
        chain_file = self.round / "d.json"
        chain_file.write_text(json.dumps({"v": 1, "steps": [{"kind": "cmd", "cmd": "sleep 0.5"}]}))
        status, out, _ = run_main(["chain", str(chain_file), "--detach"], self.machine)
        self.assertEqual(status, game.OK, out)
        pid = int((self.round / "chain/d/chain.pid").read_text())
        deadline = time.monotonic() + 10
        while not (self.round / "chain/d/status.json").exists() and time.monotonic() < deadline:
            time.sleep(0.05)
        game.POLL_S, poll = 0.05, game.POLL_S
        try:
            status, out, _ = run_main(["wait", str(self.round / "chain/d")], self.machine)
        finally:
            game.POLL_S = poll
        self.assertEqual(status, game.OK, out)
        self.assertIn("done", out)
        self.assertEqual(game.read_status(self.round / "chain/d/status.json")["pid"], pid)

    def test_wait_gives_up_with_status_5(self):
        sleeper = subprocess.Popen(["sleep", "30"])
        game.POLL_S, poll = 0.05, game.POLL_S
        try:
            status, out, _ = run_main(["wait", "--pid", str(sleeper.pid), "--timeout-min", "0.005"], self.machine)
            self.assertEqual(status, game.RUNNING)
        finally:
            game.POLL_S = poll
            sleeper.kill()
            sleeper.wait()

    def test_dry_run_shows_every_command(self):
        wt = self.fake_worktree()
        file = self.round / "x.json"
        file.write_text(json.dumps({"v": 1, "steps": [{"kind": "gate", "wt": str(wt)}]}))
        status, out, _ = run_main(["chain", str(file), "--dry-run"], self.machine)
        self.assertEqual(status, game.OK)
        self.assertIn("gate-0/import [guarded]", out)
        self.assertIn(".gate.lock flock -x", out)
        self.assertFalse((self.round / "chain/x/status.json").exists())


class RoundTests(Temp):
    def test_the_current_folder_is_the_round_when_it_holds_a_rounds_mark(self):
        env, cwd = dict(os.environ), os.getcwd()
        os.environ.pop("METRUM_ROUND", None)
        try:
            os.chdir(self.round)
            with self.assertRaises(game.Failure):
                game.round_dir(None)
            (self.round / "TOOL-LOG.md").write_text("# log\n")
            self.assertEqual(game.round_dir(None), self.round)
            (self.round / "TOOL-LOG.md").unlink()
            self.fake_build("br", {"metrum-game": ""})
            self.assertEqual(game.round_dir(None), self.round)
            # The flag and the variable still win.
            self.assertEqual(game.round_dir(str(self.temp / "other")), self.temp / "other")
        finally:
            os.chdir(cwd)
            os.environ.clear()
            os.environ.update(env)


class RebaseTests(Temp):
    def git(self, *args, cwd=None):
        return subprocess.run(["git", "-C", str(cwd or self.repo), *args], check=True, capture_output=True,
                              text=True).stdout

    def test_a_branch_is_replayed_onto_dev_past_the_lfs_noise(self):
        self.repo = self.temp / "repo"
        self.repo.mkdir()
        self.git("init", "-q", "-b", "dev")
        self.git("config", "user.email", "t@example.invalid")
        self.git("config", "user.name", "t")
        (self.repo / ".gitattributes").write_text("*.png filter=lfs diff=lfs merge=lfs -text\n")
        (self.repo / "shot.png").write_text("image\n")
        (self.repo / "code.txt").write_text("one\n")
        self.git("add", ".")
        self.git("commit", "-q", "-m", "base")
        wt = self.temp / "wt"
        self.git("worktree", "add", "-q", "-b", "feature", str(wt))
        (wt / "feature.txt").write_text("feature\n")
        self.git("add", "feature.txt", cwd=wt)
        self.git("commit", "-q", "-m", "feature", cwd=wt)
        (self.repo / "dev.txt").write_text("dev\n")
        self.git("add", "dev.txt")
        self.git("commit", "-q", "-m", "dev moved")
        # The LFS noise: an LFS file shows as changed in the worktree, as the pointer files do.
        (wt / "shot.png").write_text("version https://git-lfs.github.com/spec/v1\n")
        (wt / "code.txt").write_text("uncommitted\n")
        status, out, err = run_main(["worktree", "rebase", str(wt), "--onto", "dev", "--round", str(self.round)],
                                    self.machine)
        self.assertEqual(status, game.FAIL, out + err)
        self.assertIn("code.txt", err)
        (wt / "code.txt").write_text("one\n")
        status, out, err = run_main(["worktree", "rebase", str(wt), "--onto", "dev", "--round", str(self.round)],
                                    self.machine)
        self.assertEqual(status, game.OK, out + err)
        self.assertIn("feature: 1 commit(s) replayed onto dev", out)
        self.assertIn("1 LFS noise file(s) ignored", out)
        self.assertEqual(self.git("log", "--format=%s", cwd=wt).split(), ["feature", "dev", "moved", "base"])
        self.assertTrue((wt / "dev.txt").is_file() and (wt / "feature.txt").is_file())
        status, out, err = run_main(["worktree", "rebase", str(wt), "--round", str(self.round)], self.machine)
        self.assertIn("already contains dev", out)


class CompareTests(Temp):
    PRODUCT = """\
        out="$4"; mkdir -p "$out"
        if [ -n "$MISSING" ]; then echo "this build lacks the query lots" >&2; exit 3; fi
        printf '%s\\n' '{"cell":{"climb":0.08},"key":0,"query":"scene","row":{"pad":1.5,"verdict":"built"},"step":0}' \\
          '{"cell":{"climb":0.08},"key":1,"query":"scene","row":{"pad":PAD,"verdict":"built"},"step":0}' > "$out/product.jsonl"
        echo '{"seconds":[1.0],"v":1}' > "$out/product.side.json"
        """

    def builds(self, branch_pad="2.25"):
        self.fake_build("ctl", {"metrum-game": self.PRODUCT.replace("PAD", "2.25")})
        self.fake_build("br", {"metrum-game": self.PRODUCT.replace("PAD", branch_pad)})
        product = self.round / "hill.json"
        product.write_text('{"v":1,"steps":[]}')
        return product

    def test_a_json_product_written_as_lines_compares_by_key(self):
        # A test's `.json` product may hold one object a line (`TERRAIN-84` digests).
        a, b = self.temp / "a.json", self.temp / "b.json"
        a.write_text('{"tile":[0,0],"digest":"1"}\n{"tile":[1,0],"digest":"2"}\n')
        b.write_text('{"tile":[0,0],"digest":"1"}\n{"tile":[1,0],"digest":"3"}\n')
        result = game.compare_paths(a, b, ("tile",))
        self.assertEqual((result["rows"], len(result["differs"])), (2, 1))

    def test_sqlite_files_compare_table_by_table(self):
        # PERF-41: two cities equal in content whatever their stored row order; a changed table
        # is named.
        import sqlite3
        a, b = self.temp / "a.sqlite", self.temp / "b.sqlite"
        for path, rows in ((a, [(1, 0.5), (2, 1.5)]), (b, [(2, 1.5), (1, 0.5)])):
            connection = sqlite3.connect(path)
            connection.executescript("CREATE TABLE agents(id INTEGER, x REAL); CREATE TABLE meta(v TEXT);"
                                     "INSERT INTO meta VALUES ('k');")
            connection.executemany("INSERT INTO agents VALUES (?, ?)", rows)
            connection.commit()
            connection.close()
        result = game.compare_paths(a, b, tables=True)
        self.assertEqual((result["rows"], result["differs"]), (2, []))
        connection = sqlite3.connect(b)
        connection.execute("UPDATE agents SET x = 1.25 WHERE id = 2")
        connection.commit()
        connection.close()
        result = game.compare_paths(a, b, tables=True)
        self.assertEqual([json.loads(entry["key"])["table"] for entry in result["differs"]], ["agents"])
        self.assertEqual(len(game.compare_paths(a, b)["differs"]), 1)

    def test_equal_products_and_a_changed_side(self):
        product = self.builds()
        argv = ["compare", "product", "--round", str(self.round), "--base", "ctl", "--branch", "br", str(product)]
        status, out, err = run_main(argv, self.machine)
        self.assertEqual((status, out.strip()), (game.OK, "equal: 2 rows"), err)
        for tag in ("ctl", "br"):
            (self.round / "bin" / tag / "metrum-game").unlink()
            (self.round / "bin" / tag / "build.json").unlink()
            (self.round / "bin" / tag).rmdir()
        self.builds(branch_pad="2.5")
        status, out, _ = run_main(argv, self.machine)
        self.assertEqual(status, game.NO)
        self.assertIn("differs: 1 of 2 rows", out)
        self.assertIn("pad 2.25 -> 2.5", out)
        diff = json.loads((self.round / "compare/hill/diff.json").read_text())
        self.assertEqual(diff["differs"][0]["fields"], [["pad", 2.25, 2.5]])

    def test_a_side_lacking_the_query_is_status_3(self):
        product = self.builds()
        os.environ["MISSING"] = "1"
        try:
            status, _, err = run_main(["compare", "product", "--round", str(self.round), "--base", "ctl",
                                       "--branch", "br", str(product)], self.machine)
        finally:
            del os.environ["MISSING"]
        self.assertEqual(status, game.MISSING)
        self.assertIn("lacks", err)

    def test_the_test_escape_hatch_runs_in_the_executables_worktree(self):
        wt = self.temp / "wt"
        (wt / "rust").mkdir(parents=True)
        body = """\
            [ "$(basename "$PWD")" = rust ] || exit 9
            echo '[{"asset":"a","climb":0.0,"support":1},{"asset":"b","climb":0.0,"support":2}]' > "$L1_OUT"
            echo "test result: ok. 1 passed"
            """
        self.fake_build("ctl", {"lib-test": body}, needs=wt)
        self.fake_build("br", {"lib-test": body.replace('"support":2', '"support":3')}, needs=wt)
        status, out, err = run_main(["compare", "test", "probe::l1_hillside_shipped", "--out-env", "L1_OUT",
                                     "--key", "asset,climb", "--round", str(self.round),
                                     "--base", "ctl", "--branch", "br"], self.machine)
        self.assertEqual(status, game.NO, err)
        self.assertIn("asset=b climb=0.0: support 2 -> 3", out)
        # A test that writes a folder (saves and views) compares file by file, saves by bytes.
        folder = """\
            mkdir -p "$L1_OUT"; echo save > "$L1_OUT/climb00.sqlite"; echo '{"v":1}' > "$L1_OUT/climb00.views.json"
            echo "test result: ok. 1 passed"
            """
        for tag in ("ctl", "br"):
            script(self.round / "bin" / tag / "lib-test", folder)
        status, out, err = run_main(["compare", "test", "probe::l1_hillside_shipped", "--out-env", "L1_OUT",
                                     "--round", str(self.round), "--base", "ctl", "--branch", "br"], self.machine)
        self.assertEqual((status, out.strip()), (game.OK, "equal: 2 rows in 2 files"), err)
        self.assertTrue((self.round / "compare/l1_hillside_shipped/diff.json").is_file())

    def test_files_compare_by_key_ignoring_times(self):
        a, b = self.temp / "a", self.temp / "b"
        for folder, ms in ((a, 1.0), (b, 2.0)):
            folder.mkdir()
            (folder / "x.json").write_text(json.dumps({"verdict": "ready", "elapsed_ms": ms}))
        status, out, _ = run_main(["compare", "files", str(a), str(b)], self.machine)
        self.assertEqual(status, game.NO)
        status, out, _ = run_main(["compare", "files", str(a), str(b), "--ignore", "elapsed_ms"], self.machine)
        self.assertEqual((status, out.strip()), (game.OK, "equal: 1 rows in 1 files"))
        # Other files compare by their bytes; logs and side files are not products.
        (a / "s.sqlite").write_bytes(b"save")
        (b / "s.sqlite").write_bytes(b"savf")
        (a / "x.log").write_text("1")
        status, out, _ = run_main(["compare", "files", str(a), str(b), "--ignore", "elapsed_ms"], self.machine)
        self.assertEqual(status, game.NO)
        self.assertIn("s.sqlite", out)
        self.assertNotIn("x.log", out)
        # 1 and 1.0 are different bytes in a product.
        self.assertTrue(game.compare_values([1], [1.0])["differs"])

    def test_files_compare_lists_rows_the_branch_makes_worse(self):
        a, b = self.temp / "a.jsonl", self.temp / "b.jsonl"
        rows = lambda *above: "".join(json.dumps({"case": n, "above": v, "name": "x"}) + "\n"
                                      for n, v in enumerate(above))
        a.write_text(rows(1, 2, 0.5))
        b.write_text(rows(0, 3, 0.5))
        status, out, _ = run_main(["compare", "files", str(a), str(b), "--key", "case",
                                   "--worse", "above,missing"], self.machine)
        self.assertEqual(status, game.NO)
        self.assertIn("worse: 1 rows raise a --worse field", out)
        self.assertIn("worse case=1: above 2 -> 3", out)
        self.assertNotIn("worse case=0", out)
        # Without --worse nothing is listed so.
        status, out, _ = run_main(["compare", "files", str(a), str(b), "--key", "case"], self.machine)
        self.assertNotIn("worse", out)

    def test_asset_check_compares_every_asset_without_its_times(self):
        pack = self.temp / "mods/kuopio"
        for name in ("a", "b"):
            (pack / "assets" / name).mkdir(parents=True)
            (pack / "assets" / name / "asset.toml").write_text("x")
        body = 'echo "{\\"asset\\":\\"$(basename $2)\\",\\"verdict\\":\\"ready\\",\\"elapsed_ms\\":$RANDOM}"\n'
        self.fake_build("ctl", {"metrum-asset": body})
        self.fake_build("br", {"metrum-asset": body})
        status, out, err = run_main(["compare", "asset-check", str(pack), "--round", str(self.round),
                                     "--base", "ctl", "--branch", "br"], self.machine)
        self.assertEqual((status, out.strip()), (game.OK, "equal: 2 rows in 2 files"), err)

    def test_asset_check_compares_two_packs_on_one_build(self):
        for pack, verdict in (("a", "ready"), ("b", "blocked")):
            for name in ("x", "y"):
                (self.temp / pack / "assets" / name).mkdir(parents=True)
                (self.temp / pack / "assets" / name / "asset.toml").write_text(verdict if name == "y" else "ready")
        body = 'echo "{\\"asset\\":\\"$(basename $2)\\",\\"verdict\\":\\"$(cat $2/asset.toml)\\"}"\n'
        self.fake_build("br", {"metrum-asset": body})
        status, out, err = run_main(["compare", "asset-check", str(self.temp / "a"), str(self.temp / "b"),
                                     "--round", str(self.round), "--tag", "br"], self.machine)
        self.assertEqual(status, game.NO, err)
        self.assertIn("differs: 1 of 2", out)

    def test_the_ways_table_joins_a_removed_asset_to_its_replacement(self):
        # `BUILD-07`: x keeps its id, its spot now on its own route; old is replaced by old_setback.
        reports = {
            "a/x": {"foot_ways": {"entry_points": [{"label": "Entrance", "way": {"length_m": 7.751}}],
                                  "stops": [{"label": "P1", "owners": [{"length_m": 5.0}], "street": {"length_m": 6.0}}]},
                    "access": {"spots": [{"name": "P1", "kind": "street", "route": [[0, 0]]}]}},
            "b/x": {"foot_ways": {"entry_points": [{"label": "Entrance", "way": {"length_m": 11.84}}],
                                  "stops": [{"label": "P1", "owners": [{"length_m": 5.94}], "street": {"length_m": 6.5}}]},
                    "access": {"spots": [{"name": "P1", "kind": "yours", "route": [[0, 0]]}]}},
            "a/old": {"foot_ways": {"entry_points": [{"label": "Entrance", "way": None}]},
                      "access": {"docks": [{"name": "D", "route": [[0, 0]]}]}},
            "b/old_setback": {"foot_ways": {"entry_points": [{"label": "Entrance", "way": None}]},
                              "access": {"docks": [{"name": "D", "route": [[0, 0]]}]}},
        }
        for key, report in reports.items():
            pack, name = key.split("/")
            folder = self.temp / pack / "assets" / name
            folder.mkdir(parents=True)
            (folder / "asset.toml").write_text(json.dumps(dict(report, verdict="ready")))
        self.fake_build("br", {"metrum-asset": 'cat $2/asset.toml\n'})
        status, out, err = run_main(["compare", "asset-check", str(self.temp / "a"), str(self.temp / "b"),
                                     "--round", str(self.round), "--tag", "br", "--pair", "old=old_setback"], self.machine)
        self.assertEqual(status, game.NO, err)
        self.assertIn("ways: 1 of 2 assets' ways changed", out)
        table = (self.round / "compare/asset-check-packs/ways.txt").read_text()
        self.assertIn("old -> old_setback: equal: ready; door Entrance none; spots []; docks [accepted]", table)
        self.assertIn("x:\n  A ready; door Entrance 7.75; spots [street]; docks []; walks door/street [5.0/6.0]\n"
                      "  B ready; door Entrance 11.84; spots [yours]; docks []; walks door/street [5.94/6.5]", table)

    def test_place_lists_every_cell_the_new_pack_refuses_with_its_reason(self):
        # Each asset.toml holds its sweep's lines; the fake tool copies it to --out.
        cell = lambda climb, verdict, reason=None: json.dumps(dict(
            {"climb": climb, "across": 0.0, "side": 1.0, "verdict": verdict}, **({"reason": reason} if reason else {})))
        summary = lambda built, steepest: json.dumps({"built": built, "cells": 2, "steepest_built": steepest})
        sweeps = {"a/x": [cell(0.0, "built"), cell(0.1, "built"), summary(2, 0.1)],
                  "b/x": [cell(0.0, "built"), cell(0.1, "refused", "SetbackRampTooSteep"), summary(1, 0.0)],
                  "a/old": [cell(0.0, "built"), cell(0.1, "refused", "Steep"), summary(1, 0.0)],
                  "b/old_left": [cell(0.0, "built"), cell(0.1, "built"), summary(2, 0.1)],
                  "b/old_right": [cell(0.0, "built"), cell(0.1, "built"), summary(2, 0.1)]}
        for key, lines in sweeps.items():
            pack, name = key.split("/")
            folder = self.temp / pack / "assets" / name
            folder.mkdir(parents=True)
            (folder / "asset.toml").write_text("\n".join(lines) + "\n")
        body = 'while [ "$1" != "--asset" ]; do shift; done; dir=$2; while [ "$1" != "--out" ]; do shift; done; cp $dir/asset.toml $2\n'
        self.fake_build("br", {"metrum-game": body})
        status, out, err = run_main(["compare", "place", str(self.temp / "a"), str(self.temp / "b"), "--round", str(self.round),
                                     "--tag", "br", "--pair", "old=old_left", "--pair", "old=old_right"], self.machine)
        self.assertEqual(status, game.NO, err)
        self.assertIn("place: 3 assets, 1 refuse cells A builds", out)
        table = (self.round / "compare/place-packs/place.txt").read_text()
        self.assertIn("x: 2/2 built, steepest 0.1 -> 1/2 built, steepest 0.0; refuses 1 cells A builds, from climb 0.1 "
                      "(SetbackRampTooSteep)", table)
        self.assertIn("old -> old_left: 1/2 built, steepest 0.0 -> 2/2 built, steepest 0.1; builds 1 cells A refuses", table)
        self.assertIn("old -> old_right:", table)

    def test_asset_check_refuses_the_players_packs(self):
        self.fake_build("ctl", {"metrum-asset": "exit 0\n"})
        self.fake_build("br", {"metrum-asset": "exit 0\n"})
        mods = Path.home() / ".local/share/godot/app_userdata/Metrum Rise/mods/kuopio"
        status, _, _ = run_main(["compare", "asset-check", str(mods), "--round", str(self.round),
                                 "--base", "ctl", "--branch", "br"], self.machine)
        self.assertEqual(status, game.GUARD)


class BuildTests(Temp):
    def test_build_copies_the_binaries_and_records_the_worktree_a_test_executable_needs(self):
        wt = self.temp / "wt"
        (wt / "rust/game").mkdir(parents=True)
        (wt / "rust/Cargo.toml").write_text('[workspace]\nmembers = ["sim", "game"]\n')
        (wt / "rust/game/Cargo.toml").write_text(
            '[[bin]]\nname = "metrum-asset"\npath = "x"\n\n[[bin]]\nname = "metrum-game"\n')
        subprocess.run(["git", "init", "-q", str(wt)], check=True)
        subprocess.run(["git", "-C", str(wt), "-c", "user.email=a@b", "-c", "user.name=a", "commit", "-q",
                        "--allow-empty", "-m", "x"], check=True)
        deps = wt / "rust/target/release/deps"
        # A fake cargo: release bins, and each crate's test executable named in its JSON messages.
        bin_dir = self.temp / "path"
        script(bin_dir / "cargo", f"""\
            mkdir -p target/release/deps
            if [ "$1" = build ]; then echo game > target/release/metrum-game; echo asset > target/release/metrum-asset; fi
            if [ "$1" = test ]; then for name in metrum_rise metrum_rise_economy metrum_rise_sim; do echo $name > {deps}/$name-0123
              echo '{{"reason":"compiler-artifact","executable":"{deps}/'$name'-0123","profile":{{"test":true}},"target":{{"name":"'$name'","kind":["rlib"]}}}}'; done; fi
            """)
        path = os.environ["PATH"]
        os.environ["PATH"] = f"{bin_dir}:{path}"
        try:
            status, out, err = run_main(["build", "--round", str(self.round), "--wt", str(wt), "--tag", "br",
                                         "--what", "bins,test"], self.machine)
        finally:
            os.environ["PATH"] = path
        self.assertEqual(status, game.OK, err)
        record = json.loads((self.round / "bin/br/build.json").read_text())
        self.assertEqual(sorted(record["files"]), ["economy-test", "lib-test", "metrum-asset", "metrum-game", "sim-test"])
        self.assertEqual([(self.round / "bin/br" / name).read_text() for name in ("lib-test", "economy-test", "sim-test")],
                         ["metrum_rise\n", "metrum_rise_economy\n", "metrum_rise_sim\n"])
        self.assertEqual(record["needs_worktree"], str(wt))
        self.assertEqual((self.round / "bin/br/metrum-game").read_text(), "game\n")
        self.assertIn(f"lib-test needs {wt}", out)

    def test_a_debug_build_copies_the_debug_profile(self):
        wt = self.temp / "wt"
        (wt / "rust/src").mkdir(parents=True)
        (wt / "rust/Cargo.toml").write_text('[[bin]]\nname = "metrum-game"\n')
        subprocess.run(["git", "init", "-q", str(wt)], check=True)
        subprocess.run(["git", "-C", str(wt), "-c", "user.email=a@b", "-c", "user.name=a", "commit", "-q",
                        "--allow-empty", "-m", "x"], check=True)
        # A fake cargo that writes where the profile it is given puts its files.
        bin_dir = self.temp / "path"
        script(bin_dir / "cargo", """\
            profile=debug; last=
            for a in "$@"; do [ "$a" = --release ] && profile=release; [ "$last" = --profile ] && profile=$a; last=$a; done
            mkdir -p target/$profile
            echo "game $profile" > target/$profile/metrum-game; echo "lib $profile" > target/$profile/libmetrum_rise.so
            """)
        path = os.environ["PATH"]
        os.environ["PATH"] = f"{bin_dir}:{path}"
        try:
            status, out, err = run_main(["build", "--round", str(self.round), "--wt", str(wt), "--tag", "dbg",
                                         "--what", "bins,so", "--debug"], self.machine)
            quick = [run_main(["build", "--round", str(self.round), "--wt", str(wt), "--tag", "city", "--what", what,
                               "--profile", profile], self.machine)[0]
                     for what, profile in (("bins,so", "quick"), ("bins", "release"), ("bins", "fast"))]
        finally:
            os.environ["PATH"] = path
        self.assertEqual(status, game.OK, err)
        record = json.loads((self.round / "bin/dbg/build.json").read_text())
        self.assertEqual(record["profile"], "debug")
        self.assertEqual((self.round / "bin/dbg/metrum-game").read_text(), "game debug\n")
        self.assertEqual((self.round / "bin/dbg/libmetrum_rise.so").read_text(), "lib debug\n")
        # `TOOLS-75`: a quick build's tag built again in release lists no quick file as its own.
        self.assertEqual(quick[:2], [game.OK, game.OK])
        self.assertNotEqual(quick[2], game.OK)
        record = json.loads((self.round / "bin/city/build.json").read_text())
        self.assertEqual((record["profile"], sorted(record["files"])), ("release", ["metrum-game"]))
        self.assertEqual((self.round / "bin/city/metrum-game").read_text(), "game release\n")


class CleanTests(Temp):
    def test_clean_refuses_a_worktree_a_kept_test_executable_needs(self):
        wt = self.temp / "wt"
        wt.mkdir()
        self.fake_build("ctl", {"lib-test": "true\n"}, needs=wt)
        status, out, _ = run_main(["clean", str(wt), "--round", str(self.round)], self.machine)
        self.assertEqual(status, game.GUARD)
        self.assertIn("bin/ctl/lib-test", out)
        self.assertTrue(wt.is_dir())

    def test_clean_refuses_an_unrecorded_binary_holding_the_path(self):
        wt = self.temp / "wt-ctl"
        wt.mkdir()
        loose = self.round / "bin/rel-ctl"
        loose.parent.mkdir(parents=True)
        loose.write_bytes(b"\0" * (2 << 20) + str(wt).encode() + b"/rust\0")
        loose.chmod(0o755)
        status, out, _ = run_main(["clean", str(wt), "--round", str(self.round)], self.machine)
        self.assertEqual(status, game.GUARD, out)
        self.assertIn("rel-ctl", out)
        # A worktree whose path is a prefix of the baked one is not held.
        self.assertEqual(game.unrecorded_binaries([self.round], self.temp / "wt"), [])


class PacksTests(Temp):
    def test_packs_copy_reads_the_players_packs_without_git(self):
        data = self.temp / "data"
        pack = data / "godot/app_userdata/Metrum Rise/mods/kuopio"
        (pack / "assets/a").mkdir(parents=True)
        (pack / "assets/a/asset.toml").write_text("x")
        (pack / ".git").write_text("gitdir: elsewhere")
        before = game.guard_snapshot([pack, pack / "assets/a/asset.toml"])
        old = os.environ.get("XDG_DATA_HOME")
        os.environ["XDG_DATA_HOME"] = str(data)
        try:
            status, out, err = run_main(["packs", "copy", "kuopio", "--round", str(self.round)], self.machine)
            again, _, _ = run_main(["packs", "copy", "kuopio", "--round", str(self.round)], self.machine)
        finally:
            os.environ.pop("XDG_DATA_HOME") if old is None else os.environ.update(XDG_DATA_HOME=old)
        self.assertEqual(status, game.OK, err)
        self.assertEqual(again, game.FAIL)
        self.assertTrue((self.round / "mods/kuopio/assets/a/asset.toml").is_file())
        self.assertFalse((self.round / "mods/kuopio/.git").exists())
        self.assertEqual(before, game.guard_snapshot([pack, pack / "assets/a/asset.toml"]))
        self.assertIsNone(json.loads((self.round / "mods/kuopio.source.json").read_text())["commit"])

    def live_copy(self):
        """A copy of a live pack holding the frozen assets, as `packs copy` leaves it."""
        copy = self.round / "mods/kuopio"
        for asset in game.FROZEN_ASSETS:
            folder = copy / "assets" / asset
            (folder / "colours").mkdir(parents=True)
            (folder / "asset.toml").write_text(f'asset_id = "{asset}"\nthumbnail = "thumbnail.webp"\n')
            (folder / "m_lod0.glb").write_bytes(b"glb " + asset.encode())
            (folder / "colours/m_albedo.png").write_bytes(b"png")
            (folder / "thumbnail.webp").write_bytes(b"webp")
        (copy / "assets/building.residential.house_2").mkdir()
        (copy / "model_sources").mkdir()
        (copy / "model_sources/building.residential.house_1.json").write_text('{"pack_id": "kuopio"}')
        (copy / "model_sources/building.residential.house_2.json").write_text("{}")
        (copy / "pack.toml").write_text('pack_id = "kuopio"\nschema_version = 1\ndisplay_name = "Kuopio"\n'
                                        'version = "0.3.0"\nauthor = "Metrum Models"\nlicense = "CC-BY-4.0"\n'
                                        'description = "Finnish buildings."\n')
        game.write_json(self.round / "mods/kuopio.source.json",
                        {"v": 1, "pack": "kuopio", "commit": "ab" * 20, "commit_date": "2026-12-02T17:26:26+02:00",
                         "uncommitted": 3, "copied": "2026-12-02T17:30:00"})
        godot = self.temp / "godot"
        (godot / "bootstrap/mods/parking").mkdir(parents=True)
        # The fake tool's bounds: one part per pack it is given.
        self.fake_build("br", {"metrum-game": """\
            packs=$3; while [ "$1" != "--out" ]; do shift; done
            printf '%s\\n' '{"max":[1,3.25,2],"min":[-1.5,0,-2.0e-5],"part":"kuopio-test:building.residential.house_1|m_lod0.glb"}' \\
              '{"max":[1,1,1],"min":[0,0,0],"part":"parking:building.parking.small_lot|p_sign"}' \\
              '{"model_warnings":0,"parts":2}' > $2
            echo "$packs" > $(dirname $0)/packs.txt
            """})
        return copy, godot

    def test_freeze_writes_the_frozen_pack_its_record_bounds_and_digests(self):
        copy, godot = self.live_copy()
        status, out, err = run_main(["packs", "freeze", "--from", str(copy), "--tag", "br", "--to", str(godot),
                                     "--round", str(self.round)], self.machine)
        self.assertEqual(status, game.OK, out + err)
        pack = godot / "tests/mods/kuopio-test"
        self.assertEqual(sorted(p.name for p in (pack / "assets").iterdir()), sorted(game.FROZEN_ASSETS))
        house = pack / "assets/building.residential.house_1"
        self.assertEqual(sorted(p.name for p in house.rglob("*")),
                         ["asset.toml", "colours", "m_albedo.png", "m_albedo.png.import", "m_lod0.glb", "m_lod0.glb.import"])
        self.assertEqual((house / "asset.toml").read_text(), (copy / "assets/building.residential.house_1/asset.toml").read_text())
        self.assertEqual((house / "m_lod0.glb.import").read_text(), '[remap]\n\nimporter="keep"\n')
        self.assertEqual(sorted(p.name for p in (pack / "model_sources").iterdir()), ["building.residential.house_1.json"])
        toml = game.tomllib.loads((pack / "pack.toml").read_text())
        self.assertEqual((toml["pack_id"], toml["version"], toml["license"]), ("kuopio-test", "1.0.0", "CC-BY-4.0"))
        record = game.tomllib.loads((pack / "freeze.toml").read_text())
        self.assertEqual((record["source_commit"], record["source_version"], record["source_uncommitted_paths"]),
                         ("ab" * 20, "0.3.0", 3))
        self.assertEqual(record["assets"], list(game.FROZEN_ASSETS))
        bounds = (godot / "tests/lod0_bounds.txt").read_text().splitlines()
        self.assertEqual([line for line in bounds if not line.startswith("#")],
                         ["kuopio-test:building.residential.house_1\tm_lod0.glb\t-1.5 0 -2.0e-5\t1 3.25 2",
                          "parking:building.parking.small_lot\tp_sign\t0 0 0\t1 1 1"])
        self.assertTrue((self.round / "bin/br/packs.txt").read_text().strip().endswith("/bootstrap/mods/parking"))
        digests = (godot / "tests/frozen_pack.sha256").read_text()
        self.assertEqual(digests, f"{game.sha256(godot / 'tests/lod0_bounds.txt')}  lod0_bounds.txt\n"
                                  f"{game.folder_digest(pack)}  mods/kuopio-test\n")
        # A refresh raises the version; a copy without its source record is refused.
        status, _, err = run_main(["packs", "freeze", "--from", str(copy), "--tag", "br", "--to", str(godot),
                                   "--round", str(self.round)], self.machine)
        self.assertEqual(status, game.OK, err)
        self.assertEqual(game.tomllib.loads((pack / "pack.toml").read_text())["version"], "1.1.0")
        (self.round / "mods/kuopio.source.json").unlink()
        status, _, err = run_main(["packs", "freeze", "--from", str(copy), "--tag", "br", "--to", str(godot),
                                   "--round", str(self.round)], self.machine)
        self.assertEqual(status, game.FAIL)
        self.assertIn("packs copy kuopio", err)

    def test_freeze_add_leaves_the_frozen_assets_and_refuses_a_held_or_missing_one(self):
        copy, godot = self.live_copy()
        freeze = lambda *more, tag="br": run_main(["packs", "freeze", "--from", str(copy), "--tag", tag, "--to", str(godot),
                                         "--round", str(self.round), *more], self.machine)
        extra = "building.residential.house_9"
        self.assertEqual(freeze("--add", extra)[0], game.FAIL)  # not in the copy
        game.shutil.copytree(copy / "assets/building.residential.house_1", copy / "assets" / extra)
        status, _, err = freeze("--add", extra)  # no frozen pack to add to
        self.assertEqual((status, (godot / "tests").exists()), (game.FAIL, False), err)
        self.assertEqual(freeze()[0], game.OK)
        pack = godot / "tests/mods/kuopio-test"
        hashes = lambda: {p.relative_to(godot).as_posix(): game.sha256(p) for p in (godot / "tests").rglob("*") if p.is_file()}
        before = hashes()
        lines = (godot / "tests/lod0_bounds.txt").read_text().splitlines()
        for refused in (game.FROZEN_ASSETS[0], f"{extra},{game.FROZEN_ASSETS[0]}", f"{extra},building.none_1", ""):
            self.assertEqual(freeze("--add", refused)[0], game.FAIL, refused)
        self.assertEqual(hashes(), before)
        (copy / "model_sources" / f"{extra}.json").write_text("{}")
        # The copy's other assets may have moved on: an add never reads them.
        (copy / "assets" / game.FROZEN_ASSETS[0] / "asset.toml").write_text("changed")
        # The staged pack holds the added asset alone, so that is all the bounds tool may name.
        self.fake_build("add", {"metrum-game": f"""\
            while [ "$1" != "--out" ]; do shift; done
            printf '%s\\n' '{{"max":[1,2,3],"min":[0,0,0],"part":"kuopio-test:{extra}|m_lod0.glb"}}' \\
              '{{"model_warnings":0,"parts":1}}' > $2
            """})
        status, out, err = freeze("--add", extra, tag="add")
        self.assertEqual(status, game.OK, out + err)
        after = hashes()
        written = {"tests/mods/kuopio-test/pack.toml", "tests/mods/kuopio-test/freeze.toml",
                   "tests/lod0_bounds.txt", "tests/frozen_pack.sha256"}
        self.assertEqual({p for p in before if after.get(p) != before[p]}, written)
        folder = f"tests/mods/kuopio-test/assets/{extra}"
        self.assertEqual(set(after) - set(before),
                         {f"{folder}/{name}" for name in ("asset.toml", "m_lod0.glb", "m_lod0.glb.import",
                                                          "colours/m_albedo.png", "colours/m_albedo.png.import")}
                         | {f"tests/mods/kuopio-test/model_sources/{extra}.json"})
        self.assertEqual(game.tomllib.loads((pack / "pack.toml").read_text())["version"], "1.1.0")
        record = game.tomllib.loads((pack / "freeze.toml").read_text())
        self.assertEqual((record["version"], record["assets"]), ("1.0.0", [*game.FROZEN_ASSETS, extra]))
        (added,) = record["added"]
        self.assertEqual((added["assets"], added["source_commit"], added["source_commit_date"], added["source_version"],
                          added["version"]), ([extra], "ab" * 20, "2026-12-02T17:26:26+02:00", "0.3.0", "1.1.0"))
        now = (godot / "tests/lod0_bounds.txt").read_text().splitlines()
        self.assertEqual([line for line in now if extra not in line], lines)
        self.assertEqual(len(now), len(lines) + 1)
        self.assertEqual((godot / "tests/frozen_pack.sha256").read_text(), game.frozen_pack_digests(godot))
        self.assertEqual(freeze("--add", extra)[0], game.FAIL)  # frozen now

    def test_freeze_refuses_the_players_pack(self):
        mods = Path.home() / ".local/share/godot/app_userdata/Metrum Rise/mods/kuopio"
        status, _, _ = run_main(["packs", "freeze", "--from", str(mods), "--tag", "br", "--to", str(self.temp),
                                 "--round", str(self.round)], self.machine)
        self.assertEqual(status, game.GUARD)

    def test_folder_digest_reads_an_lfs_stub_through_its_oid(self):
        real, stub = self.temp / "real", self.temp / "stub"
        for folder in (real, stub):
            (folder / "a").mkdir(parents=True)
            (folder / "a/asset.toml").write_text("x")
            (folder / "a/m.glb.import").write_text("ignored")
        (real / "a/m.glb").write_bytes(b"model")
        oid = game.hashlib.sha256(b"model").hexdigest()
        (stub / "a/m.glb").write_text(f"version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize 5\n")
        self.assertEqual(game.folder_digest(real), game.folder_digest(stub))
        (stub / "a/asset.toml").write_text("y")
        self.assertNotEqual(game.folder_digest(real), game.folder_digest(stub))


SIM02_DAY = ('SIM02_DAY {{"day": {day}, "fingerprint": {fp}, "households": 5, "employed": 7, '
             '"freight_deliveries": 3, "trip_failures": 0}}')


class DigestTests(Temp):
    def test_sim02_fingerprints_side_by_side(self):
        for side, fps in (("ctl", (11, 12)), ("br", (11, 13))):
            folder = self.temp / side
            folder.mkdir()
            for run in ("baseline-30000", "baseline-10000", "fiscal_stress-10000"):
                (folder / f"envelope-{run}.log").write_text(
                    "\n".join(SIM02_DAY.format(day=4 + i, fp=fp) for i, fp in enumerate(fps)) + "\n")
        status, out, _ = run_main(["digest", "sim02", str(self.temp / "ctl"), str(self.temp / "br")], self.machine)
        lines = out.splitlines()
        self.assertEqual([line.split(" day")[0] for line in lines[:-1:2]],
                         ["baseline-10000", "fiscal_stress-10000", "baseline-30000"])
        self.assertEqual(lines[0], "baseline-10000 day 4: ctl 11 br 11 same; households 5/5, employed 7/7, "
                                   "deliveries 3/3, trip failures 0/0")
        self.assertIn("day 5: ctl 12 br 13 moved", lines[1])
        self.assertEqual(lines[-1], "6 days: 3 same, 3 moved")

    def test_compare_sim02_reuses_kept_records_and_reports_moved_days(self):
        for side, fp in (("ctl", 1), ("br", 2)):
            folder = self.round / f"sim02-{side}"
            folder.mkdir()
            (folder / "envelope-baseline-10000.log").write_text(SIM02_DAY.format(day=4, fp=fp) + "\n")
        status, out, _ = run_main(["compare", "sim02", "--reuse", "--round", str(self.round), "--base", "ctl",
                                   "--branch", "br"], self.machine)
        self.assertEqual(status, game.NO)
        self.assertEqual(out.splitlines()[0], "1 days: 0 same, 1 moved")

    def test_a_recorded_file_stands_in_for_the_control(self):
        folder = self.round / "sim02-dev"
        folder.mkdir()
        (folder / "envelope-baseline-10000.log").write_text(
            "\n".join(SIM02_DAY.format(day=4 + i, fp=fp) for i, fp in enumerate((1, 2))) + "\n")
        (folder / "report.json").write_text(json.dumps({"identity": {"git_head": "abc"}}))
        recorded = self.temp / "fingerprints.json"
        status, out, _ = run_main(["record", "sim02", str(folder), "--to", str(recorded)], self.machine)
        self.assertEqual(status, game.OK, out)
        self.assertEqual(json.loads(recorded.read_text())["commit"], "abc")
        branch = self.round / "sim02-br"
        branch.mkdir()
        (branch / "envelope-baseline-10000.log").write_text(
            "\n".join(SIM02_DAY.format(day=4 + i, fp=fp) for i, fp in enumerate((1, 3))) + "\n")
        status, out, _ = run_main(["digest", "sim02", str(recorded), str(branch)], self.machine)
        self.assertEqual(out.splitlines()[-1], "2 days: 1 same, 1 moved")
        # `--base recorded` runs no control: no lib-test for it exists in this round.
        game.RECORDED_SIM02, saved = recorded, game.RECORDED_SIM02
        try:
            status, out, _ = run_main(["compare", "sim02", "--reuse", "--round", str(self.round),
                                       "--base", "recorded", "--branch", "br"], self.machine)
        finally:
            game.RECORDED_SIM02 = saved
        self.assertEqual((status, out.splitlines()[0]), (game.NO, "2 days: 1 same, 1 moved"))

    def test_worst_frames(self):
        frame = {"minute": 485, "ms": 4.5, "agent_ms": 3.0, "snapshot_ms": 0.5, "minute_ms": 0.1, "hourly_ms": 0,
                 "pending_spawn_ms": 0, "wait_ms": 0.01, "elapsed_minutes": 1}
        day = {"speed": 1.0, "mean_ms": 2.0, "p99_ms": 3.0, "p999_ms": 4.0, "max_unpreempted_ms": 4.5, "max_ms": 5.0,
               "max_agent_ms": 3.0, "max_snapshot_ms": 0.5, "preempted_frames": 7, "worst_unpreempted": [frame] * 3,
               "worst": [frame], "wait_classes": [{"wait_below_ms": 0.25, "frames": 9, "max_ms": 4.456}]}
        log = self.temp / "session/p07-1-ctl/perf07-30000-1x.log"
        log.parent.mkdir(parents=True)
        log.write_text("noise\nPERF07_DAY " + json.dumps(day) + "\n")
        status, out, _ = run_main(["digest", "worst", str(self.temp / "session")], self.machine)
        lines = out.splitlines()
        self.assertEqual(lines[0], f"== {log}")
        self.assertIn("08:05 ms 4.50 agent 3.00", out)
        self.assertEqual(lines[-1], "   wait classes [(0.25, 9, 4.46)]")
        status, out, _ = run_main(["digest", "worst", "--scan", str(log)], self.machine)
        self.assertIn("unp1 4.50 unp2 4.50 unp3 4.50 unp12 4.50 at 08:05", out)

    def test_spread_of_same_binary_days(self):
        def day(run_s, ms):
            frames = [{"ms": ms}] * 12
            return {"speed": 1.0, "tier": 30000, "side": "ctl", "day": {
                "run_s": run_s, "max_unpreempted_ms": ms, "p999_ms": ms, "p99_ms": ms, "mean_ms": ms,
                "worst_unpreempted": frames}}
        session = self.temp / "s/session.json"
        session.parent.mkdir()
        session.write_text(json.dumps({"binary_sha": {"ctl": "abc"}, "results": {
            "a": day(1.0, 4.0), "b": day(2.0, 4.4), "c": day(1.0, 9.9)}}))
        status, out, _ = run_main(["digest", "spread", str(self.temp / "s")], self.machine)
        lines = out.splitlines()
        self.assertEqual(lines[0], "1x, same session and binary")
        # Two days (the third repeats a run_s), one pair 10 % apart.
        self.assertIn("maxunp  df   1", lines[1])
        self.assertIn("median 10.0%", lines[1])
        self.assertIn("over 8.5%: 100%  over 12%: 0%", lines[1])
        self.assertEqual(lines[-1], "32x, same session and binary")

    def test_gate_failures_with_their_first_assertion(self):
        stages = self.temp / "logs/test/1"
        stages.mkdir(parents=True)
        (stages / "rust.log").write_text(textwrap.dedent("""\
                    FAIL [   0.067s] (1043/3462) metrum_rise nodes::a::b_test
              stderr ───
                thread 'nodes::a::b_test' (1) panicked at src/a.rs:4:9:
                assertion failed: x < 1
                    FAIL [   0.067s] (1043/3462) metrum_rise nodes::a::b_test
            """))
        (stages / "godot-main.log").write_text(
            "ERROR: Create blank world failed (an earlier test's expected refusal)\n"
            "ERROR: 1 resources still in use at exit\nERROR: the four-way is marked: []\n"
            "       [0] _expect (res://tests/road_pocket_test.gd:57)\nERROR: the marked junctions have dots\n"
            "Godot test road_pocket_test FAILED with exit status 2.\n")
        gate = self.temp / "gate.log"
        gate.write_text(f"Test stages (logs in {stages}):\n  rust           FAIL  3m21s  (status 100)\n"
                        "  godot-main     FAIL  0m22s  (status 1)\n  godot-vehicle  PASS  1m23s\n\n"
                        "Tests FAILED (rust, godot-main): stages 3m21s, overall 5m01s.\n")
        status, out, _ = run_main(["digest", "gate", str(gate)], self.machine)
        self.assertEqual(status, game.NO)
        self.assertIn("nodes::a::b_test: src/a.rs:4:9: assertion failed: x < 1", out)
        self.assertIn("road_pocket_test: ERROR: the four-way is marked: []", out)
        self.assertEqual(out.count("b_test"), 1)
        early = self.temp / "early.log"
        early.write_text("Building Rust tests...\nerror[E0308]: mismatched types\n")
        status, out, _ = run_main(["digest", "gate", str(early)], self.machine)
        self.assertIn("error[E0308]", out)


class LocksTests(Temp):
    def test_holders_and_waiters_of_the_machine_locks(self):
        timing = self.machine.target / ".timing.lock"
        timing.write_text("")
        st = timing.stat()
        dev = f"{os.major(st.st_dev):02x}:{os.minor(st.st_dev):02x}"
        table = self.temp / "locks"
        table.write_text(f"1: FLOCK  ADVISORY  WRITE 11 {dev}:{st.st_ino} 0 EOF\n"
                         f"1: -> FLOCK  ADVISORY  READ 12 {dev}:{st.st_ino} 0 EOF\n"
                         f"2: FLOCK  ADVISORY  WRITE 13 {dev}:{st.st_ino + 1} 0 EOF\n"
                         f"3: POSIX  ADVISORY  WRITE 14 {dev}:{st.st_ino} 0 EOF\n")
        self.assertEqual(game.lock_table(self.machine, table),
                         [(".timing.lock", "holds", "exclusive", 11), (".timing.lock", "waits", "shared", 12)])


# ---------------------------------------------------------------------------------------------
# Stills and the editor (`TOOLS-54` G2): fake metrum-game, gamescope and godot; no Godot runs.

FAKE_GAME = """\
#!/usr/bin/env python3
import json, os, sys
from pathlib import Path
args = sys.argv[1:]
if args[0] == "scene":
    out, name = Path(args[args.index("--out") + 1]), args[args.index("--name") + 1]
    if os.environ.get("METRUM_TEST_MARK"):
        (out.parent / "scene.mark").parent.mkdir(parents=True, exist_ok=True)
        (out.parent / "scene.mark").write_text(os.environ["METRUM_TEST_MARK"])
    out.mkdir(parents=True, exist_ok=True)
    (out / f"{name}.sqlite").write_text("save " + name)
    lots = [{"lot": 0, "asset": "k:building.a", "verdict": "refused", "reason": "SiteSupportTieInInvalid"},
            {"lot": 1, "asset": "k:building.a_setback", "verdict": "built", "pad": 0.48}]
    (out / f"{name}.scene.json").write_text(json.dumps({"lots": lots}))
elif args[0] == "views":
    presets = args[args.index("--preset") + 1].split(",")
    rows = []
    for preset in presets:
        for lot, short, verdict in ((0, "a", "refused"), (1, "a_setback", "built")):
            rows.append({"name": f"{short}_{preset}", "kind": preset, "lot": lot, "verdict": verdict,
                         "eye": [0, 2, 19], "target": [0, 0, 150 if preset == "far" else 0],
                         "h": f"{short}_{preset}:0,19,2,0,0,0"})
    if "--where" in args:
        field, value = args[args.index("--where") + 1].split("=")
        rows = [r for r in rows if str(r.get(field)) == value]
    print(json.dumps({"rows": rows, "summary": {"views": len(rows)}}))
"""

# gamescope: drops its own arguments up to `--`, then runs the rest.
FAKE_GAMESCOPE = 'while [ "$1" != "--" ]; do shift; done; shift; exec "$@"\n'

# godot: the capture or editor script's work, from its job file. Each launch is counted.
FAKE_GODOT = """\
#!/usr/bin/env python3
import json, os, sys
from pathlib import Path
from PIL import Image
args = sys.argv[1:]
with open(os.environ["FAKE_LAUNCHES"], "a") as out:
    out.write(" ".join(args) + "\\n")
if os.environ.get("FAKE_SETTINGS"):
    os.utime(os.environ["FAKE_SETTINGS"], ns=(1, 1))
project = Path(args[args.index("--path") + 1])
script = args[args.index("--script") + 1]
assert (project / script[len("res://"):]).is_file(), script
if "METRUM_STILLS_JOB" in os.environ:
    job = json.loads(Path(os.environ["METRUM_STILLS_JOB"]).read_text())
    with open(os.environ["FAKE_LAUNCHES"] + ".env", "a") as out:
        out.write(json.dumps({"mark": os.environ.get("METRUM_TEST_MARK"), "parcels": job.get("parcels"), "kerbs": job.get("kerbs"),
                              "shots": [s.get("parcels") for s in job["shots"]]}) + "\\n")
    for shot in job["shots"]:
        out = Path(shot["out"]); out.mkdir(parents=True, exist_ok=True)
        images = []
        for view in shot["views"]:
            # Godot is given each camera once: world eye and target, or else the `h` form.
            assert not ("eye" in view and "h" in view), view
            if any(k in view for k in ("pointer", "ui", "tooltip")):
                with open(os.environ["FAKE_LAUNCHES"] + ".views", "a") as seen:
                    seen.write(json.dumps({k: view.get(k) for k in ("name", "pointer", "ui", "tooltip")}) + "\\n")
            for plain in ([False, True] if job["walls"] == "both" else [False]):
                name = view["name"] + ("_plain" if plain else "") + ".png"
                Image.new("RGB", (160, 100), (len(view["name"]) * 7 % 255, 90, 30)).save(out / name)
                images.append({"image": name, "settled": True, "saved": True})
        (out / "capture.json").write_text(json.dumps({"images": images}))
else:
    job = json.loads(Path(os.environ["METRUM_EDITOR_JOB"]).read_text())
    assert args[-1] == "--asset-editor" and args[-2] == "--", args
    name = [l.split("=")[1].strip('"') for l in (project / "override.cfg").read_text().splitlines() if "config/name" in l][0]
    mods = Path(os.environ["XDG_DATA_HOME"]) / "godot/app_userdata" / name / "mods"
    for aid in job["ids"]:
        pack, asset = aid.split(":")
        report = {"opened": True, "issues": [], "warnings": [{"message": "Warning: near the side"}],
                  "bounds": [0, 1, 0, 1, 2, 1] if asset.endswith("_changed") else [0, 0, 0, 1, 1, 1],
                  "access_list": [], "exported": job["export"], "export_result": "Exported" if job["export"] else ""}
        if job["export"] and asset.endswith("_changed"):
            (mods / pack / "assets" / asset / "asset.toml").write_text("rewritten\\n")
        if job.get("thumbnail"):
            # The capture: the frame (a colour per framing), its WebP as the editor encodes it, and
            # the export's thumbnail.webp, the same bytes.
            frame = Image.new("RGB", (64, 48), (200, 90, 30) if job["frame"] == "model" else (30, 90, 200))
            render = Path(job["out"]) / f"{asset}.render"
            frame.save(f"{render}.png")
            frame.save(f"{render}.webp", quality=90)
            (mods / pack / "assets" / asset / "thumbnail.webp").write_bytes(Path(f"{render}.webp").read_bytes())
            report["thumbnail"] = {"captured": True, "status": "Ready to export", "region": [0, 0, 64, 48]}
        (Path(job["out"]) / f"{asset}.json").write_text(json.dumps(report))
"""


class StillsBase(Temp):
    def setUp(self):
        super().setUp()
        try:
            from PIL import Image  # noqa: F401
        except ImportError:
            self.skipTest("Pillow is needed for the stills")
        self.path = self.temp / "path"
        script(self.path / "gamescope", FAKE_GAMESCOPE)
        (self.path / "godot").write_text(FAKE_GODOT)
        (self.path / "godot").chmod(0o755)
        self.launches = self.temp / "launches"
        self._env = dict(os.environ)
        os.environ.update(PATH=f"{self.path}:{os.environ['PATH']}", FAKE_LAUNCHES=str(self.launches))
        self.wt = self.temp / "wt"
        (self.wt / "godot/.godot").mkdir(parents=True)
        (self.wt / "godot/bin").mkdir()
        (self.wt / "godot/bin/metrum_rise.gdextension").write_text("[configuration]\n")
        (self.wt / "godot/project.godot").write_text("")
        folder = self.fake_build("br", {"metrum-game": "", "libmetrum_rise.so": ""}, worktree=self.wt)
        (folder / "metrum-game").write_text(FAKE_GAME)
        self.mods = self.round / "mods"
        (self.mods / "kuopio").mkdir(parents=True)
        (self.mods / "kuopio/pack.toml").write_text('id = "kuopio"\n')

    def tearDown(self):
        os.environ.clear()
        os.environ.update(self._env)
        super().tearDown()

    def job(self, **extra):
        (self.round / "specs").mkdir(exist_ok=True)
        (self.round / "specs/street.json").write_text(json.dumps({"v": 1, "packs": ["test", "../mods/kuopio"]}))
        job = {"v": 1, "name": "l3", "sides": ["br"], "mods": "mods",
               "views": [{"preset": "street,oblique"}, {"preset": "drive", "where": "verdict=built"}],
               "scenes": [{"name": "c08", "spec": "specs/street.json", "world": {"climb": 0.08}},
                          {"name": "c11", "spec": "specs/street.json", "world": {"climb": 0.11}}]}
        job.update(extra)
        file = self.round / "job.json"
        file.write_text(json.dumps(job))
        return file


class StillsTests(StillsBase):
    def test_a_job_shoots_every_save_of_a_side_in_one_launch_and_makes_its_sheets(self):
        status, out, err = run_main(["stills", "shoot", str(self.job()), "--round", str(self.round), "--by", "lot"],
                                    self.machine)
        self.assertEqual(status, game.OK, out + err)
        self.assertEqual(len(self.launches.read_text().splitlines()), 1)
        folder = self.round / "stills/l3"
        raw = sorted(p.name for p in (folder / "raw/br/c08").glob("*.png"))
        # Both lots' street and oblique views; the drive only of the built lot.
        self.assertEqual(raw, ["a_oblique.png", "a_setback_drive.png", "a_setback_oblique.png",
                               "a_setback_street.png", "a_street.png"])
        # Each scene's spec is the job's world over the spec, its packs made absolute.
        spec = json.loads((folder / "specs/c11.json").read_text())
        self.assertEqual(spec["world"], {"climb": 0.11})
        self.assertEqual(spec["packs"], ["test", str(self.mods / "kuopio")])
        sheets = sorted(p.name for p in (folder / "sheets").glob("*.png"))
        self.assertEqual(sheets, ["c08_a_setback_drive.png", "c08_oblique.png", "c08_street.png",
                                  "c11_a_setback_drive.png", "c11_oblique.png", "c11_street.png"])
        self.assertEqual(len(list((folder / "phone").glob("*.jpg"))), 6)
        index = (folder / "INDEX.txt").read_text()
        self.assertIn("c08_street.png: c08 a: REFUSED: SiteSupportTieInInvalid | c08 a_setback: built, pad 0.48 m", index)
        self.assertIn("1 Godot launch(es)", index)
        self.assertNotIn(str(self.temp), index.split("Raw frames")[1])
        record = json.loads((folder / "shoot.json").read_text())
        self.assertEqual(record["launches"], 1)

    def test_a_job_shows_the_parcels_and_passes_its_env_to_every_call(self):
        # Round X2: `parcels` reaches the capture (the job's default and a scene's own), `env`
        # each `metrum-game` call and the Godot launch, and both are written in INDEX.txt.
        job = self.job(parcels=True, kerbs=False, env={"METRUM_TEST_MARK": "x2"})
        spec = json.loads(job.read_text())
        spec["scenes"][1]["parcels"] = False
        job.write_text(json.dumps(spec))
        status, out, err = run_main(["stills", "shoot", str(job), "--round", str(self.round)], self.machine)
        self.assertEqual(status, game.OK, out + err)
        seen = json.loads(Path(str(self.launches) + ".env").read_text().splitlines()[0])
        self.assertEqual(seen, {"mark": "x2", "parcels": True, "kerbs": False, "shots": [None, False]})
        self.assertEqual((self.round / "stills/l3/saves/scene.mark").read_text(), "x2")
        self.assertNotIn("METRUM_TEST_MARK", os.environ)
        index = (self.round / "stills/l3/INDEX.txt").read_text()
        self.assertIn("parcel outlines shown", index)
        self.assertIn("kerbs of the lots' paving not drawn", index)
        self.assertIn("Environment: METRUM_TEST_MARK=x2.", index)
        bad = self.job(env={"METRUM_TEST_MARK": 1})
        with self.assertRaises(game.Failure):
            game_stills().load_job(bad)

    def test_a_view_drives_the_zoning_tool_and_shows_the_interface(self):
        # Round V1: a named view's `pointer` (a hover or a drag held open), `ui` and `tooltip`
        # reach the capture as they stand; a malformed one is refused before any build is read.
        drag = {"name": "drag", "eye": [0, 80, 60], "target": [0, 0, 0], "ui": True, "tooltip": "value:4",
                "pointer": {"control": "street", "value": 4, "drag": [[-60, -98], [-20, -98]], "release": True}}
        hover = {"name": "hover", "h": "0,0,80,0,-60,0", "pointer": {"control": "block", "value": 1, "hover": [5, 5]}}
        job = self.job(views=[{"preset": "street"}, drag, hover])
        status, out, err = run_main(["stills", "shoot", str(job), "--round", str(self.round), "--only", "c08"],
                                    self.machine)
        self.assertEqual(status, game.OK, out + err)
        seen = [json.loads(line) for line in Path(str(self.launches) + ".views").read_text().splitlines()]
        self.assertEqual(seen, [{k: drag.get(k) for k in ("name", "pointer", "ui", "tooltip")},
                                {k: hover.get(k) for k in ("name", "pointer", "ui", "tooltip")}])
        for bad in ({"name": "p", "preset": "street", "pointer": {"hover": [0, 0]}},
                    {"name": "p", "eye": [0, 1, 0], "target": [0, 0, 0], "pointer": {"drag": [[0, 0]]}},
                    {"name": "p", "eye": [0, 1, 0], "target": [0, 0, 0], "pointer": {"hover": [0, 0], "drag": [[0, 0], [1, 1]]}},
                    {"name": "p", "eye": [0, 1, 0], "target": [0, 0, 0], "pointer": {"hover": [0, 0], "value": 11}},
                    {"name": "p", "eye": [0, 1, 0], "target": [0, 0, 0], "tooltip": "value:12"},
                    {"name": "p", "eye": [0, 1, 0], "target": [0, 0, 0], "pointer": {"hover": [0, 0], "release": True}}):
            with self.assertRaises(game.Failure, msg=bad):
                game_stills().load_job(self.job(views=[bad]))

    def test_a_view_holds_the_roundabout_tool(self):
        # ROAD-149: a named view's `roundabout` point reaches the capture; a malformed one is refused.
        view = {"name": "d", "eye": [0, 80, 60], "target": [0, 0, 0], "roundabout": [3, 4.5]}
        views = game_stills().load_job(self.job(views=[view]))["scenes"][0]["views"]
        self.assertEqual(views[0]["roundabout"], [3, 4.5])
        for bad in (dict(view, roundabout=[3]), dict(view, ui=True), dict(view, window={"economy": "Budget"}),
                    {"name": "d", "preset": "street", "roundabout": [0, 0]}):
            with self.assertRaises(game.Failure, msg=bad):
                game_stills().load_job(self.job(views=[bad]))

    def test_a_view_draws_a_trial_look(self):
        # CIV-07: a named view's `trial` script reaches the capture by its full path, its own keys kept.
        script = self.round / "smoke.gd"
        script.write_text("extends Node3D\n")
        view = {"name": "d", "eye": [0, 80, 60], "target": [0, 0, 0], "trial": {"script": str(script), "puffs": 5}}
        views = game_stills().load_job(self.job(views=[view]))["scenes"][0]["views"]
        self.assertEqual(views[0]["trial"], {"script": str(script), "puffs": 5})
        beside = dict(view, trial={"script": os.path.relpath(script, self.job().parent)})
        views = game_stills().load_job(self.job(views=[beside]))["scenes"][0]["views"]
        self.assertEqual(views[0]["trial"]["script"], str(script.resolve()))
        for bad in (dict(view, trial={}), dict(view, trial="smoke.gd"), dict(view, trial={"script": "none.gd"}),
                    {"name": "d", "preset": "street", "trial": {"script": str(script)}}):
            with self.assertRaises(game.Failure, msg=bad):
                game_stills().load_job(self.job(views=[bad]))

    def test_a_view_opens_a_map_view(self):
        # CIV-02: a named view's `overlay` reaches the capture; a malformed one is refused.
        view = {"name": "d", "eye": [0, 80, 60], "target": [0, 0, 0], "overlay": "smoke"}
        views = game_stills().load_job(self.job(views=[view]))["scenes"][0]["views"]
        self.assertEqual(views[0]["overlay"], "smoke")
        for bad in (dict(view, overlay="pollution"), dict(view, overlay=1), dict(view, ui=True),
                    {"name": "d", "preset": "street", "overlay": "noise"}):
            with self.assertRaises(game.Failure, msg=bad):
                game_stills().load_job(self.job(views=[bad]))

    def test_a_view_holds_a_drawn_area(self):
        # ECON-82 F5: a named view's `area` reaches the capture; a malformed one is refused.
        area = {"building": 2, "polygon": [[0, 0], [9, 0], [9, 9.5]]}
        view = {"name": "d", "eye": [0, 80, 60], "target": [0, 0, 0], "area": area}
        views = game_stills().load_job(self.job(views=[view]))["scenes"][0]["views"]
        self.assertEqual(views[0]["area"], area)
        for bad in (dict(view, area=[0, 0]), dict(view, area=dict(area, polygon=[[0, 0], [9, 0]])),
                    dict(view, area=dict(area, building="2")), dict(view, roundabout=[0, 0]),
                    {"name": "d", "preset": "street", "area": area}):
            with self.assertRaises(game.Failure, msg=bad):
                game_stills().load_job(self.job(views=[bad]))

    def test_a_view_plays_the_save_on(self):
        # ROAD-149: a named view's `play` seconds reach the capture; a malformed one is refused.
        view = {"name": "d", "eye": [0, 80, 60], "target": [0, 0, 0], "play": 2.5}
        views = game_stills().load_job(self.job(views=[view]))["scenes"][0]["views"]
        self.assertEqual(views[0]["play"], 2.5)
        for bad in (dict(view, play=0), dict(view, play="2"), dict(view, play=True), dict(view, play=601),
                    {"name": "d", "preset": "street", "play": 1}):
            with self.assertRaises(game.Failure, msg=bad):
                game_stills().load_job(self.job(views=[bad]))

    def test_a_view_opens_a_window(self):
        # Round CH-V1: a named view's open window reaches the capture; a malformed one is refused.
        view = {"name": "d", "eye": [0, 80, 60], "target": [0, 0, 0]}
        good = [dict(view, window={"building": [3, 4.5]}), dict(view, name="e", window={"economy": "Population"}),
                dict(view, name="f", window={"economy": "Education"})]
        views = game_stills().load_job(self.job(views=good))["scenes"][0]["views"]
        self.assertEqual([v["window"] for v in views], [v["window"] for v in good])
        for bad in (dict(view, window={"building": 3}), dict(view, window={"economy": "Weather"}),
                    dict(view, window={}), dict(view, window={"building": [0, 0], "economy": "Budget"}),
                    dict(view, window={"economy": "Budget"}, ui=True),
                    {"name": "d", "preset": "street", "window": {"economy": "Budget"}}):
            with self.assertRaises(game.Failure, msg=bad):
                game_stills().load_job(self.job(views=[bad]))

    def test_a_view_stands_vehicles(self):
        # `ECON-82` round F4a: models no trip draws, stood for a shot; a malformed one is refused.
        view = {"name": "d", "eye": [0, 80, 60], "target": [0, 0, 0]}
        stood = {"asset": "vehicles:vehicle.utility.forwarder", "at": [3, 4.5]}
        good = [dict(view, vehicles=[stood, dict(stood, turn=90, empty=True, paint=2),
                                    dict(stood, lamps=65, closeup=True)])]
        views = game_stills().load_job(self.job(views=good))["scenes"][0]["views"]
        self.assertEqual(views[0]["vehicles"], good[0]["vehicles"])
        for bad in (dict(view, vehicles=[]), dict(view, vehicles=[dict(stood, at=3)]),
                    dict(view, vehicles=[dict(stood, asset="forwarder")]),
                    dict(view, vehicles=[dict(stood, load=False)]), dict(view, vehicles=[dict(stood, paint=64)]),
                    dict(view, vehicles=[dict(stood, lamps=128)]), dict(view, vehicles=[dict(stood, closeup=1)]),
                    {"name": "d", "preset": "street", "vehicles": [stood]}):
            with self.assertRaises(game.Failure, msg=bad):
                game_stills().load_job(self.job(views=[bad]))

    def test_the_launch_takes_run_then_timing_exclusive_on_the_p_cores_in_gamescope(self):
        command = [str(p) for p in game_stills().launch_command(self.machine, (1600, 1000), "/p", "res://s.gd", 60)]
        self.assertEqual(lock_positions(command), [".run.lock", ".timing.lock"])
        self.assertEqual(command[command.index(str(self.machine.lock("timing"))) - 1], "-x")
        self.assertEqual(command[command.index("taskset") + 1:command.index("taskset") + 3], ["-c", "0,2,4,6,8,10,12,14"])
        self.assertIn("--backend", command)
        self.assertEqual(command[command.index("--resolution") + 1], "1600x1000")

    def test_an_untimed_launch_takes_run_then_timing_shared_unpinned(self):
        command = [str(p) for p in game_stills().launch_command(self.machine, (1600, 1000), "/p", "res://s.gd", 60,
                                                                 untimed=True)]
        self.assertEqual(lock_positions(command), [".run.lock", ".timing.lock"])
        self.assertEqual(command[command.index(str(self.machine.lock("timing"))) - 1], "-s")
        self.assertNotIn("taskset", command)
        self.assertIn("--backend", command)

    def test_a_side_with_its_own_pack_copy_builds_its_scenes_from_it(self):
        # One build, the packs before and after an asset edit (`BUILD-07`).
        folder = self.fake_build("ctl", {"metrum-game": "", "libmetrum_rise.so": ""}, worktree=self.wt)
        (folder / "metrum-game").write_text(FAKE_GAME)
        before = self.round / "mods-before"
        (before / "kuopio").mkdir(parents=True)
        (before / "kuopio/pack.toml").write_text('id = "kuopio"\n')
        job = self.job(sides=[{"tag": "ctl", "label": "dev pack", "mods": "mods-before", "assets": {"x_setback": "x"}},
                              {"tag": "br", "label": "branch"}])
        # The job's spec, written by `job`, now names a setback version the dev pack lacks.
        (self.round / "specs/street.json").write_text(json.dumps(
            {"v": 1, "packs": ["test", "../mods/kuopio"], "lots": [{"asset": "x_setback"}, {"row": ["x_setback", "y"]}]}))
        status, out, err = run_main(["stills", "shoot", str(job), "--round", str(self.round), "--only", "c08"], self.machine)
        self.assertEqual(status, game.OK, out + err)
        shots = self.round / "stills/l3"
        spec = json.loads((shots / "specs/ctl/c08.json").read_text())
        self.assertEqual(spec["packs"], ["test", str(before / "kuopio")])
        self.assertEqual(spec["lots"], [{"asset": "x"}, {"row": ["x", "y"]}])
        self.assertEqual(json.loads((shots / "specs/c08.json").read_text())["packs"], ["test", str(self.mods / "kuopio")])
        sides = {s["tag"]: s["mods"] for s in json.loads((shots / "shoot.json").read_text())["sides"]}
        self.assertEqual(sides, {"ctl": str(before), "br": str(self.mods)})
        # A renamed lot's views take the spec's name, so the sheets pair them.
        views = [{"name": "x_street", "lot": 0, "h": "x_street:0,0,1,0,0,0"}, {"name": "y_street", "lot": 2},
                 {"name": "x_1_oblique", "lot": 1}]
        renamed = game_stills().renamed_views(views, self.round / "specs/street.json", {"x_setback": "x"})
        self.assertEqual([v["name"] for v in renamed], ["x_setback_street", "y_street", "x_setback_oblique"])
        self.assertEqual(renamed[0]["h"], "x_setback_street:0,0,1,0,0,0")
        missing = self.job(sides=[{"tag": "br", "mods": "nowhere"}])
        with self.assertRaises(game.Failure):
            game_stills().load_job(missing)

    def test_by_side_sheets_put_the_sides_side_by_side_and_enlarge_far_views(self):
        folder = self.fake_build("ctl", {"metrum-game": "", "libmetrum_rise.so": ""}, worktree=self.wt)
        (folder / "metrum-game").write_text(FAKE_GAME)
        job = self.job(sides=[{"tag": "ctl", "label": "dev"}, {"tag": "br", "label": "branch"}],
                       views=[{"preset": "street,far"}], walls="both")
        status, out, err = run_main(["stills", "shoot", str(job), "--round", str(self.round), "--only", "c08"], self.machine)
        self.assertEqual(status, game.OK, out + err)
        self.assertEqual(len(self.launches.read_text().splitlines()), 2)  # one per side
        from PIL import Image
        with Image.open(self.round / "stills/l3/sheets/c08_a_far.png") as sheet:
            # dev plain | dev textured | branch plain | branch textured, and the centre x2 below.
            self.assertEqual(sheet.size, (4 * 800 + 3 * 8, 2 * 500 + 8))
        with Image.open(self.round / "stills/l3/sheets/c08_a_street.png") as sheet:
            self.assertEqual(sheet.size[1], 500)
        status, out, _ = run_main(["stills", "diff", "l3", "--base", "ctl", "--branch", "br", "--round", str(self.round)],
                                  self.machine)
        self.assertEqual(status, game.OK, out)
        self.assertIn("equal: 8 of 8 images identical", out)

    def test_by_scene_one_sheet_holds_a_row_per_lot_of_its_views_sides(self):
        folder = self.fake_build("ctl", {"metrum-game": "", "libmetrum_rise.so": ""}, worktree=self.wt)
        (folder / "metrum-game").write_text(FAKE_GAME)
        job = self.job(sides=[{"tag": "ctl", "label": "dev"}, {"tag": "br", "label": "branch"}],
                       sheet={"by": "scene"})
        status, out, err = run_main(["stills", "shoot", str(job), "--round", str(self.round), "--only", "c08"], self.machine)
        self.assertEqual(status, game.OK, out + err)
        sheets = sorted(p.name for p in (self.round / "stills/l3/sheets").glob("*.png"))
        self.assertEqual(sheets, ["c08.png"])
        from PIL import Image
        with Image.open(self.round / "stills/l3/sheets/c08.png") as sheet:
            # Lot a: street and oblique, dev | branch each; lot a_setback adds its drive: six panels.
            self.assertEqual(sheet.size, (6 * 800 + 5 * 8, 2 * 500 + 8))
        index = (self.round / "stills/l3/INDEX.txt").read_text()
        self.assertIn("c08.png: a_street: dev, REFUSED: SiteSupportTieInInvalid | a_street: branch", index)

    def test_a_rounds_views_file_and_a_given_save_need_no_metrum_game_views(self):
        (self.round / "views.txt").write_text("close:10,5,2.5,0,0,0.5;far300:300,0,100,0,0,0.5")
        (self.round / "dump.sqlite").write_text("save")
        job = self.job(scenes=[{"name": "dump", "save": "dump.sqlite", "views": [{"file": "views.txt"}]}])
        status, out, err = run_main(["stills", "shoot", str(job), "--round", str(self.round)], self.machine)
        self.assertEqual(status, game.OK, out + err)
        views = json.loads((self.round / "stills/l3/views/br/dump.json").read_text())
        self.assertEqual(views, [{"name": "close", "h": "10,5,2.5,0,0,0.5"}, {"name": "far300", "h": "300,0,100,0,0,0.5"}])
        from PIL import Image
        with Image.open(self.round / "stills/l3/sheets/dump_far300.png") as sheet:
            self.assertEqual(sheet.size[1], 2 * 500 + 8)  # 316 m away: the centre x4 below

    def test_a_launch_that_touches_the_players_settings_is_status_4(self):
        home = self.temp / "home"
        settings = home / ".config/godot/editor_settings-4.7.tres"
        settings.parent.mkdir(parents=True)
        settings.write_text("settings")
        env = dict(os.environ, HOME=str(home), FAKE_SETTINGS=str(settings), METRUM_GAME_TARGET=str(self.machine.target))
        result = subprocess.run([sys.executable, ROOT / "tools/game.py", "stills", "shoot", self.job(),
                                 "--round", self.round], env=env, capture_output=True, text=True)
        self.assertEqual(result.returncode, game.GUARD, result.stdout + result.stderr)
        self.assertIn("GUARD: the player's Godot profile changed", result.stderr)

    def test_a_job_refuses_the_players_packs_and_a_scene_with_both_sources(self):
        job = self.job(mods=str(Path.home() / ".local/share/godot/app_userdata/Metrum Rise/mods"))
        with self.assertRaises(game.Refusal):
            game_stills().load_job(job)
        job = self.job(scenes=[{"name": "x", "spec": "s.json", "save": "x.sqlite"}])
        with self.assertRaises(game.Failure):
            game_stills().load_job(job)

    def test_diff_counts_changed_pixels_and_draws_them(self):
        from PIL import Image
        a, b = self.temp / "a", self.temp / "b"
        a.mkdir()
        b.mkdir()
        Image.new("RGB", (10, 10), (100, 100, 100)).save(a / "v.png")
        image = Image.new("RGB", (10, 10), (100, 100, 100))
        image.putpixel((1, 1), (101, 100, 100))
        image.putpixel((2, 2), (100, 160, 100))
        image.save(b / "v.png")
        Image.new("RGB", (10, 10)).save(a / "same.png")
        Image.new("RGB", (10, 10)).save(b / "same.png")
        out = self.temp / "d"
        status, text, _ = run_main(["stills", "diff", str(a), str(b), "--out", str(out)], self.machine)
        self.assertEqual(status, game.NO)
        self.assertIn("1 of 2 images identical", text)
        self.assertIn("v.png: 2 px (2.000 %), max 60/255, 1 px over 2 %", text)
        with Image.open(out / "v.png") as drawn:
            self.assertEqual(drawn.getpixel((2, 2)), (255, 0, 0))
            self.assertEqual(drawn.getpixel((1, 1)), (255, 255, 0))

    def test_image_sheets_fit_each_plan_whole_one_sheet_per_subfolder(self):
        from PIL import Image
        plans = self.round / "plans"
        (plans / "easy").mkdir(parents=True)
        Image.new("RGB", (1600, 400), (0, 0, 255)).save(plans / "easy/wide.png")
        for k in range(3):
            Image.new("RGB", (300, 600), (0, 255, 0)).save(plans / f"easy/tall{k}.png")
        Image.new("RGB", (100, 100), (255, 0, 0)).save(plans / "top.png")
        status, out, err = run_main(["stills", "sheet", str(plans), "--by", "images"], self.machine)
        self.assertEqual(status, game.OK, out + err)
        self.assertIn("easy: 4 image(s)", out)
        with Image.open(plans / "sheets/easy.png") as sheet:
            # Three panels to a row, two rows, by file name; each plan kept whole and centred:
            # a tall one 400 x 800, the wide one (last, the next row) 800 x 200.
            self.assertEqual(sheet.size, (3 * 800 + 2 * 8, 2 * 800 + 8))
            self.assertEqual(sheet.getpixel((150, 400)), (255, 255, 255))
            self.assertEqual(sheet.getpixel((400, 400)), (0, 255, 0))
            self.assertEqual(sheet.getpixel((400, 808 + 250)), (255, 255, 255))
            self.assertEqual(sheet.getpixel((400, 808 + 400)), (0, 0, 255))
        with Image.open(plans / "phone/easy.jpg") as phone:
            self.assertLessEqual(max(phone.size), 1600)
        self.assertTrue((plans / "sheets/plans.png").is_file())
        status, out, err = run_main(["stills", "sheet", str(plans), "--by", "images", "--columns", "2"], self.machine)
        self.assertEqual(status, game.OK, out + err)
        with Image.open(plans / "sheets/easy.png") as sheet:
            self.assertEqual(sheet.size, (2 * 800 + 8, 2 * 800 + 8))
        status, out, err = run_main(["stills", "sheet", str(self.round / "none"), "--by", "images"], self.machine)
        self.assertEqual(status, game.FAIL, out + err)


class EditorTests(StillsBase):
    def pack(self):
        for asset in ("building.a", "building.a_changed"):
            (self.mods / "kuopio/assets" / asset).mkdir(parents=True)
            (self.mods / "kuopio/assets" / asset / "asset.toml").write_text(f"asset {asset}\n")
        script(self.round / "bin/br/metrum-asset",
               'echo \'{"issues": [], "warnings": [{"message": "Warning: near the side"}], "bounds": [[0, 0, 0, 1, 1, 1]]}\'\n')
        return self.mods / "kuopio"

    def test_export_reports_byte_identity_and_metrum_assets_agreement(self):
        pack = self.pack()
        status, out, err = run_main(["editor", "export", "--pack", str(pack), "--tag", "br", "--round", str(self.round)],
                                    self.machine)
        self.assertEqual(status, game.NO, out + err)  # one asset's export differs
        self.assertIn("building.a: ready, 0 issue(s), 1 warning(s); export byte-identical; metrum-asset agrees", out)
        self.assertIn("building.a_changed: ready, 0 issue(s), 1 warning(s); export differs: asset.toml differs; "
                      "metrum-asset agrees; 1 part box(es) differ from glb_bounds", out)
        self.assertIn("part 0: editor [0, 1, 0, 1, 2, 1], glb_bounds [0, 0, 0, 1, 1, 1]", out)
        # The copy is only read: the editor wrote into its profile's own copy.
        self.assertEqual((pack / "assets/building.a_changed/asset.toml").read_text(), "asset building.a_changed\n")
        launch = self.launches.read_text()
        self.assertIn("--headless", launch)
        status, out, err = run_main(["editor", "validate", "--pack", str(pack), "--tag", "br", "--ids", "building.a",
                                     "--round", str(self.round)], self.machine)
        self.assertEqual(status, game.OK, out + err)


    def test_thumbnail_writes_the_editors_capture_into_the_copy_from_a_rendered_launch(self):
        pack = self.pack()
        from PIL import Image
        # A copy keeps its source's thumbnail: the helper replaces it with the editor's capture.
        Image.new("RGB", (64, 48), (90, 90, 90)).save(pack / "assets/building.a/thumbnail.webp")
        # No --frame: the default framing is the model's mesh parts (the user, 2026-12-02).
        status, out, err = run_main(["editor", "thumbnail", "--pack", str(pack), "--tag", "br", "--ids", "building.a",
                                     "--round", str(self.round)], self.machine)
        self.assertEqual(status, game.OK, out + err)
        self.assertIn("building.a: thumbnail.webp written to the copy (changed: thumbnail.webp differs); the capture "
                      "frame encoded as the editor encodes it is byte-identical", out)
        self.assertIn("against the copy's thumbnail before 3072 px (100.00 %)", out)
        folder = self.round / "editor/kuopio-br"
        self.assertEqual((pack / "assets/building.a/thumbnail.webp").read_bytes(),
                         (folder / "building.a.render.webp").read_bytes())
        with Image.open(folder / "building.a.thumbnail.png") as png:
            self.assertEqual(png.size, (64, 48))
            # The fake editor paints the model framing orange, the site framing blue.
            self.assertGreater(png.convert("RGB").getpixel((0, 0))[0], 150)
        # Rendered in gamescope under the stills' locks, never headless; the framing reaches the job.
        launch = self.launches.read_text()
        self.assertNotIn("--headless", launch)
        self.assertIn("--resolution 2560x1440", launch)
        self.assertEqual(json.loads((folder / "building.a.json").read_text())["thumbnail"]["captured"], True)
        with self.assertRaises(game.Failure):
            game_stills().command_editor(game.parser().parse_args(
                ["editor", "export", "--pack", str(pack), "--tag", "br", "--frame", "model"]), self.machine)


def game_stills():
    import game_stills
    return game_stills


class HelpTests(unittest.TestCase):
    def test_every_command_has_a_short_help_with_an_example(self):
        for name, text in game.HELP.items():
            self.assertLess(len(text.splitlines()), 40, name)
            self.assertIn("Example:", text, name)
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(game.main(["help"]), 0)
        self.assertLess(len(out.getvalue().splitlines()), 25)


class RunShHelpTests(unittest.TestCase):
    """`./run.sh --help` and an unknown option start nothing: shims for every tool a build or
    launch would call record any call."""

    def run_sh(self, *args):
        with tempfile.TemporaryDirectory() as temp:
            shims = Path(temp)
            for name in ("cargo", "rustc", "godot", "git", "git-lfs", "flock", "gamescope"):
                script(shims / name, f'echo {name} >> "{shims}/called"\n')
            result = subprocess.run(["bash", ROOT / "run.sh", *args], capture_output=True, text=True,
                                    env=dict(os.environ, PATH=f"{shims}:{os.environ['PATH']}"))
            called = (shims / "called").read_text() if (shims / "called").exists() else ""
        return result, called

    def test_help_prints_usage_and_starts_nothing(self):
        for flag in ("--help", "-h"):
            result, called = self.run_sh(flag)
            self.assertEqual(result.returncode, 0)
            self.assertEqual(called, "")
            self.assertIn("--test ", result.stdout)
            self.assertIn("--help, -h", result.stdout)
            self.assertFalse(result.stdout.startswith("#"))

    def test_an_unknown_option_is_refused_before_any_build(self):
        result, called = self.run_sh("--no-such-flag")
        self.assertEqual(result.returncode, 2)
        self.assertEqual(called, "")
        self.assertIn("unknown option '--no-such-flag'", result.stderr)


if __name__ == "__main__":
    unittest.main()

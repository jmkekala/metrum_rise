#!/usr/bin/env python3
"""Snapshot-backed economy and agent contracts; no Criterion sampling in routine runs."""

import argparse
import functools
import hashlib
import json
import mmap
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[1]
PHASES = ("census", "planning", "execution", "logistics", "settlement", "routing")
# This map narrows isolated diagnostics only. Any economy selection also runs the complete
# next day: downstream workload changes cannot be inferred safely from changed paths alone.
PATH_PHASES = (
    ("rust/economy/src/simulation/economy/hiring", {"census", "planning", "execution", "settlement"}),
    ("rust/economy/src/simulation/economy/demand/", {"census", "planning", "execution", "settlement"}),
    ("rust/economy/src/simulation/economy/logistics/", {"census", "planning", "execution", "logistics", "settlement", "routing"}),
    ("rust/economy/src/simulation/economy/households/employment", {"census", "planning", "execution", "settlement", "routing"}),
    ("rust/sim/src/simulation/zoning/", {"planning", "execution"}),
)
BOUNDED = ("census_buildings", "owner_slots_prepared",
           "buyer_sites_built", "staffing_trials",
           "supplier_searches", "supplier_routes", "job_search_keys")


def _counted(name):
    return lambda row: row["counts"][name]


def phase_calls(row, phase):
    return row.get("phases", {}).get(phase, {}).get("calls", 0)


# Counts whose day total is the number of driving events times the work per event; how many
# events a day holds is the economy's outcome (`PERF-32`, `PERF-34`). Each maps to its driver's
# name, the driver's day count, and whether that count is set by the day's schedule (bounded
# per day whatever the city's size) rather than growing with the city.
DRIVERS = {
    "job_search_keys": ("search batch", lambda row: phase_calls(row, "workplace_queries"), True),
    "buyer_sites_built": ("buyer-site rebuild", _counted("buyer_site_rebuilds"), True),
    "staffing_trials": ("staffing operation", _counted("staffing_operations"), False),
    "supplier_searches": ("staffing trial", _counted("staffing_trials"), False),
    "supplier_routes": ("supplier search", _counted("supplier_searches"), False),
}
# Work per event of a driver that grows with the city is expected flat: this is its margin.
PER_EVENT_MARGIN = 1.2
# Counts that are not deterministic, with the band around a limit in which a verdict may flip
# between identical runs (`PERF-41`). The CCH searches depend on which legs a worker finds
# already priced: the parking answers pass hands candidates to its workers off one counter, and
# workers share one leg cache, so two can price one leg at once. Answers never depend on it.
# Identical runs differed by up to 0.05 % of a tier's count (37 of 74.4k and 48 of 214.5k point
# searches, 2026-12-03; every other count was equal). The band allows twice that on each tier's
# count. A verdict inside it is noted and kept exact, never relaxed.
SPREAD = {"cch_searches": 0.001}
TEST_PREFIX = "nodes::sim::core::populated_city::contract::"
# The name each crate's library test executable is kept under.
TEST_EXECUTABLES = {"metrum_rise": "lib-test", "metrum_rise_economy": "economy-test",
                    "metrum_rise_sim": "sim-test"}
AGENT_TEST = "simulation::economy::agents::tick::contract::benchmark_agent_tick_contract"


def selected_phases(paths):
    """Unknown and shared paths fail closed to all checks."""
    selected = set()
    for path in paths:
        if path.startswith("docs/") or path in ("README.md", "CLAUDE.md", "AGENTS.md"):
            continue
        if path.startswith(("rust/economy/src/simulation/economy/customers",
                            "rust/economy/src/simulation/economy/logistics/recurring_supply")):
            return list(PHASES)
        for prefix, phases in PATH_PHASES:
            if path.startswith(prefix):
                selected.update(phases)
                break
        else:
            return list(PHASES)
    return [phase for phase in PHASES if phase in selected]


def changed_paths(base):
    tracked = subprocess.check_output(["git", "diff", "--name-only", "-z", base, "--"], cwd=ROOT)
    untracked = subprocess.check_output(["git", "ls-files", "--others", "--exclude-standard", "-z"], cwd=ROOT)
    return [path.decode() for path in (tracked + untracked).split(b"\0") if path]


def check_limits(rows, require_churn=False, workload=None):
    """Return timing and work failures, optionally requiring hourly churn coverage."""
    if workload is None and rows:
        workload = rows[0].get("workload")

    def labeled(messages):
        if not workload:
            return messages
        return [f"{workload}: {message}" for message in messages]

    failures = []
    by_tier = {row["residents"]: row for row in rows}
    if set(by_tier) != {10000, 30000} or len(rows) != 2:
        return labeled(["expected exactly one day result for each of 10000 and 30000 residents"])
    small, large = by_tier[10000], by_tier[30000]
    for row, hour, day in ((small, 40, 10), (large, 120, 30)):
        if require_churn:
            churn = row.get("building_churn", [])
            if len(churn) != 24:
                failures.append(f'{row["residents"]} missing 24-hour building churn coverage')
            else:
                inactive = [index for index, (placed, removed) in enumerate(churn)
                            if placed + removed == 0]
                if inactive:
                    failures.append(f'{row["residents"]} no building placement/removal in hour intervals {inactive}')
        for key, limit in (("hourly_ms", hour), ("daily_ms", day)):
            if not 0 <= row[key] <= limit:
                failures.append(f'{row["residents"]} {key}: {row[key]:.3f} > {limit}')
    if small["households"] <= 0 or large["households"] < small["households"]:
        return labeled(failures + ["invalid final household scaling denominator"])
    ratio = 1.2 * large["households"] / small["households"]
    skipped = uncompared(rows)
    for name in (*BOUNDED, "cch_searches"):
        def count(row):
            return cch_searches(row) if name == "cch_searches" else row["counts"][name]
        low, high = count(small), count(large)
        if name in skipped:
            continue
        if name in DRIVERS:
            label, _, scheduled = DRIVERS[name]
            per_low, per_high = (per_event(row, name) for row in (small, large))
            if scheduled:
                # The schedule bounds the events, so work per event may grow with the city
                # (`PERF-32`): keys per batch, rows per rebuild, at the household margin.
                if per_high > ratio * per_low:
                    failures.append(f"{name} per {label}: {per_low:.2f} -> {per_high:.2f}, "
                                    f"limit {ratio:.4f}x")
            elif high > ratio * low and per_high > PER_EVENT_MARGIN * per_low:
                # A total over the limit is new scaling only if each event costs more too;
                # more events alone are the city's history (`PERF-34`).
                failures.append(f"{name}: {low} -> {high}, limit {ratio:.4f}x; per {label} "
                                f"{per_low:.2f} -> {per_high:.2f}, limit {PER_EVENT_MARGIN}x")
            continue
        if high > ratio * low:
            failures.append(f"{name}: {low} -> {high}, limit {ratio:.4f}x")
    return labeled(failures)


def cch_searches(row):
    return row["counts"]["cch_point_searches"] + row["counts"]["cch_bucket_sources"]


def spread_notes(rows, workload=None):
    """Scaling verdicts of a count in SPREAD that lie inside its run-to-run spread of the limit:
    the verdict stands, and a rerun may flip it."""
    by_tier = {row["residents"]: row for row in rows}
    if set(by_tier) != {10000, 30000} or by_tier[10000]["households"] <= 0:
        return []
    small, large = by_tier[10000], by_tier[30000]
    ratio = 1.2 * large["households"] / small["households"]
    notes = []
    for name, spread in SPREAD.items():
        low, high = cch_searches(small), cch_searches(large)
        limit = ratio * low
        if abs(high - limit) <= spread * (high + limit):
            notes.append(f"{workload + ': ' if workload else ''}{name}: {low} -> {high} "
                         f"{'over' if high > limit else 'within'} the limit {limit:.0f} by "
                         f"{abs(high - limit) / limit:.3%}, inside the count's run-to-run spread "
                         f"({spread:.1%}): a rerun may flip the verdict")
    return notes


def per_event(row, name):
    """Work per driving event; a city with work and no event reads as new work."""
    events = DRIVERS[name][1](row)
    work = row["counts"][name]
    return work / events if events else float(work)


def uncompared(rows):
    """Per-event counts this workload cannot compare: its 10k city had no driving event, so
    there is no work per event to grow from. `check_coverage` requires another workload."""
    small = next((row for row in rows if row.get("residents") == 10000), None)
    if small is None:
        return []
    return [name for name, (_, driver, _) in DRIVERS.items() if not driver(small)]


def check_coverage(baseline_rows, fiscal_rows):
    """Fail a per-event count that neither workload's 10k city could compare."""
    both = set(uncompared(baseline_rows)) & set(uncompared(fiscal_rows))
    return [f"{name}: no {DRIVERS[name][0]} in either 10k city, not compared"
            for name in DRIVERS if name in both]


def check_fiscal_coverage(rows):
    """Require the dedicated fiscal workload to retain its day-16 hourly activity."""
    def fiscal_labels(messages):
        return [f"fiscal_stress: {message}" for message in messages]

    failures = []
    by_tier = {row.get("residents"): row for row in rows}
    if set(by_tier) != {10000, 30000} or len(rows) != 2:
        return fiscal_labels(["expected exactly one fiscal workload result for each of 10000 and 30000 residents"])
    for residents, row in sorted(by_tier.items()):
        if row.get("workload") != "fiscal_stress":
            failures.append(f"{residents} fiscal result has wrong workload")
        if row.get("day") != 16:
            failures.append(f"{residents} fiscal result is not the day-16 fixture")
        churn = row.get("building_churn", [])
        if len(churn) != 24:
            failures.append(f"{residents} fiscal workload missing 24-hour churn coverage")
            continue
        inactive = [index for index, (placed, removed) in enumerate(churn)
                    if placed + removed == 0]
        if inactive:
            failures.append(f"{residents} fiscal workload has inactive hour intervals {inactive}")
    return fiscal_labels(failures)


def generator_notes(records, binary_sha):
    """Prepared cities another build generated (`PERF-41`): equal keys, but a city a build made
    that changed the simulation without recording `SIM-02` is not this build's city."""
    return [f"NOTE: {record.get('residents')} snapshot generated by another build "
            f"{record['generator'][:12]}, not this binary"
            for record in records if record.get("generator") not in (None, binary_sha)]


# rustc names a codegen unit `<crate>.<hash>-cgu.<n>`; the names stay in the debug information that
# every profile of this crate keeps.
CODEGEN_UNIT = re.compile(rb"metrum_rise[.\w-]*-cgu\.(\d+)")


def codegen_units(binary):
    """The numbers of the crate's codegen units a built file names."""
    with open(binary, "rb") as file:
        if not os.fstat(file.fileno()).st_size:
            return set()
        with mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as data:
            return {int(match.group(1)) for match in CODEGEN_UNIT.finditer(data)}


def test_executables(binary):
    """`binary`, the bridge's library test executable, and those of the crates below it that are
    kept beside it. An older build has fewer: each crate's tests stood in the crate it was cut from."""
    beside = (Path(binary).with_name(name) for name in TEST_EXECUTABLES.values() if name != "lib-test")
    return [Path(binary)] + [file for file in beside if file.is_file()]


@functools.lru_cache
def listed_tests(file):
    """The full names of the tests in one test executable."""
    listing = subprocess.check_output([str(file), "--list"], text=True)
    return frozenset(line.rsplit(": ", 1)[0] for line in listing.splitlines() if line.endswith(": test"))


def executable_of(binary, test):
    """The one of `binary`'s test executables that holds the test of this full name."""
    bridge, *below = test_executables(binary)
    if test.startswith("nodes::") or not below:
        return bridge
    # The crates below share their module names, so all but the last are asked.
    return next((file for file in below[:-1] if test in listed_tests(file)), below[-1])


def require_release(*binaries):
    """Refuses to time a file the release profile did not build (`TOOLS-75`): release code is one
    codegen unit (`CODE-39`), the `quick` and debug profiles are many, and their times compare with
    nothing. Read from the file itself, so a copied or renamed one is refused as well."""
    files = [file for binary in binaries for file in test_executables(binary)]
    for binary in dict.fromkeys(map(str, files)):
        units = codegen_units(binary)
        if units != {0}:
            found = f"it has {len(units)} codegen units" if units else "it names no codegen unit of the crate"
            raise SystemExit(f"refused: {binary} is not a release build ({found}, a release build one): "
                             "only the release profile is timed (cargo build --release; tools/game.py build "
                             "--profile release)")


def build_binary(output):
    """Builds the release library test executables into `output`/bin and returns the bridge's."""
    started = time.monotonic()
    command = ["cargo", "test", "--release", "--lib", "--no-run", "--message-format=json"]
    process = subprocess.Popen(command, cwd=ROOT / "rust", stdout=subprocess.PIPE, text=True)
    built = {}
    with (output / "build.jsonl").open("w") as log:
        for line in process.stdout:
            log.write(line)
            try:
                item = json.loads(line)
            except json.JSONDecodeError:
                continue
            if item.get("reason") == "compiler-message":
                print(item["message"].get("rendered", ""), file=sys.stderr, end="")
            if item.get("reason") == "compiler-artifact" and item.get("executable") and item["profile"]["test"]:
                built[item["target"]["name"]] = item["executable"]
    if process.wait() or set(built) != set(TEST_EXECUTABLES):
        raise RuntimeError("release contract build failed")
    for crate, name in TEST_EXECUTABLES.items():
        (output / "bin").mkdir(exist_ok=True)
        shutil.copy2(built[crate], output / "bin" / name)
    print(f"Build: {time.monotonic() - started:.1f}s (outside runtime budget)", flush=True)
    return output / "bin/lib-test"


REPORT_TAGS = ("PERF_DAY ", "PERF_PHASE ", "PERF_PREPARE ",
               "PERF_FISCAL_PREPARE ", "PERF_FISCAL_DAY ",
               "PERF_LOCALITY ", "PERF_AGENT ")


def run_test(binary, name, env, output, label, expected_tag, expected_records=1, deadline=None):
    command = [str(executable_of(binary, name)), name, "--exact", "--ignored", "--nocapture", "--test-threads=1"]
    timeout = None if deadline is None else max(0.001, deadline - time.monotonic())
    print(f"Running {label}", flush=True)
    with (output / f"{label}.log").open("w") as log:
        result = subprocess.run(command, cwd=ROOT / "rust", env=env, stdout=log,
                                stderr=subprocess.STDOUT, timeout=timeout)
    text = (output / f"{label}.log").read_text()
    print(text, end="", flush=True)
    if result.returncode:
        raise RuntimeError(f"{label} failed; see {output / (label + '.log')}")
    if "1 passed" not in text:
        raise RuntimeError(f"{label} did not execute exactly one test")
    records = []
    unexpected = []
    for line in text.splitlines():
        # libtest can prepend its test name to stderr's first line.
        for tag in REPORT_TAGS:
            if tag in line:
                if tag != expected_tag:
                    unexpected.append(tag.rstrip())
                    continue
                try:
                    records.append(json.loads(line.split(tag, 1)[1]))
                except json.JSONDecodeError as error:
                    raise RuntimeError(f"{label} emitted invalid {expected_tag.strip()} JSON") from error
    if unexpected:
        raise RuntimeError(f"{label} emitted unexpected reports: {', '.join(unexpected)}")
    if len(records) != expected_records:
        raise RuntimeError(
            f"{label} emitted {len(records)} {expected_tag.strip()} reports; "
            f"expected {expected_records}"
        )
    return records


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--diff", metavar="BASE", help="select isolated phases from all changes against BASE")
    parser.add_argument("--phase", action="append", choices=PHASES, help="isolated diagnosis only; not full acceptance")
    parser.add_argument("--plan", action="store_true", help="print selection without compiling or executing")
    parser.add_argument("--prepare", action="store_true", help="only prepare/verify revision-checked snapshots")
    parser.add_argument("--agents", action="store_true", help="run only the short PERF-06 agent contract")
    parser.add_argument("--binary", type=Path, help="use a prebuilt release library test executable, with the lower crates' beside it as `economy-test` and `sim-test`")
    parser.add_argument("--keep-baseline", action="store_true", help="retain this executable and build identity, without replacing an existing baseline")
    parser.add_argument("--artifacts", type=Path, default=ROOT / "rust/target/perf-contract")
    args = parser.parse_args()
    if args.agents and (args.phase or args.prepare or args.diff):
        parser.error("--agents cannot be combined with --phase, --prepare or --diff")
    phases = args.phase or (selected_phases(changed_paths(args.diff)) if args.diff else list(PHASES))
    print(json.dumps({"phases": [] if args.agents else phases,
                      "agents": args.agents or (bool(phases) and not args.phase and not args.prepare),
                      "full_day": bool(phases) and not (args.phase or args.agents or args.prepare),
                      "runtime_budget_s": 300, "workers": os.environ.get("RAYON_NUM_THREADS", "8")}))
    if args.plan or not phases:
        return 0
    output = args.artifacts.resolve()
    output.mkdir(parents=True, exist_ok=True)
    binary = args.binary.resolve() if args.binary else build_binary(output)
    require_release(binary)
    identity = {"binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
                "lower_binaries_sha256": {file.name: hashlib.sha256(file.read_bytes()).hexdigest()
                                          for file in test_executables(binary)[1:]},
                "git_head": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
                "diff_sha256": hashlib.sha256(subprocess.check_output(["git", "diff", "HEAD"], cwd=ROOT)).hexdigest(),
                "workers": os.environ.get("RAYON_NUM_THREADS", "8"),
                "cpu_affinity": sorted(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else None,
                "command": sys.argv}
    (output / "identity.json").write_text(json.dumps(identity, indent=2) + "\n")
    if args.keep_baseline:
        baseline = output / "baseline"
        baseline.mkdir(exist_ok=False)
        for file in test_executables(binary):
            shutil.copy2(file, baseline / ("contract-tests" if file == binary else file.name))
        shutil.copy2(output / "identity.json", baseline / "identity.json")
    baseline_identity = output / "baseline/identity.json"
    baseline = json.loads(baseline_identity.read_text()) if baseline_identity.exists() else None
    print(json.dumps({"build": identity, "retained_baseline": baseline}), flush=True)
    env = dict(os.environ, RAYON_NUM_THREADS=identity["workers"], METRUM_PERF_CACHE=str(output / "snapshots"))
    records = []
    fiscal_prepare_records = []
    fiscal_records = []
    gate_failures = []
    report_started = time.monotonic()
    timed_started = None

    def write_report(status, failures=None, error=None, not_compared=None, notes=None):
        report = {
            "identity": identity,
            "retained_baseline": baseline,
            "runtime_s": time.monotonic() - (timed_started or report_started),
            "diagnostic_only": bool(args.phase),
            "status": status,
            "records": records,
            "fiscal_prepare_records": fiscal_prepare_records,
            "fiscal_records": fiscal_records,
            "failures": failures or [],
        }
        if not_compared is not None:
            report["not_compared"] = not_compared
        if notes:
            report["spread_notes"] = notes
        if error is not None:
            report["error"] = str(error)
        (output / "report.json").write_text(json.dumps(report, indent=2) + "\n")

    def invoke(*run_args, record_store=None, **run_kwargs):
        try:
            result = run_test(*run_args, **run_kwargs)
        except (RuntimeError, subprocess.TimeoutExpired, OSError, ValueError) as error:
            completed_days = [row for row in records if "hourly_ms" in row]
            completed_fiscal_days = [row for row in fiscal_records if "hourly_ms" in row]
            failures = list(gate_failures)
            if len(completed_days) == 2:
                failures.extend(check_limits(completed_days, require_churn=False, workload="baseline"))
            fiscal_day_run = len(run_args) > 4 and str(run_args[4]).startswith("fiscal-day-")
            if len(completed_fiscal_days) == 2:
                failures.extend(check_limits(completed_fiscal_days, workload="fiscal_stress"))
                failures.extend(check_fiscal_coverage(completed_fiscal_days))
            elif completed_fiscal_days or fiscal_day_run:
                failures.extend(check_fiscal_coverage(completed_fiscal_days))
            write_report("failed", failures=failures, error=error)
            raise
        (records if record_store is None else record_store).extend(result)
        write_report("running")
        return result

    if args.agents:
        started = time.monotonic()
        agent_records = invoke(binary, AGENT_TEST, env, output, "agents", "PERF_AGENT ", 6, started + 300)
        (output / "agents-report.json").write_text(json.dumps({
            "identity": identity, "retained_baseline": baseline,
            "runtime_s": time.monotonic() - started, "records": agent_records,
        }, indent=2) + "\n")
        write_report("passed")
        print(f"PASS: agent contract in {time.monotonic() - started:.1f}s", flush=True)
        return 0
    for residents in (10000, 30000):
        tier_env = dict(env, METRUM_PERF_RESIDENTS=str(residents))
        invoke(binary, TEST_PREFIX + "perf_contract_prepare", tier_env, output,
               f"prepare-{residents}", "PERF_PREPARE ")
        if not args.phase:
            invoke(binary, TEST_PREFIX + "perf_contract_fiscal_prepare", tier_env, output,
                   f"fiscal-prepare-{residents}", "PERF_FISCAL_PREPARE ",
                   record_store=fiscal_prepare_records)
    for note in generator_notes(records + fiscal_prepare_records, identity["binary_sha256"]):
        print(note, flush=True)
    if args.prepare:
        write_report("passed")
        return 0
    started = time.monotonic()
    timed_started = started
    deadline = started + 300
    days = []
    for residents in (10000, 30000):
        tier_env = dict(env, METRUM_PERF_RESIDENTS=str(residents))
        if not args.phase:
            result = invoke(binary, TEST_PREFIX + "perf_contract_day", tier_env, output,
                            f"day-{residents}", "PERF_DAY ", 1, deadline)
            days.extend(result)
            invoke(binary, TEST_PREFIX + "perf_contract_fiscal_day", tier_env, output,
                   f"fiscal-day-{residents}", "PERF_FISCAL_DAY ", 1, deadline,
                   record_store=fiscal_records)
        for phase in phases:
            invoke(binary, TEST_PREFIX + "perf_contract_phase",
                   dict(tier_env, METRUM_PERF_PHASE=phase), output,
                   f"{phase}-{residents}", "PERF_PHASE ", 1, deadline)
    if not args.phase:
        gates = (
            ("nodes::sim::core::tests::perf_contract_queued_locality", "PERF_LOCALITY ", 1),
            ("simulation::economy::households::tests::employment::markets::perf_contract_financing_locality", "PERF_LOCALITY ", 1),
            (AGENT_TEST, "PERF_AGENT ", 6),
        )
        for name, tag, count in gates:
            if time.monotonic() >= deadline:
                gate_failures.append("runtime deadline reached before remaining gates")
                break
            label = "agents" if name == AGENT_TEST else name.split("::")[-1]
            try:
                invoke(binary, name, env, output, label, tag, count, deadline)
            except (RuntimeError, subprocess.TimeoutExpired, OSError, ValueError) as error:
                # Independent gates still provide useful evidence after a locality failure.
                gate_failures.append(str(error))
    failures = gate_failures
    if not args.phase:
        failures.extend(check_limits(days, require_churn=False, workload="baseline"))
        failures.extend(check_limits(fiscal_records, workload="fiscal_stress"))
        failures.extend(check_fiscal_coverage(fiscal_records))
        failures.extend(check_coverage(days, fiscal_records))
    not_compared = None if args.phase else {
        "baseline": uncompared(days), "fiscal_stress": uncompared(fiscal_records)}
    elapsed = time.monotonic() - started
    if elapsed > 300:
        failures.append(f"runtime {elapsed:.1f}s exceeds 300s")
    notes = [] if args.phase else spread_notes(days, "baseline") + spread_notes(fiscal_records, "fiscal_stress")
    write_report("failed" if failures else "passed", failures=failures, not_compared=not_compared,
                 notes=notes)
    for note in notes:
        print("NOTE: " + note, flush=True)
    for workload, names in (not_compared or {}).items():
        for name in names:
            print(f"NOTE: {workload}: {name} not compared, no {DRIVERS[name][0]} in the 10k city",
                  flush=True)
    for failure in failures:
        print("FAIL: " + failure, file=sys.stderr)
    print(f'{"FAIL" if failures else "PASS"}: {elapsed:.1f}s; {output / "report.json"}', flush=True)
    return int(bool(failures))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (RuntimeError, subprocess.TimeoutExpired) as error:
        print(f"FAIL: {error}", file=sys.stderr)
        sys.exit(1)

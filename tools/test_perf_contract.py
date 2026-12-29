"""Contract gate and conservative path-selection regressions."""

import copy
import json
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import perf_contract
from perf_contract import (AGENT_TEST, BOUNDED, PHASES, check_coverage, check_fiscal_coverage,
                           check_limits, executable_of, run_test, selected_phases, uncompared)


class ExecutableTests(unittest.TestCase):
    def test_a_test_runs_in_its_own_crates_executable(self):
        names = ("nodes::a", AGENT_TEST, "simulation::zoning::a")
        with tempfile.TemporaryDirectory() as folder:
            bridge = Path(folder) / "lib-test"
            bridge.write_bytes(b"")
            chosen = [[executable_of(bridge, name).name for name in names]]
            # Builds from before the economy's own crate have no `economy-test`.
            (Path(folder) / "sim-test").write_bytes(b"")
            chosen.append([executable_of(bridge, name).name for name in names])
            economy = Path(folder) / "economy-test"
            economy.write_text(f"#!/bin/sh\necho '{AGENT_TEST}: test'\necho '1 test, 0 benchmarks'\n")
            economy.chmod(0o755)
            chosen.append([executable_of(bridge, name).name for name in names])
        self.assertEqual(chosen, [["lib-test"] * 3, ["lib-test", "sim-test", "sim-test"],
                                  ["lib-test", "economy-test", "sim-test"]])


class ContractTests(unittest.TestCase):
    def rows(self):
        rows = []
        for tier, scale in ((10000, 1), (30000, 3)):
            counts = {name: scale * 10 for name in BOUNDED}
            counts.update(cch_point_searches=scale * 4, cch_bucket_sources=scale * 6,
                          staffing_operations=scale * 10, buyer_site_rebuilds=24)
            rows.append(dict(residents=tier, hourly_ms=scale * 20, daily_ms=scale * 5,
                             households=scale * 5000, counts=counts,
                             phases={"workplace_queries": {"calls": 948}},
                             building_churn=[[1, 0] for _ in range(24)]))
        return rows

    def fiscal_rows(self):
        rows = self.rows()
        for row in rows:
            row.update(workload="fiscal_stress", day=16)
        return rows

    def test_shared_and_unknown_paths_run_every_phase(self):
        for path in ("rust/economy/src/simulation/save/mod.rs", "rust/economy/src/simulation/economy/customers/business.rs",
                     "rust/sim/src/simulation/buildings/allocator.rs", "tools/perf_contract.py",
                     "rust/sim/src/new_shared_system.rs", "rust/sim/src/simulation/economy/demand/use_demand.rs"):
            self.assertEqual(selected_phases([path]), list(PHASES))

    def test_employment_changes_include_route_diagnostic(self):
        self.assertIn("routing", selected_phases([
            "rust/economy/src/simulation/economy/households/employment.rs"
        ]))

    def test_documentation_only_skips_runtime_checks(self):
        self.assertEqual(selected_phases(["docs/economy.md", "CLAUDE.md"]), [])

    def test_scoped_selection_unions_paths(self):
        self.assertEqual(selected_phases(["rust/sim/src/simulation/zoning/cells.rs"]),
                         ["planning", "execution"])
        self.assertIn("logistics", selected_phases(["rust/sim/src/simulation/zoning/cells.rs",
                                                   "rust/economy/src/simulation/economy/logistics/tick.rs"]))

    def test_time_budget_is_fixed_not_small_city_timing_ratio(self):
        rows = self.rows()
        rows[0]["hourly_ms"] = 1
        self.assertEqual(check_limits(rows), [])
        rows[1]["daily_ms"] = 30.001
        self.assertTrue(check_limits(rows))

    def test_every_bounded_count_and_combined_cch_is_enforced(self):
        original = self.rows()
        for counter in (*BOUNDED, "cch_bucket_sources", "cch_point_searches"):
            rows = copy.deepcopy(original)
            rows[1]["counts"][counter] = 1000
            self.assertTrue(check_limits(rows), counter)

    def test_zero_small_count_does_not_hide_new_work(self):
        rows = self.rows()
        rows[0]["counts"]["buyer_sites_built"] = 0
        self.assertTrue(check_limits(rows))
        rows[1]["counts"]["buyer_sites_built"] = 0
        self.assertEqual(check_limits(rows), [])

    def test_job_search_keys_are_bounded_per_search_batch(self):
        # PERF-32: the fiscal 10k city met an open job in one hour of the day, the 30k city in two.
        rows = self.fiscal_rows()
        for row, keys, batches in ((rows[0], 7718, 948), (rows[1], 41314, 1892)):
            row["counts"]["job_search_keys"] = keys
            row["phases"] = {"workplace_queries": {"calls": batches}}
        self.assertEqual(check_limits(rows), [])
        rows[1]["phases"]["workplace_queries"]["calls"] = 948
        self.assertIn("job_search_keys per search batch", " ".join(check_limits(rows)))

    def test_no_event_at_10k_needs_the_other_workload(self):
        # PERF-34: the baseline 10k city had no buyer-site rebuild and no search batch, the
        # 30k city two rebuilds (4 rows) and 26 batches; the fiscal cities compare both.
        baseline, fiscal = self.rows(), self.fiscal_rows()
        for row, rebuilds, built, batches in ((baseline[0], 0, 0, 0), (baseline[1], 2, 4, 26)):
            row["counts"].update(buyer_site_rebuilds=rebuilds, buyer_sites_built=built,
                                 job_search_keys=batches)
            row["phases"] = {"workplace_queries": {"calls": batches}} if batches else {}
        self.assertEqual(check_limits(baseline), [])
        self.assertEqual(uncompared(baseline), ["job_search_keys", "buyer_sites_built"])
        self.assertEqual(check_coverage(baseline, fiscal), [])
        fiscal[0]["counts"]["buyer_site_rebuilds"] = 0
        self.assertEqual(check_coverage(baseline, fiscal),
                         ["buyer_sites_built: no buyer-site rebuild in either 10k city, not compared"])

    def test_rows_per_rebuild_use_the_household_margin(self):
        rows = self.fiscal_rows()
        for row, built in ((rows[0], 760), (rows[1], 2140)):
            row["counts"]["buyer_sites_built"] = built
        self.assertEqual(check_limits(rows), [])
        rows[1]["counts"]["buyer_site_rebuilds"] = 6
        self.assertIn("buyer_sites_built per buyer-site rebuild", " ".join(check_limits(rows)))

    def test_more_events_alone_pass_but_costlier_events_fail(self):
        # PERF-34, the 2026-11-22 control: staffing operations grew 3.53x for 2.73x the
        # households. Trials per operation flat passes; 1.06 -> 1.29 fails.
        rows = self.rows()
        for row, households, operations, trials in ((rows[0], 5706, 38820, 41070),
                                                    (rows[1], 15589, 137026, 144970)):
            row["households"] = households
            row["counts"].update(staffing_operations=operations, staffing_trials=trials,
                                 supplier_searches=0, supplier_routes=0)
        self.assertEqual(check_limits(rows), [])
        rows[1]["counts"]["staffing_trials"] = 176857
        self.assertIn("per staffing operation 1.06 -> 1.29", " ".join(check_limits(rows)))

    def test_a_verdict_inside_the_cch_spread_is_noted_and_kept(self):
        # PERF-41: the CCH counts wobble between identical runs; a verdict near the limit is
        # noted, never relaxed.
        small, large = self.rows()
        small["counts"].update(cch_point_searches=40000, cch_bucket_sources=10000)
        limit = 1.2 * large["households"] / small["households"] * (
            small["counts"]["cch_point_searches"] + small["counts"]["cch_bucket_sources"])
        for offset, fails in ((limit * 0.0005, True), (-limit * 0.0005, False), (limit * 0.01, True),
                              (-limit * 0.01, False)):
            row = copy.deepcopy(large)
            row["counts"]["cch_point_searches"] = int(limit + offset) - row["counts"]["cch_bucket_sources"]
            failed = any(failure.startswith("cch_searches") for failure in check_limits([small, row]))
            self.assertEqual(failed, fails, offset)
            notes = perf_contract.spread_notes([small, row])
            self.assertEqual(len(notes), int(abs(offset) < limit * 0.001), offset)

    def test_a_city_of_another_build_is_noted(self):
        records = [{"residents": 10000, "generator": "a" * 64}, {"residents": 30000, "generator": "b" * 64},
                   {"residents": 30000}]
        notes = perf_contract.generator_notes(records, "a" * 64)
        self.assertEqual(notes, ["NOTE: 30000 snapshot generated by another build bbbbbbbbbbbb, not this binary"])

    def test_missing_tier_is_failure(self):
        self.assertTrue(check_limits(self.rows()[:1]))

    def test_hourly_churn_requires_coverage_not_daily_total(self):
        rows = self.rows()
        rows[0]["building_churn"][8] = [0, 0]
        rows[0]["building_churn"][9] = [50, 0]
        self.assertIn("hour intervals [8]", check_limits(rows, require_churn=True)[0])
        rows[0]["building_churn"][8] = [0, 1]
        self.assertEqual(check_limits(rows, require_churn=True), [])
        del rows[0]["building_churn"]
        self.assertIn("missing 24-hour", check_limits(rows, require_churn=True)[0])

    def test_baseline_churn_is_reported_without_being_a_gate(self):
        rows = self.rows()
        rows[0]["building_churn"] = [[0, 0] for _ in range(24)]
        self.assertEqual(check_limits(rows), [])
        self.assertTrue(check_limits(rows, require_churn=True))

    def test_fiscal_coverage_requires_two_day16_stress_rows(self):
        rows = self.fiscal_rows()
        self.assertEqual(check_fiscal_coverage(rows), [])
        rows[0]["building_churn"][4] = [0, 0]
        self.assertIn("inactive hour intervals [4]", check_fiscal_coverage(rows)[0])
        rows[0]["building_churn"][4] = [0, 1]
        rows[1]["workload"] = "baseline"
        self.assertIn("wrong workload", " ".join(check_fiscal_coverage(rows)))
        rows[1]["workload"] = "fiscal_stress"
        rows[1]["day"] = 15
        self.assertIn("not the day-16", " ".join(check_fiscal_coverage(rows)))

    def test_fiscal_workload_uses_time_and_work_limits(self):
        rows = self.fiscal_rows()
        rows[0]["hourly_ms"] = 40.001
        self.assertIn("10000 hourly_ms", " ".join(check_limits(rows, require_churn=True)))
        rows = self.fiscal_rows()
        rows[1]["counts"]["staffing_trials"] = 1000
        self.assertIn("staffing_trials", " ".join(check_limits(rows, require_churn=True)))

    def test_fiscal_coverage_reports_missing_tier(self):
        self.assertIn("exactly one fiscal workload", check_fiscal_coverage(self.fiscal_rows()[:1])[0])

    def test_baseline_failures_are_not_masked_by_fiscal_rows(self):
        baseline = self.rows()
        baseline[0]["daily_ms"] = 11
        self.assertTrue(check_limits(baseline))
        self.assertEqual(check_limits(self.fiscal_rows()), [])

    def test_runner_requires_expected_report_cardinality(self):
        def fake_run(_command, **kwargs):
            kwargs["stdout"].write("test fake ... ok\n1 passed\n")
            return subprocess.CompletedProcess([], 0)

        with tempfile.TemporaryDirectory() as directory, patch("perf_contract.subprocess.run", fake_run):
            with self.assertRaisesRegex(RuntimeError, "emitted 0 PERF_PHASE reports"):
                run_test(
                    Path("/tmp/fake-tests"), "fake", {}, Path(directory),
                    "phase", "PERF_PHASE ", 1,
                )

    def test_runner_accepts_six_agent_reports(self):
        reports = "".join(
            f"PERF_AGENT {{\"agents\": {count}, \"mode\": \"network\"}}\n"
            for count in (10000, 30000, 10000, 30000, 10000, 30000)
        )

        def fake_run(_command, **kwargs):
            kwargs["stdout"].write(reports + "1 passed\n")
            return subprocess.CompletedProcess([], 0)

        with tempfile.TemporaryDirectory() as directory, patch("perf_contract.subprocess.run", fake_run):
            result = run_test(
                Path("/tmp/fake-tests"), "fake", {}, Path(directory),
                "agents", "PERF_AGENT ", 6,
            )
        self.assertEqual(len(result), 6)

    def run_main_with_mocked_binary(self, arguments, run_test_side_effect):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            binary = root / "contract-tests"
            binary.write_bytes(b"test binary metrum_rise.0f-cgu.0")
            artifacts = root / "artifacts"
            with patch.object(perf_contract, "run_test", side_effect=run_test_side_effect), \
                    patch.object(perf_contract.subprocess, "check_output",
                                 side_effect=["HEAD\\n", b""]), \
                    patch.object(perf_contract.sys, "argv",
                                 ["perf_contract.py", *arguments, "--binary", str(binary),
                                  "--artifacts", str(artifacts)]):
                try:
                    result = perf_contract.main()
                except Exception as error:
                    error.report = json.loads((artifacts / "report.json").read_text())
                    raise
            return result, json.loads((artifacts / "report.json").read_text())

    def test_prepare_and_agents_reports_finish_passed(self):
        def one_record(*_args):
            return [{"phase": "prepare"}]

        result, report = self.run_main_with_mocked_binary(["--prepare"], one_record)
        self.assertEqual(result, 0)
        self.assertEqual(report["status"], "passed")
        self.assertEqual(len(report["records"]), 2)

        def six_records(*_args):
            return [{"agents": count} for count in (10000, 30000, 10000, 30000, 10000, 30000)]

        result, report = self.run_main_with_mocked_binary(["--agents"], six_records)
        self.assertEqual(result, 0)
        self.assertEqual(report["status"], "passed")
        self.assertEqual(len(report["records"]), 6)

    def test_failure_report_retains_completed_records(self):
        def fail_after_first(*args):
            if args[4] == "prepare-10000":
                return [{"residents": 10000}]
            raise RuntimeError("synthetic timeout")

        with self.assertRaisesRegex(RuntimeError, "synthetic timeout") as raised:
            self.run_main_with_mocked_binary([], fail_after_first)
        report = raised.exception.report
        self.assertEqual(report["status"], "failed")
        self.assertEqual(report["records"], [{"residents": 10000}])
        self.assertIn("synthetic timeout", report["error"])

    def test_locality_failure_retains_completed_day_limit_failures(self):
        rows = self.rows()
        rows[1]["daily_ms"] = 31.0
        rows[1]["counts"]["staffing_trials"] = 1000
        fiscal_rows = self.fiscal_rows()
        fiscal_rows[1]["counts"]["staffing_trials"] = 1000
        called = []

        def fail_after_days(*args):
            label = args[4]
            called.append(label)
            if label.startswith("prepare-"):
                return [{"phase": "prepare"}]
            if label.startswith("fiscal-prepare-"):
                return [{"phase": "fiscal_prepare"}]
            if label == "day-10000":
                return [rows[0]]
            if label == "day-30000":
                return [rows[1]]
            if label == "fiscal-day-10000":
                return [fiscal_rows[0]]
            if label == "fiscal-day-30000":
                return [fiscal_rows[1]]
            if label == "perf_contract_queued_locality":
                raise RuntimeError("locality failed")
            if label == "agents":
                return [{"agents": count} for count in (10000, 30000, 10000, 30000, 10000, 30000)]
            if label.endswith(("-10000", "-30000")):
                return [{"phase": label}]
            return []

        result, report = self.run_main_with_mocked_binary([], fail_after_days)
        self.assertEqual(result, 1)
        self.assertEqual(report["status"], "failed")
        self.assertEqual(
            report["failures"],
            ["locality failed", *check_limits(rows, workload="baseline"),
             *check_limits(fiscal_rows, workload="fiscal_stress")],
        )
        self.assertEqual([row for row in report["records"] if "hourly_ms" in row], rows)
        self.assertEqual(report["fiscal_records"], fiscal_rows)
        self.assertEqual(called[-2:], ["perf_contract_financing_locality", "agents"])


if __name__ == "__main__":
    unittest.main()

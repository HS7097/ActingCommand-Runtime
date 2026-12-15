#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
"""Logic tests of ci/gate_check.py, run by the `gate` job of .github/workflows/ci.yml.

    python3 ci/test_gate_check.py -v
"""

import argparse
import contextlib
import io
import json
import tempfile
import tomllib
import unittest
from pathlib import Path

import gate_check

ESC = "\x1b"
TABLE = {
    "compile_fail-0123456789abcdef.exe": ("sample", "compile_fail"),
    "sample-0123456789abcdef.exe": ("sample", "lib"),
}
SUMMARY_ONE = (
    "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s"
)


COMPILE_FAIL_SESSION = [
    "     Running tests\\compile_fail.rs (target\\debug\\deps\\compile_fail-0123456789abcdef.exe)",
    "",
    "running 1 test",
    "test sealed_type_cannot_be_constructed_outside_crate ... ok",
    "",
    SUMMARY_ONE,
    "",
]
SAMPLE_HEADER = "     Running unittests src\\lib.rs (target\\debug\\deps\\sample-0123456789abcdef.exe)"


def read(lines):
    """parse_log of a log of these lines: its binaries, its failures and where it stops."""
    with tempfile.TemporaryDirectory() as folder:
        log = Path(folder) / "job.log"
        log.write_text("\n".join(lines) + "\n", encoding="utf-8")
        return gate_check.parse_log(log, TABLE)


def parse(lines):
    """The binaries and failures of a log that does not stop in the middle."""
    binaries, failures, stop = read(lines)
    assert stop is None, stop
    return binaries, failures


def at(stamp, *lines):
    """The lines as the Test step tees them, each with the time stamp `stamp` (HH:mm:ss.fff)."""
    return [f"{stamp} {line}" for line in lines]


class AttributeTests(unittest.TestCase):
    def test_trybuild_line_after_a_session_summary_parses_and_is_not_attributed(self):
        # #382 CI, run 38122467672 (exec-core): trybuild's stderr line reached the merged log
        # after its compile_fail binary's `test result:`.
        binaries, failures = parse([
            "     Running tests\\compile_fail.rs (target\\debug\\deps\\compile_fail-0123456789abcdef.exe)",
            "",
            "running 1 test",
            "test sealed_type_cannot_be_constructed_outside_crate ... ok",
            "",
            SUMMARY_ONE,
            "",
            f"test {ESC}[0m{ESC}[1mtests/ui/sealed_construct.rs{ESC}[0m ... {ESC}[0m{ESC}[32mok",
            f"{ESC}[0m",
            "",
            "     Running unittests src\\lib.rs (target\\debug\\deps\\sample-0123456789abcdef.exe)",
            "",
            "running 1 test",
            "test tests::second_binary_test ... ok",
            "",
            SUMMARY_ONE,
        ])
        self.assertEqual(failures, [])
        self.assertEqual(
            [(binary.package, binary.target, binary.results) for binary in binaries],
            [
                ("sample", "compile_fail", {"sealed_type_cannot_be_constructed_outside_crate": "ok"}),
                ("sample", "lib", {"tests::second_binary_test": "ok"}),
            ],
        )

    def test_libtest_line_outside_any_session_still_fails(self):
        _, failures = parse([
            "     Running unittests src\\lib.rs (target\\debug\\deps\\sample-0123456789abcdef.exe)",
            "",
            "running 1 test",
            "test tests::first ... ok",
            "",
            SUMMARY_ONE,
            "",
            "test tests::stray ... ok",
        ])
        self.assertEqual(len(failures), 1, failures)
        self.assertTrue(failures[0].startswith("line 8: "), failures)
        self.assertIn("outside any session", failures[0])
        self.assertIn("test tests::stray ... ok", failures[0])

    def test_a_log_that_stops_in_a_multi_threaded_session_names_the_tests_still_running(self):
        # #71 FLK-13, run 43070595705 (host-lab): the Test step ran out of time. host-lab runs
        # libtest multi-threaded, which names a running test only in its 60-second notice.
        binaries, failures, stop = read(
            at("17:47:00.100", *COMPILE_FAIL_SESSION, SAMPLE_HEADER, "", "running 3 tests")
            + at(
                "17:48:01.000",
                "test tests::slow_but_finishes has been running for over 60 seconds",
                "test tests::hangs has been running for over 60 seconds",
            )
            + at("17:48:30.000", "test tests::slow_but_finishes ... ok", "test tests::quick ... ok")
        )
        self.assertEqual(failures, [])
        self.assertEqual(
            [(binary.package, binary.target, binary.results) for binary in binaries],
            [
                ("sample", "compile_fail", {"sealed_type_cannot_be_constructed_outside_crate": "ok"}),
                ("sample", "lib", {"tests::slow_but_finishes": "ok", "tests::quick": "ok"}),
            ],
        )
        self.assertEqual(
            stop,
            {
                "line": 14,
                "stamp": "17:48:30.000",
                "in": "sample::lib",
                "running": 3,
                "finished": 2,
                "unfinished": [
                    {
                        "test": "sample::lib::tests::hangs",
                        "line": 12,
                        "stamp": "17:48:01.000",
                        "seen": "running for over 60 seconds",
                    }
                ],
            },
        )

    def test_a_single_threaded_log_that_stops_in_a_test_names_the_test_it_started(self):
        # exec-core, runtime-client and the apps integration tests run --test-threads=1: libtest
        # writes `test <path> ... ` as the test starts and its result word when it ends.
        _, failures, stop = read(
            at("17:47:00.100", SAMPLE_HEADER, "", "running 2 tests", "test tests::first ... ok")
            + at("17:47:00.200", "test tests::stuck ... ")
        )
        self.assertEqual(failures, [])
        self.assertEqual(
            (stop["line"], stop["stamp"], stop["in"], stop["running"], stop["finished"]),
            (5, "17:47:00.200", "sample::lib", 2, 1),
        )
        self.assertEqual(
            stop["unfinished"],
            [{"test": "sample::lib::tests::stuck", "line": 5, "stamp": "17:47:00.200", "seen": "started"}],
        )

    def test_a_log_that_stops_after_a_running_line_names_that_binary(self):
        _, failures, stop = read(at("17:47:00.100", *COMPILE_FAIL_SESSION, SAMPLE_HEADER))
        self.assertEqual(failures, [])
        self.assertEqual(
            stop,
            {
                "line": 8,
                "stamp": "17:47:00.100",
                "in": "sample::lib",
                "running": None,
                "finished": None,
                "unfinished": [],
            },
        )

    def test_a_binary_that_crashed_is_no_time_out_and_still_fails(self):
        # cargo writes `error: test failed, to rerun pass …` after a binary that crashed: cargo
        # finished this log, and a session without its `test result:` stays a parse failure.
        _, failures, stop = read([
            SAMPLE_HEADER,
            "",
            "running 2 tests",
            "test tests::first ... ok",
            "error: test failed, to rerun pass `-p sample --lib`",
            "",
            "Caused by:",
            "  process didn't exit successfully: `target\\debug\\deps\\sample-0123456789abcdef.exe`"
            " (exit code: 0xc00000fd, STATUS_STACK_OVERFLOW)",
        ])
        self.assertIsNone(stop)
        self.assertEqual(len(failures), 1, failures)
        self.assertIn("no `running N tests` or no `test result:` line", failures[0])

    def test_attribute_writes_the_time_out_and_check_is_red_naming_the_unfinished_test(self):
        # #71 FLK-13: the check `rust` is red for a job whose Test step ran out of time, with a
        # message that names the job as timed out and the tests that had started and not finished.
        with tempfile.TemporaryDirectory() as folder:
            results = Path(folder) / "test-results-host-lab"
            results.mkdir()
            build = Path(folder) / "build.jsonl"
            build.write_text(
                json.dumps({
                    "reason": "compiler-artifact",
                    "package_id": "path+file:///C:/repo/crates/sample#0.1.0",
                    "target": {"kind": ["lib"], "name": "sample"},
                    "profile": {"test": True},
                    "executable": "C:\\repo\\target\\debug\\deps\\sample-0123456789abcdef.exe",
                })
                + "\n",
                encoding="utf-8",
            )
            log = results / "host-lab.log"
            log.write_text(
                "\n".join(
                    at("17:47:00.100", SAMPLE_HEADER, "", "running 2 tests")
                    + at("17:48:01.000", "test tests::hangs has been running for over 60 seconds")
                    + at("17:48:02.000", "test tests::quick ... ok")
                )
                + "\n",
                encoding="utf-8",
            )
            args = argparse.Namespace(
                job="host-lab", build=[str(build)], log=str(log), configuration=""
            )
            printed = io.StringIO()
            with contextlib.redirect_stdout(printed):
                gate_check.cmd_attribute(args)
            document = json.loads((results / "host-lab.results.json").read_text(encoding="utf-8"))
            violations = []
            index = gate_check.load_results(Path(folder), {"host-lab": {}}, violations)
        expected = (
            "job host-lab timed out: host-lab.log stops in the middle at line 5 (17:48:02.000), in "
            "sample::lib, where 1 of its 2 tests had finished; started and not finished: "
            "sample::lib::tests::hangs (running for over 60 seconds, line 4 at 17:48:01.000)"
        )
        self.assertIn(f"::error::{expected}", printed.getvalue().splitlines())
        self.assertEqual(document["timed_out"]["in"], "sample::lib")
        self.assertEqual(violations, [expected])
        self.assertEqual(index["host-lab"], {("sample", "lib", "tests::quick", ""): ["ok"]})


def gate_row(*tests):
    return {"key": "A3", "coverage": "Y", "incident": [], "tests": list(tests)}


RETIRED_ONE = """
[[retired]]
fragment = "contract"
test = "sample::lib::tests::retired_guard"
ruling = "a ruling"
reason = "why it goes"
covered_by = "what covers its risk"
"""


class RetirementTests(unittest.TestCase):
    def test_a_name_leaves_the_gate_map_only_when_the_retirement_list_holds_it(self):
        # Alice 10-09: a retirement needs its mapping table (PR #1322, Workflow #420 S5).
        base = {"contract": [gate_row("sample::lib::tests::kept", "sample::lib::tests::retired_guard")]}
        head = {"contract": [gate_row("sample::lib::tests::kept")]}

        problems = []
        listed = gate_check.load_retired(tomllib, RETIRED_ONE, "retired-gates.toml", problems)
        self.assertEqual(problems, [])
        self.assertEqual(gate_check.retirement_violations(base, head, listed, "base"), [])

        problems = []
        unlisted = gate_check.load_retired(tomllib, "", "retired-gates.toml", problems)
        self.assertEqual(problems, [])
        violations = gate_check.retirement_violations(base, head, unlisted, "base")
        self.assertEqual(len(violations), 1, violations)
        self.assertIn("contract.toml: test sample::lib::tests::retired_guard is at base", violations[0])


# Board #499: a job of three shards. Shard 1 passes the first group's filters, shard 2 the
# second's and `--skip` for the first's, shard 3 `--skip` for both.
SHARD_GROUPS = [["tests::gate_0", "tests::gate_3"], ["tests::gate_4"]]
# The binary holds these five tests and one the job skips as flaky.
SHARD_TESTS = {
    1: ["tests::gate_012::first", "tests::gate_311::second"],
    2: ["tests::gate_411::third"],
    3: ["tests::other::fourth", "tests::gate_m::fifth"],
}
SHARD_TOTAL = 6
SHARD_SKIPS = {("sample", "lib", ""): 1}


def shard_document(shard, tests, total=SHARD_TOTAL):
    """The results document of shard `shard` of job `sample`: one binary that ran `tests` and
    whose libtest counted `total` tests in it."""
    return {
        "format": gate_check.RESULTS_FORMAT,
        "job": "sample",
        "log": f"sample-{shard}.log",
        "configuration": "",
        "binaries": [
            {
                "package": "sample",
                "target": "lib",
                "exe": "sample-0123456789abcdef.exe",
                "running": len(tests),
                "summary": {
                    "passed": len(tests),
                    "failed": 0,
                    "ignored": 0,
                    "measured": 0,
                    "filtered": total - len(tests),
                },
                "tests": {name: "ok" for name in tests},
            }
        ],
    }


def shard_check(documents):
    """shard_violations of job `sample` over these results documents."""
    with tempfile.TemporaryDirectory() as folder:
        results = Path(folder) / "test-results-sample"
        results.mkdir()
        for document in documents:
            stem = document["log"].removesuffix(".log")
            (results / f"{stem}.results.json").write_text(json.dumps(document), encoding="utf-8")
        return gate_check.shard_violations(Path(folder), "sample", SHARD_GROUPS, SHARD_SKIPS)


class ShardTests(unittest.TestCase):
    def test_a_path_runs_in_the_first_shard_with_a_filter_it_contains_else_in_the_last(self):
        self.assertEqual(gate_check.shard_of("tests::gate_311::a", SHARD_GROUPS), 1)
        self.assertEqual(gate_check.shard_of("tests::gate_411::a", SHARD_GROUPS), 2)
        # Shard 2 skips shard 1's filters, so a path that holds both runs in shard 1 only.
        self.assertEqual(gate_check.shard_of("tests::gate_411::tests::gate_0x", SHARD_GROUPS), 1)
        self.assertEqual(gate_check.shard_of("tests::a_new_module::a", SHARD_GROUPS), 3)

    def test_the_filters_are_the_numbered_lines_of_a_job_and_a_gap_fails(self):
        text = "\n".join([
            "jobs:",
            "  sharded:",
            "    env:",
            "      CI_PACKAGES: -p sample",
            "      CI_SKIP: ''",
            "      CI_SHARD_F2: tests::gate_4",
            "      CI_SHARD_F1: tests::gate_0 tests::gate_3",
            "  whole:",
            "    env:",
            "      CI_PACKAGES: -p other",
            "      CI_SKIP: ''",
        ])
        modules = gate_check.module_jobs(gate_check.ci_jobs(text))
        self.assertEqual(modules["sharded"]["shards"], SHARD_GROUPS)
        self.assertEqual(modules["whole"]["shards"], [])
        gapped = text.replace("CI_SHARD_F2", "CI_SHARD_F3")
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            gate_check.module_jobs(gate_check.ci_jobs(gapped))

    def test_the_skips_of_a_binary_are_its_mirror_entries_once_per_configuration(self):
        entries = [
            {"name": "sample::lib::tests::flaky", "job": "sample", "features": ["", "extra"]},
            {"name": "sample::it::flaky_too", "job": "sample", "features": [""]},
            {"name": "other::lib::tests::elsewhere", "job": "other", "features": [""]},
        ]
        self.assertEqual(
            gate_check.registered_skips(entries, "sample"),
            {("sample", "lib", ""): 1, ("sample", "lib", "extra"): 1, ("sample", "it", ""): 1},
        )

    def test_shards_that_ran_each_test_once_as_the_job_run_whole_pass(self):
        documents = [shard_document(shard, tests) for shard, tests in SHARD_TESTS.items()]
        self.assertEqual(shard_check(documents), [])

    def test_a_test_in_a_second_shard_is_named(self):
        tests = dict(SHARD_TESTS)
        tests[2] = tests[2] + ["tests::gate_311::second"]
        self.assertEqual(
            shard_check([shard_document(shard, names) for shard, names in tests.items()]),
            [
                "job sample: sample::lib::tests::gate_311::second ran in shard 2, but the "
                "CI_SHARD_F lines give it to shard 1",
                "job sample: sample::lib::tests::gate_311::second ran in shard 1 and in shard 2",
            ],
        )

    def test_a_test_that_ran_in_no_shard_fails_the_count(self):
        tests = dict(SHARD_TESTS)
        tests[3] = ["tests::other::fourth"]
        self.assertEqual(
            shard_check([shard_document(shard, names) for shard, names in tests.items()]),
            [
                "job sample: the shards ran 4 tests of sample::lib [default features], but the job "
                "run whole runs 5 (6 in it, 1 skipped as flaky): a test ran in no shard, or a "
                "CI_SKIP path skips more than its registered test"
            ],
        )

    def test_counts_that_differ_between_shards_are_named(self):
        documents = [shard_document(shard, tests) for shard, tests in SHARD_TESTS.items()]
        documents[1] = shard_document(2, SHARD_TESTS[2], total=7)
        self.assertEqual(
            shard_check(documents),
            [
                "job sample: the shards' libtest counts sample::lib [default features] differently "
                "(shard 1 6, shard 2 7, shard 3 6); a binary holds the same tests in every shard"
            ],
        )

    def test_a_missing_shard_and_a_shard_the_lines_do_not_make_are_named(self):
        documents = [
            shard_document(1, SHARD_TESTS[1]),
            shard_document(3, SHARD_TESTS[3]),
            shard_document(4, []),
        ]
        self.assertEqual(
            shard_check(documents),
            [
                "job sample: sample-4.results.json is shard 4's, but its 2 CI_SHARD_F lines make "
                "3 shards",
                "job sample: no results of shard 2 of its 3",
            ],
        )

    def test_a_shard_that_timed_out_is_still_held_to_its_filters_but_not_counted(self):
        # load_results names the time-out; the shard's log stops before its binary's summary.
        documents = [shard_document(shard, tests) for shard, tests in SHARD_TESTS.items()]
        documents[2] = shard_document(3, ["tests::other::fourth", "tests::gate_411::third"])
        documents[2]["binaries"][0]["summary"] = None
        documents[2]["timed_out"] = {"line": 9, "stamp": None, "in": "sample::lib"}
        self.assertEqual(
            shard_check(documents),
            [
                "job sample: sample::lib::tests::gate_411::third ran in shard 3, but the "
                "CI_SHARD_F lines give it to shard 2",
                "job sample: sample::lib::tests::gate_411::third ran in shard 2 and in shard 3",
            ],
        )


if __name__ == "__main__":
    unittest.main()

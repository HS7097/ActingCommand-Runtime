#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
"""Gate tooling of .github/workflows/ci.yml (test plan v2.2 §2.1, Batch 0b) and of the boot
smoke of .github/workflows/windows-remote-build.yml (REG-0, BOOT-SMOKE).

attribute (every module job, on the Windows runner)
    Attributes every libtest result line of one tee'd test log to (package, target,
    configuration) through the exe table of the job's own test build
    (`cargo test --no-run --message-format=json-render-diagnostics`), checks every test binary's
    count against libtest's `running N tests` and `test result:` lines, and writes
    `<log stem>.results.json` next to the log. Any parse failure exits 1 and writes nothing.
    A log that stops in the middle (the Test step ran out of its `timeout-minutes`, #71 FLK-13)
    is no parse failure: the document then holds `timed_out`, where the log stops and the tests
    that had started and not finished as far as the log tells, and `check` is red on it.

check (the `gate` job, check name `rust`, on ubuntu)
    Holds the gate map contracts/test-gates/<module>.toml against the attributed results of every
    module job: each map name runs exactly once per configuration its job runs it in, and passes.
    A results document with `timed_out` is a violation that names its unfinished tests. A name
    of ci/flaky-tests.toml is reported as "flaky, skipped". On pull requests the head is
    held against its merge base with the base branch (a base that moves while the run is under
    way adds no row the head could lack): a test name or a row `key` the merge base holds and the
    head does not leaves only when ci/retired-gates.toml lists it (Alice 10-09: a retirement
    needs its mapping table), and no row may carry a `key` the merge base's fragment does not
    hold: a row's key is optional history, a new row carries none (Workflow #420 S6). A sharded
    job (its `CI_SHARD_F<k>` lines, board #499) is held against the job run whole, for every
    test it ran: one results document per shard, every test in the shard its filters give it,
    and per test binary the shards together ran all its tests but the job's skips. Exits 1 on
    any violation.

known-unbootable <path> (the `Boot smoke` step of the exact-SHA build, on the Windows runner)
    Validates ci/known-unbootable.toml, the machine-readable copy of Workflow #390 REG-0, and
    prints its rows on stdout as one JSON array. Any violation exits 1, naming the row and rule.

Standard library only; `check` and `known-unbootable` need Python 3.11+ (tomllib).
"""

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

RESULTS_FORMAT = "actingcommand-gate-results/1"
CI_WORKFLOW = Path(".github/workflows/ci.yml")
FLAKY_MIRROR = Path("ci/flaky-tests.toml")
RETIRED_LIST = Path("ci/retired-gates.toml")
# The members of one retirement entry: the fragment it left, the name or the key that left, and
# its record (Alice 10-09: a retirement needs its mapping table).
RETIRED_RECORD = ("covered_by", "reason", "ruling")
RETIRED_KINDS = ("test", "key")
GATE_MAP = Path("contracts/test-gates")
GATE_FRAGMENTS = ("contract", "ledger", "host", "policy", "exec", "apps")
# A sharded module job's filters of shard k, every shard but its last (board #499).
SHARD_FILTER_KEY = re.compile(r"^CI_SHARD_F(?P<shard>[1-9][0-9]*)$")
# How many misplaced tests a sharded job's check names one by one before it counts the rest.
SHARD_NAMES_SHOWN = 20

# cargo colours its status lines (CARGO_TERM_COLOR=always); the job log shows ESC as `^[`.
ANSI = re.compile(r"(?:\x1b|\^\[)\[[0-9;]*[A-Za-z]")
# The Test step prefixes every line with `HH:mm:ss.fff `.
STAMP = re.compile(r"^(?P<stamp>\d{2}:\d{2}:\d{2}\.\d{3}) ")
RUNNING = re.compile(r"^\s*Running (?:unittests )?\S.*\((?P<exe>[^()]+)\)\s*$")
DOCTESTS = re.compile(r"^\s*Doc-tests \S+\s*$")
COUNT = re.compile(r"^running (?P<count>\d+) tests?$")
RESULT = re.compile(r"^test (?P<name>.+?) \.\.\. (?P<result>ok|FAILED|ignored)(?:, .*)?$")
STARTED = re.compile(r"^test (?P<name>\S+(?: - should panic)?) \.\.\. ?(?P<rest>.*)$")
TOKEN = re.compile(r"^(?P<result>ok|FAILED|ignored)(?:, .*)?$")
SUMMARY = re.compile(
    r"^test result: (?:ok|FAILED)\. (?P<passed>\d+) passed; (?P<failed>\d+) failed; "
    r"(?P<ignored>\d+) ignored; (?P<measured>\d+) measured; (?P<filtered>\d+) filtered out;"
)
LIBTEST_PATH = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*(?:::[A-Za-z_][A-Za-z0-9_]*)*$")
# trybuild's per-file line of a compile_fail UI test (`test tests/ui/<name>.rs ... ok|error`).
TRYBUILD = re.compile(r"^test \S+\.rs \.\.\.(?: .*)?$")
# libtest's notice for a test that has run 60 seconds and not finished. Multi-threaded, libtest
# names a test only when it ends, so this is the only line naming one that is still running.
LONG_RUNNING = re.compile(r"^test (?P<name>.+) has been running for over (?P<seconds>\d+) seconds$")
# cargo's line after a test binary that ended without passing: failed tests or a crash.
CARGO_TEST_FAILED = re.compile(r"^error: test failed, to rerun pass ")
SHOULD_PANIC = " - should panic"
LIB_KINDS = {"lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"}


def fail(message):
    print(f"gate_check: {message}", file=sys.stderr)
    sys.exit(1)


# ---------------------------------------------------------------------------------------------
# attribute


def package_name(package_id):
    """The package name of a cargo package id, old (`name ver (source)`) or spec form."""
    if " " in package_id and not package_id.startswith(("path+", "registry+", "git+", "sparse+")):
        return package_id.split(" ", 1)[0]
    url, separator, fragment = package_id.rpartition("#")
    if not separator:
        raise ValueError(f"unreadable package id {package_id!r}")
    if "@" in fragment:
        return fragment.split("@", 1)[0]
    # `…/<name>#<version>`: the name is the last path segment when it equals the package name.
    return url.rstrip("/").rsplit("/", 1)[-1]


def target_label(target):
    kinds = target["kind"]
    if "bin" in kinds:
        return f"bin:{target['name']}"
    if "test" in kinds:
        return target["name"]
    if LIB_KINDS.intersection(kinds):
        return "lib"
    return f"{kinds[0]}:{target['name']}"


def exe_name(path):
    return re.split(r"[\\/]", path)[-1]


def exe_table(paths):
    """Test exe file name → (package, target), from the test builds' compiler-artifact lines."""
    table = {}
    for path in paths:
        with open(path, encoding="utf-8") as stream:
            for number, line in enumerate(stream, 1):
                line = line.strip()
                if not line:
                    continue
                try:
                    message = json.loads(line)
                except json.JSONDecodeError as error:
                    fail(f"{path}:{number} is not a cargo JSON message ({error}): {line[:200]}")
                if message.get("reason") != "compiler-artifact":
                    continue
                if not message.get("profile", {}).get("test") or not message.get("executable"):
                    continue
                try:
                    entry = (package_name(message["package_id"]), target_label(message["target"]))
                except (KeyError, ValueError) as error:
                    fail(f"{path}:{number}: {error}")
                name = exe_name(message["executable"])
                if table.setdefault(name, entry) != entry:
                    fail(f"{path}:{number}: {name} is both {table[name]} and {entry}")
    if not table:
        fail(f"no test executable in {', '.join(map(str, paths))}")
    return table


class Binary:
    def __init__(self, package, target, exe, line):
        self.package, self.target, self.exe, self.line = package, target, exe, line
        self.running = None
        self.summary = None
        self.results = {}
        self.pending = None
        self.pending_at = None  # (line, stamp) of the pending test's `test <path> ... `
        self.long = {}  # libtest path → (line, stamp, seconds) of its first LONG_RUNNING notice
        self.foreign = 0
        self.nested = 0

    def label(self):
        if self.package is None:
            return f"the libtest session at line {self.line}"
        return f"{self.package}::{self.target} ({self.exe}, session at line {self.line})"


def libtest_name(name):
    if name.endswith(SHOULD_PANIC):
        name = name[: -len(SHOULD_PANIC)]
    return name if LIBTEST_PATH.match(name) else None


def parse_log(log, table):
    """Every test binary of one log with its attributed results; a list of failures; and where
    the log stops in the middle (`timed_out` of the results document), None when it does not.

    cargo prints its `Running` and `Doc-tests` headers on stderr and libtest prints each
    binary's session (`running N tests` … `test result:`) on stdout. The Test step merges the two
    streams, so a header can land among the lines of the session before it (run 38082835971).
    Each stream keeps its own order, and cargo runs every test binary before any doc test, so
    the k-th session belongs to the k-th `Running` header; the sessions after them are doc tests
    (one or two per `Doc-tests` header: rustdoc runs standalone and merged doc tests apart).
    trybuild writes its `test tests/ui/<name>.rs ... ok` lines on stderr too, so one can land after
    its binary's `test result:` (run 38122467672); it is no libtest result and is never attributed.
    A Test step that runs out of its `timeout-minutes` leaves a log that stops in the middle
    (#71 FLK-13, run 43070595705): `stop_point` tells it from a log cargo finished.
    """
    headers, sessions, failures, cargo_failed = [], [], [], []
    session = None  # the open session, from its `running N tests` to its `test result:`
    last = (0, None)  # line number and stamp of the log's last line that is not blank
    lines = log.read_text(encoding="utf-8", errors="replace").splitlines()
    for number, raw in enumerate(lines, 1):
        clean = ANSI.sub("", raw)
        stamped = STAMP.match(clean)
        stamp = stamped["stamp"] if stamped else None
        line = (clean[stamped.end():] if stamped else clean).rstrip()
        if clean.strip():
            last = (number, stamp)
        if CARGO_TEST_FAILED.match(line):
            cargo_failed.append(number)
            continue
        running = RUNNING.match(line)
        if running:
            headers.append((exe_name(running["exe"].strip()), number))
            continue
        if DOCTESTS.match(line):
            headers.append((None, number))  # doc tests are no #[test] fn: not attributed
            continue
        count = COUNT.match(line)
        result = RESULT.match(line)
        summary = SUMMARY.match(line)
        started = None if result else STARTED.match(line)
        notice = LONG_RUNNING.match(line)
        if session is None:
            if count:
                session = Binary(None, None, None, number)
                session.running = int(count["count"])
                sessions.append(session)
            elif TRYBUILD.match(line):
                if sessions:
                    sessions[-1].foreign += 1  # the session it followed, as inside a session
            elif result or summary or started:
                failures.append(f"line {number}: a libtest line outside any session: {line}")
            continue
        if session.pending is not None:
            # libtest wrote `test <path> ... ` and its result word follows as its next output:
            # single-threaded it runs the test in between, multi-threaded it writes both at once.
            # A child process sharing stdout can still write lines in between; they are not
            # libtest's own.
            token = TOKEN.match(line)
            if token:
                record(session, session.pending, token["result"], number, failures)
                session.pending = None
            elif count or result or summary or started:
                session.nested += 1
            continue
        if count:
            session.nested += 1  # a child run of the same exe (`*_child` entries)
        elif summary:
            session.summary = {key: int(value) for key, value in summary.groupdict().items()}
            session = None
        elif result:
            name = libtest_name(result["name"])
            if name is None:
                session.foreign += 1  # not a libtest path, e.g. trybuild's `test tests/ui/x.rs ... ok`
            else:
                record(session, name, result["result"], number, failures)
        elif started:
            name = libtest_name(started["name"])
            if name is None:
                session.foreign += 1
            else:
                session.pending = name
                session.pending_at = (number, stamp)
        elif notice:
            name = libtest_name(notice["name"])
            if name is not None:
                session.long.setdefault(name, (number, stamp, int(notice["seconds"])))
    tests = [header for header in headers if header[0] is not None]
    docs = len(headers) - len(tests)
    if any(exe is None for exe, _ in headers[: len(tests)]):
        failures.append("a Doc-tests header comes before a Running header")
        return [], failures, None
    stop = stop_point(headers, len(tests), docs, sessions, session, cargo_failed)
    if stop is None and (
        len(sessions) < len(tests) + docs or (docs == 0 and len(sessions) != len(tests))
    ):
        failures.append(
            f"{len(tests)} Running and {docs} Doc-tests headers but {len(sessions)} libtest sessions"
        )
        return [], failures, None
    binaries = []
    for (exe, header_line), binary in zip(tests, sessions):
        if exe not in table:
            failures.append(f"line {header_line}: {exe} is missing from the test build table")
            continue
        binary.package, binary.target = table[exe]
        binary.exe = exe
        binaries.append(binary)
        if stop != "session" or binary is not session:
            failures.extend(check_binary(binary))  # the session the log stops in has no end
    if stop is not None:
        stop = stopped_at(stop, last, headers, tests, sessions, session, table)
    return binaries, failures, stop


def stop_point(headers, tests, docs, sessions, session, cargo_failed):
    """`session` or `header` when the log stops in the middle, None when cargo finished it.

    cargo runs the test binaries one after another, the doc tests last; it prints a binary's
    `Running` header before it starts it, the next one only after it ended, and `error: test
    failed, to rerun pass …` after one that failed or crashed. So the log stops in the middle
    when it ends
    - inside the session of its last test binary or of a doc test, with no cargo failure line
      after that session began (`session`), or
    - after a header whose session never began, with no cargo failure line after it: the last
      `Running` header with every binary before it matched, or the last `Doc-tests` header with
      a session missing (`header`).
    Anything else is the log of a finished cargo run and the parse checks hold it as before. A
    log that stops between a `test result:` and the next header reads as finished; the gate
    then names the map names that did not run. `tests` is the number of `Running` headers.
    """
    failed = cargo_failed[-1] if cargo_failed else 0
    if session is not None:
        index = len(sessions) - 1
        last_binary = index >= tests - 1 and (index >= tests or docs == 0)
        return "session" if last_binary and failed < session.line else None
    if not headers:
        return None
    exe, line = headers[-1]
    if (sessions and line < sessions[-1].line) or failed > line:
        return None
    if exe is not None:
        return "header" if docs == 0 and len(sessions) == tests - 1 else None
    return "header" if tests <= len(sessions) < tests + docs else None


def stopped_at(kind, last, headers, tests, sessions, session, table):
    """The `timed_out` member of a results document (see `stop_point` for `kind`): the log's last
    line and its stamp, the binary the log stops in, and the tests that had started and not
    finished as far as the log tells. Multi-threaded, libtest names a running test only in its
    60-second notice; single-threaded it writes `test <path> ... ` as the test starts."""
    line, stamp = last
    binary = session if kind == "session" else None
    if kind == "session":
        index = len(sessions) - 1
        exe = tests[index][0] if index < len(tests) else None
    else:
        exe = headers[-1][0]
    prefix = ""
    if exe is not None:
        if exe in table:
            package, target = table[exe]
            where = f"{package}::{target}"
            prefix = f"{where}::"
        else:
            where = f"{exe} (missing from the test build table)"
    elif any(name is None for name, _ in headers):
        where = "the doc tests"
        binary = None  # doc tests are no #[test] fn: not attributed
    else:
        where = "a test binary whose `Running` line the log lacks"
    unfinished = []
    if binary is not None:
        for name, (at, when, seconds) in binary.long.items():
            if name not in binary.results:
                unfinished.append({
                    "test": prefix + name,
                    "line": at,
                    "stamp": when,
                    "seen": f"running for over {seconds} seconds",
                })
        if binary.pending is not None and binary.pending not in binary.long:
            at, when = binary.pending_at
            unfinished.append(
                {"test": prefix + binary.pending, "line": at, "stamp": when, "seen": "started"}
            )
        unfinished.sort(key=lambda entry: entry["line"])
    return {
        "line": line,
        "stamp": stamp,
        "in": where,
        "running": binary.running if binary is not None else None,
        "finished": len(binary.results) if binary is not None else None,
        "unfinished": unfinished,
    }


def stop_message(job, log, stop):
    """One line naming the job as timed out and its unfinished tests, for `attribute` and `check`."""
    at = f"line {stop['line']}" + (f" ({stop['stamp']})" if stop["stamp"] else "")
    progress = ""
    if stop["running"] is not None:
        progress = f", where {stop['finished']} of its {stop['running']} tests had finished"
    named = [
        f"{entry['test']} ({entry['seen']}, line {entry['line']}"
        + (f" at {entry['stamp']})" if entry["stamp"] else ")")
        for entry in stop["unfinished"]
    ]
    if named:
        tests = "started and not finished: " + "; ".join(named)
    else:
        tests = (
            "the log names no test that had started and not finished (libtest names a running "
            "test once it has run 60 seconds, or as it starts when single-threaded)"
        )
    return (
        f"job {job} timed out: {log} stops in the middle at {at}, in {stop['in']}{progress}; "
        f"{tests}"
    )


def record(binary, name, result, number, failures):
    if name in binary.results:
        failures.append(f"line {number}: {name} has a second result in {binary.label()}")
        return
    binary.results[name] = result


def check_binary(binary):
    problems = []
    if binary.pending is not None:
        problems.append(f"{binary.label()}: {binary.pending} started and has no result")
    if binary.running is None or binary.summary is None:
        problems.append(f"{binary.label()}: no `running N tests` or no `test result:` line")
        return problems
    attributed = len(binary.results)
    summary = binary.summary
    total = summary["passed"] + summary["failed"] + summary["ignored"] + summary["measured"]
    if attributed != binary.running or attributed != total:
        problems.append(
            f"{binary.label()}: {attributed} attributed result lines, but libtest says "
            f"running {binary.running} and test result {total} (net of {summary['filtered']} "
            "filtered out)"
        )
    for status, key in (("ok", "passed"), ("FAILED", "failed"), ("ignored", "ignored")):
        seen = sum(1 for value in binary.results.values() if value == status)
        if seen != summary[key]:
            problems.append(
                f"{binary.label()}: {seen} `{status}` lines, but test result says {summary[key]} {key}"
            )
    return problems


def cmd_attribute(args):
    log = Path(args.log)
    if not log.is_file():
        fail(f"{log} does not exist: the Test step ended before it wrote this log")
    table = exe_table([Path(path) for path in args.build])
    binaries, failures, stop = parse_log(log, table)
    if not binaries and stop is None:
        failures.append("the log has no Running line")
    print(f"{log.name} (configuration {args.configuration!r}):")
    for binary in binaries:
        summary = binary.summary or {}
        print(
            f"  {binary.package}::{binary.target}: attributed {len(binary.results)}, running "
            f"{binary.running}, passed {summary.get('passed')} failed {summary.get('failed')} "
            f"ignored {summary.get('ignored')} filtered out {summary.get('filtered')}; "
            f"foreign lines {binary.foreign}, child libtest lines {binary.nested}"
        )
    if stop is not None:
        # A workflow command: the run's summary shows it as an error of this job.
        print(f"::error::{stop_message(args.job, log.name, stop)}")
    if failures:
        for failure in failures:
            print(f"parse failure: {failure}", file=sys.stderr)
        fail(f"{log.name}: {len(failures)} parse failure(s); no results written")
    out = log.with_name(log.stem + ".results.json")
    document = {
        "format": RESULTS_FORMAT,
        "job": args.job,
        "log": log.name,
        "configuration": args.configuration,
        "binaries": [
            {
                "package": binary.package,
                "target": binary.target,
                "exe": binary.exe,
                "running": binary.running,
                "summary": binary.summary,
                "tests": binary.results,
            }
            for binary in binaries
        ],
    }
    if stop is not None:
        document["timed_out"] = stop  # `check` is red on it, naming the unfinished tests
    out.write_text(json.dumps(document, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    print(f"wrote {out.name}")


# ---------------------------------------------------------------------------------------------
# check


def ci_jobs(text):
    """Job id → one-line key → value, read like guard 1 (`gate_ci_jobs_cover_every_member`)."""
    jobs, in_jobs, current = {}, False, None
    for line in text.splitlines():
        content = line.lstrip()
        if not content or content.startswith("#"):
            continue
        indent = len(line) - len(content)
        if indent == 0:
            in_jobs, current = line.rstrip() == "jobs:", None
            continue
        if not in_jobs:
            continue
        if indent == 2:
            current = content.rstrip().removesuffix(":")
            jobs[current] = {}
        elif indent == 6 and current is not None and ":" in content:
            key, value = content.split(":", 1)
            value = value.strip()
            if len(value) >= 2 and value[0] == value[-1] and value[0] in "'\"":
                value = value[1:-1]
            jobs[current][key] = value
    return jobs


def module_jobs(jobs):
    modules = {}
    for job, keys in jobs.items():
        if "CI_PACKAGES" not in keys:
            continue
        tokens = keys["CI_PACKAGES"].split()
        if len(tokens) % 2 or any(flag != "-p" for flag in tokens[0::2]):
            fail(f"job {job}: CI_PACKAGES is not `-p <package> …`")
        features = keys.get("CI_FEATURES", "").split()
        if features and (len(features) != 2 or features[0] != "--features"):
            fail(f"job {job}: CI_FEATURES is not `--features <features>`")
        extra = None
        if "CI_EXTRA_FEATURES" in keys:
            extra = (keys["CI_EXTRA_FEATURES"].strip(), keys.get("CI_EXTRA_FILTER", "").split())
        modules[job] = {
            "packages": tokens[1::2],
            "features": features[1] if features else "",
            "extra": extra,
            "shards": shard_filters(job, keys),
        }
    if not modules:
        fail(f"{CI_WORKFLOW} has no module job (no CI_PACKAGES line)")
    return modules


def shard_filters(job, keys):
    """The libtest filters of a sharded job's shards but the last, `CI_SHARD_F1` … in order
    (board #499); [] for a job that is not sharded. The job runs one more shard than it has
    lines (its Test step refuses a matrix of another length)."""
    numbered = {}
    for key, value in keys.items():
        match = SHARD_FILTER_KEY.match(key)
        if match:
            numbered[int(match["shard"])] = value.split()
    if not numbered:
        return []
    if sorted(numbered) != list(range(1, len(numbered) + 1)):
        fail(
            f"job {job}: its CI_SHARD_F lines are numbered {sorted(numbered)}, not 1 to "
            f"{len(numbered)}"
        )
    for shard in sorted(numbered):
        if not numbered[shard]:
            fail(f"job {job}: CI_SHARD_F{shard} names no filter")
    return [numbered[shard] for shard in sorted(numbered)]


def shard_of(path, groups):
    """The shard (from 1) that runs the test of this libtest path. Shard k below the last passes
    the filters of `groups[k - 1]` and `--skip` for every filter of the groups before it; the
    last passes `--skip` for every filter of every group. libtest matches both by substring, so
    a test runs in the first shard with a filter its path contains, else in the last."""
    for shard, filters in enumerate(groups, 1):
        if any(token in path for token in filters):
            return shard
    return len(groups) + 1


def registered_skips(entries, job):
    """(package, target, configuration) → how many tests of that binary the job skips: its
    entries of the flaky mirror, once per configuration of their `features`. Guard 1
    (`gate_ci_jobs_cover_every_member`) holds each skip path to exactly one test of its job."""
    skips = {}
    for entry in entries:
        name = entry.get("name")
        parts = split_name(name) if isinstance(name, str) else None
        if entry.get("job") != job or parts is None:
            continue
        for configuration in entry.get("features", []):
            key = (parts[0], parts[1], configuration)
            skips[key] = skips.get(key, 0) + 1
    return skips


def shard_violations(results_dir, job, groups, skipped):
    """A sharded job's results against the job run whole (board #499), for every test it ran.

    `groups` are its shards' filters (`shard_filters`), `skipped` its skips per test binary
    (`registered_skips`). Every shard runs the same selection, so cargo runs every test binary in
    every shard, and libtest counts each binary's tests as `running` plus `filtered out` (the
    shard's filters and the job's skips) whatever it selects. The results folder holds one
    document per shard, `<job>-<k>.log` for k = 1 … n; every test a shard ran is one `shard_of`
    gives it, so no test ran in two shards; and, when no shard timed out, every binary ran in
    every shard with the same count of tests, and the shards together ran that many but its
    skips, what the job run whole runs: so the shards ran each of its tests exactly once.
    """
    violations = []
    folder = results_dir / f"test-results-{job}"
    if not folder.is_dir():
        return violations  # load_results names the missing artifact
    count = len(groups) + 1
    log_name = re.compile(rf"^{re.escape(job)}-(?P<shard>[1-9][0-9]*)\.log$")
    shards = {}
    for path in sorted(folder.glob("*.results.json")):
        document = json.loads(path.read_text(encoding="utf-8"))
        if document.get("format") != RESULTS_FORMAT or document.get("job") != job:
            continue  # load_results names it
        match = log_name.match(document.get("log", ""))
        if match is None:
            violations.append(
                f"job {job}: {path.name} is no shard's results; a shard's log is {job}-<k>.log"
            )
            continue
        shard = int(match["shard"])
        if shard > count:
            violations.append(
                f"job {job}: {path.name} is shard {shard}'s, but its {count - 1} CI_SHARD_F lines "
                f"make {count} shards"
            )
            continue
        shards[shard] = document
    missing = [shard for shard in range(1, count + 1) if shard not in shards]
    if missing:
        violations.append(
            f"job {job}: no results of shard {', '.join(map(str, missing))} of its {count}"
        )
    ran = {}  # (package, target, configuration) → {libtest path: shard}
    totals = {}  # (package, target, configuration) → {shard: running + filtered out}
    misplaced = []  # a test in a shard its filters do not give it, or in a second shard
    timed_out = False
    for shard, document in sorted(shards.items()):
        timed_out = timed_out or document.get("timed_out") is not None
        configuration = document["configuration"]
        for binary in document["binaries"]:
            key = (binary["package"], binary["target"], configuration)
            seen = ran.setdefault(key, {})
            summary = binary.get("summary")
            if summary is not None:
                totals.setdefault(key, {})[shard] = len(binary["tests"]) + summary["filtered"]
            for path in binary["tests"]:
                name = f"{key[0]}::{key[1]}::{path}"
                owner = shard_of(path, groups)
                if owner != shard:
                    misplaced.append(
                        f"job {job}: {name} ran in shard {shard}, but the CI_SHARD_F lines give it "
                        f"to shard {owner}"
                    )
                if path in seen:
                    misplaced.append(
                        f"job {job}: {name} ran in shard {seen[path]} and in shard {shard}"
                    )
                else:
                    seen[path] = shard
    # A filter line that does not match the matrix's arguments misplaces whole modules: the first
    # names show it, and the count says how far it goes.
    violations.extend(misplaced[:SHARD_NAMES_SHOWN])
    if len(misplaced) > SHARD_NAMES_SHOWN:
        violations.append(
            f"job {job}: {len(misplaced) - SHARD_NAMES_SHOWN} more findings of these two kinds (a "
            "test in a shard its CI_SHARD_F lines do not give it, a test in a second shard)"
        )
    if missing or timed_out:
        # The counts need every shard's whole log; load_results names a time-out.
        return violations
    for key in sorted(ran.keys() | totals.keys()):
        label = f"{key[0]}::{key[1]} [{key[2] or 'default features'}]"
        counted = totals.get(key, {})
        if sorted(counted) != list(range(1, count + 1)):
            where = ", ".join(map(str, sorted(counted))) or "none"
            violations.append(f"job {job}: {label} ran in shard {where}, not in each of the {count}")
            continue
        if len(set(counted.values())) != 1:
            numbers = ", ".join(f"shard {shard} {total}" for shard, total in sorted(counted.items()))
            violations.append(
                f"job {job}: the shards' libtest counts {label} differently ({numbers}); a binary "
                "holds the same tests in every shard"
            )
            continue
        total = counted[1]
        skips = skipped.get(key, 0)
        if len(ran[key]) != total - skips:
            violations.append(
                f"job {job}: the shards ran {len(ran[key])} tests of {label}, but the job run whole "
                f"runs {total - skips} ({total} in it, {skips} skipped as flaky): a test ran in no "
                "shard, or a CI_SKIP path skips more than its registered test"
            )
    return violations


def expected_configurations(module, target, path):
    """D2: the job's features, plus its extra features for a lib test its filter selects."""
    runs = [module["features"]]
    extra = module["extra"]
    if extra and target == "lib" and any(token in path for token in extra[1]):
        runs.append(extra[0])
    return runs


def split_name(name):
    parts = name.split("::", 2)
    return tuple(parts) if len(parts) == 3 and all(parts) else None


def load_fragment(tomllib, text, label, violations):
    try:
        document = tomllib.loads(text)
    except tomllib.TOMLDecodeError as error:
        violations.append(f"{label} does not parse: {error}")
        return None
    rows = document.get("gate")
    if not isinstance(rows, list) or not all(isinstance(row, dict) for row in rows):
        violations.append(f"{label} holds no `[[gate]]` rows")
        return None
    return rows


def base_rows(tomllib, base, module, violations):
    """The base branch's rows of one fragment (none when it has no such fragment)."""
    path = f"{GATE_MAP.as_posix()}/{module}.toml"
    shown = subprocess.run(
        ["git", "show", f"{base}:{path}"], capture_output=True, text=True, check=False
    )
    if shown.returncode != 0:
        if "does not exist in" in shown.stderr or "exists on disk, but not in" in shown.stderr:
            return []
        fail(f"git show {base}:{path} failed: {shown.stderr.strip()}")
    rows = load_fragment(tomllib, shown.stdout, f"{base}:{path}", violations)
    return [] if rows is None else rows


def row_label(module, row):
    """How a message names a row: its old key, else its first test (#420 S6)."""
    key = row.get("key")
    if isinstance(key, str):
        return f"{module} key {key}"
    tests = row.get("tests")
    first = tests[0] if isinstance(tests, list) and tests else "?"
    return f"{module} row {first}"


def row_names(row):
    names = row.get("tests")
    return [name for name in names if isinstance(name, str)] if isinstance(names, list) else []


def load_retired(tomllib, text, label, violations):
    """The retirement list as {(fragment, kind, name)}, kind `test` or `key`.

    Each `[[retired]]` entry holds `fragment`, exactly one of `test` (a gate map name) and `key`
    (a row's old key), and its record `ruling`, `reason` and `covered_by`, each a non-empty
    string. An entry stays after its pull request merges: the file is the table of what left.
    """
    try:
        document = tomllib.loads(text)
    except tomllib.TOMLDecodeError as error:
        violations.append(f"{label} does not parse: {error}")
        return set()
    for key in sorted(set(document) - {"retired"}):
        violations.append(f"{label}: `{key}`: the file holds only `[[retired]]` entries")
    entries = document.get("retired", [])
    if not isinstance(entries, list):
        violations.append(f"{label}: `retired` is not an array of tables")
        return set()
    listed = set()
    for index, entry in enumerate(entries, 1):
        at = f"{label} entry {index}"
        if not isinstance(entry, dict):
            violations.append(f"{at}: not a table")
            continue
        kinds = [kind for kind in RETIRED_KINDS if kind in entry]
        wanted = sorted(("fragment", *kinds, *RETIRED_RECORD))
        if len(kinds) != 1 or sorted(entry) != wanted:
            violations.append(
                f"{at}: keys {sorted(entry)}; an entry holds `fragment`, exactly one of `test` "
                "and `key`, and `ruling`, `reason` and `covered_by`"
            )
            continue
        empty = [
            field for field in wanted if not isinstance(entry[field], str) or not entry[field].strip()
        ]
        if empty:
            violations.append(f"{at}: {', '.join(empty)} is not a non-empty string")
            continue
        if entry["fragment"] not in GATE_FRAGMENTS:
            violations.append(f"{at}: `fragment` {entry['fragment']!r} is not one of {GATE_FRAGMENTS}")
            continue
        item = (entry["fragment"], kinds[0], entry[kinds[0]])
        if item in listed:
            violations.append(f"{at}: {item[0]} {item[1]} {item[2]} is listed twice")
        listed.add(item)
    return listed


def left_the_map(base, head):
    """What the base holds and the head does not, as (fragment, kind, name): a `key` no head row
    of its fragment holds, and a `test` name no head row of any fragment holds (a name that moved
    to another row or fragment did not leave). `base` and `head` map a fragment to its rows."""
    kept_names = {name for rows in head.values() for row in rows for name in row_names(row)}
    left = {}
    for module in GATE_FRAGMENTS:
        if module not in base:
            continue
        kept_keys = {row.get("key") for row in head.get(module, [])}
        for row in base[module]:
            key = row.get("key")
            if isinstance(key, str) and key not in kept_keys:
                left[(module, "key", key)] = None
            for name in row_names(row):
                if name not in kept_names:
                    left[(module, "test", name)] = None
    return list(left)


def retirement_violations(base, head, listed, base_label):
    """A test name or a row key leaves the gate map only when the retirement list holds it."""
    return [
        f"{module}.toml: {kind} {name} is at {base_label} and not at the head; it leaves only when "
        f"{RETIRED_LIST.as_posix()} lists it with its ruling, its reason and what covers its risk "
        "(Alice 10-09: a retirement needs its mapping table)"
        for module, kind, name in left_the_map(base, head)
        if (module, kind, name) not in listed
    ]


def load_results(results_dir, modules, violations):
    """Job → {(package, target, path, configuration): [result, …]} from the downloaded artifacts."""
    index = {}
    for job in sorted(modules):
        folder = results_dir / f"test-results-{job}"
        index[job] = {}
        if not folder.is_dir():
            violations.append(f"job {job}: no artifact test-results-{job}")
            continue
        logs = sorted(folder.glob("*.log"))
        documents = sorted(folder.glob("*.results.json"))
        if not documents:
            violations.append(f"job {job}: test-results-{job} holds no attributed results")
        for log in logs:
            if not (folder / (log.stem + ".results.json")).is_file():
                violations.append(f"job {job}: {log.name} has no attributed results")
        for document_path in documents:
            document = json.loads(document_path.read_text(encoding="utf-8"))
            if document.get("format") != RESULTS_FORMAT or document.get("job") != job:
                violations.append(f"job {job}: {document_path.name} is not {RESULTS_FORMAT} of {job}")
                continue
            if document.get("timed_out") is not None:
                violations.append(stop_message(job, document["log"], document["timed_out"]))
            configuration = document["configuration"]
            for binary in document["binaries"]:
                for path, result in binary["tests"].items():
                    key = (binary["package"], binary["target"], path, configuration)
                    index[job].setdefault(key, []).append(result)
    return index


def cmd_check(args):
    print(f"Python {sys.version.split()[0]}")
    try:
        import tomllib
    except ModuleNotFoundError:
        fail("tomllib is missing (Python 3.11+ is required)")
    violations = []

    # 1. Every fragment parses.
    fragments = {}
    unreadable = set()
    for path in sorted(GATE_MAP.glob("*.toml")):
        if path.stem not in GATE_FRAGMENTS:
            violations.append(f"{path.as_posix()} is not one of the fragments {GATE_FRAGMENTS}")
            continue
        rows = load_fragment(tomllib, path.read_text(encoding="utf-8"), path.as_posix(), violations)
        if rows is None:
            unreadable.add(path.stem)
        else:
            fragments[path.stem] = rows
    if not fragments:
        violations.append(f"{GATE_MAP.as_posix()} holds no fragment")

    modules = module_jobs(ci_jobs(CI_WORKFLOW.read_text(encoding="utf-8")))
    owner = {package: job for job, module in modules.items() for package in module["packages"]}
    mirror_entries = tomllib.loads(FLAKY_MIRROR.read_text(encoding="utf-8")).get("test", [])
    mirror = {entry["name"] for entry in mirror_entries}

    # 3. Every module job uploaded attributed results.
    index = load_results(Path(args.results), modules, violations)

    # 3b. Board #499: a sharded job's shards ran each of its tests exactly once, as the job run
    # whole runs them, every test and not only the map's names.
    sharded = []
    for job, module in sorted(modules.items()):
        if module["shards"]:
            skipped = registered_skips(mirror_entries, job)
            violations.extend(shard_violations(Path(args.results), job, module["shards"], skipped))
            sharded.append(f"{job} ({len(module['shards']) + 1} shards)")

    # 2, 4, 5. Each map name: its job, its configurations, exactly one `ok` in each.
    checked = {job: [] for job in modules}
    flaky = []
    for module, rows in fragments.items():
        for row in rows:
            key = row.get("key")
            names = row.get("tests")
            if (key is not None and not isinstance(key, str)) or not isinstance(names, list):
                violations.append(f"{module}.toml: a row has a `key` that is no string or no `tests` list")
                continue
            label = row_label(module, row)
            for name in names:
                parts = split_name(name) if isinstance(name, str) else None
                if parts is None:
                    violations.append(f"{label}: {name!r} is not <package>::<target>::<path>")
                    continue
                package, target, path = parts
                job = owner.get(package)
                if job is None:
                    violations.append(
                        f"{label}: {name} belongs to no module job (`{package}` is in "
                        "no CI_PACKAGES line)"
                    )
                    continue
                if name in mirror:
                    flaky.append(f"{name} ({label}: effective coverage P this run)")
                    continue
                for configuration in expected_configurations(modules[job], target, path):
                    results = index[job].get((package, target, path, configuration), [])
                    shown = f"{name} [{configuration or 'default features'}]"
                    if results == ["ok"]:
                        checked[job].append(f"{shown} ok")
                    elif not results:
                        violations.append(
                            f"{label}: {shown} is absent from job {job} (cfg'd out, not "
                            "compiled or not selected)"
                        )
                    else:
                        violations.append(
                            f"{label}: {shown} in job {job} is {', '.join(results)}"
                        )

    # 6. On pull requests, against the merge base of the head and the base branch: the checkout is
    # the pull request's merge commit, made when the run started, while the base branch can gain
    # rows before this job fetches it (run 40077624452). A test name or a row key the merge base
    # holds leaves only when the retirement list holds it (Alice 10-09: a retirement needs its
    # mapping table), and no row carries a key the merge base's fragment does not hold (#420 S6:
    # a new row has no key).
    counts = []
    if args.base:
        verified = subprocess.run(
            ["git", "rev-parse", "--verify", "--quiet", f"{args.base}^{{commit}}"],
            capture_output=True, text=True, check=False,
        )
        if verified.returncode != 0:
            fail(f"base {args.base} is not a commit in this checkout (fetch-depth: 0?)")
        merged = subprocess.run(
            ["git", "merge-base", "HEAD", args.base], capture_output=True, text=True, check=False
        )
        if merged.returncode != 0 or not merged.stdout.strip():
            fail(f"git merge-base HEAD {args.base} failed: {merged.stderr.strip()}")
        merge_base = merged.stdout.strip()
        base_label = f"{args.base} merge base {merge_base[:12]}"
        print(f"base: {base_label}")
        base = {}
        for module in GATE_FRAGMENTS:
            rows = fragments.get(module, [])
            old = base_rows(tomllib, merge_base, module, violations)
            counts.append(f"{module}: head {len(rows)} rows, {base_label} {len(old)} rows")
            if module not in unreadable:
                base[module] = old
            kept = {row.get("key") for row in old}
            for row in rows:
                key = row.get("key")
                if isinstance(key, str) and key not in kept:
                    violations.append(
                        f"{module}.toml: key {key} is not at {base_label}; a new row carries no "
                        "key, its tests name it (Workflow #420 S6)"
                    )
        if RETIRED_LIST.is_file():
            listed = load_retired(
                tomllib, RETIRED_LIST.read_text(encoding="utf-8"), RETIRED_LIST.as_posix(), violations
            )
        else:
            violations.append(f"{RETIRED_LIST.as_posix()} is missing")
            listed = set()
        violations.extend(retirement_violations(base, fragments, listed, base_label))

    for job, names in checked.items():
        print(f"::group::{job}: {len(names)} map names checked")
        for name in names:
            print(f"  {name}")
        print("::endgroup::")
    print(f"flaky, skipped ({len(flaky)}):")
    for name in flaky:
        print(f"  {name}")
    print(f"sharded jobs held against the job run whole: {', '.join(sharded) or 'none'}")
    if counts:
        print("row counts, head vs base:")
        for line in counts:
            print(f"  {line}")
    if violations:
        print(f"{len(violations)} gate violation(s):", file=sys.stderr)
        for violation in violations:
            print(f"  {violation}", file=sys.stderr)
        sys.exit(1)
    print("gate map: every map name ran once per configuration and passed")


# ---------------------------------------------------------------------------------------------
# known-unbootable

UNBOOTABLE_KEYS = ("expected_code", "restored_by", "slice", "stage")
UNBOOTABLE_STAGES = ("config_read", "ledger_open", "takeover", "ready")
UNBOOTABLE_CODE = re.compile(r"\A[a-z][a-z0-9_]*\Z")


def cmd_known_unbootable(args):
    try:
        import tomllib
    except ModuleNotFoundError:
        fail("tomllib is missing (Python 3.11+ is required)")
    path = Path(args.path)
    try:
        document = tomllib.loads(path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as error:
        fail(f"{path.as_posix()} cannot be read as TOML: {error}")
    violations = []
    for key in sorted(set(document) - {"unbootable"}):
        violations.append(f"{path.as_posix()}: `{key}`: the file holds only `[[unbootable]]` rows")
    rows = document.get("unbootable", [])
    if not isinstance(rows, list):
        violations.append(f"{path.as_posix()}: `unbootable` is not an array of tables")
        rows = []
    codes = {}
    for index, row in enumerate(rows, 1):
        at = f"{path.as_posix()} row {index}"
        if not isinstance(row, dict):
            violations.append(f"{at}: not a table")
            continue
        if tuple(sorted(row)) != UNBOOTABLE_KEYS:
            violations.append(f"{at}: keys {sorted(row)}, not exactly {list(UNBOOTABLE_KEYS)}")
            continue
        for key in UNBOOTABLE_KEYS:
            if not isinstance(row[key], str) or not row[key].strip():
                violations.append(f"{at}: `{key}` is not a non-empty string")
        if row["stage"] not in UNBOOTABLE_STAGES:
            violations.append(f"{at}: `stage` {row['stage']!r} is not one of {list(UNBOOTABLE_STAGES)}")
        code = row["expected_code"]
        if not isinstance(code, str) or not UNBOOTABLE_CODE.match(code):
            violations.append(f"{at}: `expected_code` {code!r} does not match ^[a-z][a-z0-9_]*$")
        elif code in codes:
            violations.append(f"{at}: `expected_code` {code!r} is also row {codes[code]}'s")
        else:
            codes[code] = index
    if violations:
        for violation in violations:
            print(violation, file=sys.stderr)
        fail(f"{path.as_posix()}: {len(violations)} violation(s)")
    print(json.dumps(rows, ensure_ascii=False))


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n", 1)[0])
    commands = parser.add_subparsers(dest="command", required=True)
    attribute = commands.add_parser("attribute", help="attribute one tee'd test log")
    attribute.add_argument("--job", required=True)
    attribute.add_argument("--build", action="append", required=True, help="test build JSON")
    attribute.add_argument("--log", required=True)
    attribute.add_argument("--configuration", required=True, help="--features value; '' default")
    check = commands.add_parser("check", help="hold the gate map against the results")
    check.add_argument("--results", required=True, help="folder of test-results-<job> artifacts")
    check.add_argument("--base", help="origin/<base branch> on pull requests")
    unbootable = commands.add_parser("known-unbootable", help="validate and print the REG-0 copy")
    unbootable.add_argument("path")
    args = parser.parse_args()
    {
        "attribute": cmd_attribute,
        "check": cmd_check,
        "known-unbootable": cmd_known_unbootable,
    }[args.command](args)


if __name__ == "__main__":
    main()

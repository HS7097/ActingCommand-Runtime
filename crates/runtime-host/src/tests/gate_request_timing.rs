// SPDX-License-Identifier: AGPL-3.0-only

// The line of the requests' times (since 0.12.189; the coordinator's rulings of 12-26;
// contracts/scheduling/README.md, "The line of the requests' times").
// - t1 to t3: the sums alone, on given milliseconds: the count, the sums and the longest times by
//   kind, the line's form, the next minute from nothing, no line before the minute or without a
//   request, one entry a kind however many requests.
// - h1 to h3: a composer-mode host over `gate_pool_view`'s game root, before its first policy cycle
//   (every read answers then, the goal page `not_checked_yet`), one fake device an instance. A read
//   is handled on the test's own thread as its connection's thread handles it, and time passes by
//   advancing that thread's lap clock: in a lock's wait (the seam of `gate_503_cyc1`) or before it.
//   No assertion depends on the machine's clock, nothing sleeps and no test starts a thread: the
//   one wait for another thread is h3's for its connection's receipts, which its client bounds.

use super::gate_pool_view::{place_game_root, root_inputs};
use super::*;
use crate::host::{RequestTimingLines, set_at_read_lock_for_test};
use crate::policy_host::{
    CycleStretch, advance_lap_clock_for_test, plan_cycle_stretch_delay_for_test,
};
use actingcommand_contract::{GoalPagePart, RuntimeOperationKind as Kind};

/// The least time between two lines.
const MINUTE_MS: u64 = 60_000;
/// The time put into one lock's wait: longer than any of these reads takes by itself.
const DELAY: Duration = Duration::from_secs(600);
const DELAY_MS: u64 = 600_000;

// ---- The sums

// The line of a minute: each kind's entry in the request table's order. A kind whose locks are
// timed (`GoalView`) gives its waits, its own work (the whole time less the wait) and its longest
// whole time; any other kind (`Status`, a run that takes ten minutes, `EditGoal`, whose page read
// waited) its whole time alone, so a long request is the longest of its own kind only.
#[test]
fn request_timing_t1_a_line_sums_the_minutes_requests_by_kind() {
    let mut lines = RequestTimingLines::default();
    lines.record(Kind::GoalView, 3_000_250, 2_000_000);
    lines.record(Kind::Status, 900, 0);
    lines.record(Kind::RunContainedTask, 600_000_000, 0);
    lines.record(Kind::GoalView, 1_500_000, 1_400_000);
    lines.record(Kind::EditGoal, 5_000, 3_000);
    lines.record(Kind::Status, 1_100, 0);
    assert_eq!(
        lines.flush(MINUTE_MS + 43).as_deref(),
        Some(
            "actingd request_timing window_ms=60043 \
             Status=count:2,total_ms:2.000,total_max_ms:1.100 \
             RunContainedTask=count:1,total_ms:600000.000,total_max_ms:600000.000 \
             GoalView=count:2,lock_wait_ms:3400.000,lock_wait_max_ms:2000.000,own_ms:1100.250,\
             own_max_ms:1000.250,total_max_ms:3000.250 \
             EditGoal=count:1,total_ms:5.000,total_max_ms:5.000"
        )
    );
}

// No line before the minute has passed, and what was counted is kept for the line. Each line
// starts the sums again: the next one holds nothing of the last. A minute without a request writes
// no line, and the next line's window begins at that minute's end.
#[test]
fn request_timing_t2_each_line_starts_again_and_a_minute_without_a_request_has_none() {
    let mut lines = RequestTimingLines::default();
    assert_eq!(lines.flush(MINUTE_MS), None, "no request, no line");
    lines.record(Kind::PoolView, 2_000_000, 1_500_000);
    assert_eq!(
        lines.flush(2 * MINUTE_MS - 1),
        None,
        "the minute has not passed"
    );
    assert_eq!(
        lines.flush(2 * MINUTE_MS).as_deref(),
        Some(
            "actingd request_timing window_ms=60000 \
             PoolView=count:1,lock_wait_ms:1500.000,lock_wait_max_ms:1500.000,own_ms:500.000,\
             own_max_ms:500.000,total_max_ms:2000.000"
        )
    );
    assert_eq!(lines.flush(3 * MINUTE_MS), None, "nothing since the line");
    lines.record(Kind::PoolView, 7, 0);
    assert_eq!(
        lines.flush(4 * MINUTE_MS + 500).as_deref(),
        Some(
            "actingd request_timing window_ms=60500 \
             PoolView=count:1,lock_wait_ms:0.000,lock_wait_max_ms:0.000,own_ms:0.007,\
             own_max_ms:0.007,total_max_ms:0.007"
        )
    );
}

// What is kept is one entry a kind, whatever the number of requests, and a line names each kind
// once.
#[test]
fn request_timing_t3_one_entry_a_kind_however_many_requests() {
    let mut lines = RequestTimingLines::default();
    for _ in 0..3 {
        for kind in Kind::ALL {
            lines.record(*kind, 10, 0);
        }
    }
    let line = lines.flush(MINUTE_MS).expect("a line");
    let entries = line
        .split(' ')
        .filter(|token| token.contains("=count:3,"))
        .collect::<BTreeSet<_>>();
    assert_eq!(entries.len(), Kind::ALL.len(), "{line}");
    assert_eq!(
        line.split(' ').count(),
        Kind::ALL.len() + 3,
        "the kinds behind `actingd request_timing window_ms=...`: {line}"
    );
}

// ---- The host

/// A composer-mode host over the game root, before its first policy cycle, with its roots.
struct Scene {
    host: RuntimeHost,
    ids: IdentifierIssuer,
    /// The minutes whose line was read.
    minutes: u64,
    _state: TempDir,
    _packs: TempDir,
}

impl Scene {
    fn start() -> Self {
        let state = TempDir::new().expect("state root");
        let packs = TempDir::new().expect("standard-pack root");
        place_game_root(packs.path());
        let provider = FakeProvider::from_entries(
            [POLICY_INSTANCE_ALIAS, POLICY_INSTANCE_ALIAS_B].map(|alias| {
                (
                    alias.to_owned(),
                    instance_id(),
                    Arc::new(FakeState::default()),
                )
            }),
        );
        let host = RuntimeHost::start(
            config(&state)
                .with_policy_inputs(PolicyInputSnapshot::new(root_inputs(), policy_resources()))
                .with_runtime_clock(Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0)))
                .with_standard_packs_root(Some(packs.path().to_owned()))
                .with_standard_pack_schedule(true),
            Arc::new(provider),
        )
        .expect("start the composer-mode host");
        Self {
            host,
            ids: IdentifierIssuer::new().expect("identifier issuer"),
            minutes: 0,
            _state: state,
            _packs: packs,
        }
    }

    /// `operation` handled on this thread as its connection's thread handles it; it completes.
    fn handle(&self, operation: RuntimeOperation) {
        let request = runtime_request(&self.ids, operation);
        let receipt = self
            .host
            .process_request_timed_for_test(
                &request,
                ConnectionId::new(210).expect("connection id"),
            )
            .expect("the request is handled");
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
    }

    /// The line of the next minute.
    fn line(&mut self) -> String {
        self.minutes += 1;
        self.host
            .request_timing_line_for_test(self.minutes * MINUTE_MS)
            .expect("the running host")
            .expect("a line of the minute's requests")
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close the composer-mode host");
    }
}

/// The entry of `kind` on `line`, by member, in whole units (`count`, or milliseconds rounded
/// down).
fn entry(line: &str, kind: Kind) -> BTreeMap<String, u64> {
    let name = format!("{kind:?}=");
    let members = line
        .split(' ')
        .find_map(|token| token.strip_prefix(name.as_str()))
        .unwrap_or_else(|| panic!("{kind:?} on the line: {line}"));
    members
        .split(',')
        .map(|member| {
            let (member, value) = member.split_once(':').expect("member:value");
            let whole = value.split('.').next().expect("a number");
            (member.to_owned(), whole.parse().expect("a whole number"))
        })
        .collect()
}

fn schedule_explanation() -> RuntimeOperation {
    RuntimeOperation::ScheduleExplanation {
        instance: None,
        candidates: false,
        with_paused_tasks: false,
    }
}

// A read of one lock, the policy's, the time passing in the wait for it: the wait is its
// `lock_wait_ms`, its whole time holds it and its own work does not. The same time passing before
// the wait is its own work and no lock's.
#[test]
fn request_timing_h1_a_locks_wait_is_the_locks_and_the_time_before_it_the_reads_own() {
    let mut scene = Scene::start();
    set_at_read_lock_for_test(Some(Box::new(|| {
        plan_cycle_stretch_delay_for_test(CycleStretch::GatesWait, DELAY);
    })));
    scene.handle(schedule_explanation());
    set_at_read_lock_for_test(None);
    let line = scene.line();
    let waited = entry(&line, Kind::ScheduleExplanation);
    assert_eq!(waited["count"], 1, "{line}");
    for member in ["lock_wait_ms", "lock_wait_max_ms", "total_max_ms"] {
        assert!(waited[member] >= DELAY_MS, "{member}: {line}");
    }
    for member in ["own_ms", "own_max_ms"] {
        assert!(waited[member] < DELAY_MS, "{member}: {line}");
    }

    set_at_read_lock_for_test(Some(Box::new(|| advance_lap_clock_for_test(DELAY))));
    scene.handle(schedule_explanation());
    set_at_read_lock_for_test(None);
    let line = scene.line();
    let worked = entry(&line, Kind::ScheduleExplanation);
    for member in ["own_ms", "own_max_ms", "total_max_ms"] {
        assert!(worked[member] >= DELAY_MS, "{member}: {line}");
    }
    for member in ["lock_wait_ms", "lock_wait_max_ms"] {
        assert!(worked[member] < DELAY_MS, "{member}: {line}");
    }
    scene.close();
}

// Each read's locks, one delay in the wait for each: the waits of one request add up to as many
// delays as it takes locks, and its own work holds none of them. The workbench's state, the
// outcome gate, the policy and the fact write gate for `GoalView`, `PoolView` and the goal page's
// `records`; the workbench's state, the policy and the fact store for its `needs`; the policy and
// the fact write gate for `PackScheduleView`; the policy for `ScheduleExplanation`.
#[test]
fn request_timing_h2_every_lock_a_read_waits_for_is_in_its_wait() {
    let mut scene = Scene::start();
    let alias = || POLICY_INSTANCE_ALIAS.to_owned();
    let page = |part| RuntimeOperation::GoalPageView {
        instance_alias: alias(),
        part,
        cursor: None,
        limit: None,
        with_book: false,
    };
    let cases = [
        (schedule_explanation(), 1),
        (
            RuntimeOperation::PackScheduleView {
                instance_alias: alias(),
            },
            2,
        ),
        (
            RuntimeOperation::PoolView {
                instance_alias: alias(),
                with_book: false,
            },
            4,
        ),
        (
            RuntimeOperation::GoalView {
                instance_alias: alias(),
            },
            4,
        ),
        (page(GoalPagePart::Records), 4),
        (page(GoalPagePart::Needs), 3),
    ];
    for (operation, locks) in cases {
        let kind = operation.kind();
        set_at_read_lock_for_test(Some(Box::new(|| {
            plan_cycle_stretch_delay_for_test(CycleStretch::GatesWait, DELAY);
        })));
        scene.handle(operation);
        set_at_read_lock_for_test(None);
        let line = scene.line();
        let read = entry(&line, kind);
        assert_eq!(
            read["lock_wait_ms"] / DELAY_MS,
            locks,
            "{kind:?}'s locks: {line}"
        );
        assert!(read["own_ms"] < DELAY_MS, "{kind:?}: {line}");
        assert!(read["total_max_ms"] >= locks * DELAY_MS, "{kind:?}: {line}");
    }
    scene.close();
}

// Through a connection: each request the Runtime handled is counted once its receipt is there, by
// its kind, a refused one too; a request sent again, answered from the connection's cache, is not
// counted again. `Status`, whose locks are not timed, gives its whole time and no lock's.
#[test]
fn request_timing_h3_a_connections_requests_are_counted_by_kind() {
    let mut scene = Scene::start();
    let mut client = TestClient::connect(&scene.host);
    let status = client.request(RuntimeOperation::Status {
        with_pending_move: false,
    });
    client.send(&status);
    client.send(&status);
    let status = client.request(RuntimeOperation::Status {
        with_pending_move: false,
    });
    client.send(&status);
    client.send(&client.request(schedule_explanation()));
    let refused = client.send(&client.request(RuntimeOperation::PoolView {
        instance_alias: "fixture-instance-unknown".to_owned(),
        with_book: false,
    }));
    assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");

    let line = scene.line();
    let counts = [Kind::Status, Kind::ScheduleExplanation, Kind::PoolView]
        .map(|kind| entry(&line, kind)["count"]);
    assert_eq!(counts, [2, 1, 1], "{line}");
    assert_eq!(
        entry(&line, Kind::Status)
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["count", "total_max_ms", "total_ms"],
        "{line}"
    );
    drop(client);
    scene.close();
}

// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285, ledger holds, the host's half (since 0.12.206; `runtime-client` 56;
//! `contracts/ledger-store.md`, "Ledger holds"), on real hosts and their real ledger.
//! - a: a run and a time of one application are marked, by the word of the entry each request came
//!   through and with the sequences the Runtime found for the time; what is marked reads back as it was
//!   made, over a restart too, and what is let go is gone after the next one.
//! - b: what a hold cannot be made of is refused with its own code and writes nothing.
//! - c: 256 holds are taken in, the next one is refused; an export taken in again changes nothing; an
//!   import with one name of other contents, one unknown run, one time after the ledger's head or one
//!   hold too many is refused whole. Nothing refused writes a record.
//! - d: the frame cleaner has the holds from its next round on; a row it cannot read whole is one
//!   warning for each list it reads, in the ledger and in the daemon's log, and a list that is none
//!   leaves the holds of before; a change keeps such a row and a release of its name takes it away.
//! - e: the fact's key is in the table of what the writer tags, and that table is the defaults file's.
//!
//! What the cleaner does with the holds is `host/frame_retention/tests/gate_285_r6.rs`. Each host's
//! Runtime clock is manual and its performance loop held. Nothing sleeps.

use super::instance_workers::all_events;
use super::*;
use crate::codes::LedgerHoldCode;
use crate::failure_identity::identifier_text;
use actingcommand_contract::codes::SanitizationCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    AuditInput, CommandPayloadDraft, EventAction, EventLinksDraft, FactScalar, Initiator,
    LEDGER_HOLDS_FACT_KEY, LedgerHeld, LedgerHold, LedgerHoldAction, LedgerHoldChange,
    LedgerHoldReason, LedgerHoldRow, LedgerHoldTarget, LedgerHoldView, RuntimeChannel,
    RuntimeFactRecord, RuntimeFactScope, RuntimePayload,
};
use serde_json::{Value, json};
use std::sync::Mutex;

const ALIAS: &str = "node.a";
const T0: u64 = 1_793_000_000_000;
const MINUTE_MS: u64 = 60_000;
/// How many records more than its times say a range takes at each end, and how many holds there may
/// be: the Runtime's defaults.
const WIDEN_RECORDS: u64 = 4_096;
const LIMIT: u32 = 256;

/// The daemon's log, as actingd's reporter writes it.
#[derive(Default)]
struct DaemonLog(Mutex<Vec<Outcome>>);

impl RuntimeDaemonReporter for DaemonLog {
    fn fatal_latched(&self, _outcome: &Outcome) {}

    fn step_skipped(&self, _outcome: &Outcome) {}

    fn warning_recorded(&self, outcome: &Outcome) {
        self.0.lock().expect("daemon log").push(outcome.clone());
    }
}

/// One state root and its application, over the hosts started on it.
struct Bed {
    root: TempDir,
    ids: IdentifierIssuer,
    application: InstanceId,
    clock: Arc<ManualRuntimeClock>,
    log: Arc<DaemonLog>,
}

impl Bed {
    fn new() -> Self {
        Self {
            root: TempDir::new().expect("tempdir"),
            ids: IdentifierIssuer::new().expect("issuer"),
            application: instance_id(),
            clock: Arc::new(ManualRuntimeClock::new(T0, 0)),
            log: Arc::default(),
        }
    }

    fn start(&self) -> RuntimeHost {
        let clock: Arc<dyn RuntimeClock> = self.clock.clone();
        RuntimeHost::start(
            config(&self.root)
                .with_runtime_clock(clock)
                .with_daemon_reporter(self.log.clone())
                .with_performance_ticks_held_for_test(),
            Arc::new(FakeProvider::one(
                ALIAS,
                self.application,
                Arc::new(FakeState::default()),
            )),
        )
        .expect("runtime host")
    }

    fn at(&self, minutes: u64) -> u64 {
        advance_manual_clock_to(&self.clock, T0 + minutes * MINUTE_MS)
    }

    /// One record of a new run of the application; the run and the record's sequence.
    fn record_run(&self, host: &RuntimeHost) -> (RunId, u64) {
        let run = self.ids.mint_run_id().expect("run");
        let links = EventLinksDraft::default()
            .with_instance_id(self.ids.issue_registered_instance(self.application))
            .with_request_id(self.ids.mint_request_id().expect("request"))
            .with_correlation_id(self.ids.mint_correlation_id().expect("correlation"))
            .with_run_id(run);
        let event = host
            .append_pipeline_event_for_test(
                EventSource::Runtime,
                OriginModule::Runtime,
                links,
                CommandPayloadDraft::received(
                    EventAction::RuntimeReadonlyObserve,
                    AuditInput::new(),
                ),
            )
            .expect("the run's record");
        (*run.transport(), event.sequence())
    }

    /// What the daemon's log was handed of rows that do not read.
    fn unread_said(&self) -> Vec<Outcome> {
        let log = self.log.0.lock().expect("daemon log");
        log.iter()
            .filter(|outcome| outcome.is(LedgerHoldCode::RowsUnread))
            .cloned()
            .collect()
    }
}

/// A connection of the Lab's command line.
fn lab(host: &RuntimeHost) -> TestClient {
    let mut client = TestClient::connect(host);
    let bind = client.request(RuntimeOperation::BindChannel {
        channel: RuntimeChannel::Lab,
        via: None,
        initiator: Some(Initiator::LabCli.into()),
    });
    assert_eq!(client.send(&bind).state(), RuntimeReceiptState::Completed);
    client
}

/// `operation` as the Lab sends it on `client`'s connection.
fn ask(client: &mut TestClient, operation: RuntimeOperation) -> RuntimeReceipt {
    let request = RuntimeRequest::new(
        client.ids.mint_request_id().expect("request id"),
        client.ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Lab,
        EventSource::Lab,
        1,
        operation,
    )
    .expect("runtime request");
    client.send(&request)
}

fn change(client: &mut TestClient, action: LedgerHoldAction) -> RuntimeReceipt {
    ask(client, RuntimeOperation::LedgerHold { action })
}

#[track_caller]
fn changed(receipt: &RuntimeReceipt) -> LedgerHoldChange {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(
        receipt.outcome().code().as_str(),
        "request_ledger_hold_completed"
    );
    let Some(RuntimeResult::LedgerHoldChanged { change }) = receipt.result() else {
        panic!("expected a change: {receipt:?}");
    };
    change.clone()
}

/// The outcome of a refused request, which answers nothing else.
#[track_caller]
fn refused(receipt: &RuntimeReceipt) -> Outcome {
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert!(receipt.result().is_none(), "{receipt:?}");
    receipt.outcome().clone()
}

#[track_caller]
fn assert_refused(receipt: &RuntimeReceipt, code: LedgerHoldCode, name: &str) {
    let outcome = refused(receipt);
    assert!(outcome.is(code), "{outcome:?}");
    assert_eq!(outcome.value("name"), Some(&json!(name)), "{outcome:?}");
}

#[track_caller]
fn view(client: &mut TestClient) -> LedgerHoldView {
    let receipt = ask(client, RuntimeOperation::LedgerHoldView);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(
        receipt.outcome().code().as_str(),
        "request_ledger_hold_view_completed"
    );
    let Some(RuntimeResult::LedgerHoldsRead { view }) = receipt.result() else {
        panic!("expected the holds: {receipt:?}");
    };
    view.clone()
}

/// The fact's record as the store has it.
fn stored(host: &RuntimeHost) -> Option<RuntimeFactRecord> {
    host.runtime_fact_for_test(&RuntimeFactScope::Runtime, LEDGER_HOLDS_FACT_KEY)
        .expect("the store")
}

fn store(host: &RuntimeHost, value: ContractFactValue, observed_at_unix_ms: u64) {
    host.record_runtime_fact_for_test(RuntimeFactRecord {
        scope: RuntimeFactScope::Runtime,
        key: LEDGER_HOLDS_FACT_KEY.to_owned(),
        value,
        observed_at_unix_ms,
        source: OriginModule::Runtime,
        ttl_ms: None,
    })
    .expect("a record of the fact");
}

fn reason(words: &str) -> LedgerHoldReason {
    LedgerHoldReason::new(words).expect("a reason")
}

fn add(name: &str, target: LedgerHoldTarget) -> LedgerHoldAction {
    LedgerHoldAction::Add {
        name: name.to_owned(),
        target,
        reason: reason("looked at later"),
    }
}

fn release(name: &str) -> LedgerHoldAction {
    LedgerHoldAction::Release {
        name: name.to_owned(),
    }
}

/// A hold of another Runtime's export: everything of one minute.
fn exported(index: u32) -> LedgerHold {
    LedgerHold {
        name: format!("kept-{index}"),
        held: LedgerHeld::Range {
            instance_id: None,
            from_sequence: 1,
            to_sequence: 10,
            from_unix_ms: T0,
            to_unix_ms: T0 + MINUTE_MS,
        },
        reason: reason("an export"),
        marked_by: "cli".to_owned(),
        marked_at_unix_ms: T0,
    }
}

#[test]
fn r6_host_a_holds_are_made_listed_and_let_go_and_a_restart_keeps_them() {
    let bed = Bed::new();
    let host = bed.start();
    let mut client = lab(&host);
    let none = LedgerHoldView {
        holds: Vec::new(),
        unread_rows: 0,
        unread_names: Vec::new(),
        limit: LIMIT,
    };
    assert_eq!(view(&mut client), none);
    // Three runs a minute apart, the last a minute ago.
    let runs = [1, 2, 3].map(|minute| {
        bed.at(minute);
        bed.record_run(&host)
    });
    let now = bed.at(4);

    let trial = LedgerHold {
        name: "trial".to_owned(),
        held: LedgerHeld::Run { run_id: runs[0].0 },
        reason: reason("looked at later"),
        marked_by: Initiator::LabCli.as_str().to_owned(),
        marked_at_unix_ms: now,
    };
    let first = change(
        &mut client,
        add("trial", LedgerHoldTarget::Run { run_id: runs[0].0 }),
    );
    assert_eq!(
        changed(&first),
        LedgerHoldChange {
            holds: vec![trial.clone()],
            unchanged: 0,
            total: 1,
            limit: LIMIT,
        }
    );
    // The application's second minute, asked for on a connection of the plain command line.
    let minute = T0 + 2 * MINUTE_MS;
    let mut plain = TestClient::connect(&host);
    let request = plain.request(RuntimeOperation::LedgerHold {
        action: add(
            "second-minute",
            LedgerHoldTarget::Range {
                instance_alias: Some(ALIAS.to_owned()),
                from_unix_ms: minute,
                to_unix_ms: minute,
            },
        ),
    });
    let second = changed(&plain.send(&request));
    assert_eq!((second.total, second.holds.len()), (2, 1), "{second:?}");
    let range = second.holds[0].clone();
    assert_eq!(range.marked_by, RuntimeChannel::Cli.as_str());
    let LedgerHeld::Range {
        instance_id,
        from_sequence,
        to_sequence,
        from_unix_ms,
        to_unix_ms,
    } = range.held
    else {
        panic!("a range: {range:?}");
    };
    assert_eq!(instance_id, Some(bed.application));
    assert_eq!((from_unix_ms, to_unix_ms), (minute, minute));
    // This ledger has fewer records than a range is widened by, so it begins at the first one; its end
    // is as many records after the last one of that minute, which lies before the third run's.
    assert_eq!(from_sequence, 1);
    let last = to_sequence - WIDEN_RECORDS;
    assert!((runs[1].1..runs[2].1).contains(&last), "{last}: {runs:?}");

    let both = LedgerHoldView {
        holds: vec![
            LedgerHoldRow {
                hold: trial.clone(),
                instance_alias: None,
            },
            LedgerHoldRow {
                hold: range,
                instance_alias: Some(ALIAS.to_owned()),
            },
        ],
        ..none
    };
    assert_eq!(view(&mut client), both);
    drop((client, plain));
    host.close().expect("close the host");

    bed.at(5);
    let host = bed.start();
    let mut client = lab(&host);
    assert_eq!(view(&mut client), both, "over a restart");
    let gone = changed(&change(&mut client, release("trial")));
    assert_eq!((gone.holds, gone.total), (vec![trial], 1));
    let again = change(&mut client, release("trial"));
    assert_refused(&again, LedgerHoldCode::Unknown, "trial");
    drop(client);
    host.close().expect("close the host");

    bed.at(6);
    let host = bed.start();
    let left = view(&mut lab(&host));
    assert_eq!(left.holds, both.holds[1..], "what was let go stays gone");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

#[test]
fn r6_host_b_what_no_hold_can_be_made_of_is_refused_and_writes_nothing() {
    let bed = Bed::new();
    let host = bed.start();
    let mut client = lab(&host);
    bed.at(1);
    let (run, _) = bed.record_run(&host);
    let now = bed.at(2);
    let time = |instance_alias: Option<&str>, to_unix_ms: u64| LedgerHoldTarget::Range {
        instance_alias: instance_alias.map(str::to_owned),
        from_unix_ms: T0 - 2 * MINUTE_MS,
        to_unix_ms,
    };

    let stranger = *bed.ids.mint_run_id().expect("run").transport();
    let receipt = change(
        &mut client,
        add("a", LedgerHoldTarget::Run { run_id: stranger }),
    );
    assert_refused(&receipt, LedgerHoldCode::RunUnknown, "a");
    // A time that is not over yet, and one before the ledger's first record.
    for end in [now + 1, T0 - MINUTE_MS] {
        let receipt = change(&mut client, add("a", time(None, end)));
        assert_refused(&receipt, LedgerHoldCode::RangeUnrecorded, "a");
        assert_eq!(refused(&receipt).value("at_unix_ms"), Some(&json!(end)));
    }
    let receipt = change(&mut client, add("a", time(Some("node.z"), now)));
    assert!(
        refused(&receipt).is(RuntimeErrorCode::InstanceUnknown),
        "{receipt:?}"
    );
    let receipt = change(&mut client, release("a"));
    assert_refused(&receipt, LedgerHoldCode::Unknown, "a");
    assert_eq!(stored(&host), None, "no record of the fact");

    // The ledger's first record lies in a range that began before it.
    let whole = changed(&change(&mut client, add("a", time(None, now))));
    assert_eq!(whole.total, 1);
    let before = stored(&host);
    let receipt = change(&mut client, add("a", LedgerHoldTarget::Run { run_id: run }));
    assert_refused(&receipt, LedgerHoldCode::NameTaken, "a");
    assert_eq!(stored(&host), before, "the hold of that name is as it was");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

#[test]
fn r6_host_c_there_are_256_holds_at_most_and_an_import_is_taken_in_whole_or_not_at_all() {
    let bed = Bed::new();
    let host = bed.start();
    let mut client = lab(&host);
    bed.at(1);
    let (run, _) = bed.record_run(&host);
    bed.at(2);
    let import = |holds: &[LedgerHold]| LedgerHoldAction::Import {
        holds: holds.to_vec(),
    };
    let all = (0..LIMIT).map(exported).collect::<Vec<_>>();
    let taken = changed(&change(&mut client, import(&all)));
    assert_eq!(taken.holds, all);
    assert_eq!((taken.unchanged, taken.total), (0, LIMIT));
    let read = view(&mut client)
        .holds
        .into_iter()
        .map(|row| row.hold)
        .collect::<Vec<_>>();
    assert_eq!(read, all);

    // The 257th, made or taken in; and the export taken in again.
    let full = stored(&host);
    let too_many = [
        add("one-more", LedgerHoldTarget::Run { run_id: run }),
        import(&[exported(LIMIT)]),
    ];
    for action in too_many {
        let outcome = refused(&change(&mut client, action));
        assert!(outcome.is(LedgerHoldCode::LimitReached), "{outcome:?}");
        assert_eq!(outcome.value("count"), Some(&json!(LIMIT + 1)));
        assert_eq!(outcome.value("limit_count"), Some(&json!(LIMIT)));
    }
    let again = changed(&change(&mut client, import(&all)));
    assert_eq!(
        (again.holds.len(), again.unchanged, again.total),
        (0, LIMIT, LIMIT)
    );
    assert_eq!(stored(&host), full, "none of the three wrote a record");

    // With room for one: an import whose one hold is refused takes in the other neither.
    let released = changed(&change(&mut client, release("kept-0")));
    assert_eq!(released.total, LIMIT - 1);
    let before = stored(&host);
    let fresh = exported(0);
    let mut other_words = exported(1);
    other_words.reason = reason("another reason");
    let mut unknown_run = exported(LIMIT);
    unknown_run.held = LedgerHeld::Run {
        run_id: *bed.ids.mint_run_id().expect("run").transport(),
    };
    let mut ahead = exported(LIMIT);
    ahead.held = LedgerHeld::Range {
        instance_id: None,
        from_sequence: 1_000_000,
        to_sequence: 1_000_001,
        from_unix_ms: T0,
        to_unix_ms: T0,
    };
    for (hold, code) in [
        (other_words, LedgerHoldCode::NameTaken),
        (unknown_run, LedgerHoldCode::RunUnknown),
        (ahead, LedgerHoldCode::RangeUnrecorded),
    ] {
        let receipt = change(&mut client, import(&[fresh.clone(), hold.clone()]));
        assert_refused(&receipt, code, &hold.name);
        assert_eq!(stored(&host), before, "{code:?} wrote nothing");
    }
    // One that is there and one that is not.
    let both = changed(&change(&mut client, import(&[exported(1), fresh.clone()])));
    assert_eq!(
        (both.holds, both.unchanged, both.total),
        (vec![fresh], 1, LIMIT)
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

#[test]
fn r6_host_d_the_cleaner_has_the_holds_at_its_next_round_and_says_once_what_does_not_read() {
    let bed = Bed::new();
    let host = bed.start();
    let mut client = lab(&host);
    bed.at(1);
    let (run, _) = bed.record_run(&host);
    let (other, _) = bed.record_run(&host);
    bed.at(2);
    let round = || {
        assert!(
            host.clean_frames_for_test()
                .expect("a round of the cleaner")
        );
        host.frame_cleaner_holds_for_test().expect("its holds")
    };
    assert!(round().is_empty());
    let trial = changed(&change(
        &mut client,
        add("trial", LedgerHoldTarget::Run { run_id: run }),
    ))
    .holds;
    assert_eq!(round().holds, trial);
    changed(&change(&mut client, release("trial")));
    assert!(round().is_empty(), "let go by the next round");

    // A row with a member this build does not know, beside one that reads.
    let now = bed.at(3);
    let text = |value: &str| FactScalar::String(value.to_owned());
    let odd = BTreeMap::from([
        ("name".to_owned(), text("odd")),
        ("kind".to_owned(), text("run")),
        ("run_id".to_owned(), text(&identifier_text(&other))),
        ("until".to_owned(), FactScalar::Integer(1)),
    ]);
    let reads = trial[0].to_row().expect("the hold's row");
    store(
        &host,
        ContractFactValue::RecordList(vec![odd.clone(), reads]),
        now,
    );
    let held = round();
    assert_eq!(held.holds, trial);
    assert_eq!(held.unread, vec![Some(LedgerHeld::Run { run_id: other })]);
    assert_eq!(round(), held);
    let said = bed.unread_said();
    assert_eq!(said.len(), 1, "once for the list: {said:?}");
    assert_eq!(said[0].value("count"), Some(&json!(1)));
    assert_eq!(
        said[0].value("fact_key"),
        Some(&json!(LEDGER_HOLDS_FACT_KEY))
    );
    let recorded = all_events(&host)
        .iter()
        .filter(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(failed)) => {
                failed.outcome().is(LedgerHoldCode::RowsUnread)
                    && event.severity() == EventSeverity::Warning
            }
            _ => false,
        })
        .count();
    assert_eq!(recorded, 1);
    let seen = view(&mut client);
    assert_eq!((seen.holds.len(), seen.unread_rows), (1, 1));
    assert_eq!(seen.unread_names, ["odd"]);

    // A change leaves the row as it is, no hold takes its name, and a release of it takes it away.
    let second = add("second", LedgerHoldTarget::Run { run_id: run });
    assert_eq!(changed(&change(&mut client, second)).total, 3);
    assert_eq!(round().unread.len(), 1);
    assert_eq!(bed.unread_said().len(), 2, "another list");
    let taken = add("odd", LedgerHoldTarget::Run { run_id: run });
    let receipt = change(&mut client, taken);
    assert_refused(&receipt, LedgerHoldCode::NameTaken, "odd");
    let released = changed(&change(&mut client, release("odd")));
    assert_eq!((released.holds.len(), released.total), (0, 2));
    let held = round();
    assert_eq!((held.holds.len(), held.unread.len()), (2, 0));
    assert_eq!(bed.unread_said().len(), 2, "every row reads");

    // A value that is no list, which no build writes.
    let now = bed.at(4);
    store(&host, ContractFactValue::String("none".to_owned()), now);
    assert_eq!(round(), held, "the holds of before");
    assert_eq!(round(), held);
    assert_eq!(bed.unread_said().len(), 3);
    for operation in [
        RuntimeOperation::LedgerHoldView,
        RuntimeOperation::LedgerHold {
            action: release("second"),
        },
    ] {
        let outcome = refused(&ask(&mut client, operation));
        assert!(
            outcome.is(SanitizationCode::InvalidRuntimeStateFact),
            "{outcome:?}"
        );
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

#[test]
fn r6_host_e_the_fact_is_tagged_and_the_tag_table_is_the_defaults_files() {
    let file = serde_json::from_str::<Value>(actingcommand_runtime_config::SHIPPED_DEFAULTS)
        .expect("the defaults file");
    let listed = file["ledger_observer"]["tag"]["workbench_patterns"]
        .as_array()
        .expect("the tag table")
        .iter()
        .map(|pattern| pattern.as_str().expect("a pattern").to_owned())
        .collect::<Vec<_>>();
    assert_eq!(listed, actingcommand_ledger::DEFAULT_TAG_WORKBENCH_PATTERNS);
    assert!(actingcommand_ledger::workbench_patterns_tag(
        &listed,
        LEDGER_HOLDS_FACT_KEY
    ));
}

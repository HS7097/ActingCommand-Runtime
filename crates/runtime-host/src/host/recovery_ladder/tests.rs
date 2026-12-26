// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #387 D1c, test row D1-L7 (frozen model M387 v1.2 §8.2): `ladder_invariants`, one row
//! per rule of §2.2b that stays in code (Alice 10-10, §12 question 4). The function reads no
//! configuration, so no `recovery_ladder` value changes a row.

use super::*;

#[test]
fn d1_l7_each_rule_that_stays_in_code_stops_a_ladder_whatever_the_configuration() {
    let rows = [
        (
            "A1: a fixture instance has nothing to restart",
            LadderFacts {
                physical: false,
                ..LadderFacts::PASSING
            },
            Some(LadderInvariant::NotPhysical),
        ),
        (
            "A2: the ladder's own preparation never starts a ladder",
            LadderFacts {
                recovery_preparation: true,
                ..LadderFacts::PASSING
            },
            Some(LadderInvariant::RecoveryPreparation),
        ),
        (
            "A3: a shutdown",
            LadderFacts {
                shutdown: true,
                ..LadderFacts::PASSING
            },
            Some(LadderInvariant::Shutdown),
        ),
        (
            "A3: an install drain",
            LadderFacts {
                draining: true,
                ..LadderFacts::PASSING
            },
            Some(LadderInvariant::Drain),
        ),
        (
            "A4: the key is lost",
            LadderFacts {
                holds_key: false,
                ..LadderFacts::PASSING
            },
            Some(LadderInvariant::KeyLost),
        ),
        (
            "A5: business capacity refuses",
            LadderFacts {
                capacity: false,
                ..LadderFacts::PASSING
            },
            Some(LadderInvariant::CapacityRefused),
        ),
        (
            "A6: a scheduling pause",
            LadderFacts {
                paused: true,
                ..LadderFacts::PASSING
            },
            Some(LadderInvariant::Paused),
        ),
        (
            "A7: a blackout window",
            LadderFacts {
                blackout: true,
                ..LadderFacts::PASSING
            },
            Some(LadderInvariant::Blackout),
        ),
        (
            // Board #387 ruling A9 (Alice 10-13): a handset whose link left `device`.
            "A9: the device link is not device",
            LadderFacts {
                device_linked: false,
                ..LadderFacts::PASSING
            },
            Some(LadderInvariant::DeviceLinkLost),
        ),
        ("no rule holds", LadderFacts::PASSING, None),
    ];
    for (case, facts, expected) in rows {
        assert_eq!(ladder_invariants(&facts), expected, "{case}");
    }
    // A3-A6 end a climb with their interruption; a refused admission is admission_denied.
    for (invariant, interruption) in [
        (
            LadderInvariant::Shutdown,
            HostCode::RecoveryLadderShutdownRequested,
        ),
        (
            LadderInvariant::Drain,
            HostCode::RecoveryLadderDrainRequested,
        ),
        (LadderInvariant::KeyLost, HostCode::RecoveryLadderKeyLost),
        (
            LadderInvariant::CapacityRefused,
            HostCode::RecoveryAdmissionDenied,
        ),
        (LadderInvariant::Paused, HostCode::RecoveryAdmissionDenied),
        // A9: the climb is interrupted by the lost link, so it ends at warning (A8).
        (LadderInvariant::DeviceLinkLost, HostCode::DeviceLinkLost),
    ] {
        assert_eq!(
            invariant.interruption(),
            interruption.as_str(),
            "{invariant:?}"
        );
    }
    // A8: an interrupted climb ends at warning, one whose rungs failed on their own at error.
    assert_eq!(ladder_exhausted_severity(true), EventSeverity::Warning);
    assert_eq!(ladder_exhausted_severity(false), EventSeverity::Error);
}

/// The `recovery_ladder` section of the defaults file with the members `section` names, as the
/// host reads it.
fn ladder(section: serde_json::Value) -> Arc<LadderConfig> {
    let (_, defaults) =
        actingcommand_runtime_config::DefaultsFile::shipped().expect("the defaults file parses");
    let parameters = actingcommand_runtime_config::render_parameters(
        &actingcommand_runtime_config::mechanism_rows(),
        &[],
        &defaults,
        &serde_json::json!({ "recovery_ladder": section }),
        &|_| None,
    )
    .expect("the sections resolve");
    let config = actingcommand_runtime_config::EffectiveConfig::from_manifest(
        &actingcommand_contract::RuntimeConfigManifest {
            subsystems: Vec::new(),
            parameters,
        },
    )
    .expect("every key is in the key table");
    Arc::new(
        config
            .recovery_ladder(&actingcommand_runtime_config::CheckContext::new(
                5_000,
                recovery_ladder_device_bounds(),
            ))
            .expect("the section passes its check"),
    )
}

/// The rules of the defaults file with the other value of each of the five.
fn other_rules() -> LadderRules {
    LadderRules {
        direct_runs: DirectRuns::Trigger,
        preparation_superseded: PreparationSuperseded::Keep,
        already_running: AlreadyRunning::Queue,
        cooldown_opens_on: CooldownOpensOn::Triggered,
        entry_unavailable: EntryUnavailable::Fail,
    }
}

#[test]
fn d1_l8_each_of_the_five_rules_changes_its_behaviour_with_its_value() {
    let defaults = ladder(serde_json::json!({})).rules;
    assert_eq!(
        defaults,
        LadderRules {
            direct_runs: DirectRuns::Exempt,
            preparation_superseded: PreparationSuperseded::Suppress,
            already_running: AlreadyRunning::Suppress,
            cooldown_opens_on: CooldownOpensOn::Admitted,
            entry_unavailable: EntryUnavailable::Skip,
        },
        "the defaults are today's behaviour (M387 section 2.2a)"
    );
    let other = other_rules();
    assert_eq!(
        ladder(serde_json::json!({"rules": {
            "direct_runs": "trigger",
            "preparation_superseded": "keep",
            "already_running": "queue",
            "cooldown_opens_on": "triggered",
            "entry_unavailable": "fail",
        }}))
        .rules,
        other
    );
    // B1: a direct run's terminal and records.
    assert!(direct_run_exempt(&defaults, true));
    assert!(!direct_run_exempt(&other, true));
    assert!(!direct_run_exempt(&defaults, false));
    // B2: a superseded preparation's ladder.
    assert!(preparation_superseded_suppresses(&defaults, true));
    assert!(!preparation_superseded_suppresses(&other, true));
    assert!(!preparation_superseded_suppresses(&defaults, false));
    // B3: a trigger while a ladder holds or waits for the instance.
    assert_eq!(
        admission(&defaults, true, false),
        Admission::Suppressed(RecoveryLadderSuppression::AlreadyRunning)
    );
    assert_eq!(
        admission(&other, true, false),
        Admission::Admitted {
            behind_ladder: true
        }
    );
    for rules in [defaults, other] {
        assert_eq!(
            admission(&rules, false, true),
            Admission::Suppressed(RecoveryLadderSuppression::Cooldown)
        );
        assert_eq!(
            admission(&rules, false, false),
            Admission::Admitted {
                behind_ladder: false
            }
        );
    }
    // B4: when the cool-down window opens.
    assert!(!opens_cooldown_window(&defaults, true));
    assert!(opens_cooldown_window(&defaults, false));
    assert!(opens_cooldown_window(&other, true));
    assert!(!opens_cooldown_window(&other, false));
    // B5: an unavailable entry channel.
    let refused = HostCode::RecoveryCaptureUnavailable.as_str();
    assert!(matches!(
        unavailable_entry(
            &defaults,
            RecoveryRungSkipReason::CaptureUnavailable,
            refused
        ),
        RungAttempt::Skipped {
            reason: RecoveryRungSkipReason::CaptureUnavailable
        }
    ));
    assert!(matches!(
        unavailable_entry(&other, RecoveryRungSkipReason::CaptureUnavailable, refused),
        RungAttempt::Failed {
            run_id: None,
            reason
        } if reason == refused
    ));
}

fn instance() -> InstanceId {
    *actingcommand_contract::IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

fn issuer() -> actingcommand_contract::IdentifierIssuer {
    actingcommand_contract::IdentifierIssuer::new().expect("identifier issuer")
}

fn event_id() -> EventId {
    *issuer().mint_event_id().expect("event id").transport()
}

fn run_id() -> RunId {
    *issuer().mint_run_id().expect("run id").transport()
}

fn request_id() -> RequestId {
    *issuer().mint_request_id().expect("request id").transport()
}

/// A record that is a failure of its own: it names no run, no request and no record it entered
/// from.
fn record(instance_id: InstanceId, at_unix_ms: u64, spelling: &str) -> CountedRecord<'_> {
    CountedRecord {
        instance_id,
        event_id: event_id(),
        run_id: None,
        request_id: None,
        entered_event_id: None,
        at_unix_ms,
        severity: EventSeverity::Error,
        spelling,
    }
}

/// A counter with `config` that counted `records`; the bursts it registered.
fn bursts(config: Arc<LadderConfig>, records: &[CountedRecord<'_>]) -> Vec<StabilityBurst> {
    let mut counter = StabilityCounter::default();
    counter.configure(config);
    for record in records {
        counter.count(record);
    }
    counter.take().0
}

// A counter with `config` that counted `records` while the scheduler reported a claim of
// `holder` holding `instance_id`'s key; the bursts it registered.
fn held_bursts(
    config: Arc<LadderConfig>,
    instance_id: InstanceId,
    holder: ClaimKind,
    records: &[CountedRecord<'_>],
) -> Vec<StabilityBurst> {
    let mut counter = StabilityCounter::default();
    counter.configure(config);
    counter.set_key_holder(instance_id, Some(holder));
    for record in records {
        counter.count(record);
    }
    counter.take().0
}

const OPEN_FAILED: &str = "capture_backend_open_failed";

#[test]
fn h4_g6_direction_one_starts_at_the_configured_count_within_the_configured_window() {
    let node = instance();
    let defaults = ladder(serde_json::json!({}));
    // Three class-5 records within ten minutes register one burst with its window.
    let three = bursts(
        Arc::clone(&defaults),
        &[
            record(node, 1_000, OPEN_FAILED),
            record(node, 2_000, OPEN_FAILED),
            record(node, 3_000, OPEN_FAILED),
        ],
    );
    let [burst] = three.as_slice() else {
        panic!("one burst: {}", three.len());
    };
    assert_eq!(burst.instance_id, node);
    assert_eq!(
        burst.config.triggers[burst.item].id, "stability_burst",
        "the default direction-one item"
    );
    assert_eq!(
        (
            burst.count,
            burst.window_ms,
            burst.first_unix_ms,
            burst.last_unix_ms
        ),
        (3, 600_000, 1_000, 3_000)
    );
    assert_eq!(burst.failure_code.as_str(), OPEN_FAILED);
    // Two are not enough; three whose first left the window are not either.
    assert!(
        bursts(
            Arc::clone(&defaults),
            &[
                record(node, 1_000, OPEN_FAILED),
                record(node, 2_000, OPEN_FAILED)
            ],
        )
        .is_empty()
    );
    assert!(
        bursts(
            Arc::clone(&defaults),
            &[
                record(node, 1_000, OPEN_FAILED),
                record(node, 2_000, OPEN_FAILED),
                record(node, 602_001, OPEN_FAILED),
            ],
        )
        .is_empty()
    );
    // Another count and window: the same records follow them.
    let short = ladder(serde_json::json!({"triggers": [{
        "id": "short_burst",
        "stages": ["stability_warnings"],
        "classes": ["environment_fault"],
        "count": 2,
        "window_ms": 1_000,
    }]}));
    assert_eq!(
        bursts(
            Arc::clone(&short),
            &[
                record(node, 1_000, OPEN_FAILED),
                record(node, 2_000, OPEN_FAILED)
            ],
        )
        .len(),
        1
    );
    assert!(
        bursts(
            short,
            &[
                record(node, 1_000, OPEN_FAILED),
                record(node, 2_001, OPEN_FAILED)
            ],
        )
        .is_empty()
    );
    // Without class 5 the item counts no class-5 record; a class-6 record still counts.
    let stability_only = ladder(serde_json::json!({"triggers": [{
        "id": "stability_burst",
        "stages": ["stability_warnings"],
        "classes": ["stability_warning"],
        "count": 3,
        "window_ms": 600_000,
    }]}));
    assert!(
        bursts(
            Arc::clone(&stability_only),
            &[
                record(node, 1_000, OPEN_FAILED),
                record(node, 2_000, OPEN_FAILED),
                record(node, 3_000, OPEN_FAILED),
            ],
        )
        .is_empty()
    );
    let close_failed = "capture_backend_close_failed";
    assert_eq!(
        bursts(
            stability_only,
            &[
                record(node, 1_000, close_failed),
                record(node, 2_000, close_failed),
                record(node, 3_000, close_failed),
            ],
        )
        .len(),
        1
    );
}

#[test]
fn d1_l5_direction_one_counts_routine_warnings_and_errors_only() {
    let node = instance();
    let other = instance();
    let mut counter = StabilityCounter::default();
    counter.configure(ladder(serde_json::json!({})));
    // A warning and an error count; an info does not.
    for (at_unix_ms, severity) in [
        (1_000, EventSeverity::Warning),
        (2_000, EventSeverity::Info),
        (3_000, EventSeverity::Error),
    ] {
        counter.count(&CountedRecord {
            severity,
            ..record(node, at_unix_ms, OPEN_FAILED)
        });
    }
    assert!(counter.take().0.is_empty(), "two counted records");
    // The ladder's own work on its instance does not count.
    counter.set_climbing(other, true);
    for at_unix_ms in [1_000, 2_000, 3_000] {
        counter.count(&record(other, at_unix_ms, OPEN_FAILED));
    }
    assert!(counter.take().0.is_empty(), "a climbing instance's records");
    counter.set_climbing(other, false);
    // A direct run's records (its key held by its `DirectTaskRun` claim) count only under
    // `direct_runs = trigger`.
    let direct_records = |instance_id| {
        [1_000, 2_000, 3_000].map(|at_unix_ms| record(instance_id, at_unix_ms, OPEN_FAILED))
    };
    counter.set_key_holder(other, Some(ClaimKind::DirectTaskRun));
    for record in &direct_records(other) {
        counter.count(record);
    }
    assert!(counter.take().0.is_empty(), "a direct run's records");
    let mut triggering = StabilityCounter::default();
    triggering.configure(ladder(
        serde_json::json!({"rules": {"direct_runs": "trigger"}}),
    ));
    triggering.set_key_holder(other, Some(ClaimKind::DirectTaskRun));
    for record in &direct_records(other) {
        triggering.count(record);
    }
    assert_eq!(triggering.take().0.len(), 1, "direct_runs = trigger");
    // The burst empties every window of its instance; the counter registers it for the sweep
    // and admits nothing itself.
    counter.count(&record(node, 4_000, OPEN_FAILED));
    let (registered, _) = counter.take();
    assert_eq!(
        registered.len(),
        1,
        "the third counted record of the first instance"
    );
    counter.count(&record(node, 5_000, OPEN_FAILED));
    counter.count(&record(node, 6_000, OPEN_FAILED));
    assert!(counter.take().0.is_empty(), "the window started again");
    // A code the catalog does not list counts for nothing and is handed on once.
    counter.count(&record(node, 7_000, "neutral_unlisted_failure"));
    counter.count(&record(node, 8_000, "neutral_unlisted_failure"));
    let (registered, unclassified) = counter.take();
    assert!(registered.is_empty());
    assert_eq!(unclassified, vec!["neutral_unlisted_failure".to_owned()]);
}

// Workflow #387 D1c-F: the codes that invalid input or a Runtime-internal defect now end with
// are neither class 5 nor class 6, so three such failures on one instance within the window
// register no burst and start no ladder: the residual preparation defect (`none`), a request's
// contract refusal (`none`), a pack swipe's declaration refusal (class 3) and a stability region
// that does not fit (class 3). The stability sample's frame-data half is class 5 and still counts.
#[test]
fn d1cf_three_recoded_failures_on_one_instance_within_the_window_start_no_ladder() {
    use actingcommand_contract::codes::RuntimeContractCode;
    use actingcommand_execution_kernel::ExecutionKernelCode;

    let node = instance();
    let defaults = ladder(serde_json::json!({}));
    let three = |spelling: &'static str| {
        [1_000, 2_000, 3_000].map(|at_unix_ms| record(node, at_unix_ms, spelling))
    };
    for spelling in [
        ExecutionKernelCode::InputPlanPreparationFailed.as_str(),
        RuntimeContractCode::InvalidSegmentedSwipeContract.as_str(),
        ExecutionKernelCode::ContainedTaskOperationInvalid.as_str(),
        ExecutionKernelCode::ContainedTaskControlInvalid.as_str(),
    ] {
        assert!(
            bursts(Arc::clone(&defaults), &three(spelling)).is_empty(),
            "{spelling} registered a burst"
        );
    }
    assert_eq!(
        bursts(
            defaults,
            &three(ExecutionKernelCode::ContainedTaskFrameInvalid.as_str())
        )
        .len(),
        1,
        "the frame-data half counts as class 5"
    );
}

// Workflow #387 D1c-H (Alice 10-14): the records one failure commits count once. Each family is
// the records its producer commits, with the links the producer gives them: a lifecycle failure
// with two causes (its primary record and one record per cause, all with the failure's code,
// each cause entering from the primary record), a scheduled run's capture failure
// (`capture.failed`, the `runtime.failed` entering from it and the run's `task.failed`, all under
// the run and its request) and a monitor probe's capture failure (`capture.failed`, the
// `runtime.failed` entering from it, `recognition.failed` and the probe's failure record, all
// under the probe's run). One such failure registers no burst; neither do two, so the first
// counted once; the third registers the burst.
#[test]
fn d1ch_the_records_of_one_failure_count_once() {
    let node = instance();
    let defaults = ladder(serde_json::json!({}));
    let close_failed = "capture_backend_close_failed";
    let operation_failed = "capture_backend_operation_failed";
    let capture_failed = "capture_failed";
    // Named by the instance alone, the strictest case: the causes join the primary record only
    // through the record they enter from.
    let lifecycle = |at_unix_ms: u64| {
        let primary = record(node, at_unix_ms, close_failed);
        let entered = Some(primary.event_id);
        let mut records = vec![primary];
        for offset in [1, 2] {
            records.push(CountedRecord {
                entered_event_id: entered,
                ..record(node, at_unix_ms + offset, close_failed)
            });
        }
        records
    };
    let scheduled_run = |at_unix_ms: u64| {
        let run = Some(run_id());
        let request = Some(request_id());
        let captured = CountedRecord {
            run_id: run,
            request_id: request,
            ..record(node, at_unix_ms, operation_failed)
        };
        let failed = CountedRecord {
            run_id: run,
            request_id: request,
            entered_event_id: Some(captured.event_id),
            ..record(node, at_unix_ms + 1, operation_failed)
        };
        let terminal = CountedRecord {
            run_id: run,
            request_id: request,
            ..record(node, at_unix_ms + 2, operation_failed)
        };
        vec![captured, failed, terminal]
    };
    let monitor_probe = |at_unix_ms: u64| {
        let run = Some(run_id());
        let captured = CountedRecord {
            run_id: run,
            ..record(node, at_unix_ms, operation_failed)
        };
        let failed = CountedRecord {
            run_id: run,
            entered_event_id: Some(captured.event_id),
            ..record(node, at_unix_ms + 1, operation_failed)
        };
        let recognition = CountedRecord {
            run_id: run,
            ..record(node, at_unix_ms + 2, capture_failed)
        };
        let probe = CountedRecord {
            run_id: run,
            ..record(node, at_unix_ms + 3, capture_failed)
        };
        vec![captured, failed, recognition, probe]
    };
    let defaults = &defaults;
    assert_counts_once(defaults, "a lifecycle failure with two causes", lifecycle);
    assert_counts_once(defaults, "a scheduled run's capture failure", scheduled_run);
    assert_counts_once(defaults, "a monitor probe's capture failure", monitor_probe);
}

// Three failures of `family`, 1 s apart, on a fresh counter: neither one nor two register a
// burst, so each counted once; the third registers it, spanning the first records of the first
// and the third failure.
fn assert_counts_once(
    config: &Arc<LadderConfig>,
    family: &str,
    failure: impl Fn(u64) -> Vec<CountedRecord<'static>>,
) {
    let mut counter = StabilityCounter::default();
    counter.configure(Arc::clone(config));
    for record in &failure(1_000) {
        counter.count(record);
    }
    assert!(counter.take().0.is_empty(), "{family}: one failure");
    for record in &failure(2_000) {
        counter.count(record);
    }
    assert!(counter.take().0.is_empty(), "{family}: two failures");
    for record in &failure(3_000) {
        counter.count(record);
    }
    let registered = counter.take().0;
    let [burst] = registered.as_slice() else {
        panic!("{family}: one burst: {}", registered.len());
    };
    assert_eq!(
        (burst.first_unix_ms, burst.last_unix_ms),
        (1_000, 3_000),
        "{family}"
    );
}

// Workflow #387 D1c-H: three separate failures of the same kind (three scheduled runs, each
// committing three records) within the window register a burst at the third failure's first
// record, and the rest of that failure's records do not count again after it. Three whose first
// lies just over the window before the third register none; at exactly the window they do.
#[test]
fn d1ch_three_separate_failures_within_the_window_register_a_burst_and_just_over_do_not() {
    let node = instance();
    let defaults = ladder(serde_json::json!({}));
    let operation_failed = "capture_backend_operation_failed";
    let run_failure = |at_unix_ms: u64| {
        let run = Some(run_id());
        let request = Some(request_id());
        [0, 1, 2].map(|offset| CountedRecord {
            run_id: run,
            request_id: request,
            ..record(node, at_unix_ms + offset, operation_failed)
        })
    };
    let counted = |starts: [u64; 3]| {
        let mut counter = StabilityCounter::default();
        counter.configure(Arc::clone(&defaults));
        for at_unix_ms in starts {
            for record in &run_failure(at_unix_ms) {
                counter.count(record);
            }
        }
        counter
    };
    let mut within = counted([1_000, 2_000, 3_000]);
    let registered = within.take().0;
    let [burst] = registered.as_slice() else {
        panic!("one burst: {}", registered.len());
    };
    assert_eq!(
        (
            burst.count,
            burst.window_ms,
            burst.first_unix_ms,
            burst.last_unix_ms
        ),
        (3, 600_000, 1_000, 3_000)
    );
    // The third failure's later records started no window: two more failures make two.
    for at_unix_ms in [4_000, 5_000] {
        for record in &run_failure(at_unix_ms) {
            within.count(record);
        }
    }
    assert!(within.take().0.is_empty(), "two failures after the burst");
    assert!(
        counted([1_000, 300_000, 601_001]).take().0.is_empty(),
        "the first failure lies just over the window"
    );
    assert_eq!(
        counted([1_000, 300_000, 601_000]).take().0.len(),
        1,
        "the first failure lies at exactly the window"
    );
}

// Workflow #387 D1c-H (B1, the fence's set): while `rules.direct_runs` is `exempt`, the records
// committed while manual work holds the instance's key count for nothing: an application
// command's and an input command's (their `InputLifecycle` claim), a client lease's and a Lab
// operation's. Under `trigger` they count, one failure once: the client lease's failures include
// the fence record a failed lease end writes, which names the instance alone and enters from the
// failure's record. An emulator control command is not manual work: its records count under
// `exempt`.
#[test]
fn d1ch_manual_work_counts_only_under_trigger_and_emulator_control_still_counts() {
    let node = instance();
    let exempt = ladder(serde_json::json!({}));
    let trigger = ladder(serde_json::json!({"rules": {"direct_runs": "trigger"}}));
    // Three failures of one kind of work, 1 s apart, each under its own request; `fenced` adds
    // each failure's fence record.
    let failures = |spellings: &[&'static str], fenced: bool| {
        let mut records = Vec::new();
        for at_unix_ms in [1_000_u64, 2_000, 3_000] {
            let request = Some(request_id());
            let first = records.len();
            for (offset, &spelling) in (0_u64..).zip(spellings) {
                records.push(CountedRecord {
                    request_id: request,
                    ..record(node, at_unix_ms + offset, spelling)
                });
            }
            if fenced {
                let entered = records.get(first).map(|failed| failed.event_id);
                records.push(CountedRecord {
                    entered_event_id: entered,
                    ..record(node, at_unix_ms + 10, "instance_resources_fenced")
                });
            }
        }
        records
    };
    let rows = [
        (
            "an application command",
            ClaimKind::InputLifecycle,
            &["application_backend_operation_failed"],
            false,
        ),
        (
            "an input command",
            ClaimKind::InputLifecycle,
            &["input_backend_operation_failed"],
            false,
        ),
        (
            "a client lease",
            ClaimKind::ClientLease,
            &["capture_backend_operation_failed"],
            true,
        ),
        (
            "a Lab operation",
            ClaimKind::LabOperation,
            &["capture_backend_operation_failed"],
            false,
        ),
    ];
    for (work, holder, spellings, fenced) in rows {
        let records = failures(spellings.as_slice(), fenced);
        assert!(
            held_bursts(Arc::clone(&exempt), node, holder, &records).is_empty(),
            "{work} under exempt"
        );
        let registered = held_bursts(Arc::clone(&trigger), node, holder, &records);
        let [burst] = registered.as_slice() else {
            panic!("{work} under trigger: one burst: {}", registered.len());
        };
        assert_eq!(
            (burst.first_unix_ms, burst.last_unix_ms),
            (1_000, 3_000),
            "{work} under trigger"
        );
    }
    let control = failures(
        ["backend_operation_failed", "emulator_control_failed"].as_slice(),
        false,
    );
    let registered = held_bursts(exempt, node, ClaimKind::EmulatorControl, &control);
    let [burst] = registered.as_slice() else {
        panic!(
            "emulator control under exempt: one burst: {}",
            registered.len()
        );
    };
    assert_eq!(
        (burst.first_unix_ms, burst.last_unix_ms),
        (1_000, 3_000),
        "emulator control under exempt"
    );
}

// Workflow #387 D1c-H (B1): the counter reads the holder kind the scheduler last reported for the
// instance's key. Under `exempt`, two failures while a client lease holds the key count for
// nothing; once the scheduler reports a policy dispatch holding it, the routine claim's failures
// count, and the burst comes at its third failure, spanning only the routine ones.
#[test]
fn d1ch_a_key_holder_change_from_manual_work_to_a_routine_claim_flips_counting() {
    let node = instance();
    let operation_failed = "capture_backend_operation_failed";
    let mut counter = StabilityCounter::default();
    counter.configure(ladder(serde_json::json!({})));
    counter.set_key_holder(node, Some(ClaimKind::ClientLease));
    for at_unix_ms in [1_000, 2_000] {
        counter.count(&record(node, at_unix_ms, operation_failed));
    }
    assert!(counter.take().0.is_empty(), "the client lease's failures");
    counter.set_key_holder(node, Some(ClaimKind::PolicyDispatch));
    for at_unix_ms in [3_000, 4_000] {
        counter.count(&record(node, at_unix_ms, operation_failed));
    }
    assert!(
        counter.take().0.is_empty(),
        "two routine failures, the manual ones not counted"
    );
    counter.count(&record(node, 5_000, operation_failed));
    let registered = counter.take().0;
    let [burst] = registered.as_slice() else {
        panic!("one burst: {}", registered.len());
    };
    assert_eq!(
        (burst.first_unix_ms, burst.last_unix_ms),
        (3_000, 5_000),
        "the burst spans the routine failures alone"
    );
}

// #411 A24 (host key 125, register §1.139 A24-2): a record's time is its producer's, not its
// commit time, so counted records can arrive out of time order: a run's diagnostic stream
// failure is stamped with the stream's start and committed at the run's end. The window counts
// the failures whose times lie within `window_ms` of its latest failure, whatever order their
// records arrived in: the same records in time order and out of it give the same count and the
// same burst (its item, and so its start rung, its first and its last failure). Under the default
// `stability_burst` (three failures within 600 000 ms): three within the window register one
// burst from the earliest to the latest and empty the window; three whose two earlier ones lie
// just over the window before the latest register none and leave the latest alone in it.
#[test]
fn a24_failure_burst_window_does_not_depend_on_arrival_order() {
    let node = instance();
    let defaults = ladder(serde_json::json!({}));
    let start_rung = defaults
        .triggers
        .iter()
        .find(|item| item.id == "stability_burst")
        .expect("the default direction-one item")
        .start_rung;
    // The failures `times` leave in the default item's window, and the bursts they register as
    // (instance, item, start rung, count, window, first, last, code).
    let counted = |times: &[u64]| {
        let mut counter = StabilityCounter::default();
        counter.configure(Arc::clone(&defaults));
        for &at_unix_ms in times {
            counter.count(&record(node, at_unix_ms, OPEN_FAILED));
        }
        let window = counter
            .windows
            .get(&node)
            .and_then(|items| items.get("stability_burst"))
            .map_or(0, VecDeque::len);
        let bursts = counter
            .take()
            .0
            .iter()
            .map(|burst| {
                let item = &burst.config.triggers[burst.item];
                (
                    burst.instance_id,
                    item.id.clone(),
                    item.start_rung,
                    burst.count,
                    burst.window_ms,
                    burst.first_unix_ms,
                    burst.last_unix_ms,
                    burst.failure_code.as_str().to_owned(),
                )
            })
            .collect::<Vec<_>>();
        (window, bursts)
    };

    let within = counted(&[1_000, 200_000, 400_000]);
    assert_eq!(
        within,
        (
            0,
            vec![(
                node,
                "stability_burst".to_owned(),
                start_rung,
                3,
                600_000,
                1_000,
                400_000,
                OPEN_FAILED.to_owned(),
            )]
        ),
        "three failures within the window, in time order"
    );
    for arrival in [[400_000, 1_000, 200_000], [200_000, 400_000, 1_000]] {
        assert_eq!(
            counted(&arrival),
            within,
            "the same failures arrived as {arrival:?}"
        );
    }

    let apart = counted(&[1_000, 2_000, 602_001]);
    assert_eq!(
        apart,
        (1, Vec::new()),
        "the two earlier failures lie just over the window, in time order"
    );
    for arrival in [[602_001, 1_000, 2_000], [2_000, 602_001, 1_000]] {
        assert_eq!(
            counted(&arrival),
            apart,
            "the same failures arrived as {arrival:?}"
        );
    }
}

// Workflow #469 D4a (0.12.62; register §1.400; the owner's approval on board #469): `device_locked`
// is of the ladder class `planned_stop`, as the host's three other holds of a handset's start gate
// are, and the ladder does with it what it did: a rung whose entry it holds is skipped
// `device_not_ready` as theirs is (the skip reads the code), no trigger item of the defaults matches
// it at any stage, and three of its warnings on one instance within the window register no burst.
#[test]
fn d4a_a_locked_device_still_skips_its_rung_device_not_ready_and_starts_no_ladder() {
    use actingcommand_contract::outcome::LadderClass;

    let locked = actingcommand_device::codes::DeviceStateCode::DeviceLocked.as_str();
    for hold in [
        locked,
        crate::codes::DeviceStateHostCode::ThermalHold.as_str(),
        crate::codes::DeviceStateHostCode::BatteryLow.as_str(),
        crate::codes::DeviceStateHostCode::InUse.as_str(),
    ] {
        assert_eq!(
            ladder_class_of(hold),
            Some(LadderClass::PlannedStop),
            "{hold}"
        );
        assert_eq!(
            recovery_entry_skip(hold),
            Some(RecoveryRungSkipReason::DeviceNotReady),
            "{hold}"
        );
    }
    let defaults = ladder(serde_json::json!({}));
    // Every stage of the seven, the recovery preparation's, the resource fence's and a drill's
    // included.
    for stage in RecoveryTriggerStage::ALL {
        assert_eq!(
            defaults.classify(stage, locked),
            TriggerVerdict::Unmatched,
            "{stage:?}"
        );
    }
    let node = instance();
    let three = [1_000, 2_000, 3_000].map(|at_unix_ms| CountedRecord {
        severity: EventSeverity::Warning,
        ..record(node, at_unix_ms, locked)
    });
    assert!(bursts(defaults, &three).is_empty(), "three locked warnings");
}

// Workflow #515 NO-WAKE: `device_asleep`, a handset's start gate held by a screen that waits for a
// person to wake it (`device_state.screen_asleep` `wait`), is of the ladder class `planned_stop`
// as `device_locked` is, and the ladder does with it what it does with `device_locked`: a rung
// whose entry it holds is skipped `device_not_ready`, and no trigger item of the defaults matches
// it at any stage.
#[test]
fn no_wake_an_asleep_device_skips_its_rung_device_not_ready_and_starts_no_ladder() {
    use actingcommand_contract::outcome::LadderClass;

    let asleep = actingcommand_device::codes::DeviceStateCode::DeviceAsleep.as_str();
    assert_eq!(ladder_class_of(asleep), Some(LadderClass::PlannedStop));
    assert_eq!(
        recovery_entry_skip(asleep),
        Some(RecoveryRungSkipReason::DeviceNotReady)
    );
    let defaults = ladder(serde_json::json!({}));
    for stage in RecoveryTriggerStage::ALL {
        assert_eq!(
            defaults.classify(stage, asleep),
            TriggerVerdict::Unmatched,
            "{stage:?}"
        );
    }
}

// Workflow #469 D4b (0.12.63; register §1.401; the owner's approval on board #469): a vision
// provider failure met while the kernel evaluates a guard, a `when` or an expected identity now
// ends its run with `contained_task_vision_provider_failed` (as one met at a page evaluation
// does), of the ladder class `environment_fault`. Under the defaults no item matches it at the task
// stage, so its failed run starts no ladder at once, and the default `stability_burst` counts it:
// three such failed runs on one instance within the window register one burst. The two codes such
// a failure ended with before, which a real evaluation error still ends with
// (`contained_task_guard_evaluation_failed`, `contained_task_recognition_failed`, class
// `pack_logic_mismatch`), start a ladder at once by `pack_logic` and register no burst.
#[test]
fn d4b_a_vision_provider_failure_counts_toward_the_burst_and_starts_no_ladder_at_once() {
    use actingcommand_contract::codes::SharedCode;
    use actingcommand_contract::outcome::LadderClass;
    use actingcommand_execution_kernel::ExecutionKernelCode;

    let provider = ExecutionKernelCode::ContainedTaskVisionProviderFailed.as_str();
    let defaults = ladder(serde_json::json!({}));
    let node = instance();
    let three = |spelling: &'static str| {
        [1_000, 2_000, 3_000].map(|at_unix_ms| record(node, at_unix_ms, spelling))
    };
    assert_eq!(
        ladder_class_of(provider),
        Some(LadderClass::EnvironmentFault)
    );
    assert_eq!(
        defaults.classify(RecoveryTriggerStage::Task, provider),
        TriggerVerdict::Unmatched,
        "no ladder at once"
    );
    match defaults.classify(RecoveryTriggerStage::StabilityWarnings, provider) {
        TriggerVerdict::Matched { item, by } => {
            assert_eq!(item.id, "stability_burst");
            assert_eq!(by, MatchedBy::Class(LadderClass::EnvironmentFault));
        }
        other => panic!("no burst item counts the provider failure: {other:?}"),
    }
    let counted = bursts(Arc::clone(&defaults), &three(provider));
    let [burst] = counted.as_slice() else {
        panic!("one burst: {}", counted.len());
    };
    assert_eq!(burst.instance_id, node);
    assert_eq!(burst.config.triggers[burst.item].id, "stability_burst");
    for evaluation in [
        SharedCode::ContainedTaskGuardEvaluationFailed.as_str(),
        SharedCode::ContainedTaskRecognitionFailed.as_str(),
    ] {
        match defaults.classify(RecoveryTriggerStage::Task, evaluation) {
            TriggerVerdict::Matched { item, by } => {
                assert_eq!(item.id, "pack_logic", "{evaluation}");
                assert_eq!(
                    by,
                    MatchedBy::Class(LadderClass::PackLogicMismatch),
                    "{evaluation}"
                );
            }
            other => panic!("{evaluation} does not reach pack_logic: {other:?}"),
        }
        assert!(
            bursts(Arc::clone(&defaults), &three(evaluation)).is_empty(),
            "{evaluation} registered a burst"
        );
    }
}

// FG-LOST (the coordinator's ruling of 12-11, G2 and G3; contracts/emulator-control.md,
// "Triggers"): the shipped item `foreground_lost` stands before `stability_burst` and takes
// `application_foreground_unknown` by its code alone at the stage `stability_warnings`: three
// failures of one instance within 1 800 000 ms, the climb from rung 2. Direction ① counts the
// code's records whoever wrote them (the switch's lost read since FG-LOST, the idle check's, an
// external step's; until 0.12.185 the foreground gate's refusal of an input too). Three such
// failures twelve minutes apart, each a request of its own, register one burst of
// the item with its count, window, start rung and code; two register none; and a capture backend's
// open failure, of the same class `environment_fault`, still goes to `stability_burst` by its
// class (D4b's vision provider failure is pinned above).
#[test]
fn fg_lost_t3_the_foreground_code_goes_to_foreground_lost_by_code_before_stability_burst() {
    use actingcommand_contract::outcome::LadderClass;

    let foreground = HostCode::ApplicationForegroundUnknown.as_str();
    let defaults = ladder(serde_json::json!({}));
    assert_eq!(
        ladder_class_of(foreground),
        Some(LadderClass::EnvironmentFault)
    );
    let position = |id: &str| {
        defaults
            .triggers
            .iter()
            .position(|item| item.id == id)
            .unwrap_or_else(|| panic!("the shipped item {id}"))
    };
    assert!(
        position("foreground_lost") < position("stability_burst"),
        "foreground_lost stands before stability_burst"
    );
    match defaults.classify(RecoveryTriggerStage::StabilityWarnings, foreground) {
        TriggerVerdict::Matched { item, by } => {
            assert_eq!(item.id, "foreground_lost");
            assert_eq!(by, MatchedBy::Code);
            assert_eq!(item.start_rung, 2);
            assert_eq!(
                item.burst.map(|burst| (burst.count, burst.window_ms)),
                Some((3, 1_800_000))
            );
        }
        other => panic!("no burst item counts the foreground code: {other:?}"),
    }
    let node = instance();
    let refusals = |times: &[u64]| {
        times
            .iter()
            .map(|at_unix_ms| CountedRecord {
                request_id: Some(request_id()),
                ..record(node, *at_unix_ms, foreground)
            })
            .collect::<Vec<_>>()
    };
    let counted = bursts(
        Arc::clone(&defaults),
        &refusals(&[1_000, 721_000, 1_441_000]),
    );
    let [burst] = counted.as_slice() else {
        panic!("one burst: {}", counted.len());
    };
    let item = &burst.config.triggers[burst.item];
    assert_eq!(
        (
            burst.instance_id,
            item.id.as_str(),
            item.start_rung,
            burst.count,
            burst.window_ms,
            burst.first_unix_ms,
            burst.last_unix_ms,
            burst.failure_code.as_str(),
        ),
        (
            node,
            "foreground_lost",
            2,
            3,
            1_800_000,
            1_000,
            1_441_000,
            foreground
        )
    );
    assert!(
        bursts(Arc::clone(&defaults), &refusals(&[1_000, 721_000])).is_empty(),
        "two register none"
    );
    match defaults.classify(RecoveryTriggerStage::StabilityWarnings, OPEN_FAILED) {
        TriggerVerdict::Matched { item, by } => {
            assert_eq!(item.id, "stability_burst");
            assert_eq!(by, MatchedBy::Class(LadderClass::EnvironmentFault));
        }
        other => panic!("{OPEN_FAILED} reaches no burst item: {other:?}"),
    }
}

// LADDER-RENEW (`contracts/runtime-outcomes.md`, "Failure scope"): what a failed renewal of a
// ladder's key is to its climb (`ladder_renewal_refusal`). Each refusal the scheduler counts among
// its failures of the whole keeps its code, operation, state and record, and is neither fatal nor
// the Runtime's any more. The renewal's failures that are not the scheduler's, the ledger's, a
// clock's and a shared lock's, come out as they went in: fatal, poisoning and `Global`.
#[test]
fn ladder_renew_5_only_the_schedulers_refusals_concern_the_climb_alone() {
    let recorded = TerminalEvent {
        sequence: 1,
        event_id: event_id(),
    };
    for refusal in [
        SchedulerError::InvalidConfig,
        SchedulerError::InvalidConnection,
        SchedulerError::IdentifierIssuance,
        SchedulerError::ExpiryOverflow,
        SchedulerError::QueueSequenceOverflow,
        SchedulerError::StepSequenceOverflow,
    ] {
        let met = RuntimeHostError::scheduler(HostLocation::RenewHeldLease, &refusal);
        assert!(met.halts_runtime(), "{refusal:?} is Global as it is met");
        let refused = ladder_renewal_refusal(RequestFailure::poison(met, Some(recorded)));
        assert_eq!(
            (
                refused.error.code(),
                refused.error.operation(),
                refused.state,
                refused.terminal,
            ),
            (
                refusal.code().as_str(),
                HostLocation::RenewHeldLease.as_str(),
                RuntimeReceiptState::Failed,
                Some(recorded),
            )
        );
        assert!(!refused.poison_runtime, "{refusal:?}");
        assert!(!refused.error.is_fatal(), "{refusal:?}");
        assert!(!refused.error.halts_runtime(), "{refusal:?}");
    }
    let clock = RuntimeHostError::fatal(
        HostCode::MonotonicClockRegressed,
        HostLocation::ReadRuntimeClock,
        RuntimeErrorCode::RuntimeHalted,
    );
    for (met, terminal) in [
        (ledger_error(HostLocation::AppendCriticalOutcome), None),
        (clock, Some(recorded)),
        (
            lock_poison_error(HostLocation::RenewHeldLease),
            Some(recorded),
        ),
    ] {
        let (code, operation) = (met.code(), met.operation());
        let kept = ladder_renewal_refusal(RequestFailure::poison(met, terminal));
        assert_eq!(
            (kept.error.code(), kept.error.operation(), kept.terminal),
            (code, operation, terminal)
        );
        assert!(kept.poison_runtime, "{code}");
        assert!(kept.error.is_fatal(), "{code}");
        assert!(kept.error.halts_runtime(), "{code}");
    }
}

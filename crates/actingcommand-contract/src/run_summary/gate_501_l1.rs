// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #501 L-1 (ledger revision 14; the coordinator's rulings of 12-14 on external
//! execution, LD3): a run is tagged by no record of its own; the run fold collects the tags its
//! external steps' starts carry into one list, sorted and without repeats, which its brief status
//! carries as `external`. The required state:
//! - a native run has none, and its brief status encodes with no `external` member;
//! - one external step gives its tag, and the status round-trips with it;
//! - two different tags are listed sorted by runner, then by access, whatever order they came in;
//! - a tag repeated on two steps and every fact fed twice count once, and in every order of the
//!   facts the fold is one fold.

use super::*;
use crate::ExternalDeviceAccess;
use serde_json::json;

fn id<T: serde::de::DeserializeOwned>(prefix: &str, n: u64) -> T {
    serde_json::from_value(json!(format!("{prefix}{n:032x}"))).expect("typed id")
}

/// The links of every fact of the one test run.
fn links() -> EventLinks {
    serde_json::from_value(json!({
        "request_id": format!("request_{:032x}", 1),
        "instance_id": format!("instance_{:032x}", 7),
        "correlation_id": format!("correlation_{:032x}", 1),
        "task_id": format!("task_{:032x}", 1),
        "run_id": format!("run_{:032x}", 1),
    }))
    .expect("event links")
}

/// One recorded semantic fact of the test run, owned.
struct Recorded {
    sequence: u64,
    event_type: EventType,
    links: EventLinks,
    semantic: TaskSemanticFact,
}

impl Recorded {
    fn fact(&self) -> RunFact<'_> {
        RunFact {
            sequence: self.sequence,
            event_id: id("evt_", self.sequence),
            timestamp_unix_ms: 1_800_000_000_000 + self.sequence,
            event_type: self.event_type,
            source: EventSource::Runtime,
            links: &self.links,
            semantic: Some(&self.semantic),
        }
    }
}

fn tag(runner: &str, device_access: ExternalDeviceAccess) -> ExternalRunnerTag {
    ExternalRunnerTag {
        runner: runner.to_owned(),
        device_access,
    }
}

fn admitted(sequence: u64) -> Recorded {
    Recorded {
        sequence,
        event_type: EventType::TaskRequested,
        links: links(),
        semantic: TaskSemanticFact::PackageAdmitted {
            package_label: "neutral.package".to_owned(),
            task_label: "neutral.task".to_owned(),
            response_deadline_monotonic_ms: None,
            content_hash: None,
            variables: None,
        },
    }
}

/// Step `step_index`'s start, recorded at `sequence`, by `external` or natively.
fn started(sequence: u64, step_index: u32, external: Option<ExternalRunnerTag>) -> Recorded {
    Recorded {
        sequence,
        event_type: EventType::TaskStepStarted,
        links: links(),
        semantic: TaskSemanticFact::StepStarted {
            step_index,
            operation_label: format!("neutral.step.{step_index}"),
            from_page: "neutral/map".to_owned(),
            phase: None,
            external,
        },
    }
}

fn fold_in(order: &[&Recorded]) -> RunFold {
    let mut fold = RunFold::new();
    for recorded in order {
        fold.fold(recorded.fact());
    }
    fold
}

fn brief(fold: &RunFold) -> RunBriefStatus {
    fold.brief(
        id("request_", 1),
        100,
        RunReads {
            restarted_after_first_fact: false,
            restarted_after_admission: false,
            lease_terminal: None,
        },
    )
    .expect("one run's facts")
}

/// Every order of `facts` from `from` on, each handed to `visit` (by swapping, recursively).
fn every_order<'a>(
    facts: &mut [&'a Recorded],
    from: usize,
    visit: &mut impl FnMut(&[&'a Recorded]),
) {
    if from == facts.len() {
        visit(facts);
        return;
    }
    for index in from..facts.len() {
        facts.swap(from, index);
        every_order(facts, from + 1, visit);
        facts.swap(from, index);
    }
}

#[test]
fn l1_fold_a_native_run_has_no_tags_and_its_status_encodes_without_them() {
    let facts = [admitted(1), started(2, 0, None), started(3, 1, None)];
    let status = brief(&fold_in(&facts.iter().collect::<Vec<_>>()));
    assert!(status.external.is_empty(), "{:?}", status.external);
    let encoded = serde_json::to_value(&status).expect("the status encodes");
    assert!(encoded.get("external").is_none(), "{encoded}");
}

#[test]
fn l1_fold_one_external_step_gives_its_tag() {
    let lent = tag("runner_a", ExternalDeviceAccess::Lent);
    let facts = [
        admitted(1),
        started(2, 0, None),
        started(3, 1, Some(lent.clone())),
    ];
    let status = brief(&fold_in(&facts.iter().collect::<Vec<_>>()));
    assert_eq!(status.external, [lent]);
    let encoded = serde_json::to_value(&status).expect("the status encodes");
    assert_eq!(
        encoded.get("external"),
        Some(&json!([{"runner": "runner_a", "device_access": "lent"}])),
        "{encoded}"
    );
    let decoded: RunBriefStatus =
        serde_json::from_value(encoded).expect("the status decodes with its tags");
    assert_eq!(decoded, status);
}

#[test]
fn l1_fold_two_different_tags_are_listed_sorted() {
    let facts = [
        admitted(1),
        started(2, 0, Some(tag("runner_b", ExternalDeviceAccess::Lent))),
        started(3, 1, Some(tag("runner_a", ExternalDeviceAccess::Proxy))),
        started(4, 2, Some(tag("runner_a", ExternalDeviceAccess::Lent))),
    ];
    let status = brief(&fold_in(&facts.iter().collect::<Vec<_>>()));
    assert_eq!(
        status.external,
        [
            tag("runner_a", ExternalDeviceAccess::Lent),
            tag("runner_a", ExternalDeviceAccess::Proxy),
            tag("runner_b", ExternalDeviceAccess::Lent),
        ]
    );
}

#[test]
fn l1_fold_a_repeated_tag_counts_once_in_every_order() {
    let first = tag("runner_a", ExternalDeviceAccess::Lent);
    let second = tag("runner_b", ExternalDeviceAccess::Lent);
    let facts = [
        admitted(1),
        started(2, 0, Some(first.clone())),
        started(3, 1, Some(first.clone())),
        started(4, 2, Some(second.clone())),
        started(5, 3, None),
    ];
    let reference = fold_in(&facts.iter().collect::<Vec<_>>());
    assert_eq!(brief(&reference).external, [first, second]);
    let mut order = facts.iter().collect::<Vec<_>>();
    let mut orders = 0_usize;
    every_order(&mut order, 0, &mut |shuffled| {
        let twice = shuffled
            .iter()
            .chain(shuffled.iter().rev())
            .copied()
            .collect::<Vec<_>>();
        let fold = fold_in(&twice);
        assert_eq!(fold, reference);
        assert_eq!(brief(&fold), brief(&reference));
        orders += 1;
    });
    assert_eq!(orders, 120);
}

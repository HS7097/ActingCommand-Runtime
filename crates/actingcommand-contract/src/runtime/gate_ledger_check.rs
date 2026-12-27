// SPDX-License-Identifier: AGPL-3.0-only

// How far the ledger's background check is, in the performance status (since 0.12.196,
// `runtime-client` 43; contracts/performance-control.md, "Status read"): the request member
// `PerformanceStatus.with_ledger_check` and the answer member `ledger_check`.
// - k1: a request that does not ask is byte for byte the one of revision 41, and a reader of revision
//   41 passes over the member of one that does.
// - k2: an answer without the member is the one of revision 41; one with it round-trips, and holds
//   together only with exactly one of its two times, or with none while the check looks for its newest
//   record (`searching`), and no more records read than there are.

use super::*;
use crate::{PerformanceMonitorHealth, PerformancePacingMode, PerformancePacingStage};
use serde_json::json;

/// The request kind as revision 41 declared it: a unit variant of the internally tagged enum.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum RevisionFortyOne {
    PerformanceStatus,
}

#[test]
fn ledger_check_k1_a_request_that_does_not_ask_is_revision_41s_and_one_that_does_is_read_as_it() {
    let plain = RuntimeOperation::performance_status();
    assert_eq!(
        serde_json::to_vec(&plain).expect("the request's bytes"),
        br#"{"operation":"performance_status"}"#
    );
    let asking = RuntimeOperation::performance_status_with_ledger_check();
    let wire = serde_json::to_value(&asking).expect("JSON");
    assert_eq!(
        wire,
        json!({"operation": "performance_status", "with_ledger_check": true})
    );
    assert!(
        serde_json::from_value::<RuntimeOperation>(wire.clone()).expect("the request reads back")
            == asking
    );
    assert_eq!(
        serde_json::from_value::<RevisionFortyOne>(wire).expect("revision 41 reads it"),
        RevisionFortyOne::PerformanceStatus,
        "the member is passed over"
    );
}

fn view() -> PerformanceViewStatus {
    PerformanceViewStatus {
        pacing_stage: PerformancePacingStage::S0,
        share_milli: 1_000,
        dwell_24h: PerformanceStageDwell::default(),
        dwell_total: PerformanceStageDwell::default(),
        stops_24h: 0,
        stops_total: 0,
    }
}

fn status(ledger_check: Option<LedgerCheckStatus>) -> RuntimePerformanceStatus {
    RuntimePerformanceStatus {
        observed_at_unix_ms: 1,
        pacing_mode: PerformancePacingMode::Observe,
        pacing_phase: None,
        learning: false,
        monitor_health: PerformanceMonitorHealth::Healthy,
        host: RuntimePerformanceHostStatus {
            host_responsiveness_bp: None,
            responsiveness_bp: 10_000,
            pacing_stage: PerformancePacingStage::S0,
            factor_milli: 1_000,
            learning_view: view(),
            learning_view_allowed: 0,
            normal_view: view(),
            normal_view_allowed: 0,
            effective_stage: PerformancePacingStage::S0,
            effective_factor_milli: 1_000,
        },
        instances: Vec::new(),
        warnings: Vec::new(),
        ledger_read_pages: None,
        ledger_check,
        memory: None,
        vision: Vec::new(),
    }
}

#[test]
fn ledger_check_k2_the_answer_carries_it_only_when_it_is_there_and_it_holds_together() {
    let without = serde_json::to_value(status(None)).expect("JSON");
    assert_eq!(without.get("ledger_check"), None, "revision 41's answer");

    let check = LedgerCheckStatus {
        checked_at_unix_ms: None,
        unchecked_since_unix_ms: Some(10),
        phase: LedgerCheckPhase::WholeFile,
        rows_checked: 7,
        rows_total: 7,
        interrupted: Some(LedgerCheckInterrupted {
            at_unix_ms: 20,
            by: LedgerCheckInterruption::LogOverLimit,
        }),
    };
    let answer = status(Some(check));
    answer.validate().expect("it holds together");
    let wire = serde_json::to_value(&answer).expect("JSON");
    assert_eq!(
        wire.get("ledger_check"),
        Some(&json!({
            "unchecked_since_unix_ms": 10,
            "phase": "whole_file",
            "rows_checked": 7,
            "rows_total": 7,
            "interrupted": {"at_unix_ms": 20, "by": "log_over_limit"}
        }))
    );
    let read: RuntimePerformanceStatus =
        serde_json::from_value(wire).expect("the answer reads back");
    assert_eq!(read, answer);

    // While it looks for where the check before it stood, it knows neither time.
    let searching = LedgerCheckStatus {
        unchecked_since_unix_ms: None,
        phase: LedgerCheckPhase::Searching,
        rows_checked: 0,
        interrupted: None,
        ..check
    };
    let answer = status(Some(searching));
    answer.validate().expect("it holds together");
    let wire = serde_json::to_value(&answer).expect("JSON");
    assert_eq!(
        wire.get("ledger_check"),
        Some(&json!({"phase": "searching", "rows_checked": 0, "rows_total": 7}))
    );

    for (case, broken) in [
        (
            "both times",
            LedgerCheckStatus {
                checked_at_unix_ms: Some(10),
                ..check
            },
        ),
        (
            "neither time",
            LedgerCheckStatus {
                unchecked_since_unix_ms: None,
                ..check
            },
        ),
        (
            "a time while it searches",
            LedgerCheckStatus {
                unchecked_since_unix_ms: Some(10),
                ..searching
            },
        ),
        (
            "more records read than there are",
            LedgerCheckStatus {
                rows_checked: 8,
                ..check
            },
        ),
    ] {
        assert!(status(Some(broken)).validate().is_err(), "{case}");
    }
}

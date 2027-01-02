// SPDX-License-Identifier: AGPL-3.0-only

// How long a start took, stage by stage and instance by instance, in the start report (Workflow
// #374, since 0.12.205, `runtime-client` 55; contracts/runtime-interface.md, `StartReport`): the
// request member `StartReport.with_timings` and the answer member `timings`.
// - k1: a request that does not ask is byte for byte the one of every revision before, and a
//   reader of those passes over the member of one that does.
// - k2: an answer without the member is the one of every revision before; one with it round-trips,
//   its stages that did not end left out, and holds together only when its total is its stages' sum
//   and each instance has one row under a valid alias.

use super::*;
use serde_json::{Value, json};

/// The request kind as every revision below 55 declares it: a unit variant of the internally
/// tagged enum.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum Below55 {
    StartReport,
}

#[test]
fn start_timings_k1_a_request_that_does_not_ask_keeps_its_bytes_and_one_that_does_is_read_as_it() {
    let plain = RuntimeOperation::start_report();
    assert_eq!(
        serde_json::to_vec(&plain).expect("the request's bytes"),
        br#"{"operation":"start_report"}"#
    );
    assert!(
        serde_json::from_str::<RuntimeOperation>(r#"{"operation":"start_report"}"#)
            .expect("an earlier client's request")
            == plain
    );
    let asking = RuntimeOperation::start_report_with_timings();
    let wire = serde_json::to_value(&asking).expect("JSON");
    assert_eq!(
        wire,
        json!({"operation": "start_report", "with_timings": true})
    );
    assert!(
        serde_json::from_value::<RuntimeOperation>(wire.clone()).expect("the request reads back")
            == asking
    );
    assert_eq!(
        serde_json::from_value::<Below55>(wire).expect("an earlier Runtime reads it"),
        Below55::StartReport,
        "the member is passed over"
    );
}

/// A report as every revision below 55 writes it.
fn below_55() -> Value {
    let owner_epoch = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_owner_epoch()
        .expect("owner epoch")
        .transport();
    json!({
        "owner_epoch": owner_epoch,
        "started_at_unix_ms": 1,
        "open": {
            "phases": {"sql_read_ms": 0, "verify_ms": 0, "material_ms": 0, "restore_ms": 0,
                       "meta_ms": 0, "tail_ms": 0, "index_ms": 0, "import_ms": 0},
            "sum_ms": 0, "deadline_ms": 120_000, "slow": false
        },
        "pauses_restored": 0,
        "instructions_restored": 0
    })
}

#[test]
fn start_timings_k2_the_answer_carries_them_only_when_they_are_there_and_they_hold_together() {
    let wire = below_55();
    let mut report: RuntimeStartReport =
        serde_json::from_value(wire.clone()).expect("an earlier Runtime's report");
    assert_eq!(report.timings, None);
    report.validate().expect("valid");
    assert_eq!(
        serde_json::to_string(&report).expect("the report's bytes"),
        serde_json::to_string(&wire).expect("the earlier bytes"),
        "a report without timings is the one of before"
    );

    let row = |alias: &str, elapsed_ms| StartReportSelfcheck {
        instance_alias: alias.to_owned(),
        elapsed_ms,
    };
    let timings = StartReportTimings {
        stages: StartReportStages {
            owner_ms: Some(3),
            provider_ms: Some(20),
            instances_ms: Some(40),
            ..StartReportStages::default()
        },
        total_ms: 63,
        selfchecks: vec![row("neutral.a", 30), row("neutral.b", 9)],
    };
    report.timings = Some(timings.clone());
    report.validate().expect("valid");
    let asked = serde_json::to_value(&report).expect("JSON");
    assert_eq!(
        asked["timings"],
        json!({
            "stages": {"owner_ms": 3, "provider_ms": 20, "instances_ms": 40},
            "total_ms": 63,
            "selfchecks": [
                {"instance_alias": "neutral.a", "elapsed_ms": 30},
                {"instance_alias": "neutral.b", "elapsed_ms": 9},
            ],
        })
    );
    assert_eq!(
        serde_json::from_value::<RuntimeStartReport>(asked).expect("the report reads back"),
        report
    );

    for (case, broken) in [
        (
            "a total that is not the stages' sum",
            StartReportTimings {
                total_ms: 64,
                ..timings.clone()
            },
        ),
        (
            "an instance twice",
            StartReportTimings {
                selfchecks: vec![row("neutral.a", 30), row("neutral.a", 9)],
                ..timings.clone()
            },
        ),
        (
            "an alias that is none",
            StartReportTimings {
                selfchecks: vec![row("", 30)],
                ..timings
            },
        ),
    ] {
        report.timings = Some(broken);
        assert!(report.validate().is_err(), "{case}");
    }
}

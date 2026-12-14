// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #501 L-1 (ledger revision 14; the coordinator's rulings of 12-14 on external
//! execution, LD3; `contracts/lab-operations.json`, the notes of `runs`, `run show` and `run
//! evidence`): the three exits that show which runs and steps an external runner performed. On
//! made-up runs and records; no Runtime, no clock, no file.
//!
//! - `l1_runs_a_tagged_run_lists_its_tags_after_origin_and_a_native_row_is_unchanged`: a run row
//!   carries `external`, the run's tags in order, right after `origin`, and no probe summary even
//!   when the run's status holds one; a native run's row holds exactly the members it held
//!   before.
//! - `l1_run_show_a_tagged_run_carries_its_tags_and_a_native_answer_is_unchanged`: the answer of
//!   `run show` carries the same list and the probe summaries of the run's status as they are; a
//!   native run's answer has neither and its bytes are the ones it had.
//! - `l1_run_evidence_an_external_step_carries_its_tag_and_probe_in_all_three_rows`: from a run's
//!   records, an external step's whole, referenced and summary rows carry its tag right after
//!   `page`, then the probe summary its effect recorded, as recorded; an external step whose probe
//!   was off carries the tag alone; a native step's rows carry none, its whole row byte for byte
//!   as before.
//!
//! The probe summary is the coordinator's addition of 12-14 (`external_result.probe`).

use crate::gate_482_6a::ended_run;
use crate::run_evidence::{self, Omit};
use crate::{run_list, run_show};
use actingcommand_contract::{
    AuditInput, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventSeverity, EventSource,
    ExternalDeviceAccess, ExternalHandshake, ExternalHashCheck, ExternalProbeLevel,
    ExternalProbeSummary, ExternalRunnerTag, ExternalStepResult, IdentifierIssuer, OriginModule,
    ProjectedEvent, ProjectionPayload, SanitizationError, SecretField, SecretFingerprinter,
    Sha256Fingerprint, TaskOutcome, TaskPayloadDraft, TaskSemanticFact,
};
use actingcommand_runtime_client::{ContainedRunStatus, ExternalStepProbe, ListedContainedRun};
use serde_json::{Value, json};

/// The first record's time, 2100-01-01; one record a second from there on.
const START_UNIX_MS: u64 = 4_102_444_800_000;

fn tag(runner: &str, device_access: ExternalDeviceAccess) -> ExternalRunnerTag {
    ExternalRunnerTag {
        runner: runner.to_owned(),
        device_access,
    }
}

/// A probe at the level `frames` that dropped two of what it received.
fn summary() -> ExternalProbeSummary {
    ExternalProbeSummary {
        level: ExternalProbeLevel::Frames,
        events: 18,
        event_bytes: 4_608,
        frames: 3,
        frame_bytes: 2_764_800,
        complete: false,
        dropped: 2,
        events_artifact_id: None,
    }
}

/// [`summary`] as the ledger spells it.
fn spelled_summary() -> Value {
    json!({
        "level": "frames",
        "events": 18,
        "event_bytes": 4_608,
        "frames": 3,
        "frame_bytes": 2_764_800,
        "complete": false,
        "dropped": 2,
    })
}

/// The members of `value`, an object, in order.
fn members(value: &Value) -> Vec<&str> {
    value
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect()
}

/// `run show`'s made-up ended run, with `external`.
fn run_status(external: Vec<ExternalRunnerTag>) -> ContainedRunStatus {
    ContainedRunStatus {
        external,
        ..ended_run()
    }
}

fn listed(status: ContainedRunStatus) -> ListedContainedRun {
    ListedContainedRun {
        status,
        catalog_task_id: None,
        order_sequence: 2,
        first_fact_unix_ms: START_UNIX_MS,
        terminal_unix_ms: Some(START_UNIX_MS + 9_000),
    }
}

#[test]
fn l1_runs_a_tagged_run_lists_its_tags_after_origin_and_a_native_row_is_unchanged() {
    let native = run_list::row(&listed(run_status(Vec::new())), None);
    assert_eq!(
        members(&native),
        [
            "request_id",
            "dispatch",
            "origin",
            "state",
            "admitted_at_unix_ms",
            "ended_at_unix_ms",
            "duration_ms",
        ],
        "{native}"
    );

    let tags = vec![
        tag("runner_a", ExternalDeviceAccess::Lent),
        tag("runner_b", ExternalDeviceAccess::Proxy),
    ];
    let tagged = run_list::row(
        &listed(ContainedRunStatus {
            external_probes: vec![ExternalStepProbe {
                step_index: 0,
                probe: summary(),
            }],
            ..run_status(tags)
        }),
        None,
    );
    assert_eq!(
        members(&tagged),
        [
            "request_id",
            "dispatch",
            "origin",
            "external",
            "state",
            "admitted_at_unix_ms",
            "ended_at_unix_ms",
            "duration_ms",
        ],
        "{tagged}"
    );
    assert_eq!(
        tagged["external"],
        json!([
            {"runner": "runner_a", "device_access": "lent"},
            {"runner": "runner_b", "device_access": "proxy"},
        ])
    );
    let mut without = tagged;
    without
        .as_object_mut()
        .expect("an object")
        .shift_remove("external");
    assert_eq!(without.to_string(), native.to_string());
}

#[test]
fn l1_run_show_a_tagged_run_carries_its_tags_and_a_native_answer_is_unchanged() {
    let native = run_show::answer(&run_status(Vec::new()));
    assert!(native.get("external").is_none(), "{native}");
    assert_eq!(
        native.to_string(),
        run_show::answer(&ended_run()).to_string()
    );

    let tagged = run_show::answer(&ContainedRunStatus {
        external_probes: vec![ExternalStepProbe {
            step_index: 2,
            probe: summary(),
        }],
        ..run_status(vec![tag("runner_a", ExternalDeviceAccess::Lent)])
    });
    assert_eq!(
        tagged["external"],
        json!([{"runner": "runner_a", "device_access": "lent"}]),
        "{tagged}"
    );
    assert_eq!(
        tagged["external_probes"],
        json!([{"step_index": 2, "probe": spelled_summary()}]),
        "{tagged}"
    );
    let mut without = tagged;
    let answer = without.as_object_mut().expect("an object");
    answer.shift_remove("external");
    answer.shift_remove("external_probes");
    assert_eq!(without.to_string(), native.to_string());
}

struct NoSecrets;

impl SecretFingerprinter for NoSecrets {
    fn fingerprint(
        &self,
        _field: SecretField,
        _original: &str,
    ) -> Result<Sha256Fingerprint, SanitizationError> {
        panic!("the made-up records hold no secret")
    }
}

/// A made-up run's records, as a forensic read projects them.
struct Records {
    issuer: IdentifierIssuer,
    links: EventLinksDraft,
    events: Vec<ProjectedEvent>,
}

impl Records {
    fn new() -> Self {
        let issuer = IdentifierIssuer::new().expect("identifier issuer");
        let links = EventLinksDraft::default()
            .with_instance_id(issuer.mint_instance_id().expect("instance id"))
            .with_request_id(issuer.mint_request_id().expect("request id"))
            .with_correlation_id(issuer.mint_correlation_id().expect("correlation id"))
            .with_task_id(issuer.mint_task_id().expect("task id"))
            .with_run_id(issuer.mint_run_id().expect("run id"));
        Self {
            issuer,
            links,
            events: Vec::new(),
        }
    }

    /// The run's next record, `fact`, at the next sequence.
    fn fact(&mut self, fact: TaskSemanticFact) {
        let sequence = u64::try_from(self.events.len()).expect("a record count") + 1;
        let sanitized = EventDraft::new(
            self.issuer.mint_event_id().expect("event id"),
            START_UNIX_MS + sequence * 1_000,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            self.links.clone(),
            TaskPayloadDraft::semantic(fact, AuditInput::new()).into(),
        )
        .sanitize(&NoSecrets)
        .expect("sanitize a made-up record");
        self.events.push(ProjectedEvent {
            views: Vec::new(),
            artifact_evictions: Vec::new(),
            schema_version: sanitized.schema_version().to_owned(),
            sequence,
            event_id: *sanitized.event_id(),
            timestamp_unix_ms: sanitized.timestamp_unix_ms(),
            event_type: sanitized.event_type(),
            severity: sanitized.severity(),
            sensitivity: sanitized.sensitivity(),
            origin: sanitized.origin().clone(),
            links: sanitized.links().clone(),
            payload_schema: sanitized.payload_schema().to_owned(),
            payload: ProjectionPayload::Full(Box::new(sanitized.payload().clone())),
            artifacts: Vec::new(),
        });
    }

    /// Step `step_index` from `page` to `next`, by `external` or natively, its effect recorded
    /// between its start and its finish: an external step's with its program's result, which
    /// holds `probe`.
    fn step(
        &mut self,
        step_index: u32,
        page: &str,
        next: &str,
        external: Option<ExternalRunnerTag>,
        probe: Option<ExternalProbeSummary>,
    ) {
        let operation_label = format!("neutral.step.{step_index}");
        let external_result = external.is_some().then(|| {
            Box::new(ExternalStepResult {
                exit_code: 0,
                duration_ms: 95_000,
                output: None,
                handshake: ExternalHandshake {
                    adapter_name: "neutral-adapter".to_owned(),
                    adapter_version: "1.0.0".to_owned(),
                    engine_version: "neutral engine 2".to_owned(),
                },
                hash_check: ExternalHashCheck::Checked,
                proxy: None,
                probe,
            })
        });
        self.fact(TaskSemanticFact::StepStarted {
            step_index,
            operation_label: operation_label.clone(),
            from_page: page.to_owned(),
            phase: None,
            external,
        });
        self.fact(TaskSemanticFact::EffectCompleted {
            step_index,
            operation_label: operation_label.clone(),
            external_result,
        });
        self.fact(TaskSemanticFact::StepFinished {
            step_index,
            operation_label,
            page_label: next.to_owned(),
            phase: None,
        });
    }

    fn ended(&mut self, final_page: &str, executed_steps: u32) {
        self.fact(TaskSemanticFact::TerminalCommitted {
            task_result: TaskOutcome::Success,
            final_page: Some(final_page.to_owned()),
            executed_steps: Some(executed_steps),
            outcome: None,
            failure_severe: false,
            scheduling_disposition: None,
            task_timing: None,
        });
    }
}

#[test]
fn l1_run_evidence_an_external_step_carries_its_tag_and_probe_in_all_three_rows() {
    let mut records = Records::new();
    records.step(
        0,
        "neutral/map",
        "neutral/map",
        Some(tag("runner_a", ExternalDeviceAccess::Lent)),
        Some(summary()),
    );
    records.step(
        1,
        "neutral/map",
        "neutral/map",
        Some(tag("runner_b", ExternalDeviceAccess::Lent)),
        None,
    );
    records.step(2, "neutral/map", "neutral/home", None, None);
    records.ended("neutral/home", 3);
    let assembled = run_evidence::assemble(&records.events).expect("the run's evidence");
    let [probed, unprobed, native] = assembled.steps.as_slice() else {
        panic!("three steps");
    };

    let rows = |step: &run_evidence::StepEvidence| {
        [
            ("whole", step.full_row()),
            ("referenced", step.referenced_row(Omit::Frames)),
            ("summary", step.summary_row()),
        ]
    };
    for (form, row) in rows(probed) {
        assert_eq!(
            row.get("external"),
            Some(&json!({"runner": "runner_a", "device_access": "lent"})),
            "{form}: {row}"
        );
        assert_eq!(row.get("probe"), Some(&spelled_summary()), "{form}: {row}");
        assert_eq!(
            members(&row)[..4],
            ["step_index", "page", "external", "probe"],
            "{form}: {row}"
        );
    }
    for (form, row) in rows(unprobed) {
        assert_eq!(
            row.get("external"),
            Some(&json!({"runner": "runner_b", "device_access": "lent"})),
            "{form}: {row}"
        );
        assert!(row.get("probe").is_none(), "{form}: {row}");
    }
    for (form, row) in rows(native) {
        assert!(
            row.get("external").is_none() && row.get("probe").is_none(),
            "{form}: {row}"
        );
    }
    assert_eq!(
        native.full_row().to_string(),
        json!({"step_index": 2, "page": "neutral/map", "targets": [], "frames": []}).to_string()
    );
}

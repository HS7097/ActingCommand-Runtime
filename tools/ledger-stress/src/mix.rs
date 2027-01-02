// SPDX-License-Identifier: AGPL-3.0-only

//! The synthetic records, in the shapes that fill a ledger that has run for long.
//!
//! - **Most records by number** come from screenshots: seven a frame, a capture and recognition
//!   cycle with its task facts. Around them, as the Runtime writes them: a run's command and start
//!   and its end, 48 frames a run, and a step with one input every fourth frame.
//! - **The largest records** are the Runtime's whole fact store sealed again and again
//!   (`runtime.fact_snapshot`, at most 512 KiB a part): [`FactImage`].
//!
//! A record's size is set by the candidate pages its recognition lists ([`Mix::sized`]); every
//! identifier is the tool's own, so no record names an instance, run or frame of the copy.
//!
//! Not written: stored frames, instance facts, policy records and what the Runtime writes of
//! itself. The records pass the writer's own checks, as the Runtime's do.

use crate::error::StressError;
use actingcommand_contract::page_projection::Rect;
use actingcommand_contract::{
    AuditInput, CapturePayloadDraft, CommandPayloadDraft, EffectDisposition, EventAction,
    EventActor, EventDraft, EventLinksDraft, EventOrigin, EventPayloadDraft, EventSeverity,
    EventSource, FactValue, IdentifierIssuer, InputAction, InputPayloadDraft, IssuedInstanceId,
    OriginModule, RUNTIME_FACT_SCHEMA_VERSION, RecognitionCandidateScore,
    RecognitionCandidateScores, RecognitionPayloadDraft, RecognitionVerdict, RecognizedTarget,
    RecognizedTargetRole, RuntimeFactRecord, RuntimeFactScope, RuntimeFactSnapshot,
    RuntimePayloadDraft, SanitizedEventDraft, TASK_RECOGNITION_CANDIDATE_SCORE_LIMIT, TaskOutcome,
    TaskPayloadDraft, TaskSemanticFact,
};
use actingcommand_ledger::Sha256SecretFingerprinter;
use std::collections::VecDeque;

const FRAME_WIDTH: u32 = 1_280;
const FRAME_HEIGHT: u32 = 720;
const FRAMES_PER_RUN: u32 = 48;
const STEP_EVERY_FRAMES: u32 = 4;
/// The records of one frame's capture and recognition cycle.
const CYCLE_RECORDS: u64 = 7;
const TARGETS: u32 = 6;
/// The most candidate pages a recognition record lists.
const MAX_PAGES: usize = 1_024;
/// One part of a sealed fact store, below the 512 KiB one record may have.
const PART_BYTES: usize = 480 * 1024;
/// The text of one synthetic fact, which makes its record about 1 KiB.
const FACT_TEXT_BYTES: usize = 896;
/// The salt of the secret fingerprints (no record here carries a secret field).
const SALT: &[u8] = b"ledger-stress";

/// A record's encoded length, as the ledger stores it but for its sequence and its capture.
pub fn encoded_bytes(draft: &SanitizedEventDraft) -> Result<u64, StressError> {
    Ok(serde_json::to_vec(draft)?.len() as u64)
}

struct Planned {
    source: EventSource,
    module: OriginModule,
    links: EventLinksDraft,
    payload: EventPayloadDraft,
}

struct Run {
    links: EventLinksDraft,
    frames: u32,
    steps: u32,
}

/// The records of runs and their frames, one after the other.
pub struct Mix {
    issuer: IdentifierIssuer,
    fingerprinter: Sha256SecretFingerprinter,
    instance: IssuedInstanceId,
    pages: Vec<String>,
    planned: VecDeque<Planned>,
    run: Option<Run>,
}

impl Mix {
    /// A mix whose cycle records have at least `record_bytes` bytes in the mean, by as few
    /// candidate pages as that takes.
    pub fn sized(record_bytes: u64) -> Result<Self, StressError> {
        let wanted = record_bytes.saturating_mul(CYCLE_RECORDS);
        let (least, most) = (Self::cycle_bytes(1)?, Self::cycle_bytes(MAX_PAGES)?);
        if !(least..=most).contains(&wanted) {
            return Err(StressError::RecordBytes {
                asked: record_bytes,
                least: least.div_ceil(CYCLE_RECORDS),
                most: most / CYCLE_RECORDS,
            });
        }
        let (mut low, mut high) = (1, MAX_PAGES);
        while low < high {
            let middle = low.midpoint(high);
            if Self::cycle_bytes(middle)? < wanted {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        Self::with_pages(low)
    }

    fn with_pages(pages: usize) -> Result<Self, StressError> {
        let issuer = IdentifierIssuer::new()?;
        Ok(Self {
            instance: issuer.mint_instance_id()?,
            issuer,
            fingerprinter: Sha256SecretFingerprinter::new(SALT)?,
            pages: (0..pages)
                .map(|page| format!("stress-page-{page:04}-of-a-package-with-many-pages"))
                .collect(),
            planned: VecDeque::new(),
            run: None,
        })
    }

    /// The bytes of one frame's cycle with `pages` candidate pages.
    fn cycle_bytes(pages: usize) -> Result<u64, StressError> {
        let mut mix = Self::with_pages(pages)?;
        let mut run = mix.open_run()?;
        mix.planned.clear();
        mix.plan_frame(&mut run)?;
        let mut bytes = 0;
        for planned in std::mem::take(&mut mix.planned) {
            bytes += encoded_bytes(&mix.seal(planned, 1)?)?;
        }
        Ok(bytes)
    }

    /// The next record, at the time `now_unix_ms`.
    pub fn record(&mut self, now_unix_ms: u64) -> Result<SanitizedEventDraft, StressError> {
        loop {
            if let Some(planned) = self.planned.pop_front() {
                return self.seal(planned, now_unix_ms);
            }
            self.plan()?;
        }
    }

    fn seal(&self, planned: Planned, now_unix_ms: u64) -> Result<SanitizedEventDraft, StressError> {
        Ok(EventDraft::new(
            self.issuer.mint_event_id()?,
            now_unix_ms,
            EventSeverity::Info,
            EventOrigin::new(planned.source, planned.module, EventActor::Runtime),
            planned.links,
            planned.payload,
        )
        .sanitize(&self.fingerprinter)?)
    }

    fn push(
        &mut self,
        (source, module): (EventSource, OriginModule),
        links: &EventLinksDraft,
        payload: EventPayloadDraft,
    ) {
        self.planned.push_back(Planned {
            source,
            module,
            links: links.clone(),
            payload,
        });
    }

    fn push_fact(&mut self, links: &EventLinksDraft, fact: TaskSemanticFact) {
        self.push(
            (EventSource::Runtime, OriginModule::Runtime),
            links,
            TaskPayloadDraft::semantic(fact, AuditInput::new()).into(),
        );
    }

    /// Plans the next frame, in a new run once the one under way has its frames.
    fn plan(&mut self) -> Result<(), StressError> {
        let mut run = match self.run.take() {
            Some(run) if run.frames < FRAMES_PER_RUN => run,
            Some(run) => {
                self.close_run(&run)?;
                self.open_run()?
            }
            None => self.open_run()?,
        };
        self.plan_frame(&mut run)?;
        self.run = Some(run);
        Ok(())
    }

    fn open_run(&mut self) -> Result<Run, StressError> {
        let request = EventLinksDraft::default()
            .with_instance_id(self.instance)
            .with_request_id(self.issuer.mint_request_id()?)
            .with_correlation_id(self.issuer.mint_correlation_id()?);
        let links = request
            .clone()
            .with_task_id(self.issuer.mint_task_id()?)
            .with_run_id(self.issuer.mint_run_id()?)
            .with_lease_id(self.issuer.mint_lease_id()?);
        let runtime = (EventSource::Runtime, OriginModule::Runtime);
        self.push(
            runtime,
            &request,
            CommandPayloadDraft::received(EventAction::RuntimeTaskRun, AuditInput::new()).into(),
        );
        self.push(
            runtime,
            &request,
            CommandPayloadDraft::validated(
                EventAction::RuntimeTaskRun,
                EffectDisposition::NotPerformed,
                AuditInput::new(),
            )
            .into(),
        );
        self.push_fact(
            &links,
            TaskSemanticFact::PackageAdmitted {
                package_label: "stress-pack".to_owned(),
                task_label: "stress-task".to_owned(),
                response_deadline_monotonic_ms: None,
                content_hash: None,
                variables: None,
            },
        );
        self.push_fact(&links, TaskSemanticFact::RunStarted);
        Ok(Run {
            links,
            frames: 0,
            steps: 0,
        })
    }

    fn close_run(&mut self, run: &Run) -> Result<(), StressError> {
        let links = run
            .links
            .clone()
            .with_action_id(self.issuer.mint_action_id()?);
        self.push_fact(
            &links,
            TaskSemanticFact::Finalizing {
                task_result: TaskOutcome::Success,
            },
        );
        self.push_fact(
            &links,
            TaskSemanticFact::TerminalCommitted {
                task_result: TaskOutcome::Success,
                final_page: self.pages.first().cloned(),
                executed_steps: Some(run.steps),
                outcome: None,
                failure_severe: false,
                scheduling_disposition: None,
                task_timing: None,
                external_result: None,
            },
        );
        Ok(())
    }

    fn plan_frame(&mut self, run: &mut Run) -> Result<(), StressError> {
        let frame_id = self.issuer.mint_frame_id()?;
        let frame = run.links.clone().with_frame_id(frame_id);
        let recognition = frame
            .clone()
            .with_recognition_id(self.issuer.mint_recognition_id()?);
        let capture = (EventSource::Device, OriginModule::Capture);
        let recognizer = (EventSource::Runtime, OriginModule::Recognition);
        let matched = run.frames as usize % self.pages.len();
        self.push(
            capture,
            &frame,
            CapturePayloadDraft::requested(EventAction::CaptureObserve, AuditInput::new()).into(),
        );
        self.push(
            capture,
            &frame,
            CapturePayloadDraft::completed_with_capture_acquire(
                EventAction::CaptureObserve,
                EffectDisposition::NotPerformed,
                FRAME_WIDTH,
                FRAME_HEIGHT,
                Some(18_000),
                AuditInput::new(),
            )
            .into(),
        );
        self.push_fact(
            &frame,
            TaskSemanticFact::EvidenceIndexed {
                frame_width: FRAME_WIDTH,
                frame_height: FRAME_HEIGHT,
            },
        );
        self.push(
            recognizer,
            &recognition,
            RecognitionPayloadDraft::requested(EventAction::RecognitionObserve, AuditInput::new())
                .into(),
        );
        self.push_fact(
            &recognition,
            TaskSemanticFact::RecognitionStarted {
                candidate_pages: self.pages.clone(),
                frame_width: FRAME_WIDTH,
                frame_height: FRAME_HEIGHT,
            },
        );
        self.push(
            recognizer,
            &recognition,
            RecognitionPayloadDraft::completed(
                EventAction::RecognitionObserve,
                EffectDisposition::NotPerformed,
                FRAME_WIDTH,
                FRAME_HEIGHT,
                RecognitionVerdict::PageMatched,
                AuditInput::new(),
            )
            .into(),
        );
        self.push_fact(
            &recognition,
            TaskSemanticFact::RecognitionCompleted {
                candidate_pages: self.pages.clone(),
                matched_page: self.pages.get(matched).cloned(),
                frame_width: FRAME_WIDTH,
                frame_height: FRAME_HEIGHT,
                targets: targets(),
                candidate_scores: Some(Box::new(self.scores(matched))),
            },
        );
        run.frames += 1;
        if run.frames.is_multiple_of(STEP_EVERY_FRAMES) {
            self.plan_step(run, &frame, *frame_id.transport())?;
        }
        Ok(())
    }

    fn plan_step(
        &mut self,
        run: &mut Run,
        frame: &EventLinksDraft,
        frame_id: actingcommand_contract::FrameId,
    ) -> Result<(), StressError> {
        let step_index = run.steps;
        let operation = || format!("stress-operation-{:02}", step_index % 8);
        let page = self.pages.first().cloned().unwrap_or_default();
        let action = InputAction::Tap { x: 640, y: 360 };
        let input = frame.clone().with_action_id(self.issuer.mint_action_id()?);
        let device = (EventSource::Device, OriginModule::DeviceProxy);
        self.push_fact(
            frame,
            TaskSemanticFact::StepStarted {
                step_index,
                operation_label: operation(),
                from_page: page.clone(),
                phase: None,
                external: None,
            },
        );
        self.push_fact(
            frame,
            TaskSemanticFact::EffectIntent {
                step_index,
                operation_label: operation(),
                action: action.clone(),
                frame_extent: None,
            },
        );
        self.push(
            device,
            &input,
            InputPayloadDraft::intent_with_provenance(
                action,
                None,
                None,
                Some(frame_id),
                AuditInput::new(),
            )
            .into(),
        );
        self.push(
            device,
            &input,
            InputPayloadDraft::committed_with_touch_response(
                EventAction::InputTap,
                EffectDisposition::Performed,
                Some(4_000),
                AuditInput::new(),
            )
            .into(),
        );
        self.push_fact(
            frame,
            TaskSemanticFact::EffectCompleted {
                step_index,
                operation_label: operation(),
                external_result: None,
            },
        );
        self.push_fact(
            frame,
            TaskSemanticFact::StepFinished {
                step_index,
                operation_label: operation(),
                page_label: page,
                phase: None,
            },
        );
        run.steps += 1;
        Ok(())
    }

    /// The verdict on each listed page: the matched one passed.
    fn scores(&self, matched: usize) -> RecognitionCandidateScores {
        let listed = self.pages.len().min(TASK_RECOGNITION_CANDIDATE_SCORE_LIMIT);
        RecognitionCandidateScores {
            pages: self
                .pages
                .iter()
                .take(listed)
                .enumerate()
                .map(|(index, page)| RecognitionCandidateScore {
                    page_id: page.clone(),
                    passed: index == matched,
                    best_score_milli: Some(if index == matched { 930 } else { 310 }),
                    first_failed_target_id: (index != matched)
                        .then(|| format!("stress-target-{index:02}")),
                })
                .collect(),
            omitted: u32::try_from(self.pages.len() - listed).unwrap_or(u32::MAX),
        }
    }
}

/// The matched page's targets, each with its region inside the frame.
fn targets() -> Vec<RecognizedTarget> {
    (0..TARGETS)
        .map(|target| RecognizedTarget {
            target_id: format!("stress-target-{target:02}"),
            role: RecognizedTargetRole::Required,
            passed: true,
            region: Some(Rect {
                x: 40 + target * 180,
                y: 60,
                width: 160,
                height: 90,
            }),
        })
        .collect()
}

/// A whole fact store of a given size, sealed as the Runtime seals its own: in parts, all of them
/// again each time.
pub struct FactImage {
    issuer: IdentifierIssuer,
    fingerprinter: Sha256SecretFingerprinter,
    parts: Vec<Vec<RuntimeFactRecord>>,
}

impl FactImage {
    /// A store whose records have about `bytes` bytes together; none for 0.
    pub fn sized(bytes: u64) -> Result<Option<Self>, StressError> {
        if bytes == 0 {
            return Ok(None);
        }
        let mut parts = Vec::new();
        let (mut part, mut part_bytes, mut total) = (Vec::new(), 0, 0_u64);
        while total < bytes {
            let record = RuntimeFactRecord {
                scope: RuntimeFactScope::Runtime,
                key: format!("host.stress_fact_{total:010}"),
                value: FactValue::String("stress ".repeat(FACT_TEXT_BYTES / 7)),
                observed_at_unix_ms: 1,
                source: OriginModule::Runtime,
                ttl_ms: None,
            };
            let record_bytes = serde_json::to_vec(&record)?.len();
            if part_bytes + record_bytes > PART_BYTES {
                parts.push(std::mem::take(&mut part));
                part_bytes = 0;
            }
            part_bytes += record_bytes;
            total += record_bytes as u64;
            part.push(record);
        }
        parts.push(part);
        Ok(Some(Self {
            issuer: IdentifierIssuer::new()?,
            fingerprinter: Sha256SecretFingerprinter::new(SALT)?,
            parts,
        }))
    }

    /// The store sealed at `head` and `now_unix_ms`, a record a part.
    pub fn seal(
        &self,
        head: u64,
        now_unix_ms: u64,
    ) -> Result<Vec<SanitizedEventDraft>, StressError> {
        let position = head.max(1);
        let parts = u16::try_from(self.parts.len()).unwrap_or(u16::MAX);
        (1..=parts)
            .zip(&self.parts)
            .map(
                |(part, records)| -> Result<SanitizedEventDraft, StressError> {
                    let snapshot = RuntimeFactSnapshot {
                        schema_version: RUNTIME_FACT_SCHEMA_VERSION.to_owned(),
                        ledger_position: position,
                        taken_at_unix_ms: now_unix_ms,
                        snapshot_id: position,
                        part,
                        parts,
                        records: records.clone(),
                    };
                    Ok(EventDraft::new(
                        self.issuer.mint_event_id()?,
                        now_unix_ms,
                        EventSeverity::Info,
                        EventOrigin::new(
                            EventSource::Runtime,
                            OriginModule::RuntimeFacts,
                            EventActor::Runtime,
                        ),
                        EventLinksDraft::default(),
                        RuntimePayloadDraft::fact_snapshot(snapshot, AuditInput::new()).into(),
                    )
                    .sanitize(&self.fingerprinter)?)
                },
            )
            .collect()
    }
}

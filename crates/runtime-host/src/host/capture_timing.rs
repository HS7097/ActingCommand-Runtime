// SPDX-License-Identifier: AGPL-3.0-only

//! What captures measured of their own parts, summed up (Workflow #531, since 0.12.205;
//! `contracts/performance-timing-signals.md`, "The parts of an acquisition").
//!
//! A backend says on a frame what it measured while it took it (`Frame::capture_timing`). No record
//! of a frame carries those numbers, so the ledger's revision stays; the host keeps them in memory
//! and writes their summary, the info outcome `capture_timing_summarized`, as one
//! `runtime.lifecycle_observed` record of the phase `device_state_observed`, which takes any
//! outcome. It is no failure, so it is no `runtime.failed`, which a list of failures counts.
//!
//! - A run's summary is written once, at its end and under its links
//!   ([`RuntimeContainedTask::record_capture_timings`]).
//! - The captures of no run (the monitor's probes, a control window's frames, every observation) are
//!   summed by application and purpose, and written by the first performance tick a minute or more
//!   after the last ones ([`HostShared::record_capture_timing_window`]). What a window holds when
//!   the Runtime stops is not written.
//!
//! Captures of which none measured anything write nothing. Nothing of a frame is kept but these
//! numbers, and of each number at most [`KEPT_VALUES`].

use super::contained_task::RuntimeContainedTask;
use super::*;
use crate::codes::{CaptureMeasure, CapturePurpose, HostCode, HostLocation};
use crate::performance::quantile_of;
use actingcommand_contract::outcome::Record;
use actingcommand_device::CaptureTiming;
use std::sync::PoisonError;

/// The least time one summary of the captures of no run covers.
const WINDOW_MS: u64 = 60_000;
/// How many values of one number are kept for its median and its 95th percentile; even.
const KEPT_VALUES: usize = 1_024;

/// One number over the frames that gave it.
#[derive(Debug, Default)]
struct Measured {
    count: u64,
    min: u64,
    max: u64,
    /// Every 2^`thinned`th value, the first one among them.
    kept: Vec<u64>,
    thinned: u32,
}

impl Measured {
    /// Once [`KEPT_VALUES`] are kept, every second one of them goes, and from then on only every
    /// second one of those kept so far comes: the kept ones stay evenly spread over all of them.
    fn add(&mut self, value: u64) {
        // An outcome's integer is an i64, and a child's answer can name a greater one.
        let value = value.min(i64::MAX.unsigned_abs());
        self.min = if self.count == 0 {
            value
        } else {
            self.min.min(value)
        };
        self.max = self.max.max(value);
        if self.count.trailing_zeros() >= self.thinned {
            if self.kept.len() == KEPT_VALUES {
                let mut stays = false;
                self.kept.retain(|_| {
                    stays = !stays;
                    stays
                });
                self.thinned += 1;
            }
            self.kept.push(value);
        }
        self.count += 1;
    }

    fn record(&self, measure: CaptureMeasure) -> Record {
        let quantile = |percent| quantile_of(self.kept.iter().copied(), percent);
        Record::new()
            .capture_measure(measure)
            .count(self.count)
            .measure_min(self.min)
            .measure_median(quantile(50))
            .measure_p95(quantile(95))
            .measure_max(self.max)
    }
}

const fn value_of(timing: &CaptureTiming, measure: CaptureMeasure) -> Option<u64> {
    match measure {
        CaptureMeasure::FrameAge => timing.frame_age_us,
        CaptureMeasure::StreamFirstFrame => timing.stream_first_frame_us,
        CaptureMeasure::Decode => timing.decode_us,
        CaptureMeasure::AcibRequest => timing.acib_request_ms,
        CaptureMeasure::AcibCommand => timing.acib_command_ms,
        CaptureMeasure::ChildCpu => timing.child_cpu_us,
    }
}

/// What the captures of one run, or of one window, measured: each measure at its place in
/// [`CaptureMeasure::ALL`].
#[derive(Debug, Default)]
pub(crate) struct CaptureTimings([Measured; CaptureMeasure::ALL.len()]);

impl CaptureTimings {
    pub(crate) fn add(&mut self, timing: &CaptureTiming) {
        for (measured, measure) in self.0.iter_mut().zip(CaptureMeasure::ALL) {
            if let Some(value) = value_of(timing, *measure) {
                measured.add(value);
            }
        }
    }

    /// The summary of the captures taken for `purpose` on the application `alias`; `None` when none
    /// of them measured anything.
    pub(crate) fn outcome(&self, alias: &str, purpose: CapturePurpose) -> Option<Outcome> {
        let measures = CaptureMeasure::ALL
            .iter()
            .zip(&self.0)
            .filter(|(_, measured)| measured.count > 0)
            .map(|(measure, measured)| measured.record(*measure))
            .collect::<Vec<_>>();
        (!measures.is_empty()).then(|| {
            Outcome::new(HostCode::CaptureTimingSummarized)
                .instance_id(alias)
                .capture_purpose(purpose)
                .capture_measures(measures)
        })
    }
}

/// The captures of no run by their application's alias and their purpose.
type Captures = BTreeMap<(String, CapturePurpose), CaptureTimings>;

/// The captures of no run since the last summaries of them (memory only; its lock is a leaf).
#[derive(Debug, Default)]
pub(super) struct CaptureTimingWindow {
    started_unix_ms: Option<u64>,
    captures: Captures,
}

impl CaptureTimingWindow {
    /// What the window that ends at `now_unix_ms` holds, a minute or more after it began, and the
    /// milliseconds it covers; the next one begins. `None` while the minute has not passed. The
    /// first call begins the first window, and a clock set back before a window's beginning begins
    /// it anew; neither loses a capture.
    fn take_ended(&mut self, now_unix_ms: u64) -> Option<(u64, Captures)> {
        let covered = self
            .started_unix_ms
            .and_then(|started| now_unix_ms.checked_sub(started));
        let Some(elapsed_ms) = covered else {
            self.started_unix_ms = Some(now_unix_ms);
            return None;
        };
        if elapsed_ms < WINDOW_MS {
            return None;
        }
        self.started_unix_ms = Some(now_unix_ms);
        Some((elapsed_ms, std::mem::take(&mut self.captures)))
    }
}

impl HostShared {
    /// A frame of the application `alias` was taken for `purpose`, no run's: what its backend
    /// measured of it, when it did, waits for its window's end. Nothing is written here.
    pub(super) fn note_capture_timing(
        &self,
        alias: &str,
        purpose: CapturePurpose,
        timing: Option<CaptureTiming>,
    ) {
        if let Some(timing) = timing {
            self.capture_timing_window()
                .captures
                .entry((alias.to_owned(), purpose))
                .or_default()
                .add(&timing);
        }
    }

    fn capture_timing_window(&self) -> MutexGuard<'_, CaptureTimingWindow> {
        self.capture_timings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes the summaries of the captures of no run when a minute has passed since the last ones,
    /// one for each application and purpose that had a frame that measured something, linked to its
    /// instance (an instance removed meanwhile keeps its alias in the outcome alone). Each
    /// performance tick calls it with its own time, holding no lock.
    pub(super) fn record_capture_timing_window(&self, now_unix_ms: u64) -> RuntimeHostResult<()> {
        let at = HostLocation::SamplePerformance;
        let ended = self.capture_timing_window().take_ended(now_unix_ms);
        let Some((elapsed_ms, captures)) = ended else {
            return Ok(());
        };
        for ((alias, purpose), timings) in captures {
            let Some(outcome) = timings.outcome(&alias, purpose) else {
                continue;
            };
            let instance_id = lock(&self.registered_instances, at)?
                .values()
                .find(|instance| instance.instance_alias == alias)
                .map(RegisteredInstance::instance_id);
            let mut links = self.events.system_links()?;
            if let Some(instance_id) = instance_id {
                links = links
                    .with_instance_id(self.events.issuer().issue_registered_instance(instance_id));
            }
            self.append_event_raw(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                links,
                self.capture_timing_draft(outcome.elapsed_ms(elapsed_ms).operation(at)),
            )?;
        }
        Ok(())
    }

    fn capture_timing_draft(&self, outcome: Outcome) -> RuntimePayloadDraft {
        RuntimePayloadDraft::lifecycle_observed(
            self.owner_epoch,
            RuntimeLifecyclePhase::DeviceStateObserved { outcome },
            AuditInput::new(),
        )
    }
}

impl RuntimeContainedTask<'_> {
    /// Writes the run's one summary of what its captures measured, under its links; none when none
    /// measured anything, and none the second time. Called at the run's end, before its terminal, or
    /// before its warning where its lease was gone. A record the ledger refuses stops the Runtime, as
    /// every refused record does.
    pub(super) fn record_capture_timings(&mut self) -> Result<(), RequestFailure> {
        let timings = std::mem::take(&mut self.capture_timings);
        let Some(outcome) = timings.outcome(self.instance_alias, CapturePurpose::Run) else {
            return Ok(());
        };
        self.host
            .append_event(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                self.links(),
                self.host
                    .capture_timing_draft(outcome.operation(ContractLocation::RunContainedTask)),
            )
            .map(|_| ())
    }
}

// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #511 HOSTDESK-2 (0.12.114; `contracts/emulator-control.md`, "Where the emulator host
//! runs"): what a start decision does with where the emulator host program runs. Read only and
//! judge only: nothing here creates or opens a desktop, starts, stops, ends or replaces a process,
//! or runs on a thread or timer of its own.
//!
//! - **When it reads.** Only at a decision to start an emulator and for a `Status` answer (the
//!   latter in `read_events.rs`, which records nothing). Every decision reads through the provider
//!   (`read_emulator_host`); a provider without an emulator host answers nothing and nothing is
//!   held or refused.
//! - **What holds or refuses.** Only the two danger states the device crate judges from a read
//!   (`actingcommand_device::placement_hazard`), strong evidence both: the emulators' windows on
//!   two desktops or a service running twice (`split`), and every running emulator on one desktop
//!   while a new one would land on another (`misplaced`). A read that finds only a service running
//!   twice is read again `emulator_host.duplicate_confirm_ms` later, paused on the Runtime clock,
//!   and counts only when that second read still finds a danger state.
//! - **What never does.** A read that cannot tell (`unreadable`): it is told once per change of
//!   what the reads find (`emulator_host_unreadable`) and holds nothing, since a read that never
//!   comes good would otherwise never start an emulator again. And the setting
//!   (`emulator_host.next_start`) not met: a preference, which only the status shows.
//! - **Automatic starts** (the daemon start's configured start, the emulator watch's restart, an
//!   idle wake, the recovery ladder's restart rung) ask just before the start gate
//!   (`start_gate_open`, `rung_start_gate`): held while the danger state lasts, the claim that
//!   holds the start turn reading again every 5 s on the Runtime clock while it is held, the rung
//!   once (held, it is skipped or its instance sleeps, as the gate's holds do). The first hold of an episode and each change
//!   of its danger state is `emulator_autostart_host_split` or `_misplaced`, the start that passes
//!   again `emulator_autostart_host_clear`, host-wide, each a `runtime.failed` record under the
//!   asker's instance and a report line; the memory is kept with the start gate's
//!   (`AutostartTurn`).
//! - **A person's, an agent's or the Lab's start or restart** (`control_emulator_instance`) is
//!   refused before its claim and before anything is driven: `emulator_control_host_split` or
//!   `_misplaced` with the emulators of each side, the failure pair of an emulator control.

use super::*;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::outcome::{Outcome, Record};
use actingcommand_contract::{EmulatorHostPlace, EmulatorHostPlacement, EmulatorHostUnreadable};
use actingcommand_device::{PlacementHazard, placement_hazard};

/// How often an automatic start the danger state holds reads where the host program runs again,
/// on the Runtime clock, as the start gate reads the commit.
const PLACEMENT_READ_INTERVAL_MS: u64 = 5_000;

/// A danger state a start decision found, with the read that found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StartHazard {
    kind: HazardKind,
    placement: EmulatorHostPlacement,
}

/// Which danger state, as the codes name it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum HazardKind {
    /// The emulators' windows are on two desktops or more, or a service runs twice.
    Split,
    /// Every running emulator is on one desktop and a new one would land on `landing`.
    Misplaced { landing: String },
}

impl StartHazard {
    /// `split` or `misplaced`, as this danger state is one or the other.
    fn code(&self, split: HostCode, misplaced: HostCode) -> HostCode {
        match self.kind {
            HazardKind::Split => split,
            HazardKind::Misplaced { .. } => misplaced,
        }
    }

    /// `outcome` with this danger state's values for the start of `alias`: one `emulators` record
    /// per running emulator (its desktop, and its instance number when its command line gives
    /// one), and `service_duplicated` or `landing_desktop`.
    fn values(&self, outcome: Outcome, alias: &str) -> Outcome {
        let outcome = outcome
            .alias(alias)
            .emulators(emulator_records(&self.placement));
        match &self.kind {
            HazardKind::Split => outcome.service_duplicated(self.placement.service_duplicated),
            HazardKind::Misplaced { landing } => outcome.landing_desktop(landing.as_str()),
        }
    }

    /// The outcome of this danger state under `split` or `misplaced`, for the start of `alias`.
    fn outcome(&self, split: HostCode, misplaced: HostCode, alias: &str) -> Outcome {
        self.values(Outcome::new(self.code(split, misplaced)), alias)
    }
}

/// One record per running emulator of `placement`, side by side in the read's order.
fn emulator_records(placement: &EmulatorHostPlacement) -> Vec<Record> {
    let mut records = Vec::new();
    for side in &placement.emulators {
        for index in &side.instance_indices {
            records.push(
                Record::new()
                    .desktop(side.desktop.as_str())
                    .instance_index(*index),
            );
        }
        for _ in 0..side.unnumbered {
            records.push(Record::new().desktop(side.desktop.as_str()));
        }
    }
    records
}

/// The memory of what the start decisions found, host-wide, kept with the start gate's: the open
/// episode of held automatic starts (when it began on the monotonic clock, and the danger state it
/// last told), and what the latest read could not tell, while it could not.
#[derive(Default)]
pub(super) struct HostPlacementMemory {
    held: Option<(u64, HazardWord)>,
    unreadable: Option<EmulatorHostUnreadable>,
}

/// The danger state an episode told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HazardWord {
    Split,
    Misplaced,
}

impl HostPlacementMemory {
    /// An automatic start is held by `word` at `now_ms`: `true` when that is to be told (the
    /// episode begins, or its danger state changed).
    fn hold(&mut self, now_ms: u64, word: HazardWord) -> bool {
        match self.held {
            Some((_, told)) if told == word => false,
            Some((since, _)) => {
                self.held = Some((since, word));
                true
            }
            None => {
                self.held = Some((now_ms, word));
                true
            }
        }
    }

    /// An automatic start passed: how long the episode it ends lasted, if one was open.
    fn release(&mut self, now_ms: u64) -> Option<u64> {
        self.held
            .take()
            .map(|(since, _)| now_ms.saturating_sub(since))
    }

    /// The latest read could not tell, for `cause` (`None`: it could): `true` when that is a
    /// change to be told.
    fn note_unreadable(&mut self, cause: Option<EmulatorHostUnreadable>) -> bool {
        let changed = cause.is_some() && self.unreadable != cause;
        self.unreadable = cause;
        changed
    }
}

/// The reads of one automatic start while it asks the start gate: when it reads next (`None`: at
/// once) and the danger state its latest read found.
#[derive(Default)]
pub(super) struct PlacementReads {
    next_read_ms: Option<u64>,
    latest: Option<StartHazard>,
}

impl HostShared {
    /// One start decision's look at where the emulator host program runs, for the start of
    /// `alias` (`instance_id`): the provider's read; when it finds only a service running twice,
    /// a second read `emulator_host.duplicate_confirm_ms` later (paused on the Runtime clock),
    /// which decides; and the record of what the reads could not tell when that changed
    /// (`automatic`: also as a report line). The danger state found, or `None`: none, a read that
    /// cannot tell, or a provider without an emulator host.
    pub(super) fn start_hazard(
        &self,
        instance_id: InstanceId,
        alias: &str,
        automatic: bool,
    ) -> RuntimeHostResult<Option<StartHazard>> {
        let Some(mut placement) = self.execution()?.read_emulator_host() else {
            return Ok(None);
        };
        let mut hazard = placement_hazard(&placement);
        if matches!(
            hazard,
            Some(PlacementHazard::Split {
                service_alone: true
            })
        ) {
            let confirm_ms = self.emulator_host_settings()?.duplicate_confirm_ms;
            self.clock.pause(Duration::from_millis(confirm_ms));
            let Some(again) = self.execution()?.read_emulator_host() else {
                return Ok(None);
            };
            placement = again;
            hazard = placement_hazard(&placement);
        }
        self.note_placement_read(instance_id, alias, &placement, automatic)?;
        Ok(hazard.map(|hazard| StartHazard {
            kind: match hazard {
                PlacementHazard::Split { .. } => HazardKind::Split,
                PlacementHazard::Misplaced { landing, .. } => HazardKind::Misplaced { landing },
            },
            placement,
        }))
    }

    /// `emulator_host_unreadable` once per change of what the reads find (a cause after a read
    /// that could tell, or another cause), host-wide.
    fn note_placement_read(
        &self,
        instance_id: InstanceId,
        alias: &str,
        placement: &EmulatorHostPlacement,
        automatic: bool,
    ) -> RuntimeHostResult<()> {
        let unreadable = match &placement.host {
            EmulatorHostPlace::Unreadable {
                cause,
                desktop,
                os_error,
            } => Some((*cause, desktop.clone(), *os_error)),
            EmulatorHostPlace::NotRunning | EmulatorHostPlace::OnDesktop { .. } => None,
        };
        let cause = unreadable.as_ref().map(|(cause, _, _)| *cause);
        if !self.autostart_turn(|turn| turn.host.note_unreadable(cause))? {
            return Ok(());
        }
        let Some((cause, desktop, os_error)) = unreadable else {
            return Ok(());
        };
        let mut outcome = Outcome::new(HostCode::EmulatorHostUnreadable)
            .alias(alias)
            .placement_unreadable(cause);
        if let Some(desktop) = desktop {
            outcome = outcome.desktop(desktop);
        }
        if let Some(os_error) = os_error {
            outcome = outcome.os_error(os_error);
        }
        self.record_host_placement(instance_id, EventSeverity::Warning, outcome, automatic)
    }

    /// The check every automatic start of `alias` (`instance_id`) makes before the start gate
    /// (`start_gate_open`, `rung_start_gate`), with the asker's `reads`: the outcome of the danger
    /// state while one holds it (`emulator_autostart_host_split` or `_misplaced`), `None` while
    /// none does. It reads at once and then every 5 s on the Runtime clock, and tells the first
    /// hold of an episode and each change of its danger state, and the start that passes after an
    /// episode.
    pub(super) fn host_placement_holds(
        &self,
        instance_id: InstanceId,
        alias: &str,
        reads: &mut PlacementReads,
    ) -> RuntimeHostResult<Option<Outcome>> {
        let now_ms = self.monotonic_ms()?;
        if reads.next_read_ms.is_none_or(|next| now_ms >= next) {
            reads.next_read_ms = Some(now_ms.saturating_add(PLACEMENT_READ_INTERVAL_MS));
            reads.latest = self.start_hazard(instance_id, alias, true)?;
        }
        let Some(hazard) = &reads.latest else {
            if let Some(elapsed_ms) = self.autostart_turn(|turn| turn.host.release(now_ms))? {
                let outcome = Outcome::new(HostCode::EmulatorAutostartHostClear)
                    .alias(alias)
                    .elapsed_ms(elapsed_ms);
                self.record_host_placement(instance_id, EventSeverity::Info, outcome, true)?;
            }
            return Ok(None);
        };
        let word = match hazard.kind {
            HazardKind::Split => HazardWord::Split,
            HazardKind::Misplaced { .. } => HazardWord::Misplaced,
        };
        let outcome = hazard.outcome(
            HostCode::EmulatorAutostartHostSplit,
            HostCode::EmulatorAutostartHostMisplaced,
            alias,
        );
        if self.autostart_turn(|turn| turn.host.hold(now_ms, word))? {
            self.record_host_placement(instance_id, EventSeverity::Warning, outcome.clone(), true)?;
        }
        Ok(Some(outcome))
    }

    /// A person's, an agent's or the Lab's start or restart of `alias` (`instance_id`) refused
    /// for `hazard` before anything is driven: the emulator control's failure pair under `links`
    /// (`command.rejected` and `runtime.failed`), Denied, nothing performed.
    pub(super) fn refuse_control_for_hazard(
        &self,
        links: EventLinksDraft,
        action: actingcommand_contract::EmulatorInstanceAction,
        instance_id: InstanceId,
        alias: &str,
        hazard: &StartHazard,
    ) -> RequestFailure {
        let code = hazard.code(
            HostCode::EmulatorControlHostSplit,
            HostCode::EmulatorControlHostMisplaced,
        );
        let mut error = RuntimeHostError::request(
            code,
            HostLocation::ReadEmulatorHostPlacement,
            RuntimeErrorCode::InvalidRequest,
        )
        .with_outcome_values(|outcome| hazard.values(outcome, alias));
        error.lifecycle.instance_id = Some(instance_id);
        match self.emulator_control_failure(
            links,
            action.event_action(),
            error,
            RuntimeReceiptState::Denied,
            EffectDisposition::NotPerformed,
        ) {
            Ok(failure) | Err(failure) => failure,
        }
    }

    /// What a start decision tells a person: a `runtime.failed` record under the instance's links
    /// (fresh system links: it is no record of the start), its severity `severity`; an automatic
    /// start's also its report line, as the start gate's records are.
    fn record_host_placement(
        &self,
        instance_id: InstanceId,
        severity: EventSeverity,
        outcome: Outcome,
        automatic: bool,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::ReadEmulatorHostPlacement;
        let links = self
            .events
            .system_links()?
            .with_instance_id(self.events.issuer().issue_registered_instance(instance_id));
        self.append_event_raw(
            severity,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                outcome.clone(),
                DiagnosticDetailDraft::new("emulator_host", at, "runtime_host", at.as_str()),
                AuditInput::new(),
            ),
        )?;
        if automatic {
            self.report_emulator_autostart(outcome)?;
        }
        Ok(())
    }
}

// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #511 HOSTDESK-2 (0.12.114; `contracts/emulator-control.md`, "Where the emulator host
//! runs"): what a start decision does with where the emulator host program runs. The read and its
//! judgement only read: they create or open no desktop and start, stop, end or replace no process
//! (HOSTDESK-3's placement, below, does, through the provider), and nothing here runs on a thread
//! or timer of its own.
//!
//! - **When it reads.** At a decision to start an emulator and for a `Status` answer (the latter
//!   in `read_events.rs`, which records nothing); FGBG-1: also once at the end of each poll of the
//!   emulator watch, which, like a `Status` answer's read, is kept for the console
//!   (`emulator_host_move.rs`). Every decision reads through the provider (`read_emulator_host`)
//!   and keeps nothing; a provider without an emulator host answers nothing and nothing is held or
//!   refused.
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
//!
//! Workflow #511 HOSTDESK-3 (since 0.12.115): **the placement** (`place_emulator_host`). Right
//! after the danger-state check let a start decision pass, and before the vendor's command line is
//! run, the Runtime asks the provider to place the host program on the desktop
//! `emulator_host.next_start` names: a person's, an agent's or the Lab's start or restart before
//! its claim (`control_emulator_instance`), an automatic start once its start gate opened
//! (`start_gate_open`), the ladder's rung once its gate passed (`rung_start_gate`). The provider
//! acts only on strong evidence (the device crate's `place_host_program`): it starts the host
//! program there when it does not run, or replaces it, back to back, when it runs on another
//! desktop while no emulator runs; otherwise it does nothing. **Nothing of it holds the start
//! beyond `emulator_host.placement_wait_ms`**, its own (Workflow #511 HOSTDESK-HELD: a placement
//! that only a busy process holds waits for it, fix round 1 until a third of that bound, so acting
//! keeps the rest; HOSTDESK-3 never waited), beside its turn behind another placement or a
//! withdrawal: whatever it did, the start goes on as before (the vendor's command line brings the
//! host program up where it does). What it did is one record, `emulator_host_started`,
//! `_replaced`, `_placement_failed`, `_breakaway_refused`, `_updater_running`, `_placement_spaced`
//! or, HOSTDESK-HELD, `_placement_held`, under the instance (an automatic start's also its report
//! line); a placement with nothing to do (`in_place`) is no record, and a read that could not tell
//! is told as the start decision's own read is (`emulator_host_unreadable`, once per change). A
//! held placement is told once per word within `placement_spacing_ms`, host-wide
//! (`PlacementAttempts::held`): a placement held by another word, one that placed the host
//! program, or one with nothing to do clears that memory. Two attempts are at least
//! `emulator_host.placement_spacing_ms` apart on the Runtime clock, host-wide, and never counted; a
//! held placement is no attempt. Placements run one at a time
//! (`HostShared::emulator_host_placement`). No thread and no timer: only a start decision places.
//!
//! Workflow #511 HOSTDESK-4 (since 0.12.116): the provider starts the host program by plain paths,
//! and a placement whose desktop is the default one starts none (it only ends one found on another
//! desktop; the vendor's command line brings its own up there), so a host program the Runtime
//! starts runs only on another desktop. Fix round 1: **one rule, nothing remembered**
//! (`withdraw_refusing_host`, asked by the provider step of every control). When the vendor's
//! command line refuses a Start's launch (a non-zero exit, whatever its code, or an error envelope;
//! `launch_refused`), whichever instance's, before or after a restart of the Runtime, the provider
//! reads again and, only on the strong evidence a placement needs and only for a host program on a
//! desktop other than the default one, ends it with its own helpers, whoever started it.
//! `emulator_host_placement_failed` is recorded with `placement_failure` `not_taking_commands`
//! (the host program `pid` and its `desktop`, the launch's `exit_code`, what could not be ended
//! `remaining_count`, the system's error `os_error` when the host program could not be ended);
//! when it was ended, the Start's launch is dispatched once more, in the same start, so that the
//! vendor's command line brings the host program up its own way. Anything else ends nothing and
//! dispatches nothing more. The withdrawal is an attempt, so the next placement is
//! `placement_spacing_ms` later; the rule itself is held by no spacing and counts nothing.

use super::*;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::outcome::{Outcome, Record};
use actingcommand_contract::{
    EmulatorHostPlace, EmulatorHostPlacement, EmulatorHostPlacementFailure,
    EmulatorHostPlacementHold, EmulatorHostUnreadable,
};
use actingcommand_device::{
    EmulatorControlFailure, EmulatorControlOutcome, EmulatorControlResult, HostPlacementReport,
    HostPlacementRequest, HostWithdrawal, PlacementHazard, placement_hazard, target_desktop,
};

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

/// Workflow #511 HOSTDESK-3: the memory of the placements, host-wide: when the latest attempt
/// began on the Runtime's monotonic clock. Its lock is held through a placement, so placements run
/// one at a time and the next one reads what the last did. HOSTDESK-4 fix round 2: held through a
/// withdrawal too, which is an attempt. HOSTDESK-HELD: and the hold the latest
/// `emulator_host_placement_held` told, with when it was told.
#[derive(Default)]
pub(super) struct PlacementAttempts {
    latest_ms: Option<u64>,
    held: Option<(EmulatorHostPlacementHold, u64)>,
}

impl PlacementAttempts {
    /// Workflow #511 HOSTDESK-HELD: whether a placement's `report` at `now_ms` is to be told,
    /// `spacing_ms` the spacing in effect. A placement held by the word told last, less than
    /// `spacing_ms` after it was told, is not; any other held one is, and is remembered. One that
    /// placed the host program (started, replaced or ended it) or had nothing to do clears the
    /// memory; every other report is told and leaves it.
    fn tells(&mut self, report: &HostPlacementReport, now_ms: u64, spacing_ms: u64) -> bool {
        match report {
            HostPlacementReport::Held { hold, .. } => {
                let repeated = matches!(
                    self.held,
                    Some((told, at))
                        if told == *hold && now_ms.saturating_sub(at) < spacing_ms
                );
                if !repeated {
                    self.held = Some((*hold, now_ms));
                }
                !repeated
            }
            HostPlacementReport::InPlace
            | HostPlacementReport::Started { .. }
            | HostPlacementReport::Replaced { .. }
            | HostPlacementReport::Ended { .. } => {
                self.held = None;
                true
            }
            HostPlacementReport::Unread { .. }
            | HostPlacementReport::Spaced
            | HostPlacementReport::UpdaterRunning { .. }
            | HostPlacementReport::BreakawayRefused { .. }
            | HostPlacementReport::Failed { .. } => true,
        }
    }
}

/// Workflow #511 HOSTDESK-4: whether the vendor's command line refused a Start's launch itself:
/// it exited non-zero, whatever its code, or answered an error envelope. Not a launch that did not
/// run, that passed its bound (a status read judges that one), or that the command line took and
/// whose readiness wait then failed.
fn launch_refused(failure: &EmulatorControlFailure) -> bool {
    failure.exit_code.is_some_and(|code| code != 0)
        || failure.error.diagnostic().is_some_and(|diagnostic| {
            diagnostic.stage()
                == actingcommand_device::codes::DeviceStage::MumuManagerControlErrcode.location()
        })
}

/// Workflow #511 HOSTDESK-3: whether a placement's report is an attempt (it opened, ended or
/// started something, or failed trying), which the spacing counts from.
fn placement_attempted(report: &HostPlacementReport) -> bool {
    match report {
        HostPlacementReport::InPlace
        | HostPlacementReport::Held { .. }
        | HostPlacementReport::Unread { .. }
        | HostPlacementReport::Spaced
        | HostPlacementReport::UpdaterRunning { .. } => false,
        HostPlacementReport::Started { .. }
        | HostPlacementReport::Replaced { .. }
        | HostPlacementReport::Ended { .. }
        | HostPlacementReport::BreakawayRefused { .. }
        | HostPlacementReport::Failed { .. } => true,
    }
}

/// Workflow #511 HOSTDESK-3: the record of a placement's `report` for the start of `alias`, the
/// target desktop `desktop`, `retry_after_ms` left of the spacing: its severity and outcome;
/// `None` for a report that is no record (HOSTDESK-HELD: nothing to do, `in_place`; or a read
/// that could not tell). HOSTDESK-HELD: a held placement is a warning naming what held it, where
/// the host program runs when it does and the image names listed.
fn placement_outcome(
    report: &HostPlacementReport,
    alias: &str,
    desktop: &str,
    retry_after_ms: u64,
) -> Option<(EventSeverity, Outcome)> {
    let outcome = |code: HostCode| Outcome::new(code).alias(alias).desktop(desktop);
    let optional = |outcome: Outcome, pid: Option<u32>, replaced: Option<u32>| {
        let outcome = match pid {
            Some(pid) => outcome.pid(pid),
            None => outcome,
        };
        match replaced {
            Some(replaced) => outcome.replaced_pid(replaced),
            None => outcome,
        }
    };
    Some(match report {
        HostPlacementReport::InPlace | HostPlacementReport::Unread { .. } => return None,
        HostPlacementReport::Held {
            hold,
            host_desktop,
            running,
        } => {
            let held = outcome(HostCode::EmulatorHostPlacementHeld)
                .placement_hold(*hold)
                .running_images(running.iter().cloned());
            (
                EventSeverity::Warning,
                match host_desktop {
                    Some(host_desktop) => held.host_desktop(host_desktop.as_str()),
                    None => held,
                },
            )
        }
        HostPlacementReport::Spaced => (
            EventSeverity::Info,
            outcome(HostCode::EmulatorHostPlacementSpaced).retry_after_ms(retry_after_ms),
        ),
        HostPlacementReport::UpdaterRunning { process_id } => (
            EventSeverity::Info,
            outcome(HostCode::EmulatorHostUpdaterRunning).pid(*process_id),
        ),
        HostPlacementReport::Started {
            process_id,
            elapsed,
        } => (
            EventSeverity::Info,
            outcome(HostCode::EmulatorHostStarted)
                .pid(*process_id)
                .elapsed_ms(*elapsed),
        ),
        HostPlacementReport::Replaced {
            process_id,
            replaced,
            helpers_ended,
            helpers_left,
            elapsed,
        } => (
            EventSeverity::Info,
            outcome(HostCode::EmulatorHostReplaced)
                .pid(*process_id)
                .replaced_pid(*replaced)
                .count(*helpers_ended)
                .remaining_count(*helpers_left)
                .elapsed_ms(*elapsed),
        ),
        // HOSTDESK-4 fix round 2: on the default desktop the vendor's command line, run next,
        // brings the host program up; the Runtime started none, so no `pid`.
        HostPlacementReport::Ended {
            replaced,
            helpers_ended,
            helpers_left,
            elapsed,
        } => (
            EventSeverity::Info,
            outcome(HostCode::EmulatorHostReplaced)
                .replaced_pid(*replaced)
                .count(*helpers_ended)
                .remaining_count(*helpers_left)
                .elapsed_ms(*elapsed),
        ),
        HostPlacementReport::BreakawayRefused { replaced, os_error } => {
            let refused = optional(
                outcome(HostCode::EmulatorHostBreakawayRefused),
                None,
                *replaced,
            );
            (
                EventSeverity::Warning,
                match os_error {
                    Some(os_error) => refused.os_error(*os_error),
                    None => refused,
                },
            )
        }
        HostPlacementReport::Failed {
            failure,
            os_error,
            process_id,
            replaced,
        } => {
            let failed = optional(
                outcome(HostCode::EmulatorHostPlacementFailed).placement_failure(*failure),
                *process_id,
                *replaced,
            );
            (
                EventSeverity::Warning,
                match os_error {
                    Some(os_error) => failed.os_error(*os_error),
                    None => failed,
                },
            )
        }
    })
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
        self.note_unreadable(instance_id, alias, unreadable, automatic)
    }

    /// What a read could not tell (`unreadable`: its cause, the desktop it concerns and the
    /// system's error; `None`: it could), told as `emulator_host_unreadable` once per change,
    /// host-wide: the start decision's own read (`note_placement_read`) and, HOSTDESK-3, the
    /// placement's.
    fn note_unreadable(
        &self,
        instance_id: InstanceId,
        alias: &str,
        unreadable: Option<(EmulatorHostUnreadable, Option<String>, Option<u32>)>,
        automatic: bool,
    ) -> RuntimeHostResult<()> {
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

    /// Workflow #511 HOSTDESK-3: the placement of the emulator host program that a start decision
    /// of `alias` (`instance_id`) makes once nothing holds or refuses its start, before the
    /// vendor's command line runs (`automatic`: an automatic start's, whose record is also its
    /// report line).
    /// It reads the `emulator_host` section, waits for any placement under way, asks the provider
    /// for one on the setting's desktop, may it attempt now or not (`placement_spacing_ms` since
    /// the latest attempt), and records what it did (`placement_outcome`). Nothing it did holds the
    /// start: only a failure of the Runtime itself (a lock, the ledger) is an error.
    /// HOSTDESK-HELD: the provider's placement may wait for a busy process that alone holds it,
    /// until a third of `placement_wait_ms` since it began (fix round 1), within its whole
    /// `placement_wait_ms`; a held one is recorded once per word within `placement_spacing_ms`
    /// (`PlacementAttempts::tells`).
    pub(super) fn place_emulator_host(
        &self,
        instance_id: InstanceId,
        alias: &str,
        automatic: bool,
    ) -> RuntimeHostResult<()> {
        let settings = self.emulator_host_settings()?;
        let desktop = target_desktop(settings.next_start, &settings.background_desktop).to_owned();
        let mut attempts = lock(
            &self.emulator_host_placement,
            HostLocation::EmulatorHostPlacement,
        )?;
        let now_ms = self.monotonic_ms()?;
        let retry_after_ms = attempts.latest_ms.map_or(0, |latest| {
            latest
                .saturating_add(settings.placement_spacing_ms)
                .saturating_sub(now_ms)
        });
        let request = HostPlacementRequest {
            target_desktop: desktop.clone(),
            wait: Duration::from_millis(settings.placement_wait_ms),
            may_attempt: retry_after_ms == 0,
        };
        let Some(report) = self.execution()?.place_emulator_host(&request) else {
            return Ok(());
        };
        if placement_attempted(&report) {
            attempts.latest_ms = Some(now_ms);
        }
        let told = attempts.tells(&report, now_ms, settings.placement_spacing_ms);
        drop(attempts);
        if let HostPlacementReport::Unread {
            cause,
            desktop,
            os_error,
        } = report
        {
            return self.note_unreadable(
                instance_id,
                alias,
                Some((cause, desktop, os_error)),
                automatic,
            );
        }
        if !told {
            return Ok(());
        }
        let Some((severity, outcome)) = placement_outcome(&report, alias, &desktop, retry_after_ms)
        else {
            return Ok(());
        };
        self.record_host_event(
            HostLocation::EmulatorHostPlacement,
            instance_id,
            severity,
            outcome,
            automatic,
        )
    }

    /// Workflow #511 HOSTDESK-4 fix round 2: the rule of the withdrawal after the launch of
    /// `alias`'s (`instance_id`) `action`, answered `controlled`. Only a Start's launch that the
    /// vendor's command line refused (`launch_refused`) asks for it, whichever instance's and with
    /// nothing remembered of any placement; the placements' lock is taken then and only then. The
    /// provider ends a host program only on the strong evidence a placement needs and only on a
    /// desktop other than the default one (the device crate's `withdraw_host_program`). What it
    /// did is one `emulator_host_placement_failed` `not_taking_commands` (`automatic`: also as a
    /// report line) and an attempt, which the placements' spacing counts from; the rule itself is
    /// held by no spacing. `Some` when the host program was ended: how long the Start took before
    /// its second launch (the refused launch's own time and the withdrawal's on the Runtime clock),
    /// so that the launch is dispatched once more. `None` when nothing was ended: nothing more is
    /// dispatched.
    pub(super) fn withdraw_refusing_host(
        &self,
        instance_id: InstanceId,
        alias: &str,
        action: actingcommand_contract::EmulatorInstanceAction,
        controlled: &EmulatorControlResult<EmulatorControlOutcome>,
        automatic: bool,
    ) -> RuntimeHostResult<Option<u64>> {
        if action != actingcommand_contract::EmulatorInstanceAction::Start {
            return Ok(None);
        }
        let failure = match controlled {
            Err(failure) if launch_refused(failure) => failure,
            _ => return Ok(None),
        };
        let began_ms = self.monotonic_ms()?;
        let mut attempts = lock(
            &self.emulator_host_placement,
            HostLocation::EmulatorHostPlacement,
        )?;
        let Some(withdrawal) = self.execution()?.withdraw_emulator_host() else {
            return Ok(None);
        };
        let withdrawn = |process_id: u32, desktop: &str, left: u32| {
            Outcome::new(HostCode::EmulatorHostPlacementFailed)
                .alias(alias)
                .desktop(desktop)
                .placement_failure(EmulatorHostPlacementFailure::NotTakingCommands)
                .pid(process_id)
                .remaining_count(left)
        };
        let (outcome, ended) = match withdrawal {
            HostWithdrawal::Untouched => return Ok(None),
            HostWithdrawal::Ended {
                process_id,
                desktop,
                left,
            } => (withdrawn(process_id, &desktop, left), true),
            HostWithdrawal::EndFailed {
                process_id,
                desktop,
                left,
                os_error,
            } => {
                let outcome = withdrawn(process_id, &desktop, left);
                let outcome = match os_error {
                    Some(os_error) => outcome.os_error(os_error),
                    None => outcome,
                };
                (outcome, false)
            }
        };
        let now_ms = self.monotonic_ms()?;
        attempts.latest_ms = Some(now_ms);
        drop(attempts);
        let outcome = match failure.exit_code {
            Some(exit_code) => outcome.exit_code(exit_code),
            None => outcome,
        };
        self.record_host_event(
            HostLocation::EmulatorHostPlacement,
            instance_id,
            EventSeverity::Warning,
            outcome,
            automatic,
        )?;
        let before_ms = failure
            .elapsed_ms
            .saturating_add(now_ms.saturating_sub(began_ms));
        Ok(ended.then_some(before_ms))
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
        self.record_host_event(
            HostLocation::ReadEmulatorHostPlacement,
            instance_id,
            severity,
            outcome,
            automatic,
        )
    }

    /// `record_host_placement` at the operation `at` (HOSTDESK-3: the read's or the placement's).
    fn record_host_event(
        &self,
        at: HostLocation,
        instance_id: InstanceId,
        severity: EventSeverity,
        outcome: Outcome,
        automatic: bool,
    ) -> RuntimeHostResult<()> {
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

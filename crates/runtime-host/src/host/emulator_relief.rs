// SPDX-License-Identifier: AGPL-3.0-only

//! #503 MEM-R (0.12.105; `contracts/emulator-control.md`, "Relief below the start gate"; register
//! §1.561): relief below the start gate. The start gate of #503 MEM looks at the host's available
//! commit only when an automatic start's turn has come; after the starts another program may grow
//! while an emulator runs nothing. At every sample of the performance monitor
//! (`performance_monitor_loop`, the host's one periodic sample; no thread or timer of its own),
//! relief reads the commit with the gate's own read (`read_commit`) and judges it against the line
//! in effect, the lesser of `emulator_control.relief_commit_bytes` and
//! `emulator_control.start_commit_reserve_bytes` (`EmulatorStartGateConfig::relief_line_bytes`;
//! off while either is `0`: without the gate an emulator relief stopped would be started again at
//! once).
//!
//! - **When.** Every sample below the line for at least `emulator_control.relief_confirm_ms`, the
//!   run of samples counted from the first one below it; a read that fails breaks the run and is
//!   no episode; a sample at or above the line ends the episode.
//! - **What.** One emulator at a time, of an instance that runs nothing and whose idle action may
//!   stop it (`HostShared::relief_pick`, `IdlePlanner::may_relieve`), by the idle plan's stop, so
//!   the instance sleeps and its wake is an automatic start the start gate holds until the commit
//!   is back at the reserve: stopped below the line, started at or above the reserve. While the
//!   stop is under way, and after it, the confirm time starts again, so a second emulator is
//!   stopped only if the commit is still below the line for another confirm time. Fix round 1 of the
//!   last resort: an instance asleep already whose emulator runs all the same (`close_app`, or
//!   `auto`'s `close_app` tier, closed its application alone) is one of them.
//! - **The last resort** (0.12.195, the owner's ruling of 12-27). With no such emulator left to stop,
//!   one of an instance whose idle action keeps it always on (`none`, `return_home` and, fix round 1,
//!   `close_app`; `IdlePlanner::may_relieve_always_on`), on every same condition, by the same stop,
//!   told `always_on`; its next due task starts it again as any other's does. Fix round 1: never at
//!   the turn of the others, but only once the samples have been below the line for a further whole
//!   confirm time (`ReliefMemory::last_resort_due`), whether the others were stopped or are all in
//!   use.
//! - **A wake no run answered** (fix round 1). An emulator such a wake started is not stopped before
//!   the wake's hold, counted from the wake itself, has passed; that it held relief back is said once
//!   for the wake (`instance_idle_stop_withheld` with `relief_cause`).
//! - **Read again on the key** (fix round 1, ruling 4). Once the stop's claim holds the
//!   instance's key, just before the stop, the commit is read once more with the same read: at or
//!   above the line in effect, or when that read fails, the stop is abandoned as an idle action is
//!   on its key and nothing of relief is told for it.
//! - **Told.** Each stop is `emulator_stopped_commit_short` after the stop's own records, with the
//!   reading taken on its key; a confirmed episode in which emulators are on and none can be
//!   stopped is `emulator_relief_unavailable` once (fix round 1, ruling 5: with none on, nothing is
//!   told); the end of an episode that told either is `emulator_relief_ended` once. Each is a
//!   `runtime.failed` record (its severity the code's category) and the same report line, which
//!   actingd writes as a daemon line, as the start gate's wait is told.
//! - **Never.** A run, a dispatch, a recording, a lease, a person's or the Lab's hold, an emulator
//!   no wake could start again, the Runtime itself, any other program. An emulator a person started
//!   by hand is not exempt (fix round 1, ruling 2), and a person keeps one on by pausing its
//!   instance.
//!
//! Memory only, kept with the start gate's (`AutostartTurn`). A test build judges relief only when
//! a test asks (`RuntimeHost::relieve_commit_for_test`), on the Runtime's manual clock.

use super::*;
use crate::codes::{HostCode, HostLocation, IdleLocation, ReliefCause};
use crate::idle_action::IdlePlan;
use actingcommand_contract::outcome::Outcome;
use actingcommand_host_metrics::CommitSample;

/// #503 MEM-R: what relief's stop carries to the idle action's claim: the sample it was decided
/// on, the line in effect and why the instance was chosen. Fix round 1 (ruling 4): on the claim's
/// key the commit is read once more (`HostShared::relief_stands_on_key`), and the stop carried out
/// is told with that reading and the line then in effect.
#[derive(Debug, Clone, Copy)]
pub(super) struct ReliefStop {
    pub(super) sample: CommitSample,
    pub(super) line_bytes: u64,
    pub(super) cause: ReliefCause,
}

/// #503 MEM-R: relief's choice at a confirmed sample (`HostShared::relief_pick`).
pub(super) enum ReliefPick {
    /// The policy was busy, or the Runtime drains or stops: nothing chosen, the next sample asks
    /// again.
    Busy,
    /// Fix round 1 (ruling 5): no emulator of an instance the idle check plans for is on: nothing
    /// to stop and nothing told; the next sample asks again.
    NoneOn,
    /// Emulators of such instances are on and none may be stopped: each runs or is held, or it is
    /// one relief never stops (`HostShared::relief_pick`).
    Unavailable,
    /// Fix round 1 of the last resort: only emulators that are always on may be stopped, and their
    /// turn has not come yet (`ReliefMemory::last_resort_due`): nothing chosen and nothing told.
    LastResortWaits,
    /// The stop of this instance's emulator was asked for (or its claim failed to queue, which
    /// was recorded as the instance's failure).
    Stopping(String),
}

/// #503 MEM-R: relief's memory, host-wide: since when the samples have been below the line, the
/// open episode, and the instance whose stop relief asked for last. Fix round 1 of the last resort:
/// and since when it has been the last resort's turn, the samples below the line all along
/// ([`Self::last_resort_due`]). Memory only.
#[derive(Debug, Default)]
pub(super) struct ReliefMemory {
    below_since_ms: Option<u64>,
    last_resort_since_ms: Option<u64>,
    episode: Option<ReliefEpisode>,
    stopping: Option<String>,
}

/// #503 MEM-R: one episode, from the first sample below the line to the first at or above it:
/// when it began (the Runtime's monotonic clock), whether a person was told (a stop or the
/// unavailable warning), and whether the unavailable warning was.
#[derive(Debug, Clone, Copy)]
struct ReliefEpisode {
    since_ms: u64,
    told: bool,
    unavailable_told: bool,
}

impl ReliefMemory {
    /// Relief is off: everything is forgotten, nothing told.
    fn off(&mut self) {
        *self = Self::default();
    }

    /// A read that failed: the run of samples below the line is broken, and the last resort's wait
    /// with it; nothing else changes.
    fn unread(&mut self) {
        self.below_since_ms = None;
        self.last_resort_since_ms = None;
    }

    /// A sample at `now_ms` below the line, `stop_under_way` whether the stop relief asked for
    /// last has not ended: whether the samples have been below the line for `confirm_ms`. An
    /// episode opens at its first sample; while a stop is under way the run starts again. The last
    /// resort waits its confirm time from the first sample after a stop of this episode as from its
    /// turn: the others had theirs with that stop.
    fn below(&mut self, now_ms: u64, stop_under_way: bool, confirm_ms: u64) -> bool {
        let opened = self.episode.is_none();
        if opened {
            self.episode = Some(ReliefEpisode {
                since_ms: now_ms,
                told: false,
                unavailable_told: false,
            });
        }
        if stop_under_way {
            self.below_since_ms = None;
            return false;
        }
        if self.stopping.take().is_some() && !opened {
            self.last_resort_since_ms = Some(now_ms);
        }
        let since = *self.below_since_ms.get_or_insert(now_ms);
        now_ms.saturating_sub(since) >= confirm_ms
    }

    /// Fix round 1 of the last resort (the coordinator's ruling): whether an emulator that is always on
    /// may be stopped at the confirmed sample at `now_ms`: the samples have been below the line for
    /// another `confirm_ms` since its turn came, that is since the first confirmed sample that found
    /// one and no other emulator to stop ([`Self::last_resort_waits`]), or since the end of relief's
    /// last stop. At its turn itself only with a confirm time of 0.
    fn last_resort_due(&self, now_ms: u64, confirm_ms: u64) -> bool {
        now_ms.saturating_sub(self.last_resort_since_ms.unwrap_or(now_ms)) >= confirm_ms
    }

    /// A confirmed sample at `now_ms` found only emulators that are always on to stop, before
    /// [`Self::last_resort_due`]: their turn begins, unless it has begun.
    fn last_resort_waits(&mut self, now_ms: u64) {
        if self.last_resort_since_ms.is_none() {
            self.last_resort_since_ms = Some(now_ms);
        }
    }

    /// Relief asked for the stop of `alias`: the run of samples starts again after it, and the last
    /// resort's wait with it.
    fn stop_asked(&mut self, alias: String) {
        self.stopping = Some(alias);
        self.below_since_ms = None;
        self.last_resort_since_ms = None;
    }

    /// A stop's warning was recorded in the open episode.
    pub(super) fn told(&mut self) {
        if let Some(episode) = self.episode.as_mut() {
            episode.told = true;
        }
    }

    /// No emulator can be stopped at a confirmed sample: whether the unavailable warning is due
    /// (once per episode). One that is always on and is free later waits its whole confirm time.
    fn unavailable(&mut self) -> bool {
        self.last_resort_since_ms = None;
        match self.episode.as_mut() {
            Some(episode) if !episode.unavailable_told => {
                episode.unavailable_told = true;
                episode.told = true;
                true
            }
            _ => false,
        }
    }

    /// A sample at `now_ms` at or above the line: the episode ends; how long it lasted when a
    /// person was told in it (its end is told then), none otherwise.
    fn ended(&mut self, now_ms: u64) -> Option<u64> {
        self.below_since_ms = None;
        self.last_resort_since_ms = None;
        self.episode
            .take()
            .filter(|episode| episode.told)
            .map(|episode| now_ms.saturating_sub(episode.since_ms))
    }
}

impl HostShared {
    /// #503 MEM-R: relief at one sample of the performance monitor (`performance_monitor_loop`).
    /// A test build judges relief only when a test asks (`RuntimeHost::relieve_commit_for_test`),
    /// so no existing test meets it and none depends on the commit of the machine it runs on.
    pub(super) fn relieve_commit_on_sample(&self) -> RuntimeHostResult<()> {
        if cfg!(test) {
            return Ok(());
        }
        self.relieve_commit(None)
    }

    /// #503 MEM-R: one judgement of relief now. `plans`, when given (tests), stand for the
    /// scheduler's latest plan of the instances they name (`relief_pick`). Only a failure the
    /// Runtime does not survive, or a record that could not be written, is the error.
    fn relieve_commit(&self, plans: Option<&BTreeMap<String, IdlePlan>>) -> RuntimeHostResult<()> {
        let settings = self.emulator_start_gate_settings()?;
        let Some(line_bytes) = settings.relief_line_bytes() else {
            return self.relief_memory(ReliefMemory::off);
        };
        let now_ms = self.monotonic_ms()?;
        let Ok(sample) = self.read_commit() else {
            return self.relief_memory(ReliefMemory::unread);
        };
        if sample.available_bytes >= line_bytes {
            return match self.relief_memory(|memory| memory.ended(now_ms))? {
                Some(elapsed_ms) => self.record_relief(
                    None,
                    EventSeverity::Info,
                    Outcome::new(HostCode::EmulatorReliefEnded)
                        .elapsed_ms(elapsed_ms)
                        .commit_available_bytes(sample.available_bytes)
                        .commit_limit_bytes(sample.limit_bytes)
                        .commit_relief_bytes(line_bytes),
                ),
                None => Ok(()),
            };
        }
        let stopping = self.relief_memory(|memory| memory.stopping.clone())?;
        let stop_under_way = match stopping {
            Some(alias) => lock(&self.idle, IdleLocation::Check)?.acting(&alias),
            None => false,
        };
        let confirmed = self.relief_memory(|memory| {
            memory.below(now_ms, stop_under_way, settings.relief_confirm_ms)
        })?;
        if !confirmed {
            return Ok(());
        }
        let last_resort_due = self
            .relief_memory(|memory| memory.last_resort_due(now_ms, settings.relief_confirm_ms))?;
        match self.relief_pick(sample, line_bytes, last_resort_due, plans)? {
            ReliefPick::Busy | ReliefPick::NoneOn => Ok(()),
            ReliefPick::LastResortWaits => {
                self.relief_memory(|memory| memory.last_resort_waits(now_ms))
            }
            ReliefPick::Stopping(alias) => self.relief_memory(|memory| memory.stop_asked(alias)),
            ReliefPick::Unavailable => {
                if !self.relief_memory(ReliefMemory::unavailable)? {
                    return Ok(());
                }
                self.record_relief(
                    None,
                    EventSeverity::Warning,
                    Outcome::new(HostCode::EmulatorReliefUnavailable)
                        .commit_available_bytes(sample.available_bytes)
                        .commit_limit_bytes(sample.limit_bytes)
                        .commit_relief_bytes(line_bytes),
                )
            }
        }
    }

    /// #503 MEM-R: relief's stop of `alias`'s emulator was carried out (the idle action's claim,
    /// `carry_out_idle_action`, after its own records): `emulator_stopped_commit_short` under the
    /// instance, with the reading taken on the claim's key just before the stop and the line then
    /// in effect (fix round 1, ruling 4) and why the instance was chosen; the episode has told a
    /// person.
    pub(super) fn record_relief_stop(
        &self,
        instance_id: InstanceId,
        alias: &str,
        relief: ReliefStop,
    ) -> RuntimeHostResult<()> {
        self.record_relief(
            Some(instance_id),
            EventSeverity::Warning,
            Outcome::new(HostCode::EmulatorStoppedCommitShort)
                .alias(alias)
                .commit_available_bytes(relief.sample.available_bytes)
                .commit_limit_bytes(relief.sample.limit_bytes)
                .commit_relief_bytes(relief.line_bytes)
                .relief_cause(relief.cause),
        )?;
        self.relief_memory(ReliefMemory::told)
    }

    /// #503 MEM-R: what relief tells a person, as the start gate tells its wait: a
    /// `runtime.failed` record (its severity the code's category) under fresh system links, the
    /// instance's when `instance_id` names one, and the same report line.
    fn record_relief(
        &self,
        instance_id: Option<InstanceId>,
        severity: EventSeverity,
        outcome: Outcome,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::SamplePerformance;
        let links = self.events.system_links()?;
        let links = match instance_id {
            Some(instance_id) => {
                links.with_instance_id(self.events.issuer().issue_registered_instance(instance_id))
            }
            None => links,
        };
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
                DiagnosticDetailDraft::new("emulator_relief", at, "runtime_host", at.as_str()),
                AuditInput::new(),
            ),
        )?;
        self.report_emulator_autostart(outcome)
    }
}

#[cfg(test)]
impl RuntimeHost {
    /// #503 MEM-R, tests: one judgement of relief now, as at a sample of the performance monitor,
    /// with `plans` standing for the scheduler's latest plan of the instances they name (each
    /// counting the end of every run the policy dispatched; an instance they leave out has none).
    pub(crate) fn relieve_commit_for_test(
        &self,
        plans: &BTreeMap<String, IdlePlan>,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(HostLocation::SamplePerformance)?
            .relieve_commit(Some(plans))
    }

    /// #503 MEM-R, tests: `alias` blocked at its entry since `since_unix_ms` by a run of
    /// `task_id`, as a scheduled run's failure at its entry blocks it (no recovery held, no
    /// stretch).
    pub(crate) fn block_entry_for_test(
        &self,
        alias: &str,
        task_id: &str,
        since_unix_ms: u64,
    ) -> RuntimeHostResult<()> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::EntryBlockForTest)?;
        let instance_id = shared
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.block_instance_entry_for_test(
            instance_id,
            crate::entry_block::EntryBlockGate {
                task_id: task_id.to_owned(),
                decision_id: format!("decision:{task_id}"),
                failure_code: actingcommand_contract::outcome::CodeStr::from(
                    HostCode::InstanceEntryBlocked.code(),
                ),
                since_unix_ms,
                cause: None,
            },
        )
    }
}

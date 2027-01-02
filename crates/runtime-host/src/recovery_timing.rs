// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #381 R6: the start's recovery timing, printed as one stdout line
//! `actingd startup_recovery key=value …` after the last recovery step, or when the start
//! fails during recovery (never a Ledger event). A step that did not run prints `-`; a step
//! that failed prints the time until it failed, and `recovery_ms` stays `-`. Since 0.12.206 its last
//! member, `writer_largest_read_step`, names the step `writer_largest_read_events` was read in.

use actingcommand_ledger::{GlobalLedger, LedgerReadOverrun, LedgerWriterPeak};
use std::fmt;
use std::time::{Duration, Instant};

/// Since 0.12.206: the recovery step a read of `actingd startup_recovery` is one of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecoveryStep {
    FactStore,
    MonitorRegistry,
    PolicyHost,
    PolicyDispatches,
    PolicyOutcomes,
    Approvals,
    RuntimeState,
    /// Before the first step, between two or after the last: no step that has a member of its own.
    Between,
}

impl RecoveryStep {
    /// The step as `writer_largest_read_step` names it: its `_ms` member without that ending.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::FactStore => "fact_store",
            Self::MonitorRegistry => "monitor_registry",
            Self::PolicyHost => "policy_host",
            Self::PolicyDispatches => "policy_dispatches",
            Self::PolicyOutcomes => "policy_outcomes",
            Self::Approvals => "approvals",
            Self::RuntimeState => "runtime_state",
            Self::Between => "between",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct StartupRecoveryTiming {
    /// `InstanceFactStore::recover_timed`, the tagged instance store load before the held point
    /// (Workflow #422 LN-2; before it, the whole-Ledger replay).
    pub(crate) fact_store_ms: Option<u64>,
    /// Since 0.12.206: how long that load's read of the facts took, when it was the ledger's read
    /// budget or longer. Lines of their own say it ([`fact_load_going_on_line`], [`fact_load_line`]),
    /// not this one.
    pub(crate) fact_load_overrun: Option<LedgerReadOverrun>,
    pub(crate) monitor_registry_ms: Option<u64>,
    pub(crate) policy_host_ms: Option<u64>,
    /// `reconcile_policy_dispatches`.
    pub(crate) policy_dispatches_ms: Option<u64>,
    /// `recover_authoritative_policy_outcomes`.
    pub(crate) policy_outcomes_ms: Option<u64>,
    /// `ApprovalProjection::recover`.
    pub(crate) approvals_ms: Option<u64>,
    /// `reconcile_runtime_state`.
    pub(crate) runtime_state_ms: Option<u64>,
    /// From the start of `MonitorRegistry::open` to the end of `reconcile_runtime_state`, set
    /// only when every step succeeded (Workflow #513 A3 retired the agent dispatcher's step,
    /// which came last, and its `agent_dispatcher_ms`).
    pub(crate) recovery_ms: Option<u64>,
    /// The writer's busiest work from the start of the fact store recovery to the line, the
    /// requests a held start answers included.
    pub(crate) writer: LedgerWriterPeak,
    /// The longest wait for the shared SQLite connection (the writer and the state store hold
    /// the same one) over the same window; set when the line is printed.
    pub(crate) connection_longest_wait_ms: Option<u64>,
    /// Since 0.12.206: the step under way when `writer.largest_read_events` was read, the first when
    /// several read as many; `None` while no read returned an event.
    pub(crate) largest_read_step: Option<RecoveryStep>,
}

impl StartupRecoveryTiming {
    /// Runs one recovery step and records its milliseconds, whether it succeeds or fails, and the
    /// writer's work in it as that step's.
    pub(crate) fn step<T, E>(
        &mut self,
        step: RecoveryStep,
        ledger: &GlobalLedger,
        run: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        self.take_writer_peak(RecoveryStep::Between, ledger);
        let started = Instant::now();
        let result = run();
        let took = Some(elapsed_ms(started));
        match step {
            RecoveryStep::FactStore => self.fact_store_ms = took,
            RecoveryStep::MonitorRegistry => self.monitor_registry_ms = took,
            RecoveryStep::PolicyHost => self.policy_host_ms = took,
            RecoveryStep::PolicyDispatches => self.policy_dispatches_ms = took,
            RecoveryStep::PolicyOutcomes => self.policy_outcomes_ms = took,
            RecoveryStep::Approvals => self.approvals_ms = took,
            RecoveryStep::RuntimeState => self.runtime_state_ms = took,
            RecoveryStep::Between => {}
        }
        self.take_writer_peak(step, ledger);
        result
    }

    /// Adds the writer's work since the last time it was taken, which was `step`'s. The writer records
    /// a read before it answers it, so each read of a step that ended is among that step's.
    pub(crate) fn take_writer_peak(&mut self, step: RecoveryStep, ledger: &GlobalLedger) {
        self.add_writer_peak(step, ledger.take_writer_peak());
    }

    fn add_writer_peak(&mut self, step: RecoveryStep, peak: LedgerWriterPeak) {
        let writer = &mut self.writer;
        writer.commands = writer.commands.saturating_add(peak.commands);
        if let Some((command, took)) = peak.longest
            && writer.longest.is_none_or(|(_, longest)| took > longest)
        {
            writer.longest = Some((command, took));
        }
        if peak.largest_read_events > writer.largest_read_events {
            writer.largest_read_events = peak.largest_read_events;
            self.largest_read_step = Some(step);
        }
        writer.whole_ledger_queries = writer
            .whole_ledger_queries
            .saturating_add(peak.whole_ledger_queries);
    }
}

/// Since 0.12.206: the stdout line of a start whose read of the facts is past the ledger's read budget
/// (`ledger_observer.read_budget_ms`) and goes on, printed when the read sees it, so that a start that
/// takes long, or fails after it, has said so: how long the read has taken so far, and the budget.
pub(crate) fn fact_load_going_on_line(overrun: &LedgerReadOverrun) -> String {
    format!(
        "actingd fact_store_load going_on read_ms={} read_budget_ms={}",
        overrun.elapsed_ms, overrun.budget_ms,
    )
}

/// Since 0.12.206: the stdout line of a start whose read of the facts took the ledger's read budget
/// (`ledger_observer.read_budget_ms`) or longer, which delays the start and does not fail it: how long,
/// the budget, how far past it, and in how many reads, which is always one.
pub(crate) fn fact_load_line(overrun: LedgerReadOverrun) -> String {
    format!(
        "actingd fact_store_load read_ms={} read_budget_ms={} over_ms={} segments=1",
        overrun.elapsed_ms,
        overrun.budget_ms,
        overrun.elapsed_ms.saturating_sub(overrun.budget_ms),
    )
}

pub(crate) fn elapsed_ms(started: Instant) -> u64 {
    duration_ms(started.elapsed())
}

pub(crate) fn duration_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// Workflow #485 START-1 (register §1.489): the stages of a start, in their order, from the
/// process's own beginning to the publication of the Runtime's information. The stdout line
/// `actingd start_stages <member>=<ms> … total_ms=<ms>` names each by its member.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartStage {
    /// actingd before the host: its arguments, the configuration and its checks, the install
    /// root's adb, the resource packages' validation, the recognition bindings.
    Daemon,
    /// The host's configuration check, the installation record, the owner journal and lock, the
    /// state root's claim.
    Owner,
    /// The state and artifact stores, the ledger maintenance's acquire and the format check.
    Storage,
    /// The ledger writer's open (the phases of `ledger_opened`).
    LedgerOpen,
    /// The frame cleaner's recovery.
    FrameRetention,
    /// The capacity preflight.
    Capacity,
    /// The closes of the earlier owner epochs' scopes.
    PriorEpochs,
    /// The listener, the instance fact store (`fact_store_ms` of `actingd startup_recovery`), the
    /// performance control and the runtime fact store.
    Facts,
    /// The host's shared state, the facts it synchronises and invalidates, the installation's
    /// fact, the IPC thread.
    Shared,
    /// The provider's assembly (the start's discovery of its instances) and the instances it
    /// registers.
    Provider,
    /// The startup packages, the emulator starts and stuck recovery resolved; the tagged state's
    /// marker and the earlier start read.
    Resolve,
    /// The recovery steps of `actingd startup_recovery` (`recovery_ms` there).
    Recovery,
    /// The agent wakes, the start event and the instance bindings.
    StartEvent,
    /// The tagged state's seeding, the facts and configuration in effect, the standard packs, the
    /// policy's settlement facts and rerun signals.
    Configure,
    /// The settlement of the direct runs and held records earlier epochs left
    /// (`actingd contained_settlement`).
    Settlement,
    /// The agent sessions, the scheduling pauses, the idle state, the capped episodes, the agent
    /// wake, the held dispatches and the start pauses.
    Restore,
    /// The instance workers and each instance's preparation.
    Instances,
    /// The rest, through the publication of the Runtime's information.
    Publish,
}

impl StartStage {
    /// Every stage, in its order.
    pub(crate) const ALL: [Self; 18] = [
        Self::Daemon,
        Self::Owner,
        Self::Storage,
        Self::LedgerOpen,
        Self::FrameRetention,
        Self::Capacity,
        Self::PriorEpochs,
        Self::Facts,
        Self::Shared,
        Self::Provider,
        Self::Resolve,
        Self::Recovery,
        Self::StartEvent,
        Self::Configure,
        Self::Settlement,
        Self::Restore,
        Self::Instances,
        Self::Publish,
    ];

    /// The stage's member of `actingd start_stages`.
    pub(crate) const fn member(self) -> &'static str {
        match self {
            Self::Daemon => "daemon_ms",
            Self::Owner => "owner_ms",
            Self::Storage => "storage_ms",
            Self::LedgerOpen => "ledger_open_ms",
            Self::FrameRetention => "frame_retention_ms",
            Self::Capacity => "capacity_ms",
            Self::PriorEpochs => "prior_epochs_ms",
            Self::Facts => "facts_ms",
            Self::Shared => "shared_ms",
            Self::Provider => "provider_ms",
            Self::Resolve => "resolve_ms",
            Self::Recovery => "recover_ms",
            Self::StartEvent => "start_event_ms",
            Self::Configure => "configure_ms",
            Self::Settlement => "settle_ms",
            Self::Restore => "restore_ms",
            Self::Instances => "instances_ms",
            Self::Publish => "publish_ms",
        }
    }

    const fn index(self) -> usize {
        self as usize
    }
}

/// Workflow #485 START-1: what a start's stages measured, each stage's end in whole milliseconds
/// from the stages' origin. A stage's member is its end less the end of the last stage before it
/// that ended (the origin when none did), so the members of the stages that ended add up to
/// `total_ms`, the last end, exactly; a stage that did not end prints `-`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct StartStageTimes {
    ends: [Option<u64>; 18],
}

impl StartStageTimes {
    /// The milliseconds of `stage`; `None` when it did not end.
    pub(crate) fn member_ms(&self, stage: StartStage) -> Option<u64> {
        let end = self.ends[stage.index()]?;
        let before = self.ends[..stage.index()]
            .iter()
            .rev()
            .find_map(|end| *end)
            .unwrap_or(0);
        Some(end.saturating_sub(before))
    }

    /// The milliseconds from the origin to the end of the last stage that ended.
    pub(crate) fn total_ms(&self) -> Option<u64> {
        self.ends.iter().rev().find_map(|end| *end)
    }
}

impl fmt::Display for StartStageTimes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for stage in StartStage::ALL {
            write!(
                formatter,
                "{}={} ",
                stage.member(),
                Millis(self.member_ms(stage))
            )?;
        }
        write!(formatter, "total_ms={}", Millis(self.total_ms()))
    }
}

/// Workflow #485 START-1: a start's stages as they end, on a reading of whole milliseconds from
/// their origin (the process's beginning, or the host's start).
pub(crate) struct StartStages {
    reading: Box<dyn Fn() -> u64>,
    times: StartStageTimes,
}

impl StartStages {
    /// The stages counted from `origin` on the process's monotonic clock.
    pub(crate) fn since(origin: Instant) -> Self {
        Self::with_reading(Box::new(move || elapsed_ms(origin)))
    }

    /// The stages counted on `reading`, the milliseconds since their origin (a test's script).
    pub(crate) fn with_reading(reading: Box<dyn Fn() -> u64>) -> Self {
        Self {
            reading,
            times: StartStageTimes::default(),
        }
    }

    /// `stage` ends now.
    pub(crate) fn end(&mut self, stage: StartStage) {
        self.times.ends[stage.index()] = Some((self.reading)());
    }

    pub(crate) const fn times(&self) -> StartStageTimes {
        self.times
    }
}

struct Millis(Option<u64>);

impl fmt::Display for Millis {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(value) => write!(formatter, "{value}"),
            None => formatter.write_str("-"),
        }
    }
}

impl fmt::Display for StartupRecoveryTiming {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let longest_ms = self
            .writer
            .longest
            .map(|(_, duration)| duration_ms(duration));
        let longest_command = self
            .writer
            .longest
            .map_or_else(|| "-".to_owned(), |(command, _)| format!("{command:?}"));
        write!(
            formatter,
            "fact_store_ms={} monitor_registry_ms={} policy_host_ms={} policy_dispatches_ms={} policy_outcomes_ms={} approvals_ms={} runtime_state_ms={} recovery_ms={} writer_commands={} writer_longest_ms={} writer_longest_command={} writer_largest_read_events={} writer_whole_ledger_queries={} connection_longest_wait_ms={} writer_largest_read_step={}",
            Millis(self.fact_store_ms),
            Millis(self.monitor_registry_ms),
            Millis(self.policy_host_ms),
            Millis(self.policy_dispatches_ms),
            Millis(self.policy_outcomes_ms),
            Millis(self.approvals_ms),
            Millis(self.runtime_state_ms),
            Millis(self.recovery_ms),
            self.writer.commands,
            Millis(longest_ms),
            longest_command,
            self.writer.largest_read_events,
            self.writer.whole_ledger_queries,
            Millis(self.connection_longest_wait_ms),
            self.largest_read_step.map_or("-", RecoveryStep::name),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actingcommand_ledger::LedgerWriterCommandKind;

    fn peak(commands: u64, longest_ms: u64, largest_read_events: u64) -> LedgerWriterPeak {
        LedgerWriterPeak {
            commands,
            longest: Some((
                LedgerWriterCommandKind::Query,
                Duration::from_millis(longest_ms),
            )),
            largest_read_events,
            whole_ledger_queries: 1,
        }
    }

    /// The line's members of the whole window are what one window over all its parts has, and the
    /// largest read is the step's whose part it came in; the first one's when another reads as many.
    #[test]
    fn the_largest_read_is_named_by_its_step_and_the_window_stays_whole() {
        let mut timing = StartupRecoveryTiming::default();
        timing.add_writer_peak(RecoveryStep::Between, peak(1, 3, 0));
        assert!(
            timing.to_string().ends_with(" writer_largest_read_step=-"),
            "{timing}"
        );
        timing.add_writer_peak(RecoveryStep::FactStore, peak(1, 40, 300));
        timing.add_writer_peak(RecoveryStep::Between, peak(2, 50, 12));
        timing.add_writer_peak(RecoveryStep::PolicyHost, peak(6, 9, 300));
        assert_eq!(
            timing.writer,
            LedgerWriterPeak {
                whole_ledger_queries: 4,
                ..peak(10, 50, 300)
            }
        );
        assert_eq!(timing.largest_read_step, Some(RecoveryStep::FactStore));
        let line = timing.to_string();
        assert!(
            line.contains(" writer_largest_read_events=300 ")
                && line.ends_with(" writer_largest_read_step=fact_store"),
            "{line}"
        );
        timing.add_writer_peak(RecoveryStep::RuntimeState, peak(1, 1, 301));
        assert_eq!(timing.largest_read_step, Some(RecoveryStep::RuntimeState));
    }

    #[test]
    fn a_load_past_the_budget_that_goes_on_has_a_line_of_its_own() {
        assert_eq!(
            fact_load_going_on_line(&LedgerReadOverrun {
                budget_ms: 1_000,
                elapsed_ms: 1_004,
            }),
            "actingd fact_store_load going_on read_ms=1004 read_budget_ms=1000"
        );
    }
}

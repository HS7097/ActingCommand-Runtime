// SPDX-License-Identifier: AGPL-3.0-only

//! `RuntimeOperation::StartReport` (Workflow #421 INST-2; #421 deploy design §4): what this
//! Runtime knows about its own start, kept in memory as the start goes and answered from there,
//! so the installer's post-start checks read no ledger and parse no log. Like a status read it
//! reads and appends nothing in the ledger.
//!
//! The start notes each part when it has it: the ledger open (its phases, the deadline, whether
//! it was slow, the owner read and the frame index note), how the tagged state was restored, the
//! recovery's time, the scheduling pauses restored and dropped, the run-time instructions
//! restored, those not restored (dropped or superseded) and (#421 S2-IF) those restored over a
//! default that changed, and its readiness. Every admitted dispatch is counted per instance. The
//! instances bound and the standard packs registered are read when the report is answered.
//!
//! Workflow #374 (since 0.12.205, `runtime-client` 56): the stages of `actingd start_stages` and
//! how long each instance's self-check took, answered to a request that asks for them.

use super::*;
use crate::recovery_timing::StartStageTimes;
use actingcommand_contract::{
    RuntimeStartReport, StartReportDispatches, StartReportOpen, StartReportPacks,
    StartReportPhases, StartReportSelfcheck, StartReportStages, StartReportTaggedState,
    StartReportTimings,
};

/// What this start noted about itself (memory only).
pub(super) struct StartFacts {
    started_at_unix_ms: u64,
    open: StartReportOpen,
    ready_at_unix_ms: Option<u64>,
    tagged_state: Option<StartReportTaggedState>,
    recovery_ms: Option<u64>,
    pauses_restored: u64,
    pauses_dropped: Vec<String>,
    instructions_restored: u64,
    instructions_dropped: Vec<String>,
    instructions_base_changed: Vec<String>,
    dispatches: BTreeMap<String, u64>,
    /// Since 0.12.205: the stages that ended, and the self-checks' times by instance alias.
    stages: StartStageTimes,
    selfchecks_ms: BTreeMap<String, u64>,
}

/// The stages that ended as the start report names them.
fn reported_stages(times: &StartStageTimes) -> StartReportStages {
    let of = |stage| times.member_ms(stage);
    StartReportStages {
        daemon_ms: of(StartStage::Daemon),
        owner_ms: of(StartStage::Owner),
        storage_ms: of(StartStage::Storage),
        ledger_open_ms: of(StartStage::LedgerOpen),
        frame_retention_ms: of(StartStage::FrameRetention),
        capacity_ms: of(StartStage::Capacity),
        prior_epochs_ms: of(StartStage::PriorEpochs),
        facts_ms: of(StartStage::Facts),
        shared_ms: of(StartStage::Shared),
        provider_ms: of(StartStage::Provider),
        resolve_ms: of(StartStage::Resolve),
        recover_ms: of(StartStage::Recovery),
        start_event_ms: of(StartStage::StartEvent),
        configure_ms: of(StartStage::Configure),
        settle_ms: of(StartStage::Settlement),
        restore_ms: of(StartStage::Restore),
        instances_ms: of(StartStage::Instances),
        publish_ms: of(StartStage::Publish),
    }
}

impl StartFacts {
    /// Since 0.12.205: how long the start took, as the report says it.
    fn timings(&self) -> StartReportTimings {
        let stages = reported_stages(&self.stages);
        StartReportTimings {
            stages,
            total_ms: stages.sum_ms(),
            selfchecks: self
                .selfchecks_ms
                .iter()
                .map(|(instance_alias, elapsed_ms)| StartReportSelfcheck {
                    instance_alias: instance_alias.clone(),
                    elapsed_ms: *elapsed_ms,
                })
                .collect(),
        }
    }

    /// When this start began: the daily summary of the Runtime's messages names it (Workflow #432
    /// AGT-2b), as the start report does.
    pub(super) fn started_at_unix_ms(&self) -> u64 {
        self.started_at_unix_ms
    }

    /// The facts of a start that began at `started_at_unix_ms` and opened its ledger as `timing`
    /// says, within `deadline_ms`; `slow` when the open passed its warning line.
    pub(super) fn new(
        started_at_unix_ms: u64,
        timing: &actingcommand_ledger::LedgerOpenTiming,
        deadline_ms: u64,
        slow: bool,
    ) -> Self {
        let phases = StartReportPhases {
            sql_read_ms: timing.sql_read_ms,
            verify_ms: timing.verify_ms,
            material_ms: timing.material_ms,
            restore_ms: timing.restore_ms,
            meta_ms: timing.meta_ms,
            tail_ms: timing.tail_ms,
            index_ms: timing.index_ms,
            import_ms: timing.import_ms,
        };
        Self {
            started_at_unix_ms,
            open: StartReportOpen {
                phases,
                sum_ms: phases.sum_ms(),
                deadline_ms,
                slow,
                owner_read_full: timing.owner_read_full.map(|full| full.as_str().to_owned()),
                index_note: timing
                    .frame_refs
                    .map(|note| note.outcome().code().as_str().to_owned()),
            },
            ready_at_unix_ms: None,
            tagged_state: None,
            recovery_ms: None,
            pauses_restored: 0,
            pauses_dropped: Vec::new(),
            instructions_restored: 0,
            instructions_dropped: Vec::new(),
            instructions_base_changed: Vec::new(),
            dispatches: BTreeMap::new(),
            stages: StartStageTimes::default(),
            selfchecks_ms: BTreeMap::new(),
        }
    }
}

impl HostShared {
    /// Notes how this start restored the tagged state (Workflow #422 LN-4).
    pub(super) fn note_start_tagged_state(&self, seeded: bool) -> RuntimeHostResult<()> {
        lock(&self.start_facts, HostLocation::StartRuntimeHost)?.tagged_state = Some(if seeded {
            StartReportTaggedState::Seed
        } else {
            StartReportTaggedState::Load
        });
        Ok(())
    }

    /// Notes the recovery's time (Workflow #381 R6).
    pub(super) fn note_start_recovery(&self, recovery_ms: Option<u64>) -> RuntimeHostResult<()> {
        lock(&self.start_facts, HostLocation::StartRuntimeHost)?.recovery_ms = recovery_ms;
        Ok(())
    }

    /// Notes the scheduling pauses the start restored and dropped (Workflow #361 B1): one
    /// `scheduling_pause_restored` or `scheduling_pause_dropped` outcome each, the dropped ones
    /// naming their `alias`.
    pub(super) fn note_start_pauses(&self, restore: &[Outcome]) -> RuntimeHostResult<()> {
        let mut facts = lock(&self.start_facts, HostLocation::StartRuntimeHost)?;
        for outcome in restore {
            if outcome.is(HostCode::SchedulingPauseDropped) {
                if let Some(alias) = outcome.value("alias").and_then(serde_json::Value::as_str)
                    && !facts.pauses_dropped.iter().any(|known| known == alias)
                {
                    facts.pauses_dropped.push(alias.to_owned());
                }
            } else if outcome.is(HostCode::SchedulingPauseRestored) {
                // PAUSE-EXPIRY: a pause the start did not restore because its deadline had come
                // (`scheduling_pause_expired`) is no restored one.
                facts.pauses_restored += 1;
            }
        }
        Ok(())
    }

    /// Notes the run-time instructions the start restored, the keys it did not restore
    /// (`config_override_dropped`, `config_override_superseded`) and (#421 S2-IF) the keys it
    /// restored although the default they override changed (`config_override_base_changed`),
    /// which `restored` counts (Workflow #387 D1b, §5.7).
    pub(super) fn note_start_instructions(
        &self,
        restored: usize,
        dropped: Vec<String>,
        base_changed: Vec<String>,
    ) -> RuntimeHostResult<()> {
        let mut facts = lock(&self.start_facts, HostLocation::StartRuntimeHost)?;
        facts.instructions_restored = u64::try_from(restored).unwrap_or(u64::MAX);
        for key in dropped {
            if !facts.instructions_dropped.contains(&key) {
                facts.instructions_dropped.push(key);
            }
        }
        for key in base_changed {
            if !facts.instructions_base_changed.contains(&key) {
                facts.instructions_base_changed.push(key);
            }
        }
        Ok(())
    }

    /// Notes that the start is ready, at `ready_at_unix_ms`.
    pub(super) fn note_start_ready(&self, ready_at_unix_ms: u64) -> RuntimeHostResult<()> {
        lock(&self.start_facts, HostLocation::StartRuntimeHost)?.ready_at_unix_ms =
            Some(ready_at_unix_ms);
        Ok(())
    }

    /// Notes the stages that ended so far (`times`, those of `actingd start_stages`): once before
    /// the Runtime says where it listens, so that the first client finds them, and once more with
    /// the last stage, which ends there.
    pub(super) fn note_start_stages(&self, times: StartStageTimes) -> RuntimeHostResult<()> {
        lock(&self.start_facts, HostLocation::StartRuntimeHost)?.stages = times;
        Ok(())
    }

    /// Adds `elapsed_ms` to how long the start's self-check of `instance_alias` took.
    pub(super) fn note_start_selfcheck(
        &self,
        instance_alias: &str,
        elapsed_ms: u64,
    ) -> RuntimeHostResult<()> {
        let mut facts = lock(&self.start_facts, HostLocation::StartRuntimeHost)?;
        let took_ms = facts
            .selfchecks_ms
            .entry(instance_alias.to_owned())
            .or_insert(0);
        *took_ms = took_ms.saturating_add(elapsed_ms);
        Ok(())
    }

    /// Counts one admitted dispatch on the instance `instance_alias`.
    pub(super) fn count_start_dispatch(&self, instance_alias: &str) -> RuntimeHostResult<()> {
        *lock(&self.start_facts, HostLocation::StartRuntimeHost)?
            .dispatches
            .entry(instance_alias.to_owned())
            .or_insert(0) += 1;
        Ok(())
    }

    /// The answer of `StartReport`: the facts the start noted, with the instances bound and the
    /// standard packs registered as they are now. Since 0.12.205 `with_timings` says whether the
    /// request asked how long the start took; without it the answer is the one of before.
    pub(super) fn start_report_read(
        &self,
        with_timings: bool,
    ) -> Result<OperationSuccess, RequestFailure> {
        let mut instances_bound = lock(
            &self.registered_instances,
            HostLocation::PrepareRegisteredInstances,
        )?
        .values()
        .map(|instance| instance.instance_alias.clone())
        .collect::<Vec<_>>();
        instances_bound.sort();
        instances_bound.dedup();
        let standard_packs = self
            .standard_packs
            .registered_counts()?
            .into_iter()
            .map(|(game, pack_count)| StartReportPacks {
                game,
                pack_count: u64::try_from(pack_count).unwrap_or(u64::MAX),
            })
            .collect::<Vec<_>>();
        let report = {
            let facts = lock(&self.start_facts, HostLocation::StartRuntimeHost)?;
            let mut pauses_dropped = facts.pauses_dropped.clone();
            pauses_dropped.sort();
            let mut instructions_dropped = facts.instructions_dropped.clone();
            instructions_dropped.sort();
            let mut instructions_base_changed = facts.instructions_base_changed.clone();
            instructions_base_changed.sort();
            RuntimeStartReport {
                owner_epoch: self.owner_epoch,
                started_at_unix_ms: facts.started_at_unix_ms,
                ready_at_unix_ms: facts.ready_at_unix_ms,
                open: facts.open.clone(),
                tagged_state: facts.tagged_state,
                recovery_ms: facts.recovery_ms,
                pauses_restored: facts.pauses_restored,
                pauses_dropped,
                instructions_restored: facts.instructions_restored,
                instructions_dropped,
                instructions_base_changed,
                instances_bound,
                standard_packs,
                dispatches_since_start: facts
                    .dispatches
                    .iter()
                    .map(|(instance_alias, count)| StartReportDispatches {
                        instance_alias: instance_alias.clone(),
                        count: *count,
                    })
                    .collect(),
                // Workflow #429 R-7a (register §1.233): the player hold members are R-7b's to
                // fill; R-7a's Runtime restores no hold, so they are never on the wire.
                player_holds_restored: Vec::new(),
                player_holds_dropped: Vec::new(),
                player_hold_not_durable: false,
                timings: with_timings.then(|| facts.timings()),
            }
        };
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::StartReport {
                report: Box::new(report),
            },
            failure_outcome: None,
        })
    }
}

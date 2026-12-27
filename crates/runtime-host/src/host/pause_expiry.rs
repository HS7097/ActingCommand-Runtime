// SPDX-License-Identifier: AGPL-3.0-only

//! PAUSE-EXPIRY (`contracts/scheduling-pause.md`, "Persistence and expiry"): a tool's instance
//! hold whose request gave it a deadline (`PauseScheduling.expires_at_unix_ms`) is lifted by the
//! Runtime itself once the Runtime's clock reaches that deadline, so that an instance a tool or an
//! agent held and never handed back returns to the scheduler.
//!
//! - **Who finds it.** The lease sweep's step [`HostShared::expire_scheduling_pauses`], on the
//!   Runtime's clock, at every tick. A blackout that covers the instance holds the lift back (the
//!   Runtime's own work is quiet in a blackout); the first tick after it lifts the pause.
//! - **A pause not yet `released`** (its request's stages still run) is lifted in the step the way
//!   a person's resume lifts a `stand` pause midway: under the persist gate, its mark that it lifts
//!   without a reconnect taken with the hand-back's close under the pause table's lock (a close
//!   already begun leaves the lift to a later tick, once the stage is `released`), and no
//!   reconnect. The request's stages end at their next check answering `scheduling_pause_expired`.
//!   An instance whose device system has no backend in this build is lifted so in every stage: it
//!   has nothing to reconnect.
//! - **A `released` pause** is lifted on a claim of the Runtime's own (a minted holder on the
//!   Runtime's fixed connection, the resume's own kind `resume_reconnect`: an operator's entry,
//!   which the closed gate does not hold back), queued only while nothing holds or waits for the
//!   instance's device, so it never waits behind another party's work (a member of a device group
//!   of several waits for its whole device to be free, as an unavailable instance's probe does).
//!   On the device's worker, with the key in hand, under the persist gate: the pause still held at
//!   its revision with the same deadline, and the deadline come; then the release's hand-over of an
//!   entry whose `start_paused` is not applied yet (the instance held again with `instance.added`,
//!   as every release does), else the lift (its rows recorded first) and the record
//!   `scheduling_pause_expired`; then the instance's reconnect as a resume makes it
//!   (`prepare_on_operator_claim`: the close of a kept session, the opens, the self-check and the
//!   availability they gate) and the key's release.
//! - **Fault isolation.** Nothing of one instance's lift leaves the step: a failure that is not
//!   fatal is said once per pause and code in the daemon's log, as a skipped background step is,
//!   and that pause's lift rests `SCHEDULING_PAUSE_RETRY_INTERVAL` on the Runtime's clock before it
//!   is tried again, while every other pause's goes on. Only a failure of the whole (a poisoned
//!   lock, a latched condition, a write the ledger gave up on) is returned, which stops the Runtime
//!   as every step of the sweep does. The claim's run on the worker keeps the same rule.
//!
//! Since 0.12.196 (`realtime/run_out.rs`; `contracts/scheduling-pause.md`, "A battle that runs out"):
//! a pause under which a battle handed over ran out is lifted by this same step before its deadline,
//! once the battle was seen over ([`HostShared::end_pauses_early`]): on the same claim, with the same
//! reconnect and the same rest after a failure, its record `realtime_battle_left` in place of
//! `scheduling_pause_expired`. Since 0.12.197 so is one kept beside such a battle whose own application a
//! person let go or paused, its record `realtime_battle_let_go`.
//!
//! Since 0.12.197 (`realtime/at_deadline.rs`; `contracts/scheduling-pause.md`, "A takeover's deadline in a
//! battle"): a hold with a deadline that is a realtime takeover's is not lifted before the Runtime
//! looked at its battle. The claim of its lift makes that look, on its own key, and either replaces the
//! takeover's holds as a hand-over does or, after two looks one after another outside the battle, leaves
//! them to this step, which lifts them as before. Until then, and for `run_out_within_ms` at most, the
//! hold stands past its deadline, as one whose device is in use does, and every other due pause of the
//! device waits for it. A hold of any other kind is lifted as it was.
//!
//! Memory only: the attempts of the pauses due now, which of them wait for no deadline, and the looks
//! counted. A restart restores a pause with its deadline and lifts nothing of one whose deadline had
//! come (`scheduling_pause.rs`), but for the holds of a realtime takeover, which come back for that look.

use super::host_claims::{HostClaimWork, HostKey};
use super::lease::HostClaim;
use super::*;
use crate::codes::{HostCode, HostLocation, RealtimeCode};
use crate::time::RuntimeClockSample;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{InstancePauseStage, LeasePriority};

/// An instance pause that has a deadline, as the pause table holds it at a tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ExpiringPause {
    pub(super) alias: String,
    pub(super) revision: u64,
    pub(super) stage: InstancePauseStage,
    pub(super) expires_at_unix_ms: u64,
}

/// Since 0.12.196 (`realtime/run_out.rs`): why a pause under which a battle runs out is due before its
/// deadline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EarlyEnd {
    /// The battle was seen over: `realtime_battle_left`.
    BattleLeft,
    /// Since 0.12.197: the pause only stood beside the battle of another application of its device,
    /// which a person let go or paused: `realtime_battle_let_go`.
    BattleLetGo,
}

/// The attempts of one due pause's lift: its revision, the end of its rest after a failure (the
/// Runtime's monotonic clock), the failures already said in the daemon's log, and whether a claim
/// of its lift is queued or runs; since 0.12.196 why it is due before its deadline, if it is; since
/// 0.12.197 how many looks one after another at the battle of the realtime takeover it is a hold of
/// showed a page outside it, each but the last followed by a rest until the next.
#[derive(Debug, Default)]
pub(super) struct ExpiryAttempt {
    revision: u64,
    rests_until_monotonic_ms: Option<u64>,
    said: BTreeSet<&'static str>,
    in_flight: bool,
    ends_early: Option<EarlyEnd>,
    looks_outside: u32,
}

impl ExpiryAttempt {
    /// The attempts of `pause`'s lift in `attempts`, begun anew where those kept are another pause's.
    fn of<'a>(attempts: &'a mut PauseExpiryAttempts, pause: &ExpiringPause) -> &'a mut Self {
        let attempt = attempts.entry(pause.alias.clone()).or_default();
        if attempt.revision != pause.revision {
            *attempt = Self {
                revision: pause.revision,
                ..Self::default()
            };
        }
        attempt
    }
}

/// Per instance alias, the attempts of its pause's lift at its deadline.
pub(super) type PauseExpiryAttempts = BTreeMap<String, ExpiryAttempt>;

/// The payload of a claim of a `released` pause's lift at its deadline.
pub(super) struct PendingPauseExpiry {
    pub(super) instance_alias: String,
    pub(super) instance_id: InstanceId,
    pub(super) revision: u64,
    pub(super) expires_at_unix_ms: u64,
    pub(super) links: EventLinksDraft,
}

/// What a lift at a deadline did under the persist gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExpiryLift {
    /// The pause was lifted.
    Lifted,
    /// The pause was replaced by `instance.added` (an entry whose `start_paused` is not applied).
    HeldAgain,
    /// The pause is no longer held at that revision with that deadline, or its deadline has not
    /// come: nothing was done.
    Gone,
    /// Not on this path now: the hand-back of a pause not yet `released` has begun its close, or
    /// the pause the step would lift without a reconnect reached `released` meanwhile. A later tick
    /// lifts it, on the path of its stage then.
    NotNow,
}

/// Which of the lift's paths a caller takes (the module's documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LiftPath {
    /// The step's lift of a pause not yet `released`, without a reconnect.
    Midway,
    /// The step's lift of an instance without a backend, in any stage, without a reconnect.
    Inert,
    /// The claim's lift of a `released` pause on its key, which reconnects the instance after.
    OnKey,
}

/// A failure of a request's kind as the sweep reads it: a poisoned one is the whole Runtime's.
pub(super) fn sweep_error(failure: RequestFailure) -> RuntimeHostError {
    if failure.poison_runtime {
        (*failure.error).into_fatal()
    } else {
        *failure.error
    }
}

/// The mark that a claim of a pause's lift is queued or runs, ended when the claim's run ends,
/// however it ends (a panic of the worker included), so that the sweep queues the next one.
struct InFlight<'a> {
    attempts: &'a Mutex<PauseExpiryAttempts>,
    alias: &'a str,
    revision: u64,
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        if let Ok(mut attempts) = self.attempts.lock()
            && let Some(attempt) = attempts.get_mut(self.alias)
            && attempt.revision == self.revision
        {
            attempt.in_flight = false;
        }
    }
}

impl HostShared {
    /// The lease sweep's step (the module's documentation): every instance pause whose deadline
    /// the Runtime's clock has reached is lifted, each by its stage. A pause's own failure is
    /// contained here: said once per pause and code, its lift resting before the next try. Only a
    /// failure of the whole is returned.
    pub(super) fn expire_scheduling_pauses(&self) -> RuntimeHostResult<()> {
        if self.fatal.is_shutdown_requested() {
            return Ok(());
        }
        let expiring =
            lock(&self.scheduling_pause, HostLocation::ExpireSchedulingPauses)?.expiring();
        // The attempts of a pause no longer held with a deadline at that revision are forgotten.
        let due_early = {
            let mut attempts = lock(
                &self.pause_expiry_attempts,
                HostLocation::ExpireSchedulingPauses,
            )?;
            attempts.retain(|alias, attempt| {
                expiring
                    .iter()
                    .any(|pause| pause.alias == *alias && pause.revision == attempt.revision)
            });
            attempts
                .iter()
                .filter(|(_, attempt)| attempt.ends_early.is_some())
                .map(|(alias, _)| alias.clone())
                .collect::<BTreeSet<_>>()
        };
        // No pause has a deadline: the step reads not even the clock.
        if expiring.is_empty() {
            return Ok(());
        }
        let now = self.runtime_clock_sample()?;
        for pause in expiring {
            if pause.expires_at_unix_ms > now.unix_ms && !due_early.contains(&pause.alias) {
                continue;
            }
            match self.expire_due_pause(&pause, now) {
                Ok(()) => {}
                Err(error) if error.is_fatal() => return Err(error),
                Err(error) => self.rest_pause_expiry(&pause, &error, now.monotonic_ms)?,
            }
        }
        Ok(())
    }

    /// One due pause at a tick: nothing while a claim of its lift is queued or runs, while its
    /// rest after a failure lasts, or while a blackout covers its instance; a pause not yet
    /// `released`, or one of an instance without a backend, is lifted here without a reconnect;
    /// a `released` one has its claim queued once nothing holds or waits for the device. Since
    /// 0.12.197 a realtime takeover of the device whose deadline came has its battle settled first
    /// (`realtime/at_deadline.rs`): only its own claim is queued until then, every other pause waits.
    fn expire_due_pause(
        &self,
        pause: &ExpiringPause,
        now: RuntimeClockSample,
    ) -> RuntimeHostResult<()> {
        {
            let attempts = lock(
                &self.pause_expiry_attempts,
                HostLocation::ExpireSchedulingPauses,
            )?;
            if let Some(attempt) = attempts
                .get(&pause.alias)
                .filter(|attempt| attempt.revision == pause.revision)
                && (attempt.in_flight
                    || attempt
                        .rests_until_monotonic_ms
                        .is_some_and(|until| now.monotonic_ms < until))
            {
                return Ok(());
            }
        }
        // Tests: a lift made to fail as a failure of the Runtime that is not fatal does.
        #[cfg(test)]
        self.injected_pause_expiry_failure_for_test()?;
        let instance_id = self
            .resolve_instance(&pause.alias)
            .map_err(sweep_error)?
            .instance_id();
        if self.blackout_covering(instance_id, &pause.alias)?.is_some() {
            return Ok(());
        }
        let battle = match self.battle_at_deadline(instance_id, now.unix_ms) {
            Ok(battle) => battle,
            Err(failure) if failure.poison_runtime => return Err(sweep_error(failure)),
            // Which takeover is realtime cannot be read: the claim's run says it, and lifts the pause.
            Err(_) => None,
        };
        if battle.is_some_and(|battle| !battle.is_settled_by(&pause.alias)) {
            return Ok(());
        }
        let inert = self
            .without_device_backend(instance_id)
            .map_err(sweep_error)?;
        if pause.stage != InstancePauseStage::Released || inert {
            let path = if inert {
                LiftPath::Inert
            } else {
                LiftPath::Midway
            };
            return match self.lift_expired_pause(pause, instance_id, path)? {
                ExpiryLift::NotNow => Ok(()),
                ExpiryLift::Lifted | ExpiryLift::HeldAgain | ExpiryLift::Gone => {
                    lock(
                        &self.pause_expiry_attempts,
                        HostLocation::ExpireSchedulingPauses,
                    )?
                    .remove(&pause.alias);
                    Ok(())
                }
            };
        }
        if self.instance_occupancy(instance_id, now.unix_ms)?.is_some()
            || self.device_held_for(instance_id)?.is_some()
        {
            return Ok(());
        }
        self.mark_pause_expiry_in_flight(pause, true)?;
        let queued = self.queue_pause_expiry(pause, instance_id);
        if queued.is_err() {
            self.mark_pause_expiry_in_flight(pause, false)?;
        }
        queued
    }

    /// The lift of `pause` (of `instance_id`) at its deadline on `path`, under the persist gate and
    /// with the refusals read again there: the pause still held at its revision with the same
    /// deadline, and the deadline come on the Runtime's clock. On the step's `Midway` path the
    /// pause must not have reached `released` meanwhile (a later tick's claim then lifts and
    /// reconnects it); a pause not yet `released` also needs its hand-back's close not begun, and
    /// takes the mark that it lifts without a reconnect, as a person's resume of a `stand` pause
    /// does (`begin_resume_lift`; a lift that fails ends it). Then the release's hand-over of an
    /// unapplied `start_paused` entry, or the lift, its rows recorded first, and one record
    /// `scheduling_pause_expired` (`pause_reason`, `due_at_unix_ms`, `pause_stage`) under the pause
    /// request's links, else the instance's fresh system links, written under the gate with the
    /// change. Why it ends is noted under the same lock as the change itself (`note_end`; fix round
    /// 2, the review's G2: the stage read there, so a hold whose own stages reached `released`
    /// meanwhile, which outside the multi-Nemu gate the mark does not stop, gets no note), so that
    /// the stages its request may still run end answering it; a lift that fails before the change
    /// noted nothing. Nothing is reconnected here. Since 0.12.196 a pause whose battle was seen over is
    /// lifted so before its deadline, its record `realtime_battle_left`, of the same values; since
    /// 0.12.197 one kept beside a battle that was let go too, `realtime_battle_let_go`.
    fn lift_expired_pause(
        &self,
        pause: &ExpiringPause,
        instance_id: InstanceId,
        path: LiftPath,
    ) -> RuntimeHostResult<ExpiryLift> {
        let _persist = lock(
            &self.scheduling_pause_persist_gate,
            HostLocation::ExpireSchedulingPauses,
        )?;
        let now_unix_ms = self.runtime_clock_sample()?.unix_ms;
        let ends_early = self.ends_early(pause)?;
        let (mut prospective, links, expired, seen_stage, marked) = {
            let mut table = lock(&self.scheduling_pause, HostLocation::ExpireSchedulingPauses)?;
            let Some(held) = table
                .instance_state(&pause.alias)
                .filter(|held| held.revision == pause.revision)
            else {
                return Ok(ExpiryLift::Gone);
            };
            if table.expiry_of(&pause.alias) != Some(pause.expires_at_unix_ms)
                || (now_unix_ms < pause.expires_at_unix_ms && ends_early.is_none())
            {
                return Ok(ExpiryLift::Gone);
            }
            let released = held.stage == InstancePauseStage::Released;
            match path {
                LiftPath::Midway if released => return Ok(ExpiryLift::NotNow),
                LiftPath::OnKey if !released => return Ok(ExpiryLift::Gone),
                LiftPath::Midway | LiftPath::Inert | LiftPath::OnKey => {}
            }
            let marked = !released;
            if marked && !table.begin_resume_lift(&pause.alias) {
                return Ok(ExpiryLift::NotNow);
            }
            let ended = match ends_early {
                Some(EarlyEnd::BattleLeft) => RealtimeCode::BattleLeft.code(),
                Some(EarlyEnd::BattleLetGo) if now_unix_ms < pause.expires_at_unix_ms => {
                    RealtimeCode::BattleLetGo.code()
                }
                Some(EarlyEnd::BattleLetGo) | None => HostCode::SchedulingPauseExpired.code(),
            };
            let expired = Outcome::new(ended)
                .pause_reason(held.pause_reason.as_str())
                .due_at_unix_ms(pause.expires_at_unix_ms);
            let links = table.pause_links_of(&pause.alias);
            (table.clone(), links, expired, held.stage, marked)
        };
        // Tests (fix round 2, the review's G2): a lift of a pause not yet `released` between its
        // first look at the table and the lock that lifts it.
        #[cfg(test)]
        if marked {
            self.in_midway_expiry_lift_for_test()?;
        }
        // Fix round 2 (the review's G2): the end noted under the lock of the change, with the stage
        // the pause had reached then.
        let lifted = (|| -> Result<(ExpiryLift, Option<Outcome>), RequestFailure> {
            if let Some(held) = self.hold_start_pause_at_release_noting(
                &pause.alias,
                instance_id,
                &mut prospective,
                Some((pause.revision, &expired)),
            )? {
                return Ok((ExpiryLift::HeldAgain, held.noted));
            }
            prospective.lift_instance(&pause.alias)?;
            self.persist_scheduling_pauses(&prospective)?;
            let mut table = lock(&self.scheduling_pause, HostLocation::ExpireSchedulingPauses)?;
            let noted = table.note_end(&pause.alias, pause.revision, expired.clone());
            table.lift_instance(&pause.alias)?;
            Ok((ExpiryLift::Lifted, noted))
        })();
        match lifted {
            Ok((lift, noted)) => {
                let end = noted.unwrap_or_else(|| expired.pause_stage(seen_stage));
                self.record_pause_moment(self.pause_record_links(links, instance_id), end);
                // Workflow #526 rest quiet, fix round 1: as after a resume.
                self.front_after_pause(Some(instance_id))?;
                Ok(lift)
            }
            // The pause still holds: the mark goes; no end was noted before the change.
            Err(failure) => {
                if marked {
                    lock(&self.scheduling_pause, HostLocation::ExpireSchedulingPauses)?
                        .end_resume_lift(&pause.alias);
                }
                Err(sweep_error(failure))
            }
        }
    }

    /// Queues the lift of the `released` pause `pause` of `instance_id` on a claim of the Runtime's
    /// own: a minted holder on the Runtime's fixed connection, the scheduler's lease time and the
    /// resume's own claim kind (`resume_reconnect`, an operator's: no new claim kind), as a
    /// deferred resume's reconnect is queued. Granted at once on a free device (the step queues it
    /// only then), its payload goes to the device's worker
    /// ([`Self::run_pause_expiry`]); a refusal of the queue is recorded as the claim's and returned.
    fn queue_pause_expiry(
        &self,
        pause: &ExpiringPause,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<()> {
        let resolved = self.resolve_instance(&pause.alias).map_err(sweep_error)?;
        let issuer = self.events.issuer();
        let holder_id = *issuer
            .mint_holder_id()
            .map_err(|_| runtime_identifier_error())?
            .transport();
        let causation_id = issuer
            .mint_causation_id()
            .map_err(|_| runtime_identifier_error())?;
        let (actor, source) = scheduled_request_transport_origin(resolved.provenance());
        let request = RuntimeRequest::new(
            issuer
                .mint_request_id()
                .map_err(|_| runtime_identifier_error())?,
            issuer
                .mint_correlation_id()
                .map_err(|_| runtime_identifier_error())?,
            Some(causation_id),
            actor,
            source,
            unix_ms_now()?,
            RuntimeOperation::AcquireLease {
                instance_alias: pause.alias.clone(),
                holder_id,
            },
        )
        .map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::HostKeyRequestInvalid,
                HostLocation::ExpireSchedulingPauses,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let connection_id =
            ConnectionId::new(STARTUP_PACKAGE_CONNECTION_VALUE).map_err(|error| {
                RuntimeHostError::scheduler(HostLocation::ExpireSchedulingPauses, &error)
            })?;
        let lease_ttl_ms = lock(&self.scheduler, HostLocation::ExpireSchedulingPauses)?
            .config()
            .lease_ttl_ms;
        let links = self
            .events
            .system_links()?
            .with_instance_id(issuer.issue_registered_instance(instance_id))
            .with_causation_id(causation_id);
        self.request_host_claim_work(
            HostClaim {
                request: &request,
                instance_alias: &pause.alias,
                holder_id,
                connection_id,
                kind: ClaimKind::ResumeReconnect,
                priority: LeasePriority::Normal,
                lease_ttl_ms,
            },
            HostClaimWork::PauseExpiry(PendingPauseExpiry {
                instance_alias: pause.alias.clone(),
                instance_id,
                revision: pause.revision,
                expires_at_unix_ms: pause.expires_at_unix_ms,
                links,
            }),
        )
        .map_err(sweep_error)
    }

    /// A granted claim of [`Self::queue_pause_expiry`] on the device's worker: nothing at a
    /// shutdown or while a blackout covers the instance (the first tick after it queues the lift
    /// again); else the lift under the persist gate ([`Self::lift_expired_pause`]), and after a
    /// lift the instance's reconnect on the claim's key, as a resume reconnects it, which lets the
    /// key go; a pause no longer due or held again releases the key at once. A lift that fails
    /// without being fatal releases the key, is said once and rests as the sweep's own does. Only a
    /// fatal failure is returned. The claim's mark ends however its run ends. Since 0.12.197 a realtime
    /// takeover of the device whose deadline came has its battle settled instead, on this key, while it
    /// is not ([`Self::settle_battle_at_deadline`]).
    pub(super) fn run_pause_expiry(
        &self,
        pending: &PendingPauseExpiry,
        key: HostKey,
    ) -> RuntimeHostResult<()> {
        let _in_flight = InFlight {
            attempts: &self.pause_expiry_attempts,
            alias: &pending.instance_alias,
            revision: pending.revision,
        };
        if self.fatal.is_shutdown_requested()
            || self
                .blackout_covering(pending.instance_id, &pending.instance_alias)?
                .is_some()
        {
            return self.release_host_key(&key);
        }
        let pause = ExpiringPause {
            alias: pending.instance_alias.clone(),
            revision: pending.revision,
            stage: InstancePauseStage::Released,
            expires_at_unix_ms: pending.expires_at_unix_ms,
        };
        let now_unix_ms = self.runtime_clock_sample()?.unix_ms;
        let battle = match self.battle_at_deadline(pending.instance_id, now_unix_ms) {
            Ok(battle) => battle,
            Err(failure) if failure.poison_runtime => return Err(sweep_error(failure)),
            Err(failure) => {
                // Said here, once for the lift: the pause ends as one that is no realtime takeover's.
                self.fatal.report_skipped(&failure.error.outcome());
                None
            }
        };
        let ended = match battle {
            Some(battle) => self.settle_battle_at_deadline(&pause, &battle, &key),
            None => match self.lift_expired_pause(&pause, pending.instance_id, LiftPath::OnKey) {
                Ok(ExpiryLift::Lifted) => return self.reconnect_expired_pause(pending, &key),
                Ok(ExpiryLift::HeldAgain | ExpiryLift::Gone | ExpiryLift::NotNow) => {
                    return self.release_host_key(&key);
                }
                Err(error) => Err(error),
            },
        };
        match ended {
            Ok(()) => Ok(()),
            Err(error) if error.is_fatal() => Err(error),
            Err(error) => {
                let released = self.release_host_key(&key);
                let now = self.runtime_clock_sample()?;
                self.rest_pause_expiry(&pause, &error, now.monotonic_ms)?;
                released
            }
        }
    }

    /// The reconnect of an instance whose `released` pause was lifted at its deadline, on the
    /// claim's key: the preparation phase of an instance resume's reconnect, shown as a reconnect
    /// of the claim's own request, which releases the key (to the ladder a failed preparation
    /// admitted, else after cancelling the instance's queued startup claim). A failed reconnect does
    /// not put the pause back and is not tried again: its records say it, and the instance stays
    /// unavailable until a self-check passes. A failure of the request's kind is recorded once and
    /// the key, if still held, released; only a fatal one is returned.
    fn reconnect_expired_pause(
        &self,
        pending: &PendingPauseExpiry,
        key: &HostKey,
    ) -> RuntimeHostResult<()> {
        let validated = key.request.validate().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::HostKeyRequestInvalid,
                HostLocation::RunSchedulingPauseExpiry,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let reconnected = {
            let _activity = self.begin_instance_activity(
                pending.instance_id,
                super::instance_activity::ActivityStart::Reconnect {
                    request_id: key.request.request_id(),
                },
            )?;
            self.prepare_on_operator_claim(
                &validated,
                key.request.request_id(),
                &pending.instance_alias,
                pending.instance_id,
                &key.token,
                key.connection_id,
            )
        };
        match reconnected {
            Ok(_) => Ok(()),
            Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                Err(*failure.error)
            }
            Err(failure) => {
                self.append_lifecycle_failure(
                    RuntimeLifecycleFailureStage::OperationCleanup,
                    RuntimeLifecycleFailure::Host(&failure.error),
                    pending.links.clone(),
                    None,
                )?;
                self.release_host_key(key)
            }
        }
    }

    /// Since 0.12.196 (`realtime/run_out.rs`): nothing keeps `pauses`, under which a battle ran out, for the
    /// reason `end`, so each of them, while it is held at its revision, is lifted at the next tick as one
    /// whose deadline came is. The first reason a pause is given stands.
    pub(super) fn end_pauses_early(
        &self,
        pauses: &[ExpiringPause],
        end: EarlyEnd,
    ) -> RuntimeHostResult<()> {
        if pauses.is_empty() {
            return Ok(());
        }
        let mut attempts = lock(
            &self.pause_expiry_attempts,
            HostLocation::ExpireSchedulingPauses,
        )?;
        for pause in pauses {
            ExpiryAttempt::of(&mut attempts, pause)
                .ends_early
                .get_or_insert(end);
        }
        Ok(())
    }

    /// Since 0.12.196: why `pause` is due before its deadline, if it is.
    fn ends_early(&self, pause: &ExpiringPause) -> RuntimeHostResult<Option<EarlyEnd>> {
        Ok(lock(
            &self.pause_expiry_attempts,
            HostLocation::ExpireSchedulingPauses,
        )?
        .get(&pause.alias)
        .filter(|attempt| attempt.revision == pause.revision)
        .and_then(|attempt| attempt.ends_early))
    }

    /// Since 0.12.197 (`realtime/at_deadline.rs`): how many looks one after another at the battle of the
    /// realtime takeover that the pause of `alias` at `revision` is the hold of showed a page outside it.
    pub(super) fn looks_outside_battle(
        &self,
        alias: &str,
        revision: u64,
    ) -> RuntimeHostResult<u32> {
        Ok(lock(
            &self.pause_expiry_attempts,
            HostLocation::ExpireSchedulingPauses,
        )?
        .get(alias)
        .filter(|attempt| attempt.revision == revision)
        .map_or(0, |attempt| attempt.looks_outside))
    }

    /// Since 0.12.197: one more such look at the battle of `pause`; while they are fewer than `enough` its
    /// lift rests until `next_look_monotonic_ms`, as after a failure. The one that makes them enough
    /// settles every pause of `takeover` with it: those of the takeover that `pause` is a hold of.
    pub(super) fn count_look_outside_battle(
        &self,
        pause: &ExpiringPause,
        takeover: &[ExpiringPause],
        (enough, next_look_monotonic_ms): (u32, u64),
    ) -> RuntimeHostResult<()> {
        let mut attempts = lock(
            &self.pause_expiry_attempts,
            HostLocation::ExpireSchedulingPauses,
        )?;
        let attempt = ExpiryAttempt::of(&mut attempts, pause);
        attempt.looks_outside = attempt.looks_outside.saturating_add(1);
        if attempt.looks_outside < enough {
            attempt.rests_until_monotonic_ms = Some(next_look_monotonic_ms);
            return Ok(());
        }
        for settled in takeover {
            ExpiryAttempt::of(&mut attempts, settled).looks_outside = enough;
        }
        Ok(())
    }

    /// Marks whether a claim of the lift of `pause` is queued or runs.
    fn mark_pause_expiry_in_flight(
        &self,
        pause: &ExpiringPause,
        in_flight: bool,
    ) -> RuntimeHostResult<()> {
        let mut attempts = lock(
            &self.pause_expiry_attempts,
            HostLocation::ExpireSchedulingPauses,
        )?;
        ExpiryAttempt::of(&mut attempts, pause).in_flight = in_flight;
        Ok(())
    }

    /// A lift of `pause` failed with `error`, a failure that is not fatal: the daemon's log says it
    /// once per pause and code, as a skipped background step is said, and the pause's lift rests
    /// `SCHEDULING_PAUSE_RETRY_INTERVAL` from `now_monotonic_ms`, the Runtime's clock. No ledger
    /// record: the pause holds as before, and the lift is tried again.
    fn rest_pause_expiry(
        &self,
        pause: &ExpiringPause,
        error: &RuntimeHostError,
        now_monotonic_ms: u64,
    ) -> RuntimeHostResult<()> {
        let rest_ms =
            u64::try_from(self.scheduling_pause_retry_interval().as_millis()).unwrap_or(u64::MAX);
        let say = {
            let mut attempts = lock(
                &self.pause_expiry_attempts,
                HostLocation::ExpireSchedulingPauses,
            )?;
            let attempt = ExpiryAttempt::of(&mut attempts, pause);
            attempt.rests_until_monotonic_ms = Some(now_monotonic_ms.saturating_add(rest_ms));
            attempt.said.insert(error.code())
        };
        if say {
            self.fatal.report_skipped(&error.outcome());
        }
        Ok(())
    }

    /// An instance pause of `instance_id` cancels every claim of a lift at a deadline of the
    /// instance that still waits in its device's queue (`scheduler.denied lease.queue_cancelled`
    /// under the claim's request, its payload forgotten), before its hand-back reads the queued
    /// entries, as it cancels a deferred resume's reconnect: such a claim is an operator's entry.
    /// A claim granted before its cancellation finds the pause it was queued for gone and does
    /// nothing. Only a failure of the Runtime is returned.
    pub(super) fn cancel_pause_expiry_claims(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<()> {
        let claims = lock(&self.host_claim_work, HostLocation::ExpireSchedulingPauses)?
            .iter()
            .filter_map(|(claim, work)| match work {
                HostClaimWork::PauseExpiry(pending) if pending.instance_id == instance_id => {
                    Some((*claim, pending.instance_alias.clone(), pending.revision))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        for (claim, alias, revision) in claims {
            let connection_id =
                ConnectionId::new(STARTUP_PACKAGE_CONNECTION_VALUE).map_err(|error| {
                    RuntimeHostError::scheduler(HostLocation::ExpireSchedulingPauses, &error)
                })?;
            if !self.cancel_host_claim(instance_id, claim, connection_id)? {
                continue;
            }
            let mut attempts = lock(
                &self.pause_expiry_attempts,
                HostLocation::ExpireSchedulingPauses,
            )?;
            if let Some(attempt) = attempts.get_mut(&alias)
                && attempt.revision == revision
            {
                attempt.in_flight = false;
            }
        }
        Ok(())
    }

    /// PAUSE-EXPIRY fix round 2 (the review's G2), tests: runs, once, the hook a test set for the
    /// lift at a deadline of a pause not yet `released`, after its first look at the table and
    /// before the lock that lifts it (the persist gate held).
    #[cfg(test)]
    fn in_midway_expiry_lift_for_test(&self) -> RuntimeHostResult<()> {
        let hook = lock(
            &self.midway_expiry_lift_hook_for_test,
            HostLocation::ExpireSchedulingPauses,
        )?
        .take();
        if let Some(hook) = hook {
            hook();
        }
        Ok(())
    }

    /// PAUSE-EXPIRY, tests: while the test's count of them lasts, a due pause's lift at a tick
    /// fails as a failure of the Runtime that is not fatal does.
    #[cfg(test)]
    fn injected_pause_expiry_failure_for_test(&self) -> RuntimeHostResult<()> {
        let injected = self
            .pause_expiry_failures_for_test
            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                count.checked_sub(1)
            })
            .is_ok();
        if injected {
            return Err(RuntimeHostError::request(
                crate::codes::test_spellings::TestCode::PauseExpiryFailedForTest,
                HostLocation::ExpireSchedulingPauses,
                RuntimeErrorCode::InvalidRequest,
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
impl RuntimeHost {
    /// PAUSE-EXPIRY, tests: the next `count` lifts of due pauses at the sweep's ticks fail as a
    /// failure of the Runtime that is not fatal does, one each.
    pub(crate) fn fail_next_pause_expiries_for_test(&self, count: u64) -> RuntimeHostResult<()> {
        self.shared_ref(HostLocation::ExpireSchedulingPauses)?
            .pause_expiry_failures_for_test
            .store(count, Ordering::Release);
        Ok(())
    }

    /// PAUSE-EXPIRY, tests: one tick of the lift of the due pauses at the host clock, as the lease
    /// sweep runs it (the sweep's own ticks go on beside it).
    pub(crate) fn pause_expiry_tick_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(HostLocation::ExpireSchedulingPauses)?
            .expire_scheduling_pauses()
    }

    /// PAUSE-EXPIRY fix round 2 (the review's G2), tests: runs `hook` once, on the request's
    /// thread, when a person's pause that displaces a hold has copied the table and recorded its
    /// rows, before it takes the table itself.
    pub(crate) fn run_before_displacement_takes_the_table_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::PauseInstanceScheduling)?;
        *lock(
            &shared.displacement_hook_for_test,
            HostLocation::PauseInstanceScheduling,
        )? = Some(hook);
        Ok(())
    }

    /// PAUSE-EXPIRY fix round 2 (the review's G2), tests: runs `hook` once, on the thread of the
    /// lift, when the lift at a deadline of a pause not yet `released` has looked at the table and
    /// not yet taken the lock that lifts it.
    pub(crate) fn run_in_midway_expiry_lift_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::ExpireSchedulingPauses)?;
        *lock(
            &shared.midway_expiry_lift_hook_for_test,
            HostLocation::ExpireSchedulingPauses,
        )? = Some(hook);
        Ok(())
    }

    /// PAUSE-EXPIRY fix round 2 (the review's G2), tests: how many ends of holds the pause table
    /// keeps noted for stages still to take them.
    pub(crate) fn noted_pause_ends_for_test(&self) -> RuntimeHostResult<usize> {
        Ok(lock(
            &self
                .shared_ref(HostLocation::ExpireSchedulingPauses)?
                .scheduling_pause,
            HostLocation::ExpireSchedulingPauses,
        )?
        .noted_ends_for_test())
    }
}

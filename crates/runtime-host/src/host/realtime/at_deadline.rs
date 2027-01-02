// SPDX-License-Identifier: AGPL-3.0-only

//! A realtime takeover whose deadline comes before anybody handed it over (since 0.12.197; the owner's
//! direction of 12-27 that it is then treated as one handed over; the coordinator's rulings of 12-28 on
//! it; `contracts/scheduling-pause.md`, "A takeover's deadline in a battle"). The lease sweep finds the
//! deadline and queues the claim that lifts the hold (`pause_expiry.rs`); while the takeover's battle is
//! not settled, that claim settles it instead, on its own key
//! ([`HostShared::settle_battle_at_deadline`]): the resume judged as a `hand_over` judges it.
//!
//! | the judgement | the takeover's holds |
//! |---|---|
//! | paused, resumed and seen running; or running at the start | replaced by `takeover.running_out`, the battle watched (`run_out.rs`) |
//! | the resume not pressed, or not confirmed; no frame; a package that does not load | the same, with the warning `realtime_hand_over_unresumed` |
//! | another page of the package before anything was pressed | stand; the second such look one after another leaves them to the lift |
//!
//! **Two looks.** Nobody is there to say that the battle is over, so one frame does not end the hold.
//! After the first look outside the battle the hold stands past its deadline and its lift rests until the
//! next, `scheduling.realtime.look_interval_ms` later, as it does after a failure; nothing is dispatched
//! to the application meanwhile. After the second the sweep lifts the hold as it always did, reconnect
//! and record `scheduling_pause_expired` included. The count is in memory: a restart begins it anew.
//!
//! **How long a look is waited for.** A device in use or a blackout keeps the looks away. Once the pause
//! that would have taken the hold's place at the deadline would be over too, `run_out_within_ms` after it,
//! nothing is looked at any more ([`may_still_run`]): the hold ends as any other, once its device is free
//! and no blackout covers it, and the device's other pauses wait for it no longer.
//!
//! **Several applications of one device.** While a realtime takeover's battle is not settled no other
//! due pause of its device is lifted ([`HostShared::battle_at_deadline`]), so that no other application's
//! task takes the game from the front; the holds of the same takeover are replaced with its own. Of
//! several takeovers declared realtime the one declared last, the one the agent played, comes first. Two
//! looks that showed its own game outside the battle settle every other application declared realtime
//! under the same takeover: that game was at the front, so a look at another, whose package knows none of
//! its pages, would only take them for a battle it cannot make out.
//!
//! **What says so.** Each application whose hold was replaced writes one `realtime_hand_over_at_deadline`,
//! as every end of a pause is written, with the warning linked to the battle's own; the daemon's log says
//! each warning, for which there is no receipt here.
//!
//! **A hand-over at the same time.** Both replace the holds under the persist gate, and whichever takes
//! it second finds them replaced: the request answers that pause (`run_out.rs`,
//! [`HostShared::run_out_begun_already`]), the claim here finds its hold gone and does nothing.
//!
//! **A restart** meanwhile brings the holds back though their deadline has come
//! ([`HostShared::battle_outlasts_deadline`]), as long as a look is waited for.

use super::super::host_claims::HostKey;
use super::super::pause_expiry::{ExpiringPause, sweep_error};
use super::run_out::{CLEAR_LOOKS, look_request_invalid, takeover_holds};
use super::*;
use crate::codes::HostLocation;

/// The place of every step of the claim's run.
const PLACE: HostLocation = HostLocation::RunSchedulingPauseExpiry;

/// A realtime takeover whose deadline has come, its battle not settled yet.
pub(in crate::host) struct BattleAtDeadline {
    row: HoldRow,
    /// Whether every application of the device the takeover holds has handed its device back.
    quiet: bool,
}

impl BattleAtDeadline {
    /// Whether the claim of the pause of `alias` settles it now: that pause is the hold of the battle's own
    /// application, and none of the takeover's holds still runs its stages.
    pub(in crate::host) fn is_settled_by(&self, alias: &str) -> bool {
        self.quiet && self.row.instance_alias == alias
    }
}

/// Whether the battle of a takeover whose deadline `due_unix_ms` has come is still looked at, at
/// `now_unix_ms`: the pause that would have taken its hold's place at the deadline, `within_ms` long, would
/// not have ended yet.
const fn may_still_run(due_unix_ms: u64, within_ms: u64, now_unix_ms: u64) -> bool {
    now_unix_ms < due_unix_ms.saturating_add(within_ms)
}

/// What the look at a battle at its takeover's deadline pressed and saw, and why the battle was not seen
/// running, where it was not.
struct LookAtDeadline {
    presses: u64,
    ran: bool,
    shortfall: Option<Outcome>,
}

impl LookAtDeadline {
    /// A look that saw and pressed nothing, for the reason `failure`.
    fn failed(failure: &RequestFailure) -> Self {
        Self {
            presses: 0,
            ran: false,
            shortfall: Some(failure.error.outcome()),
        }
    }
}

impl HostShared {
    /// The realtime takeover of the device of `instance_id` whose battle is settled before any due pause
    /// of that device is lifted: declared realtime, its hold the application's pause, its deadline
    /// come at `now_unix_ms` and not so long ago that its battle is looked at no more
    /// ([`may_still_run`]), and not yet settled by two looks one after another outside the battle. Of
    /// several the one declared last; none under the Runtime's own `takeover.running_out`, whose deadline
    /// is the battle's end.
    pub(in crate::host) fn battle_at_deadline(
        &self,
        instance_id: InstanceId,
        now_unix_ms: u64,
    ) -> Result<Option<BattleAtDeadline>, RequestFailure> {
        let mut rows = self.realtime_hold_rows()?;
        rows.retain(|row| {
            row.hold.due_unix_ms <= now_unix_ms
                && row.hold.reason.as_str() != TAKEOVER_RUNNING_OUT_PAUSE_REASON
        });
        if rows.is_empty() {
            return Ok(None);
        }
        let within_ms = self.realtime_run_out_config()?.run_out_within_ms;
        rows.retain(|row| may_still_run(row.hold.due_unix_ms, within_ms, now_unix_ms));
        let device = self.device_aliases(instance_id)?;
        let mut due = Vec::new();
        {
            let table = lock(&self.scheduling_pause, PLACE)?;
            for row in rows {
                let alias = row.instance_alias.as_str();
                let Some(held) = table.instance_state(alias) else {
                    continue;
                };
                let counts = hold_of(&seen_pause(&table, alias), &row.hold.reason).as_ref()
                    == Some(&row.hold);
                if !counts || !device.iter().any(|member| member == alias) {
                    continue;
                }
                let quiet = takeover_holds(&table, alias, &device, &row.hold).is_ok();
                due.push((held.revision, BattleAtDeadline { row, quiet }));
            }
        }
        let mut unsettled = Vec::new();
        for (revision, battle) in due {
            if self.looks_outside_battle(&battle.row.instance_alias, revision)? < CLEAR_LOOKS {
                unsettled.push(battle);
            }
        }
        Ok(unsettled
            .into_iter()
            .max_by_key(|battle| battle.row.since_unix_ms))
    }

    /// The claim of the lift of `pause`, granted with `key` while `battle` of its device is not settled
    /// (the module's description). A claim that is not the battle's, or that comes before the takeover's
    /// holds are quiet, does nothing. A package that is not in memory is loaded with the device let go,
    /// and a later tick looks. A failure that is not fatal, the holds then standing, is the claim's.
    pub(in crate::host) fn settle_battle_at_deadline(
        &self,
        pause: &ExpiringPause,
        battle: &BattleAtDeadline,
        key: &HostKey,
    ) -> RuntimeHostResult<()> {
        let alias = pause.alias.as_str();
        if !battle.is_settled_by(alias) {
            return self.release_host_key(key);
        }
        let row = &battle.row;
        let provenance = self
            .resolve_instance(alias)
            .map_err(sweep_error)?
            .provenance();
        let request = key.request.validate().map_err(|_| look_request_invalid())?;
        let kept = lock(&self.realtime_observers, PLACE)?
            .remove(alias)
            .filter(|kept| kept.row == *row);
        let Some(mut declared) = kept else {
            self.release_host_key(key)?;
            return match self.reloaded_observer(alias, row) {
                Ok(loaded) => self
                    .keep_realtime_observer(alias, loaded)
                    .map_err(sweep_error),
                Err(failure) if failure.poison_runtime => Err(sweep_error(failure)),
                Err(failure) => self.hand_over_at_deadline(row, LookAtDeadline::failed(&failure)),
            };
        };
        let OnLease { judged, fault, ran } = self.judged_on_lease(
            RealtimeRequest {
                original: &key.request,
                request: &request,
                named: None,
                holder_id: key.token.holder_id(),
                connection_id: key.connection_id,
            },
            (alias, &row.hold),
            (&key.token, provenance),
            &mut declared,
            &RealtimeAction::HandOver,
        );
        self.keep_realtime_observer(alias, declared)
            .map_err(sweep_error)?;
        #[cfg(test)]
        self.at_hand_over_moment_for_test(HandOverMoment::LookedAtDeadline)?;
        let look = match judged {
            Ok(judgements) if judgements.found_no_battle() => {
                let interval_ms = self.realtime_run_out_config()?.look_interval_ms;
                let next_look = self.monotonic_ms()?.saturating_add(interval_ms);
                let takeover = self.pauses_of_takeover(row)?;
                self.count_look_outside_battle(pause, &takeover, (CLEAR_LOOKS, next_look))?;
                return self.release_host_key(key);
            }
            Ok(judgements) => {
                let answer = judgements.into_answer(alias, None);
                let presses = answer
                    .judgement
                    .as_deref()
                    .map_or(0, |judged| judged.presses);
                let shortfall = match judged_failure(&answer, fault) {
                    Ok(shortfall) => shortfall.map(|error| error.outcome()),
                    Err(failure) => Some(failure.error.outcome()),
                };
                LookAtDeadline {
                    presses,
                    ran,
                    shortfall,
                }
            }
            // It poisons the Runtime: the payload's, contained at the worker's root with the key.
            Err(failure) if failure.poison_runtime => return Err(sweep_error(failure)),
            Err(failure) => LookAtDeadline::failed(&failure),
        };
        // A stop cut the look short: the holds stand, and the next start brings them back to look again.
        if look.shortfall.is_some() && self.fatal.is_shutdown_requested() {
            return self.release_host_key(key);
        }
        self.hand_over_at_deadline(row, look)?;
        self.release_host_key(key)
    }

    /// The pauses of the takeover `row` names on its device, as they are held now: one reason and one
    /// deadline.
    fn pauses_of_takeover(&self, row: &HoldRow) -> RuntimeHostResult<Vec<ExpiringPause>> {
        let device = self
            .aliases_on_device_of(&row.instance_alias)
            .map_err(sweep_error)?;
        let table = lock(&self.scheduling_pause, PLACE)?;
        let mut pauses = table.expiring();
        pauses.retain(|pause| {
            device.contains(&pause.alias)
                && hold_of(&seen_pause(&table, &pause.alias), &row.hold.reason).as_ref()
                    == Some(&row.hold)
        });
        Ok(pauses)
    }

    /// The holds of the takeover `row` names, whose deadline has come, replaced under the persist gate as
    /// a hand-over replaces them after `look`, and said (the module's description). Nothing is done where
    /// they are no longer that takeover's: a person's pause or a resume came first, or the takeover was
    /// handed over.
    fn hand_over_at_deadline(&self, row: &HoldRow, look: LookAtDeadline) -> RuntimeHostResult<()> {
        let (alias, hold) = (row.instance_alias.as_str(), &row.hold);
        let config = self.realtime_run_out_config()?;
        let device = self.aliases_on_device_of(alias).map_err(sweep_error)?;
        let _persist = lock(&self.scheduling_pause_persist_gate, PLACE)?;
        // The links of the requests that set the holds, which their records carry; they go with them.
        let mut links = {
            let table = lock(&self.scheduling_pause, PLACE)?;
            device
                .iter()
                .filter_map(|member| {
                    let links = table.pause_links_of(member)?;
                    Some((member.clone(), links))
                })
                .collect::<BTreeMap<_, _>>()
        };
        let pressed = look.presses > 0;
        let (begun, unwatched) =
            match self.begin_run_out(row, &device, (pressed, look.ran), &config) {
                Ok(begun) => begun,
                Err(failure) if failure.error.code() == RealtimeCode::HoldMissing.as_str() => {
                    return Ok(());
                }
                Err(failure) => return Err(sweep_error(failure)),
            };
        let unresumed = look.shortfall.map(|why| {
            let warning = Outcome::new(RealtimeCode::HandOverUnresumed)
                .alias(alias)
                .due_at_unix_ms(begun.expires_at_unix_ms);
            // A warning carries no link the catalog calls fatal: such a cause gets a line of its own.
            let warning = if why.holds_fatal() {
                self.fatal.report_skipped(&why);
                warning
            } else {
                warning.caused_by(why)
            };
            self.fatal.report_warning(&warning);
            warning
        });
        let warning = match (unresumed, unwatched) {
            (Some(first), Some(later)) => Some(first.link(CauseRelation::Secondary, later)),
            (first, later) => first.or(later),
        };
        for member in &begun.instance_aliases {
            let instance_id = self
                .resolve_instance(member)
                .map_err(sweep_error)?
                .instance_id();
            let replaced = Outcome::new(RealtimeCode::HandOverAtDeadline)
                .pause_reason(hold.reason.as_str())
                .due_at_unix_ms(hold.due_unix_ms);
            let replaced = if member == alias {
                let replaced = replaced.presses(look.presses);
                match &warning {
                    Some(warning) => replaced.caused_by(warning.clone()),
                    None => replaced,
                }
            } else {
                replaced
            };
            self.record_pause_moment(
                self.pause_record_links(links.remove(member), instance_id),
                replaced,
            );
        }
        Ok(())
    }

    /// Whether a start brings back the pause of `instance_id` of `reason` though its deadline
    /// `due_unix_ms` has come at `now_unix_ms`: it is a hold of a takeover declared realtime on that
    /// device, whose battle nobody handed over, and that battle is still looked at ([`may_still_run`]). The
    /// lease sweep then settles the battle, or lifts a hold whose battle's application is held by it no
    /// more. Rows that cannot be read bring back nothing, which the daemon's log says.
    pub(in crate::host) fn battle_outlasts_deadline(
        &self,
        instance_id: InstanceId,
        (reason, due_unix_ms): (&SchedulingPauseReason, u64),
        now_unix_ms: u64,
    ) -> RuntimeHostResult<bool> {
        if reason.as_str() == TAKEOVER_RUNNING_OUT_PAUSE_REASON {
            return Ok(false);
        }
        let mut rows = match self.realtime_hold_rows() {
            Ok(rows) => rows,
            Err(failure) if failure.poison_runtime => return Err(sweep_error(failure)),
            Err(failure) => {
                self.fatal.report_skipped(&failure.error.outcome());
                return Ok(false);
            }
        };
        rows.retain(|row| row.hold.reason == *reason && row.hold.due_unix_ms == due_unix_ms);
        if rows.is_empty() {
            return Ok(false);
        }
        let within_ms = self.realtime_run_out_config()?.run_out_within_ms;
        let device = self.device_aliases(instance_id)?;
        Ok(may_still_run(due_unix_ms, within_ms, now_unix_ms)
            && rows.iter().any(|row| device.contains(&row.instance_alias)))
    }
}

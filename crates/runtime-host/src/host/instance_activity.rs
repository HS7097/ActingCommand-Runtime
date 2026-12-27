// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #429 R-0b (register §1.238, since 0.12.36; contracts/runtime-interface.md,
//! "Workbench request kinds", the row `RuntimeInstanceStatus.activity?`): what each instance does
//! now. An activity registers itself here when it begins and leaves when its guard drops, so it
//! is gone however it ends: a success, a failure, a cancel, an interruption (an error returned
//! early, a panic's unwinding) or the shutdown that ends its thread. Memory only: the table holds
//! no ledger handle, and building the status member reads nothing but this table. A leaf lock:
//! nothing else is taken while it is held.
//!
//! When an instance has more than one activity at once (a ladder's rung run inside its ladder, an
//! emulator control's start inside a ladder's restart rung), the status shows one of them: the
//! activity that took the instance's key itself ([`KeyHold::Own`]) before one that runs on
//! another activity's key ([`KeyHold::Borrowed`]), and among those the one that began last.

use super::lock;
use crate::RuntimeHostResult;
use crate::codes::HostLocation;
use actingcommand_contract::{InstanceActivity, InstanceActivityKind, InstanceId, RequestId};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

/// Whether an activity took the instance's key (its lease or its claim) itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyHold {
    /// It took the key: a policy run (its dispatch's lease), a direct run, a startup package, a
    /// reconnect, a self-check, an emulator control on its own claim, a ladder.
    Own,
    /// It runs on the key another activity holds: a ladder's rung run, a ladder's emulator
    /// restart.
    Borrowed,
}

/// An activity that begins, with the members its kind carries. A policy run and a direct run
/// always name their request and their package (R-0b), so the type demands both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ActivityStart {
    /// A run the scheduler dispatched: the request of the run itself, the key `contained_runs`
    /// tracks it under.
    PolicyRun {
        request_id: RequestId,
        package_id: String,
    },
    /// A run a client started (`RunContainedTask`): the client's request.
    DirectRun {
        request_id: RequestId,
        package_id: String,
    },
    /// A run the host started for itself: a startup package on its claim, or a ladder rung's
    /// package on the ladder's key.
    HostRun {
        request_id: RequestId,
        package_id: String,
        key: KeyHold,
    },
    /// An instance resume's reconnect: the resume's request.
    Reconnect { request_id: RequestId },
    /// A self-check: a person's `SelfCheckInstance` (its request), or the daemon start's
    /// preparation of the instance (no request).
    Selfcheck { request_id: Option<RequestId> },
    /// An emulator start, stop or restart: the request of the claim it runs on.
    EmulatorControl { request_id: RequestId, key: KeyHold },
    /// A recovery ladder: the request of its claim.
    Ladder { request_id: RequestId },
}

impl ActivityStart {
    /// Workflow #526 rest here, fix round 3: how the activity acts on its device ([`ActedBy`]): a
    /// self-check and a resume's reconnect look after the connection and are no work of it.
    const fn acted_by(&self) -> ActedBy {
        match self {
            Self::Reconnect { .. } | Self::Selfcheck { .. } => ActedBy::Upkeep,
            Self::PolicyRun { .. }
            | Self::DirectRun { .. }
            | Self::HostRun { .. }
            | Self::EmulatorControl { .. }
            | Self::Ladder { .. } => ActedBy::Work,
        }
    }

    fn into_activity(self, since_unix_ms: u64) -> (InstanceActivity, KeyHold) {
        let (kind, request_id, package_id, key) = match self {
            Self::PolicyRun {
                request_id,
                package_id,
            } => (
                InstanceActivityKind::PolicyRun,
                Some(request_id),
                Some(package_id),
                KeyHold::Own,
            ),
            Self::DirectRun {
                request_id,
                package_id,
            } => (
                InstanceActivityKind::DirectRun,
                Some(request_id),
                Some(package_id),
                KeyHold::Own,
            ),
            Self::HostRun {
                request_id,
                package_id,
                key,
            } => (
                InstanceActivityKind::HostRun,
                Some(request_id),
                Some(package_id),
                key,
            ),
            Self::Reconnect { request_id } => (
                InstanceActivityKind::Reconnect,
                Some(request_id),
                None,
                KeyHold::Own,
            ),
            Self::Selfcheck { request_id } => (
                InstanceActivityKind::Selfcheck,
                request_id,
                None,
                KeyHold::Own,
            ),
            Self::EmulatorControl { request_id, key } => (
                InstanceActivityKind::EmulatorControl,
                Some(request_id),
                None,
                key,
            ),
            Self::Ladder { request_id } => (
                InstanceActivityKind::Ladder,
                Some(request_id),
                None,
                KeyHold::Own,
            ),
        };
        (
            InstanceActivity {
                kind,
                request_id,
                package_id,
                since_unix_ms,
            },
            key,
        )
    }
}

struct ActivityEntry {
    /// The guard's identity: the entry leaves with the guard that holds the same allocation.
    token: Arc<()>,
    key: KeyHold,
    activity: InstanceActivity,
    /// Workflow #522 BOOK-B2: what had moved on the instance before this activity began.
    moved_before: Moves,
}

/// Workflow #522 BOOK-B2 (the coordinator's rulings of 12-20, ruling 2): what moved on one
/// instance since this start: the latest instant (the begin of an activity, an input no run sent,
/// a takeover's begin, a resume) and how many moves; a takeover's deadline is kept apart
/// ([`HeldUntil`]), so a resume before it ends the takeover (the second fix round's ruling 13).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Moves {
    at_unix_ms: u64,
    count: u64,
}

impl Moves {
    fn moved(self, at_unix_ms: u64) -> Self {
        Self {
            at_unix_ms: self.at_unix_ms.max(at_unix_ms),
            count: self.count.saturating_add(1),
        }
    }
}

/// Workflow #522 BOOK-B2 (ruling 2): what moved on an instance around one activity of it: the
/// latest instant before it began, and the latest after (0 when nothing moved since).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Quiet {
    pub(super) before_unix_ms: u64,
    pub(super) during_unix_ms: u64,
    /// Workflow #522 BOOK-B4b-2: when the activity itself began.
    pub(super) began_unix_ms: u64,
}

/// Workflow #522 BOOK-B2 (ruling 2): what moved an instance besides an activity's begin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OutsideMove {
    /// An input no run sent.
    Input,
    /// A takeover began: held until `until_unix_ms` when it has a deadline, else until a resume.
    TakenOver { until_unix_ms: Option<u64> },
    /// A resume ended the takeover (the coordinator's rulings of 12-20, the second fix round's
    /// ruling 13: from this instant, even before its deadline).
    Resumed,
    /// The coordinator's rulings of 12-20, ruling 19: the end of a run that booked nothing on an
    /// instance that holds no book, after it read a key itself and may have changed it since: a
    /// move at its end, and never before the latest such reading (`read_at_unix_ms`, its frame's
    /// capture instant), so that no reading of the run opens a row.
    UnbookedRunEnd { read_at_unix_ms: u64 },
}

/// Workflow #522 BOOK-B2 (the second fix round's ruling 13): the deadline of an instance's last
/// takeover that no resume ended, and the count of its moves once the takeover was noted (which
/// tells a takeover noted before an activity began from one noted after).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HeldUntil {
    until_unix_ms: u64,
    count: u64,
}

/// The activities of every instance, each instance's in the order they began, what moved on each
/// instance since this start, the deadline of each instance's takeover no resume ended, and
/// (Workflow #526 standby) how often each instance's device was acted on since this start.
#[derive(Default)]
struct ActivityTable {
    entries: BTreeMap<InstanceId, Vec<ActivityEntry>>,
    moves: BTreeMap<InstanceId, Moves>,
    held_until: BTreeMap<InstanceId, HeldUntil>,
    /// Workflow #526 standby (`contracts/runtime-config.md`, "The standby package"): apart from
    /// `moves`, which is the resource book's and counts only while books are in use; this one
    /// counts always and nothing of the book reads it.
    acts: BTreeMap<InstanceId, Acts>,
}

/// Workflow #526 standby: how often one instance's device was acted on since this start; Workflow
/// #526 rest here: and how many of those acts were the idle check's own rests, and (fix round 3) how
/// many the device's upkeep.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Acts {
    all: u64,
    rests: u64,
    upkeep: u64,
}

/// Workflow #526 rest here, fix round 3: what an act on a device was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActedBy {
    /// Work of the device, or somebody's hand on it.
    Work,
    /// No work by itself: the connection looked after (a link restored, a reconnect, a self-check),
    /// and a switch's stop of another member, whose own run is counted as it begins.
    Upkeep,
    /// A rest of the idle check's own.
    Rest,
}

/// The activities of every instance, each instance's in the order they began.
#[derive(Default)]
pub(super) struct InstanceActivities {
    table: Mutex<ActivityTable>,
}

impl InstanceActivities {
    /// Registers `start` on `instance_id`, begun at `since_unix_ms` (the host's clock). The
    /// activity shows until the returned guard drops. Workflow #522 BOOK-B2: its begin is a move
    /// of the instance, noted in the same hold of the table.
    pub(super) fn begin(
        &self,
        instance_id: InstanceId,
        start: ActivityStart,
        since_unix_ms: u64,
    ) -> RuntimeHostResult<InstanceActivityGuard<'_>> {
        let (activity, key) = start.into_activity(since_unix_ms);
        let token = Arc::new(());
        let mut table = lock(&self.table, HostLocation::BeginInstanceActivity)?;
        let moved_before = table.moves.get(&instance_id).copied().unwrap_or_default();
        table
            .moves
            .insert(instance_id, moved_before.moved(since_unix_ms));
        table
            .entries
            .entry(instance_id)
            .or_default()
            .push(ActivityEntry {
                token: Arc::clone(&token),
                key,
                activity,
                moved_before,
            });
        drop(table);
        Ok(InstanceActivityGuard {
            activities: self,
            instance_id,
            token,
        })
    }

    /// Workflow #522 BOOK-B2 (ruling 2): notes that the instance `instance_id` moved at
    /// `at_unix_ms` outside any activity, as `how` says. A takeover with a deadline holds the
    /// instance until that deadline; the coordinator's rulings of 12-20, the second fix round's
    /// ruling 13: a resume ends it at the resume, even before its deadline, and a takeover without
    /// one ends at its resume. Ruling 19: an unbooked run's end moves it at `at_unix_ms`, or at
    /// its reading when that is later.
    pub(super) fn note_moved(
        &self,
        instance_id: InstanceId,
        at_unix_ms: u64,
        how: OutsideMove,
    ) -> RuntimeHostResult<()> {
        let moved_at_unix_ms = match how {
            OutsideMove::UnbookedRunEnd { read_at_unix_ms } => at_unix_ms.max(read_at_unix_ms),
            OutsideMove::Input | OutsideMove::TakenOver { .. } | OutsideMove::Resumed => at_unix_ms,
        };
        let mut table = lock(&self.table, HostLocation::BeginInstanceActivity)?;
        let moves = table
            .moves
            .get(&instance_id)
            .copied()
            .unwrap_or_default()
            .moved(moved_at_unix_ms);
        table.moves.insert(instance_id, moves);
        match how {
            OutsideMove::Input | OutsideMove::UnbookedRunEnd { .. } => {}
            OutsideMove::TakenOver {
                until_unix_ms: Some(until_unix_ms),
            } => {
                table.held_until.insert(
                    instance_id,
                    HeldUntil {
                        until_unix_ms: until_unix_ms.max(at_unix_ms),
                        count: moves.count,
                    },
                );
            }
            OutsideMove::TakenOver {
                until_unix_ms: None,
            }
            | OutsideMove::Resumed => {
                table.held_until.remove(&instance_id);
            }
        }
        Ok(())
    }

    /// Workflow #526 standby: the device whose members are `members` was acted on once more: one
    /// more for each member, so that each member's own count tells whether its device was. Workflow
    /// #526 rest here: `by` what, a rest of the idle check's own and the upkeep counted beside in the
    /// same hold of the table.
    fn note_acted(&self, members: &[InstanceId], by: ActedBy) -> RuntimeHostResult<()> {
        let mut table = lock(&self.table, HostLocation::BeginInstanceActivity)?;
        for member in members {
            let acts = table.acts.entry(*member).or_default();
            acts.all = acts.all.saturating_add(1);
            match by {
                ActedBy::Work => {}
                ActedBy::Upkeep => acts.upkeep = acts.upkeep.saturating_add(1),
                ActedBy::Rest => acts.rests = acts.rests.saturating_add(1),
            }
        }
        Ok(())
    }

    /// Workflow #526 standby: how often the device of `instance_id` was acted on since this start.
    pub(super) fn acts(&self, instance_id: InstanceId) -> RuntimeHostResult<u64> {
        Ok(self.counted(instance_id)?.all)
    }

    /// Workflow #526 rest here: how often it was, the idle check's own rests left out.
    pub(super) fn worked(&self, instance_id: InstanceId) -> RuntimeHostResult<u64> {
        let acts = self.counted(instance_id)?;
        Ok(acts.all.saturating_sub(acts.rests))
    }

    /// Workflow #526 rest here, fix round 3: how often it was by work or a hand on it: the idle
    /// check's own rests and the upkeep left out.
    pub(super) fn used(&self, instance_id: InstanceId) -> RuntimeHostResult<u64> {
        let acts = self.counted(instance_id)?;
        Ok(acts
            .all
            .saturating_sub(acts.rests)
            .saturating_sub(acts.upkeep))
    }

    fn counted(&self, instance_id: InstanceId) -> RuntimeHostResult<Acts> {
        Ok(
            lock(&self.table, HostLocation::ProjectRuntimeControlPlaneStatus)?
                .acts
                .get(&instance_id)
                .copied()
                .unwrap_or_default(),
        )
    }

    /// Workflow #522 BOOK-B2 (ruling 2): what moved on the instance `instance_id` around its
    /// activity of the request `request_id` that shows now: the latest instant before it began,
    /// and the latest after (0 when nothing else moved since); `None` when no such activity shows.
    /// The second fix round's ruling 13: the deadline of a takeover no resume ended counts as a
    /// move at that deadline, before the activity when the takeover was noted before it began,
    /// else after.
    pub(super) fn quiet_of(
        &self,
        instance_id: InstanceId,
        request_id: RequestId,
    ) -> RuntimeHostResult<Option<Quiet>> {
        let table = lock(&self.table, HostLocation::ProjectRuntimeControlPlaneStatus)?;
        let Some(entry) = table.entries.get(&instance_id).and_then(|entries| {
            entries
                .iter()
                .rev()
                .find(|entry| entry.activity.request_id == Some(request_id))
        }) else {
            return Ok(None);
        };
        let now = table.moves.get(&instance_id).copied().unwrap_or_default();
        // Its own begin is one move: anything past it moved while it went on.
        let others = now.count > entry.moved_before.count.saturating_add(1);
        let mut quiet = Quiet {
            before_unix_ms: entry.moved_before.at_unix_ms,
            during_unix_ms: if others { now.at_unix_ms } else { 0 },
            began_unix_ms: entry.activity.since_unix_ms,
        };
        if let Some(held) = table.held_until.get(&instance_id) {
            if held.count <= entry.moved_before.count {
                quiet.before_unix_ms = quiet.before_unix_ms.max(held.until_unix_ms);
            } else {
                quiet.during_unix_ms = quiet.during_unix_ms.max(held.until_unix_ms);
            }
        }
        Ok(Some(quiet))
    }

    /// The activity each instance shows now, by instance; an instance doing none of them has no
    /// entry. Reads only this table.
    pub(super) fn shown(&self) -> RuntimeHostResult<BTreeMap<InstanceId, InstanceActivity>> {
        Ok(
            lock(&self.table, HostLocation::ProjectRuntimeControlPlaneStatus)?
                .entries
                .iter()
                .filter_map(|(instance_id, entries)| {
                    shown_of(entries).map(|activity| (*instance_id, activity.clone()))
                })
                .collect(),
        )
    }

    /// Every activity of `instance_id` now, in the order they began, each with whether it took
    /// the key itself.
    #[cfg(test)]
    pub(super) fn registered_for_test(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Vec<(InstanceActivityKind, bool)>> {
        Ok(
            lock(&self.table, HostLocation::ProjectRuntimeControlPlaneStatus)?
                .entries
                .get(&instance_id)
                .map(|entries| {
                    entries
                        .iter()
                        .map(|entry| (entry.activity.kind, entry.key == KeyHold::Own))
                        .collect()
                })
                .unwrap_or_default(),
        )
    }

    fn end(&self, instance_id: InstanceId, token: &Arc<()>) {
        // A poisoned table still loses the entry; the next status read reports the poison.
        let mut table = self.table.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entries) = table.entries.get_mut(&instance_id) {
            entries.retain(|entry| !Arc::ptr_eq(&entry.token, token));
            if entries.is_empty() {
                table.entries.remove(&instance_id);
            }
        }
    }
}

impl super::HostShared {
    /// Begins `start` on `instance_id`, its `since_unix_ms` the host clock's reading now (the
    /// clock seam, a fake one in tests).
    pub(super) fn begin_instance_activity(
        &self,
        instance_id: InstanceId,
        start: ActivityStart,
    ) -> RuntimeHostResult<InstanceActivityGuard<'_>> {
        let since_unix_ms = self.clock.sample()?.unix_ms;
        // Workflow #526 standby: whatever an activity does, the screen may be another afterwards.
        self.instance_activities
            .note_acted(&self.device_members(instance_id), start.acted_by())?;
        self.instance_activities
            .begin(instance_id, start, since_unix_ms)
    }

    /// Workflow #526 rest here: [`Self::begin_instance_activity`] of a run the idle check rests a
    /// device by: an act on the device as any other, but no work of it
    /// ([`Self::device_worked`]).
    pub(super) fn begin_idle_rest_activity(
        &self,
        instance_id: InstanceId,
        start: ActivityStart,
    ) -> RuntimeHostResult<InstanceActivityGuard<'_>> {
        let since_unix_ms = self.clock.sample()?.unix_ms;
        self.instance_activities
            .note_acted(&self.device_members(instance_id), ActedBy::Rest)?;
        self.instance_activities
            .begin(instance_id, start, since_unix_ms)
    }

    /// Workflow #526 standby (`contracts/runtime-config.md`, "The standby package"): the device of
    /// `instance_id` was acted on, so the screen a standby package left it on may be another: an
    /// activity began on it (a run, a reconnect, a self-check, an emulator control, a ladder), an
    /// input or an application command no run sent reached it, or a client took it over or handed it
    /// back. What only looks at the screen (an observation, a monitor's probe, the emulator watch's
    /// status read) is none of these.
    pub(super) fn note_device_acted(&self, instance_id: InstanceId) -> RuntimeHostResult<()> {
        self.instance_activities
            .note_acted(&self.device_members(instance_id), ActedBy::Work)
    }

    /// Workflow #526 rest here, fix round 3: [`Self::note_device_acted`] of an act that is no work of
    /// the device by itself ([`ActedBy::Upkeep`]): its link restored, or another member of it stopped
    /// by a switch.
    pub(super) fn note_device_upkeep(&self, instance_id: InstanceId) -> RuntimeHostResult<()> {
        self.instance_activities
            .note_acted(&self.device_members(instance_id), ActedBy::Upkeep)
    }

    /// Workflow #526 standby: how often the device of `instance_id` was acted on since this start
    /// ([`Self::note_device_acted`]).
    pub(super) fn device_acts(&self, instance_id: InstanceId) -> RuntimeHostResult<u64> {
        self.instance_activities.acts(instance_id)
    }

    /// Workflow #526 rest here: how often it was, the idle check's own rests left out, so that one of
    /// them does not end the time the device has been in no one's use.
    pub(super) fn device_worked(&self, instance_id: InstanceId) -> RuntimeHostResult<u64> {
        self.instance_activities.worked(instance_id)
    }

    /// Workflow #526 rest here, fix round 3: how often it was by work or a hand on it, the upkeep
    /// ([`Self::note_device_upkeep`]) left out too: what tells one idle stretch from the next, so that
    /// a link that keeps breaking begins none.
    pub(super) fn device_used(&self, instance_id: InstanceId) -> RuntimeHostResult<u64> {
        self.instance_activities.used(instance_id)
    }

    /// Workflow #526 standby: a resume handed `member` back, or with none every instance: whoever
    /// held it may have left it on another screen.
    pub(super) fn note_acted_after_pause(
        &self,
        member: Option<InstanceId>,
    ) -> RuntimeHostResult<()> {
        if let Some(member) = member {
            return self.note_device_acted(member);
        }
        let instances = lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?
        .keys()
        .copied()
        .collect::<Vec<_>>();
        self.instance_activities
            .note_acted(&instances, ActedBy::Work)
    }

    /// The activity each instance shows now (`RuntimeInstanceStatus.activity`), from memory only.
    pub(super) fn instance_activities_shown(
        &self,
    ) -> RuntimeHostResult<BTreeMap<InstanceId, InstanceActivity>> {
        self.instance_activities.shown()
    }
}

/// The precedence rule: of `entries` (in the order they began), the last one that took the key
/// itself; when none did, the last one.
fn shown_of(entries: &[ActivityEntry]) -> Option<&InstanceActivity> {
    entries
        .iter()
        .rev()
        .find(|entry| entry.key == KeyHold::Own)
        .or_else(|| entries.last())
        .map(|entry| &entry.activity)
}

/// One registered activity; dropping it ends the activity.
#[must_use = "the activity ends when its guard drops"]
pub(super) struct InstanceActivityGuard<'a> {
    activities: &'a InstanceActivities,
    instance_id: InstanceId,
    token: Arc<()>,
}

impl Drop for InstanceActivityGuard<'_> {
    fn drop(&mut self) {
        self.activities.end(self.instance_id, &self.token);
    }
}

#[cfg(test)]
mod tests {
    // Workflow #429 R-0b (register §1.238): the table on its own, with the clock's readings
    // given: each kind's members, the end of every guard, the member built from the table alone
    // (no ledger), and the overlap rule. The host's wiring is `tests::gate_429_r0b`'s.

    use super::*;
    use actingcommand_contract::IdentifierIssuer;

    struct Ids(IdentifierIssuer);

    impl Ids {
        fn new() -> Self {
            Self(IdentifierIssuer::new().expect("identifier issuer"))
        }

        fn instance(&self) -> InstanceId {
            *self.0.mint_instance_id().expect("instance id").transport()
        }

        fn request(&self) -> RequestId {
            *self.0.mint_request_id().expect("request id").transport()
        }
    }

    fn shown(table: &InstanceActivities, instance_id: InstanceId) -> Option<InstanceActivity> {
        table.shown().expect("the table").remove(&instance_id)
    }

    #[test]
    fn r0b_each_kind_carries_its_members_and_policy_and_direct_runs_their_request_and_package() {
        let ids = Ids::new();
        let table = InstanceActivities::default();
        let instance = ids.instance();
        let request = ids.request();
        let cases = [
            (
                ActivityStart::PolicyRun {
                    request_id: request,
                    package_id: "package.example".to_owned(),
                },
                InstanceActivityKind::PolicyRun,
                Some(request),
                Some("package.example"),
            ),
            (
                ActivityStart::DirectRun {
                    request_id: request,
                    package_id: "package.example".to_owned(),
                },
                InstanceActivityKind::DirectRun,
                Some(request),
                Some("package.example"),
            ),
            (
                ActivityStart::HostRun {
                    request_id: request,
                    package_id: "package.startup".to_owned(),
                    key: KeyHold::Own,
                },
                InstanceActivityKind::HostRun,
                Some(request),
                Some("package.startup"),
            ),
            (
                ActivityStart::Reconnect {
                    request_id: request,
                },
                InstanceActivityKind::Reconnect,
                Some(request),
                None,
            ),
            (
                ActivityStart::Selfcheck {
                    request_id: Some(request),
                },
                InstanceActivityKind::Selfcheck,
                Some(request),
                None,
            ),
            (
                ActivityStart::Selfcheck { request_id: None },
                InstanceActivityKind::Selfcheck,
                None,
                None,
            ),
            (
                ActivityStart::EmulatorControl {
                    request_id: request,
                    key: KeyHold::Own,
                },
                InstanceActivityKind::EmulatorControl,
                Some(request),
                None,
            ),
            (
                ActivityStart::Ladder {
                    request_id: request,
                },
                InstanceActivityKind::Ladder,
                Some(request),
                None,
            ),
        ];
        for (index, (start, kind, request_id, package_id)) in cases.into_iter().enumerate() {
            let since_unix_ms = 1_000 + u64::try_from(index).expect("index");
            assert_eq!(shown(&table, instance), None, "{kind:?} before");
            let guard = table
                .begin(instance, start, since_unix_ms)
                .expect("an activity begins");
            assert_eq!(
                shown(&table, instance),
                Some(InstanceActivity {
                    kind,
                    request_id,
                    package_id: package_id.map(str::to_owned),
                    since_unix_ms,
                }),
                "{kind:?} while it runs"
            );
            drop(guard);
            assert_eq!(shown(&table, instance), None, "{kind:?} after");
            assert!(table.shown().expect("the table").is_empty());
        }
    }

    /// An activity's function: it begins `start`, sees it shown, and returns `end` (its guard
    /// drops on the way out, with the value or with the error).
    fn activity_returning(
        table: &InstanceActivities,
        instance: InstanceId,
        start: ActivityStart,
        end: Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        let _activity = table.begin(instance, start, 1).expect("begins");
        assert!(shown(table, instance).is_some(), "shown while it runs");
        end
    }

    #[test]
    fn r0b_every_end_clears_the_activity() {
        let ids = Ids::new();
        let table = InstanceActivities::default();
        let instance = ids.instance();
        let run = |request_id| ActivityStart::DirectRun {
            request_id,
            package_id: "package.example".to_owned(),
        };
        // A success, a failure and a cancel return from the activity's function.
        for (end, name) in [
            (Ok(()), "a success"),
            (Err("failed"), "a failure"),
            (Err("cancelled"), "a cancel"),
        ] {
            assert_eq!(
                activity_returning(&table, instance, run(ids.request()), end),
                end
            );
            assert_eq!(shown(&table, instance), None, "after {name}");
        }
        // An interruption: the activity's thread unwinds.
        let interrupted = run(ids.request());
        std::thread::scope(|scope| {
            let unwound = scope
                .spawn(|| {
                    let _activity = table.begin(instance, interrupted, 3).expect("begins");
                    assert!(shown(&table, instance).is_some());
                    panic!("interrupted");
                })
                .join();
            assert!(unwound.is_err());
        });
        assert_eq!(shown(&table, instance), None, "after an interruption");
        // A shutdown: the threads that hold activities end, each dropping its guard.
        let ladder = table
            .begin(
                instance,
                ActivityStart::Ladder {
                    request_id: ids.request(),
                },
                4,
            )
            .expect("begins");
        let rung = table
            .begin(
                instance,
                ActivityStart::HostRun {
                    request_id: ids.request(),
                    package_id: "package.home".to_owned(),
                    key: KeyHold::Borrowed,
                },
                5,
            )
            .expect("begins");
        std::thread::scope(|scope| {
            scope.spawn(move || drop(rung));
            scope.spawn(move || drop(ladder));
        });
        assert!(
            table.shown().expect("the table").is_empty(),
            "after a shutdown"
        );
    }

    // Workflow #526 rest here, fix round 3: every act on a device counts for its members, the upkeep of
    // its connection as no use of it: a reconnect and a self-check are upkeep, every other activity
    // work; a rest counts as neither work nor use.
    #[test]
    fn rest_here_the_upkeep_of_a_device_is_an_act_and_no_use_of_it() {
        let ids = Ids::new();
        let table = InstanceActivities::default();
        let members = [ids.instance(), ids.instance()];
        let counts = |member: InstanceId| {
            [
                table.acts(member).expect("the acts"),
                table.worked(member).expect("the acts but the rests"),
                table.used(member).expect("the uses"),
            ]
        };
        for (by, counted) in [
            (ActedBy::Work, [1, 1, 1]),
            (ActedBy::Upkeep, [2, 2, 1]),
            (ActedBy::Rest, [3, 2, 1]),
            (ActedBy::Work, [4, 3, 2]),
        ] {
            table.note_acted(&members, by).expect("the act");
            assert_eq!(members.map(counts), [counted; 2], "{by:?}");
        }
        assert_eq!(counts(ids.instance()), [0; 3], "another device");

        let request_id = ids.request();
        for (start, by) in [
            (ActivityStart::Reconnect { request_id }, ActedBy::Upkeep),
            (
                ActivityStart::Selfcheck { request_id: None },
                ActedBy::Upkeep,
            ),
            (ActivityStart::Ladder { request_id }, ActedBy::Work),
            (
                ActivityStart::DirectRun {
                    request_id,
                    package_id: "package.example".to_owned(),
                },
                ActedBy::Work,
            ),
        ] {
            assert_eq!(start.acted_by(), by, "{start:?}");
        }
    }

    // Test 4 of the work order: building `activity` reads no ledger. The table is built and read
    // here with no host and no ledger in existence; its read takes nothing but the table; and the
    // table's only member is its map, so the destructuring below stops compiling the day a ledger
    // handle (or anything else) joins it.
    #[test]
    fn r0b_the_status_member_is_built_from_the_table_alone_without_any_ledger() {
        let ids = Ids::new();
        let table = InstanceActivities::default();
        let InstanceActivities { table: _ } = &table;
        let instances = [ids.instance(), ids.instance()];
        let request = ids.request();
        let _first = table
            .begin(
                instances[0],
                ActivityStart::PolicyRun {
                    request_id: request,
                    package_id: "package.example".to_owned(),
                },
                11,
            )
            .expect("begins");
        let _second = table
            .begin(
                instances[1],
                ActivityStart::Selfcheck { request_id: None },
                12,
            )
            .expect("begins");
        let shown = table.shown().expect("the table alone");
        assert_eq!(shown.len(), 2);
        assert_eq!(
            shown.get(&instances[0]).map(|activity| activity.kind),
            Some(InstanceActivityKind::PolicyRun)
        );
        assert_eq!(
            shown.get(&instances[1]).map(|activity| activity.kind),
            Some(InstanceActivityKind::Selfcheck)
        );
    }

    #[test]
    fn r0b_the_key_holder_shows_then_the_activity_that_began_last() {
        let ids = Ids::new();
        let table = InstanceActivities::default();
        let instance = ids.instance();
        let other = ids.instance();
        let ladder_request = ids.request();
        let rung_request = ids.request();
        let control_request = ids.request();

        // A ladder on its key, then its rung's run on the ladder's key: the ladder shows.
        let ladder = table
            .begin(
                instance,
                ActivityStart::Ladder {
                    request_id: ladder_request,
                },
                10,
            )
            .expect("begins");
        let rung = table
            .begin(
                instance,
                ActivityStart::HostRun {
                    request_id: rung_request,
                    package_id: "package.home".to_owned(),
                    key: KeyHold::Borrowed,
                },
                20,
            )
            .expect("begins");
        let ladder_shown = shown(&table, instance).expect("an activity");
        assert_eq!(ladder_shown.kind, InstanceActivityKind::Ladder);
        assert_eq!(ladder_shown.request_id, Some(ladder_request));
        assert_eq!(ladder_shown.since_unix_ms, 10);
        // The ladder's restart rung after it: the ladder still shows.
        let restart = table
            .begin(
                instance,
                ActivityStart::EmulatorControl {
                    request_id: ladder_request,
                    key: KeyHold::Borrowed,
                },
                30,
            )
            .expect("begins");
        assert_eq!(
            shown(&table, instance).map(|activity| activity.kind),
            Some(InstanceActivityKind::Ladder)
        );
        // Another instance is not affected.
        assert_eq!(shown(&table, other), None);
        // The ladder ends before its borrowers: of these two, which hold no key, the one that
        // began last shows.
        drop(ladder);
        let last = shown(&table, instance).expect("an activity");
        assert_eq!(last.kind, InstanceActivityKind::EmulatorControl);
        assert_eq!(last.since_unix_ms, 30);
        drop(restart);
        assert_eq!(
            shown(&table, instance).map(|activity| activity.kind),
            Some(InstanceActivityKind::HostRun)
        );
        drop(rung);
        assert_eq!(shown(&table, instance), None);

        // Two that took the key (an emulator control, then its startup package's run after the
        // hand-over): the one that began last shows, whatever its clock reading says.
        let control = table
            .begin(
                instance,
                ActivityStart::EmulatorControl {
                    request_id: control_request,
                    key: KeyHold::Own,
                },
                50,
            )
            .expect("begins");
        let startup = table
            .begin(
                instance,
                ActivityStart::HostRun {
                    request_id: rung_request,
                    package_id: "package.startup".to_owned(),
                    key: KeyHold::Own,
                },
                40,
            )
            .expect("begins");
        assert_eq!(
            shown(&table, instance).map(|activity| activity.kind),
            Some(InstanceActivityKind::HostRun)
        );
        drop(startup);
        assert_eq!(
            shown(&table, instance).map(|activity| activity.kind),
            Some(InstanceActivityKind::EmulatorControl)
        );
        drop(control);
        assert!(table.shown().expect("the table").is_empty());
    }
}

// SPDX-License-Identifier: AGPL-3.0-only

//! FGBG-1 (`runtime-client` [18, 25]; `contracts/emulator-control.md`, "Where the emulator host
//! runs", "Status"): the move of the emulator host program that `emulator_host.next_start` asks
//! for, made visible. Nothing here holds, stops, starts or places anything, and no dispatch, start
//! or placement reads it.
//!
//! - **The kept read.** The latest read of where the host program runs that a poll of the emulator
//!   watch or a `Status` answer read for itself made, with when it ended, in memory only
//!   ([`KeptHostRead`]): each poll reads once, after its instances' reads and the requests they
//!   called for, so the watch's own interval is the read's (`emulator_control.watch_interval_ms`,
//!   and no read while `watch_enabled` is off). A read that finds no emulator host leaves nothing
//!   kept. A start decision's reads are its own and keep nothing.
//! - **The console's answer.** A connection bound to `ui`, or one that came `via` the UI, is
//!   answered the kept read, and no read is made for it; nothing is answered before the first
//!   read. Every other bound connection is read for, as before, and keeps that read.
//! - **`pending_move`.** Only to a `Status` that asked it (`with_pending_move`, on any channel),
//!   from the read its answer carries, and only while that read finds the host program on another
//!   desktop than the setting's (`mismatch` `host_on_other_desktop`): the applications whose
//!   emulator's window the read found (by the instance number their vendor's discovery bound them
//!   to), each with what holds it now ([`MoveHolds`]), and how many emulator windows are no
//!   application's. A `Status` without the member gets revision 18's shape alone.

use super::*;
use crate::codes::HostLocation;
use actingcommand_contract::{
    EmulatorHostHeldBy, EmulatorHostMismatch, EmulatorHostMovePhase, EmulatorHostPendingMove,
    EmulatorHostPlacement, EmulatorHostRunning, EmulatorHostTarget, SchedulingPauseMode,
};

/// The latest read of where the emulator host program runs, and when it ended by the Runtime's
/// clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct KeptHostRead {
    pub(super) placement: EmulatorHostPlacement,
    pub(super) observed_at_unix_ms: u64,
}

/// What holds one application whose emulator runs, as its state reads now; [`Self::word`] takes
/// the first that applies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct MoveHolds {
    /// Its own pause in `stand` (a pause a start held has no mode and counts so), the global
    /// pause, or a person's wait of it or of another member of its device.
    pub(super) person: bool,
    /// Its own pause in `quiet_or_lift`.
    pub(super) tool: bool,
    /// A claim that ends when its holder lets go holds its key or waits for it
    /// ([`claim_held_until_let_go`]).
    pub(super) operator: bool,
    /// `start_emulator` is on in effect.
    pub(super) autostarted: bool,
    /// Any claim holds its key or waits for it.
    pub(super) busy: bool,
}

impl MoveHolds {
    /// The word of what holds the application: `person`, `tool`, `operator`, `not_autostarted`,
    /// `run`, then `none`, the first that applies.
    pub(super) const fn word(self) -> EmulatorHostHeldBy {
        if self.person {
            EmulatorHostHeldBy::Person
        } else if self.tool {
            EmulatorHostHeldBy::Tool
        } else if self.operator {
            EmulatorHostHeldBy::Operator
        } else if !self.autostarted {
            EmulatorHostHeldBy::NotAutostarted
        } else if self.busy {
            EmulatorHostHeldBy::Run
        } else {
            EmulatorHostHeldBy::Free
        }
    }
}

/// Whether a claim of `kind` holds its key until its holder lets go (`operator`): a person's or an
/// agent's emulator control, a safe reset or an application command, a Lab operation and a
/// client's lease. Every other kind ends by itself (`run`): a dispatch, a ladder and its
/// continuation, a startup package, an automatic emulator start and the daemon start's
/// preparation, a direct run, a self-check, a backend switch, a resume's reconnect and a session's
/// close.
pub(super) const fn claim_held_until_let_go(kind: ClaimKind) -> bool {
    match kind {
        ClaimKind::EmulatorControl
        | ClaimKind::InputLifecycle
        | ClaimKind::LabOperation
        | ClaimKind::ClientLease => true,
        ClaimKind::PolicyDispatch
        | ClaimKind::Ladder
        | ClaimKind::LadderContinuation
        | ClaimKind::StartupPackage
        | ClaimKind::Autostart
        | ClaimKind::DaemonStartPreparation
        | ClaimKind::DirectTaskRun
        | ClaimKind::SelfCheck
        | ClaimKind::BackendSwitch
        | ClaimKind::ResumeReconnect
        | ClaimKind::ResourceClose => false,
    }
}

/// The kinds [`claim_held_until_let_go`] answers `true` for, which a queued claim is looked up by.
const CLAIMS_HELD_UNTIL_LET_GO: [ClaimKind; 4] = [
    ClaimKind::EmulatorControl,
    ClaimKind::InputLifecycle,
    ClaimKind::LabOperation,
    ClaimKind::ClientLease,
];

/// The applications among `bound` (by alias, the instance number their vendor's discovery bound
/// them to) whose emulator's window `placement` found, in alias order, and how many of the
/// emulator windows it found are no application's: a number no application is bound to, or none.
pub(super) fn windows_of(
    placement: &EmulatorHostPlacement,
    bound: &BTreeMap<String, u16>,
) -> (Vec<String>, u32) {
    let listed = placement
        .emulators
        .iter()
        .flat_map(|side| side.instance_indices.iter().copied())
        .collect::<BTreeSet<u16>>();
    let mut running = Vec::new();
    for (alias, index) in bound {
        if listed.contains(index) {
            running.push(alias.clone());
        }
    }
    let numbers = bound.values().copied().collect::<BTreeSet<u16>>();
    let foreign = u32::try_from(listed.difference(&numbers).count()).unwrap_or(u32::MAX);
    let unnumbered = placement
        .emulators
        .iter()
        .fold(0_u32, |count, side| count.saturating_add(side.unnumbered));
    (running, foreign.saturating_add(unnumbered))
}

impl HostShared {
    /// FGBG-1: `read` is the latest read from now on (`None`: the provider has no emulator host).
    pub(super) fn keep_emulator_host_read(
        &self,
        read: Option<KeptHostRead>,
    ) -> RuntimeHostResult<()> {
        *lock(
            &self.emulator_host_kept,
            HostLocation::ReadEmulatorHostPlacement,
        )? = read;
        Ok(())
    }

    /// FGBG-1: the latest read, if one is kept.
    pub(super) fn kept_emulator_host_read(&self) -> RuntimeHostResult<Option<KeptHostRead>> {
        Ok(lock(
            &self.emulator_host_kept,
            HostLocation::ReadEmulatorHostPlacement,
        )?
        .clone())
    }

    /// FGBG-1: a poll's read of where the host program runs, made once after the poll's own reads
    /// and requests, and kept with when it ended.
    pub(super) fn read_and_keep_emulator_host(&self) -> RuntimeHostResult<()> {
        let Some(placement) = self.execution()?.read_emulator_host() else {
            return self.keep_emulator_host_read(None);
        };
        let observed_at_unix_ms = self.clock.sample()?.unix_ms;
        self.keep_emulator_host_read(Some(KeptHostRead {
            placement,
            observed_at_unix_ms,
        }))
    }

    /// FGBG-1: the move `to` asks for while `placement`, judged `mismatch` against it, finds the
    /// host program on another desktop; `None` otherwise (the setting met, the host program not
    /// running, or a read that cannot tell). Each application bound by its vendor's discovery
    /// whose emulator's window the read found is listed with what holds it now.
    pub(super) fn pending_move(
        &self,
        placement: &EmulatorHostPlacement,
        to: EmulatorHostTarget,
        mismatch: Option<EmulatorHostMismatch>,
    ) -> RuntimeHostResult<Option<EmulatorHostPendingMove>> {
        if mismatch != Some(EmulatorHostMismatch::HostOnOtherDesktop) {
            return Ok(None);
        }
        let mut numbers = BTreeMap::new();
        let mut ids = BTreeMap::new();
        for instance in lock(
            &self.registered_instances,
            HostLocation::ReadEmulatorHostPlacement,
        )?
        .values()
        {
            let Some(binding) = instance
                .adb_endpoint
                .as_ref()
                .and_then(ResolvedInstanceEndpoint::discovered_binding)
            else {
                continue;
            };
            numbers.insert(instance.instance_alias.clone(), binding.instance_index());
            ids.insert(instance.instance_alias.clone(), instance.instance_id());
        }
        let (aliases, unmanaged) = windows_of(placement, &numbers);
        let mut running = Vec::with_capacity(aliases.len());
        for alias in aliases {
            let Some(instance_id) = ids.get(&alias).copied() else {
                continue;
            };
            let held_by = self.move_holds(instance_id, &alias)?.word();
            running.push(EmulatorHostRunning { alias, held_by });
        }
        Ok(Some(EmulatorHostPendingMove {
            to,
            running,
            unmanaged,
            phase: EmulatorHostMovePhase::Waiting,
        }))
    }

    /// FGBG-1: what holds `alias` (`instance_id`) now, each source read on its own lock: the pause
    /// table, a person's wait, the scheduler's key and queue, and `start_emulator` in effect. A
    /// #403 fence is no word of its own.
    fn move_holds(&self, instance_id: InstanceId, alias: &str) -> RuntimeHostResult<MoveHolds> {
        let (paused, tool) = {
            let pauses = lock(
                &self.scheduling_pause,
                HostLocation::ReadEmulatorHostPlacement,
            )?;
            let own = pauses.holds_instance(alias).then(|| pauses.mode_of(alias));
            (
                pauses.holds_global() || own == Some(SchedulingPauseMode::Stand),
                own == Some(SchedulingPauseMode::QuietOrLift),
            )
        };
        let person = paused || self.person_wait_holds(instance_id)?;
        let (operator, busy) = {
            let scheduler = lock(&self.scheduler, HostLocation::ReadEmulatorHostPlacement)?;
            let holder = scheduler
                .active_lease(instance_id)
                .map(|lease| lease.kind());
            let operator = holder.is_some_and(claim_held_until_let_go)
                || CLAIMS_HELD_UNTIL_LET_GO
                    .iter()
                    .any(|kind| !scheduler.queued_of_kind(instance_id, *kind).is_empty());
            (
                operator,
                holder.is_some() || scheduler.queued_count(instance_id) > 0,
            )
        };
        let autostarted = self.start_emulator_in_effect(instance_id)?;
        Ok(MoveHolds {
            person,
            tool,
            operator,
            autostarted,
            busy,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actingcommand_contract::{EmulatorHostPlace, EmulatorHostSide};

    /// Nothing holds the application and `start_emulator` is on: `none`.
    const FREE: MoveHolds = MoveHolds {
        person: false,
        tool: false,
        operator: false,
        autostarted: true,
        busy: false,
    };

    // FGBG-1, each word and its order: alone, each source gives its word; together, the first in
    // the order `person`, `tool`, `operator`, `not_autostarted`, `run` wins, and nothing is `none`.
    #[test]
    fn fgbg_b1_each_word_alone_and_the_first_that_applies_wins() {
        assert_eq!(FREE.word(), EmulatorHostHeldBy::Free);
        let busy = MoveHolds { busy: true, ..FREE };
        assert_eq!(busy.word(), EmulatorHostHeldBy::Run);
        let off = MoveHolds {
            autostarted: false,
            ..FREE
        };
        assert_eq!(off.word(), EmulatorHostHeldBy::NotAutostarted);
        let operator = MoveHolds {
            operator: true,
            busy: true,
            ..FREE
        };
        assert_eq!(operator.word(), EmulatorHostHeldBy::Operator);
        let tool = MoveHolds { tool: true, ..FREE };
        assert_eq!(tool.word(), EmulatorHostHeldBy::Tool);
        let person = MoveHolds {
            person: true,
            ..FREE
        };
        assert_eq!(person.word(), EmulatorHostHeldBy::Person);

        let every = MoveHolds {
            person: true,
            tool: true,
            operator: true,
            autostarted: false,
            busy: true,
        };
        assert_eq!(every.word(), EmulatorHostHeldBy::Person);
        assert_eq!(
            MoveHolds {
                person: false,
                ..every
            }
            .word(),
            EmulatorHostHeldBy::Tool
        );
        assert_eq!(
            MoveHolds {
                person: false,
                tool: false,
                ..every
            }
            .word(),
            EmulatorHostHeldBy::Operator
        );
        assert_eq!(
            MoveHolds {
                person: false,
                tool: false,
                operator: false,
                ..every
            }
            .word(),
            EmulatorHostHeldBy::NotAutostarted
        );
        assert_eq!(
            MoveHolds {
                person: false,
                tool: false,
                operator: false,
                autostarted: true,
                ..every
            }
            .word(),
            EmulatorHostHeldBy::Run
        );

        let words = [
            (EmulatorHostHeldBy::Person, "person"),
            (EmulatorHostHeldBy::Tool, "tool"),
            (EmulatorHostHeldBy::Operator, "operator"),
            (EmulatorHostHeldBy::NotAutostarted, "not_autostarted"),
            (EmulatorHostHeldBy::Run, "run"),
            (EmulatorHostHeldBy::Free, "none"),
        ];
        for (word, spelled) in words {
            assert_eq!(word.as_str(), spelled);
            assert_eq!(
                serde_json::to_value(word).expect("a word encodes"),
                serde_json::json!(spelled)
            );
        }
    }

    // FGBG-1: the claims that hold the key until their holder lets go are `operator`; every other
    // kind ends by itself and is `run`.
    #[test]
    fn fgbg_b1_claims_an_operator_holds_and_claims_that_end_by_themselves() {
        for kind in [
            ClaimKind::EmulatorControl,
            ClaimKind::InputLifecycle,
            ClaimKind::LabOperation,
            ClaimKind::ClientLease,
        ] {
            assert!(claim_held_until_let_go(kind), "{kind:?}");
            assert!(CLAIMS_HELD_UNTIL_LET_GO.contains(&kind), "{kind:?}");
        }
        for kind in [
            ClaimKind::PolicyDispatch,
            ClaimKind::Ladder,
            ClaimKind::LadderContinuation,
            ClaimKind::StartupPackage,
            ClaimKind::Autostart,
            ClaimKind::DaemonStartPreparation,
            ClaimKind::DirectTaskRun,
            ClaimKind::SelfCheck,
            ClaimKind::BackendSwitch,
            ClaimKind::ResumeReconnect,
            ClaimKind::ResourceClose,
        ] {
            assert!(!claim_held_until_let_go(kind), "{kind:?}");
            assert!(!CLAIMS_HELD_UNTIL_LET_GO.contains(&kind), "{kind:?}");
        }
    }

    // FGBG-1: the applications whose number a side lists, in alias order, once each however many
    // sides list it; a number no application is bound to and a window without a number count as
    // no application's.
    #[test]
    fn fgbg_b1_the_windows_of_bound_applications_and_the_rest() {
        let side = |desktop: &str, instance_indices: &[u16], unnumbered: u32| EmulatorHostSide {
            desktop: desktop.to_owned(),
            instance_indices: instance_indices.to_vec(),
            unnumbered,
        };
        let placement = EmulatorHostPlacement {
            host: EmulatorHostPlace::OnDesktop {
                desktop: "Default".to_owned(),
            },
            emulators: vec![side("Default", &[0, 2, 7], 1), side("background", &[2], 0)],
            service_duplicated: false,
            runtime_desktop: Some("Default".to_owned()),
        };
        let bound = BTreeMap::from([
            ("node.b".to_owned(), 2_u16),
            ("node.a".to_owned(), 0_u16),
            ("node.c".to_owned(), 5_u16),
        ]);
        let (running, unmanaged) = windows_of(&placement, &bound);
        assert_eq!(running, vec!["node.a".to_owned(), "node.b".to_owned()]);
        assert_eq!(unmanaged, 2, "number 7 and the unnumbered window");

        let (running, unmanaged) = windows_of(&placement, &BTreeMap::new());
        assert!(running.is_empty());
        assert_eq!(unmanaged, 4);
    }
}

// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #490 ENTRY-A (0.12.77; register §1.494; `contracts/policy-suspension.md`, "A failure
//! at the entry"; `contracts/scheduling-blackout.md`, "Order of the deferrals", position 4b). The
//! 11-20 production defect: a package left a game on a screen no package knows; every task due
//! after it failed at its entry (0 steps of its main package), was dispatched again within seconds
//! by the immediate rerun until its runs of the day were spent, a rule whose
//! `escalation_threshold` is 1 was paused by one such failure, and once the runs were spent nothing
//! triggered a recovery. Requirements (the coordinator's work order of 11-20, tests 1 to 5):
//!
//! - T1: a failure at the entry settles as a condition of the instance: its counts given back, no
//!   streak, no retry, no rerun owed; the instance is blocked, and the next evaluation dispatches
//!   nothing there, its candidates waiting `instance_entry_blocked`, which the not-running row says;
//! - T2: a rule whose `escalation_threshold` is 1 is not paused by a failure at its entry, and still
//!   is by a failure in a step of its main package;
//! - T1, T3, T4 replayed on a fake device: a scheduled run on a screen its packages do not know fails
//!   in its prerequisite layer with `contained_task_page_unknown`; it blocks its instance and enters
//!   the ladder by `pack_logic`; the ladder ends without success, the instance stays blocked and a
//!   person is told once; a client's run on the instance is not refused and its success unblocks it;
//! - T3: a recovery the ladder's cool-down held back is taken up at the cool-down's end, its success
//!   unblocks the instance, and the due task is dispatched again.
//! - T5 (a step failure as before) is the existing tests, unchanged.
//!
//! ENTRY-A2's tests (a) to (e), fix round 1's F4, fix round 2's R3 (b) and R4 (a) to (c), and fix
//! round 3's K1 (a) to (d) and K2 (a) and (b) tested whose failure a failure at the entry is (a
//! recovery, what ran first, the conditions in a row, another task let in) and the pair's yield of
//! its turn; fix round 4 removes both (no failure at the entry counts against its rule), and they
//! are gone. None was on main.
//!
//! The policy-level tests settle with the host's test hook that arms the next settlement as one of a
//! run that failed at its entry (the live settlement tells that from the run's own records, which
//! the replays exercise), or as one whose main package started after its entry check; a recovery
//! is told to the blocks as the end of their block (the replays run real ladders). No clock is read
//! in this file, and every bounded wait takes `GATE_WAIT`.
//!
//! Fix round 1 (the coordinator's work order of 11-21 after the independent review of #1853):
//!
//! - F1 (item 1): under the shipped defaults, whose `exclude_codes` name the prerequisite codes and
//!   `contained_task_return_home_entry_unmatched`, a scheduled run whose prerequisite's entry, or
//!   whose return-home layer's recheck, is unmatched fails at its entry: no immediate rerun, its
//!   admission given back, the instance blocked, and the block's own ladder (`pack_logic`, by the
//!   code's class) admitted and climbed; it cannot recover, so the instance stays blocked and one
//!   person is told by `instance_entry_blocked_recovery_failed` (the ladder's end and its trigger
//!   item; the bullet "the exhausted ladder" of item 2 too, as the first replay below);
//! - F2 (item 2): a blackout that covers the instance ends the block and drops its held recovery,
//!   and none comes after the blackout; business capacity's refusal keeps the recovery held,
//!   nothing recorded, until capacity returns, when it is admitted and recovers; a fence ends the
//!   block and drops its held recovery; a block that lasts
//!   `scheduling.unavailable_probe.attention_after_ms` tells a person once
//!   (`instance_entry_blocked_awaiting_person`, one code, one cause), its recovery still held;
//! - F3 (item 3): a store update package's task of an entry-blocked instance is dispatched.
//!
//! Fix round 2 (the coordinator's work order of 11-21 after the second independent review):
//!
//! - R1 (ruling 1): a capture backend failure in a prerequisite layer of a scheduled run under the
//!   shipped defaults is no failure at the entry: settled as before this slice (no count of
//!   failures at the entry, no block, no refund), its ladder the one its trigger item starts;
//! - R2 (ruling 2): the first block climbs as configured; one set with nothing let in since the
//!   previous block ended climbs from the application restart; one after a run got in as
//!   configured;
//! - R3 (a) (rulings 2 and 3; the production path): after a recovery at the return-home rung, the
//!   same task's next failure at its entry is a condition and its block's recovery climbs from the
//!   application restart (fix round 3: once the stretch's paced time and the window allow);
//! - R5 (ruling 5): an exhausted climb tells a person once, waits, and climbs again by itself, and
//!   the second climb recovers; a panicked worker tells a person and nothing climbs again;
//! - R6 (ruling 6): two blocks chained by a recovery that let nothing in are one stretch: a person
//!   is told once, at the stretch's threshold;
//! - R7 (ruling 7): a claim the queue refuses for many ticks is tried again on the growing
//!   interval, its refusal recorded once.
//!
//! Fix round 3 (the coordinator's work order of 11-21 after the third independent review):
//!
//! - K3 (ruling 3): a later climb of a stretch waits the interval after a `recovered` that let
//!   nothing in, and after an interruption by business capacity; after a run got in the next
//!   block's climb does not wait (and starts as configured, ruling 5);
//! - K4 (ruling 4): the game's update dialog ends the climb, a person is told once with its word,
//!   nothing climbs again in the stretch, and the store update task is dispatched on the blocked
//!   instance.
//!
//! Fix round 4 (the coordinator's work order of 11-21 after the fourth independent review; a
//! failure at the entry never counts against its rule):
//!
//! - M1 (ruling 1): a pair's second and third failures at the entry, another scheduled run let in
//!   before each, leave its rule's streak at zero and its rule not paused under a threshold of 1;
//! - M2 (ruling 2 and the coordinator's addition to it): after its first failure the pair waits the
//!   first interval from its block's end, so the healthy task runs first, after its second twice
//!   that, and a run of the pair that settles otherwise starts it from nothing;
//! - M3 (ruling 3): at the threshold the pair is set aside until its window's end and a person is
//!   told once, and it is dispatched again after the window; a failure with nothing let in since
//!   the previous one does not count; two broken pairs and a healthy task: the healthy task runs
//!   and both pairs are set aside in turn;
//! - M4 (ruling 4): the second climb of a stretch skips the emulator's rung, the first climb of a
//!   new stretch does not;
//! - M5 (ruling 5): a store update task's success between two failures at the entry clears the
//!   wait and counts toward nothing;
//! - M6 (the lease end's two in-memory flags): on a page graph with no prerequisite chain, a
//!   failure before its main package started is a failure at the entry at its lease end, one after
//!   it is not;
//! - M7 (the coordinator's addition to rulings 2 and 3): a catalogue that changes a set-aside pair's
//!   package frees it at once.
//!
//! Fix round 5 (the coordinator's work order of 11-21 after the fifth independent review):
//!
//! - N1 (ruling 1): a sensitive task's failure at the entry, under a threshold of 1, settles as a
//!   condition, its admission given back, the instance blocked, the rule not paused, no streak;
//! - N3 (a) (ruling 3, case (a)): after an outage the pairs at the maximum no longer come due
//!   together (the broken one waits one first interval more), the healthy task runs in the round
//!   after the broken one's failure, its run let in ends every wait at once and keeps what counts
//!   against a pair; N3 (b) (ruling 3 (i)): past the maximum, one first interval more per failure;
//! - N4 (ruling 4): a store update task whose main package started and failed raises nothing and
//!   ends no wait;
//! - ruling 5: the first replay asserts that after an exhausted climb the block's later climbs
//!   start at the application restart, whichever path builds them.
//!
//! M1, M2, M3 (a), M3 (c), M7 and R2 change with ruling 3 (ii) (a scheduled run let in ends every
//! pair's wait), and every policy-level admission comes after the previous run's lease lapsed
//! (`LEASE_LAPSED_MS`: M1 failed on fix round 4's head admitting a run two seconds after another);
//! M4 ends its first block with a recovery (the review's M4) and waits for each climb's end as the
//! other replays do.
//!
//! Fix round 6 (the coordinator's work order of 11-21 after the sixth independent review):
//!
//! - P3 (ruling 3, the review's case): after an outage that left two healthy pairs with long waits,
//!   a broken pair with none, first in the order, holds them back one first interval after each of
//!   its blocks, not their own interval; the first healthy pair runs a minute after the broken
//!   pair's second block, and the broken pair is set aside at its next failure (threshold 1) or the
//!   one after (threshold 2); P3 (b) (ruling 3 as built): two broken pairs ahead of a healthy one
//!   do not take turns ahead of it, a pair whose interval is not longer than the setter's waiting
//!   its own;
//! - P4 (ruling 4): in composer mode a changed package frees the pairs at one check and not again
//!   at the next, also while another game's root is broken.
//!
//! M6's `main` names its entry as the set `{menu}` (ruling 1); K3 (c), R3 (a), K4, M4 and M6 run a
//! startup package that checks no entry (ruling 2), as K3 (a), K3 (b) and R5 (a) do.
//!
//! Fix round 7 (the coordinator's work order of 11-21 after the seventh independent review, and
//! its addition after CI on fix round 6's head):
//!
//! - Q1 (a) (ruling 1): at a block's end the pair that set it waits its own interval and the other
//!   pairs take turns, least recently failed first, one first interval apart; a running wait that
//!   is longer stands, a pair set aside takes no place; Q1 (b): the seventh review's case, the
//!   healthy pair let in once each broken pair ahead of it failed once more;
//! - N3 (a), P3 and P3 (b) re-derived for the turn order (P3 (b) tells it from fix round 6's rule);
//!   P4 sets its pair aside before the first check that compares and asserts that the freeing
//!   check activated no catalogue (ruling 4); the seeded pair's window ends at a real time;
//! - M4 waits for its third climb's end with the manual clock moving (the emulator rung's
//!   readiness wait reads the Runtime clock while it sleeps in real time).
//!
//! Fix round 8 (the coordinator's work order of 11-21 after fix round 7):
//!
//! - Q1 (a) (ruling 1): two pairs set the block (the test seam counts a second one among its
//!   setters); they take the places after the others in the order of their latest failures, not
//!   of their ids, and the one whose own interval is later than its place keeps it;
//! - Q1 (b), N3 (a), P3, P3 (b) and M3 (c) re-derived: a pair that set the block takes the place
//!   after the other pairs with a count in a row (P3 (b) tells it from fix round 7's rule; in P3
//!   the healthy pair runs a minute after the broken pair's first block);
//! - M4 (ruling 3): its third climb's waits fail at once with a fatal error the Runtime latched.
//!
//! Fix round 9 (the coordinator's work order of 11-21 after CI on fix round 8's head):
//!
//! - P3: in the round a minute after the first block's end `OTHER`, ranked behind `BROKEN`, is
//!   passed over as one behind the instance's winner before its eligibility, where its wait would
//!   be read, is asked; the test asserts that (its wait is asserted on its pair).
//!
//! #503 LADDER-HOLD (0.12.112; `contracts/emulator-control.md`, "Cool-down";
//! `contracts/policy-suspension.md`, "A pair whose runs keep failing"), the third shape of the hole
//! AVAIL-1 and ENTRY-A closed, replayed on M6's fixture (a run whose main package starts and fails,
//! so nothing is blocked): the recovery the cool-down suppresses is kept with the instance and taken
//! up at the window's end (T1), let go by a run that succeeds (T2) and by a pause (T3), a later one
//! replacing it (T4); the pair whose failure met the ladder waits for the window's end while a
//! client's run is not held (T5), and outside a window the ladder starts at once (T6); the gate on
//! its own (T7). The ENTRY-A and AVAIL-1 tests above are unchanged. Fix round 2: a ladder that
//! holds or waits for the instance holds the pair too (T9); the wait follows the pair's latest
//! failure alone and ends for good once nothing holds it (T10, and across activity windows T11); a
//! resume (T12), an entry block set on the instance (T13) and a fence (T14) let the kept recovery
//! go.
//!
//! The owner's ruling of 12-08 (E1 to E7): one failure at the entry holds its pair alone; the
//! instance is blocked only when another pair failed at its entry within
//! `scheduling.unavailable_probe.attention_after_ms` before it and no run was let in there since
//! (E2 (a); the ruling's fix round 1: any run, and no longer for ever), when the failure's own
//! recovery did not recover (E2 (b), at the settlement or at that recovery's end) or when it is
//! blocked already. The tests whose subject is the block itself (its end, its recoveries, its
//! stretch, the turn order at its end) seed another pair's failure, at the Runtime clock's time,
//! before each failure that is to block ([`witness`], E2 (a)), so they run as before; T1, T2 and
//! the replay of T1, T3 and T4 assert the new behaviour (no block at one failure; the replay's
//! block set by its exhausted ladder); R5 (a) and K4 run unchanged, their block set by E2 (b).
//! New: one failure holds its pair and another task runs (E1); a second pair's failure blocks, not
//! after a run let in (E2 (a)), not past the threshold (E2 (a), late) and not after a client's run
//! that succeeded (E2 (a), a client's run); a recovery that did not recover sets the block at its
//! end (E2 (b)); the pair waits for the window its failure met the ladder in (E3); an excluded
//! code alone climbs no ladder (E4); a long series tells a person once per series (E5); alone, the
//! task is tried again at its interval, blocking and restarting nothing (E7).
//!
//! SETASIDE-KEEP (`contracts/policy-suspension.md`, "A pair that keeps failing at its entry",
//! *Released, its evidence kept*): a catalogue's activation and a changed package no longer clear
//! every pair; they release the pairs they may have changed and keep the evidence. M7 and P4
//! assert the release (the pair kept, its count against it too) where they asserted the pair gone.
//! New: on the production shape, two members of one device that run two games, another game's
//! placement leaves the set-aside pairs of two rules of one package and its own game's releases
//! them, an instance whose game cannot be told released with the other game's (SK1); released,
//! other packages count from one (SK3); a catalogue that binds the task as before keeps the pair
//! set aside and one without the task drops it (SK4); a pair whose binding before cannot be told is
//! released, its evidence kept (SK5); a lone pair that fails while healthy runs get in between is
//! set aside at its threshold, never blocking the instance (SK7). Fix round 1 (the coordinator's
//! correction of K3): released, the same packages failing again with nothing let in since the
//! release only wait, and their failure after a run let in sets the pair aside and tells a person
//! again (SK2, which asserted a set-aside at once before); a run let in before the first failure
//! after the release opens the way at once (SK8); a release in the cool-down window the pair's
//! failure met leaves the pair waiting for that window's end (SK9).

use super::gate_369_s6c::{instance_scope, pause, resume};
use super::gate_373_nav3a::{
    AWAY, DONE, LEAD, MAIN, MENU, OPEN, Pack, RETURN_HOME, SHOP, StandardRoot, route, screens,
};
use super::gate_373_nav6::{
    BLACK, Overlay, RED, away_to_home, entry_away_to_home, frame, script, update_root,
};
use super::gate_386_sr2b1::{admit, failure_of, start};
use super::gate_386_sr4a3::{once, silence_manifest};
use super::gate_480_pg2b::hold_next_rung_step;
use super::instance_workers::{
    admit_ladder_run, all_events, ladder_end_code, ladder_finished, ladder_setup_with_package,
    ladder_setup_with_packages, phases, rung_outcomes, wait_for_ladder_end, wait_until,
    wait_until_or,
};
use super::*;
use crate::codes::HostCode;
use crate::failure_identity::{FailureIdentity, IdentityFrame, IdentityPackage};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{LadderClass, Outcome};
use actingcommand_contract::{
    ConfigSettingChange, PolicyControlStateRecord, PolicyFailureRecord, RecoveryLadderOutcome,
    RecoveryLadderSuppression, RecoveryLadderTrigger, RecoveryRung, RecoveryRungOutcome,
    RecoveryRungPlan, RecoveryRungSkipReason, RecoveryRungState, RecoveryTriggerMatch,
    RuntimeConfigManifest, RuntimeLifecyclePhase, RuntimePayload,
};
use actingcommand_host_metrics::{
    CapacitySample, CapacityTarget, HostSample, HostSampler, ProcessLoadThresholds,
};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use serde_json::{Value, json};

const TASK: &str = "fixture.observe";
const PAGE_UNKNOWN: &str = "contained_task_page_unknown";
const BLOCKED: &str = "instance_entry_blocked";
/// A run's runtime, within the budget fixture's runtime budget.
const RUN_MS: u64 = 75_000;
/// The catalog fixture task's next occurrence after a run at the fixture's instant, plus one
/// default policy cadence (gate_489_avail1's).
const NEXT_DISPATCH_UNIX_MS: u64 = POLICY_NOW_UNIX_MS + 3_600_000 + 1_000;
/// The ladder's cool-down window left when the replayed run fails (T3).
pub(super) const COOLDOWN_LEFT_MS: u64 = 600_000;
/// The second task of the same rule on the policy instance, of a lower priority.
const OTHER: &str = "fixture.other";
/// The catalog fixture's `on_failure.retry_backoff_ms`: a first failure's backoff.
const BACKOFF_MS: u64 = 30_000;
/// F1: two codes of class `pack_logic_mismatch` that the shipped `exclude_codes` name.
const PREREQUISITE_UNMATCHED: &str = "contained_task_prerequisite_entry_unmatched";
const RETURN_HOME_UNMATCHED: &str = "contained_task_return_home_entry_unmatched";
/// F1 (b): the scheduled run's bound recovery package, not the game's return-home package.
const BOUND: &str = "neutral.test.bound_return_home";
/// F2: the shipped `scheduling.unavailable_probe.attention_after_ms`.
pub(super) const ATTENTION_AFTER_MS: u64 = 3_600_000;
/// F3: the store update task, its procedure and the ordinary task's procedure (gate_upd1's).
const STORE_TASK: &str = "t_store_update";
const STORE_PROCEDURE: &str = "procedure.store_update";
const UPDATE_KEY: &str = "health.application.update_required";
const MINUTE_MS: u64 = 60_000;
/// F3: past the longest interval the catalog fixture's activity profile samples after an
/// admission (five minutes) from the ordinary task's admission.
const ACTIVITY_INTERVAL_PAST_MS: u64 = 10 * MINUTE_MS;
/// M1: a day, so the next admission is in the next activity window of the budget fixture's
/// profile (one window a day).
const DAY_MS: u64 = 86_400_000;
/// K3 (fix round 3, ruling 3): `scheduling.unavailable_probe`'s first and longest interval in the
/// configuration the pacing tests run on, two hours: longer than the ten-minute cool-down window,
/// so the wait a later climb keeps is the stretch's interval, not the window.
const PACED_MS: u64 = 7_200_000;
/// R3, R5: the instance's own startup package.
const STARTUP: &str = "neutral.test.startup";
/// R3, R5: the shipped `scheduling.unavailable_probe.first_interval_ms`, the wait before a
/// block's climb after its first exhausted one; fix round 4 (ruling 2): a pair's wait after its
/// first failure at the entry in a row, doubling (the shipped `factor` 2) after each further one.
const FIRST_INTERVAL_MS: u64 = 60_000;
/// Fix round 4 (ruling 7): the bound of every wait on a channel in this file, as `gate_480_pg2b`'s;
/// it only bounds a broken run.
const GATE_WAIT: Duration = Duration::from_secs(120);
/// Fix round 4: a run that fails at its entry at once (the settlement hook's policy-level runs).
const ENTRY_RUN_MS: u64 = 1_000;
/// Fix round 4 (the coordinator's addition to ruling 2): how long a block lasts in the policy-level
/// tests (its climb), from the failure's settlement to the recovery that ends it; longer than a
/// pair's first two waits (one and two minutes), so a wait counted from the settlement would have
/// passed when the block ends.
const BLOCK_MS: u64 = 3 * MINUTE_MS;
/// Fix round 4 (K3 a): an hour, `scheduling.unavailable_probe`'s first interval there.
const HOUR_MS: u64 = 3_600_000;
/// Fix round 4 (M3 c): a third task of the budget fixture's rule, between `TASK` and `OTHER`.
const BROKEN: &str = "fixture.broken";
/// Fix round 5 (CI on fix round 4's head: M1 admitted `OTHER` two seconds after `TASK`): past the
/// test configuration's lease TTL (5 s, `config`), so the lease of the run before, which the
/// settlement hook does not release, has lapsed when the next run is admitted.
const LEASE_LAPSED_MS: u64 = 10_000;

// ---- The policy-level fixture.

/// The budget fixture (one task, due at every evaluation) with `on_failure.escalation_threshold`.
fn sources(escalation_threshold: u16) -> CatalogSources {
    sources_at(1, escalation_threshold)
}

/// Fix round 4 (M7): [`sources`] as the catalog version `version`.
fn sources_at(version: u64, escalation_threshold: u16) -> CatalogSources {
    let mut sources = budget_policy_sources(version);
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("the task fixture");
    tasks["tasks"][0]["on_failure"]["escalation_threshold"] = json!(escalation_threshold);
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("the task bytes");
    sources
}

/// [`sources`] with a second task, `OTHER`: the same rule under its own procedure and a lower
/// priority (50; `TASK`'s is 100), due at every evaluation too, so it is dispatched when `TASK`
/// is not.
fn two_tasks(escalation_threshold: u16) -> CatalogSources {
    two_tasks_at(1, escalation_threshold)
}

/// Fix round 4 (M7): [`two_tasks`] as the catalog version `version`.
fn two_tasks_at(version: u64, escalation_threshold: u16) -> CatalogSources {
    let mut sources = sources_at(version, escalation_threshold);
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("the task fixture");
    let mut other = tasks["tasks"][0].clone();
    other["id"] = json!(OTHER);
    other["procedure_ref"] = json!("procedure.observe-b");
    other["priority"] = json!(50);
    other["produces"] = json!([]);
    other["instance_overrides"] = json!([]);
    tasks["tasks"]
        .as_array_mut()
        .expect("the tasks")
        .push(other);
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("the task bytes");
    sources
}

/// Fix round 4 (M3 c): [`two_tasks`] with a third task, `BROKEN`, of the same rule under its own
/// procedure (the fixture manifest's third binding), ranked between them (priority 75), due at
/// every evaluation too.
fn three_tasks(escalation_threshold: u16) -> CatalogSources {
    three_tasks_at(1, escalation_threshold)
}

/// SETASIDE-KEEP (SK5): [`three_tasks`] as the catalog version `version`.
fn three_tasks_at(version: u64, escalation_threshold: u16) -> CatalogSources {
    let mut sources = two_tasks_at(version, escalation_threshold);
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("the task fixture");
    let mut broken = tasks["tasks"][1].clone();
    broken["id"] = json!(BROKEN);
    broken["procedure_ref"] = json!("procedure.detect");
    broken["priority"] = json!(75);
    tasks["tasks"]
        .as_array_mut()
        .expect("the tasks")
        .push(broken);
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("the task bytes");
    sources
}

/// A failure identity whose base is `code` (its main package not measured) with the frame mark
/// `frame`.
fn identity(code: &str, frame: IdentityFrame) -> String {
    FailureIdentity {
        base: code.to_owned(),
        key: "0".repeat(12),
        main: IdentityPackage {
            id_hash: "0a1b2c3d".to_owned(),
            hash: "x".to_owned(),
        },
        layers: Vec::new(),
        frame,
    }
    .encode()
}

/// SETASIDE-KEEP (SK3): [`at_entry`] of a run whose main package was measured with the content
/// hash `hash` (twelve hex digits): its packages are other than [`at_entry`]'s, whose main package
/// was not measured.
fn at_entry_measured(intent: &DispatchIntent, hash: &str) -> PolicyExecutionInput {
    PolicyExecutionInput::Failed {
        outcome: Outcome::new(SharedCode::ContainedTaskPageUnknown),
        failure_identity: Some(
            FailureIdentity {
                base: PAGE_UNKNOWN.to_owned(),
                key: "0".repeat(12),
                main: IdentityPackage {
                    id_hash: "0a1b2c3d".to_owned(),
                    hash: hash.to_owned(),
                },
                layers: Vec::new(),
                frame: IdentityFrame::unique(&intent.decision_id),
            }
            .encode(),
        ),
        class: PolicyFailureClass::Recoverable,
    }
}

/// `intent`'s run failed in its prerequisite layer on a screen the layer does not know: the input
/// the live settlement builds for it (a failure that does not accumulate, its `F` unique).
fn at_entry(intent: &DispatchIntent) -> PolicyExecutionInput {
    PolicyExecutionInput::Failed {
        outcome: Outcome::new(SharedCode::ContainedTaskPageUnknown),
        failure_identity: Some(identity(
            PAGE_UNKNOWN,
            IdentityFrame::unique(&intent.decision_id),
        )),
        class: PolicyFailureClass::Recoverable,
    }
}

/// A step of the main package did not reach its page: a failure that accumulates.
fn in_a_step() -> PolicyExecutionInput {
    PolicyExecutionInput::Failed {
        outcome: Outcome::new(
            actingcommand_execution_kernel::ExecutionKernelCode::PageConfirmationFailed.code(),
        ),
        failure_identity: Some(identity("page_confirmation_failed", IdentityFrame::None)),
        class: PolicyFailureClass::Recoverable,
    }
}

/// The pair's latest L7 value record in the ledger.
fn latest_value_record(host: &RuntimeHost) -> PolicyControlStateRecord {
    all_events(host)
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Policy(PolicyPayload::ControlStateRecorded(payload))
                if payload.state().task_id == TASK =>
            {
                Some(payload.state().clone())
            }
            _ => None,
        })
        .next_back()
        .expect("the pair's L7 record")
}

/// The policy's evaluation of the policy instance at `at`.
fn evaluate(host: &RuntimeHost, at: u64, seed: u64) -> actingcommand_policy::PolicyEvaluation {
    host.evaluate_policy_cycle_with_test_inputs(
        &policy_facts(),
        &policy_resources(),
        EvaluationTime {
            unix_ms: at,
            monotonic_ms: at,
        },
        seed,
        PolicyTrigger::FactsChanged,
    )
    .expect("evaluate the policy")
    .evaluation
    .expect("an evaluation")
}

/// Whether `evaluation` dispatched `task_id` on the policy instance.
fn dispatched(evaluation: &actingcommand_policy::PolicyEvaluation, task_id: &str) -> bool {
    evaluation
        .dispatch_intents
        .iter()
        .any(|intent| intent.task_id == task_id && intent.instance_id == POLICY_INSTANCE_ALIAS)
}

/// The `instance_entry_blocked` reason of `task_id` on the policy instance in `evaluation`.
fn block_reason(
    evaluation: &actingcommand_policy::PolicyEvaluation,
    task_id: &str,
) -> Option<Outcome> {
    evaluation
        .decisions
        .iter()
        .filter(|decision| {
            decision.task_id == task_id
                && decision.instance_id.as_deref() == Some(POLICY_INSTANCE_ALIAS)
        })
        .flat_map(|decision| decision.reasons.iter())
        .find(|reason| reason.outcome.is(HostCode::InstanceEntryBlocked))
        .map(|reason| reason.outcome.clone())
}

/// Fix round 4 (rulings 2 and 3): the reason `code` of `task_id` on the policy instance in
/// `evaluation`.
fn reason_of(
    evaluation: &actingcommand_policy::PolicyEvaluation,
    task_id: &str,
    code: HostCode,
) -> Option<Outcome> {
    evaluation
        .decisions
        .iter()
        .filter(|decision| {
            decision.task_id == task_id
                && decision.instance_id.as_deref() == Some(POLICY_INSTANCE_ALIAS)
        })
        .flat_map(|decision| decision.reasons.iter())
        .find(|reason| reason.outcome.is(code))
        .map(|reason| reason.outcome.clone())
}

/// The policy instance's not-running row as `ScheduleExplanation` answers it: its `why` and since
/// when.
fn not_running(host: &RuntimeHost) -> (Outcome, u64) {
    let mut client = TestClient::connect(host);
    let request = client.request(RuntimeOperation::ScheduleExplanation {
        instance: Some(POLICY_INSTANCE_ALIAS.to_owned()),
        candidates: false,
        with_paused_tasks: false,
    });
    let receipt = client.send(&request);
    let Some(RuntimeResult::ScheduleExplanation { explanation }) = receipt.result() else {
        panic!("a schedule explanation: {receipt:?}");
    };
    let entry = explanation
        .instances
        .first()
        .unwrap_or_else(|| panic!("the instance's entry: {explanation:?}"));
    (
        entry.not_running.why.clone(),
        entry.not_running.since_unix_ms,
    )
}

/// The record a failure at the entry settles to: a condition, its counts given back, the pair's
/// counters as they were (none), no retry, no pause, its identity's `F` an entry failure's.
fn assert_settled_at_entry(failure: &PolicyFailureRecord) {
    assert_settled_at_entry_with(failure, PAGE_UNKNOWN);
}

/// [`assert_settled_at_entry`] of a failure whose code is `code`.
fn assert_settled_at_entry_with(failure: &PolicyFailureRecord, code: &str) {
    assert_condition_at_entry_with(failure, code);
    assert_eq!(
        (failure.consecutive_same_error, failure.escalation_streak),
        (0, 0)
    );
}

/// [`assert_settled_at_entry_with`] but for the rule's counters, which a condition keeps as the
/// pair's latest failure of another kind left them.
fn assert_condition_at_entry_with(failure: &PolicyFailureRecord, code: &str) {
    let condition = failure.condition.expect("a condition");
    assert!(condition.refunded, "{failure:?}");
    assert_eq!(condition.count, 1, "{failure:?}");
    assert_eq!(failure.disposition, PolicyFailureDisposition::Continue);
    assert_eq!(failure.effective_class, PolicyFailureClass::Recoverable);
    assert_eq!((failure.retry_attempt, failure.retry_at_unix_ms), (0, None));
    assert_eq!(crate::policy_control::pause_cause(failure), None);
    assert_eq!(failure.outcome.code().as_str(), code);
    let identity = failure
        .failure_identity
        .as_deref()
        .and_then(FailureIdentity::parse)
        .expect("a v2 failure identity");
    assert!(
        identity.at_entry() && !identity.accumulates(),
        "{identity:?}"
    );
    assert!(crate::policy_control::entry_blocked(failure));
}

// ---- T1, T2.

/// T1: the run of the budget fixture's task (its daily limit 4) fails at its entry. Its record is a
/// condition of the instance; the pair's value record holds no count for the day, no failure streak
/// and no owed rerun. The owner's ruling of 12-08 (E1): one failure at the entry blocks nothing
/// (before it, the instance was blocked by that run); its pair waits its first interval. An
/// evaluation a second later dispatches nothing: the task, due at every evaluation, waits
/// `instance_entry_task_waiting` naming the run, its failure and since when, not
/// `instance_entry_blocked`, with no immediate rerun; the not-running row does not say the
/// instance is blocked.
#[test]
fn entry_a_t1_a_failure_at_the_entry_settles_as_a_condition_and_blocks_the_instance() {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&sources(2))
        .expect("activate the catalog");
    let (intent, admission) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    assert_eq!(admission.budget.task_daily_used, Some(1));
    clock.advance(RUN_MS);
    host.settle_next_policy_run_at_entry_for_test()
        .expect("arm the settlement");
    let settled = host
        .record_policy_dispatch_outcome(&intent.decision_id, &at_entry(&intent))
        .expect("the settlement");
    let failure = failure_of(&settled);
    assert_settled_at_entry(&failure);

    let record = latest_value_record(&host);
    assert!(
        record.daily_counts.iter().all(|count| count.count == 0),
        "the run's count is given back: {record:?}"
    );
    assert!(record.failure_streak.is_none(), "no streak: {record:?}");
    assert!(
        record.condition_reruns.is_none(),
        "no rerun owed: {record:?}"
    );

    assert_eq!(
        host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block"),
        None,
        "one failure at the entry blocks nothing (E1)"
    );
    let until = settled.observed_at_unix_ms + FIRST_INTERVAL_MS;
    assert_eq!(pair(&host, TASK), Some((1, 0, until, false)), "its pair");

    let at = settled.observed_at_unix_ms + 1_000;
    advance_manual_clock_to(&clock, at);
    let evaluation = evaluate(&host, at, 200);
    assert!(
        !dispatched(&evaluation, TASK),
        "the task waits: {evaluation:#?}"
    );
    assert!(
        evaluation
            .dispatch_intents
            .iter()
            .all(|intent| intent.instance_id != POLICY_INSTANCE_ALIAS),
        "no candidate of the instance: {evaluation:#?}"
    );
    assert_eq!(block_reason(&evaluation, TASK), None, "no block");
    let reason = reason_of(&evaluation, TASK, HostCode::InstanceEntryTaskWaiting)
        .unwrap_or_else(|| panic!("the task waits for its pair: {evaluation:#?}"));
    assert_eq!(reason.value("count"), Some(&json!(1)));
    assert_eq!(reason.value("next_eligible_unix_ms"), Some(&json!(until)));
    assert_eq!(
        reason.value("instance_id"),
        Some(&json!(POLICY_INSTANCE_ALIAS))
    );
    assert_eq!(reason.value("task_id"), Some(&json!(TASK)));
    assert_eq!(
        reason.value("decision_id"),
        Some(&json!(intent.decision_id))
    );
    assert_eq!(reason.value("failure_code"), Some(&json!(PAGE_UNKNOWN)));
    assert_eq!(
        reason.value("observed_at_unix_ms"),
        Some(&json!(settled.observed_at_unix_ms))
    );
    assert!(
        !evaluation
            .decisions
            .iter()
            .flat_map(|decision| decision.reasons.iter())
            .any(|reason| reason.outcome.code().as_str() == "failure_retry_immediate"),
        "no immediate rerun: {evaluation:#?}"
    );
    let (why, _) = not_running(&host);
    assert_ne!(why.code().as_str(), BLOCKED, "{why:?}");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// T2: a rule whose `escalation_threshold` is 1. A failure at its entry settles as a condition and
/// does not pause its pair; the same rule's failure in a step of its main package (on a fresh root)
/// still pauses it at once (`repeated_failure`). Neither blocks the instance (the owner's ruling of
/// 12-08, E1: one failure at the entry no longer does).
#[test]
fn entry_a_t2_a_threshold_of_one_pauses_a_step_failure_and_never_a_failure_at_the_entry() {
    for case in ["at_entry", "in_a_step"] {
        let root = TempDir::new().expect("tempdir");
        let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
        host.activate_policy_catalog(&sources(1))
            .expect("activate the catalog");
        let (intent, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
        clock.advance(RUN_MS);
        let input = if case == "at_entry" {
            host.settle_next_policy_run_at_entry_for_test()
                .expect("arm the settlement");
            at_entry(&intent)
        } else {
            in_a_step()
        };
        let failure = failure_of(
            &host
                .record_policy_dispatch_outcome(&intent.decision_id, &input)
                .expect("the settlement"),
        );
        let blocked = host
            .entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block");
        if case == "at_entry" {
            assert_settled_at_entry(&failure);
            assert!(
                blocked.is_none(),
                "{case}: one failure at the entry blocks nothing"
            );
        } else {
            assert_eq!(failure.condition, None, "{case}");
            assert_eq!(
                failure.disposition,
                PolicyFailureDisposition::PausedTask,
                "{case}"
            );
            assert_eq!(
                crate::policy_control::pause_cause(&failure).map(crate::codes::PauseCause::as_str),
                Some("repeated_failure"),
                "{case}"
            );
            assert!(blocked.is_none(), "{case}");
        }
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close the host");
    }
}

// ---- The pairs' runs at the policy level.

/// The clock moved to `at` and the next dispatch on the policy instance evaluated and admitted
/// there: its intent. The run admitted before it still holds its lease (the settlement hook
/// releases none), lapsed by now (every caller admits past the 5 s TTL of `config`).
fn admit_at(host: &RuntimeHost, clock: &ManualRuntimeClock, at: u64, seed: u64) -> DispatchIntent {
    advance_manual_clock_to(clock, at);
    // The lease sweep's thread ends a lapsed lease under the instance's admission guard, without
    // its key (`expire_due_leases`, `cleanup_expired_if_guard_free`): on a loaded CI runner its
    // records and the session's close held the guard past the admission's 100 ms retry, which
    // refused the admission `dispatch_instance_contended` (2026-11-22, `entry_m3_b` and
    // `entry_p3_b`). So the lapsed lease is ended here, on this thread, by the sweep's own scan,
    // which waits for a scan of the sweep under way; the sweep's scans are then held off until the
    // admission is done, so nothing else holds the guard at the admission.
    host.expire_due_leases_for_test()
        .expect("end the run before's lapsed lease");
    let scan = host
        .hold_lease_expiry_scan_for_test()
        .expect("hold the lease sweep's expiry scan");
    let (holder, waiting) = host
        .instance_claims_for_test(POLICY_INSTANCE_ALIAS)
        .expect("instance claims");
    assert!(
        holder.is_none() && waiting.is_empty(),
        "the lease before has ended and nothing waits for the key: {holder:?}, {waiting:?}"
    );
    let intent = admit(host, at, seed, false).0;
    drop(scan);
    intent
}

/// `intent`'s run, `run_ms` long (fix round 4), settled as one that failed at its entry in its
/// prerequisite layer (the input the live settlement builds): its execution record.
fn settle_at_entry_after(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    intent: &DispatchIntent,
    run_ms: u64,
) -> actingcommand_contract::PolicyExecutionEventData {
    clock.advance(run_ms);
    host.settle_next_policy_run_at_entry_for_test()
        .expect("arm the settlement");
    host.record_policy_dispatch_outcome(&intent.decision_id, &at_entry(intent))
        .expect("the settlement")
}

/// Fix round 4: `intent`'s run, `ENTRY_RUN_MS` long, succeeded: its execution record.
fn succeed(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    intent: &DispatchIntent,
) -> actingcommand_contract::PolicyExecutionEventData {
    clock.advance(ENTRY_RUN_MS);
    host.record_policy_dispatch_outcome(&intent.decision_id, &PolicyExecutionInput::Succeeded)
        .expect("the success")
}

/// The policy instance's entry block, which must be set: its gate.
fn blocked_by(host: &RuntimeHost) -> crate::entry_block::EntryBlockGate {
    host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the instance's block")
        .expect("the instance is blocked")
        .0
}

/// A recovery of the policy instance ended its block (at whichever rung): the instance is not
/// blocked after it.
fn recover(host: &RuntimeHost) {
    host.recover_instance_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the recovery's success");
    assert_eq!(
        host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block"),
        None,
        "no block after a recovery's success"
    );
}

/// Fix round 4 (the coordinator's addition to ruling 2): [`recover`] with the clock moved to `at`,
/// the block's end.
fn recover_at(host: &RuntimeHost, clock: &ManualRuntimeClock, at: u64) {
    advance_manual_clock_to(clock, at);
    recover(host);
}

/// Fix round 4 (rulings 2 and 3): `task_id`'s pair on the policy instance, if its latest scheduled
/// run failed at its entry: its failures at the entry in a row, those against it, the time before
/// which it is not dispatched and whether it is set aside.
fn pair(host: &RuntimeHost, task_id: &str) -> Option<(u32, u32, u64, bool)> {
    host.entry_pair_for_test(POLICY_INSTANCE_ALIAS, task_id)
        .expect("the pair")
}

/// Fix round 4 (ruling 3): the `instance_entry_task_set_aside_reported` warnings of `host`.
fn set_aside_reports(host: &RuntimeHost) -> Vec<Outcome> {
    failed_outcomes(host, HostCode::InstanceEntryTaskSetAsideReported)
}

/// The owner's ruling of 12-08 (E2 (a)): a pair of the policy instance no catalogue task names.
const WITNESS: &str = "fixture.witness";

/// The owner's ruling of 12-08 (E2 (a)): [`WITNESS`]'s pair seeded as one whose failure at the
/// entry came now, at the Runtime clock's time, after the instance last let a run in, set aside
/// (so the turn order at a block's end gives it no place): the next failure at the entry of a task
/// there blocks the instance, as every one did before that ruling, while it comes within
/// `attention_after_ms` of the seed (the ruling's fix round 1: a fixed time would be left behind
/// once a test's clock moved past it). Seeded again before each failure that is to block, as a run
/// let in since, or the clock, would leave it behind.
fn witness(host: &RuntimeHost) {
    host.seed_entry_pair_for_test(POLICY_INSTANCE_ALIAS, WITNESS, (1, 0, 0, true))
        .expect("seed another pair's failure at the entry");
}

/// The owner's ruling of 12-08: [`settle_at_entry_after`] of a failure that blocks the instance,
/// another pair's failure seeded first ([`witness`]).
fn settle_blocking_after(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    intent: &DispatchIntent,
    run_ms: u64,
) -> actingcommand_contract::PolicyExecutionEventData {
    witness(host);
    settle_at_entry_after(host, clock, intent, run_ms)
}

/// The owner's ruling of 12-08: [`settle_blocking_after`] of a run `RUN_MS` long.
fn settle_blocking(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    intent: &DispatchIntent,
) -> actingcommand_contract::PolicyExecutionEventData {
    settle_blocking_after(host, clock, intent, RUN_MS)
}

/// The owner's ruling of 12-08 (E5): the `instance_entry_task_failing_awaiting_person` warnings of
/// `host`.
fn failing_reports(host: &RuntimeHost) -> Vec<Outcome> {
    failed_outcomes(host, HostCode::InstanceEntryTaskFailingAwaitingPerson)
}

/// M1 (ruling 1; the settlement hook, two tasks, `escalation_threshold` 1): `TASK` fails at its
/// entry; after its block's end, while it waits, `OTHER` is dispatched and succeeds (a scheduled
/// run let in, which since fix round 5 ends `TASK`'s wait at once, ruling 3 (ii)); `TASK`'s second
/// failure at the entry comes once `OTHER`'s lease has lapsed; after that block's end `OTHER` is
/// let in again (the pair being set aside for the window, ruling 3), and `TASK`'s third failure at
/// the entry comes the next day. Each is a condition of the instance: the rule's counters 0,
/// `continue`, no retry, no pause cause, its count given back, no failure streak in the pair's
/// value record, the instance blocked by it. No failure at the entry counts against its rule,
/// whatever got in between. Fix round 5 (CI on fix round 4's head, where this test failed): every
/// admission comes after the previous run's lease lapsed (`LEASE_LAPSED_MS`; the settlement hook
/// releases none), each block lasting `BLOCK_MS`.
#[test]
fn entry_m1_failures_at_the_entry_with_another_run_let_in_before_each_never_count_against_the_rule()
{
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&two_tasks(1))
        .expect("activate the catalog");
    let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    assert_eq!(first.task_id, TASK, "the task comes first");
    let mut settled = settle_blocking_after(&host, &clock, &first, ENTRY_RUN_MS);
    assert_settled_at_entry(&failure_of(&settled));
    for (seed, next_day) in [(101, false), (103, true)] {
        let block_end = settled.observed_at_unix_ms + BLOCK_MS;
        recover_at(&host, &clock, block_end);
        let other = admit_at(&host, &clock, block_end + 1_000, seed);
        assert_eq!(other.task_id, OTHER, "the task waits, the other runs");
        let succeeded = succeed(&host, &clock, &other);
        let at = if next_day {
            POLICY_NOW_UNIX_MS + DAY_MS
        } else {
            succeeded.observed_at_unix_ms + LEASE_LAPSED_MS
        };
        let next = admit_at(&host, &clock, at, seed + 1);
        assert_eq!(next.task_id, TASK, "{seed}");
        settled = settle_blocking_after(&host, &clock, &next, ENTRY_RUN_MS);
        let failure = failure_of(&settled);
        assert_settled_at_entry(&failure);
        let record = latest_value_record(&host);
        assert!(record.failure_streak.is_none(), "no streak: {record:?}");
        assert_eq!(blocked_by(&host).decision_id, next.decision_id);
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// M2 (ruling 2 and the coordinator's addition to it; the settlement hook, two tasks,
/// `escalation_threshold` 3): `TASK`, sorted first, fails at its entry; while its block lasts
/// (`BLOCK_MS`, longer than the interval) its wait counts from that settlement, and once a recovery
/// ends the block, from the block's end. A second after that end `TASK` waits
/// `instance_entry_task_waiting` (count 1, `next_eligible_unix_ms` the wait's end, the failing run
/// named) and `OTHER`, the healthy task, is dispatched and succeeds before `TASK`'s second attempt.
/// Fix round 5 (ruling 3 (ii)): that scheduled run let in ends `TASK`'s wait at once and sets its
/// count in a row back to none, so once `OTHER`'s lease has lapsed `TASK` is dispatched with no
/// reason of its pair, long before its old wait's end, and fails at its entry again: its first in a
/// row (the first interval again), one against it (`OTHER` got in), its wait counted from that
/// block's end. At that wait's end `TASK`'s next run's main package starts after its entry check and
/// fails in a step: the pair starts from nothing, and after the step failure's backoff `TASK` is
/// dispatched with no wait.
#[test]
fn entry_m2_the_pair_waits_from_its_blocks_end_so_the_healthy_task_runs_first_and_a_run_past_its_entry_clears_it()
 {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&two_tasks(3))
        .expect("activate the catalog");
    let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    assert_eq!(first.task_id, TASK);
    let settled = settle_blocking_after(&host, &clock, &first, ENTRY_RUN_MS);
    assert_eq!(
        pair(&host, TASK),
        Some((1, 0, settled.observed_at_unix_ms + FIRST_INTERVAL_MS, false)),
        "from the settlement while the block lasts"
    );
    let block_end = settled.observed_at_unix_ms + BLOCK_MS;
    recover_at(&host, &clock, block_end);
    let until = block_end + FIRST_INTERVAL_MS;
    assert_eq!(
        pair(&host, TASK),
        Some((1, 0, until, false)),
        "from the block's end"
    );
    let at = block_end + 1_000;
    advance_manual_clock_to(&clock, at);
    let evaluation = evaluate(&host, at, 101);
    assert!(
        dispatched(&evaluation, OTHER),
        "another due task runs: {evaluation:#?}"
    );
    assert!(!dispatched(&evaluation, TASK), "{evaluation:#?}");
    let waiting = reason_of(&evaluation, TASK, HostCode::InstanceEntryTaskWaiting)
        .unwrap_or_else(|| panic!("the task waits: {evaluation:#?}"));
    assert_eq!(
        waiting.value("instance_id"),
        Some(&json!(POLICY_INSTANCE_ALIAS))
    );
    assert_eq!(waiting.value("task_id"), Some(&json!(TASK)));
    assert_eq!(
        waiting.value("decision_id"),
        Some(&json!(first.decision_id))
    );
    assert_eq!(waiting.value("count"), Some(&json!(1)));
    assert_eq!(waiting.value("next_eligible_unix_ms"), Some(&json!(until)));
    let other = admit_at(&host, &clock, at, 151);
    assert_eq!(
        other.task_id, OTHER,
        "the healthy task runs before the pair's next attempt"
    );
    let succeeded = succeed(&host, &clock, &other);
    assert_eq!(
        pair(&host, TASK),
        Some((0, 0, 0, false)),
        "a scheduled run let in ends the wait at once (ruling 3 (ii))"
    );
    let at = succeeded.observed_at_unix_ms + LEASE_LAPSED_MS;
    assert!(at < until, "long before the old wait's end");
    advance_manual_clock_to(&clock, at);
    let evaluation = evaluate(&host, at, 102);
    assert!(dispatched(&evaluation, TASK), "{evaluation:#?}");
    assert_eq!(
        reason_of(&evaluation, TASK, HostCode::InstanceEntryTaskWaiting),
        None
    );
    let second = admit_at(&host, &clock, at, 152);
    assert_eq!(second.task_id, TASK);
    let settled = settle_blocking_after(&host, &clock, &second, ENTRY_RUN_MS);
    assert_settled_at_entry(&failure_of(&settled));
    let block_end = settled.observed_at_unix_ms + BLOCK_MS;
    recover_at(&host, &clock, block_end);
    let until = block_end + FIRST_INTERVAL_MS;
    assert_eq!(
        pair(&host, TASK),
        Some((1, 1, until, false)),
        "its first in a row again, one against it"
    );
    let intent = admit_at(&host, &clock, until, 103);
    assert_eq!(intent.task_id, TASK);
    clock.advance(ENTRY_RUN_MS);
    host.settle_next_policy_run_past_its_entry_for_test()
        .expect("arm the settlement");
    let settled = host
        .record_policy_dispatch_outcome(&intent.decision_id, &in_a_step())
        .expect("the settlement");
    let failure = failure_of(&settled);
    assert_eq!(failure.condition, None);
    assert_eq!(
        failure.retry_at_unix_ms,
        Some(settled.observed_at_unix_ms + BACKOFF_MS),
        "the rule's backoff"
    );
    assert_eq!(pair(&host, TASK), None, "the run started its main package");
    let retry_at = settled.observed_at_unix_ms + BACKOFF_MS;
    advance_manual_clock_to(&clock, retry_at);
    let evaluation = evaluate(&host, retry_at, 200);
    assert!(
        dispatched(&evaluation, TASK),
        "no wait of its entry: {evaluation:#?}"
    );
    assert_eq!(
        reason_of(&evaluation, TASK, HostCode::InstanceEntryTaskWaiting),
        None
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// M3 (a) (ruling 3; the settlement hook, two tasks, `escalation_threshold` 2): `TASK` fails at its
/// entry three times, each block lasting `BLOCK_MS`, `OTHER` dispatched and succeeding after each
/// block's end while `TASK` waits (from that end) before the second and the third; fix round 5
/// (ruling 3 (ii)): each such success ends `TASK`'s wait and its count in a row and keeps what
/// counts against it, and `TASK` is dispatched once `OTHER`'s lease has lapsed, each failure its
/// first in a row. The second counts once against it, the third twice: it reaches the threshold,
/// so `TASK` is set aside until
/// its activity window's end and one `instance_entry_task_set_aside_reported` names the task, the
/// count, the threshold and the window's end. An hour later `TASK` waits
/// `instance_entry_task_set_aside` and `OTHER` is dispatched; after the window's end `TASK` is
/// dispatched again; no person is told again.
#[test]
fn entry_m3_a_at_the_threshold_the_pair_is_set_aside_until_its_windows_end_and_a_person_is_told_once()
 {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&two_tasks(2))
        .expect("activate the catalog");
    let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    assert_eq!(first.task_id, TASK);
    let mut settled = settle_blocking_after(&host, &clock, &first, ENTRY_RUN_MS);
    let window_end = failure_of(&settled)
        .condition
        .expect("a condition")
        .expires_at_unix_ms;
    let mut last = first;
    for (against, seed) in [(1_u32, 101), (2, 103)] {
        let block_end = settled.observed_at_unix_ms + BLOCK_MS;
        recover_at(&host, &clock, block_end);
        let other = admit_at(&host, &clock, block_end + 1_000, seed);
        assert_eq!(other.task_id, OTHER);
        let succeeded = succeed(&host, &clock, &other);
        // Fix round 5 (ruling 3 (ii)): the run let in ends the pair's wait and its count in a
        // row, and leaves what counts against it.
        assert_eq!(
            pair(&host, TASK),
            Some((0, against - 1, 0, false)),
            "the wait ended, the count against it kept"
        );
        last = admit_at(
            &host,
            &clock,
            succeeded.observed_at_unix_ms + LEASE_LAPSED_MS,
            seed + 1,
        );
        assert_eq!(last.task_id, TASK);
        settled = settle_blocking_after(&host, &clock, &last, ENTRY_RUN_MS);
        assert_settled_at_entry(&failure_of(&settled));
        let (in_a_row, counted, _, set_aside) = pair(&host, TASK).expect("the pair");
        assert_eq!((in_a_row, counted, set_aside), (1, against, against == 2));
    }
    let reports = set_aside_reports(&host);
    let [report] = reports.as_slice() else {
        panic!("one person told: {reports:#?}");
    };
    assert_eq!(report.value("task_id"), Some(&json!(TASK)));
    assert_eq!(report.value("decision_id"), Some(&json!(last.decision_id)));
    assert_eq!(report.value("count"), Some(&json!(2)));
    assert_eq!(report.value("limit_count"), Some(&json!(2)));
    assert_eq!(report.value("window_end_unix_ms"), Some(&json!(window_end)));

    recover(&host);
    let later = settled.observed_at_unix_ms + 3_600_000;
    assert!(later < window_end);
    advance_manual_clock_to(&clock, later);
    let evaluation = evaluate(&host, later, 200);
    assert!(!dispatched(&evaluation, TASK), "{evaluation:#?}");
    assert!(dispatched(&evaluation, OTHER), "{evaluation:#?}");
    let aside = reason_of(&evaluation, TASK, HostCode::InstanceEntryTaskSetAside)
        .unwrap_or_else(|| panic!("the task is set aside: {evaluation:#?}"));
    assert_eq!(aside.value("window_end_unix_ms"), Some(&json!(window_end)));
    assert_eq!(aside.value("count"), Some(&json!(2)));
    assert_eq!(aside.value("limit_count"), Some(&json!(2)));

    let next_window = window_end + 1_000;
    advance_manual_clock_to(&clock, next_window);
    let evaluation = evaluate(&host, next_window, 201);
    assert!(
        dispatched(&evaluation, TASK),
        "dispatched again after the window: {evaluation:#?}"
    );
    assert_eq!(set_aside_reports(&host).len(), 1, "told once");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// M3 (b) (ruling 3; the settlement hook, one task, `escalation_threshold` 1): `TASK` fails at its
/// entry three times in a row, each once its wait from its block's end has passed, nothing let in
/// on the instance between them: none counts against it, it is never set aside and no person is
/// told.
#[test]
fn entry_m3_b_a_failure_with_nothing_let_in_since_the_previous_one_does_not_count() {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&sources(1))
        .expect("activate the catalog");
    let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    let mut settled = settle_blocking_after(&host, &clock, &first, ENTRY_RUN_MS);
    for (in_a_row, seed) in [(2_u32, 101), (3, 102)] {
        let block_end = settled.observed_at_unix_ms + BLOCK_MS;
        recover_at(&host, &clock, block_end);
        let (_, _, until, _) = pair(&host, TASK).expect("the pair waits");
        assert_eq!(
            until,
            block_end + (FIRST_INTERVAL_MS << (in_a_row - 2)),
            "from the block's end"
        );
        let next = admit_at(&host, &clock, until, seed);
        settled = settle_blocking_after(&host, &clock, &next, ENTRY_RUN_MS);
        let (counted_in_a_row, against, _, set_aside) = pair(&host, TASK).expect("the pair");
        assert_eq!((counted_in_a_row, against, set_aside), (in_a_row, 0, false));
    }
    assert!(set_aside_reports(&host).is_empty(), "no one told");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// M3 (c) (ruling 3 and the coordinator's addition to ruling 2; the settlement hook, three tasks,
/// `escalation_threshold` 1): `TASK` and `BROKEN` fail at their entry each time; `OTHER` succeeds;
/// each block lasts `BLOCK_MS`. `TASK` fails; after its block's end, while it waits, `BROKEN` is
/// dispatched and fails. `TASK`'s wait passed during `BROKEN`'s block, but that block's end starts
/// both pairs' waits again (fix round 8, ruling 1: `TASK` the first turn, one first interval,
/// `BROKEN`, which set the block, the second, two; fix round 7 gave it its own minute): `OTHER`
/// runs and is let in. `TASK`'s next failure, then `BROKEN`'s, each came after a run let in: each
/// pair is set aside for the window in turn, a person told once of each, and `OTHER` is dispatched
/// and runs again.
#[test]
fn entry_m3_c_two_broken_pairs_and_a_healthy_task_the_healthy_task_runs_and_both_are_set_aside_in_turn()
 {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&three_tasks(1))
        .expect("activate the catalog");
    let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    assert_eq!(first.task_id, TASK);
    let task_settled = settle_blocking_after(&host, &clock, &first, ENTRY_RUN_MS);
    let first_end = task_settled.observed_at_unix_ms + BLOCK_MS;
    recover_at(&host, &clock, first_end);
    let broken = admit_at(&host, &clock, first_end + 1_000, 101);
    assert_eq!(
        broken.task_id, BROKEN,
        "the task waits, the broken one goes"
    );
    let broken_settled = settle_blocking_after(&host, &clock, &broken, ENTRY_RUN_MS);
    let mut block_end = broken_settled.observed_at_unix_ms + BLOCK_MS;
    assert!(
        block_end > first_end + FIRST_INTERVAL_MS,
        "the task's wait passes during the broken one's block"
    );
    recover_at(&host, &clock, block_end);
    for (task_id, place) in [(TASK, 1_u64), (BROKEN, 2)] {
        assert_eq!(
            pair(&host, task_id).map(|(_, _, until, _)| until),
            Some(block_end + place * FIRST_INTERVAL_MS),
            "{task_id} waits from the latest block's end, in its turn"
        );
    }
    let other = admit_at(&host, &clock, block_end + 1_000, 102);
    assert_eq!(other.task_id, OTHER, "both wait, the healthy task runs");
    let succeeded = succeed(&host, &clock, &other);
    // Fix round 5 (ruling 3 (ii)): the run let in ends both pairs' waits at once; `TASK`, first in
    // the order, goes once `OTHER`'s lease has lapsed, then `BROKEN` after `TASK`'s block's end
    // (its count in a row none, so that end sets it no wait).
    for (task_id, seed) in [(TASK, 103), (BROKEN, 104)] {
        assert_eq!(
            pair(&host, task_id).map(|(in_a_row, _, until, _)| (in_a_row, until)),
            Some((0, 0)),
            "{task_id}: no wait"
        );
        let at = if task_id == TASK {
            succeeded.observed_at_unix_ms + LEASE_LAPSED_MS
        } else {
            block_end + 1_000
        };
        let next = admit_at(&host, &clock, at, seed);
        assert_eq!(next.task_id, task_id);
        let settled = settle_blocking_after(&host, &clock, &next, ENTRY_RUN_MS);
        let (_, against, _, set_aside) = pair(&host, task_id).expect("the pair");
        assert_eq!((against, set_aside), (1, true), "{task_id}");
        block_end = settled.observed_at_unix_ms + BLOCK_MS;
        recover_at(&host, &clock, block_end);
    }
    let reports = set_aside_reports(&host);
    let told = reports
        .iter()
        .filter_map(|report| report.value("task_id").cloned())
        .collect::<Vec<_>>();
    assert_eq!(told, vec![json!(TASK), json!(BROKEN)], "one each, in turn");
    let other = admit_at(&host, &clock, block_end + 1_000, 105);
    assert_eq!(other.task_id, OTHER, "the healthy task runs");
    succeed(&host, &clock, &other);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// Fix round 4 (M7): [`two_tasks`] as the catalog version 2 in which `TASK` runs another package
/// (the fixture manifest's third binding, `procedure.detect`).
fn changed_package(escalation_threshold: u16) -> CatalogSources {
    let mut sources = two_tasks_at(2, escalation_threshold);
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("the task fixture");
    tasks["tasks"][0]["procedure_ref"] = json!("procedure.detect");
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("the task bytes");
    sources
}

/// M7 (the coordinator's addition to rulings 2 and 3; the settlement hook, two tasks,
/// `escalation_threshold` 1): `TASK` fails at its entry, `OTHER` gets in after its block's end, and
/// `TASK`'s second failure at the entry sets it aside until its window's end: after that block's
/// end it waits `instance_entry_task_set_aside`. A catalogue in which `TASK` runs another package
/// is activated: SETASIDE-KEEP, the pair is released then (its count in a row, its wait and its
/// being set aside end; the failure against it stays, where the pair was cleared before), and a
/// second later, long before the window's end, `TASK` is dispatched with no reason of its pair.
#[test]
fn entry_m7_a_catalogue_with_a_changed_package_frees_a_set_aside_pair_at_once() {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&two_tasks(1))
        .expect("activate the catalog");
    let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    assert_eq!(first.task_id, TASK);
    let settled = settle_blocking_after(&host, &clock, &first, ENTRY_RUN_MS);
    let window_end = failure_of(&settled)
        .condition
        .expect("a condition")
        .expires_at_unix_ms;
    let block_end = settled.observed_at_unix_ms + BLOCK_MS;
    recover_at(&host, &clock, block_end);
    let other = admit_at(&host, &clock, block_end + 1_000, 101);
    assert_eq!(other.task_id, OTHER);
    let succeeded = succeed(&host, &clock, &other);
    // Fix round 5 (ruling 3 (ii)): `OTHER`'s success ended `TASK`'s wait; it goes once `OTHER`'s
    // lease has lapsed.
    let second = admit_at(
        &host,
        &clock,
        succeeded.observed_at_unix_ms + LEASE_LAPSED_MS,
        102,
    );
    assert_eq!(second.task_id, TASK);
    let settled = settle_blocking_after(&host, &clock, &second, ENTRY_RUN_MS);
    assert_eq!(
        pair(&host, TASK).map(|(_, against, _, set_aside)| (against, set_aside)),
        Some((1, true)),
        "set aside"
    );
    let block_end = settled.observed_at_unix_ms + BLOCK_MS;
    recover_at(&host, &clock, block_end);
    let at = block_end + 1_000;
    advance_manual_clock_to(&clock, at);
    let evaluation = evaluate(&host, at, 200);
    assert!(!dispatched(&evaluation, TASK), "{evaluation:#?}");
    assert!(
        reason_of(&evaluation, TASK, HostCode::InstanceEntryTaskSetAside).is_some(),
        "the task is set aside: {evaluation:#?}"
    );

    host.activate_policy_catalog(&changed_package(1))
        .expect("activate the catalogue with the changed package");
    assert_eq!(
        pair(&host, TASK),
        Some((0, 1, 0, false)),
        "the pair is released, the failure against it kept"
    );
    let at = at + 1_000;
    assert!(at < window_end);
    advance_manual_clock_to(&clock, at);
    let evaluation = evaluate(&host, at, 201);
    assert!(
        dispatched(&evaluation, TASK),
        "dispatched before the window's end: {evaluation:#?}"
    );
    assert_eq!(
        reason_of(&evaluation, TASK, HostCode::InstanceEntryTaskSetAside),
        None
    );
    assert_eq!(
        reason_of(&evaluation, TASK, HostCode::InstanceEntryTaskWaiting),
        None
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// ---- Fix round 5 at the policy level.

/// N1: [`sources`] with the task marked `sensitive`.
fn sensitive_sources(escalation_threshold: u16) -> CatalogSources {
    let mut sources = sources(escalation_threshold);
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("the task fixture");
    tasks["tasks"][0]["sensitive"] = json!(true);
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("the task bytes");
    sources
}

/// N1 (fix round 5, ruling 1; the settlement hook, a sensitive task, `escalation_threshold` 1): its
/// run fails at its entry. Its main package started nothing, so nothing sensitive was begun: the
/// record is a condition of the instance as any task's (refunded, count 1, `continue`, counters 0,
/// no retry, no pause cause, `F` `i…`), and says so (`sensitive` false, the sensitive rule not
/// applied); the pair's value record holds no count for the day and no streak, and the instance is
/// blocked by the run. The rule is not paused.
#[test]
fn entry_n1_a_sensitive_tasks_failure_at_the_entry_settles_as_a_condition_and_never_pauses_its_rule()
 {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&sensitive_sources(1))
        .expect("activate the catalog");
    let (intent, admission) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    assert_eq!(admission.budget.task_daily_used, Some(1));
    let settled = settle_blocking_after(&host, &clock, &intent, ENTRY_RUN_MS);
    let failure = failure_of(&settled);
    assert_settled_at_entry(&failure);
    assert!(!failure.sensitive, "settled as any task's: {failure:?}");
    let record = latest_value_record(&host);
    assert!(
        record.daily_counts.iter().all(|count| count.count == 0),
        "the run's count is given back: {record:?}"
    );
    assert!(record.failure_streak.is_none(), "no streak: {record:?}");
    assert_eq!(blocked_by(&host).decision_id, intent.decision_id);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// N3 (a) (fix round 5, ruling 3, case (a); the settlement hook, three tasks, `escalation_threshold`
/// 2, `scheduling.unavailable_probe`'s first and longest interval one minute, so a pair is at the
/// maximum from its first failure): an outage. `TASK`, first in the order, fails at its entry, then
/// `BROKEN` and `OTHER` (both healthy here) fail too while it waits, each block `BLOCK_MS` long.
/// Fix round 7 (ruling 1): at the last block's end the others take turns by their latest failure:
/// `TASK` (the oldest) one first interval, `BROKEN` two; fix round 8 (ruling 1): `OTHER`, whose
/// failure set the block, the third (fix round 7: its own minute). The outage ends: `TASK`, whose
/// entry stays broken, is dispatched first (the only one due) and fails again, its second in a
/// row, its own wait past the maximum two minutes (ruling 3 (i)); at that block's end `BROKEN`
/// (its latest failure now the oldest) waits one first interval, `OTHER` two and `TASK`, which set
/// the block, three (fix round 7: its own two), so in the round a minute after it `TASK` waits
/// (`count` 2) and the healthy `BROKEN` is dispatched and succeeds. That run
/// let in ends every pair's wait at once (ruling 3 (ii)): no reason holds `TASK` or `OTHER`, `TASK`
/// (first in the order) is dispatched once `BROKEN`'s lease has lapsed and its failure counts
/// against it; after that block's end the healthy `BROKEN` runs again, which keeps that count
/// (ruling 3 (ii) touches no count against a pair), and `TASK`'s next failure is the second against
/// it: set aside for its window, one person told.
#[test]
fn entry_n3_a_after_an_outage_the_pairs_at_the_maximum_come_due_apart_and_a_run_let_in_ends_every_wait()
 {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(
        &root,
        instance_id(),
        POLICY_NOW_UNIX_MS,
        paced_between(FIRST_INTERVAL_MS, FIRST_INTERVAL_MS, json!({})).manifest,
    );
    host.activate_policy_catalog(&three_tasks(2))
        .expect("activate the catalog");
    let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    assert_eq!(first.task_id, TASK);
    let settled = settle_blocking_after(&host, &clock, &first, ENTRY_RUN_MS);
    let mut block_end = settled.observed_at_unix_ms + BLOCK_MS;
    recover_at(&host, &clock, block_end);
    for (task_id, seed) in [(BROKEN, 101), (OTHER, 102)] {
        let intent = admit_at(&host, &clock, block_end + 1_000, seed);
        assert_eq!(intent.task_id, task_id, "the outage");
        let settled = settle_blocking_after(&host, &clock, &intent, ENTRY_RUN_MS);
        block_end = settled.observed_at_unix_ms + BLOCK_MS;
        recover_at(&host, &clock, block_end);
    }
    // Fix round 7 (ruling 1): `TASK` failed longest ago (one first interval), `BROKEN` after it
    // (two); fix round 8 (ruling 1): `OTHER` set the block, the place after them (three).
    for (task_id, minutes) in [(TASK, 1_u64), (BROKEN, 2), (OTHER, 3)] {
        assert_eq!(
            pair(&host, task_id),
            Some((1, 0, block_end + minutes * FIRST_INTERVAL_MS, false)),
            "{task_id}: at the maximum, in its turn"
        );
    }

    let again = admit_at(&host, &clock, block_end + FIRST_INTERVAL_MS, 103);
    assert_eq!(again.task_id, TASK, "the first turn, the only one due");
    let settled = settle_blocking_after(&host, &clock, &again, ENTRY_RUN_MS);
    block_end = settled.observed_at_unix_ms + BLOCK_MS;
    recover_at(&host, &clock, block_end);
    assert_eq!(
        pair(&host, TASK),
        Some((2, 0, block_end + 3 * FIRST_INTERVAL_MS, false)),
        "it set the block: the third turn, later than its own two minutes past the maximum"
    );
    assert_eq!(
        pair(&host, BROKEN),
        Some((1, 0, block_end + FIRST_INTERVAL_MS, false)),
        "its latest failure the oldest: the first turn"
    );
    assert_eq!(
        pair(&host, OTHER),
        Some((1, 0, block_end + 2 * FIRST_INTERVAL_MS, false)),
        "the second turn"
    );
    let at = block_end + FIRST_INTERVAL_MS;
    advance_manual_clock_to(&clock, at);
    let round = evaluate(&host, at, 104);
    assert!(dispatched(&round, BROKEN), "{round:#?}");
    let waiting = reason_of(&round, TASK, HostCode::InstanceEntryTaskWaiting)
        .unwrap_or_else(|| panic!("the broken task waits: {round:#?}"));
    assert_eq!(waiting.value("count"), Some(&json!(2)));
    assert_eq!(
        waiting.value("next_eligible_unix_ms"),
        Some(&json!(block_end + 3 * FIRST_INTERVAL_MS))
    );
    let healthy = admit_at(&host, &clock, at, 105);
    assert_eq!(
        healthy.task_id, BROKEN,
        "the healthy task, in the round after"
    );
    let let_in = succeed(&host, &clock, &healthy);
    for task_id in [TASK, OTHER] {
        assert_eq!(
            pair(&host, task_id),
            Some((0, 0, 0, false)),
            "{task_id}: its wait ended at once"
        );
    }
    assert_eq!(pair(&host, BROKEN), None, "its own run got in");

    let at = let_in.observed_at_unix_ms + LEASE_LAPSED_MS;
    advance_manual_clock_to(&clock, at);
    let round = evaluate(&host, at, 106);
    for task_id in [TASK, OTHER] {
        assert_eq!(
            reason_of(&round, task_id, HostCode::InstanceEntryTaskWaiting),
            None,
            "{task_id}: {round:#?}"
        );
    }
    let broken = admit_at(&host, &clock, at, 107);
    assert_eq!(broken.task_id, TASK, "first in the order, no longer held");
    let settled = settle_blocking_after(&host, &clock, &broken, ENTRY_RUN_MS);
    assert_eq!(
        pair(&host, TASK),
        Some((1, 1, settled.observed_at_unix_ms + FIRST_INTERVAL_MS, false)),
        "it came although a run was let in: one against it"
    );
    block_end = settled.observed_at_unix_ms + BLOCK_MS;
    recover_at(&host, &clock, block_end);
    let healthy = admit_at(&host, &clock, block_end + 1_000, 108);
    assert_eq!(healthy.task_id, BROKEN);
    let let_in = succeed(&host, &clock, &healthy);
    assert_eq!(
        pair(&host, TASK),
        Some((0, 1, 0, false)),
        "the wait ended, the count against it kept"
    );
    let last = admit_at(
        &host,
        &clock,
        let_in.observed_at_unix_ms + LEASE_LAPSED_MS,
        109,
    );
    assert_eq!(last.task_id, TASK);
    settle_blocking_after(&host, &clock, &last, ENTRY_RUN_MS);
    assert_eq!(
        pair(&host, TASK).map(|(_, against, _, set_aside)| (against, set_aside)),
        Some((2, true)),
        "set aside at the threshold"
    );
    let reports = set_aside_reports(&host);
    let [report] = reports.as_slice() else {
        panic!("one person told: {reports:#?}");
    };
    assert_eq!(report.value("task_id"), Some(&json!(TASK)));
    assert_eq!(report.value("count"), Some(&json!(2)));
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// N3 (b) (fix round 5, ruling 3 (i); the settlement hook, one task, `escalation_threshold` 3,
/// `scheduling.unavailable_probe`'s first interval one minute, its longest two, factor 2): four
/// failures at the entry in a row with nothing let in, each block `BLOCK_MS`, each next run at its
/// wait's end: after the first the pair waits one minute from its block's end, after the second
/// two (the maximum), after the third three and after the fourth four (past the maximum, one first
/// interval more for each further failure in a row).
#[test]
fn entry_n3_b_past_the_maximum_each_further_failure_in_a_row_waits_one_first_interval_more() {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(
        &root,
        instance_id(),
        POLICY_NOW_UNIX_MS,
        paced_between(FIRST_INTERVAL_MS, 2 * FIRST_INTERVAL_MS, json!({})).manifest,
    );
    host.activate_policy_catalog(&sources(3))
        .expect("activate the catalog");
    let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    let mut settled = settle_blocking_after(&host, &clock, &first, ENTRY_RUN_MS);
    for (in_a_row, minutes, seed) in [(1_u32, 1_u64, 101), (2, 2, 102), (3, 3, 103), (4, 4, 104)] {
        let block_end = settled.observed_at_unix_ms + BLOCK_MS;
        recover_at(&host, &clock, block_end);
        let until = block_end + minutes * FIRST_INTERVAL_MS;
        assert_eq!(
            pair(&host, TASK),
            Some((in_a_row, 0, until, false)),
            "{in_a_row}"
        );
        if in_a_row < 4 {
            let next = admit_at(&host, &clock, until, seed);
            settled = settle_blocking_after(&host, &clock, &next, ENTRY_RUN_MS);
        }
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// N4 (fix round 5, ruling 4; policy level, gate_upd1's store update task, the ordinary task's
/// `escalation_threshold` 1): the ordinary task fails at its entry and waits its first interval.
/// The game asks for an update; the store update task passes the block, its main package starts
/// after its entry check and it fails (severe, so it is not rerun): that is no run let in for the
/// pairs, so the ordinary task's pair is as it was, its wait not ended. A recovery ends the block;
/// the ordinary task's next failure at the entry is its second in a row and none against it: not
/// set aside, no person told.
#[test]
fn entry_n4_a_store_update_task_whose_main_package_started_and_failed_is_no_run_let_in() {
    let root = TempDir::new().expect("tempdir");
    let ordinary = neutral_contained_task_package(true);
    let store = super::gate_store_fg2::store_package();
    let mut procedures = Vec::new();
    for (index, (procedure, package)) in [
        ("procedure.observe", ordinary.as_slice()),
        (STORE_PROCEDURE, store.as_slice()),
    ]
    .into_iter()
    .enumerate()
    {
        let path = root.path().join(format!("bound-{index}.zip"));
        fs::write(&path, package).expect("write the package");
        procedures.push(
            ProcedureBinding::new(
                procedure,
                "operation.observe",
                vec!["after_observation".to_owned()],
            )
            .expect("procedure binding")
            .with_package_path(path.to_string_lossy()),
        );
    }
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(ProcedureManifest::new(procedures).expect("manifest")),
        Arc::new(
            FakeProvider::one(
                POLICY_INSTANCE_ALIAS,
                instance_id(),
                Arc::new(FakeState::default()),
            )
            .fixture_simulation(),
        ),
    )
    .expect("runtime host");
    host.activate_policy_catalog(&store_sources_threshold_one())
        .expect("activate the catalog");
    let evaluate_at = |at: u64, seed: u64| {
        advance_manual_clock_to(&clock, at);
        host.evaluate_policy_cycle_with_test_inputs(
            &update_facts(),
            &policy_resources(),
            EvaluationTime {
                unix_ms: at,
                monotonic_ms: clock.monotonic_ms(),
            },
            seed,
            PolicyTrigger::Recovery,
        )
        .expect("evaluate the policy")
        .evaluation
        .expect("a full evaluation")
    };
    let grant = |evaluation: &actingcommand_policy::PolicyEvaluation, task_id: &str| {
        let intent = evaluation
            .dispatch_intents
            .iter()
            .find(|intent| intent.task_id == task_id)
            .cloned()
            .unwrap_or_else(|| panic!("{task_id} is dispatched: {evaluation:#?}"));
        let chain = evaluation
            .reason_chains
            .iter()
            .find(|chain| chain.id == intent.reason_chain_id)
            .cloned()
            .expect("its reason chain");
        let PolicyDispatchAdmission::Granted { context } = host
            .admit_policy_dispatch(&intent, &chain, &policy_context(&host, &intent))
            .expect("the admission")
        else {
            panic!("{task_id} is granted");
        };
        (intent, context)
    };

    let first = evaluate_at(POLICY_NOW_UNIX_MS + 1_000, 1);
    let ordinary_intent = first
        .dispatch_intents
        .iter()
        .find(|intent| intent.task_id == TASK)
        .cloned()
        .unwrap_or_else(|| panic!("the ordinary task: {first:#?}"));
    record_policy_approval(&host, &ordinary_intent);
    let (intent, context) = grant(&first, TASK);
    let settled = settle_at_entry_after(&host, &clock, &intent, ENTRY_RUN_MS);
    assert_settled_at_entry(&failure_of(&settled));
    host.release_policy_dispatch_lease_for_test(&context)
        .expect("end the dispatch's lease");
    let waiting = (1, 0, settled.observed_at_unix_ms + FIRST_INTERVAL_MS, false);
    assert_eq!(pair(&host, TASK), Some(waiting));

    advance_manual_clock_to(&clock, POLICY_NOW_UNIX_MS + MINUTE_MS);
    host.record_application_update_for_test(POLICY_INSTANCE_ALIAS, true)
        .expect("the game asks for an update");
    let store_at = POLICY_NOW_UNIX_MS + ACTIVITY_INTERVAL_PAST_MS;
    let update = evaluate_at(store_at, 2);
    let (store_intent, store_context) = grant(&update, STORE_TASK);
    clock.advance(ENTRY_RUN_MS);
    host.settle_next_policy_run_past_its_entry_for_test()
        .expect("arm the settlement");
    let store_failure = failure_of(
        &host
            .record_policy_dispatch_outcome(
                &store_intent.decision_id,
                &PolicyExecutionInput::Failed {
                    outcome: Outcome::new(
                        actingcommand_execution_kernel::ExecutionKernelCode::PageConfirmationFailed
                            .code(),
                    ),
                    failure_identity: None,
                    class: PolicyFailureClass::Severe,
                },
            )
            .expect("the store update task's settlement"),
    );
    assert_eq!(store_failure.condition, None);
    host.release_policy_dispatch_lease_for_test(&store_context)
        .expect("end the dispatch's lease");
    assert_eq!(
        pair(&host, TASK),
        Some(waiting),
        "no run let in for the pairs: no wait ended"
    );
    host.record_application_update_for_test(POLICY_INSTANCE_ALIAS, false)
        .expect("the game is up to date");
    recover(&host);

    let again = evaluate_at(store_at + ACTIVITY_INTERVAL_PAST_MS, 3);
    let (intent, context) = grant(&again, TASK);
    let settled = settle_at_entry_after(&host, &clock, &intent, ENTRY_RUN_MS);
    assert_settled_at_entry(&failure_of(&settled));
    host.release_policy_dispatch_lease_for_test(&context)
        .expect("end the dispatch's lease");
    let (in_a_row, against, _, set_aside) = pair(&host, TASK).expect("the pair");
    assert_eq!(
        (in_a_row, against, set_aside),
        (2, 0, false),
        "nothing counts against it"
    );
    assert!(set_aside_reports(&host).is_empty(), "no one told");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// ---- Fix round 6 at the policy level and in the workbench.

/// P3 (fix round 6, ruling 3, the sixth review's case; the settlement hook, three tasks,
/// `scheduling.unavailable_probe`'s first interval one minute, its longest thirty and the shipped
/// factor 2): an outage left `BROKEN` and `OTHER` (both healthy here) with six and ten failures at
/// the entry in a row, waiting their thirty and thirty-four minutes from its last block's end, and
/// `TASK`, first in the order and whose entry is broken, with none (the test seeds the two pairs;
/// fix round 7: their latest failures at the same time, a minute before the outage's end, so
/// the turn order takes them by the task's id, `BROKEN` first). `TASK` fails at once; its block,
/// whose climb the stretch's pace holds, ends thirty-one minutes after the outage: `BROKEN`, whose
/// own wait has passed, takes the first turn (one first interval), not thirty minutes; `OTHER` the
/// second (two), less than its own wait, which still runs and stands; fix round 8 (ruling 1):
/// `TASK`, whose failure set the block, the third (three first intervals; fix round 7 had its own
/// minute, so it came due with `BROKEN` and, first in the evaluation's order, failed again). In
/// the round a minute after that end `BROKEN` alone is due and is dispatched; `TASK`, ranked ahead
/// of it, waits (`count` 1). Fix round 9: `OTHER` waits too (its pair), but the round does
/// not read that wait: ranked behind `BROKEN`, which takes the instance, it is passed over as one
/// behind the instance's winner (`instance_already_selected`) before its eligibility, where
/// position 4b reads a pair's wait, is asked. `BROKEN`'s success ends every wait. `TASK`'s next
/// failure counts against it: under a threshold of 1 it is set aside there; under 2 the healthy
/// `BROKEN` (its count in a row none) runs at that block's end and `TASK`'s next failure, the
/// second against it, sets it aside. One person told each time.
#[test]
fn entry_p3_after_an_outage_a_broken_pair_due_first_holds_the_healthy_ones_one_first_interval() {
    for threshold in [1_u16, 2] {
        let root = TempDir::new().expect("tempdir");
        let (host, clock) = start(
            &root,
            instance_id(),
            POLICY_NOW_UNIX_MS,
            paced_between(FIRST_INTERVAL_MS, 30 * MINUTE_MS, json!({})).manifest,
        );
        host.activate_policy_catalog(&three_tasks(threshold))
            .expect("activate the catalog");
        let outage_end = POLICY_NOW_UNIX_MS;
        for (task_id, in_a_row, minutes) in [(BROKEN, 6_u32, 30_u64), (OTHER, 10, 34)] {
            host.seed_entry_pair_for_test(
                POLICY_INSTANCE_ALIAS,
                task_id,
                (
                    in_a_row,
                    outage_end - MINUTE_MS,
                    outage_end + minutes * MINUTE_MS,
                    false,
                ),
            )
            .expect("seed the pair");
        }
        let (first, _) = admit(&host, outage_end, 100, true);
        assert_eq!(first.task_id, TASK, "the only task due");
        settle_blocking_after(&host, &clock, &first, ENTRY_RUN_MS);
        let block_end = outage_end + 31 * MINUTE_MS;
        recover_at(&host, &clock, block_end);
        assert_eq!(
            pair(&host, BROKEN),
            Some((6, 0, block_end + FIRST_INTERVAL_MS, false)),
            "the first turn (the same latest failure, the lower id), not its thirty minutes"
        );
        assert_eq!(
            pair(&host, OTHER),
            Some((10, 0, outage_end + 34 * MINUTE_MS, false)),
            "its own wait still runs past its turn: never shortened"
        );
        // Fix round 8 (ruling 1): the pair that set the block takes the place after the others.
        assert_eq!(
            pair(&host, TASK),
            Some((1, 0, block_end + 3 * FIRST_INTERVAL_MS, false)),
            "its failure set the block: the third turn, later than its own minute"
        );

        let at = block_end + FIRST_INTERVAL_MS;
        advance_manual_clock_to(&clock, at);
        let round = evaluate(&host, at, 102);
        assert!(dispatched(&round, BROKEN), "{round:#?}");
        let waiting = reason_of(&round, TASK, HostCode::InstanceEntryTaskWaiting)
            .unwrap_or_else(|| panic!("the setter waits: {round:#?}"));
        assert_eq!(waiting.value("count"), Some(&json!(1)));
        // Fix round 9 (CI on fix round 8's head): `OTHER`'s wait (its pair, above) is not read in
        // this round: ranked behind `BROKEN`, which takes the instance, it is settled as one behind
        // the instance's winner before its eligibility, where position 4b reads a pair's wait, is
        // asked.
        let behind = round
            .decisions
            .iter()
            .find(|decision| {
                decision.task_id == OTHER
                    && decision.instance_id.as_deref() == Some(POLICY_INSTANCE_ALIAS)
            })
            .and_then(|decision| decision.reasons.last())
            .unwrap_or_else(|| panic!("the decision of OTHER: {round:#?}"));
        assert!(
            behind
                .outcome
                .is(actingcommand_policy::PolicyCode::InstanceAlreadySelected),
            "behind the instance's winner: {round:#?}"
        );
        let healthy = admit_at(&host, &clock, at, 103);
        assert_eq!(healthy.task_id, BROKEN, "the first healthy pair");
        let let_in = succeed(&host, &clock, &healthy);
        for task_id in [TASK, OTHER] {
            assert_eq!(
                pair(&host, task_id),
                Some((0, 0, 0, false)),
                "{task_id}: a run let in ends every wait"
            );
        }

        let next = admit_at(
            &host,
            &clock,
            let_in.observed_at_unix_ms + LEASE_LAPSED_MS,
            104,
        );
        assert_eq!(next.task_id, TASK, "first in the order, no longer held");
        let settled = settle_blocking_after(&host, &clock, &next, ENTRY_RUN_MS);
        assert_eq!(
            pair(&host, TASK)
                .map(|(in_a_row, against, _, set_aside)| (in_a_row, against, set_aside)),
            Some((1, 1, threshold == 1)),
            "it came although a run was let in: one against it"
        );
        if threshold == 2 {
            let block_end = settled.observed_at_unix_ms + BLOCK_MS;
            recover_at(&host, &clock, block_end);
            let healthy = admit_at(&host, &clock, block_end + 1_000, 105);
            assert_eq!(healthy.task_id, BROKEN, "a healthy pair, with no wait");
            let let_in = succeed(&host, &clock, &healthy);
            let last = admit_at(
                &host,
                &clock,
                let_in.observed_at_unix_ms + LEASE_LAPSED_MS,
                106,
            );
            assert_eq!(last.task_id, TASK);
            settle_blocking_after(&host, &clock, &last, ENTRY_RUN_MS);
            assert_eq!(
                pair(&host, TASK).map(|(_, against, _, set_aside)| (against, set_aside)),
                Some((2, true)),
                "the second against it"
            );
        }
        let reports = set_aside_reports(&host);
        let [report] = reports.as_slice() else {
            panic!("one person told: {reports:#?}");
        };
        assert_eq!(report.value("task_id"), Some(&json!(TASK)));
        assert_eq!(report.value("count"), Some(&json!(threshold)));
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close the host");
    }
}

/// P3 (b) (fix round 6, ruling 3 as built, case (b) of its walk: two broken pairs ahead of a
/// healthy one; the settlement hook, three tasks, threshold 1, `scheduling.unavailable_probe`'s
/// first interval one minute and its longest two): an outage, each block `BLOCK_MS`: `TASK`,
/// `BROKEN` and `OTHER` fail at their entry in turn, each its first in a row. Fix round 7 (ruling
/// 1, the turn order; it tells this round's rule from fix round 6's): at `OTHER`'s block's end
/// `TASK` (its latest failure the oldest) waits one first interval and `BROKEN` two (fix round 6:
/// one, its interval not longer than the setter's); fix round 8 (ruling 1; it tells this round's
/// rule from fix round 7's) `OTHER`, the setter, three (fix round 7: its own minute). `TASK`, the
/// only one due a minute later, fails again (two minutes); at that block's end `BROKEN` waits one
/// first interval, `OTHER` two (fix round 6: one each) and `TASK`, the setter, three, so `BROKEN`
/// alone is due a minute later and fails again. At `BROKEN`'s second block's end `OTHER` (the
/// oldest failure now) waits one first interval, `TASK` two and `BROKEN`, the setter, three (fix
/// round 7: its own two): a minute later `OTHER` is dispatched while both broken pairs wait
/// (`count` 2), each having failed once more since `OTHER`'s failure. `OTHER` succeeds, which ends
/// every wait, and `TASK`'s next failure, one against it, sets it aside; one person told.
#[test]
fn entry_p3_b_two_broken_pairs_ahead_of_a_healthy_one_do_not_take_turns_ahead_of_it() {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(
        &root,
        instance_id(),
        POLICY_NOW_UNIX_MS,
        paced_between(FIRST_INTERVAL_MS, 2 * FIRST_INTERVAL_MS, json!({})).manifest,
    );
    host.activate_policy_catalog(&three_tasks(1))
        .expect("activate the catalog");
    let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    assert_eq!(first.task_id, TASK);
    let settled = settle_blocking_after(&host, &clock, &first, ENTRY_RUN_MS);
    let mut block_end = settled.observed_at_unix_ms + BLOCK_MS;
    recover_at(&host, &clock, block_end);
    for (task_id, seed) in [(BROKEN, 101), (OTHER, 102)] {
        let intent = admit_at(&host, &clock, block_end + 1_000, seed);
        assert_eq!(intent.task_id, task_id, "the outage");
        let settled = settle_blocking_after(&host, &clock, &intent, ENTRY_RUN_MS);
        block_end = settled.observed_at_unix_ms + BLOCK_MS;
        recover_at(&host, &clock, block_end);
    }
    // Fix round 7 (ruling 1): `TASK` failed longest ago, then `BROKEN`; fix round 8 (ruling 1):
    // `OTHER` set the block, the place after them.
    for (task_id, minutes) in [(TASK, 1_u64), (BROKEN, 2), (OTHER, 3)] {
        assert_eq!(
            pair(&host, task_id),
            Some((1, 0, block_end + minutes * FIRST_INTERVAL_MS, false)),
            "{task_id}"
        );
    }
    for (task_id, seed) in [(TASK, 103), (BROKEN, 104)] {
        let intent = admit_at(&host, &clock, block_end + FIRST_INTERVAL_MS, seed);
        assert_eq!(intent.task_id, task_id, "the first turn, the only one due");
        let settled = settle_blocking_after(&host, &clock, &intent, ENTRY_RUN_MS);
        block_end = settled.observed_at_unix_ms + BLOCK_MS;
        recover_at(&host, &clock, block_end);
        if task_id == TASK {
            // `BROKEN` failed longest ago (one), `OTHER` after it (two); `TASK` set the block
            // (three, later than its own two).
            for (in_turn, in_a_row, minutes) in
                [(BROKEN, 1_u32, 1_u64), (OTHER, 1, 2), (TASK, 2, 3)]
            {
                assert_eq!(
                    pair(&host, in_turn),
                    Some((in_a_row, 0, block_end + minutes * FIRST_INTERVAL_MS, false)),
                    "{in_turn}: its turn after the block `TASK` set"
                );
            }
        }
    }
    // `OTHER` failed longest ago (one), `TASK` after it (two); `BROKEN` set the block (three,
    // later than its own two).
    for (task_id, in_a_row, minutes) in [(OTHER, 1_u32, 1_u64), (TASK, 2, 2), (BROKEN, 2, 3)] {
        assert_eq!(
            pair(&host, task_id),
            Some((in_a_row, 0, block_end + minutes * FIRST_INTERVAL_MS, false)),
            "{task_id}: its turn after the block `BROKEN` set"
        );
    }
    let at = block_end + FIRST_INTERVAL_MS;
    advance_manual_clock_to(&clock, at);
    let round = evaluate(&host, at, 105);
    assert!(dispatched(&round, OTHER), "the healthy pair: {round:#?}");
    for task_id in [TASK, BROKEN] {
        let waiting = reason_of(&round, task_id, HostCode::InstanceEntryTaskWaiting)
            .unwrap_or_else(|| panic!("{task_id} waits: {round:#?}"));
        assert_eq!(waiting.value("count"), Some(&json!(2)));
    }
    let healthy = admit_at(&host, &clock, at, 106);
    assert_eq!(healthy.task_id, OTHER);
    let let_in = succeed(&host, &clock, &healthy);
    let next = admit_at(
        &host,
        &clock,
        let_in.observed_at_unix_ms + LEASE_LAPSED_MS,
        107,
    );
    assert_eq!(next.task_id, TASK);
    settle_blocking_after(&host, &clock, &next, ENTRY_RUN_MS);
    assert_eq!(
        pair(&host, TASK).map(|(_, against, _, set_aside)| (against, set_aside)),
        Some((1, true)),
        "set aside at its first failure against it"
    );
    let reports = set_aside_reports(&host);
    let [report] = reports.as_slice() else {
        panic!("one person told: {reports:#?}");
    };
    assert_eq!(report.value("task_id"), Some(&json!(TASK)));
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// P4: the rule of game A's root, its package's id.
pub(super) const PLACED: &str = "fixture.placed";
/// P4: the second game in use, which has no root (until a test breaks it), and its server.
const GAME_P4: &str = "fixture-game-p4";
const SERVER_P4: &str = "fixture-server-p4";

/// P4: the modification time `seconds` after a fixed instant (no clock is read) given to the file
/// at `path`.
fn touch(path: &Path, seconds: u64) {
    fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| {
            file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + seconds))
        })
        .expect("set the file's modification time");
}

/// P4 (fix round 6, ruling 4; composer mode, manual clock, one fake instance per game): game A's
/// root holds one rule, `PLACED`, and its package; a second game is in use with no root. After the
/// first check (it activates the first catalogue) a pair is set aside on game A's instance
/// (seeded; fix round 7: before the second check, which leaves it, nothing having changed).
/// `PLACED`'s control file is placed again as it was (its bytes the same, its modification time
/// moved, as `place` writes a package's directory anew): the rules do not change, so the check
/// after activates no catalogue (fix round 7: asserted on the ledger) and frees the pair
/// (SETASIDE-KEEP: released, the failure against it kept, where it was cleared before). The
/// pair is set aside again, and the next check, nothing changed since, leaves it. Then the same on
/// a host whose second game's root is broken from the check after the first (its
/// `schedule.json`'s metadata fails, the gate tests' seam): every check reads and composes again
/// and activates nothing, and still one check clears the pairs and the next does not. Fix round 7
/// (CI on fix round 6's head): the seeded pair is set aside to a real time (a day after the
/// clock's), which an outcome carries as an integer.
#[test]
fn entry_p4_a_changed_package_frees_the_pairs_at_one_check_even_with_another_game_root_broken() {
    for broken in [false, true] {
        let packs = TempDir::new().expect("standard-pack root");
        let game = packs.path().join(super::gate_rl1b::GAME_A);
        super::gate_rl1b::write_json(
            &game.join("bundle.json"),
            &super::gate_rl1b::bundle(
                super::gate_rl1b::GAME_A,
                super::gate_rl1b::SERVER_A,
                &[PLACED],
            ),
        );
        super::gate_rl1b::write_json(
            &game.join("schedule.json"),
            &super::gate_rl1b::schedule_a(&[(PLACED, PLACED, 100)]),
        );
        super::gate_442_rem1::write_package(&game.join(PLACED), PLACED, None, None);
        let control = game.join(PLACED).join("control.json");
        touch(&control, 0);
        let mut facts = policy_facts();
        facts.outcomes.clear();
        facts.instances = [
            (
                POLICY_INSTANCE_ALIAS,
                super::gate_rl1b::GAME_A,
                super::gate_rl1b::SERVER_A,
            ),
            (POLICY_INSTANCE_ALIAS_B, GAME_P4, SERVER_P4),
        ]
        .into_iter()
        .map(|(alias, game_id, server_id)| InstanceSnapshot {
            instance_id: alias.to_owned(),
            server_id: server_id.to_owned(),
            game_id: game_id.to_owned(),
            host_id: "fixture-host-a".to_owned(),
            available: true,
            capability_operation_ids: vec![
                actingcommand_policy::STANDARD_PACK_OPERATION_ID.to_owned(),
            ],
            preferred_task_ids: Vec::new(),
        })
        .collect();
        let state = TempDir::new().expect("state root");
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let host = RuntimeHost::start(
            config(&state)
                .with_policy_inputs(PolicyInputSnapshot::new(facts.clone(), policy_resources()))
                .with_runtime_clock(clock.clone())
                .with_standard_packs_root(Some(packs.path().to_owned()))
                .with_standard_pack_schedule(true),
            Arc::new(FakeProvider::from_entries([
                (
                    POLICY_INSTANCE_ALIAS.to_owned(),
                    instance_id(),
                    Arc::new(FakeState::default()),
                ),
                (
                    POLICY_INSTANCE_ALIAS_B.to_owned(),
                    instance_id(),
                    Arc::new(FakeState::default()),
                ),
            ])),
        )
        .expect("start the composer-mode host");
        // One policy cycle with the monotonic clock at `checks` check intervals (the shipped
        // `standard_packs.check_interval_ms`, a minute): its check runs first.
        let check = |checks: u64| {
            clock.set_unix_ms(POLICY_NOW_UNIX_MS);
            clock.set_monotonic_ms(checks * MINUTE_MS);
            host.capacity_sampler_for_test().expect("capacity owner")().expect("capacity sample");
            host.evaluate_policy_cycle_with_test_inputs(
                &facts,
                &super::gate_rl1b::resources(&[super::gate_rl1b::POOL_A]),
                EvaluationTime {
                    unix_ms: POLICY_NOW_UNIX_MS,
                    monotonic_ms: POLICY_NOW_UNIX_MS,
                },
                7,
                PolicyTrigger::Recovery,
            )
            .unwrap_or_else(|error| panic!("check {checks}: {error}"));
        };
        let set_aside = || {
            host.seed_entry_pair_for_test(
                POLICY_INSTANCE_ALIAS,
                PLACED,
                (1, POLICY_NOW_UNIX_MS, 0, true),
            )
            .expect("set the pair aside");
            assert_eq!(pair(&host, PLACED), Some((1, 1, 0, true)), "{broken}");
        };
        // Fix round 7 (ruling 4): the catalogue activations in the ledger.
        let activations = || {
            host.query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::CatalogActivated),
                ..EventQuery::default()
            })
            .expect("the ledger's activations")
            .len()
        };
        let failing = packs.path().join(GAME_P4).join("schedule.json");
        let seam = || {
            crate::host::DECLARATION_METADATA_FAILS_FOR_TEST
                .lock()
                .expect("the metadata seam")
        };

        // The first check activates the first catalogue (SETASIDE-KEEP: no catalogue before it,
        // so it would release every pair; none is seeded yet).
        check(0);
        if broken {
            seam().insert(failing.clone());
        }
        // Fix round 7 (ruling 4, the seventh review): set aside before the first check that
        // compares the marks, which leaves it.
        set_aside();
        check(1);
        assert_eq!(
            pair(&host, PLACED),
            Some((1, 1, 0, true)),
            "{broken}: nothing changed since the first check, nothing freed"
        );
        let activated = activations();
        touch(&control, 10);
        check(2);
        // SETASIDE-KEEP: released, the failure against it kept (the pair was cleared before).
        assert_eq!(
            pair(&host, PLACED),
            Some((0, 1, 0, false)),
            "{broken}: the changed package frees it"
        );
        assert_eq!(
            activations(),
            activated,
            "{broken}: the check activated no catalogue: the marks freed it"
        );
        set_aside();
        check(3);
        assert_eq!(
            pair(&host, PLACED),
            Some((1, 1, 0, true)),
            "{broken}: nothing changed since, nothing freed"
        );
        seam().remove(&failing);
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close the composer-mode host");
    }
}

// ---- Fix round 7 at the policy level.

/// Q1 (a): pairs of the policy instance no catalogue task names, seeded beside `TASK`'s (the
/// order at a block's end reads only the pairs): their ids sort against the order of their latest
/// failures (`Q_A` failed last of the three, `Q_C` first).
const Q_A: &str = "fixture.q-a";
const Q_B: &str = "fixture.q-b";
const Q_C: &str = "fixture.q-c";
const Q_D: &str = "fixture.q-d";
const Q_E: &str = "fixture.q-e";
/// Fix round 8 (Q1 (a)): a second pair that set the block, whose id sorts after `TASK`'s and whose
/// latest failure came before it.
const Q_F: &str = "fixture.q-f";

/// Q1 (a) (fix round 7, ruling 1, the turn order at a block's end, through the test seams; the
/// settlement hook, one task, the test host's configuration: first interval one minute, factor
/// 2, longest thirty minutes): six pairs of the policy instance are seeded as earlier failures at
/// the entry left them, their waits passed but one: `Q_C` three in a row, its latest failure
/// thirty minutes before `TASK`'s admission; `Q_B` six, twenty; `Q_A` one, ten; `Q_D` two, five,
/// its wait running an hour after the admission; `Q_E` set aside, forty (the oldest); `Q_F` six
/// (its own interval thirty minutes), fifteen. `TASK` fails at its entry and sets the block, and
/// the test seam counts `Q_F` among the block's setters too (as a failure of it settled while the
/// block stands would). At the block's end the pairs that did not set it take turns in the order
/// of their latest failures, not of their ids or counts: `Q_C` one first interval, `Q_B` two,
/// `Q_A` three; `Q_D`, the fourth, keeps its longer wait; `Q_E` takes no place (else every other
/// turn would be one later) and is left as it was. Fix round 8 (ruling 1): the two setters take
/// the places after them in the order of their latest failures, not of their ids: `Q_F` the
/// fifth, whose own thirty minutes are later and stand, `TASK` the sixth, six first intervals,
/// later than its own minute (the fifth, were the setters ordered by id).
#[test]
fn entry_q1_a_at_a_blocks_end_the_other_pairs_take_turns_least_recently_failed_first() {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&sources(1))
        .expect("activate the catalog");
    let running_until = POLICY_NOW_UNIX_MS + HOUR_MS;
    for (task_id, in_a_row, minutes_before, until, set_aside) in [
        (Q_A, 1_u32, 10_u64, POLICY_NOW_UNIX_MS, false),
        (Q_B, 6, 20, POLICY_NOW_UNIX_MS, false),
        (Q_C, 3, 30, POLICY_NOW_UNIX_MS, false),
        (Q_D, 2, 5, running_until, false),
        (Q_E, 1, 40, 0, true),
        (Q_F, 6, 15, POLICY_NOW_UNIX_MS, false),
    ] {
        host.seed_entry_pair_for_test(
            POLICY_INSTANCE_ALIAS,
            task_id,
            (
                in_a_row,
                POLICY_NOW_UNIX_MS - minutes_before * MINUTE_MS,
                until,
                set_aside,
            ),
        )
        .expect("seed the pair");
    }
    let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    assert_eq!(first.task_id, TASK);
    let settled = settle_at_entry_after(&host, &clock, &first, ENTRY_RUN_MS);
    assert_eq!(blocked_by(&host).decision_id, first.decision_id);
    assert!(
        host.seed_entry_setter_for_test(POLICY_INSTANCE_ALIAS, Q_F)
            .expect("seed the second setter"),
        "the instance is blocked"
    );
    let block_end = settled.observed_at_unix_ms + BLOCK_MS;
    assert!(block_end + 6 * FIRST_INTERVAL_MS < running_until);
    recover_at(&host, &clock, block_end);
    for (task_id, expected, why) in [
        (
            TASK,
            (1, 0, block_end + 6 * FIRST_INTERVAL_MS, false),
            "it set the block: the sixth turn, later than its own minute",
        ),
        (
            Q_F,
            (6, 0, block_end + 30 * MINUTE_MS, false),
            "it set the block too, its latest failure older than TASK's: the fifth turn, its own \
             thirty minutes later",
        ),
        (
            Q_C,
            (3, 0, block_end + FIRST_INTERVAL_MS, false),
            "the oldest failure: the first turn",
        ),
        (
            Q_B,
            (6, 0, block_end + 2 * FIRST_INTERVAL_MS, false),
            "the second turn",
        ),
        (
            Q_A,
            (1, 0, block_end + 3 * FIRST_INTERVAL_MS, false),
            "the third turn",
        ),
        (
            Q_D,
            (2, 0, running_until, false),
            "the fourth turn, its longer wait still running: never shortened",
        ),
        (Q_E, (1, 1, 0, true), "set aside: no place, left as it was"),
    ] {
        assert_eq!(pair(&host, task_id), Some(expected), "{task_id}: {why}");
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// Q1 (b) (fix round 7, ruling 1, the seventh review's case; the settlement hook, three tasks,
/// `scheduling.unavailable_probe`'s first interval one minute, its longest thirty, factor 2,
/// threshold 1): an outage leaves `TASK` (first in the evaluation's order, its entry broken) with
/// four failures at the entry in a row (it fails four times, each at its wait's end after a block
/// of `BLOCK_MS`), `BROKEN` (second in the order, its entry broken too) with none, and `OTHER`
/// (healthy) with six, its latest failure after `TASK`'s (seeded), waiting from the outage's end
/// eight and thirty minutes. `BROKEN`, the only task due, fails; its block, whose climb the
/// stretch's pace holds, ends thirty-one minutes later: `TASK` (the oldest failure) waits one first
/// interval, `OTHER` two and `BROKEN`, which set the block, three (fix round 8, ruling 1: the
/// place after the others; fix round 7 had its own minute). `TASK`, the only one due a minute
/// later, fails again (its fifth in a row, sixteen minutes, later than its third place); at that
/// block's end `OTHER` (the oldest failure now) waits one first interval and `BROKEN` two, so a
/// minute later `OTHER` is dispatched while both broken pairs wait, each having failed once more
/// since the outage's end, and its success lets it in and ends every wait. Fix round 6's rule let
/// `BROKEN` (its interval not longer than the setter's) come due with `OTHER` there and run first,
/// and the two broken pairs took turns ahead of it for hours (the review: 478 minutes under the
/// shipped values).
#[test]
fn entry_q1_b_after_an_outage_a_healthy_pair_runs_once_each_broken_pair_ahead_failed_once_more() {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(
        &root,
        instance_id(),
        POLICY_NOW_UNIX_MS,
        paced_between(FIRST_INTERVAL_MS, 30 * MINUTE_MS, json!({})).manifest,
    );
    host.activate_policy_catalog(&three_tasks(1))
        .expect("activate the catalog");
    let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    assert_eq!(first.task_id, TASK);
    let mut settled = settle_blocking_after(&host, &clock, &first, ENTRY_RUN_MS);
    for (in_a_row, seed) in [(2_u32, 101), (3, 102), (4, 103)] {
        recover_at(&host, &clock, settled.observed_at_unix_ms + BLOCK_MS);
        let (_, _, until, _) = pair(&host, TASK).expect("the pair waits");
        let next = admit_at(&host, &clock, until, seed);
        assert_eq!(next.task_id, TASK, "the outage: {in_a_row} in a row");
        settled = settle_blocking_after(&host, &clock, &next, ENTRY_RUN_MS);
    }
    let task_latest = settled.observed_at_unix_ms;
    let outage_end = task_latest + BLOCK_MS;
    recover_at(&host, &clock, outage_end);
    assert_eq!(
        pair(&host, TASK),
        Some((4, 0, outage_end + 8 * MINUTE_MS, false)),
        "four in a row: eight minutes from the outage's end"
    );
    host.seed_entry_pair_for_test(
        POLICY_INSTANCE_ALIAS,
        OTHER,
        (
            6,
            task_latest + MINUTE_MS,
            outage_end + 30 * MINUTE_MS,
            false,
        ),
    )
    .expect("seed the healthy pair");

    let broken = admit_at(&host, &clock, outage_end + 1_000, 104);
    assert_eq!(broken.task_id, BROKEN, "the only task due");
    let broken_settled = settle_blocking_after(&host, &clock, &broken, ENTRY_RUN_MS);
    let block_end = broken_settled.observed_at_unix_ms + 31 * MINUTE_MS;
    recover_at(&host, &clock, block_end);
    for (task_id, expected) in [
        (TASK, (4, 0, block_end + FIRST_INTERVAL_MS, false)),
        (OTHER, (6, 0, block_end + 2 * FIRST_INTERVAL_MS, false)),
        (BROKEN, (1, 0, block_end + 3 * FIRST_INTERVAL_MS, false)),
    ] {
        assert_eq!(pair(&host, task_id), Some(expected), "{task_id}");
    }

    let again = admit_at(&host, &clock, block_end + FIRST_INTERVAL_MS, 105);
    assert_eq!(again.task_id, TASK, "the first turn, the only one due");
    let settled = settle_blocking_after(&host, &clock, &again, ENTRY_RUN_MS);
    let block_end = settled.observed_at_unix_ms + 31 * MINUTE_MS;
    recover_at(&host, &clock, block_end);
    for (task_id, expected) in [
        (TASK, (5, 0, block_end + 16 * MINUTE_MS, false)),
        (OTHER, (6, 0, block_end + FIRST_INTERVAL_MS, false)),
        (BROKEN, (1, 0, block_end + 2 * FIRST_INTERVAL_MS, false)),
    ] {
        assert_eq!(pair(&host, task_id), Some(expected), "{task_id}");
    }
    let at = block_end + FIRST_INTERVAL_MS;
    advance_manual_clock_to(&clock, at);
    let round = evaluate(&host, at, 106);
    assert!(dispatched(&round, OTHER), "the healthy pair: {round:#?}");
    for (task_id, count) in [(TASK, 5), (BROKEN, 1)] {
        let waiting = reason_of(&round, task_id, HostCode::InstanceEntryTaskWaiting)
            .unwrap_or_else(|| panic!("{task_id} waits: {round:#?}"));
        assert_eq!(waiting.value("count"), Some(&json!(count)), "{task_id}");
    }
    let healthy = admit_at(&host, &clock, at, 107);
    assert_eq!(
        healthy.task_id, OTHER,
        "let in once each broken pair failed once more"
    );
    succeed(&host, &clock, &healthy);
    for task_id in [TASK, BROKEN] {
        assert_eq!(
            pair(&host, task_id),
            Some((0, 0, 0, false)),
            "{task_id}: a run let in ends every wait"
        );
    }
    assert_eq!(pair(&host, OTHER), None, "its own run got in");
    assert!(set_aside_reports(&host).is_empty(), "no one told");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// ---- The replays on a fake device.

const LEAD_STEPS: &[(&str, &str, &str)] = &[("go", "shop", "menu")];
const NOWHERE_STEPS: &[(&str, &str, &str)] = &[("leave", "shop", "done")];
pub(super) const BACK_STEPS: &[(&str, &str, &str)] = &[("back", "away", "menu")];
const MANUAL: &str = "neutral.test.manual";

/// `lead`, a page graph from `shop` to `menu` that declares nothing: the main package's
/// prerequisite layer. On `away`, a screen none of the instance's packages knows, its run meets an
/// unknown page.
fn lead() -> Pack<'static> {
    route(LEAD, "shop", "menu", LEAD_STEPS, None)
}

/// Fix round 6 (ruling 2): the instance's startup package for a replay that climbs past the
/// application restart on the manual clock, as K3 (a), K3 (b) and R5 (a) have it: a page graph
/// from `menu` to `done` that checks no entry (one entry page, not `home`, no prerequisite, no
/// phase), so on a screen it does not know it fails at its first look. The default, the scheduled
/// package `main`, checks its entry: as a rung's startup package on the manual clock each of its
/// runs took about a minute on CI (K3 (c), R3 (a), M4).
fn quick_startup() -> Pack<'static> {
    route(STARTUP, "menu", "done", OPEN, None)
}

/// A replay's host: the instance-workers ladder fixture's scheduled run (its request binding
/// `return_home`, the scheduled package its startup package) of `main`, a page graph from `menu` to
/// `done` declaring `lead`, listed in the game's standard pack (no return-home package named); the
/// fake device shows `away` until its first input and `menu` after it. The catalog fixture's run is
/// admitted. `clock`: on a manual Runtime clock at the fixture's instant (each capture moves it a
/// millisecond), else on the system clock.
///
/// #503 ISO-A fix round 1: `gate_503_iso_a` replays a recovery whose worker's payload fails on it.
pub(super) struct Replay {
    root: TempDir,
    pub(super) host: RuntimeHost,
    clock: Option<Arc<ManualRuntimeClock>>,
    context: Box<PolicyRunContext>,
    request: ContainedTaskRequest,
    /// Fix round 2: the fake device's state.
    state: Arc<FakeState>,
}

/// Fix round 2: what a replay's host is configured with beyond the ladder fixture's: the
/// configuration actingd assembles (`None`: the test host's), and the instance's startup package
/// when it is not the scheduled package. Fix round 4: `unchained`, a `main` that declares no
/// prerequisite (a page graph whose entry check is its own, M6; fix round 6: its entry the set
/// `{menu}`, which the kernel checks); `emulator`, the instance has
/// emulator control and a discovery binding, so a ladder's emulator rung runs (M4).
#[derive(Default)]
struct Setup<'a> {
    manifest: Option<RuntimeConfigManifest>,
    startup: Option<&'a Pack<'a>>,
    unchained: bool,
    emulator: bool,
}

pub(super) fn replay(return_home: &Pack<'_>, manual_clock: bool) -> Replay {
    replay_configured(return_home, manual_clock, Setup::default())
}

/// [`replay`] on a host `setup` configures (fix round 2).
fn replay_configured(return_home: &Pack<'_>, manual_clock: bool, setup: Setup<'_>) -> Replay {
    replay_set_up(
        &Scene {
            return_home,
            lead: &lead(),
            registry_return_home: None,
            screens: vec![AWAY, MENU],
        },
        manual_clock,
        setup,
    )
}

/// Fix round 2: the configuration actingd assembles from the shipped defaults, with the
/// `recovery_ladder` section's members `ladder` (no blackout of its own: the host list is set
/// while the Runtime runs).
fn shipped<'a>(ladder: Value) -> Setup<'a> {
    Setup {
        manifest: Some(silence_manifest(ladder, json!([]), &[])),
        ..Setup::default()
    }
}

/// Fix round 3 (K3): [`shipped`] but for `scheduling.unavailable_probe`'s first and longest
/// interval, `PACED_MS`.
fn paced<'a>(ladder: Value) -> Setup<'a> {
    paced_between(PACED_MS, PACED_MS, ladder)
}

/// Fix round 4 (K3 a): [`shipped`] but for `scheduling.unavailable_probe`'s first interval
/// `first_ms` and longest `max_ms` (the shipped factor 2).
fn paced_between<'a>(first_ms: u64, max_ms: u64, ladder: Value) -> Setup<'a> {
    let file = json!({
        "recovery_ladder": ladder,
        "scheduling": {
            "blackout": {"host": []},
            "unavailable_probe": {"first_interval_ms": first_ms, "max_interval_ms": max_ms}
        },
        "instances": [],
    });
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(&mechanism_rows(), &[], &defaults, &file, &|_| None)
        .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    Setup {
        manifest: Some(RuntimeConfigManifest {
            subsystems: Vec::new(),
            parameters,
        }),
        ..Setup::default()
    }
}

/// What a replay's game holds (fix round 1): the scheduled run's bound recovery package (the
/// ladder's return-home rung), the main package's prerequisite package `lead` and, when the game
/// names one, its return-home package, both listed in its standard pack, and the screens by input
/// count.
struct Scene<'a> {
    return_home: &'a Pack<'a>,
    lead: &'a Pack<'a>,
    registry_return_home: Option<&'a Pack<'a>>,
    screens: Vec<[u8; 3]>,
}

/// [`replay`] of `scene`.
fn replay_with(scene: &Scene<'_>, manual_clock: bool) -> Replay {
    replay_set_up(scene, manual_clock, Setup::default())
}

/// [`replay_with`] on a host `setup` configures (fix round 2).
fn replay_set_up(scene: &Scene<'_>, manual_clock: bool, setup: Setup<'_>) -> Replay {
    let root = TempDir::new().expect("tempdir");
    // Fix round 6 (ruling 1): an unchained `main` names its entry as a set of pages, as nav3a's
    // `menu_entry_main`: a single entry page that is not `home`, with no prerequisite and no
    // phase, needs no entry check, so its run would record no entry decision and fail in `main`.
    let main = if setup.unchained {
        Pack {
            package_id: MAIN,
            mode: "navigable_route",
            prerequisite: None,
            entry: json!(["menu"]),
            target: "done",
            operations: OPEN,
        }
    } else {
        route(MAIN, "menu", "done", OPEN, Some(LEAD))
    };
    let (mut host_config, request) =
        ladder_setup_with_packages(root.path(), &main.zip(), &scene.return_home.zip());
    if let Some(startup) = setup.startup {
        let path = root.path().join("startup-package.zip");
        fs::write(&path, startup.zip()).expect("write the startup package");
        let startup = ContainedTaskRequest::new(path.to_string_lossy().into_owned())
            .expect("the startup package");
        host_config = host_config.with_startup_packages(BTreeMap::from([(
            POLICY_INSTANCE_ALIAS.to_owned(),
            startup,
        )]));
    }
    if let Some(manifest) = setup.manifest {
        host_config = host_config.with_config_manifest(manifest);
    }
    let mut standard = StandardRoot::new(root.path());
    scene.lead.write(&standard.list(LEAD));
    if let Some(registry_return_home) = scene.registry_return_home {
        registry_return_home.write(&standard.list(registry_return_home.package_id));
        standard.return_home(registry_return_home.package_id);
    }
    standard.write_bundle();
    let state = Arc::new(FakeState::default());
    screens(&state, scene.screens.clone());
    state.physical_task_geometry.store(true, Ordering::Release);
    let mut host_config = host_config.with_standard_packs_root(Some(standard.root.clone()));
    let clock = manual_clock.then(|| Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0)));
    if let Some(clock) = &clock {
        host_config = host_config.with_runtime_clock(clock.clone());
        let stepped = Arc::clone(clock);
        *state.capture_hook.lock().expect("capture hook") =
            Some(Box::new(move || stepped.advance(1)));
    }
    let host = RuntimeHost::start(
        host_config,
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("physical runtime host");
    if setup.emulator {
        // The emulator rung's readiness passes once its Start ran (Android boots, the opens pass).
        state.observed_open.store(true, Ordering::Release);
        bind_fake_emulator(&host, POLICY_INSTANCE_ALIAS, instance_id(), &state);
    }
    let context = admit_ladder_run(&host, &request);
    Replay {
        root,
        host,
        clock,
        context,
        request,
        state,
    }
}

impl Replay {
    /// Runs the scheduled task on `away`: it fails in its prerequisite layer (its record names
    /// `contained_task_page_unknown`), before any input.
    fn fail_at_entry(&self) {
        self.fail_at_entry_of(&self.context);
    }

    /// Runs the scheduled task admitted as `context`; it fails at its entry.
    fn fail_at_entry_of(&self, context: &PolicyRunContext) {
        let error = self
            .host
            .run_scheduled_contained_task(context, &self.request)
            .expect_err("the scheduled run fails at its entry");
        assert!(!error.is_fatal(), "{}", error.code());
    }

    /// The owner's ruling of 12-08 (E2 (a)): [`Self::fail_at_entry`] with another pair's failure
    /// at the entry seeded first ([`witness`]), so the settlement blocks the instance, as every
    /// failure at the entry did before that ruling.
    fn fail_blocking(&self) {
        self.fail_blocking_of(&self.context);
    }

    /// [`Self::fail_blocking`] of the scheduled task admitted as `context`.
    fn fail_blocking_of(&self, context: &PolicyRunContext) {
        witness(&self.host);
        self.fail_at_entry_of(context);
    }

    /// The run's execution record.
    fn execution(&self) -> PolicyFailureRecord {
        self.execution_of(self.context.decision_id())
    }

    /// The execution record of the dispatch `decision_id`, which failed.
    fn execution_of(&self, decision_id: &str) -> PolicyFailureRecord {
        failed_execution(&self.host, decision_id)
    }

    /// The ladders started for the run, with their trigger item.
    pub(super) fn ladders(&self) -> Vec<Option<String>> {
        self.ladder_triggers()
            .into_iter()
            .map(|trigger| trigger.rule)
            .collect()
    }

    /// The triggers of the ladders started for the run.
    fn ladder_triggers(&self) -> Vec<RecoveryLadderTrigger> {
        let run_id = self.context.run_id();
        phases(&all_events(&self.host))
            .into_iter()
            .filter_map(|(_, phase)| match phase {
                RuntimeLifecyclePhase::RecoveryLadderStarted { trigger, .. }
                    if trigger.run_id == Some(run_id) =>
                {
                    Some(trigger)
                }
                _ => None,
            })
            .collect()
    }

    /// The instance's entry block, which must be set: its gate, whether a person was told and when
    /// its held recovery is due.
    pub(super) fn block(&self) -> (crate::entry_block::EntryBlockGate, bool, Option<u64>) {
        self.host
            .entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block")
            .expect("the instance is blocked")
    }

    /// Whether the instance is entry-blocked.
    pub(super) fn blocked(&self) -> bool {
        self.host
            .entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block")
            .is_some()
    }

    /// One tick of the entry blocks at the host clock, as the lease sweep runs it.
    fn tick(&self) {
        self.host
            .entry_block_tick_for_test()
            .expect("the sweep's tick");
    }

    /// Fix round 2 (manual clock): the clock moved to `at`, business capacity sampled there (so an
    /// admission reads a fresh sample), and one tick of the entry blocks.
    pub(super) fn tick_at(&self, at: u64) {
        advance_manual_clock_to(self.manual_clock(), at);
        self.host
            .capacity_sampler_for_test()
            .expect("capacity owner")()
        .expect("capacity sample at the tick");
        self.tick();
    }

    /// Fix round 2: when the block's held recovery is due, which must be held.
    fn held_until(&self) -> u64 {
        let (_, _, held) = self.block();
        held.expect("the block holds a recovery")
    }

    /// Fix round 2 (ruling 2): whether the instance's block climbs from the application restart.
    fn restarts(&self) -> Option<bool> {
        self.host
            .entry_block_restarts_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block")
    }

    /// Fix round 3 (ruling 3): the climbs of the instance's stretch, which must run, and when the
    /// latest ended.
    fn climbs(&self) -> (u32, u64) {
        self.host
            .entry_climbs_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's stretch")
            .expect("a stretch runs")
    }

    /// Fix round 1, F2 (manual clock): the ladder's cool-down window has `window_ms` left when the
    /// run fails at its entry, so the block holds the run's recovery until the window's end, which
    /// it returns.
    pub(super) fn hold_a_recovery(&self, window_ms: u64) -> u64 {
        self.manual_clock().advance(1);
        let until_unix_ms = self.now_unix_ms() + window_ms;
        self.host
            .open_recovery_cooldown_for_test(POLICY_INSTANCE_ALIAS, until_unix_ms)
            .expect("the ladder's cool-down window");
        self.fail_blocking();
        assert_settled_at_entry(&self.execution());
        let (_, awaiting_person, held) = self.block();
        assert!(!awaiting_person);
        assert_eq!(held, Some(until_unix_ms), "the block holds the recovery");
        until_unix_ms
    }

    /// Fix round 1, F1: the scheduled run fails at its entry with `code`, of class
    /// `pack_logic_mismatch`, which the shipped `exclude_codes` name. Its record is a condition (no
    /// retry, so no immediate rerun; its admission given back; identity `…~fi…`), and the instance
    /// is blocked by it. The exclusion starts no ladder at the run's lease end; the block's own
    /// ladder is admitted at the lease sweep's next tick under the item that takes the code's
    /// class, `pack_logic`, its trigger the failed run's. No package of the instance knows the
    /// screen the run left, so it ends `exhausted`: the instance stays blocked, one person told
    /// (`instance_entry_blocked_recovery_failed`).
    fn assert_an_excluded_failure_blocks_and_starts_the_blocks_ladder(&self, code: &str) {
        self.fail_blocking();
        let failure = self.execution();
        assert_settled_at_entry_with(&failure, code);
        let record = latest_value_record(&self.host);
        assert!(
            record.daily_counts.iter().all(|count| count.count == 0),
            "the admission is given back: {record:?}"
        );
        assert!(record.failure_streak.is_none(), "no streak: {record:?}");
        wait_until("the block's own ladder", || !self.ladders().is_empty());
        wait_for_ladder_end(&self.host, POLICY_INSTANCE_ALIAS);
        let triggers = self.ladder_triggers();
        let [trigger] = triggers.as_slice() else {
            panic!("one ladder for the run: {triggers:?}");
        };
        assert_eq!(trigger.rule.as_deref(), Some("pack_logic"), "{trigger:?}");
        assert_eq!(trigger.failure_code.as_str(), code, "{trigger:?}");
        assert_eq!(
            trigger.matched,
            Some(RecoveryTriggerMatch::Class {
                ladder_class: LadderClass::PackLogicMismatch
            }),
            "{trigger:?}"
        );
        assert!(
            matches!(
                ladder_finished(&all_events(&self.host)),
                Some((_, RecoveryLadderOutcome::Exhausted, _))
            ),
            "no package knows the screen"
        );
        let (gate, told, _) = self.block();
        assert_eq!(
            (gate.decision_id.as_str(), gate.failure_code.as_str()),
            (self.context.decision_id(), code)
        );
        assert!(told);
        let failed = the_exhausted_recovery(&self.host);
        assert_eq!(failed.value("failure_code"), Some(&json!(code)));
    }

    fn manual_clock(&self) -> &ManualRuntimeClock {
        self.clock.as_deref().expect("a manual clock")
    }

    fn now_unix_ms(&self) -> u64 {
        self.manual_clock()
            .sample()
            .expect("the manual clock")
            .unix_ms
    }

    pub(super) fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close the host");
        drop(self.root);
    }
}

/// The execution record of the dispatch `decision_id` on `host`, which failed.
fn failed_execution(host: &RuntimeHost, decision_id: &str) -> PolicyFailureRecord {
    all_events(host)
        .iter()
        .find_map(|event| match event.payload() {
            EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload))
                if payload.decision_id() == decision_id =>
            {
                match payload.policy_result() {
                    PolicyExecutionOutcome::Failed { failure } => Some(failure.clone()),
                    PolicyExecutionOutcome::Succeeded { .. }
                    | PolicyExecutionOutcome::Stopped { .. } => None,
                }
            }
            _ => None,
        })
        .expect("the run's failed execution record")
}

/// The outcomes of the `runtime.failed` records whose code is `code`.
fn failed_outcomes(host: &RuntimeHost, code: HostCode) -> Vec<Outcome> {
    all_events(host)
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record))
                if record.outcome().code().as_str() == code.as_str() =>
            {
                Some(record.outcome().clone())
            }
            _ => None,
        })
        .collect()
}

/// Fix round 1 (one code, one cause): the one `instance_entry_blocked_recovery_failed` of `host`,
/// the block's own `pack_logic` ladder ended `exhausted`; no `instance_entry_blocked_awaiting_person`
/// (the block has not lasted `attention_after_ms`).
fn the_exhausted_recovery(host: &RuntimeHost) -> Outcome {
    let failures = failed_outcomes(host, HostCode::InstanceEntryBlockedRecoveryFailed);
    let [failed] = failures.as_slice() else {
        panic!("one recovery that ended without recovering: {failures:#?}");
    };
    assert_eq!(
        failed.value("entry_recovery_end"),
        Some(&json!("exhausted"))
    );
    assert_eq!(failed.value("trigger_rule"), Some(&json!("pack_logic")));
    assert!(
        failed_outcomes(host, HostCode::InstanceEntryBlockedAwaitingPerson).is_empty(),
        "the threshold has not passed"
    );
    failed.clone()
}

/// Fix round 1: neither warning of an entry-blocked instance was raised on `host`.
fn assert_no_one_told(host: &RuntimeHost) {
    for code in [
        HostCode::InstanceEntryBlockedAwaitingPerson,
        HostCode::InstanceEntryBlockedRecoveryFailed,
    ] {
        let told = failed_outcomes(host, code);
        assert!(told.is_empty(), "{told:#?}");
    }
}

/// A client's run of a package from `away` to `menu` on the policy instance: its receipt.
fn manual_run(host: &RuntimeHost, root: &Path) -> RuntimeReceipt {
    let path = root.join("manual");
    route(MANUAL, "away", "menu", BACK_STEPS, None).write(&path);
    let task_request =
        ContainedTaskRequest::new(path.display().to_string()).expect("the task request");
    let mut client = TestClient::connect(host);
    client.set_receipt_read_timeout();
    let holder = client.ids.mint_holder_id().expect("holder");
    let request = client.request(RuntimeOperation::run_contained_task(
        POLICY_INSTANCE_ALIAS,
        holder,
        task_request,
    ));
    client.send(&request)
}

/// T1, T3, T4, the replay on a fake device (system clock): the game is on `away`, which no package
/// of the instance knows. The scheduled run fails in its prerequisite layer with
/// `contained_task_page_unknown`, its main package having executed no step: its record is a
/// condition of the instance, counted in its pair. Its lease end enters the ladder as a failed
/// run's does (`pack_logic`, once). The ladder cannot recover (the return-home package does not
/// know `away` either, the startup package fails as the run did, no emulator control): it ends
/// `exhausted`. The owner's ruling of 12-08 (E2 (b)): the failure's own recovery did not recover,
/// so the instance is blocked by that failure (at its settlement when the climb ended first, else
/// at the climb's end; before the ruling the settlement blocked it whatever the climb did), and
/// one `instance_entry_blocked_recovery_failed` names the run, its failure, the ladder's end and
/// its trigger item (fix round 1, one code, one cause; no `instance_entry_blocked_awaiting_person`).
/// A client's run on the blocked instance is not refused; it leaves `away` for `menu` and
/// succeeds, and its success ends the block.
#[test]
fn entry_a_t1_t3_t4_a_failure_at_the_entry_blocks_until_a_run_succeeds_and_a_failed_ladder_tells_a_person()
 {
    let replay = replay(
        &route(RETURN_HOME, "shop", "done", NOWHERE_STEPS, None),
        false,
    );
    replay.fail_at_entry();
    let failure = replay.execution();
    assert_settled_at_entry(&failure);
    assert_eq!(
        pair(&replay.host, TASK)
            .map(|(in_a_row, against, _, set_aside)| (in_a_row, against, set_aside)),
        Some((1, 0, false)),
        "its pair counts it"
    );

    wait_for_ladder_end(&replay.host, POLICY_INSTANCE_ALIAS);
    assert_eq!(
        replay.ladders(),
        vec![Some("pack_logic".to_owned())],
        "the failure enters the ladder as a failed run's does"
    );
    let events = all_events(&replay.host);
    assert!(
        matches!(
            ladder_finished(&events),
            Some((_, RecoveryLadderOutcome::Exhausted, _))
        ),
        "the ladder cannot recover"
    );
    let (gate, told, _) = replay
        .host
        .entry_block_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the instance's block")
        .expect("its own recovery did not recover: the instance is blocked");
    assert_eq!(
        (gate.task_id.as_str(), gate.decision_id.as_str()),
        (TASK, replay.context.decision_id())
    );
    assert_eq!(gate.failure_code.as_str(), PAGE_UNKNOWN);
    assert!(told);
    assert_eq!(
        replay.restarts(),
        Some(true),
        "fix round 5 (ruling 5): after an exhausted climb every later climb of the block, \
         whichever path builds it, starts at the application restart"
    );
    let attention = the_exhausted_recovery(&replay.host);
    assert_eq!(attention.value("task_id"), Some(&json!(TASK)));
    assert_eq!(
        attention.value("decision_id"),
        Some(&json!(replay.context.decision_id()))
    );
    assert_eq!(attention.value("failure_code"), Some(&json!(PAGE_UNKNOWN)));

    assert_eq!(
        replay
            .host
            .entry_climbs_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's stretch")
            .map(|(climbs, _)| climbs),
        Some(1),
        "fix round 3: the exhausted climb counts in the block's stretch"
    );
    let receipt = manual_run(&replay.host, replay.root.path());
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "a client's run on a blocked instance is not refused: {receipt:?}"
    );
    assert_eq!(
        replay
            .host
            .entry_climbs_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's stretch"),
        None,
        "fix round 3: a client's run that succeeded let a run in, which ends the stretch"
    );
    assert!(
        matches!(
            receipt.result(),
            Some(RuntimeResult::ContainedTaskCompleted {
                task_result: TaskOutcome::Success,
                ..
            })
        ),
        "{receipt:?}"
    );
    assert_eq!(
        replay
            .host
            .entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block"),
        None,
        "the run's success ends the block"
    );
    assert_eq!(
        failed_outcomes(&replay.host, HostCode::InstanceEntryBlockedRecoveryFailed).len(),
        1,
        "the recovery's failure was raised once"
    );
    replay.close();
}

/// T3 (manual Runtime clock): the ladder's cool-down window has ten minutes left when the run fails
/// at its entry. Its ladder is suppressed (`cooldown`) and not dropped: the block holds it until
/// the window's end. A millisecond before, the sweep's tick takes up nothing; at the end it is
/// admitted as without the cool-down, its trigger the failed run's; its return-home rung leaves
/// `away` for `menu` and recovers, the ladder ends `recovered` and the block with it. The due task
/// is dispatched at its next occurrence.
#[test]
fn entry_a_t3_a_recovery_the_cooldown_held_back_is_taken_up_at_its_end_and_unblocks() {
    let replay = replay(&route(RETURN_HOME, "away", "menu", BACK_STEPS, None), true);
    let clock = replay.manual_clock();
    clock.advance(1);
    let until_unix_ms = replay.now_unix_ms() + COOLDOWN_LEFT_MS;
    replay
        .host
        .open_recovery_cooldown_for_test(POLICY_INSTANCE_ALIAS, until_unix_ms)
        .expect("the ladder's cool-down window");
    replay.fail_blocking();
    assert_settled_at_entry(&replay.execution());
    let suppressed = phases(&all_events(&replay.host))
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryLadderSuppressed {
                reason,
                until_unix_ms,
                ..
            } => Some((reason, until_unix_ms)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        suppressed,
        vec![(RecoveryLadderSuppression::Cooldown, until_unix_ms)]
    );
    assert!(replay.ladders().is_empty(), "the cool-down held the ladder");
    let (_, _, held) = replay
        .host
        .entry_block_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the instance's block")
        .expect("the instance is blocked");
    assert_eq!(held, Some(until_unix_ms), "the block holds the recovery");

    // Business capacity is sampled a millisecond before the window's end, at the moved clock, so
    // the held recovery's admission reads a fresh sample.
    clock.advance(
        until_unix_ms
            .saturating_sub(1)
            .saturating_sub(replay.now_unix_ms()),
    );
    let sample_capacity = replay
        .host
        .capacity_sampler_for_test()
        .expect("capacity owner");
    sample_capacity().expect("capacity sample before the window's end");
    replay
        .host
        .entry_block_tick_for_test()
        .expect("the sweep's tick");
    assert!(
        replay.ladders().is_empty(),
        "nothing before the window's end"
    );
    clock.advance(1);
    replay
        .host
        .entry_block_tick_for_test()
        .expect("the sweep's tick");
    wait_until("the held recovery's ladder", || {
        !replay.ladders().is_empty()
    });
    wait_for_ladder_end(&replay.host, POLICY_INSTANCE_ALIAS);
    assert_eq!(replay.ladders(), vec![Some("pack_logic".to_owned())]);
    let events = all_events(&replay.host);
    assert!(
        matches!(
            ladder_finished(&events),
            Some((_, RecoveryLadderOutcome::Recovered, _))
        ),
        "the return-home rung recovers"
    );
    assert_eq!(
        replay
            .host
            .entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block"),
        None,
        "the recovery's success ends the block"
    );
    assert_no_one_told(&replay.host);

    advance_manual_clock_to(clock, NEXT_DISPATCH_UNIX_MS);
    let evaluation = evaluate(&replay.host, NEXT_DISPATCH_UNIX_MS, 300);
    assert!(
        dispatched(&evaluation, TASK),
        "the due task is dispatched again: {evaluation:#?}"
    );
    assert_eq!(block_reason(&evaluation, TASK), None);
    replay.close();
}

// ---- Fix round 1.

/// `lead`'s step from `shop` to `done` (F1 a), and `back`'s from `away` to `done` (F1 b, F5).
const TO_DONE: &[(&str, &str, &str)] = &[("go", "shop", "done")];
const AWAY_TO_DONE: &[(&str, &str, &str)] = &[("back", "away", "done")];
/// Fix round 6 (R3 (a)): a startup package's one step from `menu` to `shop`.
const MENU_TO_SHOP: &[(&str, &str, &str)] = &[("open", "menu", "shop")];

/// Every `recovery_ladder_suppressed` of the host as (reason, until).
fn suppressions(host: &RuntimeHost) -> Vec<(RecoveryLadderSuppression, u64)> {
    phases(&all_events(host))
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryLadderSuppressed {
                reason,
                until_unix_ms,
                ..
            } => Some((reason, until_unix_ms)),
            _ => None,
        })
        .collect()
}

/// #71 FLK-22: waits until the host holds `count` `recovery_ladder_suppressed` records. The lease
/// sweep lets a kept recovery go in two steps, taken out of what the instance keeps and then
/// recorded, and the Runtime's own sweep thread (every 50 ms) may be the one that let it go: a test
/// that has read the recovery as no longer kept may read the records between the two steps. The
/// wait ends at the record; the caller then asserts the whole list, so one record too many still
/// fails there.
fn wait_for_suppressions(host: &RuntimeHost, count: usize) {
    wait_until_or(
        "the dropped recovery's record",
        || suppressions(host).len() >= count,
        || format!("suppressions: {:?}", suppressions(host)),
    );
}

/// Waits until the host holds the record that a person is told of a stretch of entry blocks
/// (`instance_entry_blocked_awaiting_person`). As [`wait_for_suppressions`]: the lease sweep marks
/// the stretch told and then records it, and the Runtime's own sweep thread may be the one that
/// did, so that the test's own tick finds it told already with the record still to come. The caller
/// then asserts the whole list.
fn wait_for_the_attention(host: &RuntimeHost) {
    wait_until("the record that a person is told", || {
        !failed_outcomes(host, HostCode::InstanceEntryBlockedAwaitingPerson).is_empty()
    });
}

/// `ConfigureSettings` of one key while the Runtime runs, as a client sends it.
fn configure(host: &RuntimeHost, key: &str, value: Value) {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let receipt = host
        .process_request_for_test(
            &runtime_request(
                &ids,
                RuntimeOperation::ConfigureSettings {
                    expected_version: None,
                    changes: vec![ConfigSettingChange {
                        key: key.to_owned(),
                        value: Some(value),
                    }],
                },
            ),
            ConnectionId::new(4_901).expect("connection"),
        )
        .expect("configure receipt");
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
}

/// F1 (a), item 1 of the fix round (the shipped defaults, system clock): the game is on `shop`.
/// `main`'s entry `menu` does not match, its declared prerequisite `lead` runs from `shop` and
/// ends on `done`, and `main`'s entry is still not seen within its step timeout:
/// `contained_task_prerequisite_entry_unmatched`, which the shipped `exclude_codes` name
/// (`contained_task_prerequisite_*`). The run failed at its entry: a condition (no immediate
/// rerun, its admission given back), the instance blocked, and the block's own ladder admitted
/// under `pack_logic` by the code's class; it cannot recover (the bound return-home package and
/// the startup package do not know `done`), so the instance stays blocked and one person is told.
#[test]
fn entry_a_f1_a_prerequisite_entry_unmatched_under_the_shipped_defaults_blocks_and_starts_its_ladder()
 {
    let replay = replay_with(
        &Scene {
            return_home: &route(RETURN_HOME, "away", "menu", BACK_STEPS, None),
            lead: &route(LEAD, "shop", "done", TO_DONE, None),
            registry_return_home: None,
            screens: vec![SHOP, DONE],
        },
        false,
    );
    replay.assert_an_excluded_failure_blocks_and_starts_the_blocks_ladder(PREREQUISITE_UNMATCHED);
    replay.close();
}

/// F1 (b), item 1 of the fix round (the shipped defaults, system clock): the game is on `away`.
/// `main`'s entry `menu` does not match; its declared prerequisite `lead` (entry `{shop}`, no
/// prerequisite of its own) does not match either, so the game's return-home package `back` runs
/// as `lead`'s layer, from `away` to `done`, and `lead`'s recheck does not see `shop`:
/// `contained_task_return_home_entry_unmatched`, which the shipped `exclude_codes` name. As F1 (a):
/// a condition, the instance blocked, the block's own ladder by `pack_logic`, exhausted, one
/// person told.
#[test]
fn entry_a_f1_b_return_home_entry_unmatched_under_the_shipped_defaults_blocks_and_starts_its_ladder()
 {
    let lead = Pack {
        package_id: LEAD,
        mode: "navigable_route",
        prerequisite: None,
        entry: json!(["shop"]),
        target: "menu",
        operations: LEAD_STEPS,
    };
    let replay = replay_with(
        &Scene {
            return_home: &route(BOUND, "away", "menu", BACK_STEPS, None),
            lead: &lead,
            registry_return_home: Some(&route(RETURN_HOME, "away", "done", AWAY_TO_DONE, None)),
            screens: vec![AWAY, DONE],
        },
        false,
    );
    replay.assert_an_excluded_failure_blocks_and_starts_the_blocks_ladder(RETURN_HOME_UNMATCHED);
    replay.close();
}

/// F2, a blackout (item 2, first bullet; manual clock; fix round 2: on the configuration actingd
/// assembles from the shipped defaults, whose key table holds `scheduling.blackout.host`): the
/// block holds the run's recovery for the cool-down's end; a blackout that covers the instance
/// then starts. The sweep's tick ends the block and drops the recovery: nothing is dispatched
/// inside the blackout, and after it no ladder of that trigger comes (SR-4a3), past the window's
/// end and the blackout's. Fix round 2 (ruling 9): the drop is recorded as AVAIL-1 records every
/// recovery it drops: the trigger's `recovery_ladder_suppressed` `cooldown` once more, until the
/// time it was held to.
#[test]
fn entry_a_f2_a_covering_blackout_ends_the_block_and_drops_its_held_recovery() {
    let replay = replay_configured(
        &route(RETURN_HOME, "away", "menu", BACK_STEPS, None),
        true,
        shipped(json!({})),
    );
    let until_unix_ms = replay.hold_a_recovery(COOLDOWN_LEFT_MS);
    let blackout_until = until_unix_ms + COOLDOWN_LEFT_MS;
    configure(
        &replay.host,
        "scheduling.blackout.host",
        json!([once("entry.blackout", replay.now_unix_ms(), blackout_until)]),
    );
    replay.tick();
    assert!(!replay.blocked(), "the blackout ends the block");
    wait_for_suppressions(&replay.host, 2);
    assert_eq!(
        suppressions(&replay.host),
        vec![
            (RecoveryLadderSuppression::Cooldown, until_unix_ms),
            (RecoveryLadderSuppression::Cooldown, until_unix_ms),
        ],
        "the cool-down's suppression, and the drop's record (ruling 9)"
    );
    advance_manual_clock_to(replay.manual_clock(), blackout_until + 1);
    replay.tick();
    assert!(
        replay.ladders().is_empty(),
        "the dropped recovery never comes"
    );
    assert!(!replay.blocked());
    assert_no_one_told(&replay.host);
    replay.close();
}

/// Business capacity that refuses new work: every volume at zero bytes free.
struct PressureSampler {
    available_bytes: Arc<AtomicU64>,
}

impl HostSampler for PressureSampler {
    fn sample_capacity(&mut self, targets: &[CapacityTarget]) -> Vec<CapacitySample> {
        let available_bytes = self.available_bytes.load(Ordering::Acquire);
        actingcommand_host_metrics::sample_capacity(targets)
            .into_iter()
            .map(|mut sample| {
                if sample.available_bytes.is_ok() {
                    sample.available_bytes = Ok(available_bytes);
                }
                sample
            })
            .collect()
    }

    fn sample(
        &mut self,
        _observed_at_unix_ms: u64,
        _owned_processes: &BTreeMap<u32, String>,
        _top_process_count: usize,
        _thresholds: ProcessLoadThresholds,
    ) -> Result<HostSample, actingcommand_contract::outcome::Code> {
        panic!("the fixture enables no performance counters")
    }
}

/// F2, a transient refusal (item 2, second bullet; manual clock): business capacity refuses new
/// work when the cool-down that holds the run's recovery ends. The sweep's tick admits nothing and
/// records nothing (one suppression, the cool-down's): the recovery stays held and due, the block
/// stays, no person is told. Once capacity returns, the next tick admits it; its return-home rung
/// recovers and the block ends.
#[test]
fn entry_a_f2_a_capacity_refusal_is_tried_again_and_then_admitted() {
    let replay = replay(&route(RETURN_HOME, "away", "menu", BACK_STEPS, None), true);
    let until_unix_ms = replay.hold_a_recovery(COOLDOWN_LEFT_MS);
    let available_bytes = Arc::new(AtomicU64::new(0));
    replay
        .host
        .replace_capacity_sampler_for_test(Box::new(PressureSampler {
            available_bytes: Arc::clone(&available_bytes),
        }))
        .expect("hard pressure committed");
    advance_manual_clock_to(replay.manual_clock(), until_unix_ms);
    replay.tick();
    replay.tick();
    assert!(replay.ladders().is_empty(), "capacity refuses new work");
    let (_, awaiting_person, held) = replay.block();
    assert!(!awaiting_person, "a transient refusal tells no one");
    assert_eq!(held, Some(until_unix_ms), "the recovery stays held");
    assert_eq!(
        suppressions(&replay.host),
        vec![(RecoveryLadderSuppression::Cooldown, until_unix_ms)],
        "nothing recorded for the refusal"
    );

    available_bytes.store(
        actingcommand_contract::CapacityThresholds::default().soft_bytes,
        Ordering::Release,
    );
    replay.manual_clock().advance(1);
    replay
        .host
        .capacity_sampler_for_test()
        .expect("capacity owner")()
    .expect("capacity sample after the pressure");
    replay.tick();
    wait_until("the held recovery's ladder", || {
        !replay.ladders().is_empty()
    });
    wait_for_ladder_end(&replay.host, POLICY_INSTANCE_ALIAS);
    assert!(
        matches!(
            ladder_finished(&all_events(&replay.host)),
            Some((_, RecoveryLadderOutcome::Recovered, _))
        ),
        "the return-home rung recovers"
    );
    assert!(!replay.blocked(), "the recovery's success ends the block");
    assert_no_one_told(&replay.host);
    replay.close();
}

/// F2, a fence (item 2, fourth bullet; manual clock): the block holds the run's recovery for the
/// cool-down's end; a fence takes the instance. The fence ends the block and drops the recovery:
/// the fence and its own recheck own the instance from there; no ladder of the run's trigger
/// comes, and no person is told for the block.
#[test]
fn entry_a_f2_a_fence_ends_the_block_and_drops_its_held_recovery() {
    let replay = replay(&route(RETURN_HOME, "away", "menu", BACK_STEPS, None), true);
    replay.hold_a_recovery(COOLDOWN_LEFT_MS);
    replay
        .host
        .fence_instance_for_test(POLICY_INSTANCE_ALIAS)
        .expect("fence the instance");
    assert!(!replay.blocked(), "the fence ends the block");
    replay.tick();
    assert!(replay.ladders().is_empty(), "its held recovery was dropped");
    assert_no_one_told(&replay.host);
    replay.close();
}

/// F2, the catch-all (item 2, fifth bullet; manual clock): the cool-down holds the run's recovery
/// for twice `attention_after_ms`. A millisecond before the block has lasted
/// `scheduling.unavailable_probe.attention_after_ms` the sweep's tick tells no one; at that time
/// one `instance_entry_blocked_awaiting_person` names the run, how long the block lasted and the
/// threshold, with the recovery still held; a later tick tells no one again, and no
/// `instance_entry_blocked_recovery_failed` is raised (no recovery of the block ended). Fix round
/// 2 (ruling 6): the block is its stretch's first, and the stretch is measured on the Runtime's
/// clock from when the block was set.
#[test]
fn entry_a_f2_a_block_that_lasts_the_threshold_tells_a_person_once_with_its_recovery_held() {
    let replay = replay(&route(RETURN_HOME, "away", "menu", BACK_STEPS, None), true);
    let until_unix_ms = replay.hold_a_recovery(2 * ATTENTION_AFTER_MS);
    let (since, told) = replay
        .host
        .entry_stretch_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the instance's stretch")
        .expect("the block began a stretch");
    assert!(!told);
    advance_manual_clock_to(replay.manual_clock(), since + ATTENTION_AFTER_MS - 1);
    replay.tick();
    assert_no_one_told(&replay.host);
    replay.manual_clock().advance(1);
    replay.tick();
    wait_for_the_attention(&replay.host);
    let attentions = failed_outcomes(&replay.host, HostCode::InstanceEntryBlockedAwaitingPerson);
    let [attention] = attentions.as_slice() else {
        panic!("one attention: {attentions:#?}");
    };
    assert_eq!(attention.value("task_id"), Some(&json!(TASK)));
    assert_eq!(
        attention.value("decision_id"),
        Some(&json!(replay.context.decision_id()))
    );
    assert_eq!(
        attention.value("elapsed_ms"),
        Some(&json!(ATTENTION_AFTER_MS))
    );
    assert_eq!(
        attention.value("limit_ms"),
        Some(&json!(ATTENTION_AFTER_MS))
    );
    let (_, awaiting_person, held) = replay.block();
    assert!(awaiting_person);
    assert_eq!(held, Some(until_unix_ms), "the recovery is still held");
    replay.tick();
    assert_eq!(
        failed_outcomes(&replay.host, HostCode::InstanceEntryBlockedAwaitingPerson).len(),
        1,
        "once per block"
    );
    assert!(
        failed_outcomes(&replay.host, HostCode::InstanceEntryBlockedRecoveryFailed).is_empty(),
        "no recovery of the block ended: one code, one cause"
    );
    replay.close();
}

/// F3 (item 3, policy level, gate_upd1's two tasks): the ordinary task's run fails at its entry
/// and blocks the instance; the instance's game then asks for an update. The store update task is
/// dispatched although the instance is entry-blocked (its decision names no
/// `instance_entry_blocked`); the ordinary task waits; the block stays until a run succeeds.
#[test]
fn entry_a_f3_a_store_update_task_of_an_entry_blocked_instance_is_dispatched() {
    let root = TempDir::new().expect("tempdir");
    let ordinary = neutral_contained_task_package(true);
    let store = super::gate_store_fg2::store_package();
    let mut procedures = Vec::new();
    for (index, (procedure, package)) in [
        ("procedure.observe", ordinary.as_slice()),
        (STORE_PROCEDURE, store.as_slice()),
    ]
    .into_iter()
    .enumerate()
    {
        let path = root.path().join(format!("bound-{index}.zip"));
        fs::write(&path, package).expect("write the package");
        procedures.push(
            ProcedureBinding::new(
                procedure,
                "operation.observe",
                vec!["after_observation".to_owned()],
            )
            .expect("procedure binding")
            .with_package_path(path.to_string_lossy()),
        );
    }
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(ProcedureManifest::new(procedures).expect("manifest")),
        Arc::new(
            FakeProvider::one(
                POLICY_INSTANCE_ALIAS,
                instance_id(),
                Arc::new(FakeState::default()),
            )
            .fixture_simulation(),
        ),
    )
    .expect("runtime host");
    host.activate_policy_catalog(&store_sources())
        .expect("activate the catalog");
    let evaluate_at = |at: u64, seed: u64| {
        advance_manual_clock_to(&clock, at);
        host.evaluate_policy_cycle_with_test_inputs(
            &update_facts(),
            &policy_resources(),
            EvaluationTime {
                unix_ms: at,
                monotonic_ms: clock.monotonic_ms(),
            },
            seed,
            PolicyTrigger::Recovery,
        )
        .expect("evaluate the policy")
        .evaluation
        .expect("a full evaluation")
    };

    let first = evaluate_at(POLICY_NOW_UNIX_MS + 1_000, 1);
    let intent = first
        .dispatch_intents
        .iter()
        .find(|intent| intent.task_id == TASK)
        .cloned()
        .unwrap_or_else(|| panic!("the ordinary task: {first:#?}"));
    let chain = first
        .reason_chains
        .iter()
        .find(|chain| chain.id == intent.reason_chain_id)
        .cloned()
        .expect("its reason chain");
    record_policy_approval(&host, &intent);
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_policy_dispatch(&intent, &chain, &policy_context(&host, &intent))
        .expect("the admission")
    else {
        panic!("the ordinary task is granted");
    };
    // The owner's ruling of 12-08 (E2 (a)): another pair failed at its entry before, so this
    // failure blocks the instance.
    witness(&host);
    host.settle_next_policy_run_at_entry_for_test()
        .expect("arm the settlement");
    assert_settled_at_entry(&failure_of(
        &host
            .record_policy_dispatch_outcome(&intent.decision_id, &at_entry(&intent))
            .expect("the settlement"),
    ));
    host.release_policy_dispatch_lease_for_test(&context)
        .expect("end the dispatch's lease");
    assert!(
        host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block")
            .is_some()
    );

    advance_manual_clock_to(&clock, POLICY_NOW_UNIX_MS + MINUTE_MS);
    host.record_application_update_for_test(POLICY_INSTANCE_ALIAS, true)
        .expect("the game asks for an update");
    // Fix round 2 (the cause of fix round 1's red run): the activity profile of the catalog
    // fixture samples an interval of one to five minutes after each admission on the instance
    // (`policy_activity_interval_active`), so the update is evaluated past it.
    let update = evaluate_at(POLICY_NOW_UNIX_MS + ACTIVITY_INTERVAL_PAST_MS, 2);
    assert!(
        dispatched(&update, STORE_TASK),
        "the store update task passes the entry block: {update:#?}"
    );
    assert_eq!(block_reason(&update, STORE_TASK), None);
    assert!(!dispatched(&update, TASK), "{update:#?}");
    assert!(
        host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block")
            .is_some(),
        "the block stays until a run succeeds"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// F3: the budget fixture's task (procedure `procedure.observe`, due at every evaluation) and
/// gate_upd1's store update task, triggered while the instance's
/// `health.application.update_required` is true, on its own procedure.
fn store_sources() -> CatalogSources {
    store_sources_at(1)
}

/// [`store_sources`] as the catalog version `version` (fix round 3, K4: activated after the
/// catalog fixture's version 1).
fn store_sources_at(version: u64) -> CatalogSources {
    let mut sources = policy_sources(version);
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("the task fixture");
    tasks["tasks"][0]["trigger"] = json!({
        "kind": "clock",
        "schedule": {"kind": "interval", "clock_source": {"kind": "local"}, "every_ms": 1,
                     "anchor_ms": 0}
    });
    let mut store = tasks["tasks"][0].clone();
    store["id"] = json!(STORE_TASK);
    store["procedure_ref"] = json!(STORE_PROCEDURE);
    store["priority"] = json!(200);
    store["trigger"] = json!({
        "kind": "fact",
        "scope": {"kind": "instance", "instance_id": POLICY_INSTANCE_ALIAS},
        "fact_key": UPDATE_KEY,
        "comparison": "eq",
        "value": {"type": "boolean", "value": true},
        "max_age_ms": null
    });
    store["cooldown_ms"] = json!(30 * MINUTE_MS);
    store["produces"] = json!([]);
    store["instance_overrides"] = json!([]);
    tasks["tasks"]
        .as_array_mut()
        .expect("the tasks")
        .push(store);
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("the task bytes");
    sources
}

/// F3: the fixture's facts without a scheduling outcome (the catalog references none).
fn update_facts() -> EvaluationFacts {
    let mut facts = policy_facts();
    facts.outcomes.clear();
    facts
}

/// The clock moved to `at` (business capacity sampled there), the evaluation there, and `TASK`'s
/// dispatch admitted as a scheduled run of `request`: its context.
fn admit_scheduled_at(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    request: &ContainedTaskRequest,
    at: u64,
    seed: u64,
) -> Box<PolicyRunContext> {
    advance_manual_clock_to(clock, at);
    host.capacity_sampler_for_test().expect("capacity owner")()
        .expect("capacity sample at the admission time");
    let evaluation = evaluate(host, at, seed);
    let intent = evaluation
        .dispatch_intents
        .iter()
        .find(|intent| intent.task_id == TASK && intent.instance_id == POLICY_INSTANCE_ALIAS)
        .cloned()
        .unwrap_or_else(|| panic!("the task is dispatched: {evaluation:#?}"));
    let reasons = evaluation
        .reason_chains
        .iter()
        .find(|chain| chain.id == intent.reason_chain_id)
        .cloned()
        .expect("its reason chain");
    record_policy_approval(host, &intent);
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_scheduled_policy_dispatch(&intent, &reasons, &policy_context(host, &intent), request)
        .expect("the admission")
    else {
        panic!("the task is granted");
    };
    context
}

// ---- Fix round 2.

/// The trigger and plan of each `recovery_ladder_started` of `host`, in order.
fn started_plans(host: &RuntimeHost) -> Vec<(RecoveryLadderTrigger, Vec<RecoveryRungPlan>)> {
    phases(&all_events(host))
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryLadderStarted { trigger, rungs, .. } => {
                Some((trigger, rungs))
            }
            _ => None,
        })
        .collect()
}

/// The result of each `recovery_ladder_finished` of `host`, in order.
fn finished_ladders(host: &RuntimeHost) -> Vec<RecoveryLadderOutcome> {
    phases(&all_events(host))
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryLadderFinished { ladder_result, .. } => {
                Some(ladder_result)
            }
            _ => None,
        })
        .collect()
}

/// `count` ladders finished and nothing holds the policy instance's key any more. #71 FLK-20: a
/// wait that gives up says where the instance's climbs stand ([`ladders_standing`]).
fn wait_for_ladders_finished(host: &RuntimeHost, count: usize) {
    wait_until_or(
        "the ladders' ends and their releases",
        || ladders_ended(host, count),
        || ladders_standing(host, count, None),
    );
}

/// `count` ladders finished and nothing holds the policy instance's key.
fn ladders_ended(host: &RuntimeHost, count: usize) -> bool {
    finished_ladders(host).len() >= count
        && host
            .instance_claims_for_test(POLICY_INSTANCE_ALIAS)
            .expect("instance claims")
            .0
            .is_none()
}

/// Fix round 7 (M4): how far the manual clock moves at each look of
/// [`wait_for_ladders_finished_moving`] that finds the climb in its readiness wait: a second,
/// fifty seconds of the Runtime's clock for each second of the test's twenty-millisecond looks.
const CLIMB_CLOCK_STEP_MS: u64 = 1_000;

/// Fix round 7 (M4; CI on fix round 6's head): [`wait_for_ladders_finished`] while the manual
/// `clock` moves [`CLIMB_CLOCK_STEP_MS`] at each look, as the system clock moves for the replays
/// that climb the emulator's rung quickly (`gate_390_drill1`, `instance_workers`'s emulator
/// fixture, `gate_480_pg2b`). The emulator rung's readiness wait (`await_recovery_readiness` and
/// its retry, `await_recovery_retry`, in `host/recovery_ladder.rs`) sleeps `readiness_poll_ms` in
/// real time and reads the Runtime clock for its backoff and its window; on the manual clock
/// nothing moves that clock while the ladder sleeps (the kernel's waits move it, the ladder's
/// sleeps do not), so once an attempt does not pass at once the rung can never end. Called once
/// the rung's Start ran: the rungs before it renew their keys to bounds the moving clock could
/// outrun. #71 FLK-20 (CI: this wait ran out once, no fatal error latched): the clock moves only
/// while the `count`-th climb is in that wait ([`awaits_readiness`]), which is why it moves, not
/// at every look. Before, it went on moving fifty times as fast as real time through the rest of
/// the climb, whose startup package then ran on the key with its deadline and its lease 60 s of
/// the Runtime clock ahead, a little over a second of real time at that pace, so the climb's end
/// raced a slow runner's real work. After that wait the climb runs on the clock its kernel's own
/// waits move, as the stretch's first two climbs run to their ends. A wait that gives up says
/// where the climbs stand ([`ladders_standing`]).
fn wait_for_ladders_finished_moving(host: &RuntimeHost, clock: &ManualRuntimeClock, count: usize) {
    wait_until_or(
        "the ladders' ends, the clock moving while the climb awaits readiness",
        || {
            assert_runtime_alive(host);
            if awaits_readiness(host, count) {
                clock.advance(CLIMB_CLOCK_STEP_MS);
            }
            ladders_ended(host, count)
        },
        || ladders_standing(host, count, Some(clock)),
    );
}

/// #71 FLK-20: whether the `count`-th climb is in its emulator rung between the Start and the end
/// of the readiness wait (asked once that Start ran): it has started, and neither its
/// `recovery_environment_ready`, nor its emulator rung's `recovery_rung_finished`, nor its
/// `recovery_ladder_finished` is recorded. That wait is the one step of the climb after its Start
/// that reads the Runtime clock while it sleeps in real time.
fn awaits_readiness(host: &RuntimeHost, count: usize) -> bool {
    let events = all_events(host);
    let mut started = 0_usize;
    let mut waiting = false;
    for (_, phase) in phases(&events) {
        match phase {
            RuntimeLifecyclePhase::RecoveryLadderStarted { .. } => {
                started += 1;
                waiting = started == count;
            }
            RuntimeLifecyclePhase::RecoveryEnvironmentReady { .. }
            | RuntimeLifecyclePhase::RecoveryLadderFinished { .. }
            | RuntimeLifecyclePhase::RecoveryRungFinished {
                rung: RecoveryRung::EmulatorRestart,
                ..
            } => waiting = false,
            _ => {}
        }
    }
    waiting
}

/// #71 FLK-20: how many of the ledger's last records [`ladders_standing`] names.
const STANDING_RECORDS: usize = 16;

/// #71 FLK-20: one climb of the policy instance as [`ladders_standing`] reads it from the ledger.
struct ClimbStanding {
    plan: Vec<RecoveryRungPlan>,
    finished: Vec<RecoveryRung>,
    records: Vec<String>,
    ended: bool,
}

/// #71 FLK-20: where the policy instance's climbs stand, for a wait for `count` of them that gives
/// up: the instance's key (the holder's kind, the kinds queued behind it), its stretch, the Runtime
/// clock when it is the manual one and the fatal error latched; then each climb in ledger order,
/// with the rung it is at (the first pending rung of its plan it has not finished) or its end, and
/// every lifecycle record since its start ([`lifecycle_words`]); then the ledger's last records.
fn ladders_standing(
    host: &RuntimeHost,
    count: usize,
    clock: Option<&ManualRuntimeClock>,
) -> String {
    let events = all_events(host);
    let mut climbs: Vec<ClimbStanding> = Vec::new();
    for (_, phase) in phases(&events) {
        if let RuntimeLifecyclePhase::RecoveryLadderStarted { rungs, .. } = &phase {
            climbs.push(ClimbStanding {
                plan: rungs.clone(),
                finished: Vec::new(),
                records: Vec::new(),
                ended: false,
            });
            continue;
        }
        let Some(climb) = climbs.last_mut().filter(|climb| !climb.ended) else {
            continue;
        };
        match &phase {
            RuntimeLifecyclePhase::RecoveryRungFinished { rung, .. } => climb.finished.push(*rung),
            RuntimeLifecyclePhase::RecoveryLadderFinished { .. } => climb.ended = true,
            _ => {}
        }
        climb.records.push(lifecycle_words(&phase));
    }
    let described = climbs
        .iter()
        .enumerate()
        .map(|(index, climb)| {
            let at = if climb.ended {
                "ended".to_owned()
            } else {
                climb
                    .plan
                    .iter()
                    .find(|plan| {
                        plan.state == RecoveryRungState::Pending
                            && !climb.finished.contains(&plan.rung)
                    })
                    .map_or_else(
                        || "past its last rung".to_owned(),
                        |plan| format!("at {:?}", plan.rung),
                    )
            };
            format!(
                "climb {} ({at}; plan {:?}): {}",
                index + 1,
                climb
                    .plan
                    .iter()
                    .map(|plan| (plan.rung, plan.state))
                    .collect::<Vec<_>>(),
                climb.records.join(", ")
            )
        })
        .collect::<Vec<_>>();
    let last = events[events.len().saturating_sub(STANDING_RECORDS)..]
        .iter()
        .map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::LifecycleObserved(value)) => {
                lifecycle_words(&value.phase())
            }
            _ => format!("{:?}", event.event_type()),
        })
        .collect::<Vec<_>>();
    let clock_reading = clock.map_or_else(
        || "the system clock".to_owned(),
        |manual| {
            format!(
                "the manual clock at {} ms after {} readings",
                manual.monotonic_ms(),
                manual.samples()
            )
        },
    );
    format!(
        "instance {POLICY_INSTANCE_ALIAS}: its key (holder, queued) {:?}; its stretch {:?}; {} \
         climbs started, {} ended, {count} awaited; {clock_reading}; fatal {:?}; {}; the last \
         records: {}",
        host.instance_claims_for_test(POLICY_INSTANCE_ALIAS),
        host.entry_climbs_for_test(POLICY_INSTANCE_ALIAS),
        climbs.len(),
        climbs.iter().filter(|climb| climb.ended).count(),
        host.fatal_error(),
        described.join("; "),
        last.join(", "),
    )
}

/// #71 FLK-20: a lifecycle record in a few words: its kind, and the rung, its result and the code
/// of its outcome where the record carries them.
fn lifecycle_words(phase: &RuntimeLifecyclePhase) -> String {
    let kind = serde_json::to_value(phase)
        .ok()
        .and_then(|value| value["kind"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "unnamed".to_owned());
    let code = |outcome: Option<&Outcome>| {
        outcome.map_or_else(
            || "none".to_owned(),
            |outcome| outcome.code().as_str().to_owned(),
        )
    };
    match phase {
        RuntimeLifecyclePhase::RecoveryRungFinished {
            rung,
            rung_result,
            outcome,
            ..
        } => format!("{kind} {rung:?} {rung_result:?} {}", code(outcome.as_ref())),
        RuntimeLifecyclePhase::RecoveryLadderFinished {
            ladder_result,
            rungs_tried,
            outcome,
            ..
        } => format!(
            "{kind} {ladder_result:?} after {rungs_tried} rungs {}",
            code(outcome.as_ref())
        ),
        RuntimeLifecyclePhase::InstancePreparationFinished { outcome, .. } => {
            format!("{kind} {}", code(outcome.as_ref()))
        }
        _ => kind,
    }
}

/// Fix round 8 (M4, whose third climb's stop was not found): the Runtime latched no fatal error;
/// one latched is the failure, named at the next look instead of at a wait's bound.
fn assert_runtime_alive(host: &RuntimeHost) {
    let fatal = host.fatal_error().expect("runtime health");
    assert!(fatal.is_none(), "the Runtime stopped: {fatal:?}");
}

/// One rung of a climb's plan: skipped for `reason`, else pending.
fn planned(rung: RecoveryRung, reason: Option<RecoveryRungSkipReason>) -> RecoveryRungPlan {
    RecoveryRungPlan {
        rung,
        state: if reason.is_some() {
            RecoveryRungState::Skipped
        } else {
            RecoveryRungState::Pending
        },
        reason,
    }
}

/// The plan of a climb from the application restart on a replay's instance (the shipped rungs, no
/// emulator control).
fn from_the_application_restart() -> Vec<RecoveryRungPlan> {
    vec![
        planned(
            RecoveryRung::ReturnHome,
            Some(RecoveryRungSkipReason::BeforeStartRung),
        ),
        planned(RecoveryRung::ApplicationRestart, None),
        planned(
            RecoveryRung::EmulatorRestart,
            Some(RecoveryRungSkipReason::NoEmulatorControl),
        ),
    ]
}

/// The `recovery_ladder` members of an instance whose `pack_logic` item starts its climbs at the
/// application restart (rung 2), the only trigger item.
fn restart_first() -> Value {
    json!({"triggers": [{
        "id": "pack_logic",
        "stages": ["task"],
        "classes": ["pack_logic_mismatch"],
        "start_rung": 2,
    }]})
}

/// The outcomes of the `runtime.failed` records whose code is spelled `code`.
fn failed_outcomes_coded(host: &RuntimeHost, code: &str) -> Vec<Outcome> {
    all_events(host)
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record))
                if record.outcome().code().as_str() == code =>
            {
                Some(record.outcome().clone())
            }
            _ => None,
        })
        .collect()
}

/// The policy instance's block: whether it climbs from the application restart (ruling 2).
fn restarts(host: &RuntimeHost) -> Option<bool> {
    host.entry_block_restarts_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the instance's block")
}

/// The policy instance's stretch of blocks, if one runs: since when, and whether a person was told
/// (ruling 6).
fn stretch(host: &RuntimeHost) -> Option<(u64, bool)> {
    host.entry_stretch_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the instance's stretch")
}

/// R1 (ruling 1; the shipped defaults, system clock): the game is on `shop`; `main`'s entry
/// `menu` is not seen, so its prerequisite `lead` runs as its layer, and the run's second capture,
/// in that layer, fails in the capture backend (`capture_backend_operation_failed`, class
/// `environment_fault`, which the shipped item `task_capture_backend` takes). It is no failure at
/// the entry, whatever the triggers say of its code: settled as before this slice, with no
/// condition (its identity's `F` unique, not `i…`), its admission kept, no count of failures at
/// the entry and no block; its lease end starts the ladder its trigger item names, as before.
#[test]
fn entry_r1_a_capture_backend_failure_in_a_prerequisite_layer_is_settled_as_before() {
    let replay = replay_with(
        &Scene {
            return_home: &route(RETURN_HOME, "away", "menu", BACK_STEPS, None),
            lead: &lead(),
            registry_return_home: None,
            screens: vec![SHOP, MENU, DONE],
        },
        false,
    );
    let captured = replay.state.capture_count.load(Ordering::Acquire);
    replay
        .state
        .fail_capture_on
        .store(captured + 2, Ordering::Release);
    replay.fail_at_entry();
    let failure = replay.execution();
    assert_eq!(
        failure.outcome.code().as_str(),
        SharedCode::CaptureBackendOperationFailed.as_str(),
        "{failure:?}"
    );
    assert_eq!(failure.condition, None, "{failure:?}");
    let identity = failure
        .failure_identity
        .as_deref()
        .and_then(FailureIdentity::parse)
        .expect("a v2 failure identity");
    assert!(
        !identity.at_entry() && !identity.accumulates(),
        "{identity:?}"
    );
    assert!(!crate::policy_control::entry_blocked(&failure));
    let record = latest_value_record(&replay.host);
    assert!(
        record.daily_counts.iter().any(|count| count.count > 0),
        "the admission is kept: {record:?}"
    );
    assert_eq!(
        pair(&replay.host, TASK),
        None,
        "no count of failures at the entry"
    );
    assert!(!replay.blocked(), "no block");
    wait_for_ladder_end(&replay.host, POLICY_INSTANCE_ALIAS);
    let triggers = replay.ladder_triggers();
    let [trigger] = triggers.as_slice() else {
        panic!("the ladder its trigger item starts: {triggers:?}");
    };
    assert_eq!(trigger.rule.as_deref(), Some("task_capture_backend"));
    assert!(!replay.blocked());
    assert_no_one_told(&replay.host);
    replay.close();
}

/// R2 (ruling 2, kept by fix round 3's ruling 5; the settlement hook, `escalation_threshold` 3):
/// the first block since the Runtime started climbs as its trigger item says. A recovery ends it
/// and lets nothing in, so the task's next failure at the entry (once its wait has passed, fix
/// round 4) sets a block that climbs from the application restart. That block ends the same way,
/// a scheduled run's main package then starts on the instance after its entry check, and the
/// task's next failure at the entry sets a block that climbs as configured; each failure is a
/// condition (fix round 4, ruling 1: never the rule's failure).
#[test]
fn entry_r2_a_block_with_nothing_let_in_since_the_previous_one_climbs_from_the_application_restart()
{
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&sources(3))
        .expect("activate the catalog");
    let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    settle_blocking(&host, &clock, &first);
    assert_eq!(
        restarts(&host),
        Some(false),
        "the first block since the Runtime started"
    );
    for (seed, let_in, from_restart) in [(101, false, true), (102, true, false)] {
        recover(&host);
        if let_in {
            host.let_run_in_for_test(POLICY_INSTANCE_ALIAS)
                .expect("a run's main package starts");
        }
        // Fix round 5 (ruling 3 (ii)): a run let in ends the pair's wait (`until` 0); the next
        // run then goes once the lease of the one before has lapsed.
        let (_, _, until, _) = pair(&host, TASK).expect("the pair");
        let now = clock.sample().expect("the manual clock").unix_ms;
        let next = admit_at(&host, &clock, until.max(now + LEASE_LAPSED_MS), seed);
        let settled = settle_blocking(&host, &clock, &next);
        assert_settled_at_entry(&failure_of(&settled));
        assert_eq!(blocked_by(&host).decision_id, next.decision_id);
        assert_eq!(restarts(&host), Some(from_restart), "{seed}");
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// R3 (a) (rulings 2 and 3 of fix round 2, kept by fix round 3; the live settlement on a fake
/// device, manual clock): the game is on `away`, which `lead` does not know. The scheduled run
/// fails at its entry: a condition, the pair's first in a row. The first block since the Runtime
/// started climbs as configured, from the return-home rung: the bound return-home package leaves
/// `away` for `done` and the ladder ends `recovered` there, which ends the block. At the task's
/// next occurrence (the cool-down window opened again) the same task meets `done`, which `lead`
/// does not know, and fails at its entry again: a condition again, its second in a row. Its block
/// was set with nothing let in since the previous one ended: its run's recovery, a later climb of
/// the stretch (fix round 3, ruling 3), is held, due no later than the cool-down window's end (fix
/// round 4: the shipped first interval after the first climb's end has passed long since, so the
/// lease sweep's own tick may already have moved it to the window's end, which the window asks
/// anyway: the cause of fix round 3's red run, which read the earlier time); at the window's end it
/// climbs from the application restart, the return-home rung skipped before its start rung; the
/// startup package does not know `done` either, the climb ends `exhausted`, and one person is
/// told, with the time of the block's next climb. Fix round 6 (ruling 2): that startup package
/// checks no entry (a page graph from `menu` to `shop`, which does not know `done`, as
/// [`quick_startup`] does not know `away`), so the climb does not take a minute.
#[test]
fn entry_r3_a_after_a_recovery_at_the_return_home_rung_the_next_block_climbs_from_the_application_restart()
 {
    let startup = route(STARTUP, "menu", "shop", MENU_TO_SHOP, None);
    let replay = replay_set_up(
        &Scene {
            return_home: &route(RETURN_HOME, "away", "done", AWAY_TO_DONE, None),
            lead: &lead(),
            registry_return_home: None,
            screens: vec![AWAY, DONE],
        },
        true,
        Setup {
            startup: Some(&startup),
            ..Setup::default()
        },
    );
    replay.fail_blocking();
    assert_settled_at_entry(&replay.execution());
    assert_eq!(
        pair(&replay.host, TASK).map(|(in_a_row, against, _, _)| (in_a_row, against)),
        Some((1, 0)),
        "the pair's first failure at the entry"
    );
    assert_eq!(replay.restarts(), Some(false), "the first block");
    wait_for_ladder_end(&replay.host, POLICY_INSTANCE_ALIAS);
    assert_eq!(
        finished_ladders(&replay.host),
        vec![RecoveryLadderOutcome::Recovered],
        "the bound return-home package recovers"
    );
    assert_eq!(
        rung_outcomes(&all_events(&replay.host)).first(),
        Some(&(
            RecoveryRung::ReturnHome,
            RecoveryRungOutcome::Recovered,
            None
        )),
        "at the return-home rung"
    );
    assert!(!replay.blocked(), "the recovery ends the block");
    let (climbs, first_end) = replay.climbs();
    assert_eq!(climbs, 1, "the first climb of the stretch");

    let window_until = NEXT_DISPATCH_UNIX_MS + COOLDOWN_LEFT_MS;
    replay
        .host
        .open_recovery_cooldown_for_test(POLICY_INSTANCE_ALIAS, window_until)
        .expect("the ladder's cool-down window");
    let second = admit_scheduled_at(
        &replay.host,
        replay.manual_clock(),
        &replay.request,
        NEXT_DISPATCH_UNIX_MS,
        301,
    );
    replay.fail_blocking_of(&second);
    assert_settled_at_entry(&replay.execution_of(second.decision_id()));
    assert_eq!(
        pair(&replay.host, TASK).map(|(in_a_row, against, _, _)| (in_a_row, against)),
        Some((2, 0)),
        "its second in a row, nothing let in between"
    );
    let (gate, _, held) = replay.block();
    assert_eq!(gate.decision_id, second.decision_id());
    assert!(
        held.is_some_and(|until| until == first_end + FIRST_INTERVAL_MS || until == window_until),
        "the block holds its run's recovery, paced from the first climb's end and kept to the \
         cool-down window's end: {held:?}"
    );
    assert_eq!(
        started_plans(&replay.host).len(),
        1,
        "not climbed before the window's end"
    );
    assert_eq!(
        replay.restarts(),
        Some(true),
        "nothing let in since the previous block ended"
    );

    replay.tick_at(window_until);
    wait_for_ladders_finished(&replay.host, 2);
    let plans = started_plans(&replay.host);
    let [(_, first_plan), (trigger, second_plan)] = plans.as_slice() else {
        panic!("two climbs: {plans:#?}");
    };
    assert_eq!(
        first_plan.first(),
        Some(&planned(RecoveryRung::ReturnHome, None)),
        "the first block's climb starts at the return-home rung"
    );
    assert_eq!(trigger.run_id, Some(second.run_id()));
    assert_eq!(*second_plan, from_the_application_restart());
    assert_eq!(
        finished_ladders(&replay.host),
        vec![
            RecoveryLadderOutcome::Recovered,
            RecoveryLadderOutcome::Exhausted
        ]
    );
    assert!(replay.blocked(), "the instance stays blocked");
    let failures = failed_outcomes(&replay.host, HostCode::InstanceEntryBlockedRecoveryFailed);
    let [failed] = failures.as_slice() else {
        panic!("one recovery that ended without recovering: {failures:#?}");
    };
    assert_eq!(
        failed.value("entry_recovery_end"),
        Some(&json!("exhausted"))
    );
    assert!(
        failed.value("next_occurrence_unix_ms").is_some(),
        "the block's next climb: {failed:?}"
    );
    replay.close();
}

/// R5 (ruling 5; the live path on a fake device, manual clock): the instance's `pack_logic` item
/// starts its climbs at the application restart, and its startup package runs from `menu` to
/// `done`; the game is on `away` until the test mends it. The run fails at its entry and blocks
/// the instance; its ladder stops the application, the startup package does not know `away`, and
/// the climb ends `exhausted`: one `instance_entry_blocked_recovery_failed` (`exhausted`, its next
/// climb's time), the instance stays blocked and the block holds its next climb for the shipped
/// first interval after that end. The game is mended. At that time the instance's cool-down
/// window, which the first climb opened when it got the key, still holds the climb back, to the
/// window's end; there the block climbs again by itself, from the application restart, of the
/// run's trigger: the startup package leaves `menu` for `done`, the climb ends `recovered` and the
/// block with it; no person is told again.
#[test]
fn entry_r5_a_an_exhausted_climb_tells_a_person_waits_and_climbs_again_by_itself() {
    let startup = route(STARTUP, "menu", "done", OPEN, None);
    let replay = replay_set_up(
        &Scene {
            return_home: &route(RETURN_HOME, "away", "menu", BACK_STEPS, None),
            lead: &lead(),
            registry_return_home: None,
            screens: vec![AWAY],
        },
        true,
        Setup {
            startup: Some(&startup),
            ..shipped(restart_first())
        },
    );
    let mended = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&mended);
    *replay.state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(move |_: usize, inputs: usize| {
            let screen = if !seen.load(Ordering::Acquire) {
                AWAY
            } else if inputs == 0 {
                MENU
            } else {
                DONE
            };
            vec![(0, screen)]
        }));
    replay.fail_at_entry();
    assert_settled_at_entry(&replay.execution());
    wait_for_ladder_end(&replay.host, POLICY_INSTANCE_ALIAS);
    assert_eq!(
        finished_ladders(&replay.host),
        vec![RecoveryLadderOutcome::Exhausted],
        "the startup package does not know away"
    );
    assert!(replay.blocked(), "the instance stays blocked");
    let failures = failed_outcomes(&replay.host, HostCode::InstanceEntryBlockedRecoveryFailed);
    let [failed] = failures.as_slice() else {
        panic!("one recovery that ended without recovering: {failures:#?}");
    };
    assert_eq!(
        failed.value("entry_recovery_end"),
        Some(&json!("exhausted"))
    );
    let next = failed
        .value("next_occurrence_unix_ms")
        .and_then(Value::as_u64)
        .expect("the block's next climb");
    assert_eq!(replay.held_until(), next, "the block holds its next climb");
    assert_eq!(
        next,
        replay.now_unix_ms() + FIRST_INTERVAL_MS,
        "the shipped first interval after the climb's end"
    );

    mended.store(true, Ordering::Release);
    replay.tick_at(next);
    assert_eq!(
        started_plans(&replay.host).len(),
        1,
        "not before the window"
    );
    let window_end = replay.held_until();
    assert!(
        window_end > next,
        "the cool-down window holds the climb back"
    );
    replay.tick_at(window_end);
    wait_for_ladders_finished(&replay.host, 2);
    let plans = started_plans(&replay.host);
    let [_, (trigger, plan)] = plans.as_slice() else {
        panic!("two climbs: {plans:#?}");
    };
    assert_eq!(trigger.run_id, Some(replay.context.run_id()));
    assert_eq!(*plan, from_the_application_restart());
    assert_eq!(
        finished_ladders(&replay.host),
        vec![
            RecoveryLadderOutcome::Exhausted,
            RecoveryLadderOutcome::Recovered
        ]
    );
    assert!(!replay.blocked(), "the second climb ends the block");
    assert_eq!(
        failed_outcomes(&replay.host, HostCode::InstanceEntryBlockedRecoveryFailed).len(),
        1,
        "once per block"
    );
    replay.close();
}

/// R5 (ruling 5; manual clock): the block holds the run's recovery for the cool-down's end; the
/// next worker payload panics. At the window's end the recovery is admitted and its worker panics:
/// one `instance_entry_blocked_recovery_failed` (`worker_panicked`, no next climb), the instance
/// stays blocked holding nothing, and nothing climbs, then or two hours later.
#[test]
fn entry_r5_b_a_panicked_worker_tells_a_person_and_nothing_climbs_again() {
    let replay = replay(&route(RETURN_HOME, "away", "menu", BACK_STEPS, None), true);
    let until_unix_ms = replay.hold_a_recovery(COOLDOWN_LEFT_MS);
    replay
        .host
        .inject_instance_worker_panic_for_test()
        .expect("inject a worker panic");
    replay.tick_at(until_unix_ms);
    wait_until("the panicked recovery's warning", || {
        !failed_outcomes(&replay.host, HostCode::InstanceEntryBlockedRecoveryFailed).is_empty()
    });
    let failures = failed_outcomes(&replay.host, HostCode::InstanceEntryBlockedRecoveryFailed);
    let [failed] = failures.as_slice() else {
        panic!("one recovery that ended without recovering: {failures:#?}");
    };
    assert_eq!(
        failed.value("entry_recovery_end"),
        Some(&json!("worker_panicked"))
    );
    assert_eq!(
        failed.value("next_occurrence_unix_ms"),
        None,
        "no further climb"
    );
    let (_, told, held) = replay.block();
    assert!(told);
    assert_eq!(held, None, "nothing held");
    replay.tick_at(until_unix_ms + 2 * ATTENTION_AFTER_MS);
    assert!(
        replay.ladders().is_empty(),
        "no climb, then or later: {:?}",
        replay.ladders()
    );
    assert!(replay.blocked(), "the instance stays blocked");
    assert_eq!(
        failed_outcomes(&replay.host, HostCode::InstanceEntryBlockedRecoveryFailed).len(),
        1
    );
    replay.close();
}

/// R6 (ruling 6; the settlement hook, `escalation_threshold` 3): the task's failure at the entry
/// blocks the instance and begins its stretch; a recovery ends the block and lets nothing in, and
/// the stretch runs on; the task's next failure at the entry (once its wait has passed, fix round
/// 4) blocks the instance again, in the same stretch. A millisecond before the stretch has lasted
/// `attention_after_ms` the sweep's tick tells no one; at that time one
/// `instance_entry_blocked_awaiting_person` names the block's run and the stretch's length; later
/// ticks tell no one again.
#[test]
fn entry_r6_two_blocks_chained_by_a_recovery_that_let_nothing_in_tell_a_person_once_at_the_stretchs_threshold()
 {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&sources(3))
        .expect("activate the catalog");
    let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    settle_blocking(&host, &clock, &first);
    let (since, told) = stretch(&host).expect("the first block begins a stretch");
    assert!(!told);
    recover(&host);
    assert_eq!(
        stretch(&host),
        Some((since, false)),
        "a recovery that let nothing in does not end the stretch"
    );
    let (_, _, until, _) = pair(&host, TASK).expect("the pair waits");
    let second = admit_at(&host, &clock, until, 101);
    settle_blocking(&host, &clock, &second);
    assert_eq!(blocked_by(&host).decision_id, second.decision_id);
    assert_eq!(stretch(&host), Some((since, false)), "the same stretch");

    advance_manual_clock_to(&clock, since + ATTENTION_AFTER_MS - 1);
    host.entry_block_tick_for_test().expect("the sweep's tick");
    assert!(
        failed_outcomes(&host, HostCode::InstanceEntryBlockedAwaitingPerson).is_empty(),
        "not before the stretch's threshold"
    );
    advance_manual_clock_to(&clock, since + ATTENTION_AFTER_MS);
    host.entry_block_tick_for_test().expect("the sweep's tick");
    wait_for_the_attention(&host);
    let attentions = failed_outcomes(&host, HostCode::InstanceEntryBlockedAwaitingPerson);
    let [attention] = attentions.as_slice() else {
        panic!("one attention: {attentions:#?}");
    };
    assert_eq!(
        attention.value("decision_id"),
        Some(&json!(second.decision_id))
    );
    assert_eq!(
        attention.value("elapsed_ms"),
        Some(&json!(ATTENTION_AFTER_MS))
    );
    assert_eq!(
        attention.value("limit_ms"),
        Some(&json!(ATTENTION_AFTER_MS))
    );
    host.entry_block_tick_for_test().expect("the sweep's tick");
    assert_eq!(
        failed_outcomes(&host, HostCode::InstanceEntryBlockedAwaitingPerson).len(),
        1,
        "once per stretch"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// R7 (ruling 7; manual clock): the block holds the run's recovery for the cool-down's end, and
/// the queue refuses every ladder claim (as a full queue does, `lease_queue_full`). At the window's
/// end the recovery is admitted and its claim refused; the block holds it again for one second,
/// then two, four and eight, a tick a millisecond before each time trying nothing; the refusal is
/// recorded once, when it first occurred, none per retry. Once the queue takes claims again, the
/// next try's ladder climbs, its return-home rung recovers and the block ends.
#[test]
fn entry_r7_a_claim_the_queue_refuses_is_tried_again_on_a_growing_interval_and_recorded_once() {
    let replay = replay(&route(RETURN_HOME, "away", "menu", BACK_STEPS, None), true);
    let mut at = replay.hold_a_recovery(COOLDOWN_LEFT_MS);
    replay
        .host
        .refuse_ladder_claims_for_test(true)
        .expect("the queue refuses ladder claims");
    for (refusals, wait_ms) in [(1, 1_000), (2, 2_000), (3, 4_000), (4, 8_000)] {
        replay.tick_at(at);
        let next = at + wait_ms;
        // The lease sweep's own tick reads the same clock and may be the one that tried.
        wait_until("the refused claim held again", || {
            replay
                .host
                .ladder_claims_refused_for_test()
                .expect("the refusals")
                == refusals
                && replay
                    .host
                    .entry_block_for_test(POLICY_INSTANCE_ALIAS)
                    .expect("the instance's block")
                    .is_some_and(|(_, _, held)| held == Some(next))
        });
        replay.tick_at(next - 1);
        assert_eq!(
            replay
                .host
                .ladder_claims_refused_for_test()
                .expect("the refusals"),
            refusals,
            "not before its time"
        );
        at = next;
    }
    assert_eq!(
        failed_outcomes_coded(&replay.host, "lease_queue_full").len(),
        1,
        "recorded when it first occurred, none per retry"
    );
    assert!(replay.ladders().is_empty());
    assert!(replay.blocked());
    assert_no_one_told(&replay.host);

    replay
        .host
        .refuse_ladder_claims_for_test(false)
        .expect("the queue takes ladder claims again");
    replay.tick_at(at);
    wait_until("the held recovery's ladder", || {
        !replay.ladders().is_empty()
    });
    wait_for_ladder_end(&replay.host, POLICY_INSTANCE_ALIAS);
    assert!(
        matches!(
            ladder_finished(&all_events(&replay.host)),
            Some((_, RecoveryLadderOutcome::Recovered, _))
        ),
        "the return-home rung recovers"
    );
    assert!(!replay.blocked(), "the recovery's success ends the block");
    assert_eq!(
        failed_outcomes_coded(&replay.host, "lease_queue_full").len(),
        1
    );
    replay.close();
}

// ---- Fix round 3.

/// K3 (a) (ruling 3; the live path on a fake device, manual clock, `scheduling.unavailable_probe`'s
/// first interval an hour and its longest two; fix round 4: a pair's first wait is an hour too,
/// from its block's end): the instance's `pack_logic` item starts its climbs at the application
/// restart and its startup package leaves `menu` for `done`; the game is on `away` until the test
/// mends it. The scheduled run fails at its entry; its block's first climb ends `exhausted` and the
/// block holds the next climb for the first interval after that end. The game is mended; there
/// the block climbs again, the startup package recovers and the ladder ends `recovered` with
/// nothing let in: two climbs of the stretch, the second ended then, and the pair waits its hour
/// from that end. When that wait has passed the task meets `done` and fails at its entry again;
/// its lease end, a later climb of the same stretch, admits no ladder: the block holds the recovery
/// until the stretch's second interval (two hours) after the second climb's end, an hour after the
/// pair's wait. A millisecond before, the sweep's tick takes up nothing; at that time it climbs,
/// from the application restart (ruling 5).
#[test]
fn entry_k3_a_a_later_climb_after_a_recovery_that_let_nothing_in_waits_its_interval() {
    let startup = route(STARTUP, "menu", "done", OPEN, None);
    let replay = replay_set_up(
        &Scene {
            return_home: &route(RETURN_HOME, "away", "menu", BACK_STEPS, None),
            lead: &lead(),
            registry_return_home: None,
            screens: vec![AWAY],
        },
        true,
        Setup {
            startup: Some(&startup),
            ..paced_between(HOUR_MS, PACED_MS, restart_first())
        },
    );
    let mended = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&mended);
    *replay.state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(move |_: usize, inputs: usize| {
            let screen = if !seen.load(Ordering::Acquire) {
                AWAY
            } else if inputs == 0 {
                MENU
            } else {
                DONE
            };
            vec![(0, screen)]
        }));
    replay.fail_blocking();
    assert_settled_at_entry(&replay.execution());
    wait_for_ladders_finished(&replay.host, 1);
    assert_eq!(
        finished_ladders(&replay.host),
        vec![RecoveryLadderOutcome::Exhausted],
        "the startup package does not know away"
    );
    let (climbs, first_end) = replay.climbs();
    assert_eq!(climbs, 1);
    let next = replay.held_until();
    assert_eq!(next, first_end + HOUR_MS, "the first interval after it");

    mended.store(true, Ordering::Release);
    replay.tick_at(next);
    wait_for_ladders_finished(&replay.host, 2);
    assert_eq!(
        finished_ladders(&replay.host),
        vec![
            RecoveryLadderOutcome::Exhausted,
            RecoveryLadderOutcome::Recovered
        ]
    );
    assert!(!replay.blocked());
    let (climbs, second_end) = replay.climbs();
    assert_eq!(climbs, 2);
    let paced_until = second_end + PACED_MS;
    let (_, _, until, _) = pair(&replay.host, TASK).expect("the pair waits");
    assert_eq!(until, second_end + HOUR_MS, "from the block's end");

    let second = admit_scheduled_at(
        &replay.host,
        replay.manual_clock(),
        &replay.request,
        until,
        301,
    );
    replay.fail_blocking_of(&second);
    assert_settled_at_entry(&replay.execution_of(second.decision_id()));
    assert_eq!(
        started_plans(&replay.host).len(),
        2,
        "the later climb is not admitted at the lease end"
    );
    assert_eq!(replay.held_until(), paced_until);
    replay.tick_at(paced_until - 1);
    assert_eq!(started_plans(&replay.host).len(), 2, "not before its time");
    replay.tick_at(paced_until);
    wait_for_ladders_finished(&replay.host, 3);
    let plans = started_plans(&replay.host);
    let [_, _, (trigger, plan)] = plans.as_slice() else {
        panic!("three climbs: {plans:#?}");
    };
    assert_eq!(trigger.run_id, Some(second.run_id()));
    assert_eq!(*plan, from_the_application_restart());
    replay.close();
}

/// K3 (b) (ruling 3; the live path on a fake device, manual clock, the first interval two hours):
/// the instance's `pack_logic` item starts its climbs at the application restart. The scheduled
/// run fails at its entry and blocks the instance; just before its climb's first step, business
/// capacity starts refusing new work, so the climb ends interrupted (`exhausted` at Warning,
/// `recovery_ladder_interrupted`) and no person is told. Capacity returns. Twenty minutes later,
/// past the cool-down window the climb opened, the sweep's tick takes up nothing; a millisecond
/// before the interval after the interrupted climb's end, nothing either; at that time the block
/// climbs again.
#[test]
fn entry_k3_b_after_a_climb_business_capacity_interrupted_the_next_waits_its_interval() {
    let startup = route(STARTUP, "menu", "done", OPEN, None);
    let replay = replay_set_up(
        &Scene {
            return_home: &route(RETURN_HOME, "away", "menu", BACK_STEPS, None),
            lead: &lead(),
            registry_return_home: None,
            screens: vec![AWAY],
        },
        true,
        Setup {
            startup: Some(&startup),
            ..paced(restart_first())
        },
    );
    let (at_check, go) = hold_next_rung_step(&replay.host);
    replay.fail_blocking();
    assert_settled_at_entry(&replay.execution());
    at_check
        .recv_timeout(GATE_WAIT)
        .expect("the climb's holding check before its first step");
    let available_bytes = Arc::new(AtomicU64::new(0));
    replay
        .host
        .replace_capacity_sampler_for_test(Box::new(PressureSampler {
            available_bytes: Arc::clone(&available_bytes),
        }))
        .expect("hard pressure committed");
    go.send(()).expect("the climb goes on");
    wait_for_ladder_end(&replay.host, POLICY_INSTANCE_ALIAS);
    let events = all_events(&replay.host);
    let (finished, result, _) = ladder_finished(&events).expect("the climb's end");
    assert_eq!(result, RecoveryLadderOutcome::Exhausted);
    assert_eq!(
        ladder_end_code(finished),
        Some("recovery_ladder_interrupted")
    );
    assert_no_one_told(&replay.host);
    let (climbs, end) = replay.climbs();
    assert_eq!(climbs, 1, "the interrupted climb counts in the stretch");
    available_bytes.store(
        actingcommand_contract::CapacityThresholds::default().soft_bytes,
        Ordering::Release,
    );

    replay.tick_at(end + 2 * COOLDOWN_LEFT_MS);
    assert_eq!(
        started_plans(&replay.host).len(),
        1,
        "past the cool-down window, not past the interval"
    );
    replay.tick_at(end + PACED_MS - 1);
    assert_eq!(started_plans(&replay.host).len(), 1, "not before its time");
    replay.tick_at(end + PACED_MS);
    wait_for_ladders_finished(&replay.host, 2);
    let plans = started_plans(&replay.host);
    let [_, (trigger, _)] = plans.as_slice() else {
        panic!("two climbs: {plans:#?}");
    };
    assert_eq!(trigger.run_id, Some(replay.context.run_id()));
    replay.close();
}

/// K3 (c) (rulings 3 and 5; the live path on a fake device, manual clock, the first interval two
/// hours): the game is on `away`, which no package of the instance knows. The scheduled run fails
/// at its entry, its block's first climb ends `exhausted`: one climb of the stretch. A client's
/// run leaves `away` for `menu` and succeeds: it ends the block and lets a run in, which ends the
/// stretch. The game is on `away` again; once the task's own wait has passed (fix round 4) it
/// fails at its entry: its block, the first of a new stretch, climbs as configured, from the
/// return-home rung, at once from its lease end, with nothing held. Fix round 6 (ruling 2): the
/// instance's startup package checks no entry ([`quick_startup`]; it does not know `away`, so
/// each climb still ends `exhausted`), so the test no longer waits minutes on its climbs.
#[test]
fn entry_k3_c_after_a_run_got_in_the_next_blocks_climb_does_not_wait_and_starts_as_configured() {
    let startup = quick_startup();
    let replay = replay_set_up(
        &Scene {
            return_home: &route(RETURN_HOME, "shop", "done", NOWHERE_STEPS, None),
            lead: &lead(),
            registry_return_home: None,
            screens: vec![AWAY],
        },
        true,
        Setup {
            startup: Some(&startup),
            ..paced(json!({}))
        },
    );
    let away = Arc::new(AtomicBool::new(true));
    let from = Arc::new(AtomicUsize::new(0));
    let (seen_away, seen_from) = (Arc::clone(&away), Arc::clone(&from));
    *replay.state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(move |_: usize, inputs: usize| {
            let screen = if !seen_away.load(Ordering::Acquire)
                && inputs > seen_from.load(Ordering::Acquire)
            {
                MENU
            } else {
                AWAY
            };
            vec![(0, screen)]
        }));
    replay.fail_blocking();
    assert_settled_at_entry(&replay.execution());
    wait_for_ladder_end(&replay.host, POLICY_INSTANCE_ALIAS);
    assert_eq!(
        finished_ladders(&replay.host),
        vec![RecoveryLadderOutcome::Exhausted]
    );
    assert_eq!(replay.climbs().0, 1);

    from.store(
        replay.state.input_count.load(Ordering::Acquire),
        Ordering::Release,
    );
    away.store(false, Ordering::Release);
    let receipt = manual_run(&replay.host, replay.root.path());
    assert!(
        matches!(
            receipt.result(),
            Some(RuntimeResult::ContainedTaskCompleted {
                task_result: TaskOutcome::Success,
                ..
            })
        ),
        "{receipt:?}"
    );
    assert!(!replay.blocked(), "the client's run ends the block");
    assert_eq!(
        replay
            .host
            .entry_climbs_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's stretch"),
        None,
        "and lets a run in: the stretch ends"
    );

    away.store(true, Ordering::Release);
    // Fix round 4 (ruling 2): the task is dispatched once its own wait (two hours here) has
    // passed; the client's run does not end it.
    let (_, _, until, _) = pair(&replay.host, TASK).expect("the pair waits");
    let second = admit_scheduled_at(
        &replay.host,
        replay.manual_clock(),
        &replay.request,
        until,
        301,
    );
    replay.fail_blocking_of(&second);
    assert_settled_at_entry(&replay.execution_of(second.decision_id()));
    assert_eq!(
        replay.restarts(),
        Some(false),
        "a run got in since the previous block ended: as configured"
    );
    wait_until("the next block's climb", || {
        started_plans(&replay.host).len() == 2
    });
    let plans = started_plans(&replay.host);
    let [_, (trigger, plan)] = plans.as_slice() else {
        panic!("two climbs: {plans:#?}");
    };
    assert_eq!(trigger.run_id, Some(second.run_id()));
    assert_eq!(
        plan.first(),
        Some(&planned(RecoveryRung::ReturnHome, None)),
        "from the first rung"
    );
    wait_for_ladders_finished(&replay.host, 2);
    replay.close();
}

/// K4 (ruling 4; the live path on a fake device, manual clock, gate_373_nav6's update dialog): the
/// game root's `notice` is the game's update dialog. The scheduled run (a page graph whose entry is
/// `away`) meets a screen no package knows and fails at its entry (`contained_task_home_recovery_
/// binding_missing`: no recovery package): a condition, the instance blocked. Its ladder skips the
/// return-home rung (no package), restarts the application, and its startup package meets the
/// update dialog, which ends the climb (`exhausted` at Warning, `recovery_ladder_interrupted`). One
/// `instance_entry_blocked_recovery_failed` names it (`entry_recovery_end` `update_dialog`, no next
/// climb), the block holds nothing, and twenty minutes later, past the cool-down window, the
/// sweep's tick climbs nothing. The store update task is dispatched on the blocked instance. Fix
/// round 6 (ruling 2): the startup package is gate_373_nav6's `away_to_home`, which checks no
/// entry and meets the update dialog at its first look, not the scheduled package.
#[test]
fn entry_k4_the_update_dialog_ends_the_climb_tells_a_person_once_and_nothing_climbs_again() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = update_root(temp.path());
    let (host_config, bound) = ladder_setup_with_package(temp.path(), &entry_away_to_home(false));
    // The scheduled run binds no return-home package, and the game names none.
    let request = ContainedTaskRequest::new(bound.package_path().to_owned())
        .expect("scheduled request without a return-home binding");
    // Fix round 6 (ruling 2): the instance's startup package checks no entry (gate_373_nav6's
    // `away_to_home`, whose direct run meets the update dialog as UPD-1 A9's does), so its run in
    // the application's rung does not take a minute on the manual clock as the scheduled
    // package's did.
    let startup_path = temp.path().join("startup-package.zip");
    fs::write(&startup_path, away_to_home()).expect("write the startup package");
    let startup = ContainedTaskRequest::new(startup_path.to_string_lossy().into_owned())
        .expect("the startup package");
    let store_path = temp.path().join("store-update.zip");
    fs::write(&store_path, super::gate_store_fg2::store_package()).expect("write the package");
    let procedures = ProcedureManifest::new(vec![
        ProcedureBinding::new(
            "procedure.observe",
            "operation.observe",
            vec!["after_observation".to_owned()],
        )
        .expect("procedure binding"),
        ProcedureBinding::new(
            STORE_PROCEDURE,
            "operation.observe",
            vec!["after_observation".to_owned()],
        )
        .expect("procedure binding")
        .with_package_path(store_path.to_string_lossy()),
    ])
    .expect("manifest");
    // Before the application restart an unknown screen; after it the update dialog until the next
    // input (its handler's tap), then `away`.
    let device = Arc::downgrade(&state);
    let restarted_at = std::sync::Mutex::new(None::<usize>);
    script(&state, move |_, inputs| {
        let applications = device
            .upgrade()
            .map_or(0, |state| state.application_count.load(Ordering::Acquire));
        if applications == 0 {
            return frame(BLACK, None);
        }
        let mut restarted_at = restarted_at.lock().expect("the restart's inputs");
        if *restarted_at.get_or_insert(inputs) == inputs {
            frame(RED, Some(Overlay::Notice))
        } else {
            frame(RED, None)
        }
    });
    state.physical_task_geometry.store(true, Ordering::Release);
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = RuntimeHost::start(
        host_config
            .with_procedure_manifest(procedures)
            .with_startup_packages(BTreeMap::from([(
                POLICY_INSTANCE_ALIAS.to_owned(),
                startup,
            )]))
            .with_standard_packs_root(Some(root.root.clone()))
            .with_runtime_clock(clock.clone()),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    let context = admit_ladder_run(&host, &request);
    let error = host
        .run_scheduled_contained_task(&context, &request)
        .expect_err("the scheduled run fails at its entry");
    assert!(!error.is_fatal(), "{}", error.code());
    let failure = failed_execution(&host, context.decision_id());
    assert!(
        crate::policy_control::entry_blocked(&failure),
        "a failure at the entry, settled as a condition: {failure:?}"
    );
    wait_for_ladder_end(&host, POLICY_INSTANCE_ALIAS);
    let events = all_events(&host);
    let (finished, result, _) = ladder_finished(&events).expect("the climb's end");
    assert_eq!(result, RecoveryLadderOutcome::Exhausted);
    assert_eq!(
        ladder_end_code(finished),
        Some("recovery_ladder_interrupted")
    );
    assert!(
        rung_outcomes(&events).contains(&(
            RecoveryRung::ApplicationRestart,
            RecoveryRungOutcome::Failed,
            Some("contained_task_application_update_required".to_owned())
        )),
        "the update dialog ended the rung's run: {:?}",
        rung_outcomes(&events)
    );
    let failures = failed_outcomes(&host, HostCode::InstanceEntryBlockedRecoveryFailed);
    let [told] = failures.as_slice() else {
        panic!("one person told: {failures:#?}");
    };
    assert_eq!(
        told.value("entry_recovery_end"),
        Some(&json!("update_dialog"))
    );
    assert_eq!(told.value("next_occurrence_unix_ms"), None, "no next climb");
    let (_, awaiting, held) = host
        .entry_block_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the instance's block")
        .expect("the instance stays blocked");
    assert!(awaiting);
    assert_eq!(held, None, "nothing held");

    let later = POLICY_NOW_UNIX_MS + 2 * COOLDOWN_LEFT_MS;
    advance_manual_clock_to(&clock, later);
    host.capacity_sampler_for_test().expect("capacity owner")()
        .expect("capacity sample at the tick");
    host.entry_block_tick_for_test().expect("the sweep's tick");
    let started = phases(&all_events(&host))
        .iter()
        .filter(|(_, phase)| matches!(phase, RuntimeLifecyclePhase::RecoveryLadderStarted { .. }))
        .count();
    assert_eq!(started, 1, "nothing climbs again in the stretch");
    assert_eq!(
        failed_outcomes(&host, HostCode::InstanceEntryBlockedRecoveryFailed).len(),
        1,
        "told once"
    );

    host.activate_policy_catalog(&store_sources_at(2))
        .expect("activate the store update catalog");
    let update = host
        .evaluate_policy_cycle_with_test_inputs(
            &update_facts(),
            &policy_resources(),
            EvaluationTime {
                unix_ms: later,
                monotonic_ms: clock.monotonic_ms(),
            },
            2,
            PolicyTrigger::Recovery,
        )
        .expect("evaluate the policy")
        .evaluation
        .expect("a full evaluation");
    assert!(
        dispatched(&update, STORE_TASK),
        "the store update task passes the entry block: {update:#?}"
    );
    assert_eq!(block_reason(&update, STORE_TASK), None);
    assert!(!dispatched(&update, TASK), "{update:#?}");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// ---- Fix round 4.

/// M4: the emulator's Stops and Starts so far.
fn emulator_actions(state: &FakeState) -> Vec<actingcommand_contract::EmulatorInstanceAction> {
    state
        .emulator_actions
        .lock()
        .expect("fake emulator actions lock")
        .clone()
}

/// M4 (ruling 4; the live path on a fake device with emulator control, manual clock): the game is
/// on `away`, which no package of the instance knows. The scheduled run fails at its entry; its
/// block's first climb runs every rung, the emulator's Stop and Start included. At the task's next
/// occurrence it fails at its entry again, nothing let in between: the stretch's second climb starts
/// at the application restart and skips the emulator's rung (planned pending, as a plan drill's;
/// recorded `skipped` with `recovery_rung_skipped_emulator_restarted_in_stretch`); the emulator is
/// not stopped again. A client's run then leaves `away` and succeeds, which lets a run in and ends
/// the stretch; the task's next failure at the entry begins a new stretch, whose first climb plans
/// the emulator's rung as
/// configured and restarts the emulator once more. Fix round 6 (ruling 2; CI on fix round 5's
/// head): the first `wait_for_ladders_finished` ran out its 120 seconds before the first climb
/// ended; that climb ran the instance's startup package twice (the application's and the
/// emulator's rung), and with the scheduled package `main` as that package (it checks its entry)
/// each run took about a minute on the manual clock. The startup package now checks no entry
/// ([`quick_startup`], which does not know `away` either, so every climb still ends `exhausted`).
/// Fix round 7 (CI on fix round 6's head: the first two climbs ended within seconds, and the
/// third climb's wait ran out): once the third climb's Stop and Start ran, its end is awaited
/// while the manual clock moves ([`wait_for_ladders_finished_moving`]): the emulator rung's
/// readiness wait reads the Runtime clock while it sleeps in real time. Fix round 8 (ruling 3):
/// where the third climb stopped was not found (register §1.494, "Fix round 8", item 3); both
/// waits of the third climb now fail at once, with the Runtime's fatal error, if one is latched.
/// #71 FLK-20 (CI: the third climb's end ran out once, nothing latched): the manual clock moves
/// only while the third climb is in its readiness wait, and every wait of the third climb that
/// gives up says where each climb stands ([`ladders_standing`]).
#[test]
fn entry_m4_the_emulator_is_restarted_once_in_a_stretch_and_again_in_the_next() {
    use actingcommand_contract::EmulatorInstanceAction::{Start, Stop};
    let startup = quick_startup();
    let replay = replay_set_up(
        &Scene {
            return_home: &route(RETURN_HOME, "shop", "done", NOWHERE_STEPS, None),
            lead: &lead(),
            registry_return_home: None,
            screens: vec![AWAY],
        },
        true,
        Setup {
            startup: Some(&startup),
            emulator: true,
            ..Setup::default()
        },
    );
    let away = Arc::new(AtomicBool::new(true));
    let from = Arc::new(AtomicUsize::new(0));
    let (seen_away, seen_from) = (Arc::clone(&away), Arc::clone(&from));
    *replay.state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(move |_: usize, inputs: usize| {
            let screen = if !seen_away.load(Ordering::Acquire)
                && inputs > seen_from.load(Ordering::Acquire)
            {
                MENU
            } else {
                AWAY
            };
            vec![(0, screen)]
        }));
    replay.fail_blocking();
    assert_settled_at_entry(&replay.execution());
    wait_for_ladders_finished(&replay.host, 1);
    assert_eq!(
        emulator_actions(&replay.state),
        [Stop, Start],
        "the stretch's first climb restarts the emulator"
    );
    let plans = started_plans(&replay.host);
    assert_eq!(
        plans.first().and_then(|(_, plan)| plan.last()),
        Some(&planned(RecoveryRung::EmulatorRestart, None))
    );
    // Fix round 5 (ruling 2, the fifth review's M4): the instance's startup package is `main`,
    // which fails on `away`, so the first climb ends `exhausted` and the block stands; a
    // recovery ends it with nothing let in, as M6 does, so the task is dispatched at its next
    // occurrence and its next block is in the same stretch.
    recover(&replay.host);

    let second = admit_scheduled_at(
        &replay.host,
        replay.manual_clock(),
        &replay.request,
        NEXT_DISPATCH_UNIX_MS,
        301,
    );
    replay.fail_blocking_of(&second);
    assert_settled_at_entry(&replay.execution_of(second.decision_id()));
    wait_until("the stretch's second climb", || {
        replay.tick();
        started_plans(&replay.host).len() == 2
    });
    wait_for_ladders_finished(&replay.host, 2);
    let plans = started_plans(&replay.host);
    let (trigger, plan) = &plans[1];
    assert_eq!(trigger.run_id, Some(second.run_id()));
    assert_eq!(
        *plan,
        vec![
            planned(
                RecoveryRung::ReturnHome,
                Some(RecoveryRungSkipReason::BeforeStartRung),
            ),
            planned(RecoveryRung::ApplicationRestart, None),
            planned(RecoveryRung::EmulatorRestart, None),
        ],
        "from the application restart, the emulator's rung planned as a plan drill's is"
    );
    assert!(
        rung_outcomes(&all_events(&replay.host)).contains(&(
            RecoveryRung::EmulatorRestart,
            RecoveryRungOutcome::Skipped,
            Some(
                HostCode::RecoveryRungSkippedEmulatorRestartedInStretch
                    .as_str()
                    .to_owned()
            )
        )),
        "{:?}",
        rung_outcomes(&all_events(&replay.host))
    );
    assert_eq!(
        emulator_actions(&replay.state),
        [Stop, Start],
        "not restarted again in the stretch"
    );

    from.store(
        replay.state.input_count.load(Ordering::Acquire),
        Ordering::Release,
    );
    away.store(false, Ordering::Release);
    let receipt = manual_run(&replay.host, replay.root.path());
    assert!(
        matches!(
            receipt.result(),
            Some(RuntimeResult::ContainedTaskCompleted {
                task_result: TaskOutcome::Success,
                ..
            })
        ),
        "{receipt:?}"
    );
    assert_eq!(
        replay
            .host
            .entry_climbs_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's stretch"),
        None,
        "a run let in ends the stretch"
    );
    away.store(true, Ordering::Release);
    let third = admit_scheduled_at(
        &replay.host,
        replay.manual_clock(),
        &replay.request,
        NEXT_DISPATCH_UNIX_MS + 2 * 3_600_000,
        302,
    );
    replay.fail_blocking_of(&third);
    assert_settled_at_entry(&replay.execution_of(third.decision_id()));
    // #71 FLK-20: each wait of the third climb that gives up says where the climbs stand.
    wait_until_or(
        "the new stretch's first climb",
        || started_plans(&replay.host).len() == 3,
        || ladders_standing(&replay.host, 3, Some(replay.manual_clock())),
    );
    let plans = started_plans(&replay.host);
    let (trigger, plan) = &plans[2];
    assert_eq!(trigger.run_id, Some(third.run_id()));
    assert_eq!(
        plan.first(),
        Some(&planned(RecoveryRung::ReturnHome, None)),
        "as configured"
    );
    assert_eq!(
        plan.last(),
        Some(&planned(RecoveryRung::EmulatorRestart, None)),
        "a new stretch may restart the emulator once again"
    );
    // Fix round 7 (CI on fix round 6's head: the two earlier climbs ended within seconds, the
    // clock's two moves printed, and this climb's wait ran out its 120 seconds): the rung's
    // second Stop and Start, then its end while the clock moves.
    wait_until_or(
        "the new stretch's emulator restart",
        || {
            assert_runtime_alive(&replay.host);
            emulator_actions(&replay.state) == [Stop, Start, Stop, Start]
        },
        || ladders_standing(&replay.host, 3, Some(replay.manual_clock())),
    );
    wait_for_ladders_finished_moving(&replay.host, replay.manual_clock(), 3);
    assert_eq!(emulator_actions(&replay.state), [Stop, Start, Stop, Start]);
    replay.close();
}

/// M5: [`store_sources`] with the ordinary task's `on_failure.escalation_threshold` 1.
fn store_sources_threshold_one() -> CatalogSources {
    let mut sources = store_sources();
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("the task fixture");
    tasks["tasks"][0]["on_failure"]["escalation_threshold"] = json!(1);
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("the task bytes");
    sources
}

/// M5 (ruling 5; policy level, gate_upd1's store update task, `scheduling.unavailable_probe`'s first
/// interval two hours, the ordinary task's `escalation_threshold` 1): the ordinary task fails at its
/// entry and waits two hours. The game asks for an update; the store update task passes the block,
/// is dispatched and succeeds: every pair of the instance starts from nothing, so the ordinary
/// task's wait is gone, and the success is no run let in for the pairs. Its run having ended the
/// block, the ordinary task is dispatched twenty minutes later, well inside its old wait, and fails
/// at its entry again: its first in a row, none against it, not set aside, no person told.
#[test]
fn entry_m5_a_store_update_success_between_two_failures_at_the_entry_clears_the_wait_and_counts_toward_nothing()
 {
    let root = TempDir::new().expect("tempdir");
    let ordinary = neutral_contained_task_package(true);
    let store = super::gate_store_fg2::store_package();
    let mut procedures = Vec::new();
    for (index, (procedure, package)) in [
        ("procedure.observe", ordinary.as_slice()),
        (STORE_PROCEDURE, store.as_slice()),
    ]
    .into_iter()
    .enumerate()
    {
        let path = root.path().join(format!("bound-{index}.zip"));
        fs::write(&path, package).expect("write the package");
        procedures.push(
            ProcedureBinding::new(
                procedure,
                "operation.observe",
                vec!["after_observation".to_owned()],
            )
            .expect("procedure binding")
            .with_package_path(path.to_string_lossy()),
        );
    }
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let manifest = paced(json!({})).manifest.expect("the configuration");
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(ProcedureManifest::new(procedures).expect("manifest"))
            .with_config_manifest(manifest),
        Arc::new(
            FakeProvider::one(
                POLICY_INSTANCE_ALIAS,
                instance_id(),
                Arc::new(FakeState::default()),
            )
            .fixture_simulation(),
        ),
    )
    .expect("runtime host");
    host.activate_policy_catalog(&store_sources_threshold_one())
        .expect("activate the catalog");
    let evaluate_at = |at: u64, seed: u64| {
        advance_manual_clock_to(&clock, at);
        host.evaluate_policy_cycle_with_test_inputs(
            &update_facts(),
            &policy_resources(),
            EvaluationTime {
                unix_ms: at,
                monotonic_ms: clock.monotonic_ms(),
            },
            seed,
            PolicyTrigger::Recovery,
        )
        .expect("evaluate the policy")
        .evaluation
        .expect("a full evaluation")
    };
    let grant = |evaluation: &actingcommand_policy::PolicyEvaluation, task_id: &str| {
        let intent = evaluation
            .dispatch_intents
            .iter()
            .find(|intent| intent.task_id == task_id)
            .cloned()
            .unwrap_or_else(|| panic!("{task_id} is dispatched: {evaluation:#?}"));
        let chain = evaluation
            .reason_chains
            .iter()
            .find(|chain| chain.id == intent.reason_chain_id)
            .cloned()
            .expect("its reason chain");
        let PolicyDispatchAdmission::Granted { context } = host
            .admit_policy_dispatch(&intent, &chain, &policy_context(&host, &intent))
            .expect("the admission")
        else {
            panic!("{task_id} is granted");
        };
        (intent, context)
    };

    let first = evaluate_at(POLICY_NOW_UNIX_MS + 1_000, 1);
    let ordinary_intent = first
        .dispatch_intents
        .iter()
        .find(|intent| intent.task_id == TASK)
        .cloned()
        .unwrap_or_else(|| panic!("the ordinary task: {first:#?}"));
    record_policy_approval(&host, &ordinary_intent);
    let (intent, context) = grant(&first, TASK);
    let settled = settle_at_entry_after(&host, &clock, &intent, ENTRY_RUN_MS);
    assert_settled_at_entry(&failure_of(&settled));
    host.release_policy_dispatch_lease_for_test(&context)
        .expect("end the dispatch's lease");
    assert_eq!(
        pair(&host, TASK),
        Some((1, 0, settled.observed_at_unix_ms + PACED_MS, false)),
        "it waits two hours"
    );

    advance_manual_clock_to(&clock, POLICY_NOW_UNIX_MS + MINUTE_MS);
    host.record_application_update_for_test(POLICY_INSTANCE_ALIAS, true)
        .expect("the game asks for an update");
    let store_at = POLICY_NOW_UNIX_MS + ACTIVITY_INTERVAL_PAST_MS;
    let update = evaluate_at(store_at, 2);
    let (store_intent, store_context) = grant(&update, STORE_TASK);
    succeed(&host, &clock, &store_intent);
    host.release_policy_dispatch_lease_for_test(&store_context)
        .expect("end the dispatch's lease");
    assert_eq!(
        pair(&host, TASK),
        None,
        "every pair of the instance starts again"
    );
    host.record_application_update_for_test(POLICY_INSTANCE_ALIAS, false)
        .expect("the game is up to date");
    // The store update task's run succeeded on the instance, which ends its block
    // (`append_contained_task_terminal`); the hook settles no run.
    recover(&host);

    let again = evaluate_at(store_at + ACTIVITY_INTERVAL_PAST_MS, 3);
    assert!(
        settled.observed_at_unix_ms + PACED_MS > store_at + ACTIVITY_INTERVAL_PAST_MS,
        "inside the old wait"
    );
    let (intent, context) = grant(&again, TASK);
    let settled = settle_at_entry_after(&host, &clock, &intent, ENTRY_RUN_MS);
    assert_settled_at_entry(&failure_of(&settled));
    host.release_policy_dispatch_lease_for_test(&context)
        .expect("end the dispatch's lease");
    let (in_a_row, against, _, set_aside) = pair(&host, TASK).expect("the pair");
    assert_eq!((in_a_row, against, set_aside), (1, 0, false));
    assert!(set_aside_reports(&host).is_empty(), "no one told");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// M6 (the lease end's in-memory flags, `RunEntry`'s `checked` and `started`; the live path on a
/// fake device, manual clock): `main` declares no prerequisite, so its page graph's own entry check
/// is its gate, and the run's bound return-home package leaves `away` for `menu`. The game is on
/// `shop`. A first run fails at its entry while the cool-down window holds its recovery, and a
/// recovery ends its block with nothing let in. The task's next run checks its entry, cannot reach
/// it and fails before its main package started: its lease end judges it a failure at the entry
/// (`checked`), so its block's climb starts at once from the application restart. A recovery ends
/// that block. The game is on `away`: the next run checks its entry, its return-home package brings
/// it to `menu`, its main package starts and fails on `shop`: no failure at the entry, settled
/// with no condition, and its lease end (`started`) admits its ladder at once, as configured. Fix
/// round 6 (ruling 1; CI on fix round 5's head failed the first assertion): `main`'s entry is the
/// set `{menu}`, which the kernel checks (a single entry page that is not `home`, with no
/// prerequisite and no phase, needs no check, so the first run recorded no entry decision and
/// failed in `main` with a streak); on `shop` its entry check runs the bound return-home package,
/// which does not know `shop` either, so the run fails at its entry. Ruling 2: the instance's
/// startup package checks no entry ([`quick_startup`], which does not know `shop`), so each climb
/// ends `exhausted` at once.
#[test]
fn entry_m6_on_a_page_graph_without_a_chain_the_lease_end_tells_a_failure_before_its_main_package_from_one_after()
 {
    let startup = quick_startup();
    let replay = replay_set_up(
        &Scene {
            return_home: &route(RETURN_HOME, "away", "menu", BACK_STEPS, None),
            lead: &lead(),
            registry_return_home: None,
            screens: vec![SHOP],
        },
        true,
        Setup {
            startup: Some(&startup),
            unchained: true,
            ..Setup::default()
        },
    );
    let started = Arc::new(AtomicBool::new(false));
    let base = Arc::new(AtomicUsize::new(0));
    let (seen_started, seen_base) = (Arc::clone(&started), Arc::clone(&base));
    *replay.state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(move |_: usize, inputs: usize| {
            let screen = if seen_started.load(Ordering::Acquire) {
                match inputs.saturating_sub(seen_base.load(Ordering::Acquire)) {
                    0 => AWAY,
                    1 => MENU,
                    _ => SHOP,
                }
            } else {
                SHOP
            };
            vec![(0, screen)]
        }));
    replay.manual_clock().advance(1);
    replay
        .host
        .open_recovery_cooldown_for_test(
            POLICY_INSTANCE_ALIAS,
            replay.now_unix_ms() + COOLDOWN_LEFT_MS,
        )
        .expect("the ladder's cool-down window");
    replay.fail_blocking();
    assert!(
        crate::policy_control::entry_blocked(&replay.execution()),
        "a failure at the entry: {:?}",
        replay.execution()
    );
    recover(&replay.host);
    assert!(replay.ladders().is_empty(), "the cool-down held its ladder");

    let second = admit_scheduled_at(
        &replay.host,
        replay.manual_clock(),
        &replay.request,
        NEXT_DISPATCH_UNIX_MS,
        301,
    );
    replay.fail_blocking_of(&second);
    assert!(crate::policy_control::entry_blocked(
        &replay.execution_of(second.decision_id())
    ));
    wait_until("the block's climb", || {
        replay.tick();
        !started_plans(&replay.host).is_empty()
    });
    let plans = started_plans(&replay.host);
    let [(trigger, plan)] = plans.as_slice() else {
        panic!("one climb: {plans:#?}");
    };
    assert_eq!(trigger.run_id, Some(second.run_id()));
    assert_eq!(
        *plan,
        from_the_application_restart(),
        "judged at the entry at its lease end"
    );
    wait_for_ladders_finished(&replay.host, 1);
    recover(&replay.host);

    base.store(
        replay.state.input_count.load(Ordering::Acquire),
        Ordering::Release,
    );
    started.store(true, Ordering::Release);
    let third = admit_scheduled_at(
        &replay.host,
        replay.manual_clock(),
        &replay.request,
        NEXT_DISPATCH_UNIX_MS + 2 * 3_600_000,
        302,
    );
    replay.fail_at_entry_of(&third);
    let failure = replay.execution_of(third.decision_id());
    assert!(
        !crate::policy_control::entry_blocked(&failure),
        "after its main package started: {failure:?}"
    );
    assert_eq!(failure.condition, None, "{failure:?}");
    wait_until("the run's own climb", || {
        started_plans(&replay.host).len() == 2
    });
    let plans = started_plans(&replay.host);
    let (trigger, plan) = &plans[1];
    assert_eq!(trigger.run_id, Some(third.run_id()));
    assert_eq!(
        plan.first(),
        Some(&planned(RecoveryRung::ReturnHome, None)),
        "as configured, at once from its lease end"
    );
    wait_for_ladders_finished(&replay.host, 2);
    replay.close();
}

// ---- #503 LADDER-HOLD.

/// The screens the fake device shows, by the inputs since the first of them (the last one after
/// them all).
type Shown = Arc<std::sync::Mutex<(usize, Vec<[u8; 3]>)>>;

/// M6's replay (`main` checks its own entry `{menu}`, the run's bound return-home package leaves
/// `away` for `menu`, the instance's startup package `startup`), on the manual clock, the fake
/// device showing what [`show`] last set (`shop` at first).
fn ladder_hold_replay(startup: &Pack<'static>) -> (Replay, Shown) {
    let replay = replay_set_up(
        &Scene {
            return_home: &route(RETURN_HOME, "away", "menu", BACK_STEPS, None),
            lead: &lead(),
            registry_return_home: None,
            screens: vec![SHOP],
        },
        true,
        Setup {
            startup: Some(startup),
            unchained: true,
            ..Setup::default()
        },
    );
    let shown: Shown = Arc::new(std::sync::Mutex::new((0, vec![SHOP])));
    let seen = Arc::clone(&shown);
    *replay.state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(move |_: usize, inputs: usize| {
            let guard = seen.lock().expect("the shown screens");
            let (from, screens) = &*guard;
            let at = inputs.saturating_sub(*from).min(screens.len() - 1);
            vec![(0, screens[at])]
        }));
    (replay, shown)
}

/// From now on the fake device shows `screens` by the inputs from now.
fn show(replay: &Replay, shown: &Shown, screens: Vec<[u8; 3]>) {
    let from = replay.state.input_count.load(Ordering::Acquire);
    *shown.lock().expect("the shown screens") = (from, screens);
}

/// The instance's cool-down window opened until `until_unix_ms`, as a ladder that got the key
/// opens it.
fn open_window(replay: &Replay, until_unix_ms: u64) {
    replay
        .host
        .open_recovery_cooldown_for_test(POLICY_INSTANCE_ALIAS, until_unix_ms)
        .expect("the ladder's cool-down window");
}

/// The scheduled run `context` (M6's third run): the game is on `away`, the run's entry check
/// brings it to `menu` with the bound return-home package, its main package starts and fails on
/// `shop`. No failure at the entry: settled with no condition, nothing blocked.
fn fail_past_entry(replay: &Replay, shown: &Shown, context: &PolicyRunContext) {
    show(replay, shown, vec![AWAY, MENU, SHOP]);
    replay.fail_at_entry_of(context);
    let failure = replay.execution_of(context.decision_id());
    assert!(
        !crate::policy_control::entry_blocked(&failure),
        "after its main package started: {failure:?}"
    );
    assert_eq!(failure.condition, None, "{failure:?}");
    assert!(!replay.blocked(), "nothing blocked");
}

/// When the recovery the cool-down suppressed that the policy instance keeps is due, if it keeps
/// one.
fn kept(replay: &Replay) -> Option<u64> {
    replay
        .host
        .cooled_recovery_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the kept recovery")
}

/// Whether a client's run `receipt` completed with success.
fn succeeded(receipt: &RuntimeReceipt) -> bool {
    matches!(
        receipt.result(),
        Some(RuntimeResult::ContainedTaskCompleted {
            task_result: TaskOutcome::Success,
            ..
        })
    )
}

/// T1 (manual clock): the instance's cool-down window has ten minutes left when the scheduled run's
/// main package starts and fails. Its ladder is suppressed (`cooldown`, once), and its settlement,
/// which blocks nothing, no longer lets it go: the instance keeps it until the window's end. A
/// millisecond before, the sweep's tick takes up nothing; at the end it is admitted as without the
/// cool-down, its trigger the failed run's, and nothing is kept any more.
#[test]
fn ladder_hold_t1_a_recovery_the_cooldown_suppressed_is_taken_up_at_the_windows_end() {
    let (replay, shown) = ladder_hold_replay(&quick_startup());
    replay.manual_clock().advance(1);
    let until_unix_ms = replay.now_unix_ms() + COOLDOWN_LEFT_MS;
    open_window(&replay, until_unix_ms);
    fail_past_entry(&replay, &shown, &replay.context);
    assert_eq!(
        suppressions(&replay.host),
        vec![(RecoveryLadderSuppression::Cooldown, until_unix_ms)],
        "the cool-down's suppression, and nothing let go at the settlement"
    );
    assert!(replay.ladders().is_empty(), "the cool-down held the ladder");
    assert_eq!(kept(&replay), Some(until_unix_ms), "the instance keeps it");

    replay.tick_at(until_unix_ms - 1);
    assert!(
        replay.ladders().is_empty(),
        "nothing before the window's end"
    );
    assert_eq!(kept(&replay), Some(until_unix_ms));
    replay.tick_at(until_unix_ms);
    wait_until("the kept recovery's ladder", || {
        !replay.ladders().is_empty()
    });
    wait_for_ladders_finished(&replay.host, 1);
    assert_eq!(kept(&replay), None, "taken up");
    assert_eq!(
        replay.ladders().len(),
        1,
        "one ladder, of the failed run's trigger"
    );
    assert_eq!(
        suppressions(&replay.host).len(),
        1,
        "nothing suppressed or dropped since"
    );
    replay.close();
}

/// T2 (manual clock): the instance keeps the run's suppressed recovery; a client's run on the
/// instance then succeeds. The success lets the kept recovery go, recorded as AVAIL-1 records every
/// recovery it drops (its `cooldown` suppression once more, until the window's end); past the
/// window's end no ladder comes.
#[test]
fn ladder_hold_t2_a_run_that_succeeds_lets_the_kept_recovery_go() {
    let (replay, shown) = ladder_hold_replay(&quick_startup());
    replay.manual_clock().advance(1);
    let until_unix_ms = replay.now_unix_ms() + COOLDOWN_LEFT_MS;
    open_window(&replay, until_unix_ms);
    fail_past_entry(&replay, &shown, &replay.context);
    assert_eq!(kept(&replay), Some(until_unix_ms));

    show(&replay, &shown, vec![AWAY, MENU]);
    let receipt = manual_run(&replay.host, replay.root.path());
    assert!(succeeded(&receipt), "{receipt:?}");
    assert_eq!(kept(&replay), None, "the success lets it go");
    assert_eq!(
        suppressions(&replay.host),
        vec![
            (RecoveryLadderSuppression::Cooldown, until_unix_ms),
            (RecoveryLadderSuppression::Cooldown, until_unix_ms),
        ],
        "the cool-down's suppression, and the drop's record"
    );
    replay.tick_at(until_unix_ms);
    replay.tick_at(until_unix_ms + 1);
    assert!(
        started_plans(&replay.host).is_empty(),
        "the dropped recovery never comes"
    );
    assert_eq!(suppressions(&replay.host).len(), 2);
    replay.close();
}

/// T3 (manual clock): the instance keeps the run's suppressed recovery; a person pauses the
/// instance. Fix round 2, as `contracts/emulator-control.md` ("Cool-down") now says: a pause lets
/// the kept recovery go at the lease sweep's next tick, not when it is answered (the drop is the
/// sweep's, as AVAIL-1's is). The test's tick is that tick at the latest (the Runtime's own sweep
/// thread, every 50 ms, may come first, so the moment between the answer and the tick is not
/// asserted); it is let go once, with its record, and a later tick records nothing more. At the
/// window's end nothing is admitted (no admission is even tried: no suppression of another
/// reason).
#[test]
fn ladder_hold_t3_a_pause_lets_the_kept_recovery_go() {
    let (replay, shown) = ladder_hold_replay(&quick_startup());
    replay.manual_clock().advance(1);
    let until_unix_ms = replay.now_unix_ms() + COOLDOWN_LEFT_MS;
    open_window(&replay, until_unix_ms);
    fail_past_entry(&replay, &shown, &replay.context);
    assert_eq!(kept(&replay), Some(until_unix_ms));

    let paused = pause(&replay.host, instance_scope(POLICY_INSTANCE_ALIAS), 5_031);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    replay.tick();
    assert_eq!(kept(&replay), None, "the sweep's tick lets it go");
    wait_for_suppressions(&replay.host, 2);
    assert_eq!(
        suppressions(&replay.host),
        vec![
            (RecoveryLadderSuppression::Cooldown, until_unix_ms),
            (RecoveryLadderSuppression::Cooldown, until_unix_ms),
        ],
        "the cool-down's suppression, and the drop's record"
    );
    replay.tick();
    assert_eq!(suppressions(&replay.host).len(), 2, "let go once");
    replay.tick_at(until_unix_ms);
    assert!(
        started_plans(&replay.host).is_empty(),
        "nothing is admitted"
    );
    assert_eq!(suppressions(&replay.host).len(), 2, "nothing is tried");
    replay.close();
}

/// #479 PERSON fix round 1 (ruling 3; `contracts/emulator-control.md`, "A page for a person"), as
/// T3 with a person's wait in the pause's place: the instance keeps the run's suppressed recovery;
/// a later run met a page only a person can deal with, so the instance waits for a person. The
/// sweep's tick lets the kept recovery go, recorded once, as a pause does; at the window's end
/// nothing is admitted, no ladder climbs and no application is restarted.
#[test]
fn ladder_hold_t3_person_a_wait_for_a_person_lets_the_kept_recovery_go() {
    let (replay, shown) = ladder_hold_replay(&quick_startup());
    replay.manual_clock().advance(1);
    let until_unix_ms = replay.now_unix_ms() + COOLDOWN_LEFT_MS;
    open_window(&replay, until_unix_ms);
    fail_past_entry(&replay, &shown, &replay.context);
    assert_eq!(kept(&replay), Some(until_unix_ms));
    let applications = replay.state.application_count.load(Ordering::Acquire);

    replay
        .host
        .record_person_required_for_test(
            POLICY_INSTANCE_ALIAS,
            "notice",
            "person_required:test:notice",
        )
        .expect("the instance waits for a person");
    replay.tick();
    assert_eq!(kept(&replay), None, "the sweep's tick lets it go");
    wait_for_suppressions(&replay.host, 2);
    assert_eq!(
        suppressions(&replay.host),
        vec![
            (RecoveryLadderSuppression::Cooldown, until_unix_ms),
            (RecoveryLadderSuppression::Cooldown, until_unix_ms),
        ],
        "the cool-down's suppression, and the drop's record"
    );
    replay.tick_at(until_unix_ms);
    assert!(
        started_plans(&replay.host).is_empty(),
        "nothing is admitted"
    );
    assert_eq!(suppressions(&replay.host).len(), 2, "nothing is tried");
    assert_eq!(
        replay.state.application_count.load(Ordering::Acquire),
        applications,
        "no application is restarted"
    );
    replay.close();
}

/// T4 (manual clock): the first run's suppressed recovery is kept until the task's next occurrence;
/// a later ladder's window (opened as one that got the key opens it) then holds the instance ten
/// minutes past it. Fix round 1: at the occurrence the pair still waits, read again from the
/// instance (`instance_task_failure_waiting`, `next_eligible_unix_ms` the later window's end), so a
/// later suppression comes only from a pair that holds nothing: here the task's own once every pair
/// started from nothing, as a catalogue's activation starts them, the kept recovery staying. The
/// task runs; its main package fails the same way and its ladder is suppressed by the later window:
/// the instance keeps the later recovery alone (the earlier one's drop recorded, three `cooldown`
/// suppressions in all), and at the later window's end one ladder starts, of the second run's
/// trigger.
#[test]
fn ladder_hold_t4_a_later_suppression_replaces_the_kept_recovery() {
    let (replay, shown) = ladder_hold_replay(&quick_startup());
    replay.manual_clock().advance(1);
    open_window(&replay, NEXT_DISPATCH_UNIX_MS);
    fail_past_entry(&replay, &shown, &replay.context);
    assert_eq!(kept(&replay), Some(NEXT_DISPATCH_UNIX_MS));

    let until_unix_ms = NEXT_DISPATCH_UNIX_MS + COOLDOWN_LEFT_MS;
    open_window(&replay, until_unix_ms);
    advance_manual_clock_to(replay.manual_clock(), NEXT_DISPATCH_UNIX_MS);
    let held = evaluate(&replay.host, NEXT_DISPATCH_UNIX_MS, 503);
    assert!(!dispatched(&held, TASK), "{held:#?}");
    let waiting = reason_of(&held, TASK, HostCode::InstanceTaskFailureWaiting)
        .unwrap_or_else(|| panic!("the pair still waits at the occurrence: {held:#?}"));
    assert_eq!(
        waiting.value("next_eligible_unix_ms"),
        Some(&json!(until_unix_ms)),
        "the later window's end"
    );

    replay
        .host
        .clear_failure_pairs_for_test()
        .expect("every pair from nothing");
    assert!(kept(&replay).is_some(), "the recovery stays");
    let second = admit_scheduled_at(
        &replay.host,
        replay.manual_clock(),
        &replay.request,
        NEXT_DISPATCH_UNIX_MS + MINUTE_MS,
        504,
    );
    fail_past_entry(&replay, &shown, &second);
    assert_eq!(
        kept(&replay),
        Some(until_unix_ms),
        "the later recovery replaced the earlier"
    );
    let suppressed = suppressions(&replay.host);
    assert_eq!(
        suppressed.len(),
        3,
        "two suppressions and the replaced one's drop: {suppressed:?}"
    );
    assert!(
        suppressed
            .iter()
            .all(|(suppressed_by, _)| *suppressed_by == RecoveryLadderSuppression::Cooldown),
        "{suppressed:?}"
    );
    assert!(started_plans(&replay.host).is_empty());

    replay.tick_at(until_unix_ms);
    wait_until("the kept recovery's ladder", || {
        !started_plans(&replay.host).is_empty()
    });
    wait_for_ladders_finished(&replay.host, 1);
    let plans = started_plans(&replay.host);
    let [(trigger, _)] = plans.as_slice() else {
        panic!("one ladder: {plans:#?}");
    };
    assert_eq!(
        trigger.run_id,
        Some(second.run_id()),
        "the later trigger's ladder"
    );
    replay.close();
}

/// T5 (manual clock): the window ends ten minutes after the task's next occurrence when the
/// scheduled run's main package fails. Its first failure in a row waits for that end: one
/// `instance_task_failure_waiting` record at its settlement (`count` 1, `next_eligible_unix_ms` the
/// window's end). A client's run on the instance meanwhile is not held: it runs and succeeds (and
/// lets the kept recovery go). At the occurrence the task waits `instance_task_failure_waiting` with
/// the same values and is not dispatched; at the window's end it is dispatched.
#[test]
fn ladder_hold_t5_the_pair_waits_for_the_windows_end_and_a_clients_run_is_not_held() {
    let (replay, shown) = ladder_hold_replay(&quick_startup());
    replay.manual_clock().advance(1);
    let until_unix_ms = NEXT_DISPATCH_UNIX_MS + COOLDOWN_LEFT_MS;
    open_window(&replay, until_unix_ms);
    fail_past_entry(&replay, &shown, &replay.context);
    assert_eq!(
        replay
            .host
            .failure_pair_ladder_hold_for_test(POLICY_INSTANCE_ALIAS, TASK)
            .expect("the pair's hold"),
        Some(until_unix_ms)
    );
    let records = failed_outcomes(&replay.host, HostCode::InstanceTaskFailureWaiting);
    let [record] = records.as_slice() else {
        panic!("the wait's record at the settlement: {records:#?}");
    };
    assert_eq!(record.value("task_id"), Some(&json!(TASK)));
    assert_eq!(
        record.value("decision_id"),
        Some(&json!(replay.context.decision_id()))
    );
    assert_eq!(record.value("count"), Some(&json!(1)));
    assert_eq!(
        record.value("next_eligible_unix_ms"),
        Some(&json!(until_unix_ms))
    );

    show(&replay, &shown, vec![AWAY, MENU]);
    let receipt = manual_run(&replay.host, replay.root.path());
    assert!(
        succeeded(&receipt),
        "a client's run is not held: {receipt:?}"
    );
    assert_eq!(kept(&replay), None);

    advance_manual_clock_to(replay.manual_clock(), NEXT_DISPATCH_UNIX_MS);
    let held = evaluate(&replay.host, NEXT_DISPATCH_UNIX_MS, 504);
    assert!(!dispatched(&held, TASK), "{held:#?}");
    let waiting = reason_of(&held, TASK, HostCode::InstanceTaskFailureWaiting)
        .unwrap_or_else(|| panic!("the pair waits for the window's end: {held:#?}"));
    assert_eq!(waiting.value("count"), Some(&json!(1)));
    assert_eq!(
        waiting.value("next_eligible_unix_ms"),
        Some(&json!(until_unix_ms))
    );

    advance_manual_clock_to(replay.manual_clock(), until_unix_ms);
    let free = evaluate(&replay.host, until_unix_ms, 505);
    assert!(
        dispatched(&free, TASK),
        "dispatched at the window's end: {free:#?}"
    );
    assert_eq!(
        reason_of(&free, TASK, HostCode::InstanceTaskFailureWaiting),
        None
    );
    assert_eq!(
        replay
            .host
            .failure_pair_ladder_hold_for_test(POLICY_INSTANCE_ALIAS, TASK)
            .expect("the pair's hold"),
        Some(0),
        "fix round 2: the evaluation that found nothing holding it ended the pair's wait"
    );
    replay.close();
}

/// T6 (manual clock): with no window open, the scheduled run's main package fails: its ladder
/// starts at once from its lease end, as configured (nothing suppressed, nothing kept), and the
/// pair waits for the window that ladder opens: fix round 2, its hold is that window's end exactly
/// (the instance's window in force once the ladder has ended, which it opened when it got the key:
/// the manual clock does not move from the lease end to the key, nothing being captured between),
/// and its record at the settlement names that end.
#[test]
fn ladder_hold_t6_outside_a_window_the_ladder_starts_at_once_and_the_pair_waits_for_its_window() {
    let (replay, shown) = ladder_hold_replay(&quick_startup());
    assert_eq!(
        replay
            .host
            .recovery_cooldown_until_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's window"),
        0,
        "no window open"
    );
    fail_past_entry(&replay, &shown, &replay.context);
    wait_until("the run's own ladder", || !replay.ladders().is_empty());
    assert!(suppressions(&replay.host).is_empty(), "nothing suppressed");
    assert_eq!(kept(&replay), None, "nothing kept");
    let plans = started_plans(&replay.host);
    let (_, plan) = plans.first().expect("the run's ladder");
    assert_eq!(
        plan.first(),
        Some(&planned(RecoveryRung::ReturnHome, None)),
        "as configured, at once from its lease end"
    );
    wait_for_ladders_finished(&replay.host, 1);
    let window_end = replay
        .host
        .recovery_cooldown_until_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the instance's window");
    assert!(window_end > 0, "the ladder opened its window");
    let hold = replay
        .host
        .failure_pair_ladder_hold_for_test(POLICY_INSTANCE_ALIAS, TASK)
        .expect("the pair's hold")
        .expect("the pair is kept");
    assert_eq!(
        hold, window_end,
        "the pair waits for the end of the window its ladder opened"
    );
    let records = failed_outcomes(&replay.host, HostCode::InstanceTaskFailureWaiting);
    let [record] = records.as_slice() else {
        panic!("the wait's record at the settlement: {records:#?}");
    };
    assert_eq!(
        record.value("next_eligible_unix_ms"),
        Some(&json!(window_end))
    );
    replay.close();
}

/// T7, the memory and the gate on their own: a first failure in a row whose lease end met the
/// ladder sets no wait of its own, and the hold makes it one, said as a wait (`count` 1, its end
/// the window's). The pair waits `instance_task_failure_waiting` up to that end, past its activity
/// window's end too, and not at it; the instance's other task and the same task on another instance
/// are not held. Fix round 1, the instance as the evaluation reads it again: a cool-down window in
/// force past that end holds the pair to the window's end (its wake); a recovery the cool-down
/// suppressed that the instance keeps holds it while kept, its due time the wake and, once that has
/// come, no wake of its own; a pair whose failure met no ladder is held by neither.
#[test]
fn ladder_hold_t7_the_hold_keeps_its_pair_alone_and_outlasts_the_activity_window() {
    use crate::failure_pacing::{
        FailurePacingGate, FailurePacingGates, FailurePairs, LadderInstanceGate, PacedRecord,
        PacedSettlement, PacingRule,
    };
    let instance = instance_id();
    let failed_at = POLICY_NOW_UNIX_MS + MINUTE_MS;
    let window_end = POLICY_NOW_UNIX_MS + HOUR_MS;
    let until_unix_ms = window_end + HOUR_MS;
    let config = actingcommand_runtime_config::UnavailableProbeConfig {
        first_interval_ms: MINUTE_MS,
        factor: 2,
        max_interval_ms: 30 * MINUTE_MS,
        attention_after_ms: HOUR_MS,
    };
    let mut pairs = FailurePairs::default();
    let first = pairs.settle(
        instance,
        TASK,
        PacedSettlement::Failed {
            decision_id: "decision-first".to_owned(),
            failure_code: actingcommand_contract::scheduled_failure_code_str(&Outcome::new(
                SharedCode::ContainedTaskPageUnknown,
            )),
            observed_at_unix_ms: failed_at,
            exempt: false,
            packages: String::new(),
            runner: None,
        },
        PacingRule {
            window_end,
            threshold: 2,
            store_task: false,
        },
        config,
    );
    assert_eq!(first, None, "a first failure sets no wait of its own");
    let told = pairs.hold_for_ladder(instance, TASK, until_unix_ms, first);
    let Some(PacedRecord::Waits(pair)) = &told else {
        panic!("the hold is said as a wait: {told:?}");
    };
    assert_eq!((pair.in_a_row, pair.wait_end()), (1, until_unix_ms));
    let gates = FailurePacingGates::new(BTreeMap::from([(
        (POLICY_INSTANCE_ALIAS.to_owned(), TASK.to_owned()),
        FailurePacingGate::of(pair),
    )]));
    for at in [failed_at + 1, window_end, until_unix_ms - 1] {
        match gates.deferral(POLICY_INSTANCE_ALIAS, TASK, at, false) {
            Some(actingcommand_policy::CandidateEligibility::Deferred {
                reason,
                next_wake_unix_ms,
            }) => {
                assert_eq!(next_wake_unix_ms, Some(until_unix_ms), "{at}");
                assert!(
                    reason.outcome.is(HostCode::InstanceTaskFailureWaiting),
                    "{at}: {reason:?}"
                );
                assert_eq!(reason.outcome.value("count"), Some(&json!(1)), "{at}");
                assert_eq!(
                    reason.outcome.value("next_eligible_unix_ms"),
                    Some(&json!(until_unix_ms)),
                    "{at}"
                );
            }
            other => panic!("held at {at}: {other:?}"),
        }
    }
    assert_eq!(
        gates.deferral(POLICY_INSTANCE_ALIAS, TASK, until_unix_ms, false),
        None,
        "free at the window's end"
    );
    assert_eq!(
        gates.deferral(POLICY_INSTANCE_ALIAS, OTHER, failed_at + 1, false),
        None,
        "the instance's other task is not held"
    );
    assert_eq!(
        gates.deferral(POLICY_INSTANCE_ALIAS_B, TASK, failed_at + 1, false),
        None,
        "nor the task on another instance"
    );

    let unladdered = pairs.settle(
        instance,
        OTHER,
        PacedSettlement::Failed {
            decision_id: "decision-other".to_owned(),
            failure_code: actingcommand_contract::scheduled_failure_code_str(&Outcome::new(
                SharedCode::ContainedTaskPageUnknown,
            )),
            observed_at_unix_ms: failed_at,
            exempt: false,
            packages: String::new(),
            runner: None,
        },
        PacingRule {
            window_end,
            threshold: 2,
            store_task: false,
        },
        config,
    );
    assert_eq!(unladdered, None, "a first failure that met no ladder");
    let unheld = pairs.pair(instance, OTHER).expect("the other pair");
    let later_end = until_unix_ms + HOUR_MS;
    let read_again = |instance_gate: LadderInstanceGate| {
        FailurePacingGates::new(BTreeMap::from([
            (
                (POLICY_INSTANCE_ALIAS.to_owned(), TASK.to_owned()),
                FailurePacingGate::of(pair),
            ),
            (
                (POLICY_INSTANCE_ALIAS.to_owned(), OTHER.to_owned()),
                FailurePacingGate::of(unheld),
            ),
        ]))
        .with_ladder_instances(BTreeMap::from([(
            POLICY_INSTANCE_ALIAS.to_owned(),
            instance_gate,
        )]))
    };
    let waits = |gates: &FailurePacingGates, at: u64| match gates.deferral(
        POLICY_INSTANCE_ALIAS,
        TASK,
        at,
        false,
    ) {
        Some(actingcommand_policy::CandidateEligibility::Deferred {
            reason,
            next_wake_unix_ms,
        }) => {
            assert!(
                reason.outcome.is(HostCode::InstanceTaskFailureWaiting),
                "{at}: {reason:?}"
            );
            (
                reason.outcome.value("next_eligible_unix_ms").cloned(),
                next_wake_unix_ms,
            )
        }
        other => panic!("held at {at}: {other:?}"),
    };
    let windowed = read_again(LadderInstanceGate {
        cooldown_until_unix_ms: later_end,
        kept_recovery_unix_ms: None,
        ladder_active: false,
    });
    assert_eq!(
        waits(&windowed, until_unix_ms),
        (Some(json!(later_end)), Some(later_end)),
        "a window in force past the hold's end"
    );
    assert_eq!(
        windowed.deferral(POLICY_INSTANCE_ALIAS, TASK, later_end, false),
        None,
        "free at that window's end"
    );
    let keeping = read_again(LadderInstanceGate {
        cooldown_until_unix_ms: until_unix_ms,
        kept_recovery_unix_ms: Some(until_unix_ms),
        ladder_active: false,
    });
    assert_eq!(
        waits(&keeping, until_unix_ms - 1),
        (Some(json!(until_unix_ms)), Some(until_unix_ms)),
        "a kept recovery not yet due"
    );
    assert_eq!(
        waits(&keeping, later_end),
        (Some(json!(until_unix_ms)), None),
        "a kept recovery past its due time: no wake of its own"
    );
    for gates in [&windowed, &keeping] {
        assert_eq!(
            gates.deferral(POLICY_INSTANCE_ALIAS, OTHER, failed_at + 1, false),
            None,
            "a pair whose failure met no ladder"
        );
    }
}

/// T8 (manual clock), fix round 1, the loop a fixed end left: the instance's window ends at the
/// task's next occurrence when the scheduled run's main package fails; its ladder is suppressed and
/// kept, and the pair's hold is that window's end. At that end the lease sweep lets the kept
/// recovery in (the device back on the page its return-home rung leads from): one ladder of the
/// run's trigger, which opens a later window. A minute on, the pair still waits, for that later
/// window's end, read again from the instance (`instance_task_failure_waiting`, `count` 1). At that
/// end the task is dispatched; its main package fails again, and its ladder starts at once from its
/// lease end as configured: nothing more suppressed or kept, and the pair waits for the window that
/// ladder opens.
#[test]
fn ladder_hold_t8_the_pair_waits_out_the_window_its_kept_recovery_opens() {
    let (replay, shown) = ladder_hold_replay(&quick_startup());
    replay.manual_clock().advance(1);
    let first_end = NEXT_DISPATCH_UNIX_MS;
    open_window(&replay, first_end);
    fail_past_entry(&replay, &shown, &replay.context);
    assert_eq!(kept(&replay), Some(first_end), "the instance keeps it");
    assert_eq!(
        replay
            .host
            .failure_pair_ladder_hold_for_test(POLICY_INSTANCE_ALIAS, TASK)
            .expect("the pair's hold"),
        Some(first_end)
    );

    show(&replay, &shown, vec![AWAY, MENU]);
    replay.tick_at(first_end);
    wait_until("the kept recovery's ladder", || {
        !replay.ladders().is_empty()
    });
    wait_for_ladders_finished(&replay.host, 1);
    assert_eq!(kept(&replay), None, "taken up");
    assert_eq!(
        replay.ladders().len(),
        1,
        "one ladder, of the run's trigger"
    );

    let in_later = first_end + MINUTE_MS;
    advance_manual_clock_to(replay.manual_clock(), in_later);
    let held = evaluate(&replay.host, in_later, 801);
    assert!(
        !dispatched(&held, TASK),
        "not in the window the kept recovery opened: {held:#?}"
    );
    let waiting = reason_of(&held, TASK, HostCode::InstanceTaskFailureWaiting)
        .unwrap_or_else(|| panic!("the pair waits for the later window's end: {held:#?}"));
    assert_eq!(waiting.value("count"), Some(&json!(1)));
    let later_end = waiting
        .value("next_eligible_unix_ms")
        .and_then(Value::as_u64)
        .expect("the later window's end");
    assert!(later_end > in_later, "{later_end}");

    let second = admit_scheduled_at(
        &replay.host,
        replay.manual_clock(),
        &replay.request,
        later_end,
        802,
    );
    fail_past_entry(&replay, &shown, &second);
    wait_until("the second run's own ladder", || {
        started_plans(&replay.host).len() == 2
    });
    let plans = started_plans(&replay.host);
    let (trigger, plan) = &plans[1];
    assert_eq!(trigger.run_id, Some(second.run_id()));
    assert_eq!(
        plan.first(),
        Some(&planned(RecoveryRung::ReturnHome, None)),
        "as configured, at once from its lease end"
    );
    assert_eq!(
        suppressions(&replay.host).len(),
        1,
        "nothing suppressed since the first run's"
    );
    assert_eq!(kept(&replay), None, "nothing kept");
    let hold = replay
        .host
        .failure_pair_ladder_hold_for_test(POLICY_INSTANCE_ALIAS, TASK)
        .expect("the pair's hold")
        .expect("the pair is kept");
    assert!(
        hold > later_end,
        "the pair waits for the window its ladder opened: {hold}"
    );
    wait_for_ladders_finished(&replay.host, 2);
    replay.close();
}

// ---- #503 LADDER-HOLD fix round 2.

/// The memory on its own: a counted failure of the pair dispatched as `decision_id`, settled at
/// `at` (the fixture's page-unknown code, not exempt).
fn counted_failure(decision_id: &str, at: u64) -> crate::failure_pacing::PacedSettlement {
    crate::failure_pacing::PacedSettlement::Failed {
        decision_id: decision_id.to_owned(),
        failure_code: actingcommand_contract::scheduled_failure_code_str(&Outcome::new(
            SharedCode::ContainedTaskPageUnknown,
        )),
        observed_at_unix_ms: at,
        exempt: false,
        packages: String::new(),
        runner: None,
    }
}

/// A scheduled run's rule in the activity window ending at `window_end` (T7's threshold).
fn in_window(window_end: u64) -> crate::failure_pacing::PacingRule {
    crate::failure_pacing::PacingRule {
        window_end,
        threshold: 2,
        store_task: false,
    }
}

/// The shipped `scheduling.unavailable_probe` (T7's): a second failure in a row waits a minute.
fn shipped_probe() -> actingcommand_runtime_config::UnavailableProbeConfig {
    actingcommand_runtime_config::UnavailableProbeConfig {
        first_interval_ms: MINUTE_MS,
        factor: 2,
        max_interval_ms: 30 * MINUTE_MS,
        attention_after_ms: HOUR_MS,
    }
}

/// The gates of the pairs of `tasks` on the policy instance `id` in `pairs`, the instance read as
/// `instance`. `id` is the one the test settled the pairs on: `instance_id` mints a new id at each
/// call.
fn read_gates(
    pairs: &crate::failure_pacing::FailurePairs,
    id: InstanceId,
    tasks: &[&str],
    instance: crate::failure_pacing::LadderInstanceGate,
) -> crate::failure_pacing::FailurePacingGates {
    crate::failure_pacing::FailurePacingGates::new(
        tasks
            .iter()
            .map(|task_id| {
                let pair = pairs
                    .pair(id, task_id)
                    .unwrap_or_else(|| panic!("the pair of {task_id}"));
                (
                    (POLICY_INSTANCE_ALIAS.to_owned(), (*task_id).to_owned()),
                    crate::failure_pacing::FailurePacingGate::of(pair),
                )
            })
            .collect(),
    )
    .with_ladder_instances(BTreeMap::from([(
        POLICY_INSTANCE_ALIAS.to_owned(),
        instance,
    )]))
}

/// The wait `gates` holds the pair of `task_id` with at `at`, which must be
/// `instance_task_failure_waiting`: its `next_eligible_unix_ms` and its wake.
fn waits_until(
    gates: &crate::failure_pacing::FailurePacingGates,
    task_id: &str,
    at: u64,
) -> (u64, Option<u64>) {
    match gates.deferral(POLICY_INSTANCE_ALIAS, task_id, at, false) {
        Some(actingcommand_policy::CandidateEligibility::Deferred {
            reason,
            next_wake_unix_ms,
        }) => {
            assert!(
                reason.outcome.is(HostCode::InstanceTaskFailureWaiting),
                "{at}: {reason:?}"
            );
            let next_eligible = reason
                .outcome
                .value("next_eligible_unix_ms")
                .and_then(Value::as_u64)
                .unwrap_or_else(|| panic!("{at}: {reason:?}"));
            (next_eligible, next_wake_unix_ms)
        }
        other => panic!("{task_id} held at {at}: {other:?}"),
    }
}

/// The wait for the ladder of the pair of `task_id` on the policy instance `id` (the one the test
/// settled it on), as the memory keeps it.
fn ladder_wait(
    pairs: &crate::failure_pacing::FailurePairs,
    id: InstanceId,
    task_id: &str,
) -> Option<u64> {
    pairs
        .pair(id, task_id)
        .map(|pair| pair.ladder_until_unix_ms)
}

/// T9 (fix round 2, the gate and the memory on their own): a pair whose failure met the ladder,
/// its fixed end passed, on an instance with no cool-down window in force and no kept recovery,
/// while a ladder holds or waits for the instance (as when the lease sweep has taken up a kept
/// recovery and its ladder's claim waits for the key, the window it opens not written yet). The
/// pair waits (`instance_task_failure_waiting`, its end the fixed one, no wake of its own: that
/// ladder's lease end wakes the driver), and before its fixed end it wakes at it; the memory does
/// not end its wait meanwhile. A pair whose failure met no ladder is not held, and once nothing
/// holds or waits for the instance the pair is free.
#[test]
fn ladder_hold_t9_a_ladder_that_holds_or_waits_for_the_instance_holds_the_pair() {
    use crate::failure_pacing::{FailurePairs, LadderInstanceGate};
    let instance = instance_id();
    let failed_at = POLICY_NOW_UNIX_MS + MINUTE_MS;
    let held_until = failed_at + 10 * MINUTE_MS;
    let window_end = POLICY_NOW_UNIX_MS + HOUR_MS;
    let mut pairs = FailurePairs::default();
    let first = pairs.settle(
        instance,
        TASK,
        counted_failure("decision-laddered", failed_at),
        in_window(window_end),
        shipped_probe(),
    );
    pairs.hold_for_ladder(instance, TASK, held_until, first);
    let unladdered = pairs.settle(
        instance,
        OTHER,
        counted_failure("decision-unladdered", failed_at),
        in_window(window_end),
        shipped_probe(),
    );
    assert_eq!(unladdered, None, "a first failure that met no ladder");

    let waiting = LadderInstanceGate {
        cooldown_until_unix_ms: 0,
        kept_recovery_unix_ms: None,
        ladder_active: true,
    };
    let past = held_until + MINUTE_MS;
    let gates = read_gates(&pairs, instance, &[TASK, OTHER], waiting);
    assert_eq!(
        waits_until(&gates, TASK, past),
        (held_until, None),
        "held while a ladder holds or waits for the instance, no wake of its own"
    );
    assert_eq!(
        waits_until(&gates, TASK, held_until - 1),
        (held_until, Some(held_until)),
        "before its fixed end it wakes at it"
    );
    assert_eq!(
        gates.deferral(POLICY_INSTANCE_ALIAS, OTHER, past, false),
        None,
        "a pair whose failure met no ladder"
    );
    pairs.end_ladder_waits(&BTreeMap::from([(instance, waiting)]), past);
    assert_eq!(
        ladder_wait(&pairs, instance, TASK),
        Some(held_until),
        "not ended while a ladder holds or waits for the instance"
    );

    let free = read_gates(
        &pairs,
        instance,
        &[TASK, OTHER],
        LadderInstanceGate::default(),
    );
    assert_eq!(
        free.deferral(POLICY_INSTANCE_ALIAS, TASK, past, false),
        None,
        "free once nothing holds or waits"
    );
}

/// T10 (fix round 2, the memory and the gate on their own; the review's case): the pair's failure
/// met the ladder, which holds it to the window's end ten minutes on. Its wait does not end while
/// anything holds it (its fixed end not passed, a window in force, a kept recovery, a ladder that
/// holds or waits for the instance) and ends for good at the first moment nothing does: a window
/// another task's ladder opens on the instance afterwards does not hold the pair. Apart, with no
/// such moment seen: the pair runs again and fails, its lease end meeting no ladder (the second
/// failure in a row). That failure's wait is the pacing's minute alone, the earlier failure's not
/// carried on, and the other task's window holds the pair no longer than that minute.
#[test]
fn ladder_hold_t10_the_wait_follows_the_latest_failure_and_ends_once_nothing_holds_it() {
    use crate::failure_pacing::{FailurePairs, LadderInstanceGate, PacedRecord};
    let instance = instance_id();
    let window_end = POLICY_NOW_UNIX_MS + DAY_MS;
    let failed_at = POLICY_NOW_UNIX_MS + MINUTE_MS;
    let held_until = failed_at + 10 * MINUTE_MS;
    let laddered = || {
        let mut pairs = FailurePairs::default();
        let first = pairs.settle(
            instance,
            TASK,
            counted_failure("decision-first", failed_at),
            in_window(window_end),
            shipped_probe(),
        );
        pairs.hold_for_ladder(instance, TASK, held_until, first);
        pairs
    };
    let free = LadderInstanceGate::default();
    let other_window = LadderInstanceGate {
        cooldown_until_unix_ms: held_until + 30 * MINUTE_MS,
        ..free
    };

    let mut pairs = laddered();
    for (gate, at) in [
        (free, held_until - 1),
        (
            LadderInstanceGate {
                cooldown_until_unix_ms: held_until + MINUTE_MS,
                ..free
            },
            held_until,
        ),
        (
            LadderInstanceGate {
                kept_recovery_unix_ms: Some(held_until),
                ..free
            },
            held_until + MINUTE_MS,
        ),
        (
            LadderInstanceGate {
                ladder_active: true,
                ..free
            },
            held_until + MINUTE_MS,
        ),
    ] {
        pairs.end_ladder_waits(&BTreeMap::from([(instance, gate)]), at);
        assert_eq!(
            ladder_wait(&pairs, instance, TASK),
            Some(held_until),
            "still held at {at}: {gate:?}"
        );
    }
    pairs.end_ladder_waits(&BTreeMap::from([(instance, free)]), held_until);
    assert_eq!(
        ladder_wait(&pairs, instance, TASK),
        Some(0),
        "ended at the first moment nothing holds it"
    );
    assert_eq!(
        read_gates(&pairs, instance, &[TASK], other_window).deferral(
            POLICY_INSTANCE_ALIAS,
            TASK,
            held_until + MINUTE_MS,
            false
        ),
        None,
        "a later window of another task's ladder holds it no more"
    );

    let mut pairs = laddered();
    let again_at = held_until + MINUTE_MS;
    let again = pairs.settle(
        instance,
        TASK,
        counted_failure("decision-again", again_at),
        in_window(window_end),
        shipped_probe(),
    );
    let Some(PacedRecord::Waits(pair)) = &again else {
        panic!("the second failure in a row waits: {again:?}");
    };
    assert_eq!(
        (pair.in_a_row, pair.ladder_until_unix_ms, pair.wait_end()),
        (2, 0, again_at + MINUTE_MS),
        "its own wait alone, the earlier failure's not carried on"
    );
    let gates = read_gates(&pairs, instance, &[TASK], other_window);
    assert_eq!(
        waits_until(&gates, TASK, again_at + 1),
        (again_at + MINUTE_MS, Some(again_at + MINUTE_MS)),
        "the pacing's minute, not the other task's window"
    );
    assert_eq!(
        gates.deferral(POLICY_INSTANCE_ALIAS, TASK, again_at + MINUTE_MS, false),
        None,
        "free at its end, the other task's window still in force"
    );
}

/// T11 (fix round 2, the memory and the gate on their own): T10 across activity windows. The pair's
/// failure met the ladder five minutes before its activity window's end, its wait running past that
/// end. With the end of its wait seen (nothing held it at its fixed end), a window another task's
/// ladder opens on the instance the next morning does not hold the pair at its first candidacy
/// there. With no such moment seen, the pair's first failure in the next activity window meets no
/// ladder: the earlier failure's wait is not carried on, nothing waits (a first failure in a row),
/// and the other task's window does not hold the pair.
#[test]
fn ladder_hold_t11_across_activity_windows_an_earlier_failures_wait_is_not_carried_on() {
    use crate::failure_pacing::{FailurePairs, LadderInstanceGate};
    let instance = instance_id();
    let first_window_end = POLICY_NOW_UNIX_MS + HOUR_MS;
    let next_window_end = first_window_end + DAY_MS;
    let failed_at = first_window_end - 5 * MINUTE_MS;
    let held_until = failed_at + 10 * MINUTE_MS;
    let next_morning = first_window_end + 12 * HOUR_MS;
    let other_window = LadderInstanceGate {
        cooldown_until_unix_ms: next_morning + 10 * MINUTE_MS,
        ..LadderInstanceGate::default()
    };
    let laddered = || {
        let mut pairs = FailurePairs::default();
        let first = pairs.settle(
            instance,
            TASK,
            counted_failure("decision-evening", failed_at),
            in_window(first_window_end),
            shipped_probe(),
        );
        pairs.hold_for_ladder(instance, TASK, held_until, first);
        pairs
    };

    let mut pairs = laddered();
    pairs.end_ladder_waits(
        &BTreeMap::from([(instance, LadderInstanceGate::default())]),
        held_until,
    );
    assert_eq!(
        ladder_wait(&pairs, instance, TASK),
        Some(0),
        "ended at its fixed end"
    );
    assert_eq!(
        read_gates(&pairs, instance, &[TASK], other_window).deferral(
            POLICY_INSTANCE_ALIAS,
            TASK,
            next_morning,
            false
        ),
        None,
        "the next morning's window of another task's ladder does not hold it"
    );

    let mut pairs = laddered();
    let again = pairs.settle(
        instance,
        TASK,
        counted_failure("decision-morning", next_morning),
        in_window(next_window_end),
        shipped_probe(),
    );
    assert_eq!(
        again, None,
        "a first failure in a row sets no wait of its own"
    );
    let pair = pairs.pair(instance, TASK).expect("the pair");
    assert_eq!(
        (pair.in_a_row, pair.ladder_until_unix_ms),
        (1, 0),
        "the evening's wait is not carried on"
    );
    assert_eq!(
        read_gates(&pairs, instance, &[TASK], other_window).deferral(
            POLICY_INSTANCE_ALIAS,
            TASK,
            next_morning + 1,
            false
        ),
        None,
        "the other task's window does not hold it"
    );
}

/// T12 (manual clock; fix round 2): the instance keeps the run's suppressed recovery; a person
/// pauses scheduling everywhere and resumes it. The kept recovery is let go once, with its record:
/// by the resume, which lets every instance's go at once, or by the lease sweep's tick under the
/// pause if the Runtime's own sweep thread came between the two (both are the contract's; which
/// one came is not asserted). Nothing is kept after the resume, and at the window's end no ladder
/// comes.
#[test]
fn ladder_hold_t12_a_resume_lets_the_kept_recovery_go() {
    let (replay, shown) = ladder_hold_replay(&quick_startup());
    replay.manual_clock().advance(1);
    let until_unix_ms = replay.now_unix_ms() + COOLDOWN_LEFT_MS;
    open_window(&replay, until_unix_ms);
    fail_past_entry(&replay, &shown, &replay.context);
    assert_eq!(kept(&replay), Some(until_unix_ms));

    let everywhere = || actingcommand_contract::SchedulingPauseScope::Global;
    let paused = pause(&replay.host, everywhere(), 5_121);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    let resumed = resume(&replay.host, everywhere(), 5_122);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    assert_eq!(kept(&replay), None, "let go by the resume at the latest");
    wait_for_suppressions(&replay.host, 2);
    assert_eq!(
        suppressions(&replay.host),
        vec![
            (RecoveryLadderSuppression::Cooldown, until_unix_ms),
            (RecoveryLadderSuppression::Cooldown, until_unix_ms),
        ],
        "the cool-down's suppression, and the drop's record, once"
    );
    replay.tick_at(until_unix_ms);
    assert!(
        started_plans(&replay.host).is_empty(),
        "the dropped recovery never comes"
    );
    assert_eq!(suppressions(&replay.host).len(), 2);
    replay.close();
}

/// T13 (manual clock; fix round 2): the instance keeps the first run's suppressed recovery, its
/// window ending ten minutes after the task's next occurrence. Every pair starts from nothing (as at
/// a catalogue's activation, the kept recovery staying), and at the occurrence the task runs on a
/// screen its entry cannot reach: it fails at its entry, a condition, and its settlement blocks the
/// instance, the block holding its own ladder, which the same window suppressed. The lease sweep's
/// next tick lets the instance's kept recovery go (the block's own recovery is the instance's),
/// once, with its record: three `cooldown` suppressions in all; the block's recovery stays held.
#[test]
fn ladder_hold_t13_an_entry_block_set_on_the_instance_lets_the_kept_recovery_go() {
    let (replay, shown) = ladder_hold_replay(&quick_startup());
    replay.manual_clock().advance(1);
    let until_unix_ms = NEXT_DISPATCH_UNIX_MS + COOLDOWN_LEFT_MS;
    open_window(&replay, until_unix_ms);
    fail_past_entry(&replay, &shown, &replay.context);
    assert_eq!(kept(&replay), Some(until_unix_ms));

    replay
        .host
        .clear_failure_pairs_for_test()
        .expect("every pair from nothing");
    let second = admit_scheduled_at(
        &replay.host,
        replay.manual_clock(),
        &replay.request,
        NEXT_DISPATCH_UNIX_MS,
        513,
    );
    show(&replay, &shown, vec![SHOP]);
    replay.fail_blocking_of(&second);
    assert!(
        crate::policy_control::entry_blocked(&replay.execution_of(second.decision_id())),
        "a failure at the entry"
    );
    let (_, _, held) = replay.block();
    assert_eq!(
        held,
        Some(until_unix_ms),
        "the block holds its own recovery"
    );
    replay.tick();
    assert_eq!(kept(&replay), None, "the block lets the kept recovery go");
    wait_for_suppressions(&replay.host, 3);
    assert_eq!(
        suppressions(&replay.host),
        vec![
            (RecoveryLadderSuppression::Cooldown, until_unix_ms),
            (RecoveryLadderSuppression::Cooldown, until_unix_ms),
            (RecoveryLadderSuppression::Cooldown, until_unix_ms),
        ],
        "two runs' suppressions, and the kept one's drop"
    );
    replay.tick();
    assert_eq!(suppressions(&replay.host).len(), 3, "let go once");
    assert_eq!(
        replay.held_until(),
        until_unix_ms,
        "the block's recovery stays held"
    );
    replay.close();
}

/// T14 (manual clock; fix round 2): the instance keeps the run's suppressed recovery; a fence takes
/// the instance. The fence lets the kept recovery go at once, as it ends any entry block (the fence
/// and its own recheck own the instance from there); no ladder of the run's trigger comes, past
/// the window's end too.
#[test]
fn ladder_hold_t14_a_fence_lets_the_kept_recovery_go_at_once() {
    let (replay, shown) = ladder_hold_replay(&quick_startup());
    replay.manual_clock().advance(1);
    let until_unix_ms = replay.now_unix_ms() + COOLDOWN_LEFT_MS;
    open_window(&replay, until_unix_ms);
    fail_past_entry(&replay, &shown, &replay.context);
    assert_eq!(kept(&replay), Some(until_unix_ms));

    replay
        .host
        .fence_instance_for_test(POLICY_INSTANCE_ALIAS)
        .expect("fence the instance");
    assert_eq!(kept(&replay), None, "the fence lets it go at once");
    replay.tick_at(until_unix_ms);
    assert!(
        replay.ladders().is_empty(),
        "no ladder of the run's trigger comes"
    );
    replay.close();
}

// ---- The owner's ruling of 12-08.

/// E1 (the settlement hook, two tasks, `escalation_threshold` 3): `TASK`, first in the order, fails
/// at its entry, no other pair having failed there. The instance is not blocked: `TASK`'s pair
/// alone waits its first interval from the settlement. Ten seconds later (the run's lease lapsed)
/// `TASK` waits `instance_entry_task_waiting` (count 1, the wait's end), neither task names
/// `instance_entry_blocked`, and `OTHER` is dispatched and admitted.
#[test]
fn entry_e1_one_failure_at_the_entry_holds_its_pair_alone_and_another_task_runs() {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&two_tasks(3))
        .expect("activate the catalog");
    let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    assert_eq!(first.task_id, TASK);
    let settled = settle_at_entry_after(&host, &clock, &first, ENTRY_RUN_MS);
    assert_settled_at_entry(&failure_of(&settled));
    assert_eq!(
        host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block"),
        None,
        "one failure at the entry blocks nothing"
    );
    let until = settled.observed_at_unix_ms + FIRST_INTERVAL_MS;
    assert_eq!(pair(&host, TASK), Some((1, 0, until, false)));

    let at = settled.observed_at_unix_ms + LEASE_LAPSED_MS;
    assert!(at < until);
    advance_manual_clock_to(&clock, at);
    host.expire_due_leases_for_test()
        .expect("end the run's lapsed lease");
    let evaluation = evaluate(&host, at, 101);
    assert!(
        dispatched(&evaluation, OTHER),
        "another task runs: {evaluation:#?}"
    );
    assert!(!dispatched(&evaluation, TASK), "{evaluation:#?}");
    for task_id in [TASK, OTHER] {
        assert_eq!(
            block_reason(&evaluation, task_id),
            None,
            "{task_id}: no block"
        );
    }
    let waiting = reason_of(&evaluation, TASK, HostCode::InstanceEntryTaskWaiting)
        .unwrap_or_else(|| panic!("the task waits: {evaluation:#?}"));
    assert_eq!(waiting.value("count"), Some(&json!(1)));
    assert_eq!(waiting.value("next_eligible_unix_ms"), Some(&json!(until)));
    let other = admit_at(&host, &clock, at, 151);
    assert_eq!(other.task_id, OTHER, "admitted on the instance");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// E2 (a) (the settlement hook, three tasks, `escalation_threshold` 3): `TASK` fails at its entry
/// and blocks nothing; while it waits, `BROKEN` is dispatched and fails at its entry too, nothing
/// let in since `TASK`'s failure: that blocks the instance, by `BROKEN`'s run. A recovery ends the
/// block; `OTHER` runs and is let in; `TASK`'s next failure at the entry blocks nothing, `BROKEN`'s
/// having come before that run was let in.
#[test]
fn entry_e2_a_another_pairs_failure_with_nothing_let_in_since_blocks_the_instance() {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&three_tasks(3))
        .expect("activate the catalog");
    let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    assert_eq!(first.task_id, TASK);
    let settled = settle_at_entry_after(&host, &clock, &first, ENTRY_RUN_MS);
    assert_eq!(
        host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block"),
        None,
        "the first pair's failure blocks nothing"
    );
    let broken = admit_at(
        &host,
        &clock,
        settled.observed_at_unix_ms + LEASE_LAPSED_MS,
        101,
    );
    assert_eq!(broken.task_id, BROKEN, "the task waits, the next one goes");
    let broken_settled = settle_at_entry_after(&host, &clock, &broken, ENTRY_RUN_MS);
    let gate = blocked_by(&host);
    assert_eq!(
        (gate.task_id.as_str(), gate.decision_id.as_str()),
        (BROKEN, broken.decision_id.as_str()),
        "a second pair's failure with nothing let in blocks the instance"
    );
    let block_end = broken_settled.observed_at_unix_ms + BLOCK_MS;
    recover_at(&host, &clock, block_end);
    let other = admit_at(&host, &clock, block_end + 1_000, 102);
    assert_eq!(
        other.task_id, OTHER,
        "both pairs wait, the healthy task runs"
    );
    let let_in = succeed(&host, &clock, &other);
    let again = admit_at(
        &host,
        &clock,
        let_in.observed_at_unix_ms + LEASE_LAPSED_MS,
        103,
    );
    assert_eq!(again.task_id, TASK);
    settle_at_entry_after(&host, &clock, &again, ENTRY_RUN_MS);
    assert_eq!(
        host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block"),
        None,
        "the other pair's failure came before a run was let in: nothing blocked"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// E2 (a), late (the ruling's fix round 1, the review's M1; the settlement hook, three tasks,
/// `escalation_threshold` 3, `scheduling.unavailable_probe`'s first and longest interval two hours,
/// so `TASK` still waits when `BROKEN` runs, and the shipped `attention_after_ms`, an hour):
/// `TASK` fails at its entry and blocks nothing, and nothing is let in after it. `BROKEN` is
/// dispatched and fails at its entry `attention_after_ms` after `TASK`'s failure: another pair's
/// failure within the threshold with nothing let in since, so the instance is blocked, by
/// `BROKEN`'s run. A millisecond later (on another root) it blocks nothing: `TASK`'s failure is
/// too old to say anything of the instance, and `BROKEN`'s pair alone waits its interval.
#[test]
fn entry_e2_a_late_another_pairs_failure_past_the_attention_threshold_blocks_nothing() {
    for (late_ms, blocks) in [(0_u64, true), (1, false)] {
        let root = TempDir::new().expect("tempdir");
        let (host, clock) = start(
            &root,
            instance_id(),
            POLICY_NOW_UNIX_MS,
            paced_between(PACED_MS, PACED_MS, json!({})).manifest,
        );
        host.activate_policy_catalog(&three_tasks(3))
            .expect("activate the catalog");
        let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
        assert_eq!(first.task_id, TASK);
        let settled = settle_at_entry_after(&host, &clock, &first, ENTRY_RUN_MS);
        assert_eq!(
            host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
                .expect("the instance's block"),
            None,
            "the first pair's failure blocks nothing"
        );
        let window_end = failure_of(&settled)
            .condition
            .expect("a condition")
            .expires_at_unix_ms;
        let at = settled.observed_at_unix_ms + ATTENTION_AFTER_MS - ENTRY_RUN_MS + late_ms;
        assert!(
            at < window_end && at < settled.observed_at_unix_ms + PACED_MS,
            "TASK still waits, in its window"
        );
        let broken = admit_at(&host, &clock, at, 101);
        assert_eq!(broken.task_id, BROKEN, "the task waits, the next one goes");
        let broken_settled = settle_at_entry_after(&host, &clock, &broken, ENTRY_RUN_MS);
        assert_eq!(
            broken_settled.observed_at_unix_ms - settled.observed_at_unix_ms,
            ATTENTION_AFTER_MS + late_ms,
            "how long after TASK's failure"
        );
        if blocks {
            assert_eq!(
                blocked_by(&host).decision_id,
                broken.decision_id,
                "within the threshold, nothing let in since: blocked"
            );
        } else {
            assert_eq!(
                host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
                    .expect("the instance's block"),
                None,
                "past the threshold: nothing blocked"
            );
            assert_eq!(
                pair(&host, BROKEN),
                Some((1, 0, broken_settled.observed_at_unix_ms + PACED_MS, false)),
                "its pair alone waits"
            );
        }
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close the host");
    }
}

/// E2 (a), a client's run (the ruling's fix round 1, the review's K3; the live path on a fake
/// device, manual clock, E7's scene): the task fails at its entry, blocks nothing, and its own
/// ladder recovers at the return-home rung. Ten minutes before the task's next occurrence another
/// pair fails at its entry (seeded, [`witness`]); then a client's run leaves `away` for `menu` and
/// succeeds, or (the control) nothing runs. At the occurrence the task's run fails at its entry
/// again, the instance's cool-down window holding its ladder. After the client's run it blocks
/// nothing (a run was let in after the other pair's failure, which then says nothing of the
/// instance) and the instance keeps the suppressed recovery; with nothing run between, the other
/// pair's failure ten minutes before blocks the instance, by that run, the block holding the
/// recovery. Either way the client's run counts nothing against the task.
#[test]
fn entry_e2_a_client_a_clients_run_after_another_pairs_failure_leaves_nothing_blocked() {
    for client_run in [true, false] {
        let replay = replay(&route(RETURN_HOME, "away", "menu", BACK_STEPS, None), true);
        let shown: Shown = Arc::new(std::sync::Mutex::new((0, vec![AWAY, MENU])));
        let seen = Arc::clone(&shown);
        *replay.state.pixel_script.lock().expect("pixel script") =
            Some(Arc::new(move |_: usize, inputs: usize| {
                let guard = seen.lock().expect("the shown screens");
                let (from, screens) = &*guard;
                let at = inputs.saturating_sub(*from).min(screens.len() - 1);
                vec![(0, screens[at])]
            }));
        replay.fail_at_entry();
        assert_settled_at_entry(&replay.execution());
        assert!(!replay.blocked(), "one failure at the entry blocks nothing");
        wait_for_ladders_finished(&replay.host, 1);
        assert!(!replay.blocked(), "its recovery recovered");

        advance_manual_clock_to(
            replay.manual_clock(),
            NEXT_DISPATCH_UNIX_MS - 10 * MINUTE_MS,
        );
        witness(&replay.host);
        if client_run {
            show(&replay, &shown, vec![AWAY, MENU]);
            let receipt = manual_run(&replay.host, replay.root.path());
            assert!(succeeded(&receipt), "{receipt:?}");
        }
        let second = admit_scheduled_at(
            &replay.host,
            replay.manual_clock(),
            &replay.request,
            NEXT_DISPATCH_UNIX_MS,
            301,
        );
        let window_end = NEXT_DISPATCH_UNIX_MS + COOLDOWN_LEFT_MS;
        open_window(&replay, window_end);
        show(&replay, &shown, vec![AWAY, MENU]);
        replay.fail_at_entry_of(&second);
        assert_settled_at_entry(&replay.execution_of(second.decision_id()));
        if client_run {
            assert!(
                !replay.blocked(),
                "a client's run let in after the other pair's failure: nothing blocked"
            );
            assert_eq!(
                kept(&replay),
                Some(window_end),
                "the instance keeps its recovery"
            );
        } else {
            let (gate, _, held) = replay.block();
            assert_eq!(
                gate.decision_id,
                second.decision_id(),
                "nothing let in since the other pair's failure: blocked"
            );
            assert_eq!(held, Some(window_end), "the block holds its recovery");
        }
        assert_eq!(
            pair(&replay.host, TASK)
                .map(|(in_a_row, against, _, set_aside)| (in_a_row, against, set_aside)),
            Some((2, 0, false)),
            "{client_run}: its second in a row, nothing against it"
        );
        replay.close();
    }
}

/// E2 (b) (the live path on a fake device, manual clock; the instance's `pack_logic` item starts
/// its climbs at the application restart and its startup package does not know `away`): the
/// scheduled run fails at its entry, no other pair having failed there, and its own ladder,
/// admitted at its lease end, is held before its first step. The settlement has come: the
/// instance is not blocked and no stretch runs. The climb goes on and ends `exhausted`: the
/// instance is blocked then, by that run's failure; one person is told, with the block's next
/// climb, which the block holds, from the application restart; the exhausted climb counts in the
/// stretch the block began.
#[test]
fn entry_e2_b_a_recovery_that_does_not_recover_blocks_the_instance_at_its_end() {
    let startup = quick_startup();
    let replay = replay_set_up(
        &Scene {
            return_home: &route(RETURN_HOME, "away", "menu", BACK_STEPS, None),
            lead: &lead(),
            registry_return_home: None,
            screens: vec![AWAY],
        },
        true,
        Setup {
            startup: Some(&startup),
            ..shipped(restart_first())
        },
    );
    let (at_check, go) = hold_next_rung_step(&replay.host);
    replay.fail_at_entry();
    assert_settled_at_entry(&replay.execution());
    at_check
        .recv_timeout(GATE_WAIT)
        .expect("the climb's holding check before its first step");
    assert!(
        !replay.blocked(),
        "settled while its own recovery climbs: one failure blocks nothing"
    );
    assert_eq!(stretch(&replay.host), None, "no block, no stretch");
    assert_eq!(
        pair(&replay.host, TASK)
            .map(|(in_a_row, against, _, set_aside)| (in_a_row, against, set_aside)),
        Some((1, 0, false))
    );
    go.send(()).expect("the climb goes on");
    drop(go);
    wait_for_ladder_end(&replay.host, POLICY_INSTANCE_ALIAS);
    assert_eq!(
        finished_ladders(&replay.host),
        vec![RecoveryLadderOutcome::Exhausted],
        "the startup package does not know away"
    );
    let (gate, told, held) = replay.block();
    assert_eq!(
        (
            gate.task_id.as_str(),
            gate.decision_id.as_str(),
            gate.failure_code.as_str()
        ),
        (TASK, replay.context.decision_id(), PAGE_UNKNOWN),
        "blocked by the run whose own recovery did not recover"
    );
    assert!(told);
    let failed = the_exhausted_recovery(&replay.host);
    assert_eq!(
        failed.value("decision_id"),
        Some(&json!(replay.context.decision_id()))
    );
    let next = failed
        .value("next_occurrence_unix_ms")
        .and_then(Value::as_u64)
        .expect("the block's next climb");
    assert_eq!(held, Some(next), "the block holds its next climb");
    assert_eq!(
        replay.restarts(),
        Some(true),
        "from the application restart"
    );
    assert_eq!(
        replay.climbs().0,
        1,
        "the exhausted climb counts in the stretch the block began"
    );
    replay.close();
}

/// E3 (manual clock): the instance's cool-down window ends ten minutes after the task's next
/// occurrence when the scheduled run fails at its entry, no other pair having failed there. Its
/// ladder is suppressed by the window and kept with the instance (#503 LADDER-HOLD); the instance
/// is not blocked, and the pair's own wait is its first interval. At the task's next occurrence,
/// long past that interval, the task still waits `instance_entry_task_waiting` (count 1) until the
/// window's end: at least for the window its failure met the ladder in.
#[test]
fn entry_e3_the_pair_waits_at_least_for_the_cooldown_window_its_failure_met() {
    let replay = replay(&route(RETURN_HOME, "away", "menu", BACK_STEPS, None), true);
    replay.manual_clock().advance(1);
    let window_end = NEXT_DISPATCH_UNIX_MS + COOLDOWN_LEFT_MS;
    replay
        .host
        .open_recovery_cooldown_for_test(POLICY_INSTANCE_ALIAS, window_end)
        .expect("the ladder's cool-down window");
    replay.fail_at_entry();
    assert_settled_at_entry(&replay.execution());
    assert!(!replay.blocked(), "one failure at the entry blocks nothing");
    assert!(replay.ladders().is_empty(), "the window holds its ladder");
    assert_eq!(
        kept(&replay),
        Some(window_end),
        "the instance keeps its recovery"
    );
    let (in_a_row, against, until, set_aside) = pair(&replay.host, TASK).expect("its pair");
    assert_eq!((in_a_row, against, set_aside), (1, 0, false));
    assert!(
        until < NEXT_DISPATCH_UNIX_MS,
        "its own interval ends long before the next occurrence"
    );

    advance_manual_clock_to(replay.manual_clock(), NEXT_DISPATCH_UNIX_MS);
    let evaluation = evaluate(&replay.host, NEXT_DISPATCH_UNIX_MS, 300);
    assert!(!dispatched(&evaluation, TASK), "{evaluation:#?}");
    assert_eq!(block_reason(&evaluation, TASK), None);
    let waiting = reason_of(&evaluation, TASK, HostCode::InstanceEntryTaskWaiting)
        .unwrap_or_else(|| panic!("the task waits for the window: {evaluation:#?}"));
    assert_eq!(waiting.value("count"), Some(&json!(1)));
    assert_eq!(
        waiting.value("next_eligible_unix_ms"),
        Some(&json!(window_end))
    );
    replay.close();
}

/// E4 (F1 (a)'s scene under the shipped defaults, system clock): the scheduled run fails at its
/// entry with `contained_task_prerequisite_entry_unmatched`, which the shipped `exclude_codes`
/// name, no other pair having failed there. The instance is not blocked, so no ladder climbs past
/// the exclusion: none at the lease end, the block's own trigger staged for the settlement let
/// go there, none at the sweep's next tick. The pair counts the failure and waits; no one is told.
#[test]
fn entry_e4_an_excluded_code_alone_climbs_no_ladder() {
    let replay = replay_with(
        &Scene {
            return_home: &route(RETURN_HOME, "away", "menu", BACK_STEPS, None),
            lead: &route(LEAD, "shop", "done", TO_DONE, None),
            registry_return_home: None,
            screens: vec![SHOP, DONE],
        },
        false,
    );
    replay.fail_at_entry();
    assert_settled_at_entry_with(&replay.execution(), PREREQUISITE_UNMATCHED);
    assert!(!replay.blocked(), "one failure at the entry blocks nothing");
    replay.tick();
    assert!(
        replay.ladders().is_empty(),
        "no ladder past the exclusion: {:?}",
        replay.ladders()
    );
    assert!(!replay.blocked());
    assert_eq!(
        pair(&replay.host, TASK)
            .map(|(in_a_row, against, _, set_aside)| (in_a_row, against, set_aside)),
        Some((1, 0, false))
    );
    assert_no_one_told(&replay.host);
    replay.close();
}

/// E5 (the settlement hook, one task, `escalation_threshold` 3, the test host's
/// `attention_after_ms`, an hour): `TASK` fails at its entry again and again with nothing let in,
/// none of its failures blocking the instance (no other pair). Its second failure, minutes after
/// the first, tells no one; the first one settled an hour or more after the first tells a person
/// once: `instance_entry_task_failing_awaiting_person` with the task, its latest run and failure,
/// the failures in a row, how long since the first and the threshold. The instance is still not
/// blocked, and the next failure tells no one again. A scheduled run let in ends the series: the
/// next failure begins another, and an hour on a person is told again.
#[test]
fn entry_e5_a_pair_failing_for_the_attention_threshold_tells_a_person_once_per_series() {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&sources(3))
        .expect("activate the catalog");
    let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    let since = settle_at_entry_after(&host, &clock, &first, ENTRY_RUN_MS).observed_at_unix_ms;
    let (_, _, until, _) = pair(&host, TASK).expect("the pair waits");
    let second = admit_at(&host, &clock, until, 101);
    settle_at_entry_after(&host, &clock, &second, ENTRY_RUN_MS);
    assert!(
        failing_reports(&host).is_empty(),
        "minutes after the first: no one told"
    );

    let third = admit_at(&host, &clock, since + ATTENTION_AFTER_MS, 102);
    let settled = settle_at_entry_after(&host, &clock, &third, ENTRY_RUN_MS);
    let reports = failing_reports(&host);
    let [report] = reports.as_slice() else {
        panic!("one person told: {reports:#?}");
    };
    assert_eq!(report.value("task_id"), Some(&json!(TASK)));
    assert_eq!(report.value("decision_id"), Some(&json!(third.decision_id)));
    assert_eq!(report.value("failure_code"), Some(&json!(PAGE_UNKNOWN)));
    assert_eq!(report.value("count"), Some(&json!(3)));
    assert_eq!(
        report.value("elapsed_ms"),
        Some(&json!(settled.observed_at_unix_ms - since))
    );
    assert_eq!(report.value("limit_ms"), Some(&json!(ATTENTION_AFTER_MS)));
    assert_eq!(
        host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block"),
        None,
        "telling a person changes nothing"
    );
    let (_, _, until, _) = pair(&host, TASK).expect("the pair waits");
    let fourth = admit_at(&host, &clock, until, 103);
    settle_at_entry_after(&host, &clock, &fourth, ENTRY_RUN_MS);
    assert_eq!(failing_reports(&host).len(), 1, "once per series");

    host.let_run_in_for_test(POLICY_INSTANCE_ALIAS)
        .expect("a run's main package starts");
    let now = clock.sample().expect("the manual clock").unix_ms;
    let fifth = admit_at(&host, &clock, now + LEASE_LAPSED_MS, 104);
    let begun = settle_at_entry_after(&host, &clock, &fifth, ENTRY_RUN_MS).observed_at_unix_ms;
    assert_eq!(failing_reports(&host).len(), 1, "a new series begins");
    let sixth = admit_at(&host, &clock, begun + ATTENTION_AFTER_MS, 105);
    let settled = settle_at_entry_after(&host, &clock, &sixth, ENTRY_RUN_MS);
    let reports = failing_reports(&host);
    let [_, again] = reports.as_slice() else {
        panic!("told again in the new series: {reports:#?}");
    };
    assert_eq!(again.value("count"), Some(&json!(2)));
    assert_eq!(
        again.value("elapsed_ms"),
        Some(&json!(settled.observed_at_unix_ms - begun))
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// E7, the last case (the live path on a fake device, manual clock): the task alone on its
/// instance, its entry broken each time it runs (the game on `away`, which `lead` does not know),
/// its run's bound return-home package bringing the game back to `menu`. Its failure at the entry
/// blocks nothing; its own ladder, admitted at its lease end as configured, recovers at the
/// return-home rung. At its next occurrence, its wait and the window that ladder opened long past,
/// it is tried again, fails again and still blocks nothing, and its ladder again starts at the
/// return-home rung and recovers there: the application is never restarted, no stretch begins and
/// no recovery failed. Its two failures in a row, an hour apart with nothing let in, tell a person
/// once (E5), and nothing else changes.
#[test]
fn entry_e7_alone_the_task_is_tried_again_at_its_interval_blocking_and_restarting_nothing() {
    let replay = replay(&route(RETURN_HOME, "away", "menu", BACK_STEPS, None), true);
    let shown: Shown = Arc::new(std::sync::Mutex::new((0, vec![AWAY, MENU])));
    let seen = Arc::clone(&shown);
    *replay.state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(move |_: usize, inputs: usize| {
            let guard = seen.lock().expect("the shown screens");
            let (from, screens) = &*guard;
            let at = inputs.saturating_sub(*from).min(screens.len() - 1);
            vec![(0, screens[at])]
        }));
    replay.fail_at_entry();
    assert_settled_at_entry(&replay.execution());
    assert!(!replay.blocked(), "one failure at the entry blocks nothing");
    wait_for_ladders_finished(&replay.host, 1);
    assert!(!replay.blocked(), "its recovery recovered");

    let second = admit_scheduled_at(
        &replay.host,
        replay.manual_clock(),
        &replay.request,
        NEXT_DISPATCH_UNIX_MS,
        301,
    );
    show(&replay, &shown, vec![AWAY, MENU]);
    replay.fail_at_entry_of(&second);
    assert_settled_at_entry(&replay.execution_of(second.decision_id()));
    assert!(!replay.blocked(), "tried again, it still blocks nothing");
    wait_for_ladders_finished(&replay.host, 2);
    assert_eq!(
        finished_ladders(&replay.host),
        vec![
            RecoveryLadderOutcome::Recovered,
            RecoveryLadderOutcome::Recovered
        ]
    );
    let plans = started_plans(&replay.host);
    let [(first_trigger, first_plan), (second_trigger, second_plan)] = plans.as_slice() else {
        panic!("two climbs: {plans:#?}");
    };
    assert_eq!(first_trigger.run_id, Some(replay.context.run_id()));
    assert_eq!(second_trigger.run_id, Some(second.run_id()));
    for plan in [first_plan, second_plan] {
        assert_eq!(
            plan.first(),
            Some(&planned(RecoveryRung::ReturnHome, None)),
            "as configured, not from the application restart"
        );
    }
    let rungs = rung_outcomes(&all_events(&replay.host));
    assert!(
        !rungs.iter().any(|(rung, outcome, _)| {
            *rung != RecoveryRung::ReturnHome && *outcome != RecoveryRungOutcome::Skipped
        }),
        "only the return-home rung ran: {rungs:?}"
    );
    assert!(!replay.blocked());
    assert_eq!(stretch(&replay.host), None, "no block, no stretch");
    assert_eq!(
        pair(&replay.host, TASK)
            .map(|(in_a_row, against, _, set_aside)| (in_a_row, against, set_aside)),
        Some((2, 0, false)),
        "its second in a row, nothing let in, nothing against it"
    );
    assert_no_one_told(&replay.host);
    let reports = failing_reports(&replay.host);
    let [report] = reports.as_slice() else {
        panic!("one person told of the series: {reports:#?}");
    };
    assert_eq!(report.value("count"), Some(&json!(2)));
    assert_eq!(report.value("limit_ms"), Some(&json!(ATTENTION_AFTER_MS)));
    replay.close();
}

// ---- SETASIDE-KEEP.

/// SETASIDE-KEEP: the rule of game B's root, its package's id (the second instance's game).
pub(super) const PLACED_B: &str = "fixture.placed-b";
/// SETASIDE-KEEP: game B and its server.
const GAME_SK: &str = "fixture-game-sk";
const SERVER_SK: &str = "fixture-server-sk";
/// SETASIDE-KEEP (SK1): game A's second rule, of `PLACED`'s package too, whose failures at the
/// entry are kept beside `PLACED`'s, as two tasks of one package kept failing on one instance in
/// the case the ruling names (fix round 1, the review's S4: a rule of game A's list, no longer a
/// pair no catalogue task names).
const PLACED_TWICE: &str = "fixture.placed-twice";
/// SETASIDE-KEEP fix round 1 (SK1, the review's S4): the device group of [`TwoGames`]'s two
/// bound instances.
const DEVICE_SK: &str = "device.sk";
/// SETASIDE-KEEP (SK3): a content hash of the main package (twelve hex digits), as a placement of
/// a mended package gives it.
const MENDED: &str = "0123456789ab";

/// SETASIDE-KEEP: game `game`'s root below `packs` holding the rules `schedule` gives, on
/// `server`, all of its one package `package`, whose control file's modification time is the fixed
/// instant's: that control file.
fn place_one_rule(
    packs: &Path,
    game: &str,
    server: &str,
    package: &str,
    schedule: &Value,
) -> PathBuf {
    let root = packs.join(game);
    super::gate_rl1b::write_json(
        &root.join("bundle.json"),
        &super::gate_rl1b::bundle(game, server, &[package]),
    );
    super::gate_rl1b::write_json(&root.join("schedule.json"), schedule);
    super::gate_442_rem1::write_package(&root.join(package), package, None, None);
    let control = root.join(package).join("control.json");
    touch(&control, 0);
    control
}

/// SETASIDE-KEEP: the production shape the ruling names (P4's fixture with a root for each game):
/// a composer-mode host whose two instances run two different games, on a manual clock, one fake
/// instance each. The policy instance plays game A, whose root holds `PLACED` and `PLACED_TWICE`,
/// two rules of the one package `PLACED`; the second instance plays game B, whose root holds
/// `PLACED_B` and its package (no pool, profiles of its own, as `gate_rl1b`'s game B). Fix round 1
/// (the review's S4): the two are members of one device (the device group `DEVICE_SK`, keyed by
/// the smaller id). No instance stands beside them that no binding names: the host holds the
/// registered aliases to the configured identities (`policy_instance_metadata_untrusted`), so the
/// check's release of an instance whose game it cannot tell is not reached from a running host.
pub(super) struct TwoGames {
    pub(super) host: RuntimeHost,
    clock: Arc<ManualRuntimeClock>,
    facts: EvaluationFacts,
    control_a: PathBuf,
    control_b: PathBuf,
    _packs: TempDir,
    _state: TempDir,
}

impl TwoGames {
    pub(super) fn start() -> Self {
        let packs = TempDir::new().expect("standard-pack root");
        let control_a = place_one_rule(
            packs.path(),
            super::gate_rl1b::GAME_A,
            super::gate_rl1b::SERVER_A,
            PLACED,
            &super::gate_rl1b::schedule_a(&[(PLACED, PLACED, 100), (PLACED_TWICE, PLACED, 90)]),
        );
        let control_b = place_one_rule(
            packs.path(),
            GAME_SK,
            SERVER_SK,
            PLACED_B,
            &json!({
                "schema_version": "actingcommand.schedule.v1",
                "requires": [],
                "rules": [super::gate_rl1b::rule(PLACED_B, PLACED_B, 100, None)],
                "pools": [],
                "activity": super::gate_rl1b::profiles("-b", None),
                "timeline": [],
                "held": []
            }),
        );
        let mut facts = policy_facts();
        facts.outcomes.clear();
        facts.instances = [
            (
                POLICY_INSTANCE_ALIAS,
                super::gate_rl1b::GAME_A,
                super::gate_rl1b::SERVER_A,
            ),
            (POLICY_INSTANCE_ALIAS_B, GAME_SK, SERVER_SK),
        ]
        .into_iter()
        .map(|(alias, game_id, server_id)| InstanceSnapshot {
            instance_id: alias.to_owned(),
            server_id: server_id.to_owned(),
            game_id: game_id.to_owned(),
            host_id: "fixture-host-a".to_owned(),
            available: true,
            capability_operation_ids: vec![
                actingcommand_policy::STANDARD_PACK_OPERATION_ID.to_owned(),
            ],
            preferred_task_ids: Vec::new(),
        })
        .collect();
        let state = TempDir::new().expect("state root");
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let (member_a, member_b) = (instance_id(), instance_id());
        let device = member_a.min(member_b);
        let host = RuntimeHost::start(
            config(&state)
                .with_policy_inputs(PolicyInputSnapshot::new(facts.clone(), policy_resources()))
                .with_runtime_clock(clock.clone())
                .with_standard_packs_root(Some(packs.path().to_owned()))
                .with_standard_pack_schedule(true)
                .with_device_keys(BTreeMap::from([(member_a, device), (member_b, device)]))
                .with_device_group_names(BTreeMap::from([
                    (POLICY_INSTANCE_ALIAS.to_owned(), DEVICE_SK.to_owned()),
                    (POLICY_INSTANCE_ALIAS_B.to_owned(), DEVICE_SK.to_owned()),
                ])),
            Arc::new(FakeProvider::from_entries([
                (
                    POLICY_INSTANCE_ALIAS.to_owned(),
                    member_a,
                    Arc::new(FakeState::default()),
                ),
                (
                    POLICY_INSTANCE_ALIAS_B.to_owned(),
                    member_b,
                    Arc::new(FakeState::default()),
                ),
            ])),
        )
        .expect("start the composer-mode host");
        Self {
            host,
            clock,
            facts,
            control_a,
            control_b,
            _packs: packs,
            _state: state,
        }
    }

    /// One policy cycle with the monotonic clock at `checks` check intervals (the shipped
    /// `standard_packs.check_interval_ms`, a minute): its workbench check runs first.
    pub(super) fn check(&self, checks: u64) {
        self.clock.set_unix_ms(POLICY_NOW_UNIX_MS);
        self.clock.set_monotonic_ms(checks * MINUTE_MS);
        self.host
            .capacity_sampler_for_test()
            .expect("capacity owner")()
        .expect("capacity sample");
        self.host
            .evaluate_policy_cycle_with_test_inputs(
                &self.facts,
                &super::gate_rl1b::resources(&[super::gate_rl1b::POOL_A]),
                EvaluationTime {
                    unix_ms: POLICY_NOW_UNIX_MS,
                    monotonic_ms: POLICY_NOW_UNIX_MS,
                },
                7,
                PolicyTrigger::Recovery,
            )
            .unwrap_or_else(|error| panic!("check {checks}: {error}"));
    }

    /// Game A's package placed again as it was: its bytes the same, its control file's
    /// modification time `seconds` after the fixed instant (`place` writes a package's directory
    /// anew).
    pub(super) fn place_a_again(&self, seconds: u64) {
        touch(&self.control_a, seconds);
    }

    /// Game B's package placed again as it was ([`Self::place_a_again`]).
    pub(super) fn place_b_again(&self, seconds: u64) {
        touch(&self.control_b, seconds);
    }

    /// The catalogue activations in the ledger.
    pub(super) fn activations(&self) -> usize {
        self.host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::CatalogActivated),
                ..EventQuery::default()
            })
            .expect("the ledger's activations")
            .len()
    }

    pub(super) fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close the composer-mode host");
    }
}

/// SK1 (the ruling's assertion 1 and the release of its 2; [`TwoGames`], two members of one
/// device that run two games): after the first check (it activates the first catalogue) the pairs
/// of game A's two rules of one package on its member and one of game B's are set aside (seeded:
/// one failure against each under a threshold of 1), as the case the ruling names left two tasks
/// of one package on the broken member; the next check, nothing changed, leaves them. Game B's
/// package placed again: the check after releases game B's pair (no count in a row, no wait, not
/// set aside; the failure against it kept) and leaves game A's two set aside as they were. Game
/// A's placed again: the check after releases game A's two as well. No check activates a
/// catalogue: the marks release the pairs. The game's half of the ruling's assertion 5 (an
/// instance whose game the check cannot tell) is not written: see [`TwoGames`].
#[test]
fn entry_sk1_another_games_placement_leaves_a_set_aside_pair_and_its_own_games_releases_it() {
    let games = TwoGames::start();
    games.check(0);
    let of_a = [PLACED, PLACED_TWICE];
    for task_id in of_a {
        games
            .host
            .seed_entry_pair_for_test(
                POLICY_INSTANCE_ALIAS,
                task_id,
                (1, POLICY_NOW_UNIX_MS, 0, true),
            )
            .expect("set game A's pair aside");
    }
    games
        .host
        .seed_entry_pair_for_test(
            POLICY_INSTANCE_ALIAS_B,
            PLACED_B,
            (1, POLICY_NOW_UNIX_MS, 0, true),
        )
        .expect("set game B's pair aside");
    let pair_of = |alias: &str, task_id: &str| {
        games
            .host
            .entry_pair_for_test(alias, task_id)
            .expect("the pair")
    };
    let aside = Some((1, 1, 0, true));
    let released = Some((0, 1, 0, false));
    games.check(1);
    for task_id in of_a {
        assert_eq!(
            pair_of(POLICY_INSTANCE_ALIAS, task_id),
            aside,
            "{task_id}: nothing changed"
        );
    }
    assert_eq!(
        pair_of(POLICY_INSTANCE_ALIAS_B, PLACED_B),
        aside,
        "game B's: nothing changed"
    );
    let activated = games.activations();

    games.place_b_again(10);
    games.check(2);
    for task_id in of_a {
        assert_eq!(
            pair_of(POLICY_INSTANCE_ALIAS, task_id),
            aside,
            "{task_id}: another game's placement leaves it set aside, as it was"
        );
    }
    assert_eq!(
        pair_of(POLICY_INSTANCE_ALIAS_B, PLACED_B),
        released,
        "its own game's placement releases it, the failure against it kept"
    );

    games.place_a_again(10);
    games.check(3);
    for task_id in of_a {
        assert_eq!(
            pair_of(POLICY_INSTANCE_ALIAS, task_id),
            released,
            "{task_id}: its own game's placement releases it, the failure against it kept"
        );
    }
    assert_eq!(pair_of(POLICY_INSTANCE_ALIAS_B, PLACED_B), released);
    assert_eq!(
        games.activations(),
        activated,
        "no check activated a catalogue: the marks released the pairs"
    );
    games.close();
}

/// SETASIDE-KEEP (the settlement hook, [`two_tasks`] under a threshold of 1): `TASK` fails at its
/// entry, blocking nothing (E1); `OTHER` is dispatched while it waits and succeeds, a scheduled run
/// let in; `TASK`, its wait ended by that run, fails at its entry again, the first failure against
/// it: set aside until its window's end, a person told once, the instance never blocked. That
/// failure's execution record.
fn set_aside_alone(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
) -> actingcommand_contract::PolicyExecutionEventData {
    let (first, _) = admit(host, POLICY_NOW_UNIX_MS, 100, true);
    assert_eq!(first.task_id, TASK);
    let failed = settle_at_entry_after(host, clock, &first, ENTRY_RUN_MS);
    let other = admit_at(
        host,
        clock,
        failed.observed_at_unix_ms + LEASE_LAPSED_MS,
        101,
    );
    assert_eq!(
        other.task_id, OTHER,
        "the healthy task runs while the pair waits"
    );
    let let_in = succeed(host, clock, &other);
    let second = admit_at(
        host,
        clock,
        let_in.observed_at_unix_ms + LEASE_LAPSED_MS,
        102,
    );
    assert_eq!(second.task_id, TASK, "the run let in ended its wait");
    let settled = settle_at_entry_after(host, clock, &second, ENTRY_RUN_MS);
    assert_settled_at_entry(&failure_of(&settled));
    assert_eq!(
        pair(host, TASK),
        Some((1, 1, settled.observed_at_unix_ms + FIRST_INTERVAL_MS, true)),
        "set aside at its first failure against it"
    );
    assert_eq!(set_aside_reports(host).len(), 1, "a person told once");
    assert_eq!(
        host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block"),
        None,
        "never blocked"
    );
    settled
}

/// SETASIDE-KEEP (the settlement hook, [`two_tasks`] under a threshold of 2: a broken pair and a
/// healthy one on one instance, SK7's case): `TASK` alone fails at its entry three times, each time
/// blocking nothing (no other pair failed there), `OTHER` dispatched while it waits and succeeding
/// before the second and the third. The second counts once against it, the third twice, which
/// reaches the threshold: set aside until its window's end. The instance is never blocked. The
/// third failure's execution record.
fn set_aside_at_two(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
) -> actingcommand_contract::PolicyExecutionEventData {
    let (first, _) = admit(host, POLICY_NOW_UNIX_MS, 100, true);
    assert_eq!(first.task_id, TASK);
    let mut settled = settle_at_entry_after(host, clock, &first, ENTRY_RUN_MS);
    for (against, seed) in [(1_u32, 101), (2, 103)] {
        assert_eq!(
            host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
                .expect("the instance's block"),
            None,
            "{against}: the lone pair's failure blocks nothing"
        );
        let other = admit_at(
            host,
            clock,
            settled.observed_at_unix_ms + LEASE_LAPSED_MS,
            seed,
        );
        assert_eq!(
            other.task_id, OTHER,
            "{against}: the healthy task runs while the pair waits"
        );
        let let_in = succeed(host, clock, &other);
        let next = admit_at(
            host,
            clock,
            let_in.observed_at_unix_ms + LEASE_LAPSED_MS,
            seed + 1,
        );
        assert_eq!(
            next.task_id, TASK,
            "{against}: the run let in ended its wait"
        );
        settled = settle_at_entry_after(host, clock, &next, ENTRY_RUN_MS);
        assert_settled_at_entry(&failure_of(&settled));
        let (in_a_row, counted, _, set_aside) = pair(host, TASK).expect("the pair");
        assert_eq!(
            (in_a_row, counted, set_aside),
            (1, against, against == 2),
            "{against}"
        );
    }
    assert_eq!(
        host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block"),
        None,
        "never blocked"
    );
    settled
}

/// SK2 (SETASIDE-KEEP fix round 1, the coordinator's correction of K3 (b), its test 1; the
/// settlement hook, [`two_tasks`] under a threshold of 2): `TASK` set aside
/// ([`set_aside_at_two`]), a person told once, then released as a catalogue that binds it anew or
/// a placement of its game releases it (the test seam that calls the release both share): no
/// count in a row, no wait, not set aside, the two failures against it kept. Dispatched at once,
/// it fails at its entry with the same packages, no scheduled run let in since the release: not
/// set aside, it waits its first interval, nothing more counts against it, nobody is told again
/// and the instance is not blocked. `OTHER` is dispatched while it waits and succeeds, a scheduled
/// run let in; `TASK`, its wait ended by that run, fails at its entry again with the same
/// packages: set aside at once, the count against it going on to three, and a person is told
/// again, the report naming that run. An hour later it waits `instance_entry_task_set_aside`.
#[test]
fn entry_sk2_released_a_failure_with_nothing_let_in_since_waits_and_one_after_a_run_let_in_sets_it_aside()
 {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&two_tasks(2))
        .expect("activate the catalog");
    let set_aside = set_aside_at_two(&host, &clock);
    let window_end = failure_of(&set_aside)
        .condition
        .expect("a condition")
        .expires_at_unix_ms;
    assert_eq!(set_aside_reports(&host).len(), 1, "a person told once");
    host.release_entry_pairs_for_test(POLICY_INSTANCE_ALIAS)
        .expect("release the instance's pairs");
    assert_eq!(
        pair(&host, TASK),
        Some((0, 2, 0, false)),
        "released, the failures against it kept"
    );
    let at = set_aside.observed_at_unix_ms + LEASE_LAPSED_MS;
    assert!(at < set_aside.observed_at_unix_ms + FIRST_INTERVAL_MS && at < window_end);
    let again = admit_at(&host, &clock, at, 105);
    assert_eq!(again.task_id, TASK, "dispatched at once");
    let held = settle_at_entry_after(&host, &clock, &again, ENTRY_RUN_MS);
    assert_settled_at_entry(&failure_of(&held));
    assert_eq!(
        pair(&host, TASK),
        Some((1, 2, held.observed_at_unix_ms + FIRST_INTERVAL_MS, false)),
        "nothing let in since the release: it waits its first interval, nothing more against it"
    );
    assert_eq!(set_aside_reports(&host).len(), 1, "nobody told again");
    assert_eq!(
        host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block"),
        None,
        "the instance is not blocked"
    );

    let other = admit_at(
        &host,
        &clock,
        held.observed_at_unix_ms + LEASE_LAPSED_MS,
        106,
    );
    assert_eq!(
        other.task_id, OTHER,
        "the healthy task runs while the pair waits"
    );
    let let_in = succeed(&host, &clock, &other);
    let last = admit_at(
        &host,
        &clock,
        let_in.observed_at_unix_ms + LEASE_LAPSED_MS,
        107,
    );
    assert_eq!(last.task_id, TASK, "the run let in ended its wait");
    let settled = settle_at_entry_after(&host, &clock, &last, ENTRY_RUN_MS);
    assert_settled_at_entry(&failure_of(&settled));
    assert_eq!(
        pair(&host, TASK),
        Some((1, 3, settled.observed_at_unix_ms + FIRST_INTERVAL_MS, true)),
        "a run let in since the release: set aside at once, the count against it going on"
    );
    let reports = set_aside_reports(&host);
    let [_, report] = reports.as_slice() else {
        panic!("a person told again: {reports:#?}");
    };
    assert_eq!(report.value("task_id"), Some(&json!(TASK)));
    assert_eq!(report.value("decision_id"), Some(&json!(last.decision_id)));
    assert_eq!(report.value("count"), Some(&json!(3)));
    assert_eq!(report.value("limit_count"), Some(&json!(2)));
    assert_eq!(report.value("window_end_unix_ms"), Some(&json!(window_end)));
    let later = settled.observed_at_unix_ms + HOUR_MS;
    assert!(later < window_end);
    advance_manual_clock_to(&clock, later);
    let evaluation = evaluate(&host, later, 200);
    assert!(!dispatched(&evaluation, TASK), "{evaluation:#?}");
    assert!(
        reason_of(&evaluation, TASK, HostCode::InstanceEntryTaskSetAside).is_some(),
        "the task is set aside: {evaluation:#?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// SK3 (the ruling's assertion 3 after the release; K3): `TASK` set aside ([`set_aside_alone`])
/// and released as SK2's; dispatched at once, it fails at its entry with its main package measured
/// anew (another content hash, as a placement of a mended package gives it): its other packages
/// count from one, nothing against it, not set aside, nobody told again.
#[test]
fn entry_sk3_released_its_next_failure_with_other_packages_counts_from_one() {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&two_tasks(1))
        .expect("activate the catalog");
    let set_aside = set_aside_alone(&host, &clock);
    host.release_entry_pairs_for_test(POLICY_INSTANCE_ALIAS)
        .expect("release the instance's pairs");
    let again = admit_at(
        &host,
        &clock,
        set_aside.observed_at_unix_ms + LEASE_LAPSED_MS,
        103,
    );
    assert_eq!(again.task_id, TASK, "dispatched at once");
    clock.advance(ENTRY_RUN_MS);
    host.settle_next_policy_run_at_entry_for_test()
        .expect("arm the settlement");
    let settled = host
        .record_policy_dispatch_outcome(&again.decision_id, &at_entry_measured(&again, MENDED))
        .expect("the settlement");
    assert_settled_at_entry(&failure_of(&settled));
    assert_eq!(
        pair(&host, TASK),
        Some((1, 0, settled.observed_at_unix_ms + FIRST_INTERVAL_MS, false)),
        "other packages: its first in a row, nothing against it"
    );
    assert_eq!(set_aside_reports(&host).len(), 1, "nobody told again");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// SK4 (the ruling's assertion 4; entry M7 is its case of a task bound anew): `TASK` set aside
/// ([`set_aside_alone`]). A catalogue that binds both tasks as before (version 2 of the same
/// rules) keeps the pair as it was, still set aside: an hour later `TASK` waits
/// `instance_entry_task_set_aside`. A catalogue that holds `TASK` no more (version 3, its id
/// another) drops the pair.
#[test]
fn entry_sk4_a_catalogue_binding_the_task_as_before_keeps_it_set_aside_and_one_without_it_drops_it()
{
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&two_tasks(1))
        .expect("activate the catalog");
    let set_aside = set_aside_alone(&host, &clock);
    let kept = pair(&host, TASK);
    host.activate_policy_catalog(&two_tasks_at(2, 1))
        .expect("activate the same bindings again");
    assert_eq!(
        pair(&host, TASK),
        kept,
        "the same binding keeps it as it was"
    );
    let later = set_aside.observed_at_unix_ms + HOUR_MS;
    advance_manual_clock_to(&clock, later);
    let evaluation = evaluate(&host, later, 200);
    assert!(!dispatched(&evaluation, TASK), "{evaluation:#?}");
    assert!(
        reason_of(&evaluation, TASK, HostCode::InstanceEntryTaskSetAside).is_some(),
        "still set aside: {evaluation:#?}"
    );

    let mut without = two_tasks_at(3, 1);
    let mut tasks: Value = serde_json::from_slice(&without.tasks.bytes).expect("the task fixture");
    tasks["tasks"][0]["id"] = json!("fixture.observe-renamed");
    without.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("the task bytes");
    host.activate_policy_catalog(&without)
        .expect("activate a catalogue without the task");
    assert_eq!(pair(&host, TASK), None, "its task is gone: the pair goes");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// SK5 (the ruling's assertion 5, the binding's half): under [`two_tasks`], which holds no
/// `BROKEN`, a pair of `BROKEN` is set aside (seeded: one failure against it). A catalogue that
/// holds `BROKEN` (version 2, [`three_tasks`]) is activated: what the task was bound to before
/// cannot be told, so the pair is released, the failure against it kept.
#[test]
fn entry_sk5_a_pair_whose_binding_before_cannot_be_told_is_released_its_evidence_kept() {
    let root = TempDir::new().expect("tempdir");
    let (host, _clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&two_tasks(1))
        .expect("activate the catalog");
    host.seed_entry_pair_for_test(POLICY_INSTANCE_ALIAS, BROKEN, (1, 0, 0, true))
        .expect("set the pair aside");
    assert_eq!(pair(&host, BROKEN), Some((1, 1, 0, true)));
    host.activate_policy_catalog(&three_tasks_at(2, 1))
        .expect("activate the catalogue that holds the task");
    assert_eq!(
        pair(&host, BROKEN),
        Some((0, 1, 0, false)),
        "released, the failure against it kept"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// SK7 (the ruling's assertion 7, the case the study found untested; the settlement hook,
/// [`two_tasks`] under a threshold of 2): `TASK` alone fails at its entry three times, each time
/// blocking nothing (no other pair failed there), `OTHER` dispatched while it waits and succeeding
/// before the second and the third. The second counts once against it, the third twice, which
/// reaches the threshold: set aside until its window's end, a person told once (`count` 2,
/// `limit_count` 2, the window's end). The instance is never blocked. An hour later `TASK` waits
/// `instance_entry_task_set_aside` and `OTHER` is dispatched.
#[test]
fn entry_sk7_a_lone_pair_failing_while_healthy_runs_get_in_is_set_aside_at_its_threshold() {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&two_tasks(2))
        .expect("activate the catalog");
    let (first, _) = admit(&host, POLICY_NOW_UNIX_MS, 100, true);
    assert_eq!(first.task_id, TASK);
    let mut settled = settle_at_entry_after(&host, &clock, &first, ENTRY_RUN_MS);
    let window_end = failure_of(&settled)
        .condition
        .expect("a condition")
        .expires_at_unix_ms;
    for (against, seed) in [(1_u32, 101), (2, 103)] {
        assert_eq!(
            host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
                .expect("the instance's block"),
            None,
            "{against}: the lone pair's failure blocks nothing"
        );
        let other = admit_at(
            &host,
            &clock,
            settled.observed_at_unix_ms + LEASE_LAPSED_MS,
            seed,
        );
        assert_eq!(
            other.task_id, OTHER,
            "{against}: the healthy task runs while the pair waits"
        );
        let let_in = succeed(&host, &clock, &other);
        let next = admit_at(
            &host,
            &clock,
            let_in.observed_at_unix_ms + LEASE_LAPSED_MS,
            seed + 1,
        );
        assert_eq!(
            next.task_id, TASK,
            "{against}: the run let in ended its wait"
        );
        settled = settle_at_entry_after(&host, &clock, &next, ENTRY_RUN_MS);
        assert_settled_at_entry(&failure_of(&settled));
        let (in_a_row, counted, _, set_aside) = pair(&host, TASK).expect("the pair");
        assert_eq!(
            (in_a_row, counted, set_aside),
            (1, against, against == 2),
            "{against}"
        );
    }
    assert_eq!(
        host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block"),
        None,
        "never blocked"
    );
    let reports = set_aside_reports(&host);
    let [report] = reports.as_slice() else {
        panic!("one person told: {reports:#?}");
    };
    assert_eq!(report.value("task_id"), Some(&json!(TASK)));
    assert_eq!(report.value("count"), Some(&json!(2)));
    assert_eq!(report.value("limit_count"), Some(&json!(2)));
    assert_eq!(report.value("window_end_unix_ms"), Some(&json!(window_end)));
    let later = settled.observed_at_unix_ms + HOUR_MS;
    assert!(later < window_end);
    advance_manual_clock_to(&clock, later);
    let evaluation = evaluate(&host, later, 200);
    assert!(!dispatched(&evaluation, TASK), "{evaluation:#?}");
    assert!(dispatched(&evaluation, OTHER), "{evaluation:#?}");
    assert!(
        reason_of(&evaluation, TASK, HostCode::InstanceEntryTaskSetAside).is_some(),
        "the task is set aside: {evaluation:#?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// SK8 (SETASIDE-KEEP fix round 1, the coordinator's correction of K3 (b), its test 2; SK2's
/// case): `TASK` set aside ([`set_aside_at_two`]). `OTHER` is dispatched (`TASK` set aside) and,
/// while it runs, `TASK` is released (the test seam); `OTHER` succeeds, a scheduled run let in
/// after the release. `TASK`, dispatched once `OTHER`'s lease has lapsed, fails at its entry with
/// the same packages: the way was open at its first failure after the release, so it is set aside
/// at once, the count against it going on to three, and a person is told again, the report naming
/// that run.
#[test]
fn entry_sk8_released_a_run_let_in_before_its_next_failure_sets_it_aside_at_that_failure() {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS, None);
    host.activate_policy_catalog(&two_tasks(2))
        .expect("activate the catalog");
    let set_aside = set_aside_at_two(&host, &clock);
    let window_end = failure_of(&set_aside)
        .condition
        .expect("a condition")
        .expires_at_unix_ms;
    let other = admit_at(
        &host,
        &clock,
        set_aside.observed_at_unix_ms + LEASE_LAPSED_MS,
        105,
    );
    assert_eq!(
        other.task_id, OTHER,
        "the task set aside, the healthy one runs"
    );
    host.release_entry_pairs_for_test(POLICY_INSTANCE_ALIAS)
        .expect("release the instance's pairs");
    assert_eq!(
        pair(&host, TASK),
        Some((0, 2, 0, false)),
        "released while the healthy task runs, the failures against it kept"
    );
    let let_in = succeed(&host, &clock, &other);
    let again = admit_at(
        &host,
        &clock,
        let_in.observed_at_unix_ms + LEASE_LAPSED_MS,
        106,
    );
    assert_eq!(again.task_id, TASK, "released, it is dispatched");
    let settled = settle_at_entry_after(&host, &clock, &again, ENTRY_RUN_MS);
    assert_settled_at_entry(&failure_of(&settled));
    assert_eq!(
        pair(&host, TASK),
        Some((1, 3, settled.observed_at_unix_ms + FIRST_INTERVAL_MS, true)),
        "a run let in since the release: set aside at its first failure after it"
    );
    let reports = set_aside_reports(&host);
    let [_, report] = reports.as_slice() else {
        panic!("a person told again: {reports:#?}");
    };
    assert_eq!(report.value("task_id"), Some(&json!(TASK)));
    assert_eq!(report.value("decision_id"), Some(&json!(again.decision_id)));
    assert_eq!(report.value("count"), Some(&json!(3)));
    assert_eq!(report.value("limit_count"), Some(&json!(2)));
    assert_eq!(report.value("window_end_unix_ms"), Some(&json!(window_end)));
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// SK9 (SETASIDE-KEEP fix round 1, the coordinator's correction of K3 (a), its test 3; E3's scene,
/// manual clock): the instance's cool-down window ends ten minutes after the task's next
/// occurrence when the scheduled run fails at its entry, no other pair having failed there: its
/// ladder is suppressed and kept with the instance, and the pair waits for the window's end (E3).
/// A client's run then succeeds, which lets the kept recovery go and leaves the pair as it was.
/// The pair is released while the window lasts (the test seam a catalogue that binds the task
/// anew and a placement of its game share): its count in a row and its own wait end, its wait for
/// the window, the instance's, does not. At the task's next occurrence, long past its own
/// interval, it is not dispatched and waits `instance_entry_task_waiting` until the window's end;
/// at that end it is dispatched.
#[test]
fn entry_sk9_released_in_the_cooldown_window_its_failure_met_it_waits_for_the_windows_end() {
    let replay = replay(&route(RETURN_HOME, "away", "menu", BACK_STEPS, None), true);
    replay.manual_clock().advance(1);
    let window_end = NEXT_DISPATCH_UNIX_MS + COOLDOWN_LEFT_MS;
    open_window(&replay, window_end);
    replay.fail_at_entry();
    assert_settled_at_entry(&replay.execution());
    assert!(!replay.blocked(), "one failure at the entry blocks nothing");
    assert_eq!(
        kept(&replay),
        Some(window_end),
        "the instance keeps its recovery"
    );
    let receipt = manual_run(&replay.host, replay.root.path());
    assert!(
        succeeded(&receipt),
        "a client's run is not held: {receipt:?}"
    );
    assert_eq!(kept(&replay), None, "the success lets the kept recovery go");
    let (in_a_row, against, until, set_aside) = pair(&replay.host, TASK).expect("its pair");
    assert_eq!(
        (in_a_row, against, set_aside),
        (1, 0, false),
        "a client's run leaves the pair as it was"
    );
    assert!(
        until < NEXT_DISPATCH_UNIX_MS,
        "its own interval ends long before the next occurrence"
    );

    replay
        .host
        .release_entry_pairs_for_test(POLICY_INSTANCE_ALIAS)
        .expect("release the instance's pairs");
    assert_eq!(
        pair(&replay.host, TASK),
        Some((0, 0, 0, false)),
        "released: no count in a row, no wait of its own"
    );
    advance_manual_clock_to(replay.manual_clock(), NEXT_DISPATCH_UNIX_MS);
    let held = evaluate(&replay.host, NEXT_DISPATCH_UNIX_MS, 300);
    assert!(!dispatched(&held, TASK), "{held:#?}");
    assert_eq!(block_reason(&held, TASK), None);
    let waiting = reason_of(&held, TASK, HostCode::InstanceEntryTaskWaiting)
        .unwrap_or_else(|| panic!("released, it still waits for the window: {held:#?}"));
    assert_eq!(
        waiting.value("next_eligible_unix_ms"),
        Some(&json!(window_end))
    );

    advance_manual_clock_to(replay.manual_clock(), window_end);
    let free = evaluate(&replay.host, window_end, 301);
    assert!(
        dispatched(&free, TASK),
        "dispatched at the window's end: {free:#?}"
    );
    assert_eq!(
        reason_of(&free, TASK, HostCode::InstanceEntryTaskWaiting),
        None
    );
    replay.close();
}

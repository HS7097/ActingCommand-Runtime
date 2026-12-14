// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #511 HOSTDESK-HELD: a placement held only by a busy process (a run of the vendor's
//! command line) waits for it, until a third of its bound has passed (fix round 1), on
//! HOSTDESK-3's fake desktop system (`gate_511_hostdesk3`), whose clock moves only while the
//! placement waits and whose processes may exit, or (fix round 1) start, by themselves at a time on
//! it. An emulator's process holds a placement at once; after a wait, a quiet table is acted on
//! only when the next listing is quiet too; within the spacing nothing is waited for. Neutral
//! names; nothing of this machine is read, started or ended.

use super::gate_511_hostdesk1::{BACKGROUND, DEFAULT, EMULATOR, HOST};
use super::gate_511_hostdesk3::{BUSY, FIRST_STARTED, Fake, WAIT};
use crate::desktop::HostPlacementReport;
use actingcommand_contract::EmulatorHostPlacementHold;
use std::time::Duration;

/// When the busy process of the first test exits by itself.
const BUSY_EXITS: Duration = Duration::from_secs(3);
/// Fix round 1: the wait's last tick before a third of the bound (`WAIT / 3`, 3.33 s), when the
/// busy process of the late test exits.
const LAST_TICK: Duration = Duration::from_millis(3_250);

/// A placement held by `hold`, the host program on `Default`, `running` listed.
fn held(hold: EmulatorHostPlacementHold, running: &[&str]) -> Option<HostPlacementReport> {
    Some(HostPlacementReport::Held {
        hold,
        host_desktop: Some(DEFAULT.to_owned()),
        running: running.iter().map(|name| (*name).to_owned()).collect(),
    })
}

// The host program runs on `Default` and belongs on `background`, while the busy vendor tool runs
// and exits 3 s later, within a third of the bound: the placement waits for it, then (after one
// more quiet listing) replaces the host program as when nothing ran, the time it took counting the
// wait.
#[test]
fn hostdesk_held_a_busy_process_that_exits_within_the_bound_is_waited_for_and_the_host_replaced() {
    let fake = Fake::new()
        .host_on(Some(DEFAULT))
        .running(21, BUSY, 4, 200, None)
        .exits_at(21, BUSY_EXITS);
    let report = fake.place(BACKGROUND, true);
    let Some(HostPlacementReport::Replaced {
        process_id,
        replaced,
        elapsed,
        ..
    }) = &report
    else {
        panic!("a replacement after the wait: {report:?}");
    };
    assert_eq!((*process_id, *replaced), (FIRST_STARTED, 10));
    assert!(*elapsed >= BUSY_EXITS, "{elapsed:?}");
    assert_eq!(fake.ended(), vec![10]);
    assert_eq!(fake.started().len(), 1);
}

// The busy vendor tool never exits: the placement waits until a third of its bound has passed on
// the fake's clock (fix round 1), and is held by `busy_process`, naming where the host program
// runs and what it listed; nothing is opened, ended or started.
#[test]
fn hostdesk_held_a_busy_process_that_outlasts_the_bound_holds_the_placement_at_the_bound() {
    let fake = Fake::new()
        .host_on(Some(DEFAULT))
        .running(21, BUSY, 4, 200, None);
    assert_eq!(
        fake.place(BACKGROUND, true),
        held(EmulatorHostPlacementHold::BusyProcess, &[HOST, BUSY])
    );
    assert_eq!(fake.clock(), WAIT / 3);
    assert!(fake.untouched());
}

// An emulator's process runs beside the busy vendor tool: the placement is held by
// `emulator_running` at once, the clock not moved, nothing opened, ended or started.
#[test]
fn hostdesk_held_an_emulator_holds_the_placement_at_once_without_a_wait() {
    let fake = Fake::new()
        .host_on(Some(DEFAULT))
        .running(20, EMULATOR, 10, 200, None)
        .running(21, BUSY, 4, 200, None);
    assert_eq!(
        fake.place(BACKGROUND, true),
        held(
            EmulatorHostPlacementHold::EmulatorRunning,
            &[HOST, EMULATOR, BUSY]
        )
    );
    assert_eq!(fake.clock(), Duration::ZERO);
    assert!(fake.untouched());
}

// Fix round 1: the busy vendor tool exits at the wait's last tick before a third of the bound
// (3.25 s of 10 s), and the host program started after it shows on `background` only 6 s after
// its start, near the end of the two thirds left: the placement still replaces it, seen there
// 9.5 s after its beginning, within the whole bound.
#[test]
fn hostdesk_held_a_busy_process_gone_just_before_a_third_of_the_bound_leaves_acting_the_rest() {
    let fake = Fake::new()
        .host_on(Some(DEFAULT))
        .running(21, BUSY, 4, 200, None)
        .exits_at(21, LAST_TICK)
        .change(|world| world.window_after = Some(Duration::from_secs(6)));
    assert_eq!(
        fake.place(BACKGROUND, true),
        Some(HostPlacementReport::Replaced {
            process_id: FIRST_STARTED,
            replaced: 10,
            helpers_ended: 0,
            helpers_left: 0,
            elapsed: Duration::from_millis(9_500),
        })
    );
    assert_eq!(fake.ended(), vec![10]);
    assert_eq!(fake.started().len(), 1);
}

// Fix round 1: an emulator's process starts 1 s into the wait for the busy vendor tool: the next
// listing holds the placement by `emulator_running` at once, the clock short of a third of the
// bound; nothing is opened, ended or started.
#[test]
fn hostdesk_held_an_emulator_that_starts_during_the_wait_holds_the_placement_at_once() {
    let fake = Fake::new()
        .host_on(Some(DEFAULT))
        .running(21, BUSY, 4, 200, None)
        .starts_at(Duration::from_secs(1), 20, EMULATOR);
    assert_eq!(
        fake.place(BACKGROUND, true),
        held(
            EmulatorHostPlacementHold::EmulatorRunning,
            &[HOST, BUSY, EMULATOR]
        )
    );
    assert_eq!(fake.clock(), Duration::from_secs(1));
    assert!(fake.clock() < WAIT / 3);
    assert!(fake.untouched());
}

// Fix round 1: within the spacing a busy vendor tool, alone in the way of a due replacement, is
// not waited for: the placement is spaced at once, as without it; nothing is opened, ended or
// started.
#[test]
fn hostdesk_held_within_the_spacing_a_busy_process_is_not_waited_for() {
    let fake = Fake::new()
        .host_on(Some(DEFAULT))
        .running(21, BUSY, 4, 200, None);
    assert_eq!(
        fake.place(BACKGROUND, false),
        Some(HostPlacementReport::Spaced)
    );
    assert_eq!(fake.clock(), Duration::ZERO);
    assert!(fake.untouched());
}

// Fix round 1: the busy vendor tool exits 1 s into the wait, and an emulator's process starts one
// tick (250 ms) later. The table quiet for one listing after the wait is not acted on: the next
// listing holds the placement by `emulator_running`; nothing is opened, ended or started.
#[test]
fn hostdesk_held_a_table_quiet_for_one_tick_after_a_wait_is_not_acted_on() {
    let fake = Fake::new()
        .host_on(Some(DEFAULT))
        .running(21, BUSY, 4, 200, None)
        .exits_at(21, Duration::from_secs(1))
        .starts_at(Duration::from_millis(1_250), 20, EMULATOR);
    assert_eq!(
        fake.place(BACKGROUND, true),
        held(
            EmulatorHostPlacementHold::EmulatorRunning,
            &[HOST, EMULATOR]
        )
    );
    assert_eq!(fake.clock(), Duration::from_millis(1_250));
    assert!(fake.untouched());
}

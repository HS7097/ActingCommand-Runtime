// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #511 HOSTDESK-HELD: a placement held only by a busy process (the vendor's command line,
//! run for another instance) waits for it, within its bound, on HOSTDESK-3's fake desktop system
//! (`gate_511_hostdesk3`), whose clock moves only while the placement waits and whose processes may
//! exit by themselves at a time on it. An emulator's process holds a placement at once. Neutral
//! names; nothing of this machine is read, started or ended.

use super::gate_511_hostdesk1::{BACKGROUND, DEFAULT, EMULATOR, HOST};
use super::gate_511_hostdesk3::{BUSY, FIRST_STARTED, Fake, WAIT};
use crate::desktop::HostPlacementReport;
use actingcommand_contract::EmulatorHostPlacementHold;
use std::time::Duration;

/// When the busy process of the first test exits by itself.
const BUSY_EXITS: Duration = Duration::from_secs(3);

// The host program runs on `Default` and belongs on `background`, while the busy vendor tool runs
// and exits 3 s later: the placement waits for it, then replaces the host program as when nothing
// ran, the time it took counting the wait.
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

// The busy vendor tool never exits: the placement waits until its bound is over on the fake's
// clock, and is held by `busy_process`, naming where the host program runs and what it listed;
// nothing is opened, ended or started.
#[test]
fn hostdesk_held_a_busy_process_that_outlasts_the_bound_holds_the_placement_at_the_bound() {
    let fake = Fake::new()
        .host_on(Some(DEFAULT))
        .running(21, BUSY, 4, 200, None);
    assert_eq!(
        fake.place(BACKGROUND, true),
        Some(HostPlacementReport::Held {
            hold: EmulatorHostPlacementHold::BusyProcess,
            host_desktop: Some(DEFAULT.to_owned()),
            running: vec![HOST.to_owned(), BUSY.to_owned()],
        })
    );
    assert_eq!(fake.clock(), WAIT);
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
        Some(HostPlacementReport::Held {
            hold: EmulatorHostPlacementHold::EmulatorRunning,
            host_desktop: Some(DEFAULT.to_owned()),
            running: vec![HOST.to_owned(), EMULATOR.to_owned(), BUSY.to_owned()],
        })
    );
    assert_eq!(fake.clock(), Duration::ZERO);
    assert!(fake.untouched());
}

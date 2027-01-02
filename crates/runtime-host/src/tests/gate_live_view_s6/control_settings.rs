// SPDX-License-Identifier: AGPL-3.0-only

// What a window that took the device over goes by (since 0.12.206; `live_view.control.*`,
// `actingd-config` 84; contracts/live-view.md, "Window control"), on this gate's phone and its manual
// clock.
// - s6_k1: with the shipped defaults on the daemon's own scheduler nothing changed: the grant lasts two
//   minutes, an act renews it once less than one is left, a picture is pressed on for three seconds, and
//   the ledger holds of a takeover what it held, the first `held` no renewal and a renewal three records.
// - s6_k2: the four set by an instruction hold for the windows opened after it alone. One of those has
//   the device for the time set, a picture is current for the time set, and refreshes alone, set to 0,
//   renew nothing, a gesture as before. A window opened earlier keeps what it read for each takeover.
// That a grant out of the queue lasts the same, and a renewal too, on a scheduler whose own lease time
// is another, is s6_h28's and s6_h29's.

use super::*;
use actingcommand_contract::CausationId;

/// The types of the records written under `cause`, in order: a takeover's lease, its renewals, and the
/// answers of its commands.
fn written(host: &RuntimeHost, cause: CausationId) -> Vec<EventType> {
    host.query_persisted_events_for_test(EventQuery::default())
        .expect("the ledger")
        .iter()
        .filter(|record| record.links().causation_id() == Some(&cause))
        .map(|record| record.event_type())
        .collect()
}

fn pressed(receipt: &RuntimeReceipt) {
    assert!(
        matches!(receipt.result(), Some(RuntimeResult::InputCommitted { .. })),
        "{receipt:?}"
    );
}

/// When the picture of `frame` is no longer pressed on, on the clock of the tests.
fn current_until(frame: Answer) -> u64 {
    let Answer::Refreshed {
        expires_at_unix_ms, ..
    } = frame
    else {
        panic!("a refreshed frame: {frame:?}");
    };
    expires_at_unix_ms - POLICY_NOW_UNIX_MS
}

const TAP: Gesture = Gesture::Tap { x: 1, y: 1 };

#[test]
fn s6_k1_by_default_a_window_has_the_device_as_long_as_it_had_and_records_what_it_did() {
    /// The shipped `hold_ms`, which was the scheduler's lease time.
    const HOLD_MS: u64 = 120_000;

    let managed = Managed::start_as(4_700, true, |settings| {
        settings
            .with_scheduler(SchedulerConfig::default())
            .with_config_manifest(section(json!({})))
    });
    let host = &managed.host;
    let window = managed.window(managed.console);
    let call = |action| managed.command(window.view_id, action);
    let end = || host.active_lease_end_for_test(ALIAS).expect("the lease");

    let taken = call(Control::TakeOver {});
    let control_id = held(&taken);
    let Answer::Held {
        expires_at_unix_ms, ..
    } = answer(&taken)
    else {
        unreachable!();
    };
    assert_eq!(
        (expires_at_unix_ms, end()),
        (POLICY_NOW_UNIX_MS + HOLD_MS, Some(HOLD_MS))
    );
    let cause = of_request(host, taken.request_id())
        .iter()
        .find_map(|record| record.links().causation_id().copied())
        .expect("the takeover's cause");
    let mut records = vec![
        EventType::LeaseRequested,
        EventType::SchedulerAdmitted,
        EventType::LeaseTransitionIntent,
        EventType::LeaseGranted,
        EventType::CommandValidated,
    ];
    assert_eq!(written(host, cause), records);
    assert_eq!(held(&call(Control::Poll { control_id })), control_id);
    records.push(EventType::CommandValidated);
    assert_eq!(written(host, cause), records);

    // A minute in, half of it is left: a refresh writes no renewal yet, and its picture is current for
    // three seconds.
    for _ in 0..3 {
        managed.clock.advance(HOLD_MS / 6);
        keep_view(&managed, window.view_id);
    }
    let refresh = || answer(&call(Control::Refresh { control_id }));
    let frame = refresh();
    records.push(EventType::CommandValidated);
    assert_eq!(current_until(frame), HOLD_MS / 2 + PICTURE_MS);
    assert_eq!(
        (end(), written(host, cause)),
        (Some(HOLD_MS), records.clone())
    );

    // A millisecond before that it is pressed on, and less than half is left: one renewal.
    managed.clock.advance(PICTURE_MS - 1);
    pressed(&call(on_frame(frame, TAP)));
    records.extend([
        EventType::SchedulerAdmitted,
        EventType::LeaseTransitionIntent,
        EventType::LeaseRenewed,
    ]);
    assert_eq!(
        (end(), written(host, cause)),
        (Some(managed.clock.monotonic_ms() + HOLD_MS), records)
    );
    let frame = refresh();
    managed.clock.advance(PICTURE_MS);
    assert_refused(&call(on_frame(frame, TAP)), "live_view_control_frame_stale");
    assert_eq!(gestures(&managed), [InputAction::Tap { x: 1, y: 1 }]);
    managed.host.close().expect("close host");
}

#[test]
fn s6_k2_a_window_goes_by_the_settings_it_opened_with_for_each_takeover() {
    /// What the instruction sets.
    const SET_HOLD_MS: u64 = 100_000;
    const SET_PICTURE_MS: u64 = 1_000;

    let managed = Managed::start_on(4_701, json!({}), true);
    let host = &managed.host;
    let end = || host.active_lease_end_for_test(ALIAS).expect("the lease");
    let ms = || managed.clock.monotonic_ms();
    let before = managed.window(managed.console);
    let changes = [
        ("hold_ms", SET_HOLD_MS),
        ("refreshes_alone_ms", 0),
        ("picture_max_age_ms", SET_PICTURE_MS),
        ("ios_picture_max_age_ms", 20_000),
    ]
    .into_iter()
    .map(|(key, value)| ConfigSettingChange {
        key: format!("live_view.control.{key}"),
        value: Some(json!(value)),
    })
    .collect::<Vec<_>>();
    let set = send(
        host,
        &managed.ids,
        managed.console,
        RuntimeOperation::ConfigureSettings {
            expected_version: None,
            changes,
        },
    );
    assert_eq!(set.state(), RuntimeReceiptState::Completed, "{set:?}");

    // The window opened before keeps what it read, now and once the other one had the device.
    let earlier = || {
        let control_id = held(&managed.command(before.view_id, Control::TakeOver {}));
        assert_eq!(end(), Some(ms() + GRANT_MS));
        let refreshed = managed.command(before.view_id, Control::Refresh { control_id });
        assert_eq!(current_until(answer(&refreshed)), ms() + PICTURE_MS);
        let released = managed.command(before.view_id, Control::Release { control_id });
        assert!(
            matches!(answer(&released), Answer::Released { .. }),
            "{released:?}"
        );
        assert_eq!(managed.claims(), (None, vec![]));
    };
    earlier();

    let owner = connection(4_702);
    let after = managed.window(owner);
    let call = |action| send(host, &managed.ids, owner, control(after.view_id, action));
    let control_id = held(&call(Control::TakeOver {}));
    let granted_until = ms() + SET_HOLD_MS;
    assert_eq!(end(), Some(granted_until));
    let refresh = || answer(&call(Control::Refresh { control_id }));
    let frame = refresh();
    assert_eq!(current_until(frame), ms() + SET_PICTURE_MS);
    managed.clock.advance(SET_PICTURE_MS);
    assert_refused(&call(on_frame(frame, TAP)), "live_view_control_frame_stale");
    // Less than half of it is left: a refresh gives its picture and renews nothing, a gesture does.
    let windows = [(managed.console, before.view_id), (owner, after.view_id)];
    pass_with(&managed, &windows, SET_HOLD_MS / 2);
    let frame = refresh();
    assert_eq!(end(), Some(granted_until));
    managed.clock.advance(SET_PICTURE_MS - 1);
    pressed(&call(on_frame(frame, TAP)));
    assert_eq!(end(), Some(ms() + SET_HOLD_MS));
    assert!(matches!(
        answer(&call(Control::Release { control_id })),
        Answer::Released { .. }
    ));

    earlier();
    assert_eq!(gestures(&managed), [InputAction::Tap { x: 1, y: 1 }]);
    managed.host.close().expect("close host");
}

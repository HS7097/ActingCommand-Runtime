// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S6 (since 0.12.185; the coordinator's rulings of 12-20 on S6,
//! items 4, 6 and 7, and of 12-25 on the S6 review): the scrcpy stream opened for the live views
//! alone, with no device, no socket and no adb (the configuration names none, so every adb command
//! is refused before it starts).
//! - s6_d1: what its server is asked: a capture's arguments but for its own path, no control
//!   channel, the caller's bit rate and, last, the caller's frame rate; a frame rate of 0 is
//!   refused.
//! - s6_d2: a stream's forward is found by its own socket alone and removed at the port adb lists
//!   it at; it is gone once adb lists none or removed it, not when the list or the removal fails.
//! - s6_d3: a close whose forward is not seen gone answers one resource left, however often it is
//!   asked, its handle ended from the first; the owner is dropped without a panic, closed before
//!   or not.
//! - s6_d4: a failure is told as the code its error carries, whatever the error's text, and its
//!   step; an adb step before the server is a server that did not start, at the step its error
//!   names, else at the one it was.
//! - s6_d5: an adb command of an open that was not seen to end counts one resource, once, with no
//!   owner to try it again (M1a).
//! - s6_d6: an open whose forward command failed, or that was given up there, hands back its owner,
//!   which looks for the forward by its socket again at each later close (M1b).

use super::display::{
    ScrcpyDisplayStream, adb_step_failure, display_config, fault_of, forwards_gone, forwards_to,
    open_failure,
};
// The instant every time here is counted from: the module's tests' own (`tests::counted_from`).
use super::tests::counted_from as origin;
use super::*;
use crate::codes::DeviceStage;
use crate::{DisplayStream, DisplayStreamFault, DisplayStreamSettings};

const SETTINGS: DisplayStreamSettings = DisplayStreamSettings {
    video_bit_rate: 6_000_000,
    max_fps: 30,
};

/// The socket of the stream numbered 2, and adb's list with it and another stream's.
const SOCKET: &str = "localabstract:scrcpy_00000002";
const LIST: &str = "device-a tcp:50001 localabstract:scrcpy_00000001\r\n\
                    device-b tcp:50002 localabstract:scrcpy_00000002\r\n";

#[test]
fn s6_d1_its_server_is_asked_as_a_captures_but_for_path_control_bit_rate_and_frame_rate() {
    let crop = aligned_crop(1080, 2340, 8);
    let mut expected = server_arguments(&ScrcpyConfig::default(), 7, crop);
    for (capture, display) in [
        (
            "CLASSPATH=/data/local/tmp/actingcommand-scrcpy-server.jar",
            "CLASSPATH=/data/local/tmp/actingcommand-scrcpy-display.jar",
        ),
        ("control=true", "control=false"),
        ("video_bit_rate=8000000", "video_bit_rate=6000000"),
    ] {
        let place = expected
            .iter()
            .position(|argument| argument == capture)
            .expect("a capture's argument");
        expected[place] = display.to_owned();
    }
    expected.push("max_fps=30".to_owned());
    let config = display_config(&SETTINGS);
    config.validate().expect("the configuration is valid");
    assert_eq!(server_arguments(&config, 7, crop), expected);

    let none = display_config(&DisplayStreamSettings {
        max_fps: 0,
        ..SETTINGS
    });
    assert!(none.validate().is_err(), "no frame rate of 0");
}

/// A command's success with `stdout`.
fn answered(stdout: &str) -> DeviceResult<CommandOutput> {
    Ok(CommandOutput {
        stdout: stdout.to_owned(),
        stderr: String::new(),
        stdout_lossy_decode: false,
        stderr_lossy_decode: false,
    })
}

/// Whether the forward of the stream numbered 2 on `device-b` is gone while adb answers its list
/// with `list` and a removal with `removal`, and every command that was run.
fn looked_up(
    list: DeviceResult<CommandOutput>,
    removal: DeviceResult<CommandOutput>,
) -> (bool, Vec<String>) {
    let mut commands = Vec::new();
    let gone = forwards_gone("device-b", SOCKET, &mut |args| {
        commands.push(args.join(" "));
        if args.contains(&"--list") {
            list.clone()
        } else {
            removal.clone()
        }
    });
    (gone, commands)
}

#[test]
fn s6_d2_a_forward_is_found_by_its_own_socket_and_removed_where_adb_lists_it() {
    assert_eq!(forwards_to(LIST, SOCKET).collect::<Vec<_>>(), ["tcp:50002"]);
    assert_eq!(forwards_to("", SOCKET).count(), 0);

    let failed = || Err(DeviceError::fatal("adb did not answer"));
    let list = "forward --list".to_owned();
    let removal = "-s device-b forward --remove tcp:50002".to_owned();
    // Listed: removed at the port adb gives it, the other stream's left alone.
    assert_eq!(
        looked_up(answered(LIST), answered("")),
        (true, vec![list.clone(), removal.clone()])
    );
    assert_eq!(
        looked_up(answered(LIST), failed()),
        (false, vec![list.clone(), removal])
    );
    // Its former port now another stream's: nothing is removed, and its own is gone.
    let given_away = "device-b tcp:50002 localabstract:scrcpy_00000009\n";
    assert_eq!(
        looked_up(answered(given_away), failed()),
        (true, vec![list.clone()])
    );
    // A list that fails tells nothing.
    assert_eq!(looked_up(failed(), answered("")), (false, vec![list]));
}

/// The owner of a stream that asked for its forward, on a backend with no device, no socket and
/// no adb, and the handle it handed.
fn owner_with_forward() -> (ScrcpyDisplayStream, LiveStream) {
    let slot = Arc::new(FrameSlot::new(origin(), Duration::from_secs(10)));
    slot.update(|state| state.session(8, 16));
    let live = LiveHandle::of(&slot, (8, 16), None);
    let stream = live.stream.clone();
    let owner = ScrcpyDisplayStream {
        backend: ScrcpyBackend {
            adb_config: AdbConfig::default(),
            config: display_config(&SETTINGS),
            target: DeviceTarget::default(),
            crop: None,
            scid: 2,
            forward_port: None,
            views_forward: true,
            child: None,
            stream: None,
            control: None,
            live: Some(live),
            close_result: None,
        },
    };
    (owner, stream)
}

#[test]
fn s6_d3_a_forward_not_seen_gone_stays_with_the_owner_and_no_close_or_drop_panics() {
    let (mut owner, stream) = owner_with_forward();
    assert!(stream.video_size().is_ok(), "the stream lives");
    assert_eq!(owner.fault(), None);
    assert_eq!(owner.close(), 1, "the forward is not seen gone");
    assert_eq!(stream.video_size(), Err(LiveStreamEnded));
    assert_eq!(owner.close(), 1, "tried again, still not seen gone");
    assert!(owner.backend.views_forward);
    drop(owner);

    // Dropped without a close: closed by the drop.
    let (owner, stream) = owner_with_forward();
    drop(owner);
    assert_eq!(stream.video_size(), Err(LiveStreamEnded));
}

#[test]
fn s6_d4_a_failure_is_the_code_its_error_carries_and_its_step() {
    let reach = DeviceStage::AdbEnsureDeviceGetState.location();
    let push = DeviceStage::CaptureScrcpyServerPush.location();
    let cases = [
        (
            StreamEnd::VideoSizeMismatch.error(false),
            StreamCaptureCode::ScrcpyVideoSizeMismatch,
            Some(DeviceStage::CaptureScrcpyStreamVideoSize.location()),
        ),
        (
            StreamEnd::SocketClosed.error(true),
            StreamCaptureCode::ScrcpyStreamEnded,
            Some(DeviceStage::CaptureScrcpyStreamServerExited.location()),
        ),
        // The code is the error's own, not the first word of its text.
        (
            StreamEnd::SocketClosed
                .error(false)
                .with_message("scrcpy_video_size_mismatch: another text"),
            StreamCaptureCode::ScrcpyStreamEnded,
            Some(DeviceStage::CaptureScrcpyStreamSocketClosed.location()),
        ),
        (
            DeviceError::fatal("scrcpy_stream_ended: a text alone"),
            StreamCaptureCode::ScrcpyServerStartFailed,
            None,
        ),
        // A device adb does not reach: the step it was at, or the one its error names.
        (
            adb_step_failure(DeviceError::fatal("the device did not answer"), reach),
            StreamCaptureCode::ScrcpyServerStartFailed,
            Some(reach),
        ),
        (
            adb_step_failure(start_failure(push, "the push failed"), reach),
            StreamCaptureCode::ScrcpyServerStartFailed,
            Some(push),
        ),
    ];
    for (error, code, step) in cases {
        assert_eq!(fault_of(&error), DisplayStreamFault { code, step });
    }
}

/// An adb step of an open whose child was not seen to end.
fn not_ended() -> DeviceError {
    adb_step_failure(
        DeviceError::fatal("adb timed out and was not seen to end")
            .with_resource_summary(DeviceResourceQuiescence::Unconfirmed, 3),
        DeviceStage::AdbEnsureDeviceGetState.location(),
    )
}

#[test]
fn s6_d5_a_command_of_an_open_that_did_not_end_counts_one_resource_once() {
    let reach = DisplayStreamFault {
        code: StreamCaptureCode::ScrcpyServerStartFailed,
        step: Some(DeviceStage::AdbEnsureDeviceGetState.location()),
    };
    let failure = open_failure(&not_ended(), None);
    assert_eq!((failure.fault, failure.remaining), (reach, 1));
    assert!(failure.left.is_none(), "nothing can try it again");

    // One that ended leaves nothing.
    let ended = adb_step_failure(
        DeviceError::fatal("adb timed out")
            .with_resource_summary(DeviceResourceQuiescence::Confirmed, 3),
        DeviceStage::AdbEnsureDeviceGetState.location(),
    );
    let failure = open_failure(&ended, None);
    assert_eq!((failure.fault, failure.remaining), (reach, 0));

    // Beside a forward the close left, it is no second resource.
    let (owner, _stream) = owner_with_forward();
    let failure = owner.refused(&not_ended(), &|| false);
    assert_eq!(failure.remaining, 1);
    assert!(failure.left.is_some(), "the forward is tried again");
}

#[test]
fn s6_d6_an_open_whose_forward_failed_keeps_its_owner_to_look_for_the_forward() {
    let (mut owner, _stream) = owner_with_forward();
    let error = owner
        .forward_and_start((8, 16), &|| false)
        .expect_err("adb makes no forward");
    let mut failure = owner.refused(&error, &|| false);
    assert_eq!(
        (failure.fault, failure.remaining),
        (
            DisplayStreamFault {
                code: StreamCaptureCode::ScrcpyServerStartFailed,
                step: Some(DeviceStage::CaptureScrcpyForward.location()),
            },
            1
        )
    );
    let left = failure.left.as_mut().expect("its owner is handed back");
    assert_eq!(left.close(), 1, "adb still lists nothing it can read");

    // Given up: the forward is left for a later close to look for.
    let (mut owner, _stream) = owner_with_forward();
    let error = owner
        .forward_and_start((8, 16), &|| true)
        .expect_err("the open was given up");
    let given_up = owner.refused(&error, &|| true);
    assert_eq!(given_up.remaining, 1);
    assert!(given_up.left.is_some());
}

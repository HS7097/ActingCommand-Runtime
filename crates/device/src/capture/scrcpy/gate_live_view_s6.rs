// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S6 (since 0.12.185; the coordinator's rulings of 12-20 on S6,
//! items 4, 6 and 7): the scrcpy stream opened for the live views alone, with no device, no socket
//! and no adb (the configuration names none, so every adb command is refused before it starts).
//! - s6_d1: what its server is asked: a capture's arguments but for its own path, no control
//!   channel, the caller's bit rate and, last, the caller's frame rate; a frame rate of 0 is
//!   refused.
//! - s6_d2: a forward counts as listed only at its own port to its own socket.
//! - s6_d3: a close whose forward adb does not remove answers one resource left, however often it
//!   is asked, its handle ended from the first; the owner is dropped without a panic, closed
//!   before or not.
//! - s6_d4: a failure is told as its code and its step, an adb failure before the server as a
//!   server that did not start.

use super::display::{ScrcpyDisplayStream, display_config, fault_of, forward_listed};
// The instant every time here is counted from: the module's tests' own (`tests::counted_from`).
use super::tests::counted_from as origin;
use super::*;
use crate::{DisplayStream, DisplayStreamFault, DisplayStreamSettings};

const SETTINGS: DisplayStreamSettings = DisplayStreamSettings {
    video_bit_rate: 6_000_000,
    max_fps: 30,
};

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

#[test]
fn s6_d2_a_forward_is_listed_only_at_its_own_port_to_its_own_socket() {
    let list = "device-a tcp:50001 localabstract:scrcpy_00000001\r\n\
                device-b tcp:50002 localabstract:scrcpy_00000002\r\n";
    let socket = "localabstract:scrcpy_00000002";
    assert!(forward_listed(list, "tcp:50002", socket));
    // The port given to another stream's socket, the socket at another port, and nothing.
    assert!(!forward_listed(list, "tcp:50001", socket));
    assert!(!forward_listed(list, "tcp:50003", socket));
    assert!(!forward_listed("", "tcp:50002", socket));
}

/// The owner of a stream with the forward of a port, on a backend with no device, no socket and no
/// adb, and the handle it handed.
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
            forward_port: Some(50_002),
            forward_left: None,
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
fn s6_d3_a_forward_not_removed_stays_with_the_owner_and_no_close_or_drop_panics() {
    let (mut owner, stream) = owner_with_forward();
    assert!(stream.video_size().is_ok(), "the stream lives");
    assert_eq!(owner.fault(), None);
    assert_eq!(owner.close(), 1, "the forward is not confirmed removed");
    assert_eq!(stream.video_size(), Err(LiveStreamEnded));
    assert_eq!(owner.close(), 1, "tried again, still not confirmed");
    assert_eq!(owner.backend.forward_left, Some(50_002));
    drop(owner);

    // Dropped without a close: closed by the drop.
    let (owner, stream) = owner_with_forward();
    drop(owner);
    assert_eq!(stream.video_size(), Err(LiveStreamEnded));
}

#[test]
fn s6_d4_a_failure_is_its_code_and_its_step() {
    use crate::codes::DeviceStage;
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
        (
            start_failure(
                DeviceStage::CaptureScrcpyServerPush.location(),
                "the push failed",
            ),
            StreamCaptureCode::ScrcpyServerStartFailed,
            Some(DeviceStage::CaptureScrcpyServerPush.location()),
        ),
        (
            DeviceError::fatal("the device did not answer"),
            StreamCaptureCode::ScrcpyServerStartFailed,
            None,
        ),
    ];
    for (error, code, step) in cases {
        assert_eq!(fault_of(&error), DisplayStreamFault { code, step });
    }
}

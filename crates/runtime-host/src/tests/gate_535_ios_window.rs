// SPDX-License-Identifier: AGPL-3.0-only

// An iPhone's window (since 0.12.205; `runtime-client` 54; contracts/live-view.md, "An iPhone's
// window"): a bound iOS handset on the registry's own registration, `acib` scripted behind its
// launcher (`gate_479_f3a`'s), on a manual clock. Every command of `acib` a test lets through is one
// it scripted, and each step names the commands that were started: none of them stops a stream,
// presses a button or changes the phone.
//
// - ios_window_h1: the window opens without video, waiting, and only for a request that says it can
//   show one; an earlier console's stays unsupported, nothing asked of the phone.
// - ios_window_h2: a phone that streams its screen and is at no work of the Runtime's opens no
//   window, after a restart too; each other cause that keeps it shut says itself; work on the phone
//   skips the look.
// - ios_window_h3: a takeover refreshes and presses, one gesture on one picture, each committed on
//   the frame it was decided on; a phone turned since then is not pressed.
// - ios_window_h4: before each action the phone is looked for: unplugged, plugged in again, not
//   read, or streaming to somebody at the first look, nothing is done and the control is back.
// - ios_window_h5: a picture lasts ten seconds; a gesture needs the time until its latest lift.
// - ios_window_h6: a look whose command cannot be ended fences the handset.
//
// The key is a neutral fake; no identifier of a phone exists anywhere here.

use super::gate_369_s6c::{instance_status, of_request};
use super::gate_479_f3a::{
    Child, KEY, ScriptedAcib, USB_ONLY_PROBE, cause_of, ios_registration, prepared,
};
use super::gate_479_ios_run::{
    ALIAS, frame, last_of, lease, line_answer, touched, turned, value_of,
};
use super::gate_live_view_s2::{
    assert_refused, connection, latest_frame, longest_lease, manual_clock, open_of, reader_of,
    recovery_off, send, status_of, writer_served,
};
use super::gate_live_view_s6::{answer, held, on_frame, values};
use super::*;
use actingcommand_contract::{
    LiveViewControlAction as Control, LiveViewControlAnswer as Answer, LiveViewGesture as Gesture,
    LiveViewOpened, LiveViewPause, LiveViewRequest, LiveViewSource, LiveViewState, RequestId,
};
use actingcommand_live_view_surface::FrameSource;
use actingcommand_scheduler::ClaimKind;
use serde_json::json;

/// The console's connection, and the one of other work on the phone.
const CONSOLE: u64 = 4_900;
const WORK: u64 = 4_901;
const TAP: Gesture = Gesture::Tap { x: 1, y: 0 };
/// The latest a tap is lifted after its command starts: 7 s and its press of 50 ms.
const TAP_LASTS_MS: u64 = 7_050;

/// `acib devices`' answer: the phone over USB, this connection numbered `number`.
fn plugged(number: u32) -> Child {
    line_answer(
        &format!(
            "{{\"command\":\"devices\",\"devices\":[{{\"device\":{number},\"connection\":\"usb\",\"device_key\":\"{KEY}\"}}]}}"
        ),
        true,
    )
}

/// `acib devices`' answer: the phone over the network alone.
fn unplugged() -> Child {
    line_answer(
        &format!(
            "{{\"command\":\"devices\",\"devices\":[{{\"device\":3,\"connection\":\"network\",\"device_key\":\"{KEY}\"}}]}}"
        ),
        true,
    )
}

/// `acib`'s refusal `word` of the whole `command`.
fn refused(command: &str, word: &str) -> Child {
    line_answer(
        &format!("{{\"command\":\"{command}\",\"problem\":\"{word}\"}}"),
        false,
    )
}

/// `acib hid-probe --usb-only`'s answer: the phone streams its screen to nobody.
fn idle() -> Child {
    line_answer(
        "{\"command\":\"hid_probe\",\"usb_only\":true,\"stream_status\":{\"outcome\":\"answered\",\"occupancy\":\"idle\"}}",
        true,
    )
}

/// The same command's answer of a screen that is not seen free, `occupancy` under `word`.
fn not_idle(occupancy: &str, word: &str) -> Child {
    line_answer(
        &format!(
            "{{\"command\":\"hid_probe\",\"usb_only\":true,\"stream_status\":{{\"outcome\":\"answered\",\"occupancy\":\"{occupancy}\"}},\"problem\":\"{word}\"}}"
        ),
        false,
    )
}

fn occupied() -> Child {
    not_idle("occupied", "stream_occupied")
}

/// `receipt` is denied `live_view_phone_unready`, its phone as `state` says, `why` the two values of
/// a look without an answer.
#[track_caller]
fn assert_unready(receipt: &RuntimeReceipt, state: &str, why: [Option<&str>; 2]) {
    assert_refused(receipt, "live_view_phone_unready");
    let said = values(receipt.outcome());
    let [problem, word] = why;
    assert_eq!(
        json!({
            "alias": said["alias"],
            "state": said["live_view_phone_state"],
            "problem": said["ios_front_problem"],
            "word": said["acib_problem"],
        }),
        json!({"alias": ALIAS, "state": state, "problem": problem, "word": word}),
        "{receipt:?}"
    );
}

/// The Runtime with one bound iPhone, prepared, nobody at work on it.
struct Phone {
    root: TempDir,
    instance: InstanceId,
    clock: Arc<ManualRuntimeClock>,
    acib: Arc<ScriptedAcib>,
    host: RuntimeHost,
    ids: IdentifierIssuer,
}

impl Phone {
    fn start() -> Self {
        Self::start_on(
            TempDir::new().expect("tempdir"),
            instance_id(),
            manual_clock(),
        )
    }

    fn start_on(root: TempDir, instance: InstanceId, clock: Arc<ManualRuntimeClock>) -> Self {
        let acib = ScriptedAcib::with(prepared());
        let registry =
            ExecutionBackendRegistry::new([ios_registration(ALIAS, instance, Arc::clone(&acib))])
                .expect("the registry");
        let host = RuntimeHost::start(
            config(&root)
                .with_runtime_clock(clock.clone())
                .with_stuck_recovery(recovery_off(&[ALIAS])),
            Arc::new(registry),
        )
        .expect("the start prepares the handset");
        let phone = Self {
            root,
            instance,
            clock,
            acib,
            host,
            ids: IdentifierIssuer::new().expect("issuer"),
        };
        assert_eq!(phone.asked(), ["screenshot"], "the preparation's frame");
        phone
    }

    /// The Runtime stopped and started again on the same state root.
    fn restart(self) -> Self {
        let Self {
            root,
            instance,
            clock,
            host,
            ..
        } = self;
        host.close().expect("close host");
        Self::start_on(root, instance, clock)
    }

    /// The commands of `acib` started since this was last asked, the probe an input's open makes
    /// left out.
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.acib.arguments.lock().expect("arguments"))
            .into_iter()
            .filter(|arguments| {
                arguments[0] != "hid-probe"
                    || arguments.iter().any(|argument| argument == "--usb-only")
            })
            .map(|arguments| arguments[0].clone())
            .collect()
    }

    fn request(&self, ios_window: bool) -> LiveViewRequest {
        LiveViewRequest {
            window_for: Some(self.instance),
            ios_window,
            ..longest_lease()
        }
    }

    fn open(&self, ios_window: bool) -> RuntimeReceipt {
        send(
            &self.host,
            &self.ids,
            connection(CONSOLE),
            RuntimeOperation::OpenLiveView {
                instance_alias: ALIAS.to_owned(),
                request: self.request(ios_window),
            },
        )
    }

    /// A window on the phone, its screen seen free by the one look before it.
    fn window(&self) -> LiveViewOpened {
        self.acib.then(USB_ONLY_PROBE, idle());
        let window = open_of(
            &self.host,
            &self.ids,
            connection(CONSOLE),
            ALIAS,
            self.request(true),
        );
        assert_eq!(self.asked(), ["hid-probe"], "the look before the window");
        window
    }

    /// How many views there are.
    fn views(&self) -> usize {
        let receipt = send(
            &self.host,
            &self.ids,
            connection(CONSOLE),
            RuntimeOperation::LiveViewStatus { view_id: None },
        );
        let Some(RuntimeResult::LiveViewStatusRead { status }) = receipt.result() else {
            panic!("a status read: {receipt:?}");
        };
        status.views.len()
    }

    fn call(&self, window: &LiveViewOpened, action: Control) -> RuntimeReceipt {
        send(
            &self.host,
            &self.ids,
            connection(CONSOLE),
            RuntimeOperation::LiveViewControl {
                instance_alias: ALIAS.to_owned(),
                view_id: window.view_id,
                action,
            },
        )
    }

    /// The control of `window`, granted at once; nothing is asked of the phone for it.
    fn takes(&self, window: &LiveViewOpened) -> RequestId {
        let control_id = held(&self.call(window, Control::TakeOver {}));
        assert!(self.asked().is_empty(), "a grant asks the phone nothing");
        control_id
    }

    /// A refreshed picture: the phone looked for, at the `first` refresh of a takeover its screen
    /// too, then one screenshot.
    fn refreshed(&self, window: &LiveViewOpened, control_id: RequestId, first: bool) -> Answer {
        self.acib.then("devices", plugged(3));
        if first {
            self.acib.then(USB_ONLY_PROBE, idle());
        }
        self.acib.then("screenshot", frame());
        let refreshed = self.call(window, Control::Refresh { control_id });
        let basis = answer(&refreshed);
        let commands = self.asked();
        if first {
            assert_eq!(commands, ["devices", "hid-probe", "screenshot"]);
        } else {
            assert_eq!(commands, ["devices", "screenshot"]);
        }
        basis
    }

    /// The gesture `verb` on `basis`, the phone there and turned as its picture: committed.
    fn presses(
        &self,
        window: &LiveViewOpened,
        basis: Answer,
        gesture: Gesture,
        verb: &'static str,
    ) -> RuntimeReceipt {
        self.acib.then("devices", plugged(3));
        self.acib.then("orientation", turned("landscape_right"));
        self.acib.then(verb, touched());
        let action = on_frame(basis, gesture);
        let pressed = self.call(window, action);
        assert!(
            pressed.matches_live_view_control(window.view_id, &action),
            "{pressed:?}"
        );
        assert!(
            matches!(pressed.result(), Some(RuntimeResult::InputCommitted { .. })),
            "{pressed:?}"
        );
        pressed
    }

    /// Nobody holds the phone and nobody waits for it.
    fn assert_back(&self) {
        assert_eq!(
            self.host
                .instance_claims_for_test(ALIAS)
                .expect("the phone's claims"),
            (None, vec![])
        );
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close host");
    }
}

/// A console that does not say it can show an iPhone's window is refused as before, and nothing is
/// asked of the phone. One that says so gets a window that says what it is: its pictures are work's,
/// `acib`'s own, and until somebody controls it it waits, no stream asked for.
#[test]
fn ios_window_h1_it_opens_without_video_and_only_for_who_can_show_one() {
    let phone = Phone::start();
    assert_refused(&phone.open(false), "live_view_unsupported");
    assert!(phone.asked().is_empty());
    assert_eq!(phone.views(), 0);

    let window = phone.window();
    assert_eq!(
        (window.source, window.capture_backend),
        (
            LiveViewSource::Work,
            RuntimeCaptureBackend::AcibScreenCapture
        )
    );
    assert!(window.matches_request(&phone.request(true)));
    assert!(!window.matches_request(&phone.request(false)));
    writer_served(&phone.clock, window.view_id);
    let waiting = status_of(&phone.host, &phone.ids, connection(CONSOLE), window.view_id);
    assert_eq!(
        (waiting.state, waiting.pause, waiting.until_unix_ms),
        (
            LiveViewState::Paused,
            Some(LiveViewPause::BackendNotStreaming),
            None
        )
    );
    assert_eq!(waiting.frames_delivered, 0);
    assert!(
        phone
            .host
            .display_stream_untouched_for_test(ALIAS)
            .expect("the device's managed stream")
    );
    assert!(phone.asked().is_empty(), "a waiting window asks nothing");
    phone.close();
}

/// A phone that streams its screen while nobody of the Runtime's is at work on it opens no window,
/// and the refusal says so; each other answer that is not a free screen says itself. Work on the
/// phone streams its own gestures: then nothing is asked and the window opens, and once it is over
/// the look counts again. Nothing is written down of a stream a Runtime may have left on the phone:
/// the next one starts without touching the screen, looks, and refuses.
#[test]
fn ios_window_h2_a_phone_that_streams_its_screen_opens_none_after_a_restart_too() {
    let phone = Phone::start();
    for (answered, state, why) in [
        (occupied(), "screen_streamed", [None; 2]),
        (
            not_idle("unknown", "stream_status_unknown"),
            "stream_unknown",
            [None; 2],
        ),
        (
            refused("hid_probe", "usb_device_missing"),
            "not_on_usb",
            [None; 2],
        ),
        (
            refused("hid_probe", "tunnel_failed"),
            "unread",
            [Some("ios_tunnel_failed"), Some("tunnel_failed")],
        ),
    ] {
        phone.acib.then(USB_ONLY_PROBE, answered);
        assert_unready(&phone.open(true), state, why);
        assert_eq!(phone.asked(), ["hid-probe"], "{state}");
        assert_eq!(phone.views(), 0, "{state}");
    }

    let token = lease(&phone.host, &phone.ids, WORK);
    open_of(
        &phone.host,
        &phone.ids,
        connection(CONSOLE),
        ALIAS,
        phone.request(true),
    );
    assert!(phone.asked().is_empty(), "work is on the phone");
    let released = send(
        &phone.host,
        &phone.ids,
        connection(WORK),
        RuntimeOperation::ReleaseLease { token },
    );
    assert_eq!(
        released.state(),
        RuntimeReceiptState::Completed,
        "{released:?}"
    );
    phone.acib.then(USB_ONLY_PROBE, occupied());
    assert_unready(&phone.open(true), "screen_streamed", [None; 2]);
    assert_eq!(phone.asked(), ["hid-probe"]);

    phone.window();
    let phone = phone.restart();
    phone.acib.then(USB_ONLY_PROBE, occupied());
    assert_unready(&phone.open(true), "screen_streamed", [None; 2]);
    assert_eq!(phone.asked(), ["hid-probe"]);
    assert_eq!(phone.views(), 0);
    phone.window();
    phone.close();
}

/// A look whose command cannot be ended fences the handset, as any other command of `acib` does:
/// the open fails with the fence, caused by the look, and the Runtime goes on.
#[test]
fn ios_window_h6_a_look_that_cannot_be_ended_fences_the_phone() {
    let phone = Phone::start();
    phone.acib.then(
        USB_ONLY_PROBE,
        Child {
            output: Vec::new(),
            status: None,
            end_confirmed: false,
        },
    );
    let fenced = phone.open(true);
    assert_eq!(
        fenced.outcome().code().as_str(),
        "instance_resources_fenced",
        "{fenced:?}"
    );
    assert!(
        cause_of(&fenced, "live_view_phone_unready").is_some(),
        "{fenced:?}"
    );
    assert!(
        instance_status(&phone.host, ALIAS)
            .resource_fence()
            .is_some(),
        "the handset is fenced"
    );
    assert_eq!(phone.views(), 0);
    phone.close();
}

/// A takeover's refresh shows one picture of the phone in the window, and each gesture on it is one
/// command on that picture, in the orientation read right before it, committed on the frame it was
/// decided on. The screen is looked at once in a takeover, the phone before each action. A phone
/// turned since its picture is not pressed, and the control stays for the next picture.
#[test]
fn ios_window_h3_a_takeover_refreshes_and_presses_once_on_each_picture() {
    let phone = Phone::start();
    let window = phone.window();
    let reader = reader_of(&window);
    let control_id = phone.takes(&window);
    let mut first = true;
    for (gesture, verb, flags) in [
        (TAP, "tap", [("--at", "1,0"), ("--frame", "2x1")]),
        (
            Gesture::LongTap {
                x: 0,
                y: 0,
                duration_ms: 1_500,
            },
            "long-tap",
            [("--at", "0,0"), ("--hold-ms", "1500")],
        ),
        (
            Gesture::Swipe {
                from_x: 0,
                from_y: 0,
                to_x: 1,
                to_y: 0,
                duration_ms: 400,
            },
            "swipe",
            [("--from", "0,0"), ("--to", "1,0")],
        ),
    ] {
        let basis = phone.refreshed(&window, control_id, std::mem::take(&mut first));
        let Answer::Refreshed {
            frame_id,
            frame_seq,
            ..
        } = basis
        else {
            panic!("a refreshed frame: {basis:?}");
        };
        let shown = latest_frame(&reader);
        assert_eq!(shown.frame_seq, frame_seq);
        assert_eq!(shown.meta.source, FrameSource::Work);
        assert_eq!(shown.meta.frame_id, Some(frame_id));

        let pressed = phone.presses(&window, basis, gesture, verb);
        let arguments = last_of(&phone.acib, verb);
        for (flag, value) in flags {
            assert_eq!(value_of(&arguments, flag), Some(value), "{verb}");
        }
        assert_eq!(
            value_of(&arguments, "--orientation"),
            Some("landscape_right")
        );
        assert_eq!(phone.asked(), ["devices", "orientation", verb]);
        let records = of_request(&phone.host, pressed.request_id());
        let writes = records
            .iter()
            .filter(|record| matches!(record.payload(), EventPayload::Input(_)))
            .collect::<Vec<_>>();
        let [intent, committed] = writes.as_slice() else {
            panic!("one intent and one outcome: {writes:?}");
        };
        let EventPayload::Input(InputPayload::Intent(intended)) = intent.payload() else {
            panic!("the intent: {intent:?}");
        };
        assert_eq!(
            intended.provenance().expect("gesture").before_frame_id,
            Some(frame_id)
        );
        assert_eq!(committed.event_type(), EventType::InputCommitted);
    }

    let basis = phone.refreshed(&window, control_id, false);
    phone.acib.then("devices", plugged(3));
    phone.acib.then("orientation", turned("portrait"));
    assert_refused(
        &phone.call(&window, on_frame(basis, TAP)),
        "capture_frame_stale",
    );
    assert_eq!(phone.asked(), ["devices", "orientation"]);
    let basis = phone.refreshed(&window, control_id, false);
    phone.presses(&window, basis, TAP, "tap");
    assert_eq!(phone.asked(), ["devices", "orientation", "tap"]);

    assert_eq!(
        phone
            .host
            .instance_claims_for_test(ALIAS)
            .expect("the phone's claims"),
        (Some(ClaimKind::ClientLease), vec![])
    );
    assert!(matches!(
        answer(&phone.call(&window, Control::Release { control_id })),
        Answer::Released { .. }
    ));
    phone.assert_back();
    assert!(
        phone.asked().is_empty(),
        "giving back asks the phone nothing"
    );
    phone.close();
}

/// Before each action the phone is looked for. Not plugged in, plugged in again under another
/// number, or not read, the gesture and the refresh are not carried out, nothing more is asked of
/// the phone, and the control is given back: its id is no more, and the window may be taken over
/// anew. So it is when the first look finds the screen streamed.
#[test]
fn ios_window_h4_a_phone_gone_or_plugged_in_again_gives_the_control_back() {
    let phone = Phone::start();
    let window = phone.window();
    let gone = [
        (unplugged(), "not_on_usb", [None; 2]),
        (plugged(4), "plugged_again", [None; 2]),
        (
            refused("devices", "usbmuxd_unreachable"),
            "unread",
            [
                Some("ios_device_service_unreachable"),
                Some("usbmuxd_unreachable"),
            ],
        ),
    ];
    for (answered, state, why) in &gone {
        for presses in [true, false] {
            let control_id = phone.takes(&window);
            let basis = phone.refreshed(&window, control_id, true);
            phone.acib.then("devices", answered.clone());
            let action = if presses {
                on_frame(basis, TAP)
            } else {
                Control::Refresh { control_id }
            };
            assert_unready(&phone.call(&window, action), state, *why);
            assert_eq!(phone.asked(), ["devices"], "{state}");
            phone.assert_back();
            assert_refused(
                &phone.call(&window, Control::Refresh { control_id }),
                "live_view_control_invalid",
            );
            assert!(phone.asked().is_empty(), "{state}");
        }
    }

    let control_id = phone.takes(&window);
    phone.acib.then("devices", plugged(3));
    phone.acib.then(USB_ONLY_PROBE, occupied());
    assert_unready(
        &phone.call(&window, Control::Refresh { control_id }),
        "screen_streamed",
        [None; 2],
    );
    assert_eq!(phone.asked(), ["devices", "hid-probe"]);
    phone.assert_back();
    phone.close();
}

/// A picture of an iPhone is good for ten seconds from its capture, not for the three of the other
/// devices, and no longer. A gesture is sent only while what is left of the control and of the
/// window is more than the time until its latest lift, what its command does before the press
/// included; one that does not fit is refused before anything but the phone's presence is asked.
#[test]
fn ios_window_h5_a_picture_lasts_ten_seconds_and_a_gesture_needs_its_whole_time() {
    for (age_ms, sent) in [(3_500, true), (9_999, true), (10_000, false)] {
        let phone = Phone::start();
        let window = phone.window();
        let control_id = phone.takes(&window);
        let basis = phone.refreshed(&window, control_id, true);
        phone.clock.advance(age_ms);
        if sent {
            phone.presses(&window, basis, TAP, "tap");
            assert_eq!(phone.asked(), ["devices", "orientation", "tap"]);
        } else {
            phone.acib.then("devices", plugged(3));
            assert_refused(
                &phone.call(&window, on_frame(basis, TAP)),
                "live_view_control_frame_stale",
            );
            assert_eq!(phone.asked(), ["devices"], "{age_ms}");
        }
        phone.close();
    }

    for (left_ms, sent) in [(TAP_LASTS_MS + 1, true), (TAP_LASTS_MS, false)] {
        let phone = Phone::start();
        let window = phone.window();
        let taken = phone.call(&window, Control::TakeOver {});
        let control_id = held(&taken);
        let Answer::Held {
            expires_at_unix_ms, ..
        } = answer(&taken)
        else {
            unreachable!();
        };
        let end = expires_at_unix_ms.min(window.expires_at_unix_ms);
        let now = phone.clock.sample().expect("time").unix_ms;
        phone.clock.advance(end - now - left_ms);
        let basis = phone.refreshed(&window, control_id, true);
        if sent {
            phone.presses(&window, basis, TAP, "tap");
            assert_eq!(phone.asked(), ["devices", "orientation", "tap"]);
        } else {
            phone.acib.then("devices", plugged(3));
            assert_refused(
                &phone.call(&window, on_frame(basis, TAP)),
                "live_view_control_unavailable",
            );
            assert_eq!(phone.asked(), ["devices"], "{left_ms}");
        }
        phone.close();
    }
}

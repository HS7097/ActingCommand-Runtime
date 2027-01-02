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
//   skips the look, and the window says so.
// - ios_window_h3: a takeover refreshes and presses, one gesture on one picture, each committed on
//   the frame it was decided on, over USB alone; a phone turned since then is not pressed.
// - ios_window_h4: before each action the phone is looked for: unplugged, plugged in again, or
//   streaming to somebody at the first look, nothing is done and the control is back.
// - ios_window_h5: no finger lands on a picture more than ten seconds old, and the control stays; a
//   gesture needs the time until its latest lift.
// - ios_window_h6: a look whose command cannot be ended fences the handset, which waits for a person
//   and is not looked at again.
// - ios_window_h7: the look before a window has the phone to itself: work that comes meanwhile is
//   granted after it, and another window opens without one.
// - ios_window_h8: a gesture known to have pressed nothing and a phone not read cost the person the
//   picture, not the control.
// - ios_window_h9: that age is the configuration's, its key read as the window opens.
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
use super::gate_live_view_s6::{answer, failed_press, held, on_frame, section, values};
use super::instance_workers::wait_until;
use super::*;
use actingcommand_contract::{
    InstanceStuckRecovery, LiveViewControlAction as Control, LiveViewControlAnswer as Answer,
    LiveViewGesture as Gesture, LiveViewOpened, LiveViewPause, LiveViewRequest, LiveViewSource,
    LiveViewState, RequestId,
};
use actingcommand_live_view_surface::FrameSource;
use actingcommand_scheduler::ClaimKind;
use serde_json::json;

/// Bounds only a broken test: the held look and the test meet on channels.
const GATE_WAIT: Duration = Duration::from_secs(60);
/// The console's connection, the one of other work on the phone, and another console's.
const CONSOLE: u64 = 4_900;
const WORK: u64 = 4_901;
const OTHER_CONSOLE: u64 = 4_902;
const TAP: Gesture = Gesture::Tap { x: 1, y: 0 };
/// The latest a tap is lifted after its command starts: 4 s and its press of 50 ms.
const TAP_LASTS_MS: u64 = 4_050;
/// How old a picture may be as a gesture's command starts: ten seconds as the finger lands, less the
/// three that command may take before its press.
const STARTS_WITHIN_MS: u64 = 7_000;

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
        Self::start_recovering(recovery_off(&[ALIAS]))
    }

    /// [`Self::start`] with the stuck-recovery settings `recovery`; none keep the default, a ladder.
    fn start_recovering(recovery: BTreeMap<String, InstanceStuckRecovery>) -> Self {
        Self::start_on(
            TempDir::new().expect("tempdir"),
            instance_id(),
            manual_clock(),
            recovery,
        )
    }

    /// [`Self::start`] from a file whose `live_view.control` is `control`.
    fn start_controlled(control: serde_json::Value) -> Self {
        let root = TempDir::new().expect("tempdir");
        let settings = config(&root)
            .with_stuck_recovery(recovery_off(&[ALIAS]))
            .with_config_manifest(section(json!({ "control": control })));
        Self::start_as(root, instance_id(), manual_clock(), settings)
    }

    fn start_on(
        root: TempDir,
        instance: InstanceId,
        clock: Arc<ManualRuntimeClock>,
        recovery: BTreeMap<String, InstanceStuckRecovery>,
    ) -> Self {
        let settings = config(&root).with_stuck_recovery(recovery);
        Self::start_as(root, instance, clock, settings)
    }

    /// The scheduler is as the daemon has it: a grant outlasts any gesture of these tests.
    fn start_as(
        root: TempDir,
        instance: InstanceId,
        clock: Arc<ManualRuntimeClock>,
        settings: RuntimeHostConfig,
    ) -> Self {
        let acib = ScriptedAcib::with(prepared());
        let registry =
            ExecutionBackendRegistry::new([ios_registration(ALIAS, instance, Arc::clone(&acib))])
                .expect("the registry");
        let host = RuntimeHost::start(
            settings
                .with_scheduler(SchedulerConfig::default())
                .with_runtime_clock(clock.clone()),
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
        Self::start_on(root, instance, clock, recovery_off(&[ALIAS]))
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
        let window = self.opens(CONSOLE);
        assert!(!window.phone_unchecked, "{window:?}");
        assert_eq!(self.asked(), ["hid-probe"], "the look before the window");
        window
    }

    /// The window `console` opens.
    fn opens(&self, console: u64) -> LiveViewOpened {
        open_of(
            &self.host,
            &self.ids,
            connection(console),
            ALIAS,
            self.request(true),
        )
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

    /// Who holds the phone and who waits for it.
    fn claims(&self) -> (Option<ClaimKind>, Vec<ClaimKind>) {
        self.host
            .instance_claims_for_test(ALIAS)
            .expect("the phone's claims")
    }

    /// Nobody holds the phone and nobody waits for it.
    fn assert_back(&self) {
        assert_eq!(self.claims(), (None, vec![]));
    }

    /// The control `control_id` of `window` is where it was: another picture, and a tap on it.
    fn assert_stays(&self, window: &LiveViewOpened, control_id: RequestId) {
        assert_eq!(self.claims(), (Some(ClaimKind::ClientLease), vec![]));
        let basis = self.refreshed(window, control_id, false);
        self.presses(window, basis, TAP, "tap");
        assert_eq!(self.asked(), ["devices", "orientation", "tap"]);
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
/// phone streams its own gestures: then nothing is asked, the window opens and says that its phone
/// was not looked at, and once the work is over the look counts again. Nothing is written down of a
/// stream a Runtime may have left on the phone: the next one starts without touching the screen,
/// looks, and refuses.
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
    assert!(phone.opens(CONSOLE).phone_unchecked, "it says so");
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
/// the open fails with the fence, caused by the look, and the Runtime goes on. The look touched
/// nothing, so with the recovery ladder on, as it is by default, none starts for it: the handset
/// waits for a person from then on, nobody has or wants its key and nothing is asked of it. A
/// window of the fenced phone opens without a look, and says so.
#[test]
fn ios_window_h6_a_look_that_cannot_be_ended_fences_the_phone_for_a_person() {
    let phone = Phone::start_recovering(BTreeMap::new());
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
    let status = instance_status(&phone.host, ALIAS);
    let fence = status.resource_fence().expect("the handset is fenced");
    assert!(
        fence.awaiting_person && fence.person_wait.is_some(),
        "{fence:?}"
    );
    assert_eq!(phone.views(), 0);
    assert_eq!(phone.asked(), ["hid-probe"]);

    assert!(phone.opens(CONSOLE).phone_unchecked);
    phone.assert_back();
    assert!(phone.asked().is_empty(), "a fenced phone is left alone");
    phone.close();
}

/// The look before a window has the phone to itself until it ends: work that asks for the phone
/// meanwhile waits, with nothing of it started, and is granted once the look is over. Another
/// window that opens meanwhile asks the phone nothing and says so.
#[test]
fn ios_window_h7_work_that_comes_during_the_look_waits_for_its_end() {
    let phone = Phone::start();
    let (begun, looking) = mpsc::channel();
    let (go_on, held) = mpsc::channel::<()>();
    phone.acib.then(USB_ONLY_PROBE, idle());
    phone.acib.meanwhile(USB_ONLY_PROBE, move || {
        begun.send(()).expect("the test waits for the look");
        // A test that fails meanwhile drops its end, which ends this wait at once.
        let _ended = held.recv_timeout(GATE_WAIT);
    });
    let receipt = thread::scope(|scope| {
        let go_on = go_on;
        let opening = scope.spawn(|| phone.open(true));
        looking
            .recv_timeout(GATE_WAIT)
            .expect("the look is under way");
        let work = send(
            &phone.host,
            &phone.ids,
            connection(WORK),
            RuntimeOperation::queue_lease(
                ALIAS,
                phone.ids.mint_holder_id().expect("holder"),
                LeaseQueuePolicy::new(LeasePriority::Normal, 30_000).expect("policy"),
            ),
        );
        assert_eq!(work.state(), RuntimeReceiptState::Queued, "{work:?}");
        assert_eq!(phone.claims(), (None, vec![ClaimKind::ClientLease]));
        assert!(phone.opens(OTHER_CONSOLE).phone_unchecked);
        assert_eq!(phone.claims(), (None, vec![ClaimKind::ClientLease]));
        assert_eq!(phone.asked(), ["hid-probe"], "the one look");
        go_on.send(()).expect("the look goes on");
        opening.join().expect("the open's thread")
    });
    let Some(RuntimeResult::LiveViewOpened { opened }) = receipt.result() else {
        panic!("the window of the look: {receipt:?}");
    };
    assert!(!opened.phone_unchecked, "{opened:?}");
    wait_until("the waiting work to be granted", || {
        phone.claims() == (Some(ClaimKind::ClientLease), vec![])
    });
    assert!(phone.asked().is_empty());
    phone
        .host
        .end_connection_for_test(connection(WORK))
        .expect("the work's disconnect");
    phone.assert_back();
    phone.close();
}

/// A takeover's refresh shows one picture of the phone in the window, and each gesture on it is one
/// command on that picture, in the orientation read right before it, committed on the frame it was
/// decided on. The read and the gesture go over USB alone, the gesture within its length, the three
/// seconds before its press and the three `acib` keeps to end it. The screen is looked at once in a
/// takeover, the phone before each action. A phone turned since its picture is not pressed, and the
/// control stays for the next picture.
#[test]
fn ios_window_h3_a_takeover_refreshes_and_presses_once_on_each_picture() {
    let phone = Phone::start();
    let window = phone.window();
    let reader = reader_of(&window);
    let control_id = phone.takes(&window);
    let over_usb = |arguments: &[String]| arguments.iter().any(|flag| flag == "--usb-only");
    let mut first = true;
    for (gesture, verb, flags, ends_within) in [
        (TAP, "tap", [("--at", "1,0"), ("--frame", "2x1")], "6050"),
        (
            Gesture::LongTap {
                x: 0,
                y: 0,
                duration_ms: 1_500,
            },
            "long-tap",
            [("--at", "0,0"), ("--hold-ms", "1500")],
            "7500",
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
            "6400",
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
        assert_eq!(
            value_of(&arguments, "--timeout-ms"),
            Some(ends_within),
            "{verb}"
        );
        assert!(over_usb(&arguments), "{verb}");
        assert!(over_usb(&last_of(&phone.acib, "orientation")), "{verb}");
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
    phone.assert_stays(&window, control_id);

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

/// Before each action the phone is looked for. Not plugged in, or plugged in again under another
/// number, the gesture and the refresh are not carried out, nothing more is asked of the phone, and
/// the control is given back: its id is no more, and the window may be taken over anew. So it is
/// when the first look finds the screen streamed.
#[test]
fn ios_window_h4_a_phone_gone_or_plugged_in_again_gives_the_control_back() {
    let phone = Phone::start();
    let window = phone.window();
    let gone = [(unplugged(), "not_on_usb"), (plugged(4), "plugged_again")];
    for (answered, state) in &gone {
        for presses in [true, false] {
            let control_id = phone.takes(&window);
            let basis = phone.refreshed(&window, control_id, true);
            phone.acib.then("devices", answered.clone());
            let action = if presses {
                on_frame(basis, TAP)
            } else {
                Control::Refresh { control_id }
            };
            assert_unready(&phone.call(&window, action), state, [None; 2]);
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

/// No finger lands on a picture of an iPhone more than ten seconds old. A gesture's command may take
/// three seconds before its press and nothing calls it back, so it starts only within seven seconds
/// of the capture, not within the three of the other devices, and the refreshed picture says that
/// time to the console. The age is the one as the command would start: what the questions before it
/// took counts. Too old, no command of a gesture starts, whatever was asked before it, the refusal
/// says that the picture is stale, and the control stays for the next one. A gesture is sent only
/// while what is left of the control and of the window is more than the time until its latest lift,
/// what its command does before the press included; one that does not fit is refused before anything
/// but the phone's presence is asked.
#[test]
fn ios_window_h5_no_finger_lands_on_a_picture_over_ten_seconds_old_and_the_control_stays() {
    assert_eq!(
        STARTS_WITHIN_MS + actingcommand_device::ACIB_WINDOW_SETUP_MS,
        10_000
    );
    for (age_ms, asking_ms, sent) in [
        (3_500, 0, true),
        (STARTS_WITHIN_MS - 1, 0, true),
        (STARTS_WITHIN_MS, 0, false),
        (10_001, 0, false),
        (5_000, STARTS_WITHIN_MS - 5_001, true),
        (5_000, STARTS_WITHIN_MS - 5_000, false),
    ] {
        let case = format!("{age_ms} + {asking_ms}");
        let phone = Phone::start();
        let window = phone.window();
        let control_id = phone.takes(&window);
        let basis = phone.refreshed(&window, control_id, true);
        let Answer::Refreshed {
            expires_at_unix_ms, ..
        } = basis
        else {
            panic!("a refreshed frame: {basis:?}");
        };
        let taken_at = phone.clock.sample().expect("time").unix_ms;
        assert_eq!(expires_at_unix_ms, taken_at + STARTS_WITHIN_MS);

        phone.clock.advance(age_ms);
        // The read of the orientation, the last question before the gesture, takes `asking_ms`.
        if asking_ms > 0 {
            let clock = Arc::clone(&phone.clock);
            phone
                .acib
                .meanwhile("orientation", move || clock.advance(asking_ms));
        }
        if sent {
            phone.presses(&window, basis, TAP, "tap");
            assert_eq!(phone.asked(), ["devices", "orientation", "tap"], "{case}");
        } else {
            // One too old already as the gesture comes is refused before the grant is renewed for it:
            // nothing is asked of the phone.
            let asked: &[&str] = if asking_ms > 0 {
                phone.acib.then("devices", plugged(3));
                phone.acib.then("orientation", turned("landscape_right"));
                &["devices", "orientation"]
            } else {
                &[]
            };
            assert_refused(
                &phone.call(&window, on_frame(basis, TAP)),
                "live_view_control_frame_stale",
            );
            assert_eq!(phone.asked(), asked, "{case}: no gesture");
            phone.assert_stays(&window, control_id);
        }
        phone.close();
    }

    for (left_ms, sent) in [(TAP_LASTS_MS + 1, true), (TAP_LASTS_MS, false)] {
        let phone = Phone::start();
        let window = phone.window();
        // It has no video to act on (since 0.12.206).
        assert_refused(
            &phone.call(&window, Control::TakeOverVideo {}),
            "live_view_control_unsupported",
        );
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

/// How old the picture may be is the configuration's (since 0.12.206, `actingd-config` 84): with
/// `live_view.control.ios_picture_max_age_ms` at twenty seconds a gesture's command starts within
/// seventeen of the capture, the three it may take before its press off it as before, and at the least
/// the key takes, four, within one. The other devices' key changes nothing here.
#[test]
fn ios_window_h9_the_configured_age_less_what_a_gesture_may_take_is_the_time_to_press() {
    for (age_ms, starts_within_ms) in [(20_000, 17_000), (4_000, 1_000)] {
        for (late_ms, sent) in [(starts_within_ms - 1, true), (starts_within_ms, false)] {
            let case = format!("{age_ms} ms, pressed at {late_ms}");
            let phone = Phone::start_controlled(json!({
                "ios_picture_max_age_ms": age_ms,
                "picture_max_age_ms": 500,
            }));
            let window = phone.window();
            let control_id = phone.takes(&window);
            let basis = phone.refreshed(&window, control_id, true);
            let Answer::Refreshed {
                expires_at_unix_ms, ..
            } = basis
            else {
                panic!("a refreshed frame: {basis:?}");
            };
            let taken_at = phone.clock.sample().expect("time").unix_ms;
            assert_eq!(expires_at_unix_ms, taken_at + starts_within_ms, "{case}");
            phone.clock.advance(late_ms);
            if sent {
                phone.presses(&window, basis, TAP, "tap");
                assert_eq!(phone.asked(), ["devices", "orientation", "tap"], "{case}");
            } else {
                assert_refused(
                    &phone.call(&window, on_frame(basis, TAP)),
                    "live_view_control_frame_stale",
                );
                assert!(phone.asked().is_empty(), "{case}: no gesture");
                phone.assert_stays(&window, control_id);
            }
            phone.close();
        }
    }
}

/// Whether `outcome`, or a cause of it however deep, is `input_ios_failed` for `problem`.
fn says_why(outcome: &actingcommand_contract::outcome::Outcome, problem: &str) -> bool {
    (outcome.code().as_str() == "input_ios_failed"
        && values(outcome)["ios_input_problem"] == json!(problem))
        || outcome
            .causes()
            .iter()
            .any(|link| says_why(link.outcome(), problem))
}

/// A gesture whose one command is known to have pressed nothing is denied, recorded as not
/// performed, with why: with its own code, or, when it ran out of the time before its press, as a
/// stale picture. So is an action before which the phone could not be looked for, or, at the first
/// look, its screen not read. Each costs the picture at most: nothing is asked of the phone a second
/// time, and the same control refreshes and presses on.
#[test]
fn ios_window_h8_a_gesture_that_pressed_nothing_and_a_phone_not_read_keep_the_control() {
    let phone = Phone::start();
    let window = phone.window();
    let control_id = phone.takes(&window);
    let mut first = true;
    for (answered, code, problem) in [
        (
            refused("tap", "stream_start_failed"),
            "input_backend_operation_failed",
            "ios_stream_start_failed",
        ),
        (
            refused("tap", "usb_device_missing"),
            "input_backend_operation_failed",
            "ios_device_not_listed",
        ),
        (
            line_answer(
                "{\"command\":\"tap\",\"gesture\":{\"cleared\":true,\"pressed\":false,\"reports\":0},\"problem\":\"no_time_left\"}",
                false,
            ),
            "live_view_control_frame_stale",
            "ios_no_time_left",
        ),
    ] {
        let basis = phone.refreshed(&window, control_id, std::mem::take(&mut first));
        phone.acib.then("devices", plugged(3));
        phone.acib.then("orientation", turned("landscape_right"));
        phone.acib.then("tap", answered);
        let denied = phone.call(&window, on_frame(basis, TAP));
        assert_refused(&denied, code);
        let recorded = failed_press(&phone.host, &denied, EffectDisposition::NotPerformed);
        assert!(says_why(&recorded, problem), "{problem}: {recorded:?}");
        assert!(says_why(denied.outcome(), problem), "{problem}: {denied:?}");
        assert_eq!(
            phone.asked(),
            ["devices", "orientation", "tap"],
            "{problem}: asked once"
        );
        phone.assert_stays(&window, control_id);
    }

    for presses in [true, false] {
        let basis = phone.refreshed(&window, control_id, false);
        phone
            .acib
            .then("devices", refused("devices", "usbmuxd_unreachable"));
        let action = if presses {
            on_frame(basis, TAP)
        } else {
            Control::Refresh { control_id }
        };
        assert_unready(
            &phone.call(&window, action),
            "unread",
            [
                Some("ios_device_service_unreachable"),
                Some("usbmuxd_unreachable"),
            ],
        );
        assert_eq!(phone.asked(), ["devices"]);
        phone.assert_stays(&window, control_id);
    }

    assert!(matches!(
        answer(&phone.call(&window, Control::Release { control_id })),
        Answer::Released { .. }
    ));
    let control_id = phone.takes(&window);
    phone.acib.then("devices", plugged(3));
    phone
        .acib
        .then(USB_ONLY_PROBE, refused("hid_probe", "tunnel_failed"));
    assert_unready(
        &phone.call(&window, Control::Refresh { control_id }),
        "unread",
        [Some("ios_tunnel_failed"), Some("tunnel_failed")],
    );
    assert_eq!(phone.asked(), ["devices", "hid-probe"]);
    phone.refreshed(&window, control_id, true);
    phone.close();
}

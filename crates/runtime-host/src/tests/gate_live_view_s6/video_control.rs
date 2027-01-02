// SPDX-License-Identifier: AGPL-3.0-only

// Control on a window's live video itself (since 0.12.206; `runtime-client` 57; contracts/live-view.md,
// "Control on the live video"), on this gate's phone and on its paired emulator. Their touch answers
// what screen it lands on and looks at it again before the finger, as the two real ones do; what
// happens on the device at that very moment is the test's (`screen_press_hook`). The clock of the
// computer shows an hour when the Runtime starts, as it always shows something: what a window times on
// that clock and what the Runtime counts from its start are not the same.
// - s6_v1: the takeover opens the touch alone and takes no picture; the window stays live through it,
//   through a poll and through a press. The actions of the other kind of control are refused under
//   either, and both the control and its basis stay.
// - s6_v2: a tap, a hold and a drag land on the pixels shown, scaled and cropped; each is one input of
//   its own, whose intent names the picture; the record of what it was made on lies between the intent
//   and the commit, which is the receipt's terminal. Two presses on one frame are both made, and name
//   one picture. Both pictures of a press are stored, the later one with its action.
// - s6_v3: an application on another display than the main one: no takeover, and no press if it moved
//   there since. A touch that does not open, or does not say its screen: no takeover, the touch's own
//   code. A phone may take its pictures another way than its touch.
// - s6_v4: a phone turned by half a turn is not pressed on, one turned to its side is not until the
//   window shows it, and each refusal leaves the window the phone and the next press the new screen. A
//   turn the window shows by now takes no press: the first one on the new picture is made.
// - s6_v5: a screen that stands still may be pressed on for ever and held for long; a frame too old, a
//   video too far behind and a screen that changed under a long hold are refused, before the intent or,
//   if it happens only then, just before the finger. The picture of a press refused there is stored.
//   When the video was gone for a while, the frame it left is refused and the new one's is not.
// - s6_v6: a hold longer than the touch can make is refused before anything is written, on a phone and
//   on an emulator. One that fits into an emulator's command, and no more once it is about to begin, is
//   refused with the code of s6_v19 and what was left, the session open, and is made when it is made again.
// - s6_v7: once the session that read the screen is gone, whoever closed it, the next press confirms the
//   device and reads the screen again; turned meanwhile, it is not pressed on, unless the window shows
//   the turn; with somebody at the device it is not waited for. A capture that another work's look left
//   failed takes neither this control nor its takeover away, and does a takeover on pictures.
// - s6_v8: an emulator that is another one by then is given back. Another window's check under way is
//   waited for by asking again, at the takeover and at a press.
// - s6_v9: presence renews the grant as long as it may and no longer, a press counts it anew, and with a
//   time of 0 it never does. A refused press renews nothing.
// - s6_v10: over a real connection: a press is made, and none once the connection is gone. A person's
//   pause stays as it was.
// - s6_v11: every end of the control takes the later picture that was not due yet, and the next control
//   begins anew.
// - s6_v12: the disk's gate closed: no takeover; a press is made without a picture and says so, as with
//   every place taken. A frame whose picture was let go is pictured by the next one.
// - s6_v13: behind a run, beside another window and from another connection nothing is pressed; a gesture
//   past the picture or not supported is refused without an intent, and one that is not over when the
//   window's lease is keeps the window and is made.
// - s6_v14: an emulator that turns after it said its screen is not pressed on by a frame of before. The
//   press on the turned picture asks it for its screen and nobody whether it is still the same one.
// - s6_v15: what happens once a press was aimed: its session closes, and it is recorded as not made, the
//   control stays and the next one is made; the window turns to another picture and keeps none of
//   before, and the press says that it has none.
// - s6_v16: on its way to the finger a press meets the phone's link gone for a moment, or the lease asked
//   for by who comes first: it is not made, and the control is over.
// - s6_v17: in a window whose lease is six seconds a hold of eight and the longest drag there is are made,
//   and the window lasts for them: afterwards it ends the margin after the gesture, and after a tap it had
//   the time for when it would have ended without.
// - s6_v18: a drag that no window lasts for is refused with a code of its own and what it has to stay
//   under, by the margin the file sets; neither the window nor the hold lasts longer for it, and the next
//   press is made without a word in between.
// - s6_v19: a hold whose margin went by on its way is refused with another code and what was left, once it
//   was aimed, once its intent was written or just before the finger alike; its session stays open, the
//   next press is made without a word in between, and with a millisecond more it is made itself.
// - s6_v20: a phone lent out once a press was aimed is given back with it, all the way: no lease is left,
//   and with the phone back the control is none any more.

use super::super::gate_513_hot2::{MIB, Volumes, pair};
use super::super::instance_workers::wait_until;
use super::*;
use crate::codes::LiveViewCode;
use actingcommand_contract::{
    ActionId, CaptureRotation, LiveViewPressPicture as Pictured,
    LiveViewPressUnpictured as Unpictured,
};
use actingcommand_device::InputScreenState;
use actingcommand_live_view_surface::{LiveFrame, SurfaceReader};

/// What the computer's clock shows as the Runtime starts.
const BEGAN_MS: u64 = 3_600_000;
/// The shipped `live_view.control.video_max_lag_ms` and `changed_gesture_max_ms`.
const LAG_MS: u64 = 3_000;
/// The shipped `live_view.control.picture_after_ms`.
const AFTER_MS: u64 = 400;
/// The shipped `live_view.control.press_margin_ms`.
const MARGIN_MS: u64 = 5_000;
/// How long the lease of a window is whose console names none ([`Video::brief`]).
const BRIEF_MS: u64 = 6_000;
const OUTLASTS: &str = "live_view_control_gesture_outlasts_window";
const RAN_OUT: &str = "live_view_control_time_ran_out";
const TAP: Gesture = Gesture::Tap { x: 3, y: 2 };
/// The device on its side, as its video shows it.
const TURNED: (u32, u32) = (FRAME.1, FRAME.0);

/// What a press waits in where a test has it wait.
type Wait = Box<dyn FnOnce() + Send>;

fn hold(duration_ms: u64) -> Gesture {
    Gesture::LongTap {
        x: 3,
        y: 2,
        duration_ms,
    }
}

fn drag(duration_ms: u64) -> Gesture {
    Gesture::Swipe {
        from_x: 1,
        from_y: 1,
        to_x: 9,
        to_y: 5,
        duration_ms,
    }
}

/// The two lengths a refusal says: the gesture's, and the one it has to stay under.
fn lengths(required_ms: u64, limit_ms: u64) -> Value {
    json!({
        "required_ms": required_ms,
        "limit_ms": limit_ms,
    })
}

/// A screen of the phone, the one its touch lands on.
fn screen(size: (u32, u32), rotation: CaptureRotation) -> InputScreenState {
    InputScreenState {
        width: size.0,
        height: size.1,
        rotation: Some(rotation),
        display_id: Some(0),
        main_display: true,
    }
}

/// What a press answers.
#[derive(Debug, Clone, Copy)]
struct Pressed {
    action: ActionId,
    picture: Pictured,
    expires_at_unix_ms: u64,
}

fn pressed(receipt: &RuntimeReceipt) -> Pressed {
    let Answer::Pressed {
        action_id,
        picture,
        expires_at_unix_ms,
        ..
    } = answer(receipt)
    else {
        panic!("the press is made: {receipt:?}");
    };
    Pressed {
        action: action_id,
        picture,
        expires_at_unix_ms,
    }
}

/// The phone, whose video shows the whole screen, on a host as `arranged` whose file holds `control` as
/// `live_view.control`, the grant [`GRANT_MS`] long.
fn phone(
    console: u64,
    mut control: Value,
    arranged: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
) -> Managed {
    control["hold_ms"] = json!(GRANT_MS);
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, BEGAN_MS));
    let managed = Managed::start_from(clock, console, true, |settings| {
        arranged(settings).with_config_manifest(section(json!({ "control": control })))
    });
    managed.displays.script().cropped = Some((FRAME, FRAME));
    managed
}

/// A device's window on its live video, and the console at it.
struct Video {
    managed: Managed,
    window: LiveViewOpened,
    reader: SurfaceReader,
}

impl Video {
    fn phone(console: u64, control: Value) -> Self {
        Self::on(phone(console, control, |settings| settings))
    }

    /// The paired emulator, whose name and port its Manager answers once, for the window's own check.
    fn emulator(console: u64) -> Self {
        let root = TempDir::new().expect("tempdir");
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, BEGAN_MS));
        let displays = FakeDisplays::default();
        displays.script().cropped = Some((FRAME, FRAME));
        let (state, host) = paired_emulator(&root, &clock, &displays);
        answers(&state);
        Self::on(Managed {
            root,
            clock,
            state,
            displays,
            log: Arc::new(StreamLog::default()),
            host,
            ids: IdentifierIssuer::new().expect("identifier issuer"),
            console: connection(console),
        })
    }

    /// The phone, in a window whose lease is [`BRIEF_MS`].
    fn brief(console: u64, control: Value) -> Self {
        let managed = phone(console, control, |settings| settings);
        let request = LiveViewRequest {
            ttl_ms: BRIEF_MS,
            ..window_request(&managed.host)
        };
        let window = open_of(&managed.host, &managed.ids, managed.console, ALIAS, request);
        Self::in_window(managed, window)
    }

    /// The first window of `managed`, live.
    fn on(managed: Managed) -> Self {
        let window = managed.window(managed.console);
        Self::in_window(managed, window)
    }

    /// `window`, live.
    fn in_window(managed: Managed, window: LiveViewOpened) -> Self {
        managed.live(&window);
        let reader = reader_of(&window);
        Self {
            managed,
            window,
            reader,
        }
    }

    fn host(&self) -> &RuntimeHost {
        &self.managed.host
    }

    fn state(&self) -> &FakeState {
        &self.managed.state
    }

    fn call(&self, action: Control) -> RuntimeReceipt {
        self.managed.command(self.window.view_id, action)
    }

    /// The window takes the device over on its video.
    fn take(&self) -> RequestId {
        held(&self.call(Control::TakeOverVideo {}))
    }

    /// The frame the window shows.
    fn frame(&self) -> LiveFrame {
        latest_frame(&self.reader)
    }

    /// A picture of the whole `display`, all `value`, comes and the window shows it: its frame.
    fn shows(&self, display: (u32, u32), value: u8) -> LiveFrame {
        self.managed.clock.advance(INTERVAL_AT_60);
        self.managed.displays.stream().shows(display, value);
        let status = || self.managed.status(&self.window);
        wait_until_or(
            "the window to show the picture",
            || {
                status();
                all_of(&self.frame(), value)
            },
            || format!("{:?}", status()),
        );
        self.frame()
    }

    fn press(&self, control_id: RequestId, on: &LiveFrame, gesture: Gesture) -> RuntimeReceipt {
        self.call(Control::Press {
            control_id,
            frame_seq: on.frame_seq,
            geometry_seq: on.geometry_seq,
            gesture,
        })
    }

    /// The window still has the device, and a poll says so without taking its video away.
    fn assert_stays(&self, control_id: RequestId) {
        assert_eq!(held(&self.call(Control::Poll { control_id })), control_id);
        assert_eq!(
            self.managed.claims(),
            (Some(ClaimKind::ClientLease), vec![])
        );
        assert_eq!(self.managed.status(&self.window).state, LiveViewState::Live);
    }

    /// `receipt` refuses a press with `code` and the values `said`, without an intent: nothing of it
    /// was written, pictured or sent, and the window still has the device.
    fn assert_unsent(
        &self,
        control_id: RequestId,
        receipt: &RuntimeReceipt,
        code: &str,
        said: &Value,
    ) {
        assert_refused(receipt, code);
        assert_says(receipt.outcome(), said);
        assert!(
            of_request(self.host(), receipt.request_id())
                .iter()
                .all(|record| !matches!(
                    record.event_type(),
                    EventType::InputIntent | EventType::CaptureRequested
                ) && record
                    .payload()
                    .outcome()
                    .is_none_or(|outcome| !outcome.is(LiveViewCode::PressMapped))),
            "{receipt:?}"
        );
        self.assert_stays(control_id);
    }

    /// `receipt` refuses a press with `code` and the values `said` just before the finger: its input is
    /// recorded as not performed, and the window still has the device.
    fn assert_held_back(
        &self,
        control_id: RequestId,
        receipt: &RuntimeReceipt,
        code: &str,
        said: &Value,
    ) {
        assert_refused(receipt, code);
        let recorded = failed_press(self.host(), receipt, EffectDisposition::NotPerformed);
        assert_eq!(recorded.code().as_str(), code);
        assert_says(&recorded, said);
        self.assert_stays(control_id);
    }

    /// When the window's grant ends, on the Runtime's own clock.
    fn end(&self) -> Option<u64> {
        self.host()
            .active_lease_end_for_test(ALIAS)
            .expect("the lease")
    }

    /// What the Runtime's own clock shows.
    fn ms(&self) -> u64 {
        self.managed.clock.monotonic_ms() - BEGAN_MS
    }

    /// `ms` pass while the console keeps the window.
    fn pass(&self, ms: u64) {
        pass(&self.managed, self.window.view_id, ms);
    }

    /// What the computer's clock shows now.
    fn now(&self) -> u64 {
        self.managed.clock.sample().expect("the clock").unix_ms
    }

    /// The window lasts until `end_unix_ms` with nobody renewing it, and not a millisecond longer.
    fn assert_ends_at(&self, end_unix_ms: u64) {
        let left = end_unix_ms - self.now();
        self.managed.clock.advance(left - 1);
        let status = self.managed.status(&self.window);
        assert_eq!((status.state, status.end), (LiveViewState::Live, None));
        self.managed.clock.advance(1);
        let status = self.managed.status(&self.window);
        assert_eq!(status.end, Some(LiveViewEnd::Expired));
    }

    /// `happens` on the device while the next press waits for its last look.
    fn meanwhile(&self, happens: impl FnOnce() + Send + 'static) {
        *self
            .state()
            .screen_press_hook
            .lock()
            .expect("the device's moment") = Some(Box::new(happens));
    }

    /// A tap on `on` that waits where `stops` puts the wait it is given, until `happens` is over.
    fn tap_while(
        &self,
        control_id: RequestId,
        on: &LiveFrame,
        stops: impl FnOnce(Wait),
        happens: impl FnOnce(),
    ) -> RuntimeReceipt {
        let (arrived, got_there) = mpsc::channel();
        let (release, go_on) = mpsc::channel::<()>();
        stops(Box::new(move || {
            arrived.send(()).expect("the press got there");
            go_on.recv_timeout(GATE_WAIT).expect("the press goes on");
        }));
        let (host, ids, console) = (self.host(), &self.managed.ids, self.managed.console);
        let tap = control(
            self.window.view_id,
            Control::Press {
                control_id,
                frame_seq: on.frame_seq,
                geometry_seq: on.geometry_seq,
                gesture: TAP,
            },
        );
        thread::scope(|scope| {
            let press = scope.spawn(move || send(host, ids, console, tap));
            got_there
                .recv_timeout(GATE_WAIT)
                .expect("the press gets there");
            happens();
            release.send(()).expect("the press waits");
            press.join().expect("the press is answered")
        })
    }

    /// [`Self::tap_while`] of a press that waits once it was aimed.
    fn tap_once_aimed(
        &self,
        control_id: RequestId,
        on: &LiveFrame,
        happens: impl FnOnce(),
    ) -> RuntimeReceipt {
        let stops = |wait: Wait| {
            self.host()
                .run_on_next_aimed_press_for_test(wait)
                .expect("the next press");
        };
        self.tap_while(control_id, on, stops, happens)
    }

    fn lands_on(&self, screen: InputScreenState) {
        *self
            .state()
            .input_screen
            .lock()
            .expect("the touch's screen") = Some(screen);
    }

    /// How often the touch was opened, the capture was, a picture was taken, and the touch was asked for
    /// its screen alone.
    fn uses(&self) -> [usize; 4] {
        let state = self.state();
        [
            &state.open_count,
            &state.capture_open_count,
            &state.capture_count,
            &state.screen_reads,
        ]
        .map(|count| count.load(Ordering::Acquire))
    }

    /// The pictures stored for the press `request`, once there are `count`: whether each names an
    /// action.
    fn stored(&self, request: RequestId, count: usize) -> Vec<Option<ActionId>> {
        let read = || {
            of_request(self.host(), request)
                .iter()
                .filter(|record| record.event_type() == EventType::CaptureCompleted)
                .map(|record| record.links().action_id().copied())
                .collect::<Vec<_>>()
        };
        wait_until_or(
            "the pictures of a press",
            || read().len() >= count,
            || format!("{:?}", read()),
        );
        let stored = read();
        assert_eq!(stored.len(), count);
        stored
    }

    fn done(self) {
        assert!(self.host().fatal_error().expect("health").is_none());
        self.managed.host.close().expect("close host");
    }
}

/// The emulator's Manager answers once more, and it is the one the window was opened on.
fn answers(state: &FakeState) {
    state
        .emulator
        .script_read(emulator_controller::running_state(FAKE_EMULATOR_ADB_PORT));
}

/// `outcome` has every value of `said`.
fn assert_says(outcome: &Outcome, said: &Value) {
    for (key, value) in said.as_object().expect("the values") {
        assert_eq!(outcome.value(key), Some(value), "{key} of {outcome:?}");
    }
}

/// What the press `request` was made on, as its one record says.
fn mapped(host: &RuntimeHost, request: RequestId) -> (PersistedEvent, Value) {
    let records = of_request(host, request)
        .into_iter()
        .filter_map(|record| {
            let said = record
                .payload()
                .outcome()
                .filter(|outcome| outcome.is(LiveViewCode::PressMapped))
                .map(values)?;
            Some((record, said))
        })
        .collect::<Vec<_>>();
    let [one] = records.as_slice() else {
        panic!("one record of what was pressed on: {records:?}");
    };
    one.clone()
}

/// Whether the intent of the press `request` names a picture.
fn names_a_picture(host: &RuntimeHost, request: RequestId) -> bool {
    of_request(host, request)
        .iter()
        .find_map(|record| match record.payload() {
            EventPayload::Input(InputPayload::Intent(intent)) => {
                let press = intent.provenance().expect("the press");
                Some(press.before_frame_id.is_some())
            }
            _ => None,
        })
        .expect("the intent of the press")
}

#[test]
fn s6_v1_a_takeover_on_the_video_leaves_it_going_and_takes_no_action_of_the_other_kind() {
    let video = Video::phone(4_730, json!({}));
    let host = video.host();
    host.close_session_for_test(ALIAS)
        .expect("fresh touch open");
    let before = video.uses();
    let control_id = video.take();
    let [opened, captures_opened, captured, read] = before;
    let now = [opened + 1, captures_opened, captured, read + 1];
    assert_eq!(video.uses(), now, "the touch alone, and its screen");
    video.assert_stays(control_id);

    // The video goes on, and a press leaves it going.
    let frame = video.shows(FRAME, 20);
    assert_eq!(frame.meta.source, FrameSource::Stream);
    pressed(&video.press(control_id, &frame, TAP));
    video.assert_stays(control_id);
    video.shows(FRAME, 21);
    assert_eq!(
        video.managed.displays.closes(),
        0,
        "its stream is still open"
    );
    assert_eq!(video.uses(), now, "no picture was asked for");

    // What a control on pictures asks is nothing to this one, and it goes on.
    let no_picture = *video
        .managed
        .ids
        .mint_frame_id()
        .expect("a frame id")
        .transport();
    let frame = video.frame();
    for action in [
        Control::Refresh { control_id },
        Control::Input {
            control_id,
            frame_id: no_picture,
            frame_seq: frame.frame_seq,
            geometry_seq: frame.geometry_seq,
            gesture: TAP,
        },
    ] {
        assert_refused(&video.call(action), "live_view_control_invalid");
        video.assert_stays(control_id);
    }
    assert_eq!(video.uses(), now);
    pressed(&video.press(control_id, &frame, TAP));
    assert!(matches!(
        answer(&video.call(Control::Release { control_id })),
        Answer::Released { .. }
    ));
    assert_eq!(video.managed.claims(), (None, vec![]));

    // And the other way round: the picture it waits to be pressed on is still good.
    let control_id = held(&video.call(Control::TakeOver {}));
    let basis = answer(&video.call(Control::Refresh { control_id }));
    for action in [
        Control::Press {
            control_id,
            frame_seq: frame.frame_seq,
            geometry_seq: frame.geometry_seq,
            gesture: TAP,
        },
        Control::Presence { control_id },
    ] {
        assert_refused(&video.call(action), "live_view_control_invalid");
    }
    let input = video.call(on_frame(basis, TAP));
    assert!(
        matches!(input.result(), Some(RuntimeResult::InputCommitted { .. })),
        "{input:?}"
    );
    assert_eq!(
        gestures(&video.managed),
        vec![InputAction::Tap { x: 3, y: 2 }; 3]
    );
    video.done();
}

#[test]
fn s6_v2_each_gesture_lands_where_it_was_made_and_is_an_input_with_its_pictures() {
    /// The phone's screen, and the picture of its video, which leaves four rows above and below out.
    const SCREEN: (u32, u32) = (2_400, 1_080);
    const PICTURE: (u32, u32) = (2_400, 1_072);

    let managed = phone(4_731, json!({}), |settings| settings);
    *managed
        .state
        .physical_task_extent
        .lock()
        .expect("phone size") = Some(SCREEN);
    managed.displays.script().cropped = Some((PICTURE, SCREEN));
    let video = Video::on(managed);
    let host = video.host();
    let frame = video.frame();
    let (width, height) = (frame.meta.image.width(), frame.meta.image.height());
    assert_eq!(width, 1_280, "the window's picture is a smaller one");
    // The pixel of the phone one of the window's was sampled from.
    let place = |x: u32, y: u32| {
        let pixel = |at: u32| i32::try_from(at).expect("a pixel of the phone");
        (
            pixel(x * PICTURE.0 / width),
            pixel(y * PICTURE.1 / height + 4),
        )
    };
    let control_id = video.take();
    video.pass(5_000);

    let last = (width - 1, height - 1);
    let first = video.press(
        control_id,
        &frame,
        Gesture::Tap {
            x: last.0,
            y: last.1,
        },
    );
    let made = pressed(&first);
    let Pictured::Bound {
        frame_id,
        frame_seq,
    } = made.picture
    else {
        panic!("the picture of the frame: {made:?}");
    };
    assert_eq!(frame_seq, frame.frame_seq);
    assert_eq!(
        made.expires_at_unix_ms,
        POLICY_NOW_UNIX_MS + GRANT_MS,
        "the end of the grant"
    );
    let (at, said) = mapped(host, first.request_id());
    let device = place(last.0, last.1);
    assert_eq!(device.0, 2_398, "the column the last one was sampled from");
    assert_says(
        at.payload().outcome().expect("its values"),
        &json!({
            "frame_seq": frame.frame_seq,
            "geometry_seq": frame.geometry_seq,
            "source_seq": 1,
            "picture_frame_seq": frame.frame_seq,
            "image_width": width,
            "image_height": height,
            "video_width": PICTURE.0,
            "video_height": PICTURE.1,
            "screen_width": SCREEN.0,
            "screen_height": SCREEN.1,
            "crop_left": 0,
            "crop_top": 4,
            "press_points": [{
                "image_x": last.0, "image_y": last.1,
                "device_x": device.0, "device_y": device.1,
            }],
            "video_lag_ms": 0,
            "frame_age_ms": 5_000,
            "live_view_press_picture": "bound",
        }),
    );
    assert!(
        said.get("superseded_ms").is_none(),
        "the screen stood still"
    );

    // One input of its own, and the receipt ends with it: no record of the command beside.
    let records = of_request(host, first.request_id());
    let one = |kind: EventType| {
        let found = records
            .iter()
            .filter(|record| record.event_type() == kind)
            .collect::<Vec<_>>();
        let [one] = found.as_slice() else {
            panic!("one {kind:?}: {found:?}");
        };
        (*one).clone()
    };
    let (intent, committed) = (one(EventType::InputIntent), one(EventType::InputCommitted));
    assert!(intent.sequence() < at.sequence() && at.sequence() < committed.sequence());
    for record in [&intent, &at, &committed] {
        assert_eq!(record.links().action_id(), Some(&made.action));
    }
    assert_eq!(
        first.terminal().expect("the input's own end").sequence,
        committed.sequence()
    );
    assert!(
        records
            .iter()
            .all(|record| record.event_type() != EventType::CommandValidated)
    );
    let EventPayload::Input(InputPayload::Intent(data)) = intent.payload() else {
        panic!("the intent: {intent:?}");
    };
    assert_eq!(
        data.provenance().expect("the press").before_frame_id,
        Some(frame_id)
    );

    // The same frame again, and what comes of it: its picture is stored once, and the second one is of
    // the last of them.
    video.managed.clock.advance(1_000);
    let (x, y) = (641, 289);
    let second = video.press(
        control_id,
        &frame,
        Gesture::LongTap {
            x,
            y,
            duration_ms: 700,
        },
    );
    let again = pressed(&second);
    assert_eq!(again.picture, made.picture, "one picture for both");
    assert_ne!(again.action, made.action);
    let (_, said) = mapped(host, second.request_id());
    assert_eq!(said["live_view_press_picture"], "shared");
    let third = video.press(
        control_id,
        &frame,
        Gesture::Swipe {
            from_x: 0,
            from_y: 0,
            to_x: x,
            to_y: y,
            duration_ms: 300,
        },
    );
    let swiped = pressed(&third);
    let (_, said) = mapped(host, third.request_id());
    assert_eq!(said["press_points"].as_array().map(Vec::len), Some(2));
    let (held_at, corner) = (place(x, y), place(0, 0));
    assert_eq!((held_at.0, corner), (1_201, (0, 4)));
    assert_eq!(
        gestures(&video.managed),
        [
            InputAction::Tap {
                x: device.0,
                y: device.1
            },
            InputAction::LongTap {
                x: held_at.0,
                y: held_at.1,
                duration_ms: 700
            },
            InputAction::Swipe {
                x1: corner.0,
                y1: corner.1,
                x2: held_at.0,
                y2: held_at.1,
                duration_ms: 300
            },
        ]
    );
    video.managed.displays.stream().publish(PICTURE, 90);
    video.managed.clock.advance(AFTER_MS);
    assert_eq!(video.stored(first.request_id(), 1), [None]);
    let pictured = of_request(host, first.request_id())
        .into_iter()
        .find(|record| record.event_type() == EventType::CaptureRequested)
        .expect("the picture's first record");
    assert!(
        at.sequence() < pictured.sequence(),
        "the picture was handed over behind the record of what was pressed on"
    );
    assert_eq!(
        video.stored(third.request_id(), 1),
        [Some(swiped.action)],
        "what came of it"
    );
    video.done();
}

#[test]
fn s6_v3_a_device_whose_touch_lands_elsewhere_or_says_no_screen_is_not_taken_over() {
    let elsewhere = InputScreenState {
        display_id: Some(7),
        main_display: false,
        ..screen(FRAME, CaptureRotation::R0)
    };
    let video = Video::phone(4_732, json!({}));
    video.lands_on(elsewhere);
    let refused = video.call(Control::TakeOverVideo {});
    assert_refused(&refused, "live_view_control_other_display");
    assert_eq!(video.managed.claims(), (None, vec![]));
    assert_eq!(
        video.managed.status(&video.window).state,
        LiveViewState::Live
    );

    // The application moves there while a press is on its way, and comes back.
    video.lands_on(screen(FRAME, CaptureRotation::R0));
    let control_id = video.take();
    let frame = video.frame();
    let closes = video.state().close_count.load(Ordering::Acquire);
    let state = Arc::clone(&video.managed.state);
    video.meanwhile(move || {
        *state.input_screen.lock().expect("the touch's screen") = Some(elsewhere);
    });
    let refused = video.press(control_id, &frame, TAP);
    video.assert_held_back(
        control_id,
        &refused,
        "live_view_control_other_display",
        &json!({}),
    );
    assert_eq!(
        video.state().close_count.load(Ordering::Acquire),
        closes,
        "its session stays open"
    );
    assert!(gestures(&video.managed).is_empty());
    video.lands_on(screen(FRAME, CaptureRotation::R0));
    pressed(&video.press(control_id, &frame, TAP));
    video.done();

    // Its touch is somebody else's, or does not answer: the touch's own code, and the phone is back.
    for open in [true, false] {
        let video = Video::phone(4_733, json!({}));
        video
            .host()
            .close_session_for_test(ALIAS)
            .expect("fresh touch open");
        let state = video.state();
        let code = if open {
            *state.input_open_error.lock().expect("the open") =
                Some(acipb_open_failure(AcipbProblem::WriterBusy, ALIAS));
            "device_in_use"
        } else {
            *state.screen_read_error.lock().expect("the read") =
                Some(DeviceError::transient("the touch says no screen"));
            "input_backend_operation_failed"
        };
        let closes = state.close_count.load(Ordering::Acquire);
        let failed = video.call(Control::TakeOverVideo {});
        assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
        assert_eq!(failed.outcome().code().as_str(), code);
        assert_eq!(video.managed.claims(), (None, vec![]));
        if !open {
            assert_eq!(
                state.close_count.load(Ordering::Acquire),
                closes + 1,
                "a touch that failed is closed"
            );
        }
        video.done();
    }

    // Its pictures come another way than its touch. That was none for a control on pictures; here none
    // is pressed on.
    let video = Video::phone(4_734, json!({}));
    *video.state().backends.lock().expect("the backends") =
        Some(("acipb".to_owned(), "scrcpy".to_owned()));
    assert_refused(
        &video.call(Control::TakeOver {}),
        "live_view_control_unsupported",
    );
    let control_id = video.take();
    pressed(&video.press(control_id, &video.frame(), TAP));
    *video.state().backends.lock().expect("the backends") =
        Some(("maatouch".to_owned(), "scrcpy".to_owned()));
    assert!(matches!(
        answer(&video.call(Control::Release { control_id })),
        Answer::Released { .. }
    ));
    assert_refused(
        &video.call(Control::TakeOverVideo {}),
        "live_view_control_unsupported",
    );
    assert_eq!(gestures(&video.managed), [InputAction::Tap { x: 3, y: 2 }]);
    video.done();
}

#[test]
fn s6_v4_a_screen_that_was_turned_is_not_pressed_on_until_the_next_press() {
    let (geometry, unusable) = (
        "live_view_control_geometry_changed",
        "live_view_control_video_unusable",
    );
    let part = |part: &str| json!({ "live_view_geometry_part": part });

    let video = Video::phone(4_735, json!({}));
    let control_id = video.take();
    let frame = video.frame();

    // Half a turn, which no picture tells: held back, and the next press goes by it.
    video.lands_on(screen(FRAME, CaptureRotation::R180));
    let refused = video.press(control_id, &frame, TAP);
    video.assert_held_back(control_id, &refused, geometry, &part("rotation"));
    assert!(gestures(&video.managed).is_empty());
    pressed(&video.press(control_id, &frame, TAP));

    // To its side, and the window does not show it yet.
    video.lands_on(screen(TURNED, CaptureRotation::R90));
    let refused = video.press(control_id, &frame, TAP);
    video.assert_held_back(control_id, &refused, geometry, &part("size"));
    let refused = video.press(control_id, &frame, TAP);
    video.assert_unsent(
        control_id,
        &refused,
        unusable,
        &json!({"live_view_video_problem": "geometry_unknown"}),
    );
    // Now it does. The frame before is none to press on any more.
    let turned = video.shows(TURNED, 30);
    assert!(turned.geometry_seq > frame.geometry_seq);
    let refused = video.press(control_id, &frame, TAP);
    video.assert_unsent(control_id, &refused, geometry, &part("sequence"));
    let low = Gesture::Tap { x: 2, y: 15 };
    pressed(&video.press(control_id, &turned, low));

    // Back upright, seen in the window before any press met it: the phone is asked, says the same, and
    // the press is made. One on the picture of before is none.
    video.lands_on(screen(FRAME, CaptureRotation::R0));
    let upright = video.shows(FRAME, 31);
    let reads = video.uses()[3];
    let refused = video.press(control_id, &turned, low);
    video.assert_unsent(control_id, &refused, geometry, &part("sequence"));
    assert_eq!(video.uses()[3], reads);
    pressed(&video.press(control_id, &upright, TAP));
    assert_eq!(video.uses()[3], reads + 1);

    // The phone refuses the finger itself, for a screen that changed after it was read, and does not
    // say to what: it is asked before the next press.
    let moved = DeviceError::transient("the first Down was refused")
        .with_acipb_failure(
            AcipbFailure::of(AcipbProblem::LayoutChanged, handset_label(ALIAS))
                .with_pressed_nothing(),
        )
        .with_input_unsupported();
    *video.state().input_error_once.lock().expect("touch error") = Some(moved);
    let tried = gestures(&video.managed).len();
    let refused = video.press(control_id, &upright, TAP);
    video.assert_held_back(control_id, &refused, geometry, &part("rotation"));
    assert_eq!(gestures(&video.managed).len(), tried + 1, "once per try");
    pressed(&video.press(control_id, &upright, TAP));
    assert_eq!(video.uses()[3], reads + 2);
    assert_eq!(
        gestures(&video.managed),
        [
            InputAction::Tap { x: 3, y: 2 },
            InputAction::Tap { x: 2, y: 15 },
            InputAction::Tap { x: 3, y: 2 },
            InputAction::Tap { x: 3, y: 2 },
            InputAction::Tap { x: 3, y: 2 },
        ]
    );
    video.done();
}

#[test]
fn s6_v5_a_frame_too_old_is_refused_and_one_the_screen_stands_still_on_is_not() {
    /// The shipped `live_view.display_stream.retry_ms`: how long after a video ended the next is tried.
    const GONE_MS: u64 = 30_000;
    let code = "live_view_control_video_late";
    let late = |cause: &str, elapsed_ms: u64| {
        json!({
            "live_view_late_cause": cause,
            "elapsed_ms": elapsed_ms,
            "limit_ms": LAG_MS,
        })
    };
    let video = Video::phone(4_736, json!({}));
    let control_id = video.take();
    let stream = video.managed.displays.stream();

    // Nothing moves for 25 seconds.
    let still = video.frame();
    video.pass(25_000);
    pressed(&video.press(control_id, &still, TAP));
    pressed(&video.press(control_id, &still, hold(LAG_MS + 2_000)));

    // The screen changes. A hold made on what was there before is still played for three seconds.
    let next = video.shows(FRAME, 20);
    let held = video.press(control_id, &still, hold(LAG_MS));
    pressed(&held);
    let (_, said) = mapped(video.host(), held.request_id());
    assert_eq!(said["superseded_ms"], 0);
    let refused = video.press(control_id, &still, hold(LAG_MS + 1));
    video.assert_unsent(control_id, &refused, code, &late("gesture", LAG_MS + 1));
    // So is a tap for as long after it, and no longer.
    video.managed.clock.advance(LAG_MS);
    pressed(&video.press(control_id, &still, TAP));
    video.managed.clock.advance(1);
    let refused = video.press(control_id, &still, TAP);
    video.assert_unsent(control_id, &refused, code, &late("superseded", LAG_MS + 1));
    pressed(&video.press(control_id, &next, TAP));

    // A frame the window never showed.
    let unknown = LiveFrame {
        frame_seq: next.frame_seq + 100,
        ..video.frame()
    };
    let refused = video.press(control_id, &unknown, TAP);
    let cause = json!({"live_view_late_cause": "superseded", "limit_ms": LAG_MS});
    video.assert_unsent(control_id, &refused, code, &cause);
    assert!(refused.outcome().value("elapsed_ms").is_none());

    // The video is behind, until nothing more has come for as long.
    stream.late_by(Duration::from_millis(LAG_MS + 1));
    let behind = video.shows(FRAME, 21);
    let refused = video.press(control_id, &behind, TAP);
    video.assert_unsent(control_id, &refused, code, &late("behind", LAG_MS + 1));
    stream.quiet_for(Duration::from_millis(LAG_MS));
    pressed(&video.press(control_id, &behind, TAP));
    stream.late_by(Duration::ZERO);

    // What is right as it is asked for can be wrong by the time the finger would come down. From here on
    // the console keeps its window: all of this takes longer than the window's lease.
    let taps = gestures(&video.managed).len();
    let shown = video.shows(FRAME, 22);
    video.pass(2 * LAG_MS);
    let meanwhile = Arc::clone(&stream);
    video.meanwhile(move || {
        meanwhile.publish(FRAME, 23);
    });
    let refused = video.press(control_id, &shown, hold(LAG_MS + 1));
    video.assert_held_back(control_id, &refused, code, &late("gesture", LAG_MS + 1));
    let shown = video.shows(FRAME, 24);
    video.pass(2 * LAG_MS);
    let meanwhile = Arc::clone(&stream);
    video.meanwhile(move || {
        meanwhile.late_by(Duration::from_millis(LAG_MS + 1));
        meanwhile.publish(FRAME, 25);
    });
    let refused = video.press(control_id, &shown, TAP);
    video.assert_held_back(control_id, &refused, code, &late("behind", LAG_MS + 1));
    assert_eq!(gestures(&video.managed).len(), taps, "neither was made");
    assert_eq!(
        video.stored(refused.request_id(), 1),
        [None],
        "the picture of a press that was not made is there"
    );

    // No video any more: nothing to press on, and nobody takes the phone away for it.
    stream.late_by(Duration::ZERO);
    let shown = video.shows(FRAME, 26);
    stream.end();
    let status = || video.managed.status(&video.window);
    wait_until_or(
        "the window to lose its video",
        || status().state != LiveViewState::Live,
        || format!("{:?}", status()),
    );
    let refused = video.press(control_id, &shown, TAP);
    assert_refused(&refused, "live_view_control_video_unusable");
    assert_says(
        refused.outcome(),
        &json!({"live_view_video_problem": "not_live"}),
    );
    assert_eq!(
        video.managed.claims(),
        (Some(ClaimKind::ClientLease), vec![])
    );
    assert_eq!(gestures(&video.managed).len(), taps);

    // Half a minute later the window shows another video. The frame the one before left is of the same
    // size, but what the screen did in between nobody saw: it is as old as it is. The new one is good.
    video.managed.becomes(DisplayStreamForTest::Failed);
    video.pass(GONE_MS - 10_000);
    let there = video.call(Control::Presence { control_id });
    assert!(
        matches!(answer(&there), Answer::Present { .. }),
        "{there:?}"
    );
    video.pass(10_000);
    status();
    video.managed.live(&video.window);
    let back = video.frame();
    assert!(all_of(&back, 20), "the second video's first picture");
    assert_eq!(back.geometry_seq, shown.geometry_seq);
    let refused = video.press(control_id, &shown, TAP);
    video.assert_unsent(control_id, &refused, code, &late("superseded", GONE_MS));
    pressed(&video.press(control_id, &back, TAP));
    assert_eq!(gestures(&video.managed).len(), taps + 1);
    video.done();
}

#[test]
fn s6_v6_a_hold_longer_than_the_touch_can_make_is_refused_before_it_is_written() {
    /// What the phone's touch waits for a word of its session, and the fake emulator's input for its
    /// command; what of the latter is kept for the lift.
    const IDLE_MS: u64 = 10_000;
    const COMMAND_MS: u64 = 5_000;
    const LIFT_MS: u64 = 3_000;
    let code = "live_view_control_gesture_too_long";

    let video = Video::phone(4_737, json!({}));
    let control_id = video.take();
    let frame = video.frame();
    let limit = IDLE_MS - 1_000;
    // The last of them is one that no window lasts for either: what the touch can make is asked first.
    for too_long in [limit, 20_000, 30_000] {
        let refused = video.press(control_id, &frame, hold(too_long));
        video.assert_unsent(control_id, &refused, code, &lengths(too_long, limit));
    }
    pressed(&video.press(control_id, &frame, hold(limit - 1)));
    // A drag keeps talking to it.
    pressed(&video.press(control_id, &frame, drag(limit)));
    assert_eq!(gestures(&video.managed).len(), 2);
    video.done();

    let video = Video::emulator(4_738);
    video
        .state()
        .lift_reserve_ms
        .store(LIFT_MS, Ordering::Release);
    answers(video.state());
    let control_id = video.take();
    let frame = video.frame();
    let limit = COMMAND_MS - LIFT_MS;
    for gesture in [hold(limit), drag(limit)] {
        let refused = video.press(control_id, &frame, gesture);
        video.assert_unsent(control_id, &refused, code, &lengths(limit, limit));
    }
    pressed(&video.press(control_id, &frame, hold(limit - 1)));
    // A millisecond goes by before the finger, and the command would end a millisecond too soon.
    let closes = video.state().close_count.load(Ordering::Acquire);
    let clock = Arc::clone(&video.managed.clock);
    video.meanwhile(move || clock.advance(1));
    let refused = video.press(control_id, &frame, hold(limit - 1));
    let left = json!({"required_ms": limit - 1, "remaining_ms": limit - 1});
    video.assert_held_back(control_id, &refused, RAN_OUT, &left);
    assert_eq!(
        video.state().close_count.load(Ordering::Acquire),
        closes,
        "its session stays open"
    );
    assert_eq!(gestures(&video.managed).len(), 1);
    // The hold is none too long: made again as it was, it has all of a command's time.
    pressed(&video.press(control_id, &frame, hold(limit - 1)));
    assert_eq!(gestures(&video.managed).len(), 2);
    video.done();
}

#[test]
fn s6_v7_once_its_session_is_gone_a_press_asks_for_the_screen_again() {
    let video = Video::phone(4_739, json!({}));
    let control_id = video.take();
    let frame = video.frame();
    let managed = &video.managed;
    let observe_phone = || {
        send(
            &managed.host,
            &managed.ids,
            connection(4_740),
            RuntimeOperation::ObserveReadonly {
                instance_alias: ALIAS.to_owned(),
            },
        )
    };

    // Closed by somebody, and closed after another work's look at the phone failed.
    video
        .state()
        .transient_capture_failure
        .store(true, Ordering::Release);
    for failed_look in [false, true] {
        if failed_look {
            video.state().fail_capture.store(true, Ordering::Release);
            let failed = observe_phone();
            assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
            video.state().fail_capture.store(false, Ordering::Release);
        } else {
            video
                .host()
                .close_session_for_test(ALIAS)
                .expect("the session closes");
        }
        video.assert_stays(control_id);
        let before = video.uses();
        pressed(&video.press(control_id, &frame, TAP));
        let after = video.uses();
        assert_eq!(after[3], before[3] + 1, "{failed_look}: read again");
        pressed(&video.press(control_id, &frame, TAP));
        assert_eq!(video.uses(), after, "{failed_look}: and only once");
    }
    // That look had opened the capture anew, which failed its check with it. To a control on the video
    // that is nothing, now or at its takeover; one on pictures is not given.
    assert!(matches!(
        answer(&video.call(Control::Release { control_id })),
        Answer::Released { .. }
    ));
    assert_refused(
        &video.call(Control::TakeOver {}),
        "live_view_control_unavailable",
    );
    let control_id = video.take();

    // The phone was turned while nobody could read it.
    video
        .host()
        .close_session_for_test(ALIAS)
        .expect("the session closes");
    video.lands_on(screen(FRAME, CaptureRotation::R180));
    let refused = video.press(control_id, &frame, TAP);
    video.assert_unsent(
        control_id,
        &refused,
        "live_view_control_geometry_changed",
        &json!({"live_view_geometry_part": "rotation"}),
    );
    pressed(&video.press(control_id, &frame, TAP));

    // Somebody is at the phone: the press does not wait for them, and the next one is made.
    video
        .host()
        .close_session_for_test(ALIAS)
        .expect("the session closes");
    thread::scope(|scope| {
        let (entered, at_it) = mpsc::channel();
        let (release, go_on) = mpsc::channel::<()>();
        *video.state().capture_hook.lock().expect("their look") = Some(Box::new(move || {
            entered.send(()).expect("somebody is at the phone");
            go_on.recv().expect("they are done");
        }));
        let look = scope.spawn(observe_phone);
        at_it.recv_timeout(GATE_WAIT).expect("they look at it");
        let refused = video.press(control_id, &frame, TAP);
        video.assert_unsent(control_id, &refused, "live_view_control_busy", &json!({}));
        release.send(()).expect("they go on");
        look.join().expect("their look is over");
    });
    pressed(&video.press(control_id, &frame, TAP));
    assert_eq!(gestures(&video.managed).len(), 6);

    // Turned to its side meanwhile, and the window shows it by now: whoever presses saw it.
    video
        .host()
        .close_session_for_test(ALIAS)
        .expect("the session closes");
    video.lands_on(screen(TURNED, CaptureRotation::R90));
    let turned = video.shows(TURNED, 20);
    pressed(&video.press(control_id, &turned, TAP));
    assert_eq!(gestures(&video.managed).len(), 7);
    video.done();
}

#[test]
fn s6_v8_an_emulator_is_confirmed_before_its_screen_is_read_and_another_ones_check_waited_for() {
    let video = Video::emulator(4_741);
    let state = video.state();
    // Another window opens, and its own check of the emulator takes its time.
    let checked_by = |number: u64| {
        let (began, in_check) = mpsc::channel();
        let (answer_it, go_on) = mpsc::channel();
        *state.state_read_hold.lock().expect("hold the check") = Some((began, go_on));
        answers(state);
        let other = connection(number);
        let window = video.managed.window(other);
        in_check
            .recv_timeout(GATE_WAIT)
            .expect("the other window's check runs");
        (other, window, answer_it)
    };
    let over = |(other, window, answer_it): (ConnectionId, LiveViewOpened, mpsc::Sender<()>)| {
        answer_it.send(()).expect("its check goes on");
        let status = || status_of(video.host(), &video.managed.ids, other, window.view_id);
        wait_until_or(
            "the other window to be live",
            || status().state == LiveViewState::Live,
            || format!("{:?}", status()),
        );
        video
            .host()
            .end_connection_for_test(other)
            .expect("the other window goes");
    };

    let other = checked_by(4_742);
    let waiting = video.call(Control::TakeOverVideo {});
    let Answer::Waiting { control_id, .. } = answer(&waiting) else {
        panic!("the other check comes first: {waiting:?}");
    };
    assert_eq!(
        video.managed.claims(),
        (Some(ClaimKind::ClientLease), vec![]),
        "the emulator is the window's already"
    );
    assert_eq!(video.uses()[3], 0, "and nothing was asked of it");
    let frame = video.frame();
    assert_refused(
        &video.press(control_id, &frame, TAP),
        "live_view_control_busy",
    );
    over(other);
    answers(state);
    assert_eq!(held(&video.call(Control::Poll { control_id })), control_id);
    assert_eq!(video.uses()[3], 1);
    pressed(&video.press(control_id, &frame, TAP));

    // The same before a press that has to ask for the screen again.
    video
        .host()
        .close_session_for_test(ALIAS)
        .expect("the session closes");
    let other = checked_by(4_743);
    let refused = video.press(control_id, &frame, TAP);
    video.assert_unsent(control_id, &refused, "live_view_control_busy", &json!({}));
    over(other);
    answers(state);
    pressed(&video.press(control_id, &frame, TAP));
    assert_eq!(video.uses()[3], 2);

    // Another emulator runs under its number by now: nothing reaches it, and the window gives it back.
    video
        .host()
        .close_session_for_test(ALIAS)
        .expect("the session closes");
    for _ in 0..2 {
        state.emulator.script_read(crate::InstanceState {
            instance_name: Some("another-emulator".to_owned()),
            ..emulator_controller::running_state(FAKE_EMULATOR_ADB_PORT)
        });
    }
    let refused = video.press(control_id, &frame, TAP);
    assert_refused(&refused, "live_view_control_invalid");
    assert!(
        of_request(video.host(), refused.request_id())
            .iter()
            .all(|record| record.event_type() != EventType::InputIntent)
    );
    assert_eq!(video.uses()[3], 2, "its screen is not read");
    assert_eq!(video.managed.claims(), (None, vec![]));
    assert_eq!(gestures(&video.managed).len(), 2);
    video.done();
}

#[test]
fn s6_v9_presence_keeps_the_grant_for_its_own_time_which_a_press_counts_anew() {
    /// What the file sets.
    const ALONE_MS: u64 = 90_000;

    let video = Video::phone(4_744, json!({ "presence_alone_ms": ALONE_MS }));
    let control_id = video.take();
    // Somebody is there: whether that moved the grant's end, which is as the answer says.
    let there = || {
        let receipt = video.call(Control::Presence { control_id });
        let Answer::Present {
            expires_at_unix_ms,
            renewed,
            ..
        } = answer(&receipt)
        else {
            panic!("the window has the device: {receipt:?}");
        };
        let end = video.end().expect("the grant");
        assert_eq!(expires_at_unix_ms, POLICY_NOW_UNIX_MS + end);
        (renewed, end)
    };
    let after = |ms: u64| video.ms() + ms;

    assert_eq!(there(), (false, GRANT_MS), "all of it is left");
    video.pass(GRANT_MS / 2);
    assert_eq!(there(), (false, GRANT_MS), "half of it is left");
    video.pass(1);
    // Neither asking nor keeping the window is being there, nor is a press that cannot be made.
    video.assert_stays(control_id);
    let outside = Gesture::Tap { x: FRAME.0, y: 0 };
    assert_refused(
        &video.press(control_id, &video.frame(), outside),
        "live_view_control_point_outside",
    );
    let no_window_lasts = drag(30_000 - MARGIN_MS);
    assert_refused(
        &video.press(control_id, &video.frame(), no_window_lasts),
        OUTLASTS,
    );
    assert_eq!(video.end(), Some(GRANT_MS));
    assert_eq!(there(), (true, after(GRANT_MS)));
    video.pass(GRANT_MS / 2 + 1);
    assert_eq!(there(), (true, after(GRANT_MS)));
    // A minute and a half without a press: it says so, and the grant goes its way, though less than
    // half of it is left.
    video.pass(GRANT_MS / 2 + 1);
    assert!(video.ms() >= ALONE_MS);
    let end = video.end().expect("the grant");
    assert_eq!(there(), (false, end));
    // A press keeps it, and presence does again from there.
    pressed(&video.press(control_id, &video.frame(), TAP));
    assert_eq!(video.end(), Some(after(GRANT_MS)));
    video.pass(GRANT_MS / 2 + 1);
    assert_eq!(there(), (true, after(GRANT_MS)));
    // Nobody is there any more.
    video.pass(GRANT_MS);
    assert_refused(
        &video.call(Control::Presence { control_id }),
        "live_view_control_expired",
    );
    assert_eq!(video.managed.claims(), (None, vec![]));
    video.done();

    let video = Video::phone(4_745, json!({"presence_alone_ms": 0}));
    let control_id = video.take();
    video.pass(GRANT_MS / 2 + 1);
    let receipt = video.call(Control::Presence { control_id });
    assert!(
        matches!(answer(&receipt), Answer::Present { renewed: false, .. }),
        "{receipt:?}"
    );
    assert_eq!(video.end(), Some(GRANT_MS));
    video.done();
}

#[test]
fn s6_v10_over_its_connection_a_press_is_made_and_none_once_that_is_gone() {
    let managed = phone(4_746, json!({}), |settings| settings);
    let host = &managed.host;
    let paused = pause(host, instance_scope(ALIAS), 4_747);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    let before = host.scheduling_pauses_for_test().expect("the pause");
    let mut ui = TestClient::connect(host);
    ui.set_receipt_read_timeout();
    let mut send_ui = |operation| ui.send(&request_of(&managed.ids, operation));
    let bound = send_ui(RuntimeOperation::BindChannel {
        channel: RuntimeChannel::Ui,
        via: None,
        initiator: None,
    });
    assert_eq!(bound.state(), RuntimeReceiptState::Completed, "{bound:?}");
    let opened = send_ui(RuntimeOperation::OpenLiveView {
        instance_alias: ALIAS.to_owned(),
        request: window_request(host),
    });
    let Some(RuntimeResult::LiveViewOpened { opened }) = opened.result() else {
        panic!("UI window: {opened:?}");
    };
    let view_id = opened.view_id;
    managed.live(opened);
    let frame = latest_frame(&reader_of(opened));
    let control_id = held(&send_ui(control(view_id, Control::TakeOverVideo {})));
    let tap = Control::Press {
        control_id,
        frame_seq: frame.frame_seq,
        geometry_seq: frame.geometry_seq,
        gesture: TAP,
    };
    let made = send_ui(control(view_id, tap));
    pressed(&made);
    assert!(made.matches_live_view_control(view_id, &tap));
    assert!(matches!(
        answer(&send_ui(control(view_id, Control::Presence { control_id }))),
        Answer::Present { .. }
    ));
    assert_eq!(host.scheduling_pauses_for_test().expect("pause"), before);

    // The console goes away while its press waits for the phone. Only the request direction is closed,
    // so that the refusal can be read.
    let (entered, at_the_phone) = mpsc::channel();
    let (release, go_on) = mpsc::channel::<()>();
    *managed
        .state
        .screen_press_hook
        .lock()
        .expect("the device's moment") = Some(Box::new(move || {
        entered.send(()).expect("the press is at the phone");
        go_on.recv().expect("the phone goes on");
    }));
    let request = request_of(&managed.ids, control(view_id, tap));
    write_frame(&mut ui.stream, &request, DEFAULT_RUNTIME_MAX_FRAME_BYTES).expect("one press");
    at_the_phone
        .recv_timeout(GATE_WAIT)
        .expect("the press is at the phone");
    ui.stream
        .shutdown(std::net::Shutdown::Write)
        .expect("send EOF");
    wait_until_or(
        "the control connection to see EOF before pressing",
        || host.control_peer_eof_for_test(view_id).expect("peer state"),
        || format!("window {view_id}, claims: {:?}", managed.claims()),
    );
    release.send(()).expect("the phone goes on");
    let FrameRead::Data(bytes) =
        read_frame(&mut ui.stream, DEFAULT_RUNTIME_MAX_FRAME_BYTES).expect("the refusal frame")
    else {
        panic!("missing refusal after write EOF");
    };
    let denied: RuntimeReceipt = serde_json::from_slice(&bytes).expect("the refusal");
    denied.validate().expect("a valid refusal");
    assert_eq!(denied.request_id(), request.request_id());
    assert_refused(&denied, "live_view_control_invalid");
    failed_press(host, &denied, EffectDisposition::NotPerformed);
    assert_eq!(gestures(&managed), [InputAction::Tap { x: 3, y: 2 }]);
    assert_eq!(managed.claims(), (None, vec![]));
    assert_eq!(host.scheduling_pauses_for_test().expect("pause"), before);
    drop(ui);
    managed.host.close().expect("close host");
}

#[test]
fn s6_v11_every_end_of_the_control_takes_the_picture_that_was_still_to_come() {
    #[derive(Debug, Clone, Copy)]
    enum End {
        Released,
        Closed,
        Disconnected,
        /// The phone's link went down and up again, which the next request meets.
        Lost,
    }

    for (number, end) in [
        (4_748, End::Released),
        (4_749, End::Closed),
        (4_750, End::Disconnected),
        (4_751, End::Lost),
    ] {
        let video = Video::phone(number, json!({}));
        let host = video.host();
        let settled = || {
            host.press_pictures_settled_for_test()
                .expect("the pictures of presses")
        };
        let control_id = video.take();
        let first = video.press(control_id, &video.frame(), TAP);
        let action = pressed(&first).action;
        let shown = video.shows(FRAME, 20);
        video.stored(first.request_id(), 1);
        assert!(!settled(), "{end:?}: one is still to come");
        match end {
            End::Released => assert!(matches!(
                answer(&video.call(Control::Release { control_id })),
                Answer::Released { .. }
            )),
            End::Closed => video.managed.close(&video.window),
            End::Disconnected => host
                .end_connection_for_test(video.managed.console)
                .expect("disconnect"),
            End::Lost => {
                phone_link(host, DeviceLinkState::Offline);
                phone_link(host, DeviceLinkState::Device);
                assert_refused(
                    &video.press(control_id, &shown, TAP),
                    "live_view_control_invalid",
                );
            }
        }
        assert_eq!(video.managed.claims(), (None, vec![]), "{end:?}");
        // The clock stands still: it was not its time that took it. A video that went with its window
        // gives none any more, and the press says that instead.
        wait_until("the pictures to be stored", settled);
        let told = of_request(host, first.request_id())
            .iter()
            .filter(|record| record.links().action_id() == Some(&action))
            .filter(|record| {
                record.event_type() == EventType::CaptureCompleted
                    || record
                        .payload()
                        .outcome()
                        .is_some_and(|outcome| outcome.is(LiveViewCode::AfterPictureAbsent))
            })
            .count();
        assert_eq!(told, 1, "{end:?}: what came of the press");
        if matches!(end, End::Released | End::Lost) {
            assert_eq!(video.stored(first.request_id(), 2), [None, Some(action)]);
        }
        video.done();
    }
}

#[test]
fn s6_v12_a_press_is_made_without_a_picture_and_says_why() {
    let free = Arc::new(AtomicU64::new(0));
    let one_place = json!({"picture_queue_max": 1, "picture_after_ms": 0});
    let video = Video::on(phone(4_752, one_place, |settings| {
        settings
            .with_capacity_thresholds(pair(1, 2))
            .with_performance_ticks_held_for_test()
    }));
    let host = video.host();
    host.replace_capacity_sampler_for_test(Box::new(Volumes(Arc::clone(&free))))
        .expect("the volumes' free space");
    let sample = |mib: u64| {
        free.store(mib * MIB, Ordering::Release);
        let now = video.managed.clock.sample().expect("the clock").unix_ms;
        host.sample_performance_for_test(now).expect("a sample");
    };

    // No room for anything: no takeover.
    sample(0);
    let reads = video.uses()[3];
    assert_refused(
        &video.call(Control::TakeOverVideo {}),
        "capacity_admission_refused",
    );
    assert_eq!(video.managed.claims(), (None, vec![]));
    assert_eq!(video.uses()[3], reads);

    sample(1_024);
    let control_id = video.take();
    let unpictured = |on: &LiveFrame, reason: Unpictured, word: &str| {
        let receipt = video.press(control_id, on, TAP);
        assert_eq!(pressed(&receipt).picture, Pictured::None { reason });
        let (_, said) = mapped(host, receipt.request_id());
        assert_eq!(said["live_view_press_picture"], word);
        assert!(said.get("picture_frame_seq").is_none());
        assert!(!names_a_picture(host, receipt.request_id()));
    };
    // The room runs out under the control.
    sample(0);
    unpictured(&video.frame(), Unpictured::Capacity, "capacity");
    sample(1_024);
    // The one place there is, is taken.
    host.hold_press_pictures_for_test(true)
        .expect("the pictures' thread");
    let first = video.shows(FRAME, 20);
    let taken = pressed(&video.press(control_id, &first, TAP));
    assert!(matches!(taken.picture, Pictured::Bound { .. }), "{taken:?}");
    unpictured(&video.shows(FRAME, 21), Unpictured::Busy, "busy");
    host.hold_press_pictures_for_test(false)
        .expect("the pictures' thread");
    assert_eq!(gestures(&video.managed).len(), 3, "each was made");
    video.done();

    // No frame is kept but the newest: it stands for the one that was pressed on.
    let video = Video::phone(4_753, json!({"picture_keep_ms": 0}));
    let control_id = video.take();
    let before = video.frame();
    let after = video.shows(FRAME, 20);
    let receipt = video.press(control_id, &before, TAP);
    let Pictured::Bound { frame_seq, .. } = pressed(&receipt).picture else {
        panic!("a picture: {receipt:?}");
    };
    assert_eq!(frame_seq, after.frame_seq);
    let (_, said) = mapped(video.host(), receipt.request_id());
    assert_eq!(
        (&said["frame_seq"], &said["picture_frame_seq"]),
        (&json!(before.frame_seq), &json!(after.frame_seq))
    );
    video.done();
}

#[test]
fn s6_v13_nothing_is_pressed_on_a_device_that_is_not_the_windows() {
    let video = Video::phone(4_754, json!({}));
    let host = video.host();
    let frame = video.frame();
    let run = host
        .request_host_claim_for_test(ALIAS, ClaimKind::DirectTaskRun)
        .expect("a run");
    let reads = video.uses()[3];
    let waiting = video.call(Control::TakeOverVideo {});
    let Answer::Waiting { control_id, .. } = answer(&waiting) else {
        panic!("the window waits behind the run: {waiting:?}");
    };
    // The run has the phone: nothing of the window reaches it, and no word of it keeps anything.
    assert_refused(
        &video.press(control_id, &frame, TAP),
        "live_view_control_busy",
    );
    assert_refused(
        &video.call(Control::Presence { control_id }),
        "live_view_control_busy",
    );
    assert_eq!(video.uses()[3], reads, "its screen is not read yet");
    let key = run.granted.as_ref().expect("the run has the device");
    host.release_host_claim_for_test(&run, key)
        .expect("the run ends");
    assert_eq!(held(&video.call(Control::Poll { control_id })), control_id);
    assert_eq!(video.uses()[3], reads + 1);

    // Another window gets it neither way, and another connection cannot use this one's control.
    let other = connection(4_755);
    let peer = video.managed.window(other);
    let foreign = |view_id, action| send(host, &video.managed.ids, other, control(view_id, action));
    for action in [Control::TakeOverVideo {}, Control::TakeOver {}] {
        assert_refused(&foreign(peer.view_id, action), "live_view_control_busy");
    }
    let theirs = Control::Press {
        control_id,
        frame_seq: frame.frame_seq,
        geometry_seq: frame.geometry_seq,
        gesture: TAP,
    };
    for view_id in [video.window.view_id, peer.view_id] {
        assert_refused(&foreign(view_id, theirs), "live_view_control_invalid");
    }
    video.assert_stays(control_id);

    // No such point, no such gesture.
    for (gesture, code) in [
        (
            Gesture::Tap { x: 0, y: FRAME.1 },
            "live_view_control_point_outside",
        ),
        (
            Gesture::Swipe {
                from_x: 1,
                from_y: 1,
                to_x: FRAME.0,
                to_y: 1,
                duration_ms: 300,
            },
            "live_view_control_point_outside",
        ),
        (Gesture::Back {}, "live_view_control_unsupported"),
    ] {
        let refused = video.press(control_id, &frame, gesture);
        video.assert_unsent(control_id, &refused, code, &json!({}));
    }
    // One that is not over when the window's lease is: the window is kept for it.
    let window_ms = longest_lease().ttl_ms;
    video.managed.clock.advance(window_ms - 1_000);
    pressed(&video.press(control_id, &frame, hold(1_000)));
    assert_eq!(gestures(&video.managed).len(), 1);

    // The grant ends while nobody is there, and with it the control.
    keep_view(&video.managed, video.window.view_id);
    let left = video.end().expect("the grant") - video.ms();
    video.pass(left);
    assert_refused(
        &video.press(control_id, &frame, TAP),
        "live_view_control_expired",
    );
    assert_eq!(video.managed.claims(), (None, vec![]));
    assert_eq!(gestures(&video.managed).len(), 1);
    video.done();
}

#[test]
fn s6_v14_a_turned_emulator_is_asked_for_its_screen_alone_and_no_old_frame_is_pressed_on() {
    let video = Video::emulator(4_756);
    answers(video.state());
    let control_id = video.take();
    let frame = video.frame();
    let reads = video.uses()[3];

    // It turns while the finger waits. Its touch said its screen before and is not asked again, so the
    // picture that came is all there is to tell.
    let stream = video.managed.displays.stream();
    video.meanwhile(move || stream.shows(TURNED, 20));
    let refused = video.press(control_id, &frame, TAP);
    video.assert_held_back(
        control_id,
        &refused,
        "live_view_control_geometry_changed",
        &json!({"live_view_geometry_part": "size"}),
    );
    assert!(gestures(&video.managed).is_empty());

    // The window shows it, and the press on that is made once the touch said the same. Nobody asks
    // whether it is still this emulator: its Manager has no answer left here, and one that does not
    // answer gives the device back.
    video.lands_on(InputScreenState {
        rotation: None,
        ..screen(TURNED, CaptureRotation::R0)
    });
    let turned = video.shows(TURNED, 21);
    pressed(&video.press(control_id, &turned, Gesture::Tap { x: 2, y: 15 }));
    assert_eq!(video.uses()[3], reads + 1);
    assert_eq!(gestures(&video.managed), [InputAction::Tap { x: 2, y: 15 }]);
    video.assert_stays(control_id);
    video.done();
}

#[test]
fn s6_v15_what_happens_once_a_press_was_aimed_is_met_before_the_finger() {
    // Its session closes: no other one is opened for it, and the next press reads the screen again.
    let video = Video::phone(4_757, json!({}));
    let control_id = video.take();
    let frame = video.frame();
    let [opened, _, _, reads] = video.uses();
    let refused = video.tap_once_aimed(control_id, &frame, || {
        video
            .host()
            .close_session_for_test(ALIAS)
            .expect("the session closes");
    });
    video.assert_held_back(control_id, &refused, "live_view_control_busy", &json!({}));
    assert!(gestures(&video.managed).is_empty());
    assert_eq!(video.uses()[0], opened);
    pressed(&video.press(control_id, &frame, TAP));
    let [opened_again, _, _, read_again] = video.uses();
    assert_eq!((opened_again, read_again), (opened + 1, reads + 1));
    assert_eq!(gestures(&video.managed), [InputAction::Tap { x: 3, y: 2 }]);
    video.done();

    // The window goes over to a picture of another size and keeps none of before: there is none of the
    // frame that was pressed on, which the press says. It is not made, for the same reason.
    let video = Video::phone(4_758, json!({"picture_keep_ms": 0}));
    let control_id = video.take();
    let frame = video.frame();
    let refused = video.tap_once_aimed(control_id, &frame, || {
        video.shows(TURNED, 20);
        // Whoever reads the window's status now comes after all that its last picture changed.
        video.managed.status(&video.window);
    });
    video.assert_held_back(
        control_id,
        &refused,
        "live_view_control_geometry_changed",
        &json!({"live_view_geometry_part": "size"}),
    );
    let (_, said) = mapped(video.host(), refused.request_id());
    assert_eq!(said["live_view_press_picture"], "not_kept");
    assert!(said.get("picture_frame_seq").is_none());
    assert!(!names_a_picture(video.host(), refused.request_id()));
    assert!(gestures(&video.managed).is_empty());
    video.done();
}

#[test]
fn s6_v16_a_lost_link_and_a_lease_asked_for_meanwhile_hold_a_press_back_and_end_the_control() {
    let held_back = |video: &Video, control_id: RequestId, refused: &RuntimeReceipt, code: &str| {
        assert_refused(refused, code);
        let recorded = failed_press(video.host(), refused, EffectDisposition::NotPerformed);
        assert_eq!(recorded.code().as_str(), code);
        assert!(gestures(&video.managed).is_empty());
        let next = video.press(control_id, &video.frame(), TAP);
        assert_refused(&next, "live_view_control_invalid");
    };

    // Its link goes and comes back, which the finger still meets.
    let video = Video::phone(4_759, json!({}));
    let control_id = video.take();
    let refused = video.tap_while(
        control_id,
        &video.frame(),
        |wait| video.meanwhile(wait),
        || {
            phone_link(video.host(), DeviceLinkState::Offline);
            phone_link(video.host(), DeviceLinkState::Device);
        },
    );
    held_back(&video, control_id, &refused, "live_view_control_invalid");
    assert_eq!(video.managed.claims(), (None, vec![]));
    video.done();

    // Somebody who comes first asks for the phone, and has it once the press is over.
    let video = Video::phone(4_760, json!({}));
    let (host, ids, other) = (video.host(), &video.managed.ids, connection(4_761));
    let control_id = video.take();
    let mut asked = None;
    let refused = video.tap_while(
        control_id,
        &video.frame(),
        |wait| video.meanwhile(wait),
        || {
            let first = LeaseQueuePolicy::new(LeasePriority::High, 2_000).expect("queue policy");
            let holder = ids.mint_holder_id().expect("holder");
            let queued = send(
                host,
                ids,
                other,
                RuntimeOperation::queue_lease(ALIAS, holder, first),
            );
            assert!(
                matches!(
                    queued.result(),
                    Some(RuntimeResult::LeaseQueued { status }) if status.preempt_requested()
                ),
                "{queued:?}"
            );
            asked = Some(queued.request_id());
        },
    );
    held_back(&video, control_id, &refused, "live_view_control_lost");
    let theirs = send(
        host,
        ids,
        other,
        RuntimeOperation::PollQueuedLease {
            queued_request_id: asked.expect("the other's request"),
        },
    );
    assert!(
        matches!(theirs.result(), Some(RuntimeResult::LeaseGranted { .. })),
        "{theirs:?}"
    );
    host.end_connection_for_test(other)
        .expect("the other leaves");
    video.done();
}

#[test]
fn s6_v17_a_press_keeps_its_window_for_its_gesture_and_the_answer() {
    /// The longest drag a window lasts for.
    const LONGEST_MS: u64 = 30_000 - MARGIN_MS - 1;

    for (console, gesture, takes_ms) in [
        (4_762, hold(8_000), 8_000),
        (4_763, drag(LONGEST_MS), LONGEST_MS),
        (4_764, TAP, 0),
    ] {
        let video = Video::brief(console, json!({}));
        let control_id = video.take();
        let frame = video.frame();
        let began = video.now();
        assert_eq!(video.window.expires_at_unix_ms, began + BRIEF_MS);
        // The finger stays down for as long as the gesture says.
        let clock = Arc::clone(&video.managed.clock);
        *video.state().input_hook.lock().expect("the gesture") =
            Some(Box::new(move || clock.advance(takes_ms)));
        pressed(&video.press(control_id, &frame, gesture));
        assert_eq!(gestures(&video.managed).len(), 1);
        assert_eq!(video.now(), began + takes_ms);
        // The window went through all of it, and has the margin left for the console to renew it in.
        // The tap needed no more than the window had, which stayed as it was.
        video.assert_stays(control_id);
        video.assert_ends_at(if takes_ms == 0 {
            began + BRIEF_MS
        } else {
            began + takes_ms + MARGIN_MS
        });
        assert_refused(
            &video.press(control_id, &frame, TAP),
            "live_view_control_invalid",
        );
        assert_eq!(video.managed.claims(), (None, vec![]));
        video.done();
    }
}

#[test]
fn s6_v18_a_gesture_no_window_lasts_for_is_refused_and_the_next_press_is_made() {
    /// The margin the file sets, the least there is, and what a gesture has to stay under with it.
    const SET_MS: u64 = 3_000;
    const LIMIT_MS: u64 = 27_000;

    let video = Video::brief(4_765, json!({ "press_margin_ms": SET_MS }));
    let control_id = video.take();
    let frame = video.frame();
    // Less than half of the hold is left, so a press that is made renews it.
    while video.ms() <= GRANT_MS / 2 {
        video.managed.clock.advance(BRIEF_MS - 1);
        keep_view(&video.managed, video.window.view_id);
    }
    let window_end = video.now() + BRIEF_MS;
    let refused = video.press(control_id, &frame, drag(LIMIT_MS));
    assert_refused(&refused, OUTLASTS);
    assert_eq!(video.end(), Some(GRANT_MS), "it renewed no hold");
    // Nothing is asked in between: the window still has the phone.
    pressed(&video.press(control_id, &frame, TAP));
    assert_eq!(gestures(&video.managed), [InputAction::Tap { x: 3, y: 2 }]);
    assert_eq!(video.end(), Some(video.ms() + GRANT_MS));
    video.assert_unsent(control_id, &refused, OUTLASTS, &lengths(LIMIT_MS, LIMIT_MS));
    video.assert_ends_at(window_end);
    video.done();
}

#[test]
fn s6_v19_a_press_whose_margin_went_by_on_its_way_is_not_made_and_the_next_one_is() {
    const HOLD_MS: u64 = 8_000;
    /// Where on its way the time goes by.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Spent {
        Aimed,
        IntentWritten,
        BeforeTheFinger,
    }

    // With no more left than the gesture takes it is not made, and with a millisecond more it is.
    for (console, spent, late_ms) in [
        (4_766, Spent::Aimed, MARGIN_MS),
        (4_767, Spent::Aimed, MARGIN_MS - 1),
        (4_768, Spent::IntentWritten, MARGIN_MS),
        (4_769, Spent::IntentWritten, MARGIN_MS - 1),
        (4_770, Spent::BeforeTheFinger, MARGIN_MS),
        (4_771, Spent::BeforeTheFinger, MARGIN_MS - 1),
    ] {
        let video = Video::brief(console, json!({}));
        let control_id = video.take();
        let frame = video.frame();
        let closes = video.state().close_count.load(Ordering::Acquire);
        let window_end = video.now() + HOLD_MS + MARGIN_MS;
        let clock = Arc::clone(&video.managed.clock);
        let goes_by = move || clock.advance(late_ms);
        match spent {
            Spent::Aimed => video
                .host()
                .run_on_next_aimed_press_for_test(Box::new(goes_by))
                .expect("the next press"),
            Spent::IntentWritten => video
                .host()
                .run_on_next_written_press_for_test(Box::new(goes_by))
                .expect("the next press"),
            Spent::BeforeTheFinger => video.meanwhile(goes_by),
        }
        let answered = video.press(control_id, &frame, hold(HOLD_MS));
        if late_ms < MARGIN_MS {
            pressed(&answered);
            assert_eq!(gestures(&video.managed).len(), 1, "{spent:?}");
            video.done();
            continue;
        }
        assert_refused(&answered, RAN_OUT);
        assert!(gestures(&video.managed).is_empty(), "{spent:?}");
        // Nothing is asked in between: the window still has the phone, through the same session.
        pressed(&video.press(control_id, &frame, TAP));
        assert_eq!(gestures(&video.managed), [InputAction::Tap { x: 3, y: 2 }]);
        let left = json!({"required_ms": HOLD_MS, "remaining_ms": HOLD_MS});
        if spent == Spent::Aimed {
            video.assert_unsent(control_id, &answered, RAN_OUT, &left);
        } else {
            video.assert_held_back(control_id, &answered, RAN_OUT, &left);
            assert_eq!(
                video.stored(answered.request_id(), 1),
                [None],
                "{spent:?}: the picture of a press that was not made is there"
            );
        }
        assert_eq!(
            video.state().close_count.load(Ordering::Acquire),
            closes,
            "{spent:?}: its session stays open"
        );
        // The window lasts as long as it was kept for the hold, and no longer for its refusal.
        video.assert_ends_at(window_end);
        video.done();
    }
}

#[test]
fn s6_v20_a_phone_lent_out_once_a_press_was_aimed_is_given_back_for_good() {
    let video = Video::phone(4_772, json!({}));
    let control_id = video.take();
    let frame = video.frame();
    let lend = |lent: bool| {
        video
            .host()
            .lend_instance_for_test(ALIAS, lent)
            .expect("the phone's loan");
    };
    let refused = video.tap_once_aimed(control_id, &frame, || lend(true));
    assert_refused(&refused, "live_view_control_unavailable");
    assert!(
        of_request(video.host(), refused.request_id())
            .iter()
            .all(|record| record.event_type() != EventType::InputIntent),
        "{refused:?}"
    );
    assert_eq!(video.managed.claims(), (None, vec![]), "no lease is left");
    // That the phone is back gives the window nothing back.
    lend(false);
    assert_refused(
        &video.press(control_id, &frame, TAP),
        "live_view_control_invalid",
    );
    assert_eq!(video.managed.claims(), (None, vec![]));
    assert!(gestures(&video.managed).is_empty());
    video.done();
}

// SPDX-License-Identifier: AGPL-3.0-only

// The pictures of a press made on a window's live video (since 0.12.206), on a real host with a fake
// device, the S3 gate's fake stream and the Runtime's manual clock. Each press is a tap sent under a
// client's lease in the order a window's control sends one: the frame bound, the input with it in its
// intent, the picture handed over, the later picture expected (`press_on_video_for_test`).
// - e1: both pictures: five records each under the press's request, the pin among them, the later
//   one's with the press's action and the earlier one's without; the file is the video's frame; the
//   ledger reader relates both to the press and reports no gap.
// - e2: a day after the press the frame cleaner takes both files.
// - e3: a second press on a frame names the same frame, and nothing is stored again; the reader
//   relates the one picture to both presses.
// - e4: a picture that cannot be stored is one `capture.failed` of its own code; the press was made
//   and the Runtime goes on; the next press on the frame stores it, and the reader relates it to both.
// - e5: two presses on a frame before the first was stored: when that fails, the second tries again.
// - e6: no newer picture is `unchanged`, an ended video `stream_ended`; nothing was asked for.
// - e7: the next press takes the picture after the one before it at once, and is made on that very
//   picture, which is stored once.
// - e8: with every place taken a press has no picture and is made; its word and the later picture's
//   are `busy`; a frame bound and not handed over gives its place back.
// - e9: the capacity gate closes between the press and the store: the picture is a `capture.failed` of
//   the gate's refusal and the later one's word `capacity`; the next press is not held back either.
// - e10: the Runtime's stop stores what waits and takes the later picture not due yet; what it has no
//   time for is recorded as failed, one by one.
// Nothing here sleeps or reads the wall clock; the thread that stores is waited for by its records.

use super::gate_513_hot2::{MIB, Volumes, pair};
use super::gate_live_view_s2::{
    ALIAS, FRAME, configured_state, connection, manual_clock, recovery_off, request_of, send,
};
use super::gate_live_view_s3::FakeStream;
use super::instance_workers::{all_events, wait_until, wait_until_or};
use super::*;
use crate::codes::{HostCode, LiveViewCode, LiveViewPictureAbsence};
use crate::host::{PressFrame, PressPictureSettings};
use actingcommand_contract::{ActionId, FrameId, RequestId};
use actingcommand_device::{LiveStream, LiveStreamWait, encode_png_fast};
use actingcommand_ledger_forensics::{
    ForensicEventFilter, ForensicEventsRequest, ForensicOutput, ForensicReport, ForensicRequest,
    MAX_FORENSIC_EVENTS, TaskEvidenceReport,
};

const DAY_MS: u64 = 86_400_000;
/// The records of a picture that is stored, in their order.
const STORED: [EventType; 5] = [
    EventType::CaptureRequested,
    EventType::ArtifactCreated,
    EventType::ArtifactVerified,
    EventType::ArtifactPinRecorded,
    EventType::CaptureCompleted,
];
/// Those of one that was to be stored and was not.
const FAILED: [EventType; 2] = [EventType::CaptureRequested, EventType::CaptureFailed];

/// The defaults without the later picture.
fn earlier_alone() -> PressPictureSettings {
    PressPictureSettings {
        after_ms: 0,
        ..PressPictureSettings::default()
    }
}

/// A window that holds its device: a client's lease, and the video its person sees.
struct Window {
    root: TempDir,
    clock: Arc<ManualRuntimeClock>,
    free: Arc<AtomicU64>,
    host: RuntimeHost,
    ids: IdentifierIssuer,
    connection: ConnectionId,
    instance: InstanceId,
    token: LeaseToken,
    video: Arc<FakeStream>,
    stream: LiveStream,
}

impl Window {
    fn held(number: u64) -> Self {
        let root = TempDir::new().expect("tempdir");
        let clock = manual_clock();
        let instance = instance_id();
        let host = RuntimeHost::start(
            config(&root)
                .with_runtime_clock(clock.clone())
                .with_capacity_thresholds(pair(1, 2))
                .with_performance_ticks_held_for_test()
                .with_stuck_recovery(recovery_off(&[ALIAS])),
            Arc::new(FakeProvider::one(ALIAS, instance, configured_state())),
        )
        .expect("runtime host");
        let free = Arc::new(AtomicU64::new(1_024 * MIB));
        host.replace_capacity_sampler_for_test(Box::new(Volumes(Arc::clone(&free))))
            .expect("the volumes' free space");
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let connection = connection(number);
        let granted = send(
            &host,
            &ids,
            connection,
            RuntimeOperation::acquire_lease(ALIAS, ids.mint_holder_id().expect("holder id")),
        );
        let Some(RuntimeResult::LeaseGranted { token }) = granted.result() else {
            panic!("a lease: {granted:?}");
        };
        let token = token.clone();
        let (video, stream) = FakeStream::started(FRAME, 10);
        Self {
            root,
            clock,
            free,
            host,
            ids,
            connection,
            instance,
            token,
            video,
            stream,
        }
    }

    /// The video's newest picture, as the window wrote it as its frame `frame_seq`.
    fn shown(&self, frame_seq: u64) -> PressFrame {
        let LiveStreamWait::Picture(picture) = self.stream.wait_newer(0, Duration::ZERO) else {
            panic!("a picture of the video");
        };
        PressFrame {
            stream: self.stream.clone(),
            picture: Arc::new(picture),
            frame_seq,
            geometry_seq: 1,
        }
    }

    /// A press on `frame`, which is always made: its request, and the identity its frame got.
    fn press(
        &self,
        frame: &PressFrame,
        settings: PressPictureSettings,
    ) -> (RequestId, Result<FrameId, LiveViewPictureAbsence>) {
        // The envelope of any request: the tap itself is sent as the control sends it.
        let request = request_of(
            &self.ids,
            RuntimeOperation::ObserveReadonly {
                instance_alias: ALIAS.to_owned(),
            },
        );
        let named = self
            .host
            .press_on_video_for_test((&request, &self.token, self.connection), frame, settings)
            .expect("the press is made");
        (request.request_id(), named)
    }

    fn hold(&self, held: bool) {
        self.host
            .hold_press_pictures_for_test(held)
            .expect("the pictures' thread");
    }

    /// The records of the pictures of the press `request`, once there are `count`; never more.
    fn told(&self, request: RequestId, count: usize) -> Vec<PersistedEvent> {
        let read = || of_pictures(all_events(&self.host), request);
        wait_until_or(
            "the records of a press's pictures",
            || read().len() >= count,
            || format!("{:?}", types(&read())),
        );
        let told = read();
        assert_eq!(told.len(), count, "{:?}", types(&told));
        told
    }

    /// Nothing can be stored while a file stands where the store keeps its objects.
    fn block_store(&self) {
        let objects = self.root.path().join("artifacts");
        if objects.exists() {
            fs::rename(&objects, self.root.path().join("artifacts-aside")).expect("move aside");
        }
        fs::write(&objects, b"in the way").expect("a file in the way");
    }

    fn free_store(&self) {
        let objects = self.root.path().join("artifacts");
        fs::remove_file(&objects).expect("the way is free");
        let aside = self.root.path().join("artifacts-aside");
        if aside.exists() {
            fs::rename(aside, objects).expect("move back");
        }
    }

    /// Stops the Runtime and reads its ledger as `actingledger` does.
    fn evidence(self) -> TaskEvidenceReport {
        self.host.close().expect("the Runtime stops clean");
        let request = ForensicRequest::task_evidence(
            self.root.path(),
            ForensicEventsRequest::new(
                ForensicEventFilter::default(),
                0,
                None,
                MAX_FORENSIC_EVENTS,
            )
            .expect("a page of the ledger"),
        );
        match actingcommand_ledger_forensics::run(request).expect("the task evidence") {
            ForensicOutput::Machine(ForensicReport::TaskEvidence(report)) => *report,
            _ => panic!("a task evidence report"),
        }
    }
}

/// The records of `request`'s pictures: every capture and artifact record, and the word why there is
/// no later picture.
fn of_pictures(events: Vec<PersistedEvent>, request: RequestId) -> Vec<PersistedEvent> {
    events
        .into_iter()
        .filter(|event| {
            event.links().request_id() == Some(&request)
                && (STORED.contains(&event.event_type())
                    || event.event_type() == EventType::CaptureFailed
                    || absence(event).is_some())
        })
        .collect()
}

fn types(events: &[PersistedEvent]) -> Vec<EventType> {
    events.iter().map(PersistedEvent::event_type).collect()
}

/// The word of a `live_view_press_after_absent`.
fn absence(event: &PersistedEvent) -> Option<&str> {
    event
        .payload()
        .outcome()
        .filter(|outcome| outcome.is(LiveViewCode::PressAfterAbsent))
        .and_then(|outcome| outcome.value("live_view_picture_absence"))
        .and_then(serde_json::Value::as_str)
}

/// The one frame and the one action every record of `events` names; a pin names no action, whatever
/// the records of what it pins do.
fn named(events: &[PersistedEvent]) -> (Option<FrameId>, Option<ActionId>) {
    let links = |event: &PersistedEvent| {
        (
            event.links().frame_id().copied(),
            event.links().action_id().copied(),
        )
    };
    let first = links(&events[0]);
    for event in events {
        let expected = if event.event_type() == EventType::ArtifactPinRecorded {
            (first.0, None)
        } else {
            first
        };
        assert_eq!(links(event), expected, "{:?}", event.event_type());
    }
    first
}

/// The input intent and the committed input of the press `request`.
fn input_of(events: &[PersistedEvent], request: RequestId) -> (&PersistedEvent, &PersistedEvent) {
    let one = |kind: EventType| {
        events
            .iter()
            .find(|event| {
                event.event_type() == kind && event.links().request_id() == Some(&request)
            })
            .expect("a record of the input")
    };
    (one(EventType::InputIntent), one(EventType::InputCommitted))
}

fn before_frame(intent: &PersistedEvent) -> Option<FrameId> {
    let EventPayload::Input(InputPayload::Intent(intent)) = intent.payload() else {
        panic!("an input intent");
    };
    intent
        .provenance()
        .expect("the input's provenance")
        .before_frame_id
}

fn artifact_of(stored: &[PersistedEvent]) -> ProjectedArtifactReference {
    stored
        .iter()
        .find(|event| event.event_type() == EventType::ArtifactVerified)
        .and_then(|event| event.artifacts().first())
        .expect("the stored picture")
        .project(true)
}

/// A picture of the video, all `value`, as it is stored.
fn png_of(value: u8) -> Vec<u8> {
    let (width, height) = FRAME;
    let pixels = vec![value; width as usize * height as usize * 3];
    encode_png_fast(width, height, &pixels, PixelFormat::Rgb8).expect("a picture")
}

#[test]
fn e1_a_press_has_the_frame_it_was_made_on_and_the_newest_one_after_it() {
    let window = Window::held(6_101);
    let (request, bound) = window.press(&window.shown(7), PressPictureSettings::default());
    let before = bound.expect("the pressed frame's identity");
    window.told(request, STORED.len());

    // Nothing more until the later picture is due.
    window.video.publish(FRAME, 20);
    window.clock.advance(399);
    window.told(request, STORED.len());
    window.clock.advance(1);
    let told = window.told(request, 2 * STORED.len());
    let (earlier, later) = told.split_at(STORED.len());
    assert_eq!(types(earlier), STORED);
    assert_eq!(types(later), STORED);

    let events = all_events(&window.host);
    let (intent, committed) = input_of(&events, request);
    assert_eq!(before_frame(intent), Some(before));
    assert!(intent.sequence() < earlier[0].sequence());
    let action = committed.links().action_id().copied();
    assert!(action.is_some());
    assert_eq!(named(earlier), (Some(before), None));
    let (after, pressed) = named(later);
    assert_eq!(pressed, action, "the later picture names the press");
    assert!(after.is_some() && after != Some(before));

    // The files are the two frames, and carry the time of the press and not the frame's own, which
    // can be any age (the fake's pictures are of 1970).
    for (stored, value, at) in [(earlier, 10, 0), (later, 20, 400)] {
        let artifact = artifact_of(stored);
        assert_eq!(artifact.created_at_unix_ms, POLICY_NOW_UNIX_MS + at);
        assert_eq!(
            read_projected_verified(window.root.path(), &artifact).expect("the stored file"),
            png_of(value)
        );
    }

    let report = window.evidence();
    let [input] = report.inputs.as_slice() else {
        panic!("one input: {:?}", report.inputs);
    };
    for (frame, id) in [
        (&input.before_frame, before),
        (&input.after_frame, after.expect("one")),
    ] {
        assert_eq!(frame.frame_id, Some(id));
        assert_eq!((frame.capture.state, frame.png.state), ("linked", "linked"));
        assert_eq!(frame.artifacts.len(), 1);
    }
    assert_eq!(input.after_capture.state, "linked");
    assert!(report.gaps.is_empty(), "{:?}", report.gaps);
}

#[test]
fn e2_the_frame_cleaner_takes_both_pictures_a_day_after_the_press() {
    let window = Window::held(6_102);
    let (request, _) = window.press(&window.shown(1), PressPictureSettings::default());
    window.video.publish(FRAME, 20);
    window.clock.advance(400);
    let told = window.told(request, 2 * STORED.len());
    let files = told
        .chunks(STORED.len())
        .map(|stored| {
            let artifact = artifact_of(stored);
            window
                .root
                .path()
                .join(artifact.object_key().expect("the picture's file"))
        })
        .collect::<Vec<_>>();
    assert!(files.len() == 2 && files.iter().all(|file| file.exists()));

    window.clock.advance(DAY_MS);
    wait_until("the frame cleaner to take both pictures", || {
        window.host.clean_frames_for_test().expect("a round");
        files.iter().all(|file| !file.exists())
    });
    window.host.close().expect("close host");
}

#[test]
fn e3_a_second_press_on_a_frame_names_it_and_stores_nothing_again() {
    let window = Window::held(6_103);
    let shown = window.shown(1);
    let (first, bound) = window.press(&shown, earlier_alone());
    let frame = bound.expect("the frame's identity");
    window.told(first, STORED.len());
    let (second, bound) = window.press(&shown, earlier_alone());
    assert_eq!(bound, Ok(frame));
    // What a press on another frame stores comes behind whatever the second had to store.
    window.video.publish(FRAME, 20);
    let (third, bound) = window.press(&window.shown(2), earlier_alone());
    assert!(bound.is_ok_and(|other| other != frame));
    window.told(third, STORED.len());
    window.told(second, 0);

    let report = window.evidence();
    let before = report
        .inputs
        .iter()
        .map(|input| &input.before_frame)
        .collect::<Vec<_>>();
    assert_eq!(before.len(), 3);
    for frame in &before {
        assert_eq!((frame.capture.state, frame.png.state), ("linked", "linked"));
    }
    assert_eq!(before[0], before[1], "one picture for both presses");
    assert_ne!(before[1].capture, before[2].capture);
}

#[test]
fn e4_a_picture_that_cannot_be_stored_stops_nothing_and_the_next_press_stores_it() {
    let window = Window::held(6_104);
    let shown = window.shown(1);
    window.block_store();
    let (first, bound) = window.press(&shown, earlier_alone());
    let frame = bound.expect("the frame's identity");
    let told = window.told(first, FAILED.len());
    assert_eq!(types(&told), FAILED);
    assert_eq!(named(&told), (Some(frame), None));
    let failure = told[1].payload().outcome().expect("what failed");
    // The device gave its frame: nothing here counts toward a recovery of the application.
    assert!(!failure.is(RuntimeErrorCode::CaptureFailed), "{failure:?}");

    window.free_store();
    let (second, bound) = window.press(&shown, earlier_alone());
    assert_eq!(bound, Ok(frame), "the identity the frame has");
    let told = window.told(second, STORED.len());
    assert_eq!(types(&told), STORED);
    assert_eq!(named(&told), (Some(frame), None));

    let report = window.evidence();
    assert_eq!(report.inputs.len(), 2);
    for input in &report.inputs {
        assert_eq!(
            (
                input.before_frame.capture.state,
                input.before_frame.png.state
            ),
            ("linked", "linked")
        );
        assert_eq!(
            input.before_frame.capture.source_sequences,
            [told[4].sequence()]
        );
    }
}

#[test]
fn e5_a_press_made_while_its_frame_waits_stores_it_when_the_one_before_fails() {
    let window = Window::held(6_105);
    let shown = window.shown(1);
    window.block_store();
    window.hold(true);
    let (first, bound) = window.press(&shown, earlier_alone());
    let frame = bound.expect("the frame's identity");
    let (second, bound) = window.press(&shown, earlier_alone());
    assert_eq!(bound, Ok(frame));
    window.hold(false);
    for request in [first, second] {
        let told = window.told(request, FAILED.len());
        assert_eq!(types(&told), FAILED);
        assert_eq!(named(&told), (Some(frame), None));
    }
    window.host.close().expect("close host");
}

#[test]
fn e6_without_a_newer_picture_the_press_says_so_and_asks_for_none() {
    let window = Window::held(6_106);
    let shown = window.shown(1);
    let (first, _) = window.press(&shown, PressPictureSettings::default());
    window.told(first, STORED.len());
    window.clock.advance(400);
    let told = window.told(first, STORED.len() + 1);
    assert_eq!(absence(&told[5]), Some("unchanged"));
    let events = all_events(&window.host);
    let (_, committed) = input_of(&events, first);
    assert_eq!(
        named(&told[5..]),
        (None, committed.links().action_id().copied())
    );

    let (second, _) = window.press(&shown, PressPictureSettings::default());
    window.video.end();
    window.clock.advance(400);
    let told = window.told(second, 1);
    assert_eq!(absence(&told[0]), Some("stream_ended"));
    window.host.close().expect("close host");
}

#[test]
fn e7_the_next_press_takes_the_picture_after_the_one_before_it_at_once() {
    let window = Window::held(6_107);
    let (first, _) = window.press(&window.shown(1), PressPictureSettings::default());
    window.video.publish(FRAME, 20);
    // The clock stands still: only the press can have taken it.
    let (second, bound) = window.press(&window.shown(2), PressPictureSettings::default());
    let told = window.told(first, 2 * STORED.len());
    let (after, action) = named(&told[STORED.len()..]);
    assert!(action.is_some());
    assert_eq!(
        bound.ok(),
        after,
        "the second press is on that very picture"
    );
    window.told(second, 0);

    let report = window.evidence();
    let [one, two] = report.inputs.as_slice() else {
        panic!("two inputs: {:?}", report.inputs);
    };
    assert_eq!(one.after_frame.capture.state, "linked");
    assert_eq!(one.after_frame.artifacts, two.before_frame.artifacts);
    assert_eq!(
        (two.before_frame.capture.state, two.before_frame.png.state),
        ("linked", "linked")
    );
}

#[test]
fn e8_with_every_place_taken_a_press_has_no_picture_and_is_made() {
    let window = Window::held(6_108);
    let narrow = PressPictureSettings {
        queue_max: 1,
        ..PressPictureSettings::default()
    };
    let bind = |frame: &PressFrame| {
        window
            .host
            .bind_press_picture_for_test(window.instance, frame, narrow)
            .expect("the pictures")
    };
    window.hold(true);
    let Ok(unused) = bind(&window.shown(7)) else {
        panic!("a place");
    };
    assert_eq!(
        (unused.frame().frame_seq, unused.frame().geometry_seq),
        (7, 1),
        "the frame that was taken"
    );
    window.video.publish(FRAME, 20);
    assert_eq!(
        bind(&window.shown(8)).err(),
        Some(LiveViewPictureAbsence::Busy)
    );
    drop(unused);

    let (first, bound) = window.press(&window.shown(8), narrow);
    assert!(bound.is_ok(), "the place came back");
    window.video.publish(FRAME, 30);
    let (second, bound) = window.press(&window.shown(9), narrow);
    assert_eq!(bound, Err(LiveViewPictureAbsence::Busy));
    let events = all_events(&window.host);
    let (intent, _) = input_of(&events, second);
    assert_eq!(before_frame(intent), None);

    // The control ends: the second press's later picture is not waited for.
    window
        .host
        .end_press_pictures_for_test(window.instance)
        .expect("the control's end");
    window.hold(false);
    let told = window.told(first, STORED.len() + 1);
    assert_eq!(types(&told[..5]), STORED);
    assert_eq!(absence(&told[5]), Some("busy"));
    let told = window.told(second, 1);
    assert_eq!(absence(&told[0]), Some("unchanged"));
    wait_until("every place to be free", || {
        window
            .host
            .press_pictures_settled_for_test()
            .expect("the pictures")
    });
    window.host.close().expect("close host");
}

#[test]
fn e9_a_closed_capacity_gate_keeps_the_pictures_out_and_no_press() {
    let window = Window::held(6_109);
    window.hold(true);
    let (first, bound) = window.press(&window.shown(1), PressPictureSettings::default());
    let frame = bound.expect("the frame's identity");
    window.video.publish(FRAME, 20);
    window.free.store(0, Ordering::Release);
    let now = window.clock.sample().expect("the clock").unix_ms;
    window
        .host
        .sample_performance_for_test(now)
        .expect("the sample that closes the gate");
    // The picture after the first press is taken while the gate is closed, and the second has none.
    let (second, bound) = window.press(&window.shown(2), earlier_alone());
    assert!(bound.is_ok(), "the picture after the press before it");
    window.video.publish(FRAME, 30);
    let (third, bound) = window.press(&window.shown(3), earlier_alone());
    assert_eq!(bound, Err(LiveViewPictureAbsence::Capacity));
    window.hold(false);

    let told = window.told(first, FAILED.len() + 1);
    assert_eq!(types(&told[..2]), FAILED);
    assert_eq!(named(&told[..2]), (Some(frame), None));
    let refused = told[1].payload().outcome().expect("the gate's refusal");
    assert_eq!(refused.code().as_str(), "capacity_admission_refused");
    assert_eq!(absence(&told[2]), Some("capacity"));
    // The second press was on the picture the first one's could not store, and tried it again.
    assert_eq!(types(&window.told(second, FAILED.len())), FAILED);
    window.told(third, 0);
    window.host.close().expect("close host");
}

#[test]
fn e10_the_runtimes_stop_stores_what_waits_and_records_what_it_has_no_time_for() {
    let window = Window::held(6_110);
    window.hold(true);
    let (request, _) = window.press(&window.shown(1), PressPictureSettings::default());
    window.video.publish(FRAME, 20);
    let report = window.evidence();
    let told = of_pictures(report.page.events, request);
    assert_eq!(types(&told), [STORED, STORED].concat());
    assert!(report.gaps.is_empty(), "{:?}", report.gaps);

    let window = Window::held(6_111);
    window.hold(true);
    let no_time = PressPictureSettings {
        stop_within_ms: 0,
        ..PressPictureSettings::default()
    };
    let (request, bound) = window.press(&window.shown(1), no_time);
    window.video.publish(FRAME, 20);
    let told = of_pictures(window.evidence().page.events, request);
    assert_eq!(types(&told[..2]), FAILED);
    assert_eq!(named(&told[..2]), (bound.ok(), None));
    assert!(
        told[1]
            .payload()
            .outcome()
            .is_some_and(|outcome| outcome.is(HostCode::RuntimeStopping))
    );
    assert_eq!(told.len(), 3);
    assert_eq!(absence(&told[2]), Some("store_failed"));
}

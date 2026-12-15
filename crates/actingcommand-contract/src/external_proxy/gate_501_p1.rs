// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #501 P1 (contracts/external-proxy.md; `external-proxy` 1): the line protocol's codec,
// through the bytes a writer writes and the reader reads. No clock, no process, no device.
// - t1: both greetings, then every request kind (the three application actions among them) and
//   every answer it can get, round-trip; a greeting, a tap and a frame answer are pinned byte for
//   byte.
// - t2: the `lent` form: its greeting names no device; before `ready` a request is
//   `handshake_expected`; after it probe messages are taken and every other frame is `lent_frame`.
// - t3: the `proxy` form: before `ready` nothing else is taken; after it requests of the closed
//   set come numbered 1, 2, 3 (a gap, a repeat or 0 is `sequence_mismatch`); a kind outside the set
//   (text, a command, separate touches, the handshake again) is `kind_unknown`; a member outside a
//   kind's own is `header_shape`; a value out of its bounds is `value_invalid` both when written
//   and when read, a value at its bound is taken; a request with a body is `body_unexpected`.
// - t4: framing: an empty stream is a closed output; a log line is `magic_mismatch`; a stream that
//   ends inside a frame is `truncated` wherever it ends; a header of the bound reads, one byte more
//   is `header_too_long`, a body over its bound is `body_too_long`, both from the prefix alone;
//   frames are read one by one and not past their end; a header that is not JSON is
//   `header_unreadable`, JSON without a kind word `header_shape`.
// - t5: the handshake on both sides: another protocol is `protocol_mismatch`, written or read;
//   another nonce `nonce_mismatch`; a label of 0 or 65 bytes or not printable ASCII
//   `value_invalid`, one of 64 bytes taken.
// - t6: a frame answer: its body is width by height by its pixel's bytes, rgb8 and rgba8; another
//   size is `body_size_mismatch` written or read; a zero side or id is `value_invalid`; a frame
//   answers only a capture and a capture's `ok` always has one; a body elsewhere is
//   `body_unexpected`; another seq `sequence_mismatch`.
// - t7: every refusal has its own case and its own word.
// - t8: the probe messages: an event (with and without the sender's time, an empty body and one of
//   the bound) and an image (rgb8, rgba8, PNG, naming an event) round-trip; each kind is numbered
//   on its own and between a proxy program's requests, which keep theirs (a gap, a repeat or 0 is
//   `sequence_mismatch`); a topic outside its words or bound and a format outside its vocabulary
//   are refused; a body over its kind's bound is `body_too_long` (read, an event's within the
//   frame's bound is an oversized event since Workflow #501 S4 fix round 1); a raw image of another size or a
//   PNG naming another size is `body_size_mismatch`, bytes that are no PNG `value_invalid`, as an
//   image naming an event not yet sent; the probe level only says what the run keeps.

use super::*;
use serde_json::json;
use std::collections::BTreeSet;

const NONCE: &str = "0123456789abcdef0123456789abcdef";
const DEVICE: &str = "00112233445566778899aabbccddeeff";

fn hello(device_access: DeviceAccess) -> Hello {
    Hello {
        protocol: PROTOCOL,
        nonce: NONCE.to_owned(),
        device_access,
        probe: ProbeLevel::Frames,
        device: (device_access == DeviceAccess::Proxy).then(|| DEVICE.to_owned()),
    }
}

fn ready() -> Ready {
    Ready {
        protocol: PROTOCOL,
        nonce: NONCE.to_owned(),
        adapter_name: "neutral-adapter".to_owned(),
        adapter_version: "1.2.3".to_owned(),
        engine_version: "engine 4.5.6-beta.7".to_owned(),
    }
}

/// The bytes `frame` travels as.
fn wire(frame: &WireFrame) -> Vec<u8> {
    let mut bytes = Vec::new();
    frame
        .write_to(&mut bytes)
        .expect("a frame writes to memory");
    bytes
}

fn read(bytes: &[u8]) -> Result<Option<WireFrame>, ReadError> {
    let mut reader = bytes;
    read_frame(&mut reader)
}

/// The one frame `bytes` hold.
fn frame_of(bytes: &[u8]) -> WireFrame {
    match read(bytes) {
        Ok(Some(frame)) => frame,
        other => panic!("one frame expected: {other:?}"),
    }
}

/// The refusal reading `bytes` meets.
fn read_refusal(bytes: &[u8]) -> Refusal {
    match read(bytes) {
        Err(ReadError::Refused(refusal)) => refusal,
        other => panic!("a refusal expected: {other:?}"),
    }
}

/// A frame of `header` and `body` as raw bytes, whatever they hold.
fn raw(header: &[u8], body: &[u8]) -> Vec<u8> {
    let mut bytes = prefix(
        u32::try_from(header.len()).expect("a header length"),
        u32::try_from(body.len()).expect("a body length"),
    );
    bytes.extend_from_slice(header);
    bytes.extend_from_slice(body);
    bytes
}

/// The prefix of a frame whose lengths are `header` and `body`.
fn prefix(header: u32, body: u32) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    bytes.extend_from_slice(&header.to_be_bytes());
    bytes.extend_from_slice(&body.to_be_bytes());
    bytes
}

/// The frame of the JSON header `header`, with `body`.
fn json_frame_with(header: &Value, body: &[u8]) -> WireFrame {
    frame_of(&raw(
        &serde_json::to_vec(header).expect("a JSON header"),
        body,
    ))
}

/// The frame of the JSON header `header` and no body.
fn json_frame(header: &Value) -> WireFrame {
    json_frame_with(header, &[])
}

/// The header of a message of `kind` with the members of `members`, as a writer that breaks a
/// rule writes it.
fn header_with(kind: &str, members: &impl Serialize) -> Value {
    let mut header = serde_json::to_value(members).expect("JSON");
    header[KIND] = json!(kind);
    header
}

/// The header of request `seq` asking `action`, as a writer that breaks a rule writes it.
fn request_header(seq: u64, action: &Action) -> Value {
    let mut header = serde_json::to_value(action).expect("JSON");
    header[SEQ] = json!(seq);
    header
}

/// A Runtime that greeted a `proxy` program and took its `ready`.
fn serving() -> ServerState {
    let (mut server, _) = ServerState::open(hello(DeviceAccess::Proxy)).expect("the greeting");
    let reply = frame_of(&wire(&ready().encode().expect("ready")));
    assert_eq!(server.accept(reply), Ok(Inbound::Ready(ready())));
    server
}

/// A Runtime that has served `count` captures.
fn served(count: u64) -> ServerState {
    let mut server = serving();
    for seq in 1..=count {
        let request = Request {
            seq,
            action: Action::Capture,
        };
        let frame = request.encode().expect("a capture");
        assert_eq!(server.accept(frame), Ok(Inbound::Request(request)));
    }
    server
}

fn capture(seq: u64) -> Request {
    Request {
        seq,
        action: Action::Capture,
    }
}

fn tap(seq: u64, x: i32) -> Request {
    Request {
        seq,
        action: Action::Tap { frame: 1, x, y: 1 },
    }
}

fn image(pixel_format: PixelFormat, pixels: Vec<u8>) -> FrameImage {
    FrameImage {
        id: 7,
        width: 2,
        height: 2,
        pixel_format,
        pixels,
    }
}

/// Event `seq` of the topic `task_done` with the body `bytes`.
fn event(seq: u64, bytes: &[u8]) -> Event {
    Event {
        seq,
        sent_ms: Some(1_700_000_000_000 + seq),
        topic: "task_done".to_owned(),
        bytes: bytes.to_vec(),
    }
}

/// Image `seq`, rgb8 of 2 by 1 pixels, of the event `event`.
fn raw_image(seq: u64, event: Option<u64>) -> Image {
    Image {
        seq,
        sent_ms: None,
        event,
        width: 2,
        height: 1,
        format: ImageFormat::Rgb8,
        bytes: vec![1, 2, 3, 4, 5, 6],
    }
}

/// The head of a PNG file of `width` by `height` pixels and a few bytes after it; the codec reads
/// no further than its size.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = PNG_HEAD.to_vec();
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
    bytes
}

#[test]
fn p1_t1_every_request_and_answer_round_trips() {
    for device_access in [DeviceAccess::Lent, DeviceAccess::Proxy] {
        let (_, greeting) = ServerState::open(hello(device_access)).expect("the greeting");
        assert_eq!(
            decode_hello(&frame_of(&wire(&greeting))),
            Ok(hello(device_access))
        );
    }
    let mut server = serving();
    let actions = [
        Action::Capture,
        Action::Tap {
            frame: 1,
            x: 0,
            y: 719,
        },
        Action::Swipe {
            frame: 1,
            x1: 10,
            y1: 20,
            x2: 1270,
            y2: 20,
            duration_ms: 300,
        },
        Action::LongTap {
            frame: 2,
            x: 640,
            y: 360,
            duration_ms: MAX_INPUT_DURATION_MS,
        },
        Action::Drag {
            frame: 2,
            points: vec![
                InputPathPoint { x: 1, y: 2 },
                InputPathPoint { x: 3, y: 4 },
                InputPathPoint { x: 5, y: 6 },
            ],
            segment_duration_ms: vec![1, MAX_INPUT_DURATION_MS],
            corner_hold_ms: 0,
        },
        Action::Key {
            frame: 2,
            key: "back".to_owned(),
        },
        Action::Application {
            action: ApplicationLifecycleAction::Launch,
        },
        Action::Application {
            action: ApplicationLifecycleAction::Stop,
        },
        Action::Application {
            action: ApplicationLifecycleAction::Restart,
        },
    ];
    for (seq, action) in (1_u64..).zip(actions) {
        let request = Request { seq, action };
        let frame = frame_of(&wire(&request.encode().expect("the request encodes")));
        let header: Value = serde_json::from_slice(frame.header()).expect("a JSON header");
        assert_eq!(
            header[KIND],
            serde_json::to_value(request.action.kind()).expect("the kind's word"),
            "{header}"
        );
        assert!(request.action.kind().is_request(), "{header}");
        assert_eq!(header[SEQ], json!(seq), "{header}");
        assert!(frame.body().is_empty(), "{header}");
        assert_eq!(server.accept(frame), Ok(Inbound::Request(request.clone())));
        let done = if request.action.kind() == Kind::Capture {
            AnswerResult::Frame(image(PixelFormat::Rgb8, vec![9; 12]))
        } else {
            AnswerResult::Done
        };
        for result in [done, AnswerResult::Unsupported, AnswerResult::Refused] {
            let answer = Answer { seq, result };
            let written = answer.clone().encode(&request).expect("the answer encodes");
            assert_eq!(
                decode_answer(frame_of(&wire(&written)), &request),
                Ok(answer)
            );
        }
    }

    // The bytes themselves, for a program written in another language.
    let (_, greeting) = ServerState::open(hello(DeviceAccess::Proxy)).expect("the greeting");
    let greeting_header = br#"{"kind":"hello","protocol":1,"nonce":"0123456789abcdef0123456789abcdef","device_access":"proxy","probe":"frames","device":"00112233445566778899aabbccddeeff"}"#;
    let greeting_bytes = wire(&greeting);
    assert_eq!(greeting_bytes, raw(greeting_header, &[]));
    assert_eq!(greeting_bytes[..4], [0x89, 0x41, 0x43, 0x58]);
    let request = tap(2, 0);
    assert_eq!(
        wire(&request.encode().expect("a tap")),
        raw(br#"{"kind":"tap","seq":2,"frame":1,"x":0,"y":1}"#, &[])
    );
    let request = capture(1);
    let answer = Answer {
        seq: 1,
        result: AnswerResult::Frame(FrameImage {
            id: 1,
            width: 2,
            height: 1,
            pixel_format: PixelFormat::Rgb8,
            pixels: vec![1, 2, 3, 4, 5, 6],
        }),
    };
    let answer_bytes = wire(&answer.encode(&request).expect("a frame answer"));
    assert_eq!(
        answer_bytes,
        raw(
            br#"{"kind":"answer","seq":1,"result":"ok","frame":{"id":1,"width":2,"height":1,"pixel_format":"rgb8"}}"#,
            &[1, 2, 3, 4, 5, 6]
        )
    );
    assert_eq!(answer_bytes[8..PREFIX_BYTES], [0, 0, 0, 6]);
}

#[test]
fn p1_t2_lent_takes_the_handshake_then_only_probe_messages() {
    let (mut server, greeting) =
        ServerState::open(hello(DeviceAccess::Lent)).expect("the greeting");
    let header: Value = serde_json::from_slice(greeting.header()).expect("a JSON header");
    assert_eq!(header["device_access"], json!("lent"), "{header}");
    assert!(header.get("device").is_none(), "{header}");

    // Before `ready`, a request is not the handshake.
    let (mut early, _) = ServerState::open(hello(DeviceAccess::Lent)).expect("the greeting");
    let request = tap(1, 1).encode().expect("a tap");
    assert_eq!(
        early.accept(request.clone()),
        Err(Refusal::HandshakeExpected)
    );
    let (mut early, _) = ServerState::open(hello(DeviceAccess::Lent)).expect("the greeting");
    let note = event(1, b"{}").encode().expect("an event");
    assert_eq!(early.accept(note), Err(Refusal::HandshakeExpected));

    let reply = ready().encode().expect("ready");
    assert_eq!(server.accept(reply.clone()), Ok(Inbound::Ready(ready())));
    assert_eq!(server.hello().device_access, DeviceAccess::Lent);
    // After it the probe messages are taken, each numbered on its own.
    for seq in 1..=2 {
        let note = event(seq, b"{\"step\":1}");
        assert_eq!(
            server.accept(note.clone().encode().expect("an event")),
            Ok(Inbound::Event(note))
        );
        let picture = raw_image(seq, Some(seq));
        assert_eq!(
            server.accept(picture.clone().encode().expect("an image")),
            Ok(Inbound::Image(picture))
        );
    }
    // Nothing else is: a request, a capture, `ready` again, an unknown kind.
    for frame in [
        request,
        capture(1).encode().expect("a capture"),
        reply,
        json_frame(&json!({"kind": "shell", "seq": 1})),
    ] {
        let shown = format!("{frame:?}");
        assert_eq!(server.accept(frame), Err(Refusal::LentFrame), "{shown}");
    }

    // A `lent` greeting names no device and a `proxy` greeting names one: neither written nor
    // read otherwise.
    let mut lent = hello(DeviceAccess::Lent);
    lent.device = Some(DEVICE.to_owned());
    let mut proxy = hello(DeviceAccess::Proxy);
    proxy.device = None;
    let mut short = hello(DeviceAccess::Proxy);
    short.device = Some("00ff".to_owned());
    for wrong in [lent, proxy, short] {
        assert_eq!(
            decode_hello(&json_frame(&header_with("hello", &wrong))),
            Err(Refusal::ValueInvalid),
            "{wrong:?}"
        );
        assert_eq!(ServerState::open(wrong).err(), Some(Refusal::ValueInvalid));
    }
}

#[test]
fn p1_t3_proxy_serves_requests_of_the_closed_set_in_sequence() {
    // Before `ready`, nothing else is taken.
    for header in [
        json!({"kind": "capture", "seq": 1}),
        json!({"kind": "shell", "seq": 1}),
        json!({"kind": "hello"}),
        json!({"kind": "event", "seq": 1, "topic": "task_done"}),
    ] {
        let (mut server, _) = ServerState::open(hello(DeviceAccess::Proxy)).expect("greeting");
        assert_eq!(
            server.accept(json_frame(&header)),
            Err(Refusal::HandshakeExpected),
            "{header}"
        );
    }

    // In sequence: the next after three is 4; a gap, a repeat or 0 is refused.
    let next = tap(4, 1);
    assert_eq!(
        served(3).accept(next.encode().expect("a tap")),
        Ok(Inbound::Request(next))
    );
    for seq in [0, 3, 5, u64::MAX] {
        assert_eq!(
            served(3).accept(json_frame(&json!({"kind": "capture", "seq": seq}))),
            Err(Refusal::SequenceMismatch),
            "{seq}"
        );
    }

    // Outside the closed set, or the handshake again.
    for kind in [
        "ready",
        "hello",
        "answer",
        "text",
        "input_text",
        "shell",
        "touch_down",
        "touch_move",
        "touch_up",
        "scroll",
        "launch",
        "Tap",
    ] {
        assert_eq!(
            serving().accept(json_frame(&json!({"kind": kind, "seq": 1}))),
            Err(Refusal::KindUnknown),
            "{kind}"
        );
    }

    // No member outside a kind's own: no instance, no application's name, no command.
    for header in [
        json!({"kind": "capture", "seq": 1, "instance": "neutral.instance"}),
        json!({"kind": "application", "seq": 1, "action": "launch", "application": "neutral.app"}),
        json!({"kind": "application", "seq": 1, "action": "kill"}),
        json!({"kind": "tap", "seq": 1, "frame": 1, "x": 1}),
        json!({"kind": "tap", "seq": 1, "frame": 1, "x": 1, "y": "2"}),
        json!({"kind": "tap", "seq": 1, "frame": 1, "x": 1, "y": 2, "command": "input"}),
        json!({"kind": "tap", "seq": 1, "frame": null, "x": 1, "y": 2}),
        json!({"kind": "tap", "seq": 1, "frame": 1.0, "x": 1, "y": 2}),
        json!({"kind": "tap", "frame": 1, "x": 1, "y": 2}),
        json!({"kind": "tap", "seq": "1", "frame": 1, "x": 1, "y": 2}),
        json!({"kind": "tap", "seq": 1, "frame": 1, "x": 2_147_483_648_u64, "y": 2}),
        json!({
            "kind": "drag", "seq": 1, "frame": 1,
            "points": [{"x": 1, "y": 2, "pressure": 1}, {"x": 3, "y": 4}],
            "segment_duration_ms": [1], "corner_hold_ms": 0
        }),
    ] {
        assert_eq!(
            serving().accept(json_frame(&header)),
            Err(Refusal::HeaderShape),
            "{header}"
        );
    }

    // Values out of their bounds, written or read.
    let point = InputPathPoint { x: 1, y: 1 };
    for action in [
        Action::Tap {
            frame: 0,
            x: 1,
            y: 1,
        },
        Action::Tap {
            frame: 1,
            x: -1,
            y: 1,
        },
        Action::Swipe {
            frame: 1,
            x1: 0,
            y1: 0,
            x2: 1,
            y2: -1,
            duration_ms: 100,
        },
        Action::Swipe {
            frame: 1,
            x1: 0,
            y1: 0,
            x2: 1,
            y2: 1,
            duration_ms: 0,
        },
        Action::LongTap {
            frame: 1,
            x: 0,
            y: 0,
            duration_ms: MAX_INPUT_DURATION_MS + 1,
        },
        Action::Drag {
            frame: 1,
            points: vec![point],
            segment_duration_ms: Vec::new(),
            corner_hold_ms: 0,
        },
        Action::Drag {
            frame: 1,
            points: vec![point; MAX_PATH_DRAG_POINTS + 1],
            segment_duration_ms: vec![1; MAX_PATH_DRAG_POINTS],
            corner_hold_ms: 0,
        },
        Action::Drag {
            frame: 1,
            points: vec![point, point],
            segment_duration_ms: vec![1, 1],
            corner_hold_ms: 0,
        },
        Action::Drag {
            frame: 1,
            points: vec![point, InputPathPoint { x: -1, y: 0 }],
            segment_duration_ms: vec![1],
            corner_hold_ms: 0,
        },
        Action::Drag {
            frame: 1,
            points: vec![point, point],
            segment_duration_ms: vec![1],
            corner_hold_ms: MAX_INPUT_DURATION_MS + 1,
        },
        Action::Key {
            frame: 1,
            key: String::new(),
        },
        Action::Key {
            frame: 1,
            key: "two words".to_owned(),
        },
        Action::Key {
            frame: 1,
            key: "k".repeat(MAX_INPUT_KEY_BYTES + 1),
        },
    ] {
        let request = Request { seq: 1, action };
        assert_eq!(
            request.encode().err(),
            Some(Refusal::ValueInvalid),
            "{request:?}"
        );
        assert_eq!(
            serving().accept(json_frame(&request_header(1, &request.action))),
            Err(Refusal::ValueInvalid),
            "{request:?}"
        );
    }
    // At their bounds they are taken.
    for action in [
        Action::Key {
            frame: 1,
            key: "k".repeat(MAX_INPUT_KEY_BYTES),
        },
        Action::Drag {
            frame: u64::MAX,
            points: vec![InputPathPoint { x: i32::MAX, y: 0 }; MAX_PATH_DRAG_POINTS],
            segment_duration_ms: vec![MAX_INPUT_DURATION_MS; MAX_PATH_DRAG_POINTS - 1],
            corner_hold_ms: MAX_INPUT_DURATION_MS,
        },
    ] {
        let request = Request { seq: 1, action };
        assert_eq!(
            serving().accept(request.encode().expect("at the bounds")),
            Ok(Inbound::Request(request))
        );
    }

    // A request carries no body.
    let with_body = json_frame_with(&json!({"kind": "capture", "seq": 1}), &[0]);
    assert_eq!(serving().accept(with_body), Err(Refusal::BodyUnexpected));
}

#[test]
fn p1_t4_framing_refuses_a_wrong_magic_overlong_parts_and_truncated_input() {
    // An empty stream is the program's closed output.
    assert!(matches!(read(&[]), Ok(None)));

    // A log line where a frame begins, refused as soon as a byte differs.
    let lines: [&[u8]; 4] = [
        b"INFO adapter started\n",
        b"{\"kind\":\"tap\"}",
        b"x",
        &[0x89, b'A', b'C', b'Y', 0, 0, 0, 2, 0, 0, 0, 0, b'{', b'}'],
    ];
    for line in lines {
        assert_eq!(read_refusal(line), Refusal::MagicMismatch, "{line:?}");
    }

    // A stream that ends inside a frame, wherever it ends.
    let request = wire(&capture(1).encode().expect("a capture"));
    for end in [1, 3, 4, 7, PREFIX_BYTES, request.len() - 1] {
        assert_eq!(read_refusal(&request[..end]), Refusal::Truncated, "{end}");
    }
    let answer = Answer {
        seq: 1,
        result: AnswerResult::Frame(image(PixelFormat::Rgba8, vec![0; 16])),
    };
    let answer = wire(&answer.encode(&capture(1)).expect("a frame answer"));
    assert_eq!(
        read_refusal(&answer[..answer.len() - 1]),
        Refusal::Truncated
    );

    // The bounds: a header of MAX_HEADER_BYTES reads, one more byte does not; the lengths are
    // refused from the prefix alone.
    let mut padded = serde_json::to_vec(&json!({"kind": "capture", "seq": 1})).expect("JSON");
    padded.resize(MAX_HEADER_BYTES as usize, b' ');
    assert_eq!(
        serving().accept(frame_of(&raw(&padded, &[]))),
        Ok(Inbound::Request(capture(1)))
    );
    padded.push(b' ');
    assert_eq!(read_refusal(&raw(&padded, &[])), Refusal::HeaderTooLong);
    assert_eq!(
        read_refusal(&prefix(MAX_HEADER_BYTES + 1, 0)),
        Refusal::HeaderTooLong
    );
    assert_eq!(read_refusal(&prefix(u32::MAX, 0)), Refusal::HeaderTooLong);
    assert_eq!(
        read_refusal(&prefix(2, MAX_BODY_BYTES + 1)),
        Refusal::BodyTooLong
    );
    assert_eq!(read_refusal(&prefix(2, u32::MAX)), Refusal::BodyTooLong);

    // Frames are read one by one, none past its end.
    let first = capture(1).encode().expect("a capture");
    let second = tap(2, 5).encode().expect("a tap");
    let stream = [wire(&first), wire(&second)].concat();
    let mut reader = &stream[..];
    assert!(matches!(read_frame(&mut reader), Ok(Some(frame)) if frame == first));
    assert_eq!(reader.len(), stream.len() - wire(&first).len());
    assert!(matches!(read_frame(&mut reader), Ok(Some(frame)) if frame == second));
    assert!(matches!(read_frame(&mut reader), Ok(None)));

    // A header that is not JSON, and JSON that is not an object with a kind word.
    let unreadable: [&[u8]; 5] = [b"", b"not json", &[0xff, 0xfe], b"{", b"{} {}"];
    for header in unreadable {
        assert_eq!(
            serving().accept(frame_of(&raw(header, &[]))),
            Err(Refusal::HeaderUnreadable),
            "{header:?}"
        );
    }
    for header in [
        json!([1]),
        json!("capture"),
        json!({"seq": 1}),
        json!({"kind": 7, "seq": 1}),
        json!({"kind": null, "seq": 1}),
    ] {
        assert_eq!(
            serving().accept(json_frame(&header)),
            Err(Refusal::HeaderShape),
            "{header}"
        );
    }
}

#[test]
fn p1_t5_the_handshake_checks_protocol_nonce_and_labels_on_both_sides() {
    // Another protocol: the program refuses the greeting, the Runtime the reply, and neither
    // side writes it.
    for protocol in [0, PROTOCOL + 1] {
        let mut greeting = hello(DeviceAccess::Proxy);
        greeting.protocol = protocol;
        assert_eq!(
            decode_hello(&json_frame(&header_with("hello", &greeting))),
            Err(Refusal::ProtocolMismatch)
        );
        assert_eq!(
            ServerState::open(greeting).err(),
            Some(Refusal::ProtocolMismatch)
        );
        let mut reply = ready();
        reply.protocol = protocol;
        assert_eq!(reply.encode().err(), Some(Refusal::ProtocolMismatch));
        for device_access in [DeviceAccess::Lent, DeviceAccess::Proxy] {
            let (mut server, _) = ServerState::open(hello(device_access)).expect("greeting");
            assert_eq!(
                server.accept(json_frame(&header_with("ready", &reply))),
                Err(Refusal::ProtocolMismatch)
            );
        }
    }

    // Another nonce, or none of the nonce's form.
    for nonce in ["f".repeat(TOKEN_BYTES), NONCE.to_uppercase(), String::new()] {
        let mut reply = ready();
        reply.nonce = nonce;
        let (mut server, _) = ServerState::open(hello(DeviceAccess::Lent)).expect("greeting");
        assert_eq!(
            server.accept(json_frame(&header_with("ready", &reply))),
            Err(Refusal::NonceMismatch),
            "{reply:?}"
        );
    }
    let mut greeting = hello(DeviceAccess::Lent);
    greeting.nonce = NONCE.to_uppercase();
    assert_eq!(
        ServerState::open(greeting).err(),
        Some(Refusal::ValueInvalid)
    );

    // The labels: 1 to 64 bytes of printable ASCII.
    let setters: [fn(&mut Ready, String); 3] = [
        |reply, label| reply.adapter_name = label,
        |reply, label| reply.adapter_version = label,
        |reply, label| reply.engine_version = label,
    ];
    for set in setters {
        for label in [
            String::new(),
            "x".repeat(MAX_LABEL_BYTES + 1),
            "tab\there".to_owned(),
            "line\n".to_owned(),
            "caf\u{e9}".to_owned(),
        ] {
            let mut reply = ready();
            set(&mut reply, label);
            assert_eq!(
                reply.encode().err(),
                Some(Refusal::ValueInvalid),
                "{reply:?}"
            );
            let (mut server, _) = ServerState::open(hello(DeviceAccess::Lent)).expect("greeting");
            assert_eq!(
                server.accept(json_frame(&header_with("ready", &reply))),
                Err(Refusal::ValueInvalid),
                "{reply:?}"
            );
        }
        let mut reply = ready();
        set(&mut reply, "~ x".repeat(MAX_LABEL_BYTES / 3) + "~");
        let (mut server, _) = ServerState::open(hello(DeviceAccess::Lent)).expect("greeting");
        assert_eq!(
            server.accept(reply.encode().expect("a label of the bound")),
            Ok(Inbound::Ready(reply))
        );
    }

    // The reply carries no body.
    let reply = header_with("ready", &ready());
    let (mut server, _) = ServerState::open(hello(DeviceAccess::Lent)).expect("greeting");
    assert_eq!(
        server.accept(json_frame_with(&reply, &[1])),
        Err(Refusal::BodyUnexpected)
    );
}

#[test]
fn p1_t6_a_frame_answer_carries_width_by_height_by_pixel_bytes() {
    let request = capture(1);
    for (pixel_format, count) in [(PixelFormat::Rgb8, 12_u8), (PixelFormat::Rgba8, 16)] {
        let answer = Answer {
            seq: 1,
            result: AnswerResult::Frame(image(pixel_format, (0..count).collect())),
        };
        let written = answer.clone().encode(&request).expect("a frame answer");
        assert_eq!(written.body().len(), usize::from(count));
        assert_eq!(
            decode_answer(frame_of(&wire(&written)), &request),
            Ok(answer)
        );
    }

    // Another size of body: refused when written and when read.
    for count in [0, 11, 13, 16] {
        let answer = Answer {
            seq: 1,
            result: AnswerResult::Frame(image(PixelFormat::Rgb8, vec![0; count])),
        };
        assert_eq!(
            answer.encode(&request).err(),
            Some(Refusal::BodySizeMismatch),
            "{count}"
        );
        let header = json!({
            "kind": "answer", "seq": 1, "result": "ok",
            "frame": {"id": 7, "width": 2, "height": 2, "pixel_format": "rgb8"}
        });
        assert_eq!(
            decode_answer(json_frame_with(&header, &vec![0; count]), &request),
            Err(Refusal::BodySizeMismatch),
            "{count}"
        );
    }
    let huge = json!({
        "kind": "answer", "seq": 1, "result": "ok",
        "frame": {"id": 7, "width": u32::MAX, "height": u32::MAX, "pixel_format": "rgba8"}
    });
    assert_eq!(
        decode_answer(json_frame_with(&huge, &[0; 4]), &request),
        Err(Refusal::BodySizeMismatch)
    );

    // A zero side or id.
    for (id, width, height) in [(0, 1, 1), (7, 0, 1), (7, 1, 0)] {
        let zero = FrameImage {
            id,
            width,
            height,
            pixel_format: PixelFormat::Rgb8,
            pixels: Vec::new(),
        };
        let answer = Answer {
            seq: 1,
            result: AnswerResult::Frame(zero),
        };
        assert_eq!(answer.encode(&request).err(), Some(Refusal::ValueInvalid));
        let header = json!({
            "kind": "answer", "seq": 1, "result": "ok",
            "frame": {"id": id, "width": width, "height": height, "pixel_format": "rgb8"}
        });
        assert_eq!(
            decode_answer(json_frame(&header), &request),
            Err(Refusal::ValueInvalid),
            "{header}"
        );
    }

    // A frame answers only a capture, and a capture's `ok` always has one.
    let input = tap(1, 1);
    let framed = Answer {
        seq: 1,
        result: AnswerResult::Frame(image(PixelFormat::Rgb8, vec![0; 12])),
    };
    assert_eq!(framed.encode(&input).err(), Some(Refusal::ValueInvalid));
    let done = Answer {
        seq: 1,
        result: AnswerResult::Done,
    };
    assert_eq!(done.encode(&request).err(), Some(Refusal::ValueInvalid));
    let described = json!({"id": 7, "width": 2, "height": 2, "pixel_format": "rgb8"});
    for (header, answered) in [
        (
            json!({"kind": "answer", "seq": 1, "result": "ok", "frame": described}),
            &input,
        ),
        (
            json!({"kind": "answer", "seq": 1, "result": "ok"}),
            &request,
        ),
        (
            json!({"kind": "answer", "seq": 1, "result": "unsupported", "frame": described}),
            &request,
        ),
    ] {
        let body = if answered.action.kind() == Kind::Capture {
            Vec::new()
        } else {
            vec![0; 12]
        };
        assert_eq!(
            decode_answer(json_frame_with(&header, &body), answered),
            Err(Refusal::ValueInvalid),
            "{header}"
        );
    }

    // A body elsewhere.
    for (header, answered) in [
        (json!({"kind": "answer", "seq": 1, "result": "ok"}), &input),
        (
            json!({"kind": "answer", "seq": 1, "result": "unsupported"}),
            &request,
        ),
        (
            json!({"kind": "answer", "seq": 1, "result": "refused"}),
            &input,
        ),
    ] {
        assert_eq!(
            decode_answer(json_frame_with(&header, &[0]), answered),
            Err(Refusal::BodyUnexpected),
            "{header}"
        );
    }

    // Another seq, another kind, another word.
    let late = Answer {
        seq: 2,
        result: AnswerResult::Unsupported,
    };
    assert_eq!(late.encode(&request).err(), Some(Refusal::SequenceMismatch));
    assert_eq!(
        decode_answer(
            json_frame(&json!({"kind": "answer", "seq": 2, "result": "unsupported"})),
            &request
        ),
        Err(Refusal::SequenceMismatch)
    );
    assert_eq!(
        decode_answer(
            json_frame(&header_with("hello", &hello(DeviceAccess::Proxy))),
            &request
        ),
        Err(Refusal::KindUnknown)
    );
    assert_eq!(
        decode_answer(
            json_frame(&json!({"kind": "answer", "seq": 1, "result": "error"})),
            &request
        ),
        Err(Refusal::HeaderShape)
    );
}

#[test]
fn p1_t7_every_refusal_has_its_own_case_and_its_own_word() {
    let (mut fresh, _) = ServerState::open(hello(DeviceAccess::Proxy)).expect("greeting");
    let (mut lent, _) = ServerState::open(hello(DeviceAccess::Lent)).expect("greeting");
    lent.accept(ready().encode().expect("ready"))
        .expect("the handshake");
    let mut other_nonce = ready();
    other_nonce.nonce = "f".repeat(TOKEN_BYTES);
    let (mut greeted, _) = ServerState::open(hello(DeviceAccess::Lent)).expect("greeting");
    let mut other_protocol = hello(DeviceAccess::Proxy);
    other_protocol.protocol = PROTOCOL + 1;
    let frame_answer = json!({
        "kind": "answer", "seq": 1, "result": "ok",
        "frame": {"id": 7, "width": 2, "height": 2, "pixel_format": "rgb8"}
    });
    let cases = [
        (Refusal::MagicMismatch, read_refusal(b"log\n")),
        (
            Refusal::HeaderTooLong,
            read_refusal(&prefix(MAX_HEADER_BYTES + 1, 0)),
        ),
        (
            Refusal::BodyTooLong,
            read_refusal(&prefix(2, MAX_BODY_BYTES + 1)),
        ),
        (Refusal::Truncated, read_refusal(&MAGIC)),
        (
            Refusal::HeaderUnreadable,
            serving()
                .accept(frame_of(&raw(b"{", &[])))
                .expect_err("not JSON"),
        ),
        (
            Refusal::HeaderShape,
            serving()
                .accept(json_frame(&json!({"seq": 1})))
                .expect_err("no kind"),
        ),
        (
            Refusal::KindUnknown,
            serving()
                .accept(json_frame(&json!({"kind": "text", "seq": 1, "text": "x"})))
                .expect_err("text"),
        ),
        (
            Refusal::HandshakeExpected,
            fresh
                .accept(capture(1).encode().expect("a capture"))
                .expect_err("no handshake"),
        ),
        (
            Refusal::ProtocolMismatch,
            decode_hello(&json_frame(&header_with("hello", &other_protocol)))
                .expect_err("another protocol"),
        ),
        (
            Refusal::NonceMismatch,
            greeted
                .accept(json_frame(&header_with("ready", &other_nonce)))
                .expect_err("another nonce"),
        ),
        (
            Refusal::LentFrame,
            lent.accept(capture(1).encode().expect("a capture"))
                .expect_err("lent"),
        ),
        (
            Refusal::SequenceMismatch,
            serving()
                .accept(capture(2).encode().expect("a capture"))
                .expect_err("a gap"),
        ),
        (
            Refusal::ValueInvalid,
            serving()
                .accept(json_frame(&request_header(1, &tap(1, -1).action)))
                .expect_err("off the frame"),
        ),
        (
            Refusal::BodyUnexpected,
            serving()
                .accept(json_frame_with(&json!({"kind": "capture", "seq": 1}), &[0]))
                .expect_err("a body"),
        ),
        (
            Refusal::BodySizeMismatch,
            decode_answer(json_frame_with(&frame_answer, &[0; 11]), &capture(1))
                .expect_err("a short body"),
        ),
    ];
    for (expected, met) in cases {
        assert_eq!(met, expected);
    }
    let covered: BTreeSet<&str> = cases
        .iter()
        .map(|(expected, _)| expected.as_str())
        .collect();
    let words: BTreeSet<&str> = Refusal::ALL.into_iter().map(Refusal::as_str).collect();
    assert_eq!(covered, words, "one case for every refusal");
    assert_eq!(words.len(), Refusal::ALL.len(), "every word its own");
    for word in words {
        assert!(
            word.split('_')
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_lowercase())),
            "{word}"
        );
    }
}

#[test]
fn p1_t8_probe_messages_round_trip_numbered_and_bounded() {
    // Round trips through the bytes, between a proxy program's requests, which keep their numbers.
    let mut server = serving();
    let mut long = event(2, &b"x".repeat(MAX_EVENT_BYTES as usize));
    long.sent_ms = None;
    for note in [event(1, b""), long] {
        let frame = frame_of(&wire(&note.clone().encode().expect("an event")));
        assert_eq!(frame.body(), note.bytes.as_slice());
        assert_eq!(server.accept(frame), Ok(Inbound::Event(note)));
    }
    assert_eq!(
        server.accept(capture(1).encode().expect("a capture")),
        Ok(Inbound::Request(capture(1)))
    );
    let pictures = [
        raw_image(1, None),
        Image {
            seq: 2,
            sent_ms: Some(5),
            event: Some(2),
            width: 1,
            height: 2,
            format: ImageFormat::Rgba8,
            bytes: vec![0; 8],
        },
        Image {
            seq: 3,
            sent_ms: None,
            event: Some(1),
            width: 640,
            height: 360,
            format: ImageFormat::Png,
            bytes: png(640, 360),
        },
    ];
    for picture in pictures {
        let frame = frame_of(&wire(&picture.clone().encode().expect("an image")));
        assert_eq!(server.accept(frame), Ok(Inbound::Image(picture)));
    }
    assert_eq!(
        server.accept(tap(2, 3).encode().expect("a tap")),
        Ok(Inbound::Request(tap(2, 3)))
    );
    assert_eq!(
        server.accept(event(3, b"[]").encode().expect("an event")),
        Ok(Inbound::Event(event(3, b"[]")))
    );

    // The bytes themselves.
    assert_eq!(
        wire(&event(1, b"{}").encode().expect("an event")),
        raw(
            br#"{"kind":"event","seq":1,"sent_ms":1700000000001,"topic":"task_done"}"#,
            b"{}"
        )
    );
    assert_eq!(
        wire(&raw_image(1, Some(1)).encode().expect("an image")),
        raw(
            br#"{"kind":"image","seq":1,"event":1,"width":2,"height":1,"format":"rgb8"}"#,
            &[1, 2, 3, 4, 5, 6]
        )
    );

    // Each kind numbered on its own: a repeat, a gap or 0.
    for seq in [0, 1, 3] {
        let mut server = serving();
        server
            .accept(event(1, b"").encode().expect("an event"))
            .expect("the first event");
        assert_eq!(
            server.accept(json_frame(&header_with("event", &event(seq, b"")))),
            Err(Refusal::SequenceMismatch),
            "{seq}"
        );
        let mut server = serving();
        server
            .accept(raw_image(1, None).encode().expect("an image"))
            .expect("the first image");
        assert_eq!(
            server.accept(json_frame_with(
                &header_with("image", &raw_image(seq, None)),
                &[1, 2, 3, 4, 5, 6],
            )),
            Err(Refusal::SequenceMismatch),
            "{seq}"
        );
    }

    // A topic outside its words or its bound; one of the bound is taken.
    for topic in [
        String::new(),
        "Task".to_owned(),
        "task-done".to_owned(),
        "task done".to_owned(),
        "t".repeat(MAX_TOPIC_BYTES + 1),
    ] {
        let mut note = event(1, b"");
        note.topic = topic;
        assert_eq!(
            note.clone().encode().err(),
            Some(Refusal::ValueInvalid),
            "{note:?}"
        );
        assert_eq!(
            serving().accept(json_frame(&header_with("event", &note))),
            Err(Refusal::ValueInvalid),
            "{note:?}"
        );
    }
    let mut note = event(1, b"");
    note.topic = "t".repeat(MAX_TOPIC_BYTES);
    assert_eq!(
        serving().accept(note.clone().encode().expect("a topic of the bound")),
        Ok(Inbound::Event(note))
    );

    // A format outside the vocabulary, a member outside a kind's own.
    for format in ["jpeg", "bgr8", "png8", "PNG"] {
        let mut header = header_with("image", &raw_image(1, None));
        header["format"] = json!(format);
        assert_eq!(
            serving().accept(json_frame_with(&header, &[1, 2, 3, 4, 5, 6])),
            Err(Refusal::HeaderShape),
            "{format}"
        );
    }
    for (kind, member) in [("event", "bytes"), ("event", "frame"), ("image", "pixels")] {
        let mut header = if kind == "event" {
            header_with(kind, &event(1, b""))
        } else {
            header_with(kind, &raw_image(1, None))
        };
        header[member] = json!(1);
        let body: &[u8] = if kind == "event" {
            &[]
        } else {
            &[1, 2, 3, 4, 5, 6]
        };
        assert_eq!(
            serving().accept(json_frame_with(&header, body)),
            Err(Refusal::HeaderShape),
            "{header}"
        );
    }

    // Over its kind's bound: refused when written. Workflow #501 S4 fix round 1: read, a frame
    // within the frame's bound is an oversized event, no refusal (`s4_codec_*` below).
    let over = event(1, &b"x".repeat(MAX_EVENT_BYTES as usize + 1));
    assert_eq!(over.clone().encode().err(), Some(Refusal::BodyTooLong));
    assert!(matches!(
        serving().accept(json_frame_with(&header_with("event", &over), &over.bytes)),
        Ok(Inbound::OversizedEvent(_))
    ));
    let mut huge = Image {
        seq: 1,
        sent_ms: None,
        event: None,
        width: 4096,
        height: 4096,
        format: ImageFormat::Png,
        bytes: Vec::new(),
    };
    let header = header_with("image", &huge);
    huge.bytes = b"x".repeat(MAX_IMAGE_BYTES as usize + 1);
    assert_eq!(
        serving().accept(json_frame_with(&header, &huge.bytes)),
        Err(Refusal::BodyTooLong)
    );
    assert_eq!(huge.encode().err(), Some(Refusal::BodyTooLong));

    // Sizes and contents: a raw image of another size, a PNG naming another size, bytes that are
    // no PNG, a zero side, an event not yet sent.
    let mut short = raw_image(1, None);
    short.bytes.pop();
    let mut turned = raw_image(1, None);
    turned.format = ImageFormat::Png;
    turned.bytes = png(1, 2);
    let mut not_png = raw_image(1, None);
    not_png.format = ImageFormat::Png;
    let mut flat = raw_image(1, None);
    flat.height = 0;
    let ahead = raw_image(1, Some(1));
    let mut zero_event = raw_image(1, Some(0));
    zero_event.sent_ms = Some(0);
    for (picture, refusal, written) in [
        (short, Refusal::BodySizeMismatch, true),
        (turned, Refusal::BodySizeMismatch, true),
        (not_png, Refusal::ValueInvalid, true),
        (flat, Refusal::ValueInvalid, true),
        (zero_event, Refusal::ValueInvalid, true),
        (ahead, Refusal::ValueInvalid, false),
    ] {
        let shown = format!("{picture:?}");
        let frame = json_frame_with(&header_with("image", &picture), &picture.bytes);
        assert_eq!(serving().accept(frame), Err(refusal), "{shown}");
        if written {
            assert_eq!(picture.encode().err(), Some(refusal), "{shown}");
        }
    }

    // The level says only what the run keeps: a level that keeps neither still takes both.
    for (level, events, images) in [
        (ProbeLevel::Off, false, false),
        (ProbeLevel::Events, true, false),
        (ProbeLevel::Frames, true, true),
    ] {
        assert_eq!(level.keeps(Kind::Event), events, "{level:?}");
        assert_eq!(level.keeps(Kind::Image), images, "{level:?}");
        assert!(!level.keeps(Kind::Capture), "{level:?}");
        let mut greeting = hello(DeviceAccess::Lent);
        greeting.probe = level;
        let (mut server, written) = ServerState::open(greeting.clone()).expect("the greeting");
        assert_eq!(decode_hello(&written), Ok(greeting));
        server
            .accept(ready().encode().expect("ready"))
            .expect("the handshake");
        assert_eq!(
            server.accept(event(1, b"").encode().expect("an event")),
            Ok(Inbound::Event(event(1, b"")))
        );
        assert_eq!(
            server.accept(raw_image(1, Some(1)).encode().expect("an image")),
            Ok(Inbound::Image(raw_image(1, Some(1))))
        );
    }
    // A greeting without its level, or with another word.
    let mut header = header_with("hello", &hello(DeviceAccess::Lent));
    header
        .as_object_mut()
        .expect("a greeting is an object")
        .shift_remove("probe");
    assert_eq!(
        decode_hello(&json_frame(&header)),
        Err(Refusal::HeaderShape)
    );
    header["probe"] = json!("all");
    assert_eq!(
        decode_hello(&json_frame(&header)),
        Err(Refusal::HeaderShape)
    );
}

/// A Runtime that greeted a `lent` program and took its `ready`.
fn lent_ready() -> ServerState {
    let (mut server, _) = ServerState::open(hello(DeviceAccess::Lent)).expect("the greeting");
    assert_eq!(
        server.accept(ready().encode().expect("ready")),
        Ok(Inbound::Ready(ready()))
    );
    server
}

// Workflow #501 S4 fix round 1 (the coordinator's seventh item): a `lent` handshake has three
// steps. The Runtime makes its `begin` only after the program's `ready`, once: `{"kind":"begin"}`
// and no body, which the program reads back; before `ready`, a second time and on a `proxy` stream
// it makes none. The program reads only that frame as its `begin` (another kind, another member, a
// body are refused), and a `begin` the program sends is none of its frames.
#[test]
fn s4_codec_a_lent_handshake_ends_with_the_runtimes_begin() {
    let (mut early, _) = ServerState::open(hello(DeviceAccess::Lent)).expect("the greeting");
    assert_eq!(early.begin().err(), Some(Refusal::KindUnknown));

    let mut server = lent_ready();
    let begin = server.begin().expect("the begin");
    let bytes = wire(&begin);
    assert_eq!(&bytes[..MAGIC.len()], MAGIC.as_slice());
    let read = frame_of(&bytes);
    assert_eq!(read.header(), br#"{"kind":"begin"}"#.as_slice());
    assert!(read.body().is_empty());
    assert_eq!(decode_begin(&read), Ok(()));
    assert_eq!(Begin.encode(), Ok(begin));
    assert_eq!(server.begin().err(), Some(Refusal::KindUnknown), "once");
    assert_eq!(serving().begin().err(), Some(Refusal::KindUnknown), "proxy");

    let greeting = hello(DeviceAccess::Lent).encode().expect("the greeting");
    assert_eq!(decode_begin(&greeting), Err(Refusal::KindUnknown));
    assert_eq!(
        decode_begin(&json_frame(&json!({"kind": "begin", "now": 1}))),
        Err(Refusal::HeaderShape)
    );
    assert_eq!(
        decode_begin(&json_frame_with(&json!({"kind": "begin"}), &[0])),
        Err(Refusal::BodyUnexpected)
    );

    let from_program = Begin.encode().expect("a begin");
    assert_eq!(
        lent_ready().accept(from_program.clone()),
        Err(Refusal::LentFrame)
    );
    let (mut fresh, _) = ServerState::open(hello(DeviceAccess::Lent)).expect("the greeting");
    assert_eq!(fresh.accept(from_program), Err(Refusal::HandshakeExpected));
}

// Workflow #501 S4 fix round 1 (the review's sixth item, its third point): an event whose frame is
// whole and within the frame's bound, its header an event's and next in sequence, but whose body
// is over an event's bound is no refusal: the reader hands it on as an oversized event (its
// number, time, topic and size, no bytes) and the next event follows it in sequence. Its header
// still has to be right (out of sequence, a topic outside its words), and a frame over the frame's
// own bound is still `body_too_long`, from its prefix alone.
#[test]
fn s4_codec_an_event_over_its_bound_within_the_frame_is_no_refusal() {
    let mut server = lent_ready();
    let over = event(1, &b"x".repeat(MAX_EVENT_BYTES as usize + 1));
    assert_eq!(
        server.accept(json_frame_with(&header_with("event", &over), &over.bytes)),
        Ok(Inbound::OversizedEvent(OversizedEvent {
            seq: 1,
            sent_ms: over.sent_ms,
            topic: over.topic.clone(),
            body_bytes: u64::from(MAX_EVENT_BYTES) + 1,
        }))
    );
    assert_eq!(
        server.accept(event(2, b"next").encode().expect("an event")),
        Ok(Inbound::Event(event(2, b"next")))
    );

    let ahead = event(4, &b"x".repeat(MAX_EVENT_BYTES as usize + 1));
    assert_eq!(
        server.accept(json_frame_with(&header_with("event", &ahead), &ahead.bytes)),
        Err(Refusal::SequenceMismatch)
    );
    let mut shouting = event(1, &b"x".repeat(MAX_EVENT_BYTES as usize + 1));
    shouting.topic = "Task".to_owned();
    assert_eq!(
        lent_ready().accept(json_frame_with(
            &header_with("event", &shouting),
            &shouting.bytes
        )),
        Err(Refusal::ValueInvalid)
    );
    assert_eq!(
        read_refusal(&prefix(2, MAX_BODY_BYTES + 1)),
        Refusal::BodyTooLong
    );
}

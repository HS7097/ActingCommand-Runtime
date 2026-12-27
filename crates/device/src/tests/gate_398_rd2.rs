// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #398 RD-2 (model-398 v1.1 §4.1, §4.2 and §12 row RD-2-T1): the decoder of
// `adb track-devices` output. Several length-prefixed frames in one read, the empty list and a
// frame cut anywhere by reads give the right device lists; an output of unknown shape (bad
// hexadecimal, a payload no line of which is a serial, a tab and a state, one that is not text, a
// carriage return without its newline) is refused, never guessed; the carriage return a Windows
// adb writes before each newline is not, and a line that names no device beside one that does is
// left out alone. Every frame is hand-written neutral text and no process
// runs; the serials are neutral fakes, distinct from the other device tests' so their labels stay
// their own, and a list never shows one.

use crate::{
    DeviceSerial, TrackDevicesDecoder, TrackDevicesProtocolInvalid, TrackedDevices,
    link_state_of_adb_state,
};
use actingcommand_contract::DeviceLinkState;

const SERIAL_A: &str = "TESTSERIAL0021";
const SERIAL_B: &str = "TESTSERIAL0022";

// One frame as adb writes it: four hexadecimal digits of the payload's length, then the payload.
fn frame(payload: &str) -> Vec<u8> {
    format!("{:04x}{payload}", payload.len()).into_bytes()
}

#[test]
fn rd2_t1_frames_decode_into_whole_lists_in_one_read_or_across_reads() {
    let handset_a = DeviceSerial::handset(SERIAL_A, "rd2-decoder-a");
    let handset_b = DeviceSerial::handset(SERIAL_B, "rd2-decoder-b");
    let mut decoder = TrackDevicesDecoder::new();
    let mut bytes = frame(&format!("{SERIAL_A}\tdevice\n{SERIAL_B}\tunauthorized\n"));
    bytes.extend(frame(&format!("{SERIAL_A}\toffline\n")));
    bytes.extend(frame(""));
    let lists = decoder.push(&bytes).expect("three whole frames");
    let [both, one, none] = lists.as_slice() else {
        panic!("three lists: {lists:?}");
    };
    assert_eq!(both.len(), 2);
    assert_eq!(both.state_of(&handset_a), DeviceLinkState::Device);
    assert_eq!(both.state_of(&handset_b), DeviceLinkState::Unauthorized);
    assert_eq!(one.state_of(&handset_a), DeviceLinkState::Offline);
    // A bound serial the list does not name is absent; the empty list names none.
    assert_eq!(one.state_of(&handset_b), DeviceLinkState::Absent);
    assert!(none.is_empty());
    assert_eq!(none.state_of(&handset_a), DeviceLinkState::Absent);
    // A list shows its states, never a serial.
    let shown = format!("{lists:?}");
    assert!(
        !shown.contains(SERIAL_A) && !shown.contains(SERIAL_B),
        "{shown}"
    );

    // A frame cut by the reads anywhere waits for its rest.
    let whole = frame(&format!("{SERIAL_B}\tdevice\n"));
    for cut in 1..whole.len() {
        let mut decoder = TrackDevicesDecoder::new();
        assert!(
            decoder
                .push(&whole[..cut])
                .expect("a part frame")
                .is_empty(),
            "cut {cut}"
        );
        let lists = decoder.push(&whole[cut..]).expect("the rest of the frame");
        let [list] = lists.as_slice() else {
            panic!("one list after cut {cut}: {lists:?}");
        };
        assert_eq!(
            list.state_of(&handset_b),
            DeviceLinkState::Device,
            "cut {cut}"
        );
    }
    // A stand-in serial without a raw value is never listed.
    assert_eq!(
        both.state_of(&DeviceSerial::unbound_handset("rd2-decoder-unbound")),
        DeviceLinkState::Absent
    );
}

#[test]
fn rd2_t1_adb_state_words_give_their_link_states() {
    for (word, state) in [
        ("device", DeviceLinkState::Device),
        ("offline", DeviceLinkState::Offline),
        ("unauthorized", DeviceLinkState::Unauthorized),
        (
            "no permissions (missing udev rules? user is in the plugdev group)",
            DeviceLinkState::NoPermissions,
        ),
        ("authorizing", DeviceLinkState::Other),
        ("connecting", DeviceLinkState::Other),
        ("recovery", DeviceLinkState::Other),
        ("sideload", DeviceLinkState::Other),
        ("bootloader", DeviceLinkState::Other),
    ] {
        assert_eq!(link_state_of_adb_state(word), state, "{word}");
        let handset = DeviceSerial::handset(SERIAL_A, "rd2-decoder-a");
        let lists = TrackDevicesDecoder::new()
            .push(&frame(&format!("{SERIAL_A}\t{word}\n")))
            .expect("one frame");
        let [list] = lists.as_slice() else {
            panic!("one list for {word}: {lists:?}");
        };
        assert_eq!(list.state_of(&handset), state, "{word}");
    }
}

#[test]
fn rd2_t1_an_output_of_unknown_shape_is_protocol_invalid() {
    let mut not_text = b"0002".to_vec();
    not_text.extend([0xff, 0xfe]);
    for (case, bytes) in [
        ("length not hexadecimal", b"00g1x".to_vec()),
        ("length with a sign", b"+001x".to_vec()),
        ("line without a tab", frame(&format!("{SERIAL_A} device\n"))),
        (
            "payload without its last newline",
            frame(&format!("{SERIAL_A}\tdevice")),
        ),
        (
            "state with a control character",
            frame(&format!("{SERIAL_A}\tdevice\u{7}\n")),
        ),
        (
            "length that ends inside a line",
            format!("0010{SERIAL_A}\tdevice\n").into_bytes(),
        ),
        ("empty serial", frame("\tdevice\n")),
        ("empty state", frame(&format!("{SERIAL_A}\t\n"))),
        ("payload not text", not_text),
    ] {
        assert_eq!(
            TrackDevicesDecoder::new().push(&bytes),
            Err(TrackDevicesProtocolInvalid),
            "{case}"
        );
    }
    // A good frame before the bad one does not save the read.
    let mut bytes = frame(&format!("{SERIAL_A}\tdevice\n"));
    bytes.extend(b"zzzz");
    assert_eq!(
        TrackDevicesDecoder::new().push(&bytes),
        Err(TrackDevicesProtocolInvalid)
    );
}

// What a Windows adb 37.0.1 wrote for six devices (read on 2026-12-28), byte for byte but for the
// serials, which are neutral ones of the same lengths: 121 bytes, the length 0x6f counting each
// newline once while each is written as a carriage return and a newline.
const WINDOWS_OUTPUT: &[u8] = b"006f\
    TESTSN01\tdevice\r\n\
    TESTSN02\tdevice\r\n\
    TESTSERIAL000023\tdevice\r\n\
    TESTSERIAL24\tdevice\r\n\
    TESTSN05\tdevice\r\n\
    TESTSERIAL6\tdevice\r\n";
const WINDOWS_SERIALS: [&str; 6] = [
    "TESTSN01",
    "TESTSN02",
    "TESTSERIAL000023",
    "TESTSERIAL24",
    "TESTSN05",
    "TESTSERIAL6",
];

// Every list one decoder gives for `reads`, in order.
fn lists_of<'a>(reads: impl IntoIterator<Item = &'a [u8]>) -> Vec<TrackedDevices> {
    let mut decoder = TrackDevicesDecoder::new();
    reads
        .into_iter()
        .flat_map(|read| decoder.push(read).expect("a known output"))
        .collect()
}

#[test]
fn rd2_t1_a_windows_adbs_carriage_returns_decode_alike_wherever_the_reads_cut() {
    assert_eq!(WINDOWS_OUTPUT.len(), 121);
    let whole = lists_of([WINDOWS_OUTPUT]);
    let [list] = whole.as_slice() else {
        panic!("one list: {whole:?}");
    };
    assert_eq!(list.states(), [DeviceLinkState::Device; 6]);
    for serial in WINDOWS_SERIALS {
        assert_eq!(
            list.state_of(&DeviceSerial::handset(serial, "rd2-decoder-windows")),
            DeviceLinkState::Device,
            "{serial}"
        );
    }

    // Cut once anywhere (inside the length, between a carriage return and its newline) and read a
    // byte at a time: the same list, and none before the last newline.
    for cut in 1..WINDOWS_OUTPUT.len() {
        let (first, rest) = WINDOWS_OUTPUT.split_at(cut);
        assert!(lists_of([first]).is_empty(), "cut {cut}");
        assert_eq!(lists_of([first, rest]), whole, "cut {cut}");
    }
    assert_eq!(lists_of(WINDOWS_OUTPUT.chunks(1)), whole);

    // Frames one after the other, an empty one and one written with newlines alone among them.
    let mut bytes = WINDOWS_OUTPUT.repeat(2);
    bytes.extend(frame(""));
    bytes.extend(frame(&format!("{SERIAL_A}\toffline\n")));
    bytes.extend(WINDOWS_OUTPUT);
    for size in [bytes.len(), 1] {
        let lists = lists_of(bytes.chunks(size));
        let [first, second, none, newline, last] = lists.as_slice() else {
            panic!("five lists in reads of {size}: {lists:?}");
        };
        assert_eq!([first, second, last], [list; 3], "reads of {size}");
        assert!(none.is_empty(), "reads of {size}");
        assert_eq!(
            newline.states(),
            [DeviceLinkState::Offline],
            "reads of {size}"
        );
    }
}

#[test]
fn rd2_t1_a_carriage_return_without_its_newline_is_protocol_invalid() {
    for (case, payload) in [
        ("inside a state", format!("{SERIAL_A}\tdev\rice\n")),
        (
            "in place of a newline",
            format!("{SERIAL_A}\tdevice\r{SERIAL_B}\tdevice\n"),
        ),
        ("twice", format!("{SERIAL_A}\tdevice\r\r\n")),
    ] {
        assert_eq!(
            TrackDevicesDecoder::new().push(&frame(&payload)),
            Err(TrackDevicesProtocolInvalid),
            "{case}"
        );
    }
    // At the end of a read it waits for the next one's first byte, which decides.
    let mut decoder = TrackDevicesDecoder::new();
    let cut = format!("0016{SERIAL_A}\tdevice\r");
    assert_eq!(decoder.push(cut.as_bytes()), Ok(Vec::new()));
    assert_eq!(decoder.push(b"0000"), Err(TrackDevicesProtocolInvalid));
    // A length that counts the carriage returns is not adb's: its frame takes the first byte of
    // the next one, and no list is given for either.
    let mut decoder = TrackDevicesDecoder::new();
    let counted = frame(&format!("{SERIAL_A}\tdevice\r\n"));
    assert_eq!(decoder.push(&counted), Ok(Vec::new()));
    assert_eq!(decoder.push(b"0000"), Err(TrackDevicesProtocolInvalid));
}

// Since 0.12.198: a line is cut at its first tab and its serial kept as adb wrote it, spaces and all
// (adb writes `(no serial number)` for a device without one), so such a device beside a bound
// handset costs that handset nothing.
#[test]
fn rd2_t1_a_serial_with_spaces_is_kept_as_it_is_and_the_others_are_read() {
    const SPACED: &str = "TEST SERIAL  0025";
    let bytes = frame(&format!(
        "(no serial number)\tdevice\n{SPACED}\toffline\n{SERIAL_A}\tunauthorized\n"
    ));
    let lists = lists_of([bytes.as_slice()]);
    let [list] = lists.as_slice() else {
        panic!("one list: {lists:?}");
    };
    assert_eq!(
        list.states(),
        [
            DeviceLinkState::Device,
            DeviceLinkState::Offline,
            DeviceLinkState::Unauthorized
        ]
    );
    assert_eq!(list.skipped_lines(), 0);
    for (serial, state) in [
        (SPACED, DeviceLinkState::Offline),
        (SERIAL_A, DeviceLinkState::Unauthorized),
        ("TESTSERIAL0025", DeviceLinkState::Absent),
    ] {
        assert_eq!(
            list.state_of(&DeviceSerial::handset(serial, "rd2-decoder-spaced")),
            state,
            "{serial}"
        );
    }
    assert!(!format!("{list:?}").contains(SPACED), "{list:?}");
}

// Since 0.12.198: a line that is no serial, tab and state is left out of its list and counted, before
// or after a line that is one, which is read; a payload with no other line is still of an unknown
// shape, never an empty list.
#[test]
fn rd2_t1_a_line_that_names_no_device_is_left_out_and_counted_and_takes_no_other_with_it() {
    let bound = format!("{SERIAL_A}\tdevice\n").into_bytes();
    let handset = DeviceSerial::handset(SERIAL_A, "rd2-decoder-a");
    let framed = |payload: &[u8]| {
        let mut bytes = format!("{:04x}", payload.len()).into_bytes();
        bytes.extend_from_slice(payload);
        bytes
    };
    let lines: [(&str, &[u8]); 7] = [
        ("no tab", b"TESTSERIAL0026 device\n"),
        ("no serial", b"\tdevice\n"),
        ("no state", b"TESTSERIAL0026\t\n"),
        ("a tab in the serial", b"TESTSERIAL\t0026\tdevice\n"),
        (
            "a control character in the state",
            b"TESTSERIAL0026\tdev\x07ice\n",
        ),
        ("not text", b"TESTSERIAL\xff26\tdevice\n"),
        ("nothing", b"\n"),
    ];
    for (case, line) in lines {
        for payload in [
            [line, bound.as_slice()].concat(),
            [bound.as_slice(), line].concat(),
        ] {
            let bytes = framed(&payload);
            let lists = lists_of([bytes.as_slice()]);
            let [list] = lists.as_slice() else {
                panic!("one list for {case}: {lists:?}");
            };
            assert_eq!(list.states(), [DeviceLinkState::Device], "{case}");
            assert_eq!(list.state_of(&handset), DeviceLinkState::Device, "{case}");
            assert_eq!(list.skipped_lines(), 1, "{case}");
        }
        assert_eq!(
            TrackDevicesDecoder::new().push(&framed(line)),
            Err(TrackDevicesProtocolInvalid),
            "{case}, alone"
        );
    }
}

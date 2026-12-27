// SPDX-License-Identifier: AGPL-3.0-only

// The console's live view: the first frame of a device no session took a frame of yet (since
// 0.12.190; contracts/live-view.md, "Where the frames come from"), on a tap point and a mailbox
// alone: no device, no thread and no clock. The host's side is runtime-host's gate of this name.
// - lff_k1: the first frame goes into the memory made before it: nothing left out, and the frame
//   the view takes is in the very memory the writer made, so the worker allocated none.
// - lff_k2: once the size is known the first spare is let go for two of that size; the next frame
//   and one of the turned display go into those, nothing left out and no memory made for them.
// - lff_k3: a frame larger than the first spare is left out as before, the worker making no memory
//   for it, and the next one is not.

use super::*;

/// The configured edge the first spare is made for.
const EDGE: u32 = 32;

/// An RGB8 frame of `size`, every byte `value`.
fn frame(size: (u32, u32), value: u8) -> Frame {
    let bytes = size.0 as usize * size.1 as usize * 3;
    Frame::from_pixels(
        size.0,
        size.1,
        vec![value; bytes],
        PixelFormat::Rgb8,
        CaptureBackendName::AdbScreencap,
    )
    .expect("a frame's layout")
}

/// The tap point of an application no session took a frame of, and a mailbox on it as a view's
/// open leaves it: the first spare made, the gate open.
fn opened() -> (Arc<FrameTapPoint>, Arc<FrameMailbox>) {
    let point = FrameTaps::default().point("node.a");
    assert_eq!(point.latest(), None);
    let mailbox = Arc::new(FrameMailbox::new());
    assert!(mailbox.keep_first_ready(EDGE));
    point.subscribe(&mailbox);
    mailbox.open_gate();
    (point, mailbox)
}

/// The memory of each spare of `mailbox`: where its pixels are and the bytes they hold.
fn memory_of_spares(mailbox: &FrameMailbox) -> Vec<(*const u8, usize)> {
    mailbox
        .spares
        .lock()
        .expect("the spares")
        .iter()
        .map(|spare| (spare.pixels.as_ptr(), spare.pixels.capacity()))
        .collect()
}

/// The view's writer's turn, as the hub's: the frame taken and given back, the spares made ready
/// for the latest frame's size, the gate opened. Answers the frame's size and the frames left out.
fn writers_turn(point: &FrameTapPoint, mailbox: &Arc<FrameMailbox>) -> (Option<(u32, u32)>, u64) {
    let taken = mailbox.take();
    assert!(!taken.failed);
    let size = taken.frame.map(|frame| {
        let size = (frame.width, frame.height);
        TappedFrame::give_back(frame);
        size
    });
    let bytes = point
        .latest()
        .and_then(|latest| latest.spare_bytes())
        .expect("a frame's size was noted");
    assert!(mailbox.keep_ready(bytes));
    mailbox.open_gate();
    (size, taken.left_out)
}

#[test]
fn lff_k1_the_first_frame_goes_into_the_memory_made_before_it() {
    let (point, mailbox) = opened();
    let made = memory_of_spares(&mailbox);
    assert_eq!(made.len(), 1);
    assert!(mailbox.keep_first_ready(EDGE));
    assert_eq!(memory_of_spares(&mailbox), made, "one is enough");

    let first = frame((16, 9), 7);
    point.offer(&first, CaptureLinks::default());
    let taken = mailbox.take();
    assert_eq!((taken.left_out, taken.failed), (0, false));
    let tapped = taken.frame.expect("the device's first frame");
    assert_eq!((tapped.width, tapped.height), (16, 9));
    assert_eq!(tapped.pixels, first.pixels);
    assert_eq!(
        made,
        [(tapped.pixels.as_ptr(), tapped.pixels.capacity())],
        "the worker copied into the memory made before the frame"
    );
}

#[test]
fn lff_k2_the_next_frame_and_a_turned_one_go_into_spares_of_the_devices_size() {
    let (point, mailbox) = opened();
    let first_spare = memory_of_spares(&mailbox);
    point.offer(&frame((16, 9), 1), CaptureLinks::default());
    assert_eq!(writers_turn(&point, &mailbox), (Some((16, 9)), 0));

    let ready = memory_of_spares(&mailbox);
    assert_eq!(ready.len(), SPARE_FRAMES_READY);
    assert!(
        ready.iter().all(|(_, bytes)| *bytes < first_spare[0].1),
        "the larger first spare is let go: {ready:?}"
    );
    for size in [(16, 9), (9, 16)] {
        point.offer(&frame(size, 2), CaptureLinks::default());
        assert_eq!(writers_turn(&point, &mailbox), (Some(size), 0));
    }
    let after = memory_of_spares(&mailbox);
    assert_eq!(after.len(), SPARE_FRAMES_READY);
    assert!(
        after.iter().all(|spare| ready.contains(spare)),
        "no memory was made for them"
    );
}

#[test]
fn lff_k3_a_frame_larger_than_the_first_spare_is_left_out_and_the_next_one_is_not() {
    let (point, mailbox) = opened();
    let made = memory_of_spares(&mailbox);
    let larger = (EDGE * 2, EDGE);
    point.offer(&frame(larger, 1), CaptureLinks::default());
    assert_eq!(
        memory_of_spares(&mailbox),
        made,
        "the worker made no memory for it"
    );
    assert_eq!(writers_turn(&point, &mailbox), (None, 1));
    point.offer(&frame(larger, 2), CaptureLinks::default());
    assert_eq!(writers_turn(&point, &mailbox), (Some(larger), 0));
}

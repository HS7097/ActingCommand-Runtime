// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, the run a frame is of (since 0.12.198; `contracts/live-view-surface.md`,
//! "Layout v1"): the slot's members `run_id` and `frame_id`, in one process as slice S1's gate. Every
//! identifier is a text the test gives; nothing reads a clock.

use crate::frame::SlotWire;
use crate::{
    FpsCapReason, FrameMeta, FrameRead, FrameSource, ImageBound, ImageScale, Inconsistency,
    ReadError, SurfaceReader, SurfaceSize, SurfaceSpec, SurfaceWriter, ViewState, ViewStatus,
};
use actingcommand_contract::{CaptureExtent, FrameId, PerformanceControlLevel, RunId};

const RUN: &str = "run_0000000000000001000000000000002a";
const FRAME: &str = "frame_0000000000000001000000000000002b";

/// A frame a run's session took, of a 4 × 4 picture, that names `run_id` and `frame_id`.
fn meta(run_id: Option<RunId>, frame_id: Option<FrameId>) -> FrameMeta {
    let extent = CaptureExtent::new(4, 4).expect("an extent");
    FrameMeta {
        source: FrameSource::Work,
        source_seq: None,
        captured_at_unix_ms: 10_000,
        written_at_unix_ms: 10_100,
        device: extent,
        image: extent,
        scale: ImageScale { num: 1, den: 1 },
        geometry: None,
        session_alias: Some("inst-a".to_owned()),
        run_id,
        frame_id,
    }
}

/// The run and the frame a run's frame names.
fn of_the_run() -> FrameMeta {
    let run_id = RunId::from_text(RUN).expect("a run's identifier");
    let frame_id = FrameId::from_text(FRAME).expect("a frame's identifier");
    meta(Some(run_id), Some(frame_id))
}

/// A frame of a run comes back with the run and the frame it names, each the text the ledger's
/// records spell. Three frames on, the writer is back in the same slot with a frame that names
/// neither: nothing of the earlier one is left.
#[test]
fn live_run_s1_a_slot_names_its_frames_run_and_frame_and_none_of_the_frame_before() {
    let size = SurfaceSize::for_image(
        ImageBound::Extent {
            width: 4,
            height: 4,
        },
        1024 * 1024,
    )
    .expect("the test surface's size");
    let mut writer = SurfaceWriter::create(SurfaceSpec {
        view_id: 7,
        size,
        status: ViewStatus {
            state: ViewState::Live,
            fps_cap: 60,
            fps_cap_reason: FpsCapReason::Requested,
            level: PerformanceControlLevel::Normal,
        },
        heartbeat_unix_ms: 1_000,
    })
    .expect("make the test surface");
    let reader = SurfaceReader::open(writer.name()).expect("open the surface by its name");
    let latest = || match reader.read_latest().expect("read the latest frame") {
        FrameRead::Frame(frame) => *frame,
        other => panic!("a frame was expected, the read was {other:?}"),
    };
    let pixels = [9_u8; 64];

    let written = of_the_run();
    assert_eq!(writer.write_frame(&written, &pixels), Ok(1));
    let read = latest();
    assert_eq!((read.slot, &read.meta), (0, &written));
    assert_eq!(
        (
            read.meta.run_id.map(|run_id| run_id.text()).as_deref(),
            read.meta
                .frame_id
                .map(|frame_id| frame_id.text())
                .as_deref()
        ),
        (Some(RUN), Some(FRAME))
    );

    for number in 2..=4 {
        assert_eq!(writer.write_frame(&meta(None, None), &pixels), Ok(number));
    }
    let read = latest();
    assert_eq!((read.frame_seq, read.slot), (4, 0), "the same slot again");
    assert_eq!((read.meta.run_id, read.meta.frame_id), (None, None));
}

/// The bytes a Runtime before 0.12.198 leaves zero read as no run and no frame, and bytes that are
/// no identifier's text are reported, never read as one.
#[test]
fn live_run_s2_zero_bytes_name_nothing_and_bytes_of_no_identifier_are_reported() {
    let wire = SlotWire::encode(&of_the_run()).expect("the slot's members");
    assert_eq!(wire.run_id.as_slice(), RUN.as_bytes());
    assert_eq!(wire.frame_id.as_slice(), FRAME.as_bytes());

    let before = SlotWire {
        run_id: [0; crate::layout::RUN_ID_BYTES],
        frame_id: [0; crate::layout::FRAME_ID_BYTES],
        ..wire.clone()
    };
    let (read, _) = before.decode().expect("a surface of before");
    assert_eq!(read, meta(None, None));

    let mut torn = wire.clone();
    torn.run_id[35] = 0;
    let mut foreign = wire;
    foreign.frame_id[..6].copy_from_slice(b"event_");
    for (case, broken) in [("a text cut short", torn), ("another kind", foreign)] {
        assert_eq!(
            broken.decode().map(|_| ()),
            Err(ReadError::Inconsistent(Inconsistency::Identity)),
            "{case}"
        );
    }
}

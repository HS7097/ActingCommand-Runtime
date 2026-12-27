// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, the Lab's probe (since 0.12.183; the coordinator's rulings of 12-20 on
//! the probe, items 10 to 12; `contracts/live-view-surface.md`, "Synchronisation"): the reader's
//! read of the latest frame's members without its picture, under the slot's seqlock as the whole
//! read is. A surface of layout v1 in one process, its writer and a reader of the same named
//! section; every time is a number the test gives, and nothing reads a clock.

use crate::surface::ReadStep;
use crate::{
    FpsCapReason, FrameMeta, FrameRead, FrameSource, ImageBound, ImageScale, LatestMeta, MetaRead,
    NotRead, PixelFormat, SurfaceReader, SurfaceSize, SurfaceSpec, SurfaceWriter, ViewState,
    ViewStatus,
};
use actingcommand_contract::{CaptureExtent, PerformanceControlLevel};

/// The caller's limit of the surfaces these tests make.
const LIMIT_BYTES: u64 = 64 * 1024 * 1024;
/// The application whose session took every frame.
const ALIAS: &str = "inst-a";

fn extent(width: u32, height: u32) -> CaptureExtent {
    CaptureExtent::new(width, height).expect("a test extent is not empty")
}

/// A live surface for 4 × 4 pictures.
fn writer() -> SurfaceWriter {
    let size = SurfaceSize::for_image(
        ImageBound::Extent {
            width: 4,
            height: 4,
        },
        LIMIT_BYTES,
    )
    .expect("the test surface's size");
    SurfaceWriter::create(SurfaceSpec {
        view_id: 9,
        size,
        status: ViewStatus {
            state: ViewState::Live,
            fps_cap: 30,
            fps_cap_reason: FpsCapReason::Requested,
            level: PerformanceControlLevel::Normal,
        },
        heartbeat_unix_ms: 1_000,
    })
    .expect("make the test surface")
}

/// A work frame of a 4 × 4 picture of a device twice its size, taken by [`ALIAS`]'s session at
/// times that follow `frame`.
fn meta(frame: u64) -> FrameMeta {
    FrameMeta {
        source: FrameSource::Work,
        source_seq: None,
        captured_at_unix_ms: 10_000 + frame,
        written_at_unix_ms: 10_100 + frame,
        device: extent(8, 8),
        image: extent(4, 4),
        scale: ImageScale { num: 2, den: 1 },
        geometry: None,
        session_alias: Some(ALIAS.to_owned()),
        run_id: None,
        frame_id: None,
    }
}

/// RGBA8 pixels of a 4 × 4 picture that differ from byte to byte and from frame to frame.
fn pixels(frame: u64) -> Vec<u8> {
    (0..64_u64)
        .map(|index| (index * 7 + frame * 31) as u8)
        .collect()
}

fn write(writer: &mut SurfaceWriter, frame: u64) {
    assert_eq!(writer.write_frame(&meta(frame), &pixels(frame)), Ok(frame));
}

/// The members the next read finds: a frame's, or a failure.
fn latest_meta(reader: &SurfaceReader) -> LatestMeta {
    match reader.read_latest_meta() {
        Ok(MetaRead::Frame(read)) => *read,
        other => panic!("a frame's members were expected, the read was {other:?}"),
    }
}

#[test]
fn probe_m1_the_latest_frames_members_come_back_without_its_picture() {
    let mut writer = writer();
    let reader = SurfaceReader::open(writer.name()).expect("open the surface by its name");
    assert_eq!(reader.read_latest_meta(), Ok(MetaRead::NoFrameYet));
    for frame in 1..=4 {
        write(&mut writer, frame);
    }
    // Frame 4 is in slot 0; the geometry never changed.
    let read = latest_meta(&reader);
    assert_eq!(
        read,
        LatestMeta {
            frame_seq: 4,
            geometry_seq: 1,
            slot: 0,
            stride: 16,
            pixel_format: PixelFormat::Rgba8,
            meta: meta(4),
        }
    );
    // The whole read of the same frame holds the same members.
    let whole = match reader.read_latest() {
        Ok(FrameRead::Frame(whole)) => *whole,
        other => panic!("a frame was expected, the read was {other:?}"),
    };
    assert_eq!(
        (
            whole.frame_seq,
            whole.geometry_seq,
            whole.slot,
            whole.stride,
            whole.pixel_format,
        ),
        (
            read.frame_seq,
            read.geometry_seq,
            read.slot,
            read.stride,
            read.pixel_format,
        )
    );
    assert_eq!(whole.meta, read.meta);
}

#[test]
fn probe_m2_a_write_begun_before_or_during_the_read_is_not_read() {
    let mut writer = writer();
    let reader = SurfaceReader::open(writer.name()).expect("open the surface by its name");
    for frame in 1..=3 {
        write(&mut writer, frame);
    }
    // The read chooses slot 2 (frame 3). Before it reads the slot's number the writer writes
    // frames 4 and 5 into slots 0 and 1 and begins frame 6 in slot 2.
    let read = reader.read_latest_meta_observed(&mut |step| {
        if step == ReadStep::SlotChosen {
            write(&mut writer, 4);
            write(&mut writer, 5);
            assert_eq!(writer.begin_frame_and_stop(&meta(6), &pixels(6), 20), Ok(6));
        }
    });
    assert_eq!(read, Ok(MetaRead::NotRead(NotRead::WriteInProgress)));
    // The next read gets the latest whole frame, 5, from slot 1.
    let next = latest_meta(&reader);
    assert_eq!((next.frame_seq, next.slot), (5, 1));

    // A whole frame written over the one being read is not read either: frame 7 goes into slot
    // 0; while its members are copied, frames 8, 9 (into the slot frame 6 left odd) and 10 (slot
    // 0 again) are written.
    write(&mut writer, 7);
    let read = reader.read_latest_meta_observed(&mut |step| {
        if step == ReadStep::Copied {
            for frame in 8..=10 {
                write(&mut writer, frame);
            }
        }
    });
    assert_eq!(read, Ok(MetaRead::NotRead(NotRead::Changed)));
    let next = latest_meta(&reader);
    assert_eq!((next.frame_seq, next.slot), (10, 0));
}

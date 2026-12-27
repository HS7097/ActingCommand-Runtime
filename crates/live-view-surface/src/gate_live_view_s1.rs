// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S1 (since 0.12.181; the coordinator's rulings of 12-20;
//! `contracts/live-view-surface.md`): a surface of layout v1 in one process, its writer and a
//! reader of the same named section. Every time is a number the test gives; nothing reads a clock.

use crate::surface::{ReadStep, open_with_access};
use crate::words::{
    StatusWire, level_from_wire, level_to_wire, presence_from_wire, presence_to_wire,
    rotation_from_wire, rotation_to_wire, transform_from_wire, transform_to_wire,
};
use crate::{
    EndWord, FpsCapReason, FrameGeometry, FrameMeta, FrameRead, FrameSource, HeaderRead,
    HeaderSnapshot, ImageBound, ImageScale, Inconsistency, LiveFrame, NotRead, PauseWord,
    PixelFormat, ReadError, SizeError, StateWord, SurfaceName, SurfaceReader, SurfaceSize,
    SurfaceSpec, SurfaceWriter, UnknownWord, ViewState, ViewStatus, Vocabulary, WriteError,
};
use actingcommand_contract::{
    CaptureExtent, CaptureFrameCrop, CaptureFrameTransform, CaptureInsets, CaptureRotation,
    PerformanceControlLevel,
};
use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows_sys::Win32::System::Memory::{FILE_MAP_ALL_ACCESS, FILE_MAP_READ, FILE_MAP_WRITE};

/// The caller's limit of the surfaces these tests make.
const LIMIT_BYTES: u64 = 64 * 1024 * 1024;

type ToWire<W> = fn(W) -> u32;
type FromWire<W> = fn(u32) -> Result<W, UnknownWord>;

fn extent(width: u32, height: u32) -> CaptureExtent {
    CaptureExtent::new(width, height).expect("a test extent is not empty")
}

fn live() -> ViewStatus {
    ViewStatus {
        state: ViewState::Live,
        fps_cap: 60,
        fps_cap_reason: FpsCapReason::Requested,
        level: PerformanceControlLevel::Normal,
    }
}

fn writer_for(bound: ImageBound) -> SurfaceWriter {
    let size = SurfaceSize::for_image(bound, LIMIT_BYTES).expect("the test surface's size");
    SurfaceWriter::create(SurfaceSpec {
        view_id: 7,
        size,
        status: live(),
        heartbeat_unix_ms: 1_000,
    })
    .expect("make the test surface")
}

fn reader_of(writer: &SurfaceWriter) -> SurfaceReader {
    SurfaceReader::open(writer.name()).expect("open the surface by its name")
}

/// A work frame of a `width` × `height` picture of a device twice its size, taken and written at
/// times that follow `frame`.
fn meta(width: u32, height: u32, frame: u64) -> FrameMeta {
    FrameMeta {
        source: FrameSource::Work,
        source_seq: None,
        captured_at_unix_ms: 10_000 + frame,
        written_at_unix_ms: 10_100 + frame,
        device: extent(width * 2, height * 2),
        image: extent(width, height),
        scale: ImageScale { num: 2, den: 1 },
        geometry: None,
        session_alias: None,
        run_id: None,
        frame_id: None,
    }
}

/// RGBA8 pixels of a `width` × `height` picture that differ from byte to byte and from frame to
/// frame.
fn pixels(width: u32, height: u32, frame: u64) -> Vec<u8> {
    let bytes = width as usize * height as usize * 4;
    (0..bytes)
        .map(|index| (index as u64 * 7 + frame * 31) as u8)
        .collect()
}

fn write(writer: &mut SurfaceWriter, width: u32, height: u32, frame: u64) {
    assert_eq!(
        writer.write_frame(&meta(width, height, frame), &pixels(width, height, frame)),
        Ok(frame)
    );
}

fn latest(reader: &SurfaceReader) -> LiveFrame {
    match reader.read_latest().expect("read the latest frame") {
        FrameRead::Frame(frame) => *frame,
        other => panic!("a frame was expected, the read was {other:?}"),
    }
}

fn header(reader: &SurfaceReader) -> HeaderSnapshot {
    match reader.read_header().expect("read the header") {
        HeaderRead::Read(snapshot) => snapshot,
        HeaderRead::NotRead => panic!("no writer changes the status during this read"),
    }
}

#[test]
fn s1_g1_a_frame_and_the_status_come_back_as_written() {
    let mut writer = writer_for(ImageBound::Extent {
        width: 6,
        height: 4,
    });
    let name = writer.name().clone();
    let digits = name
        .as_str()
        .strip_prefix("Local\\ActingCommand.LiveView.")
        .expect("the name's prefix");
    assert_eq!(digits.len(), 32);
    assert!(
        digits
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "{digits}"
    );
    assert_eq!(SurfaceName::parse(name.as_str()), Ok(name.clone()));

    let reader = reader_of(&writer);
    assert_eq!(reader.size(), writer.size());
    assert_eq!(reader.read_latest(), Ok(FrameRead::NoFrameYet));
    assert_eq!(
        header(&reader),
        HeaderSnapshot {
            view_id: 7,
            status: live(),
            heartbeat_unix_ms: 1_000,
            frames_delivered: 0,
            frames_dropped: 0,
            latest_frame_seq: None,
        }
    );

    let written_meta = FrameMeta {
        source: FrameSource::Stream,
        source_seq: Some(41),
        geometry: Some(FrameGeometry {
            logical_display: extent(12, 8),
            rotation: Some(CaptureRotation::R90),
            transform: Some(CaptureFrameTransform::Crop(CaptureFrameCrop {
                x: 1,
                y: 2,
                width: 10,
                height: 6,
            })),
            safe_insets: Some(CaptureInsets {
                left: 1,
                top: 0,
                right: 2,
                bottom: 0,
            }),
        }),
        session_alias: Some("inst-a".to_owned()),
        ..meta(6, 4, 1)
    };
    let written_pixels = pixels(6, 4, 1);
    assert_eq!(writer.write_frame(&written_meta, &written_pixels), Ok(1));
    let paused = ViewStatus {
        state: ViewState::Paused {
            pause: PauseWord::CaptureFailed,
            until_unix_ms: Some(12_500),
        },
        fps_cap: 30,
        fps_cap_reason: FpsCapReason::PerformanceLevel,
        level: PerformanceControlLevel::Throttled,
    };
    assert_eq!(writer.set_status(paused), Ok(()));
    writer.heartbeat(12_250);
    writer.add_dropped(3);

    let frame = latest(&reader);
    assert_eq!(
        (
            frame.frame_seq,
            frame.geometry_seq,
            frame.slot,
            frame.stride
        ),
        (1, 1, 0, 24)
    );
    assert_eq!(frame.pixel_format, PixelFormat::Rgba8);
    assert_eq!(frame.meta, written_meta);
    assert_eq!(frame.pixels, written_pixels);
    assert_eq!(
        header(&reader),
        HeaderSnapshot {
            view_id: 7,
            status: paused,
            heartbeat_unix_ms: 12_250,
            frames_delivered: 1,
            frames_dropped: 3,
            latest_frame_seq: Some(1),
        }
    );

    // Following work, the time is the work's host deadline, an upper bound.
    let following = ViewStatus {
        state: ViewState::FollowingWork {
            until_unix_ms: Some(20_000),
        },
        fps_cap: 10,
        fps_cap_reason: FpsCapReason::WorkCadence,
        level: PerformanceControlLevel::Normal,
    };
    assert_eq!(writer.set_status(following), Ok(()));
    assert_eq!(header(&reader).status, following);
    // Only `end` writes `ended`.
    let ended = ViewStatus {
        state: ViewState::Ended {
            end: EndWord::Closed,
        },
        ..following
    };
    assert_eq!(writer.set_status(ended), Err(WriteError::StatusEnds));
    assert_eq!(header(&reader).status, following);
}

#[test]
fn s1_g2_after_many_frames_the_latest_is_read_and_its_number_only_grows() {
    let mut writer = writer_for(ImageBound::LongestEdge(8));
    let reader = reader_of(&writer);
    let mut last_frame_seq = 0;
    for frame in 1..=7_u64 {
        // Frame 5 turns the picture: a new geometry.
        let (width, height) = if frame < 5 { (8, 4) } else { (4, 8) };
        write(&mut writer, width, height, frame);
        let read = latest(&reader);
        assert!(read.frame_seq > last_frame_seq, "{read:?}");
        last_frame_seq = read.frame_seq;
        assert_eq!(read.frame_seq, frame);
        assert_eq!(u64::from(read.slot), (frame - 1) % 3);
        assert_eq!(read.geometry_seq, if frame < 5 { 1 } else { 2 });
        assert_eq!(read.meta, meta(width, height, frame));
        assert_eq!(read.pixels, pixels(width, height, frame));
    }
    let read = header(&reader);
    assert_eq!((read.frames_delivered, read.latest_frame_seq), (7, Some(7)));
}

#[test]
fn s1_g3_a_write_begun_before_the_copy_is_not_read() {
    let mut writer = writer_for(ImageBound::Extent {
        width: 4,
        height: 4,
    });
    let reader = reader_of(&writer);
    for frame in 1..=3 {
        write(&mut writer, 4, 4, frame);
    }
    // The read chooses slot 2 (frame 3). Before it reads the slot's number the writer writes
    // frames 4 and 5 into slots 0 and 1 and begins frame 6 in slot 2.
    let read = reader.read_latest_observed(&mut |step| {
        if step == ReadStep::SlotChosen {
            write(&mut writer, 4, 4, 4);
            write(&mut writer, 4, 4, 5);
            assert_eq!(
                writer.begin_frame_and_stop(&meta(4, 4, 6), &pixels(4, 4, 6), 20),
                Ok(6)
            );
        }
    });
    assert_eq!(read, Ok(FrameRead::NotRead(NotRead::WriteInProgress)));
    // The next read gets the latest whole frame, 5, from slot 1.
    let next = latest(&reader);
    assert_eq!((next.frame_seq, next.slot), (5, 1));
    assert_eq!(next.pixels, pixels(4, 4, 5));
}

#[test]
fn s1_g4_a_write_during_the_copy_is_not_read() {
    let mut writer = writer_for(ImageBound::Extent {
        width: 4,
        height: 4,
    });
    let reader = reader_of(&writer);
    for frame in 1..=3 {
        write(&mut writer, 4, 4, frame);
    }
    // The read copies frame 3 out of slot 2; before it reads the slot's number again the writer
    // writes frames 4 and 5 and begins frame 6 in slot 2.
    let read = reader.read_latest_observed(&mut |step| {
        if step == ReadStep::Copied {
            write(&mut writer, 4, 4, 4);
            write(&mut writer, 4, 4, 5);
            assert_eq!(
                writer.begin_frame_and_stop(&meta(4, 4, 6), &pixels(4, 4, 6), 20),
                Ok(6)
            );
        }
    });
    assert_eq!(read, Ok(FrameRead::NotRead(NotRead::Changed)));
    assert_eq!(latest(&reader).frame_seq, 5);

    // A whole frame written over the one being copied is not read either: frame 7 goes into
    // slot 0; while it is copied, frames 8, 9 (into the slot frame 6 left odd) and 10 (slot 0
    // again) are written.
    write(&mut writer, 4, 4, 7);
    let read = reader.read_latest_observed(&mut |step| {
        if step == ReadStep::Copied {
            for frame in 8..=10 {
                write(&mut writer, 4, 4, frame);
            }
        }
    });
    assert_eq!(read, Ok(FrameRead::NotRead(NotRead::Changed)));
    let next = latest(&reader);
    assert_eq!((next.frame_seq, next.slot), (10, 0));
    assert_eq!(next.pixels, pixels(4, 4, 10));
}

#[test]
fn s1_g5_opened_by_name_the_surface_gives_no_write_access() {
    let writer = writer_for(ImageBound::Extent {
        width: 4,
        height: 4,
    });
    assert_eq!(
        open_with_access(writer.name(), FILE_MAP_WRITE),
        Err(ERROR_ACCESS_DENIED)
    );
    assert_eq!(
        open_with_access(writer.name(), FILE_MAP_ALL_ACCESS),
        Err(ERROR_ACCESS_DENIED)
    );
    assert_eq!(open_with_access(writer.name(), FILE_MAP_READ), Ok(()));
    assert_eq!(reader_of(&writer).view_id(), 7);
}

#[test]
fn s1_g6_size_arithmetic_checks_every_overflow_and_the_limit() {
    let extent_1280 = ImageBound::Extent {
        width: 1280,
        height: 720,
    };
    let size = SurfaceSize::for_image(extent_1280, LIMIT_BYTES).expect("1280 by 720");
    // 1280 × 720 × 4 = 3 686 400; with the slot's 512-byte header, 901 pages.
    assert_eq!(
        (size.pixel_capacity(), size.slot_bytes(), size.total_bytes()),
        (3_689_984, 3_690_496, 11_075_584)
    );
    let edge = SurfaceSize::for_image(ImageBound::LongestEdge(1280), LIMIT_BYTES)
        .expect("a longest edge of 1280");
    // 1280 × 1280 × 4 = 6 553 600; 1601 pages a slot.
    assert_eq!(
        (edge.pixel_capacity(), edge.slot_bytes(), edge.total_bytes()),
        (6_557_184, 6_557_696, 19_677_184)
    );
    assert_eq!(SurfaceSize::for_image(extent_1280, 11_075_584), Ok(size));
    assert_eq!(
        SurfaceSize::for_image(extent_1280, 11_075_583),
        Err(SizeError::OverLimit {
            total_bytes: 11_075_584,
            limit_bytes: 11_075_583,
        })
    );
    for empty in [
        ImageBound::Extent {
            width: 0,
            height: 720,
        },
        ImageBound::Extent {
            width: 1280,
            height: 0,
        },
        ImageBound::LongestEdge(0),
    ] {
        assert_eq!(
            SurfaceSize::for_image(empty, u64::MAX),
            Err(SizeError::EmptyImage)
        );
    }
    for overflowing in [
        // width × height × 4
        ImageBound::Extent {
            width: u32::MAX,
            height: u32::MAX,
        },
        ImageBound::LongestEdge(u32::MAX),
        // 2^63 bytes a picture fit, three slots do not
        ImageBound::Extent {
            width: 1 << 31,
            height: 1 << 30,
        },
    ] {
        assert_eq!(
            SurfaceSize::for_image(overflowing, u64::MAX),
            Err(SizeError::Overflow)
        );
    }

    // A frame larger than a slot holds, or pixels that are not width × height × 4 bytes, are
    // refused and nothing is written.
    let mut writer = writer_for(ImageBound::Extent {
        width: 6,
        height: 4,
    });
    let reader = reader_of(&writer);
    assert_eq!(writer.size().pixel_capacity(), 3_584);
    assert_eq!(
        writer.write_frame(&meta(40, 30, 1), &pixels(40, 30, 1)),
        Err(WriteError::OverCapacity {
            frame_bytes: 4_800,
            capacity_bytes: 3_584,
        })
    );
    assert_eq!(
        writer.write_frame(&meta(6, 4, 1), &pixels(6, 3, 1)),
        Err(WriteError::PixelCount {
            expected_bytes: 96,
            given_bytes: 72,
        })
    );
    assert_eq!(reader.read_latest(), Ok(FrameRead::NoFrameYet));
}

fn check_words<W: Copy + PartialEq + std::fmt::Debug>(
    all: &[W],
    to_wire: ToWire<W>,
    from_wire: FromWire<W>,
    vocabulary: Vocabulary,
) {
    let numbers = all.iter().map(|word| to_wire(*word)).collect::<Vec<_>>();
    let count = u32::try_from(all.len()).expect("a small vocabulary");
    assert_eq!(numbers, (1..=count).collect::<Vec<_>>(), "{vocabulary:?}");
    for word in all {
        assert_eq!(from_wire(to_wire(*word)), Ok(*word));
    }
    for value in [0, count + 1, u32::MAX] {
        assert_eq!(
            from_wire(value),
            Err(UnknownWord { vocabulary, value }),
            "{vocabulary:?}"
        );
    }
}

#[test]
fn s1_g7_every_word_round_trips_and_an_unknown_number_is_reported() {
    check_words(
        StateWord::ALL,
        StateWord::to_wire,
        StateWord::from_wire,
        Vocabulary::State,
    );
    check_words(
        PauseWord::ALL,
        PauseWord::to_wire,
        PauseWord::from_wire,
        Vocabulary::Pause,
    );
    check_words(
        EndWord::ALL,
        EndWord::to_wire,
        EndWord::from_wire,
        Vocabulary::End,
    );
    check_words(
        FpsCapReason::ALL,
        FpsCapReason::to_wire,
        FpsCapReason::from_wire,
        Vocabulary::FpsCapReason,
    );
    check_words(
        FrameSource::ALL,
        FrameSource::to_wire,
        FrameSource::from_wire,
        Vocabulary::FrameSource,
    );
    check_words(
        PixelFormat::ALL,
        PixelFormat::to_wire,
        PixelFormat::from_wire,
        Vocabulary::PixelFormat,
    );
    assert_eq!(
        (
            StateWord::ALL.len(),
            PauseWord::ALL.len(),
            EndWord::ALL.len()
        ),
        (4, 6, 8)
    );

    let levels = [
        PerformanceControlLevel::Normal,
        PerformanceControlLevel::DispatchPaused,
        PerformanceControlLevel::Throttled,
        PerformanceControlLevel::YieldRequested,
        PerformanceControlLevel::QosReduced,
        PerformanceControlLevel::Suspended,
        PerformanceControlLevel::ShutdownRequested,
    ];
    for (number, level) in (0..).zip(levels) {
        assert_eq!(level_to_wire(level), number);
        assert_eq!(level_from_wire(number), Ok(level));
    }
    assert_eq!(
        level_from_wire(7),
        Err(UnknownWord {
            vocabulary: Vocabulary::Level,
            value: 7,
        })
    );

    let rotations = [
        None,
        Some(CaptureRotation::R0),
        Some(CaptureRotation::R90),
        Some(CaptureRotation::R180),
        Some(CaptureRotation::R270),
    ];
    for (number, rotation) in (0..).zip(rotations) {
        assert_eq!(rotation_to_wire(rotation), number);
        assert_eq!(rotation_from_wire(number), Ok(rotation));
    }
    assert_eq!(
        rotation_from_wire(5),
        Err(UnknownWord {
            vocabulary: Vocabulary::Rotation,
            value: 5,
        })
    );

    let crop = CaptureFrameCrop {
        x: 3,
        y: 4,
        width: 5,
        height: 6,
    };
    let transforms = [
        None,
        Some(CaptureFrameTransform::Identity),
        Some(CaptureFrameTransform::RotateClockwise90),
        Some(CaptureFrameTransform::RotateCounterclockwise90),
        Some(CaptureFrameTransform::FlipVertical),
        Some(CaptureFrameTransform::Crop(crop)),
    ];
    for (number, transform) in (0..).zip(transforms) {
        let (value, members) = transform_to_wire(transform);
        assert_eq!(value, number);
        assert_eq!(transform_from_wire(value, members), Ok(transform));
    }
    assert_eq!(transform_to_wire(transforms[5]).1, [3, 4, 5, 6]);
    assert_eq!(
        transform_from_wire(6, [0; 4]),
        Err(UnknownWord {
            vocabulary: Vocabulary::Transform,
            value: 6,
        })
    );

    for present in [false, true] {
        assert_eq!(presence_from_wire(presence_to_wire(present)), Ok(present));
    }
    assert_eq!(
        presence_from_wire(2),
        Err(UnknownWord {
            vocabulary: Vocabulary::Presence,
            value: 2,
        })
    );

    // A status is read whole or reported: an unknown state, a paused one without its word, or a
    // live one that carries a pause.
    let wire = live().to_wire();
    assert_eq!(ViewStatus::from_wire(wire), Ok(live()));
    assert_eq!(
        ViewStatus::from_wire(StatusWire { state: 9, ..wire }),
        Err(ReadError::UnknownWord(UnknownWord {
            vocabulary: Vocabulary::State,
            value: 9,
        }))
    );
    assert_eq!(
        ViewStatus::from_wire(StatusWire {
            state: StateWord::Paused.to_wire(),
            ..wire
        }),
        Err(ReadError::UnknownWord(UnknownWord {
            vocabulary: Vocabulary::Pause,
            value: 0,
        }))
    );
    assert_eq!(
        ViewStatus::from_wire(StatusWire {
            pause: PauseWord::HostBusy.to_wire(),
            ..wire
        }),
        Err(ReadError::Inconsistent(Inconsistency::Status))
    );
}

#[test]
fn s1_g8_after_the_writer_ends_a_reader_reads_ended() {
    let mut writer = writer_for(ImageBound::Extent {
        width: 4,
        height: 4,
    });
    let reader = reader_of(&writer);
    write(&mut writer, 4, 4, 1);
    writer.end(EndWord::Closed, 30_000);
    let read = header(&reader);
    assert_eq!(
        read.status.state,
        ViewState::Ended {
            end: EndWord::Closed,
        }
    );
    assert_eq!((read.heartbeat_unix_ms, read.frames_delivered), (30_000, 1));
    // The reader's view keeps the memory: the last frame is still there to read.
    assert_eq!(latest(&reader).frame_seq, 1);

    // A writer that goes away without `end` leaves `ended` with `internal_failure` behind.
    let forgotten = writer_for(ImageBound::Extent {
        width: 4,
        height: 4,
    });
    let watcher = reader_of(&forgotten);
    drop(forgotten);
    assert_eq!(
        header(&watcher).status.state,
        ViewState::Ended {
            end: EndWord::InternalFailure,
        }
    );
}

#[test]
fn s1_g9_debug_shows_sizes_and_numbers_and_no_pixel() {
    let mut writer = writer_for(ImageBound::Extent {
        width: 6,
        height: 4,
    });
    let reader = reader_of(&writer);
    let written = [0xA7_u8; 96];
    assert_eq!(writer.write_frame(&meta(6, 4, 1), &written), Ok(1));
    let frame = latest(&reader);
    assert_eq!(frame.pixels, written);
    let text = format!("{frame:?}");
    for shown in [
        "frame_seq: 1",
        "width: 6",
        "height: 4",
        "stride: 24",
        "pixel_bytes: 96",
    ] {
        assert!(text.contains(shown), "{text}");
    }
    // 0xA7 is 167: no pixel is printed, alone or as a list.
    assert!(!text.contains("167"), "{text}");
    for text in [format!("{writer:?}"), format!("{reader:?}")] {
        assert!(!text.contains("167, 167"), "{text}");
        assert!(text.contains("view_id: 7"), "{text}");
    }
}

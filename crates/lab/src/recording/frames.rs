// SPDX-License-Identifier: AGPL-3.0-only

//! Content-addressed frame and crop storage: `lab/frames/<sha256>.png` and
//! `lab/crops/<sha256>.png`, read back only after the sha256 check.

use super::boxes::RECORDING_FRAME_SOURCE;
use super::model::{LabRecording, RecordRect, RecordSize, RecordedFrame};
use super::store::{blocked, hex_sha256, invalid, read_verified, with_details};
use actingcommand_contract::{CaptureExtent, DisplayMapKind, LabResult};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_display_adapter::{DisplayMap, DisplayObservation};
use actingcommand_recognition::Scene;
use actingcommand_recognition::resample::resample_pixels;
use serde_json::json;
use std::path::{Path, PathBuf};

/// A decoded frame with its bytes; written to the store only when the command commits.
pub(crate) struct LoadedFrame {
    pub(crate) png: Vec<u8>,
    pub(crate) sha256: String,
    pub(crate) frame: Frame,
    pub(crate) scene: Scene,
}

impl LoadedFrame {
    pub(crate) fn size(&self) -> RecordSize {
        RecordSize {
            width: self.frame.width,
            height: self.frame.height,
        }
    }
}

pub(crate) fn frames_dir(lab_dir: &Path) -> PathBuf {
    lab_dir.join("frames")
}

pub(crate) fn crops_dir(lab_dir: &Path) -> PathBuf {
    lab_dir.join("crops")
}

pub(crate) fn frame_store_path(lab_dir: &Path, sha256: &str) -> PathBuf {
    frames_dir(lab_dir).join(format!("{sha256}.png"))
}

pub(crate) fn crop_store_path(lab_dir: &Path, sha256: &str) -> PathBuf {
    crops_dir(lab_dir).join(format!("{sha256}.png"))
}

/// Decodes PNG bytes as the `record` command does (`Frame::from_png`).
pub(crate) fn decode_frame(png: Vec<u8>, label: &str) -> LabResult<LoadedFrame> {
    let sha256 = hex_sha256(&png);
    let frame =
        Frame::from_png(png.clone(), CaptureBackendName::AdbScreencap).map_err(|error| {
            invalid(
                "record_frame_unreadable",
                format!("failed to decode {label} as PNG: {error}"),
            )
        })?;
    let scene = scene_of(&frame, label)?;
    Ok(LoadedFrame {
        png,
        sha256,
        frame,
        scene,
    })
}

fn scene_of(frame: &Frame, label: &str) -> LabResult<Scene> {
    let scene = match frame.pixel_format {
        PixelFormat::Rgba8 => Scene::from_rgba8(frame.width, frame.height, &frame.pixels),
        PixelFormat::Rgb8 => Scene::from_rgb8(frame.width, frame.height, &frame.pixels),
    };
    scene.map_err(|error| {
        invalid(
            "record_frame_unreadable",
            format!("failed to build a scene from {label}: {error}"),
        )
    })
}

/// Reads an offline frame file (`record mark --frame/--sample`).
pub(crate) fn read_frame_file(path: &str) -> LabResult<LoadedFrame> {
    let bytes = std::fs::read(path).map_err(|error| {
        with_details(
            invalid(
                "record_frame_unreadable",
                format!("failed to read frame {path}: {error}"),
            ),
            json!({"path": path}),
        )
    })?;
    decode_frame(bytes, path)
}

/// Reads a stored frame back after checking its sha256.
pub(crate) fn read_stored_frame(entry: &RecordedFrame) -> LabResult<LoadedFrame> {
    let bytes = read_verified(Path::new(&entry.path), &entry.sha256)?;
    decode_frame(bytes, &entry.path)
}

/// Every frame of a recording has one size: the package coordinate space and resolution.
pub(crate) fn check_frame_size(
    expected: Option<RecordSize>,
    frame: &LoadedFrame,
    label: &str,
) -> LabResult<()> {
    check_size(expected, frame.size(), label)
}

/// [`check_frame_size`] of a frame known by its size `actual` (Workflow #392 DA-5, the train: a
/// frame a recording path took and judges before it sends or writes anything).
pub(crate) fn check_size(
    expected: Option<RecordSize>,
    actual: RecordSize,
    label: &str,
) -> LabResult<()> {
    match expected {
        Some(expected) if expected != actual => Err(with_details(
            blocked(
                "record_frame_size_mismatch",
                format!(
                    "{label} is {}x{}, the recording is {}x{}",
                    actual.width, actual.height, expected.width, expected.height
                ),
            ),
            json!({"frame": label, "expected": expected, "actual": actual}),
        )),
        _ => Ok(()),
    }
}

/// The sources of the frames a recording stores that no device command and no Runtime observation
/// took: a frame file's (`FrameMeta::local`) and a stored frame's named again (#463 S2-7).
const OFFLINE_SOURCES: [&str; 2] = ["local_png", RECORDING_FRAME_SOURCE];

/// The owner's direction of 12-20 (the coordinator's rulings of 12-20 on recording on a scaled
/// display, item 7): the display the device frames of `recording` were taken on: the size its first
/// device frame (by frame id; every source but a frame file's and a stored frame's) was given at,
/// its `scaled_from` when the Lab reduced it to the recording's base, else its own size; `None`
/// while the recording holds no device frame. The recording's header names no such size.
pub(crate) fn recording_display(recording: &LabRecording) -> Option<RecordSize> {
    recording
        .steps
        .iter()
        .flat_map(|step| step.frames.iter())
        .filter(|frame| !OFFLINE_SOURCES.contains(&frame.source.as_str()))
        .filter_map(|frame| {
            frame
                .frame_id
                .strip_prefix('f')
                .and_then(|digits| digits.parse::<u32>().ok())
                .map(|number| (number, frame))
        })
        .min_by_key(|(number, _)| *number)
        .map(|(_, frame)| {
            frame.scaled_from.unwrap_or(RecordSize {
                width: frame.width,
                height: frame.height,
            })
        })
}

/// The owner's direction of 12-20 (the coordinator's rulings of 12-20, item 7): a device frame of
/// `device` size (`label` names it) taken for `recording`, judged against the display the
/// recording's device frames were taken on ([`recording_display`]): another size is
/// `record_frame_size_mismatch` (the display changed during the recording), compared by device
/// size, so a frame of 2560x1440 is refused in a recording taken on 1920x1080 though both reduce to
/// the base. A recording whose device frames were not reduced, or that holds none, is judged
/// against its own size as before ([`check_size`]), byte for byte.
pub(crate) fn check_display(
    recording: &LabRecording,
    device: RecordSize,
    label: &str,
) -> LabResult<()> {
    match recording_display(recording) {
        Some(display) if Some(display) != recording.coordinate_space => {
            if display == device {
                return Ok(());
            }
            Err(with_details(
                blocked(
                    "record_frame_size_mismatch",
                    format!(
                        "{label} is {}x{}, and the recording's frames were taken on a display of \
                         {}x{}, each reduced to the recording's base",
                        device.width, device.height, display.width, display.height
                    ),
                ),
                json!({
                    "frame": label,
                    "expected": display,
                    "actual": device,
                    "coordinate_space": recording.coordinate_space
                }),
            ))
        }
        _ => check_size(recording.coordinate_space, device, label),
    }
}

/// #463 R2 fix 1 (`contracts/lab-recording.md`, "Endings"; the coordinator's ruling: the Lab
/// scales an ending's frame itself, with the Runtime's own conversion): a frame of another size
/// than the recording (`expected`) that the display adapter maps onto the recording's size as a
/// pure scale, neither cropped nor turned, is converted as the Runtime converts every frame before
/// it recognises anything (`contracts/display-adapter.md` section 8): the adapter's map
/// (`DisplayMap::build`, with no display declaration, as the Lab's dry runs map) and one resample to
/// the map's scale frame with the REC-5 primitive (`resample_pixels`, area average), the two calls
/// the kernel's frame gate makes. Returns the frame to admit and, when it was converted, the size
/// it was given at. A frame of the recording's size, a recording without one and a frame of any
/// other map are returned as they are, so that [`check_frame_size`] refuses the last as before.
pub(crate) fn scaled_to_recording(
    expected: Option<RecordSize>,
    loaded: LoadedFrame,
    label: &str,
) -> LabResult<(LoadedFrame, Option<RecordSize>)> {
    let given = loaded.size();
    let Some(expected) = expected.filter(|size| *size != given) else {
        return Ok((loaded, None));
    };
    let (Some(base), Some(delivered)) = (
        CaptureExtent::new(expected.width, expected.height),
        CaptureExtent::new(given.width, given.height),
    ) else {
        return Ok((loaded, None));
    };
    let observation = DisplayObservation::of_frame(delivered, &loaded.frame.geometry);
    // A map the adapter refuses (another ratio, a frame smaller than the recording) is no pure
    // scale: the frame stays as given and its size is refused.
    let map = match DisplayMap::build(base, observation, None) {
        Ok(map)
            if map.kind() == DisplayMapKind::Scale
                && map.turn().is_none()
                && map.crop().is_none() =>
        {
            map
        }
        _ => return Ok((loaded, None)),
    };
    let target = map.scale_frame_extent();
    let channels = match loaded.frame.pixel_format {
        PixelFormat::Rgb8 => 3,
        PixelFormat::Rgba8 => 4,
    };
    let scaled = |error: String| {
        invalid(
            "record_frame_unreadable",
            format!(
                "failed to scale {label} from {}x{} to the recording's {}x{}: {error}",
                given.width, given.height, expected.width, expected.height
            ),
        )
    };
    let pixels = resample_pixels(
        &loaded.frame.pixels,
        (given.width, given.height),
        channels,
        (target.width(), target.height()),
    )
    .map_err(|error| scaled(error.to_string()))?;
    let png = Frame::from_pixels(
        target.width(),
        target.height(),
        pixels,
        loaded.frame.pixel_format,
        CaptureBackendName::AdbScreencap,
    )
    .and_then(|frame| frame.encode_png_fast())
    .map_err(|error| scaled(error.to_string()))?;
    Ok((decode_frame(png, label)?, Some(given)))
}

/// `region` lies inside the frame and has a positive size.
pub(crate) fn rect_inside(rect: RecordRect, size: RecordSize) -> bool {
    let (width, height) = (i64::from(size.width), i64::from(size.height));
    rect.x >= 0
        && rect.y >= 0
        && rect.width >= 1
        && rect.height >= 1
        && i64::from(rect.x) + i64::from(rect.width) <= width
        && i64::from(rect.y) + i64::from(rect.height) <= height
}

pub(crate) fn rect_contains(outer: RecordRect, inner: RecordRect) -> bool {
    i64::from(inner.x) >= i64::from(outer.x)
        && i64::from(inner.y) >= i64::from(outer.y)
        && i64::from(inner.x) + i64::from(inner.width)
            <= i64::from(outer.x) + i64::from(outer.width)
        && i64::from(inner.y) + i64::from(inner.height)
            <= i64::from(outer.y) + i64::from(outer.height)
}

/// Crops `rect` out of the frame and encodes it as a PNG template.
pub(crate) fn crop_png(frame: &LoadedFrame, rect: RecordRect) -> LabResult<Vec<u8>> {
    if !rect_inside(rect, frame.size()) {
        return Err(invalid(
            "validation_failed",
            format!(
                "crop {}x{} at {},{} is outside the frame",
                rect.width, rect.height, rect.x, rect.y
            ),
        ));
    }
    let source = &frame.frame;
    let stride = match source.pixel_format {
        PixelFormat::Rgb8 => 3usize,
        PixelFormat::Rgba8 => 4usize,
    };
    let frame_width = source.width as usize;
    let (x, y) = (rect.x as usize, rect.y as usize);
    let (width, height) = (rect.width as usize, rect.height as usize);
    let row_bytes = width * stride;
    let mut pixels = Vec::with_capacity(row_bytes * height);
    for row in 0..height {
        let offset = ((y + row) * frame_width + x) * stride;
        let end = offset + row_bytes;
        let slice = source.pixels.get(offset..end).ok_or_else(|| {
            invalid(
                "record_frame_unreadable",
                "frame pixel buffer is shorter than its size",
            )
        })?;
        pixels.extend_from_slice(slice);
    }
    let crop = Frame::from_pixels(
        rect.width as u32,
        rect.height as u32,
        pixels,
        source.pixel_format,
        CaptureBackendName::AdbScreencap,
    )
    .map_err(|error| {
        invalid(
            "record_frame_unreadable",
            format!("failed to crop: {error}"),
        )
    })?;
    crop.encode_png_fast().map_err(|error| {
        invalid(
            "record_frame_unreadable",
            format!("failed to encode crop: {error}"),
        )
    })
}

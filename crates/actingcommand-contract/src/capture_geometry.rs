// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;
use std::time::SystemTime;

/// Ordered dimensions in the source's coordinate space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureExtent {
    width: NonZeroU32,
    height: NonZeroU32,
}

impl CaptureExtent {
    pub fn new(width: u32, height: u32) -> Option<Self> {
        Some(Self {
            width: NonZeroU32::new(width)?,
            height: NonZeroU32::new(height)?,
        })
    }

    pub const fn width(self) -> u32 {
        self.width.get()
    }

    pub const fn height(self) -> u32 {
        self.height.get()
    }

    /// Workflow #479 F-3b (`contracts/display-adapter.md` section 13): whether a display of this
    /// size is `base`'s display scaled, with no declared rule: of exactly the base's shape (width ×
    /// base height = height × base width), or within a pixel of it: scaled to the base by its width
    /// it comes out at the base's height, or scaled by its height at the base's width, each rounded
    /// to whole pixels (halves up), while neither of its sides is the base's own length (that side
    /// would not be scaled at all). The display adapter's map without a rule and the client's check
    /// of a projection frame reduced to a base both ask this one function.
    pub fn has_shape_of(self, base: CaptureExtent) -> bool {
        let (width, height) = (u128::from(self.width()), u128::from(self.height()));
        let (base_width, base_height) = (u128::from(base.width()), u128::from(base.height()));
        if width * base_height == height * base_width {
            return true;
        }
        width != base_width
            && height != base_height
            && (rounds_half_up_to(height * base_width, width, base_height)
                || rounds_half_up_to(width * base_height, height, base_width))
    }
}

/// Whether `numerator / denominator` (a positive denominator) rounded to the nearest whole number,
/// halves up, is `target`.
fn rounds_half_up_to(numerator: u128, denominator: u128, target: u128) -> bool {
    (numerator * 2 + denominator) / (denominator * 2) == target
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureBackendName {
    FixtureSimulation,
    AdbScreencap,
    AdbScreencapEncode,
    AdbScreencapRawGzip,
    DroidcastRaw,
    NemuIpc,
    /// #402 RD-3: the scrcpy continuous stream, an explicit choice on a handset or (#402
    /// SCRCPY-EMU) an emulator.
    Scrcpy,
    /// Workflow #479 F-3a: one `acib screenshot` child per frame, an iOS handset's only capture
    /// (no configuration selects it). Workflow #479 IOS-RUN (`ledger` 12): a run captures through
    /// it too, so a run's geometry record names it, with the source `acib_screenshot`.
    AcibScreenCapture,
    /// Workflow #515 ACIPB-WIRE (`ledger` 16): an Android handset's frame through ACIPB, one of its
    /// stream of frames since 0.12.195, an explicit choice on a handset only. A run's geometry
    /// record names it, with the source `acipb_frame_header`.
    Acipb,
}

impl CaptureBackendName {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FixtureSimulation => "fixture_simulation",
            Self::AdbScreencap => "adb_screencap",
            Self::AdbScreencapEncode => "adb_screencap_encode",
            Self::AdbScreencapRawGzip => "adb_screencap_raw_gzip",
            Self::DroidcastRaw => "droidcast_raw",
            Self::NemuIpc => "nemu_ipc",
            Self::Scrcpy => "scrcpy",
            Self::AcibScreenCapture => "acib_screen_capture",
            Self::Acipb => "acipb",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    content = "detail",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum CaptureGeometryObservation {
    Observed(CaptureGeometry),
    Unknown(CaptureGeometryUnknownReason),
    NotApplicable(CaptureGeometryNotApplicable),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureGeometryUnknownReason {
    BackendUnsupported,
    ProducerObservationAbsent,
    ProducerUnavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureGeometryNotApplicable {
    FixtureSimulation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureGeometry {
    pub backend: CaptureBackendName,
    pub source: CaptureGeometrySource,
    pub logical_display_extent: CaptureExtent,
    pub rotation: CaptureRotationObservation,
    pub sampled_at: SystemTime,
    /// None for a display-only read that did not transform a captured frame.
    pub frame_transform: Option<CaptureFrameTransform>,
    /// Workflow #383 register X6 (model 392 §8.2): the safe area's insets at this rotation, in
    /// device-frame pixels. Workflow #392 DA-4b-D (Alice's ruling 69) is the first writer: the
    /// host stamps a frame's declared insets here (an emulator's 0, or those its instance's device
    /// model declares) when the run's display declaration measures on the safe area; no backend
    /// reads a cutout. Absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safe_insets: Option<CaptureInsets>,
}

/// Workflow #383 register X6: how far the safe area lies inside each edge of the device
/// frame, in device-frame pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureInsets {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CaptureGeometrySource {
    /// The original ADB commands select the default display without proving a display ID.
    AdbDefaultDisplay {
        serial: String,
        wm_extent: CaptureExtent,
        wm_size_kind: CaptureWmSizeKind,
    },
    NemuSdkDisplay {
        sdk_instance_id: i32,
        sdk_display_id: i32,
        adb_display_mapping: CaptureAdbDisplayMapping,
    },
    /// Workflow #479 IOS-RUN (`ledger` 12; `contracts/device-binding.md`, "An iOS handset", "A
    /// run's frames"): an iOS handset's screen as `acib screenshot` gives it, in the orientation
    /// the interface shows (a landscape application in front gives a landscape picture, which is
    /// never turned). The display is the picture itself, whole and untransformed; `shape` is the
    /// orientation the picture came in, which must be the display's.
    AcibScreenshot { shape: CaptureFrameShape },
    /// Workflow #515 ACIPB-WIRE (`ledger` 16): an Android handset's screen as the header of an
    /// ACIPB frame gives it: its width, its height and its rotation, read from the frame itself
    /// (never `wm size` or `dumpsys display`). The display is the picture, whole and
    /// untransformed; the rotation is the header's (`frame_header`).
    AcipbFrameHeader,
}

/// Workflow #479 IOS-RUN: the shape a picture came in: `landscape` when it is wider than it is
/// high, else `portrait`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureFrameShape {
    Portrait,
    Landscape,
}

impl CaptureFrameShape {
    /// The shape of a picture of `extent`.
    pub const fn of(extent: CaptureExtent) -> Self {
        if extent.width() > extent.height() {
            Self::Landscape
        } else {
            Self::Portrait
        }
    }

    /// The rotation a picture of this shape records (`picture_shape`): `r0` for a portrait one,
    /// `r90` for a landscape one, whichever side the phone was turned to; which landscape side it
    /// is, the picture does not tell.
    pub const fn rotation(self) -> CaptureRotation {
        match self {
            Self::Portrait => CaptureRotation::R0,
            Self::Landscape => CaptureRotation::R90,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureWmSizeKind {
    Physical,
    Override,
    Unlabelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureAdbDisplayMapping {
    Unproven,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum CaptureRotationObservation {
    Observed {
        rotation: CaptureRotation,
        source: CaptureRotationSource,
    },
    NotProvidedBySource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureRotation {
    R0,
    R90,
    R180,
    R270,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureRotationSource {
    DumpsysDisplayOrientation,
    UserRotation,
    /// Workflow #479 IOS-RUN (`ledger` 12): an iOS handset's picture, which comes in the
    /// orientation the interface shows, says its rotation by its shape alone
    /// (`CaptureFrameShape::rotation`): `r0` portrait, `r90` landscape, either landscape side. Only
    /// the source `acib_screenshot` records it.
    PictureShape,
    /// Workflow #515 ACIPB-WIRE (`ledger` 16): the rotation an ACIPB frame's header gives. Only
    /// the source `acipb_frame_header` records it.
    FrameHeader,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureFrameTransform {
    Identity,
    RotateClockwise90,
    RotateCounterclockwise90,
    FlipVertical,
    /// #402 RD-3 (model #398 R1 §5.3): the frame is exactly this region of the logical display,
    /// pixel for pixel. A stream whose encoder needs aligned sizes crops instead of
    /// downsampling, and records the region here.
    Crop(CaptureFrameCrop),
}

/// #402 RD-3: one region of the logical display, in logical display pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureFrameCrop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl CaptureGeometry {
    /// Workflow #383 register X6: recorded insets leave a safe area inside the logical
    /// display, which the device frame shows in its own orientation (model 392 §2.2).
    pub fn safe_insets_fit_display(&self) -> bool {
        let display = self.logical_display_extent;
        self.safe_insets.is_none_or(|insets| {
            u64::from(insets.left) + u64::from(insets.right) < u64::from(display.width())
                && u64::from(insets.top) + u64::from(insets.bottom) < u64::from(display.height())
        })
    }

    /// #402 RD-3i (model #398 R1 §5.3): whether a delivered frame of `extent` shows this
    /// geometry's logical display. A recorded crop must name exactly the frame's size and lie
    /// inside the display; every other transform keeps the proportional comparison, so a frame
    /// that differs from the display without a recorded crop is judged as before.
    pub fn frame_matches_display(&self, extent: CaptureExtent) -> bool {
        let display = self.logical_display_extent;
        match self.frame_transform {
            Some(CaptureFrameTransform::Crop(crop)) => {
                crop.width == extent.width()
                    && crop.height == extent.height()
                    && crop
                        .x
                        .checked_add(crop.width)
                        .is_some_and(|right| right <= display.width())
                    && crop
                        .y
                        .checked_add(crop.height)
                        .is_some_and(|bottom| bottom <= display.height())
            }
            _ => {
                u64::from(extent.width()) * u64::from(display.height())
                    == u64::from(extent.height()) * u64::from(display.width())
            }
        }
    }
}

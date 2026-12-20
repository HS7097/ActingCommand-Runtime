// SPDX-License-Identifier: AGPL-3.0-only

//! The `live_view` section (the console's live view, slice S2, since 0.12.182; the coordinator's
//! rulings of 12-20, items 7 and 9; `contracts/runtime-config.md`, "The `live_view` section";
//! `contracts/live-view.md`): how many views may be open, the frames a second a view is held to at
//! each performance level, and the largest picture of the original tier. Every bound of a view is
//! one of these keys; the code writes none.
//!
//! - `max_streams` (`1..=16`, default 2): the views open at once, whatever their connection or
//!   device; an open past it is refused (`live_view_streams_exhausted`).
//! - `max_fps` (`1..=60`, default 60): the most frames a second any view is given, at every
//!   performance level.
//! - `fps_by_level.<level>` (`0..=60`; defaults `normal` 60, `dispatch_paused` 30, `throttled` 30,
//!   `yield_requested` 15, `qos_reduced` 10, `suspended` 0, `shutdown_requested` 0): the most
//!   frames a second a view is given while its device's performance level is that one; 0 pauses
//!   it (`host_busy`).
//! - `original_max_edge` (`320..=4096`, default 2560): the longest edge of the original tier's
//!   picture; an original view of a larger device frame is refused (`live_view_frame_too_large`).
//!
//! Each key is settable and read at each `OpenLiveView`: a view keeps the values it opened with.
//! No per-instance form.

use crate::codes::ConfigValueProblem;
use crate::effective::ConfigFailure;
use crate::table::{DefaultSource, FilePath, KeyName, KeyRange, KeyRow, Settable, ValueType};
use actingcommand_contract::{FactScalar, PerformanceControlLevel};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The section's name: the first segment of its keys.
pub const SECTION: &str = "live_view";
/// The views open at once.
pub const MAX_STREAMS: &str = "live_view.max_streams";
/// The most frames a second any view is given.
pub const MAX_FPS: &str = "live_view.max_fps";
/// The longest edge of the original tier's picture, in pixels.
pub const ORIGINAL_MAX_EDGE: &str = "live_view.original_max_edge";
/// The most frames a second a view is given at each performance level.
pub const FPS_NORMAL: &str = "live_view.fps_by_level.normal";
pub const FPS_DISPATCH_PAUSED: &str = "live_view.fps_by_level.dispatch_paused";
pub const FPS_THROTTLED: &str = "live_view.fps_by_level.throttled";
pub const FPS_YIELD_REQUESTED: &str = "live_view.fps_by_level.yield_requested";
pub const FPS_QOS_REDUCED: &str = "live_view.fps_by_level.qos_reduced";
pub const FPS_SUSPENDED: &str = "live_view.fps_by_level.suspended";
pub const FPS_SHUTDOWN_REQUESTED: &str = "live_view.fps_by_level.shutdown_requested";

/// The bounds of `max_streams`. Schema, not a threshold.
const MAX_STREAMS_RANGE: KeyRange = KeyRange::Integer { min: 1, max: 16 };
/// The bounds of `max_fps`: the contract's 1 to 60 frames a second. Schema, not a threshold.
const MAX_FPS_RANGE: KeyRange = KeyRange::Integer { min: 1, max: 60 };
/// The bounds of each `fps_by_level` key: 0 (no frames) to 60. Schema, not a threshold.
const LEVEL_FPS_RANGE: KeyRange = KeyRange::Integer { min: 0, max: 60 };
/// The bounds of `original_max_edge`: the contract's smallest scaled edge to 4096 pixels, which
/// keeps the three slots of one original surface within a few hundred megabytes. Schema, not a
/// threshold.
const ORIGINAL_MAX_EDGE_RANGE: KeyRange = KeyRange::Integer {
    min: 320,
    max: 4_096,
};

/// The `fps_by_level` member of the section, as the files write it: each member may be left out
/// and none is unknown.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LiveViewFpsByLevelFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    normal: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dispatch_paused: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    throttled: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    yield_requested: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    qos_reduced: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    suspended: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shutdown_requested: Option<Value>,
}

/// The section as the configuration file and the defaults file write it: every member may be
/// left out and none is unknown (M387 §5.3).
// Interface anchor `actingd-config` revision 61 (contracts/component-interfaces.md; the console's
// live view, S2): a Runtime before it refuses a file that names the section, because the file
// denies unknown members; a file that does not name it keeps its revision.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LiveViewFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max_streams: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max_fps: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    original_max_edge: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fps_by_level: Option<LiveViewFpsByLevelFile>,
}

/// One integer row of the section: a key the defaults file holds, settable, read at each open.
const fn row(name: &'static str, range: KeyRange) -> KeyRow {
    KeyRow {
        name: KeyName::Exact(name),
        file_path: FilePath::Key,
        value_type: ValueType::Integer,
        range,
        default: DefaultSource::File,
        // Read at each `OpenLiveView`; a view keeps the values it opened with.
        settable: Settable::Yes,
        reader: "live view S2",
        since: "0.12.182",
    }
}

/// One row per key of the section.
pub(crate) static ROWS: &[KeyRow] = &[
    row(MAX_STREAMS, MAX_STREAMS_RANGE),
    row(MAX_FPS, MAX_FPS_RANGE),
    row(ORIGINAL_MAX_EDGE, ORIGINAL_MAX_EDGE_RANGE),
    row(FPS_NORMAL, LEVEL_FPS_RANGE),
    row(FPS_DISPATCH_PAUSED, LEVEL_FPS_RANGE),
    row(FPS_THROTTLED, LEVEL_FPS_RANGE),
    row(FPS_YIELD_REQUESTED, LEVEL_FPS_RANGE),
    row(FPS_QOS_REDUCED, LEVEL_FPS_RANGE),
    row(FPS_SUSPENDED, LEVEL_FPS_RANGE),
    row(FPS_SHUTDOWN_REQUESTED, LEVEL_FPS_RANGE),
];

/// The frames a second a view is given at each performance level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveViewLevelFps {
    pub normal: u32,
    pub dispatch_paused: u32,
    pub throttled: u32,
    pub yield_requested: u32,
    pub qos_reduced: u32,
    pub suspended: u32,
    pub shutdown_requested: u32,
}

impl LiveViewLevelFps {
    /// The frames a second `level` allows.
    pub const fn at(&self, level: PerformanceControlLevel) -> u32 {
        match level {
            PerformanceControlLevel::Normal => self.normal,
            PerformanceControlLevel::DispatchPaused => self.dispatch_paused,
            PerformanceControlLevel::Throttled => self.throttled,
            PerformanceControlLevel::YieldRequested => self.yield_requested,
            PerformanceControlLevel::QosReduced => self.qos_reduced,
            PerformanceControlLevel::Suspended => self.suspended,
            PerformanceControlLevel::ShutdownRequested => self.shutdown_requested,
        }
    }
}

/// The `live_view` section in effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveViewConfig {
    /// `live_view.max_streams` (`1..=16`).
    pub max_streams: u32,
    /// `live_view.max_fps` (`1..=60`).
    pub max_fps: u32,
    /// `live_view.original_max_edge` (`320..=4096`).
    pub original_max_edge: u32,
    /// `live_view.fps_by_level.*` (`0..=60` each).
    pub fps_by_level: LiveViewLevelFps,
}

/// The integer of the key `key` from `value`, of its type and within `range`;
/// `config_value_invalid` with the range otherwise.
fn integer(
    value: &dyn Fn(&str) -> Option<FactScalar>,
    key: &str,
    range: KeyRange,
) -> Result<u32, ConfigFailure> {
    let invalid = |problem| ConfigFailure::invalid_value(key, problem).with_range(range);
    let Some(FactScalar::Integer(number)) = value(key) else {
        return Err(invalid(ConfigValueProblem::WrongType));
    };
    let KeyRange::Integer { min, max } = range else {
        return Err(invalid(ConfigValueProblem::OutOfRange));
    };
    if !(min..=max).contains(&number) {
        return Err(invalid(ConfigValueProblem::OutOfRange));
    }
    u32::try_from(number).map_err(|_| invalid(ConfigValueProblem::OutOfRange))
}

impl LiveViewConfig {
    /// The section from `value` (the configuration in effect), each key of its type and within
    /// its range; `config_value_invalid` for the first key that is not.
    pub(crate) fn parse(value: &dyn Fn(&str) -> Option<FactScalar>) -> Result<Self, ConfigFailure> {
        let level = |key: &str| integer(value, key, LEVEL_FPS_RANGE);
        Ok(Self {
            max_streams: integer(value, MAX_STREAMS, MAX_STREAMS_RANGE)?,
            max_fps: integer(value, MAX_FPS, MAX_FPS_RANGE)?,
            original_max_edge: integer(value, ORIGINAL_MAX_EDGE, ORIGINAL_MAX_EDGE_RANGE)?,
            fps_by_level: LiveViewLevelFps {
                normal: level(FPS_NORMAL)?,
                dispatch_paused: level(FPS_DISPATCH_PAUSED)?,
                throttled: level(FPS_THROTTLED)?,
                yield_requested: level(FPS_YIELD_REQUESTED)?,
                qos_reduced: level(FPS_QOS_REDUCED)?,
                suspended: level(FPS_SUSPENDED)?,
                shutdown_requested: level(FPS_SHUTDOWN_REQUESTED)?,
            },
        })
    }

    /// The frames a second a view is given at `level`: `fps_by_level` of the level, never above
    /// `max_fps`.
    pub fn level_cap(&self, level: PerformanceControlLevel) -> u32 {
        self.fps_by_level.at(level).min(self.max_fps)
    }
}

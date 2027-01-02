// SPDX-License-Identifier: AGPL-3.0-only

//! The `live_view` section (the console's live view, slice S2, since 0.12.182; the coordinator's
//! rulings of 12-20, items 7 and 9, and on S2, item 7; `contracts/runtime-config.md`, "The
//! `live_view` section"; `contracts/live-view.md`): how many views may be open, the frames a second
//! a view is held to at each performance level, and the largest picture of the original tier;
//! (slice S6, since 0.12.185; the coordinator's rulings of 12-20 on S6, items 3 and 4) the stream
//! the Runtime manages for the views; and (since 0.12.206; `contracts/live-view.md`, "Window
//! control") how long a window that took the device over keeps it and how old a picture a person may
//! act on. Every bound of a view is one of these eighteen keys; the code writes none.
//!
//! - `max_streams` (`1..=16`, default 2): the views open at once, whatever their connection or
//!   device; an open past it is refused (`live_view_streams_exhausted`).
//! - `fps_by_level.<level>` (`0..=60`; defaults `normal` 60, `dispatch_paused` 30, `throttled` 30,
//!   `yield_requested` 15, `qos_reduced` 10, `suspended` 0, `shutdown_requested` 0): the most
//!   frames a second a view is given while its device's performance level is that one (`normal`'s
//!   is the everyday bound, and there is no other); 0 pauses it (`host_busy`). A cap below the
//!   request's rate is the level's, so its reason is `performance_level`.
//! - `original_max_edge` (`320..=4096`, default 2560): the longest edge of the original tier's
//!   picture; an original view of a larger device frame is refused (`live_view_frame_too_large`).
//! - `display_stream.instances` (0 to [`MAX_DISPLAY_STREAM_INSTANCES`] unique application aliases,
//!   default `[]`): the applications for whose device the Runtime may open a stream for the views
//!   alone, while a view of that device is open; only one on an emulator ever gets one, and a name
//!   no application has opens nothing. Empty, the Runtime opens none.
//! - `display_stream.video_bit_rate` (`100000..=100000000`, default 8000000): the bits a second that
//!   stream asks of its server.
//! - `display_stream.max_fps` (`1..=60`, default 60): the most frames a second it asks for.
//! - `display_stream.retry_ms` (`1000..=3600000`, default 30000): how long after a stream that did
//!   not open or stopped by itself the next is tried.
//! - `display_stream.linger_ms` (`0..=600000`, default 5000): how long a stream no view uses stays
//!   open.
//! - `control.hold_ms` (`10000..=1800000`, default 120000): how long a window that takes the device
//!   over has it, from the grant and again from each renewal. The scheduler takes only a lease above
//!   its heartbeat bound and at most the longest renewal of a claim: a value outside that is
//!   `section_check`.
//! - `control.refreshes_alone_ms` (`0..=3600000`, default 300000): how long refreshes alone go on
//!   renewing that, counted from the grant or from the last gesture; 0: they never do.
//! - `control.picture_max_age_ms` (`500..=30000`, default 3000): how old the picture of an emulator or
//!   an Android handset may be as the gesture on it starts.
//! - `control.ios_picture_max_age_ms` (`4000..=60000`, default 10000): how old an iPhone's picture may
//!   be as the finger lands on it ([`MIN_CONTROL_IOS_PICTURE_MAX_AGE_MS`]).
//!
//! The list refuses, each `config_value_invalid` naming the key: a value that is no list or an entry
//! that is no string, `wrong_type`; too many entries or one that is no alias, `out_of_range`; an
//! entry listed twice, `section_check`. An entry no application has, or whose application is on no
//! emulator, is refused by nothing and does nothing: a warning names it, in `check-config` and in
//! the daemon's log ([`LiveViewDisplayStream::unusable_instances`], since 0.12.190).
//!
//! Each key is settable and read at each `OpenLiveView`: a view keeps the values it opened with.
//! No per-instance form.

use crate::codes::{ConfigCode, ConfigValueProblem};
use crate::effective::{CheckContext, ConfigFailure};
use crate::table::{DefaultSource, FilePath, KeyName, KeyRange, KeyRow, Settable, ValueType};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ContainedTaskRequest, FactScalar, PerformanceControlLevel, validate_instance_alias,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

/// The section's name: the first segment of its keys.
pub const SECTION: &str = "live_view";
/// The views open at once.
pub const MAX_STREAMS: &str = "live_view.max_streams";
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
/// The applications for whose device the Runtime may open a stream for the views (S6).
pub const DISPLAY_STREAM_INSTANCES: &str = "live_view.display_stream.instances";
/// The bits a second such a stream asks of its server.
pub const DISPLAY_STREAM_VIDEO_BIT_RATE: &str = "live_view.display_stream.video_bit_rate";
/// The most frames a second such a stream asks for.
pub const DISPLAY_STREAM_MAX_FPS: &str = "live_view.display_stream.max_fps";
/// How long after a failure of such a stream the next is tried.
pub const DISPLAY_STREAM_RETRY_MS: &str = "live_view.display_stream.retry_ms";
/// How long such a stream stays open once no view uses it.
pub const DISPLAY_STREAM_LINGER_MS: &str = "live_view.display_stream.linger_ms";
/// How long a window that takes the device over has it, from the grant and from each renewal.
pub const CONTROL_HOLD_MS: &str = "live_view.control.hold_ms";
/// How long refreshes alone go on renewing that.
pub const CONTROL_REFRESHES_ALONE_MS: &str = "live_view.control.refreshes_alone_ms";
/// How old the picture of an emulator or an Android handset may be as the gesture on it starts.
pub const CONTROL_PICTURE_MAX_AGE_MS: &str = "live_view.control.picture_max_age_ms";
/// How old an iPhone's picture may be as the finger lands on it.
pub const CONTROL_IOS_PICTURE_MAX_AGE_MS: &str = "live_view.control.ios_picture_max_age_ms";
/// The least `control.ios_picture_max_age_ms`. An iPhone's gesture may take three seconds before its
/// press, which is off the picture's age before it starts: with no more than that nothing could ever
/// be pressed. The host holds this above the device layer's own number as it is compiled. Schema.
pub const MIN_CONTROL_IOS_PICTURE_MAX_AGE_MS: u64 = 4_000;
/// The most applications `display_stream.instances` names. Schema.
pub const MAX_DISPLAY_STREAM_INSTANCES: usize = 64;

/// The bounds of `max_streams`. Schema, not a threshold.
const MAX_STREAMS_RANGE: KeyRange = KeyRange::Integer { min: 1, max: 16 };
/// The bounds of each `fps_by_level` key: 0 (no frames) to the contract's 60. Schema, not a
/// threshold.
const LEVEL_FPS_RANGE: KeyRange = KeyRange::Integer { min: 0, max: 60 };
/// The bounds of `original_max_edge`: the contract's smallest scaled edge to 4096 pixels, which
/// keeps the three slots of one original surface within a few hundred megabytes. Schema, not a
/// threshold.
const ORIGINAL_MAX_EDGE_RANGE: KeyRange = KeyRange::Integer {
    min: 320,
    max: 4_096,
};
/// The bounds of the numbers of `display_stream` (S6). Schema, not thresholds.
const VIDEO_BIT_RATE_RANGE: KeyRange = KeyRange::Integer {
    min: 100_000,
    max: 100_000_000,
};
const STREAM_FPS_RANGE: KeyRange = KeyRange::Integer { min: 1, max: 60 };
const RETRY_RANGE: KeyRange = KeyRange::Integer {
    min: 1_000,
    max: 3_600_000,
};
const LINGER_RANGE: KeyRange = KeyRange::Integer {
    min: 0,
    max: 600_000,
};
/// The bounds of the numbers of `control`. Schema, not thresholds.
const HOLD_RANGE: KeyRange = KeyRange::Integer {
    min: 10_000,
    max: 1_800_000,
};
const REFRESHES_ALONE_RANGE: KeyRange = KeyRange::Integer {
    min: 0,
    max: 3_600_000,
};
const PICTURE_MAX_AGE_RANGE: KeyRange = KeyRange::Integer {
    min: 500,
    max: 30_000,
};
const IOS_PICTURE_MAX_AGE_RANGE: KeyRange = KeyRange::Integer {
    min: MIN_CONTROL_IOS_PICTURE_MAX_AGE_MS as i64,
    max: 60_000,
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

/// The `display_stream` member of the section, as the files write it: each member may be left out
/// and none is unknown.
// Interface anchor `actingd-config` revision 63 (contracts/component-interfaces.md; the console's
// live view, S6): a Runtime before it refuses a file that names the member, because the section
// denies unknown members; a file that does not name it keeps its revision.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LiveViewDisplayStreamFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    instances: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    video_bit_rate: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max_fps: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    retry_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    linger_ms: Option<Value>,
}

/// The `control` member of the section, as the files write it: each member may be left out and none
/// is unknown.
// Interface anchor `actingd-config` revision 84 (contracts/component-interfaces.md): a Runtime before
// it refuses a file that names the member, because the section denies unknown members; a file that
// does not name it keeps its revision.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LiveViewControlFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hold_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refreshes_alone_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    picture_max_age_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ios_picture_max_age_ms: Option<Value>,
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
    original_max_edge: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fps_by_level: Option<LiveViewFpsByLevelFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    display_stream: Option<LiveViewDisplayStreamFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    control: Option<LiveViewControlFile>,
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

/// One row of `display_stream` (S6): as [`row`], of `value_type`.
const fn stream_row(name: &'static str, value_type: ValueType, range: KeyRange) -> KeyRow {
    KeyRow {
        name: KeyName::Exact(name),
        file_path: FilePath::Key,
        value_type,
        range,
        default: DefaultSource::File,
        // Read at each `OpenLiveView`; a view keeps the values it opened with, for the stream it
        // asks for too.
        settable: Settable::Yes,
        reader: "live view S6",
        since: "0.12.185",
    }
}

/// One row of `control`: as [`row`], a time in milliseconds.
const fn control_row(name: &'static str, range: KeyRange) -> KeyRow {
    KeyRow {
        name: KeyName::Exact(name),
        file_path: FilePath::Key,
        value_type: ValueType::DurationMs,
        range,
        default: DefaultSource::File,
        // Read at each `OpenLiveView`; a window keeps the values it opened with for every takeover.
        settable: Settable::Yes,
        reader: "window control",
        since: "0.12.206",
    }
}

/// One row per key of the section.
pub(crate) static ROWS: &[KeyRow] = &[
    row(MAX_STREAMS, MAX_STREAMS_RANGE),
    row(ORIGINAL_MAX_EDGE, ORIGINAL_MAX_EDGE_RANGE),
    row(FPS_NORMAL, LEVEL_FPS_RANGE),
    row(FPS_DISPATCH_PAUSED, LEVEL_FPS_RANGE),
    row(FPS_THROTTLED, LEVEL_FPS_RANGE),
    row(FPS_YIELD_REQUESTED, LEVEL_FPS_RANGE),
    row(FPS_QOS_REDUCED, LEVEL_FPS_RANGE),
    row(FPS_SUSPENDED, LEVEL_FPS_RANGE),
    row(FPS_SHUTDOWN_REQUESTED, LEVEL_FPS_RANGE),
    stream_row(DISPLAY_STREAM_INSTANCES, ValueType::List, KeyRange::Any),
    stream_row(
        DISPLAY_STREAM_VIDEO_BIT_RATE,
        ValueType::Integer,
        VIDEO_BIT_RATE_RANGE,
    ),
    stream_row(DISPLAY_STREAM_MAX_FPS, ValueType::Integer, STREAM_FPS_RANGE),
    stream_row(DISPLAY_STREAM_RETRY_MS, ValueType::DurationMs, RETRY_RANGE),
    stream_row(
        DISPLAY_STREAM_LINGER_MS,
        ValueType::DurationMs,
        LINGER_RANGE,
    ),
    control_row(CONTROL_HOLD_MS, HOLD_RANGE),
    control_row(CONTROL_REFRESHES_ALONE_MS, REFRESHES_ALONE_RANGE),
    control_row(CONTROL_PICTURE_MAX_AGE_MS, PICTURE_MAX_AGE_RANGE),
    control_row(CONTROL_IOS_PICTURE_MAX_AGE_MS, IOS_PICTURE_MAX_AGE_RANGE),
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

/// `live_view.display_stream.*` in effect (S6): the stream the Runtime manages for the views.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveViewDisplayStream {
    /// `instances`, in the configuration's order.
    pub instances: Vec<String>,
    /// `video_bit_rate` (`100000..=100000000`).
    pub video_bit_rate: u32,
    /// `max_fps` (`1..=60`).
    pub max_fps: u32,
    /// `retry_ms` (`1000..=3600000`).
    pub retry_ms: u64,
    /// `linger_ms` (`0..=600000`).
    pub linger_ms: u64,
}

impl LiveViewDisplayStream {
    /// The entries of `instances` that never get a stream, each as its warning
    /// `config_live_view_stream_instance_unusable`, in the list's order: one no application has
    /// (`instance_unknown`) and one whose application is on no emulator (`emulator_required`).
    /// `on_emulator` answers whether the application of an alias is on an emulator, running or
    /// not, and `None` for an alias no application has. The list stays as it is.
    pub fn unusable_instances(&self, on_emulator: &dyn Fn(&str) -> Option<bool>) -> Vec<Outcome> {
        self.instances
            .iter()
            .filter_map(|alias| {
                let problem = match on_emulator(alias) {
                    None => ConfigValueProblem::InstanceUnknown,
                    Some(false) => ConfigValueProblem::EmulatorRequired,
                    Some(true) => return None,
                };
                Some(
                    Outcome::new(ConfigCode::ConfigLiveViewStreamInstanceUnusable)
                        .config_key(DISPLAY_STREAM_INSTANCES)
                        .alias(alias)
                        .config_value_problem(problem),
                )
            })
            .collect()
    }
}

/// `live_view.control.*` in effect: what every takeover of a window goes by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveViewControlSettings {
    /// `hold_ms` (`10000..=1800000`, and a lease the scheduler takes).
    pub hold_ms: u64,
    /// `refreshes_alone_ms` (`0..=3600000`).
    pub refreshes_alone_ms: u64,
    /// `picture_max_age_ms` (`500..=30000`).
    pub picture_max_age_ms: u64,
    /// `ios_picture_max_age_ms` (`4000..=60000`).
    pub ios_picture_max_age_ms: u64,
}

impl LiveViewControlSettings {
    fn parse(value: &dyn Fn(&str) -> Option<FactScalar>) -> Result<Self, ConfigFailure> {
        Ok(Self {
            hold_ms: milliseconds(value, CONTROL_HOLD_MS, HOLD_RANGE)?,
            refreshes_alone_ms: milliseconds(
                value,
                CONTROL_REFRESHES_ALONE_MS,
                REFRESHES_ALONE_RANGE,
            )?,
            picture_max_age_ms: milliseconds(
                value,
                CONTROL_PICTURE_MAX_AGE_MS,
                PICTURE_MAX_AGE_RANGE,
            )?,
            ios_picture_max_age_ms: milliseconds(
                value,
                CONTROL_IOS_PICTURE_MAX_AGE_MS,
                IOS_PICTURE_MAX_AGE_RANGE,
            )?,
        })
    }

    /// The hold is a lease the scheduler takes, by the facts in `context`: above its heartbeat bound
    /// and within the longest renewal, as the recovery ladder's claim is.
    pub(crate) fn check(&self, context: &CheckContext) -> Result<(), ConfigFailure> {
        let heartbeat_ms = context.maximum_client_heartbeat_interval_ms;
        let longest_ms =
            ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS.saturating_add(heartbeat_ms);
        if self.hold_ms > heartbeat_ms && self.hold_ms <= longest_ms {
            Ok(())
        } else {
            Err(ConfigFailure::invalid_value(
                CONTROL_HOLD_MS,
                ConfigValueProblem::SectionCheck,
            ))
        }
    }
}

/// The `live_view` section in effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveViewConfig {
    /// `live_view.max_streams` (`1..=16`).
    pub max_streams: u32,
    /// `live_view.original_max_edge` (`320..=4096`).
    pub original_max_edge: u32,
    /// `live_view.fps_by_level.*` (`0..=60` each).
    pub fps_by_level: LiveViewLevelFps,
    /// `live_view.display_stream.*` (S6).
    pub display_stream: LiveViewDisplayStream,
    /// `live_view.control.*`.
    pub control: LiveViewControlSettings,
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

/// The milliseconds of the key `key` from `value`, of its type and within `range`;
/// `config_value_invalid` with the range otherwise.
fn milliseconds(
    value: &dyn Fn(&str) -> Option<FactScalar>,
    key: &str,
    range: KeyRange,
) -> Result<u64, ConfigFailure> {
    let invalid = |problem| ConfigFailure::invalid_value(key, problem).with_range(range);
    let number = match value(key) {
        Some(FactScalar::DurationMs(ms)) => i128::from(ms),
        Some(FactScalar::Integer(number)) => i128::from(number),
        _ => return Err(invalid(ConfigValueProblem::WrongType)),
    };
    let KeyRange::Integer { min, max } = range else {
        return Err(invalid(ConfigValueProblem::OutOfRange));
    };
    if !(i128::from(min)..=i128::from(max)).contains(&number) {
        return Err(invalid(ConfigValueProblem::OutOfRange));
    }
    u64::try_from(number).map_err(|_| invalid(ConfigValueProblem::OutOfRange))
}

/// `display_stream.instances` from `value`, checked whole (the module's description).
fn stream_instances(
    value: &dyn Fn(&str) -> Option<FactScalar>,
) -> Result<Vec<String>, ConfigFailure> {
    let invalid = |problem| ConfigFailure::invalid_value(DISPLAY_STREAM_INSTANCES, problem);
    let Some(FactScalar::String(text)) = value(DISPLAY_STREAM_INSTANCES) else {
        return Err(invalid(ConfigValueProblem::WrongType));
    };
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&text) else {
        return Err(invalid(ConfigValueProblem::WrongType));
    };
    let aliases = items
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .ok_or_else(|| invalid(ConfigValueProblem::WrongType))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if aliases.len() > MAX_DISPLAY_STREAM_INSTANCES
        || aliases
            .iter()
            .any(|alias| validate_instance_alias(alias).is_err())
    {
        return Err(invalid(ConfigValueProblem::OutOfRange));
    }
    if aliases.iter().collect::<BTreeSet<_>>().len() != aliases.len() {
        return Err(invalid(ConfigValueProblem::SectionCheck));
    }
    Ok(aliases)
}

impl LiveViewConfig {
    /// The section from `value` (the configuration in effect), each key of its type and within
    /// its range; `config_value_invalid` for the first key that is not.
    pub(crate) fn parse(value: &dyn Fn(&str) -> Option<FactScalar>) -> Result<Self, ConfigFailure> {
        let level = |key: &str| integer(value, key, LEVEL_FPS_RANGE);
        Ok(Self {
            max_streams: integer(value, MAX_STREAMS, MAX_STREAMS_RANGE)?,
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
            display_stream: LiveViewDisplayStream {
                instances: stream_instances(value)?,
                video_bit_rate: integer(
                    value,
                    DISPLAY_STREAM_VIDEO_BIT_RATE,
                    VIDEO_BIT_RATE_RANGE,
                )?,
                max_fps: integer(value, DISPLAY_STREAM_MAX_FPS, STREAM_FPS_RANGE)?,
                retry_ms: milliseconds(value, DISPLAY_STREAM_RETRY_MS, RETRY_RANGE)?,
                linger_ms: milliseconds(value, DISPLAY_STREAM_LINGER_MS, LINGER_RANGE)?,
            },
            control: LiveViewControlSettings::parse(value)?,
        })
    }

    /// The frames a second a view is given at `level`: `fps_by_level` of the level.
    pub const fn level_cap(&self, level: PerformanceControlLevel) -> u32 {
        self.fps_by_level.at(level)
    }
}

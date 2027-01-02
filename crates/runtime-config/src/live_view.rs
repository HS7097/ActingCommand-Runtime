// SPDX-License-Identifier: AGPL-3.0-only

//! The `live_view` section (the console's live view, slice S2, since 0.12.182; the coordinator's
//! rulings of 12-20, items 7 and 9, and on S2, item 7; `contracts/runtime-config.md`, "The
//! `live_view` section"; `contracts/live-view.md`): how many views may be open, the frames a second
//! a view is held to at each performance level, and the largest picture of the original tier;
//! (slice S6, since 0.12.185; the coordinator's rulings of 12-20 on S6, items 3 and 4) the stream
//! the Runtime manages for the views; and (since 0.12.206; `contracts/live-view.md`, "Window
//! control") how long a window that took the device over keeps it, how old a picture a person may
//! act on and, for control on the live video itself, how far behind the video may be, which of its
//! frames are kept, how the pictures of a press are stored and how much longer than its gesture a press
//! keeps its window. Every bound of a view is one of these thirty-one keys; the code writes none.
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
//! - `control.hold_ms` (`60000..=1800000`, default 120000): how long a window that takes the device
//!   over has it, from the grant and again from each renewal. The scheduler takes only a lease above
//!   its heartbeat bound and at most the longest renewal of a claim: a value outside that is
//!   `section_check`. Not below a minute: a lease that runs out while the ledger is slow to take the
//!   records of its own grant or hand-over stops the Runtime.
//! - `control.refreshes_alone_ms` (`0..=3600000`, default 300000): how long refreshes alone go on
//!   renewing that, counted from the grant or from the last gesture; 0: they never do.
//! - `control.picture_max_age_ms` (`500..=30000`, default 3000): how old the picture of an emulator or
//!   an Android handset may be as the gesture on it starts.
//! - `control.ios_picture_max_age_ms` (`4000..=60000`, default 10000): how old an iPhone's picture may
//!   be as the finger lands on it ([`MIN_CONTROL_IOS_PICTURE_MAX_AGE_MS`]).
//!
//! Of control on the window's live video alone (`actingd-config` 86):
//! - `control.presence_alone_ms` (`0..=3600000`, default 300000): how long the word that somebody is
//!   there goes on renewing the hold with no press, counted from the grant or from the last press; 0:
//!   it never does.
//! - `control.video_max_lag_ms` (`200..=30000`, default 3000): the longest the device's screen may have
//!   been another one than the frame pressed on as the gesture began, and the furthest the video may be
//!   behind it.
//! - `control.video_quiet_ms` (`200..=30000`, default 3000): the longest the video must have sent
//!   nothing before the lag of a picture the screen stands still on counts no more.
//! - `control.video_lag_window_ms` ([`MIN_CONTROL_VIDEO_LAG_WINDOW_MS`] to
//!   [`MAX_CONTROL_VIDEO_LAG_WINDOW_MS`], default 600000): how far back the fastest picture is looked
//!   for from which a lag is counted.
//! - `control.changed_gesture_max_ms` (`0..=60000`, default 3000): the longest gesture still played on a
//!   screen that changed since the frame it was made on; on one that did not there is no such bound.
//! - `control.picture_keep_ms` (`0..=10000`, default 3000), `control.picture_fine_ms` (`0..=3000`,
//!   default 600), `control.picture_fine_step_ms` (`10..=1000`, default 50) and
//!   `control.picture_coarse_step_ms` (`20..=2000`, default 200): for how long the frames the window
//!   showed are kept for the picture of a press, for how long of that close together, and how far
//!   apart they lie then and before. Together they keep [`MAX_CONTROL_KEPT_PICTURES`] at most, each of
//!   them some megabytes: more is `section_check` of `picture_keep_ms`.
//! - `control.picture_after_ms` (`0..=5000`, default 400): how long after a press the picture after it is
//!   taken; 0 takes none.
//! - `control.picture_queue_max` (`1..=32`, default 8): the most pictures of presses that wait to be
//!   stored, of all the windows of the Runtime together.
//! - `control.picture_stop_within_ms` (`0..=`[`MAX_CONTROL_PICTURE_STOP_WITHIN_MS`], default 5000): how
//!   long the Runtime's stop goes on storing them; what is left then is recorded as not stored.
//! - `control.press_margin_ms` (`3000..=10000`, default 5000; `actingd-config` 88): how much longer than
//!   its gesture a press keeps its window's lease at least, for what comes before the finger (a phone's
//!   touch opened again among it) and for the answer, before which nothing on the connection can renew
//!   it. The longest lease less this is what a gesture has to stay under.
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
/// How long the word that somebody is there goes on renewing the hold with no press.
pub const CONTROL_PRESENCE_ALONE_MS: &str = "live_view.control.presence_alone_ms";
/// How long the device's screen may have been another one than the frame pressed on.
pub const CONTROL_VIDEO_MAX_LAG_MS: &str = "live_view.control.video_max_lag_ms";
/// How long the video must have sent nothing before the lag of its last picture counts no more.
pub const CONTROL_VIDEO_QUIET_MS: &str = "live_view.control.video_quiet_ms";
/// How far back the fastest picture of the video is looked for.
pub const CONTROL_VIDEO_LAG_WINDOW_MS: &str = "live_view.control.video_lag_window_ms";
/// The longest gesture played on a screen that changed since the frame it was made on.
pub const CONTROL_CHANGED_GESTURE_MAX_MS: &str = "live_view.control.changed_gesture_max_ms";
/// For how long the frames a window showed are kept, and for how long of that close together.
pub const CONTROL_PICTURE_KEEP_MS: &str = "live_view.control.picture_keep_ms";
pub const CONTROL_PICTURE_FINE_MS: &str = "live_view.control.picture_fine_ms";
/// How far apart the kept frames lie in the last moments and before them.
pub const CONTROL_PICTURE_FINE_STEP_MS: &str = "live_view.control.picture_fine_step_ms";
pub const CONTROL_PICTURE_COARSE_STEP_MS: &str = "live_view.control.picture_coarse_step_ms";
/// How long after a press the picture after it is taken.
pub const CONTROL_PICTURE_AFTER_MS: &str = "live_view.control.picture_after_ms";
/// The most pictures of presses that wait to be stored.
pub const CONTROL_PICTURE_QUEUE_MAX: &str = "live_view.control.picture_queue_max";
/// How long the Runtime's stop goes on storing them.
pub const CONTROL_PICTURE_STOP_WITHIN_MS: &str = "live_view.control.picture_stop_within_ms";
/// How much longer than its gesture a press keeps its window's lease at least.
pub const CONTROL_PRESS_MARGIN_MS: &str = "live_view.control.press_margin_ms";
/// The bounds of `control.video_lag_window_ms`. A stream keeps what came in its last hour and no more,
/// which the host holds this under as it is compiled; over much less than ten seconds every picture is
/// the fastest of its time. Schema.
pub const MIN_CONTROL_VIDEO_LAG_WINDOW_MS: u64 = 10_000;
pub const MAX_CONTROL_VIDEO_LAG_WINDOW_MS: u64 = 3_600_000;
/// The most `control.picture_stop_within_ms`: below the shortest time an install gives a Runtime to
/// stop, ten seconds. Schema.
pub const MAX_CONTROL_PICTURE_STOP_WITHIN_MS: u64 = 9_000;
/// The most frames the three spans and steps of `control` may keep for one window. Schema: a frame of a
/// large phone is five megabytes.
pub const MAX_CONTROL_KEPT_PICTURES: u64 = 120;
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
    min: 60_000,
    max: 1_800_000,
};
/// Of `refreshes_alone_ms` and `presence_alone_ms`.
const ALONE_RANGE: KeyRange = KeyRange::Integer {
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
/// Of `video_max_lag_ms` and `video_quiet_ms`.
const VIDEO_LAG_RANGE: KeyRange = KeyRange::Integer {
    min: 200,
    max: 30_000,
};
const VIDEO_LAG_WINDOW_RANGE: KeyRange = KeyRange::Integer {
    min: MIN_CONTROL_VIDEO_LAG_WINDOW_MS as i64,
    max: MAX_CONTROL_VIDEO_LAG_WINDOW_MS as i64,
};
const CHANGED_GESTURE_RANGE: KeyRange = KeyRange::Integer {
    min: 0,
    max: 60_000,
};
const PICTURE_KEEP_RANGE: KeyRange = KeyRange::Integer {
    min: 0,
    max: 10_000,
};
const PICTURE_FINE_RANGE: KeyRange = KeyRange::Integer { min: 0, max: 3_000 };
const PICTURE_FINE_STEP_RANGE: KeyRange = KeyRange::Integer {
    min: 10,
    max: 1_000,
};
const PICTURE_COARSE_STEP_RANGE: KeyRange = KeyRange::Integer {
    min: 20,
    max: 2_000,
};
const PICTURE_AFTER_RANGE: KeyRange = KeyRange::Integer { min: 0, max: 5_000 };
const PICTURE_QUEUE_RANGE: KeyRange = KeyRange::Integer { min: 1, max: 32 };
const PICTURE_STOP_RANGE: KeyRange = KeyRange::Integer {
    min: 0,
    max: MAX_CONTROL_PICTURE_STOP_WITHIN_MS as i64,
};
/// At its least it still holds what a phone's touch takes to be opened again on the way, some 1.6
/// seconds, and the rest beside that. At its most a gesture may still be twenty seconds long: a view's
/// longest lease is thirty.
const PRESS_MARGIN_RANGE: KeyRange = KeyRange::Integer {
    min: 3_000,
    max: 10_000,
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
// does not name it keeps its revision. Revision 86: the same for its members from `presence_alone_ms`
// on; revision 88: for `press_margin_ms`.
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    presence_alone_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    video_max_lag_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    video_quiet_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    video_lag_window_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    changed_gesture_max_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    picture_keep_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    picture_fine_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    picture_fine_step_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    picture_coarse_step_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    picture_after_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    picture_queue_max: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    picture_stop_within_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    press_margin_ms: Option<Value>,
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
    control_row_of(name, ValueType::DurationMs, range)
}

/// One row of `control`, of `value_type`.
const fn control_row_of(name: &'static str, value_type: ValueType, range: KeyRange) -> KeyRow {
    KeyRow {
        name: KeyName::Exact(name),
        file_path: FilePath::Key,
        value_type,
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
    control_row(CONTROL_REFRESHES_ALONE_MS, ALONE_RANGE),
    control_row(CONTROL_PICTURE_MAX_AGE_MS, PICTURE_MAX_AGE_RANGE),
    control_row(CONTROL_IOS_PICTURE_MAX_AGE_MS, IOS_PICTURE_MAX_AGE_RANGE),
    control_row(CONTROL_PRESENCE_ALONE_MS, ALONE_RANGE),
    control_row(CONTROL_VIDEO_MAX_LAG_MS, VIDEO_LAG_RANGE),
    control_row(CONTROL_VIDEO_QUIET_MS, VIDEO_LAG_RANGE),
    control_row(CONTROL_VIDEO_LAG_WINDOW_MS, VIDEO_LAG_WINDOW_RANGE),
    control_row(CONTROL_CHANGED_GESTURE_MAX_MS, CHANGED_GESTURE_RANGE),
    control_row(CONTROL_PICTURE_KEEP_MS, PICTURE_KEEP_RANGE),
    control_row(CONTROL_PICTURE_FINE_MS, PICTURE_FINE_RANGE),
    control_row(CONTROL_PICTURE_FINE_STEP_MS, PICTURE_FINE_STEP_RANGE),
    control_row(CONTROL_PICTURE_COARSE_STEP_MS, PICTURE_COARSE_STEP_RANGE),
    control_row(CONTROL_PICTURE_AFTER_MS, PICTURE_AFTER_RANGE),
    control_row_of(
        CONTROL_PICTURE_QUEUE_MAX,
        ValueType::Integer,
        PICTURE_QUEUE_RANGE,
    ),
    control_row(CONTROL_PICTURE_STOP_WITHIN_MS, PICTURE_STOP_RANGE),
    control_row(CONTROL_PRESS_MARGIN_MS, PRESS_MARGIN_RANGE),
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
    /// `hold_ms` (`60000..=1800000`, and a lease the scheduler takes).
    pub hold_ms: u64,
    /// `refreshes_alone_ms` (`0..=3600000`).
    pub refreshes_alone_ms: u64,
    /// `picture_max_age_ms` (`500..=30000`).
    pub picture_max_age_ms: u64,
    /// `ios_picture_max_age_ms` (`4000..=60000`).
    pub ios_picture_max_age_ms: u64,
    /// `presence_alone_ms` (`0..=3600000`).
    pub presence_alone_ms: u64,
    /// `video_max_lag_ms` (`200..=30000`).
    pub video_max_lag_ms: u64,
    /// `video_quiet_ms` (`200..=30000`).
    pub video_quiet_ms: u64,
    /// `video_lag_window_ms` (`10000..=3600000`).
    pub video_lag_window_ms: u64,
    /// `changed_gesture_max_ms` (`0..=60000`).
    pub changed_gesture_max_ms: u64,
    /// `picture_keep_ms` (`0..=10000`), `picture_fine_ms` (`0..=3000`), `picture_fine_step_ms`
    /// (`10..=1000`) and `picture_coarse_step_ms` (`20..=2000`), of [`MAX_CONTROL_KEPT_PICTURES`]
    /// frames together at most.
    pub picture_keep_ms: u64,
    pub picture_fine_ms: u64,
    pub picture_fine_step_ms: u64,
    pub picture_coarse_step_ms: u64,
    /// `picture_after_ms` (`0..=5000`).
    pub picture_after_ms: u64,
    /// `picture_queue_max` (`1..=32`).
    pub picture_queue_max: u32,
    /// `picture_stop_within_ms` (`0..=9000`).
    pub picture_stop_within_ms: u64,
    /// `press_margin_ms` (`3000..=10000`).
    pub press_margin_ms: u64,
}

impl LiveViewControlSettings {
    fn parse(value: &dyn Fn(&str) -> Option<FactScalar>) -> Result<Self, ConfigFailure> {
        let ms = |key: &str, range: KeyRange| milliseconds(value, key, range);
        Ok(Self {
            hold_ms: ms(CONTROL_HOLD_MS, HOLD_RANGE)?,
            refreshes_alone_ms: ms(CONTROL_REFRESHES_ALONE_MS, ALONE_RANGE)?,
            picture_max_age_ms: ms(CONTROL_PICTURE_MAX_AGE_MS, PICTURE_MAX_AGE_RANGE)?,
            ios_picture_max_age_ms: ms(CONTROL_IOS_PICTURE_MAX_AGE_MS, IOS_PICTURE_MAX_AGE_RANGE)?,
            presence_alone_ms: ms(CONTROL_PRESENCE_ALONE_MS, ALONE_RANGE)?,
            video_max_lag_ms: ms(CONTROL_VIDEO_MAX_LAG_MS, VIDEO_LAG_RANGE)?,
            video_quiet_ms: ms(CONTROL_VIDEO_QUIET_MS, VIDEO_LAG_RANGE)?,
            video_lag_window_ms: ms(CONTROL_VIDEO_LAG_WINDOW_MS, VIDEO_LAG_WINDOW_RANGE)?,
            changed_gesture_max_ms: ms(CONTROL_CHANGED_GESTURE_MAX_MS, CHANGED_GESTURE_RANGE)?,
            picture_keep_ms: ms(CONTROL_PICTURE_KEEP_MS, PICTURE_KEEP_RANGE)?,
            picture_fine_ms: ms(CONTROL_PICTURE_FINE_MS, PICTURE_FINE_RANGE)?,
            picture_fine_step_ms: ms(CONTROL_PICTURE_FINE_STEP_MS, PICTURE_FINE_STEP_RANGE)?,
            picture_coarse_step_ms: ms(CONTROL_PICTURE_COARSE_STEP_MS, PICTURE_COARSE_STEP_RANGE)?,
            picture_after_ms: ms(CONTROL_PICTURE_AFTER_MS, PICTURE_AFTER_RANGE)?,
            picture_queue_max: integer(value, CONTROL_PICTURE_QUEUE_MAX, PICTURE_QUEUE_RANGE)?,
            picture_stop_within_ms: ms(CONTROL_PICTURE_STOP_WITHIN_MS, PICTURE_STOP_RANGE)?,
            press_margin_ms: ms(CONTROL_PRESS_MARGIN_MS, PRESS_MARGIN_RANGE)?,
        })
    }

    /// The most frames a window keeps at once: one in each step of both spans, and the newest, the one
    /// that fell into no step yet and the one a press on its way still holds.
    fn kept_pictures(&self) -> u64 {
        let fine_ms = self.picture_fine_ms.min(self.picture_keep_ms);
        let coarse_ms = self.picture_keep_ms - fine_ms;
        fine_ms.div_ceil(self.picture_fine_step_ms)
            + coarse_ms.div_ceil(self.picture_coarse_step_ms)
            + 3
    }

    /// The hold is a lease the scheduler takes, by the facts in `context`: above its heartbeat bound
    /// and within the longest renewal, as the recovery ladder's claim is. And a window keeps no more
    /// frames than [`MAX_CONTROL_KEPT_PICTURES`].
    pub(crate) fn check(&self, context: &CheckContext) -> Result<(), ConfigFailure> {
        let heartbeat_ms = context.maximum_client_heartbeat_interval_ms;
        let longest_ms =
            ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS.saturating_add(heartbeat_ms);
        let refused = |key| {
            Err(ConfigFailure::invalid_value(
                key,
                ConfigValueProblem::SectionCheck,
            ))
        };
        if self.hold_ms <= heartbeat_ms || self.hold_ms > longest_ms {
            refused(CONTROL_HOLD_MS)
        } else if self.kept_pictures() > MAX_CONTROL_KEPT_PICTURES {
            refused(CONTROL_PICTURE_KEEP_MS)
        } else {
            Ok(())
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

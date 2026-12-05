// SPDX-License-Identifier: AGPL-3.0-only

//! The answers of the closed set and the requests of the session (the coordinator's rulings of
//! 12-06, 4, 10 and 19). Only the members and the words the module's usage guide names are read,
//! and of those only the ones whose form it shows; every other member is left unread. An answer is
//! unreadable ([`InputBridgeUnreadable`], its cause named) when a member read is missing or of
//! another form, when a word is not one the guide names, when a hello names another protocol than
//! `inputbridge/1`, when an answer's `id` is not its request's, or when an answer says it failed:
//! the guide names no failing answer's shape, so none is guessed until the samples of the phones
//! come. No command of the set answers a touch receipt, so none is read here.
//!
//! A status command's answer is its output before the exit marker, one JSON object, from a command
//! whose own exit status is 0. A session's hello and answers are one line each.

use super::command::INPUTBRIDGE_EXIT_MARKER;
use serde_json::{Map, Value, json};

/// The one protocol a session's hello may name.
pub const INPUTBRIDGE_PROTOCOL: &str = "inputbridge/1";
/// The status of a touch the module dispatched.
const DISPATCH_FINISHED: &str = "NATIVE_DISPATCH_FINISHED";

/// Why an answer cannot be read as the guide describes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeUnreadable {
    /// The output holds no exit marker, or one not followed by a whole number alone.
    ExitUnreadable,
    /// The command's own exit status is not 0: the guide names no failing status answer.
    ExitNotZero { exit: i32 },
    /// Not one JSON object.
    NotJson,
    /// A member the answer is read by is absent.
    MemberMissing { member: &'static str },
    /// A member the answer is read by has another form, or a number out of range.
    MemberInvalid { member: &'static str },
    /// A member's word is not one the guide names.
    WordUnknown { member: &'static str },
    /// The session's first line is not a hello.
    NotHello,
    /// The hello names another protocol than `inputbridge/1`.
    ProtocolUnknown,
    /// The answer's `id` is not its request's.
    IdMismatch,
    /// The answer says it failed (`ok` is not true): the guide names no failing answer's shape.
    FailureShapeUnknown,
    /// A bind's answer names another package than its request's.
    PackageMismatch,
    /// Output beside the answer that the guide does not describe.
    OutputUnexpected,
}

/// The output of a shell command of the set before its exit marker, and the device command's own
/// exit status read from the marker: the last marker of the output, followed by a whole number and
/// nothing else but white space.
pub fn split_inputbridge_exit(output: &[u8]) -> Result<(&[u8], i32), InputBridgeUnreadable> {
    let marker = INPUTBRIDGE_EXIT_MARKER.as_bytes();
    let at = output
        .windows(marker.len())
        .rposition(|window| window == marker)
        .ok_or(InputBridgeUnreadable::ExitUnreadable)?;
    let digits = output[at + marker.len()..].trim_ascii_end();
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return Err(InputBridgeUnreadable::ExitUnreadable);
    }
    let exit = std::str::from_utf8(digits)
        .ok()
        .and_then(|digits| digits.parse::<i32>().ok())
        .ok_or(InputBridgeUnreadable::ExitUnreadable)?;
    Ok((&output[..at], exit))
}

/// One JSON object.
fn object_of(bytes: &[u8]) -> Result<Map<String, Value>, InputBridgeUnreadable> {
    match serde_json::from_slice::<Value>(bytes) {
        Ok(Value::Object(object)) => Ok(object),
        _ => Err(InputBridgeUnreadable::NotJson),
    }
}

/// The JSON object a status command answered, from a command whose exit status is 0.
fn status_object(output: &[u8]) -> Result<Map<String, Value>, InputBridgeUnreadable> {
    let (body, exit) = split_inputbridge_exit(output)?;
    if exit != 0 {
        return Err(InputBridgeUnreadable::ExitNotZero { exit });
    }
    object_of(body)
}

fn present<'a>(
    object: &'a Map<String, Value>,
    member: &'static str,
) -> Result<&'a Value, InputBridgeUnreadable> {
    object
        .get(member)
        .ok_or(InputBridgeUnreadable::MemberMissing { member })
}

fn flag(object: &Map<String, Value>, member: &'static str) -> Result<bool, InputBridgeUnreadable> {
    present(object, member)?
        .as_bool()
        .ok_or(InputBridgeUnreadable::MemberInvalid { member })
}

fn text<'a>(
    object: &'a Map<String, Value>,
    member: &'static str,
) -> Result<&'a str, InputBridgeUnreadable> {
    present(object, member)?
        .as_str()
        .ok_or(InputBridgeUnreadable::MemberInvalid { member })
}

fn whole(object: &Map<String, Value>, member: &'static str) -> Result<u64, InputBridgeUnreadable> {
    present(object, member)?
        .as_u64()
        .ok_or(InputBridgeUnreadable::MemberInvalid { member })
}

/// A whole number that fits 32 bits.
fn whole_u32(
    object: &Map<String, Value>,
    member: &'static str,
) -> Result<u32, InputBridgeUnreadable> {
    u32::try_from(whole(object, member)?)
        .map_err(|_| InputBridgeUnreadable::MemberInvalid { member })
}

/// A width or a height: a positive whole number.
fn dimension(
    object: &Map<String, Value>,
    member: &'static str,
) -> Result<u32, InputBridgeUnreadable> {
    let value = whole_u32(object, member)?;
    if value == 0 {
        return Err(InputBridgeUnreadable::MemberInvalid { member });
    }
    Ok(value)
}

/// The word of `member` among `known`, the guide's spellings.
fn word<T: Copy>(
    object: &Map<String, Value>,
    member: &'static str,
    known: &[(&str, T)],
) -> Result<T, InputBridgeUnreadable> {
    let spelled = text(object, member)?;
    known
        .iter()
        .find(|(spelling, _)| *spelling == spelled)
        .map(|(_, word)| *word)
        .ok_or(InputBridgeUnreadable::WordUnknown { member })
}

/// The policy's state, as `inputbridge-policy status` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgePolicyState {
    /// `ACTIVE`.
    Active,
    /// `OFF`: the state a policy disabled or recovered returns to.
    Off,
}

/// `inputbridge-policy status`: its `state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgePolicyStatus {
    pub state: InputBridgePolicyState,
}

/// The policy status `output` answered.
pub fn read_inputbridge_policy_status(
    output: &[u8],
) -> Result<InputBridgePolicyStatus, InputBridgeUnreadable> {
    let object = status_object(output)?;
    Ok(InputBridgePolicyStatus {
        state: word(
            &object,
            "state",
            &[
                ("ACTIVE", InputBridgePolicyState::Active),
                ("OFF", InputBridgePolicyState::Off),
            ],
        )?,
    })
}

/// The controlled root's state, as `inputbridge-ctl adb-root status` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeAdbRootState {
    /// `OFF`: the baseline.
    Off,
    /// `ACTIVE`: not returned to its baseline.
    Active,
}

/// `inputbridge-ctl adb-root status`: its `status`, `enabled` and `unscoped_shell_root_granted`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeAdbRootStatus {
    pub status: InputBridgeAdbRootState,
    pub enabled: bool,
    pub unscoped_shell_root_granted: bool,
}

/// The adb-root status `output` answered.
pub fn read_inputbridge_adb_root_status(
    output: &[u8],
) -> Result<InputBridgeAdbRootStatus, InputBridgeUnreadable> {
    let object = status_object(output)?;
    Ok(InputBridgeAdbRootStatus {
        status: word(
            &object,
            "status",
            &[
                ("OFF", InputBridgeAdbRootState::Off),
                ("ACTIVE", InputBridgeAdbRootState::Active),
            ],
        )?,
        enabled: flag(&object, "enabled")?,
        unscoped_shell_root_granted: flag(&object, "unscoped_shell_root_granted")?,
    })
}

/// The touch channel's status, as `inputbridge-ctl touch status` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeTouchState {
    /// `OK`.
    Ok,
}

/// `inputbridge-ctl touch status`: its `status`, `l4_quarantined` and `display_calibrated`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeTouchStatus {
    pub status: InputBridgeTouchState,
    pub l4_quarantined: bool,
    pub display_calibrated: bool,
}

/// The touch status `output` answered.
pub fn read_inputbridge_touch_status(
    output: &[u8],
) -> Result<InputBridgeTouchStatus, InputBridgeUnreadable> {
    let object = status_object(output)?;
    Ok(InputBridgeTouchStatus {
        status: word(&object, "status", &[("OK", InputBridgeTouchState::Ok)])?,
        l4_quarantined: flag(&object, "l4_quarantined")?,
        display_calibrated: flag(&object, "display_calibrated")?,
    })
}

/// The main display's picture channel, as `display-stream --status` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeDisplayState {
    /// `DISPLAY_ZERO_READY`.
    DisplayZeroReady,
}

/// `inputbridge-ctl display-stream --status`: its `status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeDisplayStatus {
    pub status: InputBridgeDisplayState,
}

/// The display status `output` answered.
pub fn read_inputbridge_display_status(
    output: &[u8],
) -> Result<InputBridgeDisplayStatus, InputBridgeUnreadable> {
    let object = status_object(output)?;
    Ok(InputBridgeDisplayStatus {
        status: word(
            &object,
            "status",
            &[(
                "DISPLAY_ZERO_READY",
                InputBridgeDisplayState::DisplayZeroReady,
            )],
        )?,
    })
}

/// A session's hello: whether input is available, the most contacts, the idle time that ends it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeHello {
    pub input_available: bool,
    pub max_pointers: u32,
    pub idle_timeout_ms: u64,
}

/// The hello `line` holds: `type` `hello`, `protocol` `inputbridge/1`, `input_available`,
/// `max_pointers` and `idle_timeout_ms`.
pub fn read_inputbridge_hello(line: &[u8]) -> Result<InputBridgeHello, InputBridgeUnreadable> {
    let object = object_of(line)?;
    if text(&object, "type")? != "hello" {
        return Err(InputBridgeUnreadable::NotHello);
    }
    if text(&object, "protocol")? != INPUTBRIDGE_PROTOCOL {
        return Err(InputBridgeUnreadable::ProtocolUnknown);
    }
    Ok(InputBridgeHello {
        input_available: flag(&object, "input_available")?,
        max_pointers: whole_u32(&object, "max_pointers")?,
        idle_timeout_ms: whole(&object, "idle_timeout_ms")?,
    })
}

/// A request's `id`: 1 to 96 printable ASCII characters, unique within its session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputBridgeRequestId(String);

impl InputBridgeRequestId {
    /// The longest `id`, in characters.
    pub const LONGEST: usize = 96;

    /// `text` as an `id`, if it is one.
    pub fn new(text: impl Into<String>) -> Option<Self> {
        let text = text.into();
        let fits = !text.is_empty()
            && text.len() <= Self::LONGEST
            && text.bytes().all(|byte| byte.is_ascii_graphic());
        fits.then_some(Self(text))
    }

    /// The `id` of a session's `number`-th request: `r<number>`.
    pub fn numbered(number: u64) -> Self {
        Self(format!("r{number}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A contact's slot, 0 to 9.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeSlot(u8);

impl InputBridgeSlot {
    /// The highest slot.
    pub const LAST: u8 = 9;

    pub const fn new(number: u8) -> Option<Self> {
        if number <= Self::LAST {
            Some(Self(number))
        } else {
            None
        }
    }

    pub const fn number(self) -> u8 {
        self.0
    }
}

/// One contact of an event: its slot, its point in the screen's logical pixels and its pressure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgePoint {
    slot: InputBridgeSlot,
    x: u32,
    y: u32,
    pressure: u16,
}

impl InputBridgePoint {
    /// The highest pressure.
    pub const MOST_PRESSURE: u16 = 1024;

    /// The contact `slot` at `(x, y)` pressing with `pressure`, if it is at most the highest.
    pub const fn new(slot: InputBridgeSlot, x: u32, y: u32, pressure: u16) -> Option<Self> {
        if pressure <= Self::MOST_PRESSURE {
            Some(Self {
                slot,
                x,
                y,
                pressure,
            })
        } else {
            None
        }
    }

    /// A contact down: the pressure 1.
    pub const fn pressed(slot: InputBridgeSlot, x: u32, y: u32) -> Self {
        Self {
            slot,
            x,
            y,
            pressure: 1,
        }
    }

    /// A contact being lifted: the pressure 0.
    pub const fn lifted(slot: InputBridgeSlot, x: u32, y: u32) -> Self {
        Self {
            slot,
            x,
            y,
            pressure: 0,
        }
    }

    fn json(&self) -> Value {
        json!({"id": self.slot.number(), "x": self.x, "y": self.y, "pressure": self.pressure})
    }
}

/// Every contact of an event, in their fixed order: 1 to 10, each slot once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputBridgePoints(Vec<InputBridgePoint>);

impl InputBridgePoints {
    /// The most contacts of one event.
    pub const MOST: usize = 10;

    pub fn new(points: Vec<InputBridgePoint>) -> Option<Self> {
        let distinct = points.iter().enumerate().all(|(index, point)| {
            points[..index]
                .iter()
                .all(|earlier| earlier.slot != point.slot)
        });
        let fits = !points.is_empty() && points.len() <= Self::MOST && distinct;
        fits.then_some(Self(points))
    }

    fn json(&self) -> Value {
        Value::Array(self.0.iter().map(InputBridgePoint::json).collect())
    }
}

/// A request of the session: the guide's `cmd`s and their members.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputBridgeRequest {
    Status,
    Capabilities,
    Bind {
        package: String,
    },
    Down {
        pointer: InputBridgeSlot,
        points: InputBridgePoints,
    },
    Move {
        points: InputBridgePoints,
    },
    Up {
        pointer: InputBridgeSlot,
        points: InputBridgePoints,
    },
    Cancel {
        points: InputBridgePoints,
    },
}

impl InputBridgeRequest {
    /// Its `cmd`.
    pub const fn cmd(&self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Capabilities => "capabilities",
            Self::Bind { .. } => "bind",
            Self::Down { .. } => "down",
            Self::Move { .. } => "move",
            Self::Up { .. } => "up",
            Self::Cancel { .. } => "cancel",
        }
    }

    /// Its line under `id`, without the line feed: `id`, `cmd`, then its members, in the guide's
    /// order. No optional member is sent: the device's own clock times every event.
    pub fn line(&self, id: &InputBridgeRequestId) -> String {
        let (id, cmd) = (id.as_str(), self.cmd());
        let line = match self {
            Self::Status | Self::Capabilities => json!({"id": id, "cmd": cmd}),
            Self::Bind { package } => json!({"id": id, "cmd": cmd, "package": package}),
            Self::Down { pointer, points } | Self::Up { pointer, points } => json!({
                "id": id,
                "cmd": cmd,
                "pointer": pointer.number(),
                "points": points.json(),
            }),
            Self::Move { points } | Self::Cancel { points } => {
                json!({"id": id, "cmd": cmd, "points": points.json()})
            }
        };
        line.to_string()
    }
}

/// A session's answer read as the success the guide describes for its request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeReply {
    /// `status`: whether input is available.
    Status { input_available: bool },
    /// `capabilities`: the screen's width and height.
    Capabilities { width: u32, height: u32 },
    /// `bind`: the application bound, its screen's width and height.
    Bound { width: u32, height: u32 },
    /// `down`, `move`, `up` and `cancel`: dispatched, with the contacts still down.
    Dispatched { active_pointer_count: u32 },
}

/// The answer `line` to the request `request` sent under `id`: its `id`, `ok` true, then the
/// members the guide names for that request.
pub fn read_inputbridge_reply(
    line: &[u8],
    id: &InputBridgeRequestId,
    request: &InputBridgeRequest,
) -> Result<InputBridgeReply, InputBridgeUnreadable> {
    let object = object_of(line)?;
    if text(&object, "id")? != id.as_str() {
        return Err(InputBridgeUnreadable::IdMismatch);
    }
    if !flag(&object, "ok")? {
        return Err(InputBridgeUnreadable::FailureShapeUnknown);
    }
    match request {
        InputBridgeRequest::Status => Ok(InputBridgeReply::Status {
            input_available: flag(&object, "input_available")?,
        }),
        InputBridgeRequest::Capabilities => Ok(InputBridgeReply::Capabilities {
            width: dimension(&object, "width")?,
            height: dimension(&object, "height")?,
        }),
        InputBridgeRequest::Bind { package } => {
            if text(&object, "bound_package")? != package.as_str() {
                return Err(InputBridgeUnreadable::PackageMismatch);
            }
            Ok(InputBridgeReply::Bound {
                width: dimension(&object, "width")?,
                height: dimension(&object, "height")?,
            })
        }
        InputBridgeRequest::Down { .. }
        | InputBridgeRequest::Move { .. }
        | InputBridgeRequest::Up { .. }
        | InputBridgeRequest::Cancel { .. } => {
            if text(&object, "status")? != DISPATCH_FINISHED {
                return Err(InputBridgeUnreadable::WordUnknown { member: "status" });
            }
            Ok(InputBridgeReply::Dispatched {
                active_pointer_count: whole_u32(&object, "active_pointer_count")?,
            })
        }
    }
}

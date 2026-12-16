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
//!
//! Workflow #437 InputBridge S1a (the coordinator's rulings of 12-06, 10, 23, 27 and 29), from the
//! samples of the phones: a failing answer is one line `{"ok":false,"level","code","error","id"}`,
//! read by its `code` alone ([`InputBridgeFailure`]): `REQUEST_FAILED`, `REJECTED_L3` or
//! `CANCELLED`, any other word unreadable; a cancellation keeps the word after `L1_CANCELLED: ` in
//! its `error` when it is one the samples or the guide name. Neither the `error` text nor the
//! `level` is kept anywhere. A bind's answer reads its `rotation` too ([`InputBridgeBound`]). The
//! open's self-check reads the policy's, the controlled root's and the touch channel's answers
//! ([`read_inputbridge_policy_check`], [`read_inputbridge_adb_root_check`],
//! [`read_inputbridge_touch_check`]). S0's readers ([`read_inputbridge_reply`] and the status
//! readers that read no `schema`) read as they did; S1a's gesture and self-check read through the
//! readers of S1a.
//!
//! Workflow #515 ACIPB-T4 (the owner's ruling: whether this backend is used is its handshake's
//! alone): the self-check's readers read an answer whatever its `schema`, and say whether it is the
//! one they were written for (the controlled root's and the touch channel's the one name each phone
//! answered, the policy's the ending of its name and its version, its prefix the device module's
//! own); they read its `ok` and its `clean` when it has them as booleans, and the quarantine it says
//! in so many words apart from its other members, so that an answer whose other members cannot be
//! read still says it ([`InputBridgeStatusRead`]). The policy's state `FAILED_QUARANTINED` is a word
//! of S0's reader too. Members not read, records of past errors among them, change nothing.

use super::command::INPUTBRIDGE_EXIT_MARKER;
use serde_json::{Map, Value, json};

/// The one protocol a session's hello may name.
pub const INPUTBRIDGE_PROTOCOL: &str = "inputbridge/1";
/// The status of a touch the module dispatched.
const DISPATCH_FINISHED: &str = "NATIVE_DISPATCH_FINISHED";
/// Workflow #437 InputBridge S1a: how the `schema` of `inputbridge-policy status` ends (the
/// coordinator's rulings of 12-06, 29, and his ruling on PR 2094). What comes before it is the
/// device module's own prefix, which the Runtime does not read. Workflow #515 ACIPB-T4: another
/// ending (another name, another version) is read all the same, and said to be another.
pub const INPUTBRIDGE_POLICY_SCHEMA_ENDING: &str = "ordinary-policy-status/2";
/// S1a: the `schema` of `inputbridge-ctl adb-root status`. ACIPB-T4: another is read all the same,
/// and said to be another.
pub const INPUTBRIDGE_ADB_ROOT_SCHEMA: &str = "inputbridge-adb-root-status/1";
/// S1a: the `schema` of `inputbridge-ctl touch status`. ACIPB-T4: another is read all the same, and
/// said to be another.
pub const INPUTBRIDGE_TOUCH_SCHEMA: &str = "inputbridge-touch-status/2";
/// S1a: what a cancelled answer's `error` holds before the word of its cancellation.
const CANCELLED_PREFIX: &str = "L1_CANCELLED: ";
/// S1a: the highest rotation a bind answers (0 to 3).
const LAST_ROTATION: u8 = 3;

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
    /// Workflow #515 ACIPB-T4: `FAILED_QUARANTINED`: the policy says it is quarantined.
    FailedQuarantined,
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
    policy_of(&status_object(output)?)
}

/// Workflow #515 ACIPB-T4: a quarantine a status answer of the open's self-check says in so many
/// words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeQuarantine {
    /// The policy's `state` is `FAILED_QUARANTINED`.
    Policy,
    /// The touch channel's `l4_quarantined` is true: the kernel's injector.
    Kernel,
    /// The touch channel's `broker_quarantined` is true.
    Broker,
}

/// ACIPB-T4: a status answer as the open's self-check reads it, once its exit marker, its exit
/// status 0 and its one JSON object were read: the members it is judged by, or why they cannot be
/// read; the quarantine it says in so many words, read apart from them; whether its `schema` is the
/// one these readers were written for (it is read all the same); and its `ok` and its `clean` when
/// it has them as booleans (`None` otherwise). Every other member is left unread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeStatusRead<T> {
    pub reading: Result<T, InputBridgeUnreadable>,
    pub quarantined: Option<InputBridgeQuarantine>,
    pub schema_known: bool,
    pub ok: Option<bool>,
    pub clean: Option<bool>,
}

/// ACIPB-T4: `object` as the self-check reads it, its members read as `reading`.
fn status_read<T>(
    object: &Map<String, Value>,
    reading: Result<T, InputBridgeUnreadable>,
    quarantined: Option<InputBridgeQuarantine>,
    schema_known: bool,
) -> InputBridgeStatusRead<T> {
    InputBridgeStatusRead {
        reading,
        quarantined,
        schema_known,
        ok: object.get("ok").and_then(Value::as_bool),
        clean: object.get("clean").and_then(Value::as_bool),
    }
}

/// ACIPB-T4: `object`'s `schema`, when it is text.
fn schema_of(object: &Map<String, Value>) -> Option<&str> {
    object.get("schema").and_then(Value::as_str)
}

/// ACIPB-T4: whether `object`'s `member` is the boolean true.
fn said_true(object: &Map<String, Value>, member: &str) -> bool {
    matches!(object.get(member), Some(Value::Bool(true)))
}

/// Workflow #437 InputBridge S1a: the policy status `output` answered, as the open's self-check
/// reads it. ACIPB-T4: its `schema` is known when it ends with
/// [`INPUTBRIDGE_POLICY_SCHEMA_ENDING`]; `FAILED_QUARANTINED` is its quarantine.
pub fn read_inputbridge_policy_check(
    output: &[u8],
) -> Result<InputBridgeStatusRead<InputBridgePolicyStatus>, InputBridgeUnreadable> {
    let object = status_object(output)?;
    let reading = policy_of(&object);
    let quarantined = matches!(
        reading,
        Ok(InputBridgePolicyStatus {
            state: InputBridgePolicyState::FailedQuarantined
        })
    )
    .then_some(InputBridgeQuarantine::Policy);
    let schema_known =
        schema_of(&object).is_some_and(|schema| schema.ends_with(INPUTBRIDGE_POLICY_SCHEMA_ENDING));
    Ok(status_read(&object, reading, quarantined, schema_known))
}

fn policy_of(
    object: &Map<String, Value>,
) -> Result<InputBridgePolicyStatus, InputBridgeUnreadable> {
    Ok(InputBridgePolicyStatus {
        state: word(
            object,
            "state",
            &[
                ("ACTIVE", InputBridgePolicyState::Active),
                ("OFF", InputBridgePolicyState::Off),
                (
                    "FAILED_QUARANTINED",
                    InputBridgePolicyState::FailedQuarantined,
                ),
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
    adb_root_of(&status_object(output)?)
}

/// Workflow #437 InputBridge S1a: the adb-root status `output` answered, as the open's self-check
/// reads it. ACIPB-T4: its `schema` is known when it is [`INPUTBRIDGE_ADB_ROOT_SCHEMA`]; it says no
/// quarantine.
pub fn read_inputbridge_adb_root_check(
    output: &[u8],
) -> Result<InputBridgeStatusRead<InputBridgeAdbRootStatus>, InputBridgeUnreadable> {
    let object = status_object(output)?;
    let schema_known = schema_of(&object) == Some(INPUTBRIDGE_ADB_ROOT_SCHEMA);
    Ok(status_read(
        &object,
        adb_root_of(&object),
        None,
        schema_known,
    ))
}

fn adb_root_of(
    object: &Map<String, Value>,
) -> Result<InputBridgeAdbRootStatus, InputBridgeUnreadable> {
    Ok(InputBridgeAdbRootStatus {
        status: word(
            object,
            "status",
            &[
                ("OFF", InputBridgeAdbRootState::Off),
                ("ACTIVE", InputBridgeAdbRootState::Active),
            ],
        )?,
        enabled: flag(object, "enabled")?,
        unscoped_shell_root_granted: flag(object, "unscoped_shell_root_granted")?,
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
    touch_of(&status_object(output)?)
}

fn touch_of(object: &Map<String, Value>) -> Result<InputBridgeTouchStatus, InputBridgeUnreadable> {
    Ok(InputBridgeTouchStatus {
        status: word(object, "status", &[("OK", InputBridgeTouchState::Ok)])?,
        l4_quarantined: flag(object, "l4_quarantined")?,
        display_calibrated: flag(object, "display_calibrated")?,
    })
}

/// Workflow #437 InputBridge S1a: `inputbridge-ctl touch status` as the open's self-check reads it
/// (the coordinator's rulings of 12-06, 29): S0's members, and `broker_quarantined`, `bound` and
/// `suspended`. Workflow #515 ACIPB-T4: `bound` and `suspended`, which nothing judges, when they
/// are booleans (`None` otherwise).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeTouchCheck {
    pub status: InputBridgeTouchStatus,
    pub broker_quarantined: bool,
    pub bound: Option<bool>,
    pub suspended: Option<bool>,
}

/// S1a: the touch status `output` answered, as the open's self-check reads it. ACIPB-T4: its
/// `schema` is known when it is [`INPUTBRIDGE_TOUCH_SCHEMA`]; `l4_quarantined` true, else
/// `broker_quarantined` true, is its quarantine, whatever its other members.
pub fn read_inputbridge_touch_check(
    output: &[u8],
) -> Result<InputBridgeStatusRead<InputBridgeTouchCheck>, InputBridgeUnreadable> {
    let object = status_object(output)?;
    let quarantined = if said_true(&object, "l4_quarantined") {
        Some(InputBridgeQuarantine::Kernel)
    } else if said_true(&object, "broker_quarantined") {
        Some(InputBridgeQuarantine::Broker)
    } else {
        None
    };
    let schema_known = schema_of(&object) == Some(INPUTBRIDGE_TOUCH_SCHEMA);
    Ok(status_read(
        &object,
        touch_check_of(&object),
        quarantined,
        schema_known,
    ))
}

fn touch_check_of(
    object: &Map<String, Value>,
) -> Result<InputBridgeTouchCheck, InputBridgeUnreadable> {
    Ok(InputBridgeTouchCheck {
        status: touch_of(object)?,
        broker_quarantined: flag(object, "broker_quarantined")?,
        bound: object.get("bound").and_then(Value::as_bool),
        suspended: object.get("suspended").and_then(Value::as_bool),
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
    /// Workflow #437 InputBridge S1a: slot 0, the one contact of every gesture the Runtime makes
    /// (the coordinator's rulings of 12-06, 28).
    pub const FIRST: Self = Self(0);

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

    /// Workflow #437 InputBridge S1a: the one contact `point`.
    pub fn one(point: InputBridgePoint) -> Self {
        Self(vec![point])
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
    let (object, ok) = answer_of(line, id)?;
    if !ok {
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
        | InputBridgeRequest::Cancel { .. } => Ok(InputBridgeReply::Dispatched {
            active_pointer_count: dispatched_of(&object)?.active_pointer_count,
        }),
    }
}

/// The JSON object of a session's answer `line` to the request sent under `id`, its `id` checked,
/// and whether its `ok` is true.
fn answer_of(
    line: &[u8],
    id: &InputBridgeRequestId,
) -> Result<(Map<String, Value>, bool), InputBridgeUnreadable> {
    let object = object_of(line)?;
    if text(&object, "id")? != id.as_str() {
        return Err(InputBridgeUnreadable::IdMismatch);
    }
    let ok = flag(&object, "ok")?;
    Ok((object, ok))
}

/// A touch dispatched: its `status` `NATIVE_DISPATCH_FINISHED` and its `active_pointer_count`.
fn dispatched_of(
    object: &Map<String, Value>,
) -> Result<InputBridgeDispatch, InputBridgeUnreadable> {
    if text(object, "status")? != DISPATCH_FINISHED {
        return Err(InputBridgeUnreadable::WordUnknown { member: "status" });
    }
    Ok(InputBridgeDispatch {
        active_pointer_count: whole_u32(object, "active_pointer_count")?,
    })
}

/// Workflow #437 InputBridge S1a: the word a failing answer's `code` holds (the coordinator's
/// rulings of 12-06, 23); any other word is unreadable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeFailureWord {
    /// `REQUEST_FAILED`: the request failed (a bind of a package not in front).
    RequestFailed,
    /// `REJECTED_L3`: the request's arguments were refused at the front (a point outside the
    /// screen).
    RejectedL3,
    /// `CANCELLED`: the gesture was cancelled (its application lost its focus, the screen turned
    /// or its touch mapper slept).
    Cancelled,
}

impl InputBridgeFailureWord {
    /// Every word, in declaration order.
    pub const ALL: [Self; 3] = [Self::RequestFailed, Self::RejectedL3, Self::Cancelled];

    /// The module's own spelling.
    pub const fn spelling(self) -> &'static str {
        match self {
            Self::RequestFailed => "REQUEST_FAILED",
            Self::RejectedL3 => "REJECTED_L3",
            Self::Cancelled => "CANCELLED",
        }
    }

    /// The word spelled `spelled`, if it is one.
    pub fn of(spelled: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|word| word.spelling() == spelled)
    }
}

/// S1a: the word of a cancellation, after `L1_CANCELLED: ` in a cancelled answer's `error`: the
/// samples' two and the one the guide names beside them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeCancelWord {
    /// `FOCUS_CHANGED`: the application lost its focus.
    FocusChanged,
    /// `LAYOUT_CHANGED`: the screen turned.
    LayoutChanged,
    /// `TOUCH_MAPPER_DORMANT`: the phone's touch mapper sleeps (its screen is off).
    TouchMapperDormant,
}

impl InputBridgeCancelWord {
    /// Every word, in declaration order.
    pub const ALL: [Self; 3] = [
        Self::FocusChanged,
        Self::LayoutChanged,
        Self::TouchMapperDormant,
    ];

    /// The module's own spelling.
    pub const fn spelling(self) -> &'static str {
        match self {
            Self::FocusChanged => "FOCUS_CHANGED",
            Self::LayoutChanged => "LAYOUT_CHANGED",
            Self::TouchMapperDormant => "TOUCH_MAPPER_DORMANT",
        }
    }

    /// The word spelled `spelled`, if it is one.
    pub fn of(spelled: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|word| word.spelling() == spelled)
    }
}

/// S1a: a failing answer as read: the word of its `code` and, for a cancellation, the word of
/// its cancellation when its `error` names one of them (`None` otherwise: only `CANCELLED` is
/// kept). Nothing else of the answer is: not its `error` text, not its `level`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeFailure {
    pub word: InputBridgeFailureWord,
    pub cancelled_by: Option<InputBridgeCancelWord>,
}

/// S1a: a touch the module dispatched, with the contacts it says are still down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeDispatch {
    pub active_pointer_count: u32,
}

/// S1a: a bind's success: the bound application's screen in logical pixels, its width and height,
/// and its rotation, 0 to 3 (the coordinator's rulings of 12-06, 27).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeBound {
    pub width: u32,
    pub height: u32,
    pub rotation: u8,
}

/// S1a: what a session's answer to one of a gesture's requests says: done as the samples show
/// it, or failed with words the Runtime knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeAnswer<T> {
    Done(T),
    Failed(InputBridgeFailure),
}

/// S1a: the failing answer `object` holds. One without a `code` that is text is not of the
/// samples' shape ([`InputBridgeUnreadable::FailureShapeUnknown`]); a `code` of another word is
/// unreadable.
fn failure_of(object: &Map<String, Value>) -> Result<InputBridgeFailure, InputBridgeUnreadable> {
    let Some(spelled) = object.get("code").and_then(Value::as_str) else {
        return Err(InputBridgeUnreadable::FailureShapeUnknown);
    };
    let word = InputBridgeFailureWord::of(spelled)
        .ok_or(InputBridgeUnreadable::WordUnknown { member: "code" })?;
    let cancelled_by = match word {
        InputBridgeFailureWord::Cancelled => object
            .get("error")
            .and_then(Value::as_str)
            .and_then(|error| error.strip_prefix(CANCELLED_PREFIX))
            .and_then(InputBridgeCancelWord::of),
        InputBridgeFailureWord::RequestFailed | InputBridgeFailureWord::RejectedL3 => None,
    };
    Ok(InputBridgeFailure { word, cancelled_by })
}

/// S1a: the answer `line` to the bind of `package` sent under `id`: its `id`, then the failure it
/// names or the success the samples show: `bound_package` the request's, a positive `width` and
/// `height`, and `rotation` 0 to 3.
pub fn read_inputbridge_bind_answer(
    line: &[u8],
    id: &InputBridgeRequestId,
    package: &str,
) -> Result<InputBridgeAnswer<InputBridgeBound>, InputBridgeUnreadable> {
    let (object, ok) = answer_of(line, id)?;
    if !ok {
        return failure_of(&object).map(InputBridgeAnswer::Failed);
    }
    if text(&object, "bound_package")? != package {
        return Err(InputBridgeUnreadable::PackageMismatch);
    }
    let width = dimension(&object, "width")?;
    let height = dimension(&object, "height")?;
    let rotation = u8::try_from(whole(&object, "rotation")?)
        .ok()
        .filter(|rotation| *rotation <= LAST_ROTATION)
        .ok_or(InputBridgeUnreadable::MemberInvalid { member: "rotation" })?;
    Ok(InputBridgeAnswer::Done(InputBridgeBound {
        width,
        height,
        rotation,
    }))
}

/// S1a: the answer `line` to a down, a move or an up sent under `id`: its `id`, then the failure
/// it names or the dispatch the samples show.
pub fn read_inputbridge_touch_answer(
    line: &[u8],
    id: &InputBridgeRequestId,
) -> Result<InputBridgeAnswer<InputBridgeDispatch>, InputBridgeUnreadable> {
    let (object, ok) = answer_of(line, id)?;
    if ok {
        dispatched_of(&object).map(InputBridgeAnswer::Done)
    } else {
        failure_of(&object).map(InputBridgeAnswer::Failed)
    }
}

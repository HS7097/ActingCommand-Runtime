// SPDX-License-Identifier: AGPL-3.0-only

//! (ACIB-TOUCH) The touches `acib` sends, as pure functions and one runner (board #479): where a
//! pixel of a frame lands in the touchscreen's normalized space ([`normalize`]), what a command
//! line of `tap`, `long-tap`, `swipe` and `drag` asks ([`touch_request`]), the schedule of a
//! gesture's reports ([`Gesture::plan`]), and the runner that sends them through a [`Pad`]
//! ([`perform_with`]), which lifts the contact however the gesture ends; (ACIB-FRONT) and
//! `release`'s clearing alone ([`release_all`]); (ACIB-WAYS) and the ways a touch command may be
//! asked to go about its stream and its clearing ([`Streams`], [`Clearing`], [`StreamWay`]), none
//! of which changes a command line that does not name them. Nothing here reaches the phone:
//! `hid.rs` gives the runner the phone's HID service as its pad, the tests a pad of their own with
//! a clock of their own.

use crate::answer::{CommandName, ErrorKind, Problem};
use crate::args::number;
use serde::Serialize;
use std::time::Duration;

/// The size of the touchscreen's normalized space on each axis: a coordinate is 0 to 65535, 0 at
/// the left or the top and 65535 at the right or the bottom (idevice 0.1.68, `tools/src/hid.rs`
/// 37-39).
const NORMALIZED_SPAN: u64 = 65_536;
/// The largest coordinate of the normalized space.
const NORMALIZED_MOST: u16 = 65_535;
/// The centre of the normalized space, where the clearing lifts the contacts it names.
const NORMALIZED_CENTRE: u16 = 32_768;
/// The contact identity of every touch `acib` presses. With one contact the library's report of
/// `send_multitouch` for identity 2 is byte for byte its single-touch report, whose states 0xC2
/// and 0x02 are identity 2 with and without the touching bits (idevice 0.1.68,
/// `services/core_device/hid.rs` 124-127, 416-420, 450-454).
pub const IDENTITY: u8 = 2;
/// The contact identities the clearing lifts: every one a report holds (`hid.rs` 128-129).
pub const IDENTITIES: [u8; 5] = [0, 1, 2, 3, 4];
/// How long a tap holds its press: the library's own tap (`hid.rs` 1161-1167).
pub const TAP_HOLD_MS: u64 = 50;
/// How often a moving touch reports its place, in milliseconds.
pub const SAMPLE_INTERVAL_MS: u64 = 16;
/// The longest gesture, from its press to its lift, and the longest of each duration a command
/// line names (the Runtime's bound of an input's duration).
pub const MAX_GESTURE_MS: u64 = 60_000;
/// The most points a `drag` goes through: (Workflow #479 IOS-RUN fix round 2) the most the
/// Runtime's path drag sends (`MAX_PATH_DRAG_POINTS`, 32). Nothing in a drag's schedule is sized by
/// its points: each segment's reports follow its time ([`SAMPLE_INTERVAL_MS`]), and the whole
/// gesture stays within [`MAX_GESTURE_MS`].
pub const MAX_DRAG_POINTS: usize = 32;
/// The time kept after a gesture's deadline for its lift.
pub const RELEASE_RESERVE_MS: u64 = 1_000;
/// The time kept after the lift's deadline for stopping the stream.
pub const STOP_RESERVE_MS: u64 = 1_750;
/// The time kept after the stream's stop for the line.
pub const LINE_MARGIN_MS: u64 = 250;
/// The three together: a gesture, and the hold of `stream`, end this long before the command's
/// deadline at the latest.
pub const RESERVE_MS: u64 = RELEASE_RESERVE_MS + STOP_RESERVE_MS + LINE_MARGIN_MS;
/// How long `long-tap` holds when `--hold-ms` does not say.
pub const DEFAULT_LONG_TAP_MS: u64 = 1_000;
/// How long `swipe` moves when `--duration-ms` does not say.
pub const DEFAULT_SWIPE_MS: u64 = 300;
/// How long `stream` holds the stream when `--hold-ms` does not say.
pub const DEFAULT_STREAM_HOLD_MS: u64 = 3_000;
/// (ACIB-WAYS) The most presses `tap --repeat` takes.
pub const MAX_REPEAT: u32 = 20;
/// (ACIB-WAYS) How long from one press of `tap --repeat` to the next when `--every-ms` does not
/// say.
pub const DEFAULT_EVERY_MS: u64 = 700;
/// (ACIB-WAYS) The shortest `--every-ms`: a tap's hold, so that each press is lifted before the
/// next is pressed.
pub const MIN_EVERY_MS: u64 = TAP_HOLD_MS;
/// (ACIB-WAYS) The longest `--every-ms`.
pub const MAX_EVERY_MS: u64 = 60_000;
/// The largest side of a frame `--frame` takes.
const LARGEST_SIDE: u32 = 16_384;

/// The size of a frame, in pixels (`--frame <width>x<height>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FrameSize {
    pub width: u32,
    pub height: u32,
}

impl FrameSize {
    /// `<width>x<height>`, each 1 to [`LARGEST_SIDE`] in decimal digits.
    pub fn from_text(text: &str) -> Option<Self> {
        let (width, height) = text.split_once('x')?;
        let side = |text: &str| number::<u32>(text).filter(|n| (1..=LARGEST_SIDE).contains(n));
        Some(Self {
            width: side(width)?,
            height: side(height)?,
        })
    }
}

/// A pixel of a frame, from its top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pixel {
    pub x: u32,
    pub y: u32,
}

impl Pixel {
    /// `<x>,<y>` in decimal digits.
    pub fn from_text(text: &str) -> Option<Self> {
        let (x, y) = text.split_once(',')?;
        Some(Self {
            x: number(x)?,
            y: number(y)?,
        })
    }
}

/// A point of the touchscreen's normalized space, as the reports carry it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Normalized {
    pub x: u16,
    pub y: u16,
}

/// How a frame is read (`--orientation`): the interface orientation in which the frame's top-left
/// corner is the screen's top-left corner as a person sees it. A frame the way the panel holds it
/// (as a phone's picture of the screen may be, whatever its interface shows) is `portrait`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameOrientation {
    Portrait,
    /// The home button on the right: the panel's top edge is the frame's left edge.
    LandscapeRight,
    /// The home button on the left: the panel's top edge is the frame's right edge.
    LandscapeLeft,
}

impl FrameOrientation {
    /// Every orientation `--orientation` takes, in the order the README names them.
    const ALL: [Self; 3] = [Self::Portrait, Self::LandscapeRight, Self::LandscapeLeft];

    /// The orientation's word, as `--orientation` takes it and the line names it (the words of
    /// `acib orientation`).
    const fn word(self) -> &'static str {
        match self {
            Self::Portrait => "portrait",
            Self::LandscapeRight => "landscape_right",
            Self::LandscapeLeft => "landscape_left",
        }
    }

    /// The orientation `word` names, if it names one (exactly, case included).
    fn from_word(word: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|orientation| orientation.word() == word)
    }

    /// Whether a frame of `size` can be read in this orientation: a portrait frame is not wider
    /// than it is high, a landscape frame not higher than it is wide.
    fn fits(self, size: FrameSize) -> bool {
        match self {
            Self::Portrait => size.width <= size.height,
            Self::LandscapeRight | Self::LandscapeLeft => size.width >= size.height,
        }
    }
}

/// Where the pixel `pixel` of a frame of `size`, read in `orientation`, lies on the panel, its
/// natural portrait way up, and the panel's size. **Not yet seen on a phone** (README, T6): that
/// the touchscreen's normalized space is the panel's own portrait one, and these two turns.
/// `landscape_right`: `u = H − 1 − y`, `v = x`; `landscape_left`: `u = y`, `v = W − 1 − x`, of a
/// landscape frame `W` wide and `H` high, whose panel is `H` wide and `W` high.
pub fn on_panel(
    pixel: Pixel,
    size: FrameSize,
    orientation: FrameOrientation,
) -> (Pixel, FrameSize) {
    let turned = FrameSize {
        width: size.height,
        height: size.width,
    };
    match orientation {
        FrameOrientation::Portrait => (pixel, size),
        FrameOrientation::LandscapeRight => (
            Pixel {
                x: size.height.saturating_sub(1).saturating_sub(pixel.y),
                y: pixel.x,
            },
            turned,
        ),
        FrameOrientation::LandscapeLeft => (
            Pixel {
                x: pixel.y,
                y: size.width.saturating_sub(1).saturating_sub(pixel.x),
            },
            turned,
        ),
    }
}

/// The coordinate in the normalized space of the pixel `p` of an axis `length` pixels long: its
/// centre, `(p + ½) · 65536 / length`, rounded down, at most 65535.
pub fn axis(p: u32, length: u32) -> u16 {
    let length = u64::from(length.max(1));
    let scaled = (2 * u64::from(p) + 1) * NORMALIZED_SPAN / (2 * length);
    u16::try_from(scaled).unwrap_or(NORMALIZED_MOST)
}

/// The point of the normalized space the pixel `pixel` of a frame of `size`, read in
/// `orientation`, is sent at ([`on_panel`], then [`axis`] on each of the panel's axes); `None`
/// for a pixel outside the frame, which is never moved into it.
pub fn normalize(
    pixel: Pixel,
    size: FrameSize,
    orientation: FrameOrientation,
) -> Option<Normalized> {
    if pixel.x >= size.width || pixel.y >= size.height {
        return None;
    }
    let (on, panel) = on_panel(pixel, size, orientation);
    Some(Normalized {
        x: axis(on.x, panel.width),
        y: axis(on.y, panel.height),
    })
}

/// A step of a gesture after its press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The touch moves in a straight line to `to` over `ms` milliseconds.
    Move { to: Normalized, ms: u64 },
    /// The touch stays where it is for `ms` milliseconds.
    Hold { ms: u64 },
}

/// One gesture: a press at `press`, its steps in their order, then the lift where the last step
/// left the touch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gesture {
    pub press: Normalized,
    pub steps: Vec<Step>,
}

/// A report of a gesture's schedule: at `at` after the press, the touch at `point`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timed {
    pub at: Duration,
    pub point: Normalized,
}

/// A gesture's schedule: each report of the touch (the press first, at 0), then its lift.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub touches: Vec<Timed>,
    pub lift: Timed,
}

impl Gesture {
    /// A tap at `at`: the press held [`TAP_HOLD_MS`].
    pub fn tap(at: Normalized) -> Self {
        Self {
            press: at,
            steps: vec![Step::Hold { ms: TAP_HOLD_MS }],
        }
    }

    /// A long tap at `at`, held `ms`.
    pub fn long_tap(at: Normalized, ms: u64) -> Self {
        Self {
            press: at,
            steps: vec![Step::Hold { ms }],
        }
    }

    /// A swipe from `from` to `to` over `ms`, lifted on arrival.
    pub fn swipe(from: Normalized, to: Normalized, ms: u64) -> Self {
        Self {
            press: from,
            steps: vec![Step::Move { to, ms }],
        }
    }

    /// A drag through `points` (two or more): segment `i`, from point `i` to point `i + 1`,
    /// takes `segments[i]`, and the touch then pauses `pauses[i]` (none when 0) where it arrived.
    /// The two drags of the Runtime are of this form: a path drag (its corner hold at every inner
    /// point) and a drag with a pause and a brake (the pause at the drag's end, then the brake as
    /// one more segment). `None` when the counts do not fit.
    pub fn drag(points: &[Normalized], segments: &[u64], pauses: &[u64]) -> Option<Self> {
        let (&press, rest) = points.split_first()?;
        if rest.is_empty() || segments.len() != rest.len() || pauses.len() != rest.len() {
            return None;
        }
        let mut steps = Vec::with_capacity(2 * rest.len());
        for ((&to, &ms), &pause) in rest.iter().zip(segments).zip(pauses) {
            steps.push(Step::Move { to, ms });
            if pause > 0 {
                steps.push(Step::Hold { ms: pause });
            }
        }
        Some(Self { press, steps })
    }

    /// How long the gesture takes from its press to its lift, in milliseconds.
    pub fn duration_ms(&self) -> u64 {
        self.steps
            .iter()
            .map(|step| match *step {
                Step::Move { ms, .. } | Step::Hold { ms } => ms,
            })
            .sum()
    }

    /// The points the gesture names: its press, then where each move ends.
    pub fn points(&self) -> Vec<Normalized> {
        std::iter::once(self.press)
            .chain(self.steps.iter().filter_map(|step| match *step {
                Step::Move { to, .. } => Some(to),
                Step::Hold { .. } => None,
            }))
            .collect()
    }

    /// The schedule: the press at 0; each move reported every [`SAMPLE_INTERVAL_MS`] or more
    /// often (at least once), each report at its share of the move's time, on the straight line,
    /// the last at the move's end; a hold reports nothing; the lift where the touch is, at the
    /// sum of the steps' times ([`Self::duration_ms`]).
    pub fn plan(&self) -> Plan {
        let mut touches = vec![Timed {
            at: Duration::ZERO,
            point: self.press,
        }];
        let mut at_ms = 0;
        let mut here = self.press;
        for step in &self.steps {
            match *step {
                Step::Hold { ms } => at_ms += ms,
                Step::Move { to, ms } => {
                    let samples = ms.div_ceil(SAMPLE_INTERVAL_MS).max(1);
                    for sample in 1..=samples {
                        touches.push(Timed {
                            at: Duration::from_millis(at_ms + ms * sample / samples),
                            point: between(here, to, sample, samples),
                        });
                    }
                    at_ms += ms;
                    here = to;
                }
            }
        }
        Plan {
            touches,
            lift: Timed {
                at: Duration::from_millis(at_ms),
                point: here,
            },
        }
    }
}

/// The point `part` of `whole` of the way from `from` to `to`, each coordinate rounded half up.
fn between(from: Normalized, to: Normalized, part: u64, whole: u64) -> Normalized {
    let coordinate = |from: u16, to: u16| {
        let (from, to) = (u64::from(from), u64::from(to));
        let value = (from * (whole - part) + to * part + whole / 2) / whole;
        u16::try_from(value).unwrap_or(NORMALIZED_MOST)
    };
    Normalized {
        x: coordinate(from.x, to.x),
        y: coordinate(from.y, to.y),
    }
}

/// The raw values of the options of the touch commands, as the command line gave them (`args.rs`
/// reads them; [`touch_request`], [`stream_hold`], [`stream_ways`] and [`release_streams`] judge
/// them). `--hold-ms` and `--duration-ms` are read as numbers already; (ACIB-WAYS) `--leave-on` is
/// a flag without a value.
#[derive(Debug, Default)]
pub struct TouchOptions {
    pub frame: Option<String>,
    pub orientation: Option<String>,
    pub at: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub points: Option<String>,
    pub hold_ms: Option<u64>,
    pub duration_ms: Option<u64>,
    pub segment_ms: Option<String>,
    pub pauses_ms: Option<String>,
    /// (ACIB-WAYS) `--streams`, of `stream`, the gestures and `release`.
    pub streams: Option<String>,
    /// (ACIB-WAYS) `--clearing`, of the gestures.
    pub clearing: Option<String>,
    /// (ACIB-WAYS) `--stream`, of the gestures.
    pub stream: Option<String>,
    /// (ACIB-WAYS) `--leave-on`, of `stream`.
    pub leave_on: bool,
    /// (ACIB-WAYS) `--repeat`, of `tap`, read as a number.
    pub repeat: Option<u64>,
    /// (ACIB-WAYS) `--every-ms`, of `tap` beside `--repeat`, read as a number.
    pub every_ms: Option<u64>,
}

impl TouchOptions {
    /// Whether no option of the touch commands was given.
    pub fn is_empty(&self) -> bool {
        let Self {
            frame,
            orientation,
            at,
            from,
            to,
            points,
            hold_ms,
            duration_ms,
            segment_ms,
            pauses_ms,
            streams,
            clearing,
            stream,
            leave_on,
            repeat,
            every_ms,
        } = self;
        [
            frame,
            orientation,
            at,
            from,
            to,
            points,
            segment_ms,
            pauses_ms,
            streams,
            clearing,
            stream,
        ]
        .iter()
        .all(|text| text.is_none())
            && hold_ms.is_none()
            && duration_ms.is_none()
            && !*leave_on
            && repeat.is_none()
            && every_ms.is_none()
    }
}

/// (ACIB-WAYS) How many times `tap` presses at its point in one run (`--repeat`, 1 to
/// [`MAX_REPEAT`], default 1) and how long from one press to the next (`--every-ms`,
/// [`MIN_EVERY_MS`] to [`MAX_EVERY_MS`], default [`DEFAULT_EVERY_MS`], given only beside a
/// `--repeat` above 1). Each press is the tap's own (held [`TAP_HOLD_MS`]) and is lifted before the
/// next; the default is one press, the tap of before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Repeat {
    pub count: u32,
    pub every_ms: u64,
}

impl Default for Repeat {
    fn default() -> Self {
        Self {
            count: 1,
            every_ms: DEFAULT_EVERY_MS,
        }
    }
}

impl Repeat {
    /// From the first press to the press `press` (counted from 0).
    fn offset(self, press: u32) -> Duration {
        Duration::from_millis(self.every_ms * u64::from(press))
    }

    /// From the first press of `gesture`, pressed so, to its last lift, in milliseconds: the last
    /// press's offset and the gesture's own length (of one press, [`Gesture::duration_ms`]).
    pub fn span_ms(self, gesture: &Gesture) -> u64 {
        self.every_ms * u64::from(self.count.saturating_sub(1)) + gesture.duration_ms()
    }
}

/// (ACIB-WAYS) The presses the touch command `command` asks with `options`: `--repeat` and
/// `--every-ms`, `tap`'s alone; the default (one press) when neither is given; `None` for either on
/// another command, a count or an interval out of its bounds, and `--every-ms` without a
/// `--repeat` above 1.
fn repeat_of(command: &str, options: &TouchOptions) -> Option<Repeat> {
    match (options.repeat, options.every_ms) {
        (None, None) => Some(Repeat::default()),
        (Some(count), every_ms) if command == "tap" => {
            let count = u32::try_from(count)
                .ok()
                .filter(|count| (1..=MAX_REPEAT).contains(count))?;
            match every_ms {
                None => Some(Repeat {
                    count,
                    ..Repeat::default()
                }),
                Some(ms) if count > 1 && (MIN_EVERY_MS..=MAX_EVERY_MS).contains(&ms) => {
                    Some(Repeat {
                        count,
                        every_ms: ms,
                    })
                }
                Some(_) => None,
            }
        }
        _ => None,
    }
}

/// (ACIB-WAYS) A leg of the screen's media stream: its audio stream or its video stream, each
/// started by a request of its own on the command's one session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leg {
    Audio,
    Video,
}

/// (ACIB-WAYS) Which legs of the screen's media stream a command starts (`--streams`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Streams {
    /// The audio stream, then the video stream (the way of every command before ACIB-WAYS).
    #[default]
    AudioVideo,
    /// The video stream alone: one socket, one start, no audio stream.
    Video,
}

impl Streams {
    /// Every word `--streams` takes, in the order the README names them.
    const ALL: [Self; 2] = [Self::AudioVideo, Self::Video];

    /// The word, as `--streams` takes it and the line names it.
    const fn word(self) -> &'static str {
        match self {
            Self::AudioVideo => "audio_video",
            Self::Video => "video",
        }
    }

    /// The way `word` names, if it names one (exactly, case included).
    fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|way| way.word() == word)
    }

    /// The legs started, in the order their sockets are made and their starts sent.
    pub const fn legs(self) -> &'static [Leg] {
        match self {
            Self::AudioVideo => &[Leg::Audio, Leg::Video],
            Self::Video => &[Leg::Video],
        }
    }
}

/// (ACIB-WAYS) Whether a gesture sends the clearing before its press (`--clearing`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Clearing {
    /// The clearing, every identity lifted, before the press.
    #[default]
    On,
    /// No clearing: the press is the first report; the gesture's own lift is sent as ever.
    Off,
}

impl Clearing {
    /// Every word `--clearing` takes, in the order the README names them.
    const ALL: [Self; 2] = [Self::On, Self::Off];

    /// The word, as `--clearing` takes it and the line names it.
    const fn word(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Off => "off",
        }
    }

    /// The way `word` names, if it names one (exactly, case included).
    fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|way| way.word() == word)
    }
}

/// (ACIB-WAYS) Under whose stream a gesture touches (`--stream`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamWay {
    /// A stream of its own, started before and stopped after.
    #[default]
    Own,
    /// A stream already on (`stream --leave-on` left it): none started, none stopped.
    Kept,
}

impl StreamWay {
    /// Every word `--stream` takes, in the order the README names them.
    const ALL: [Self; 2] = [Self::Own, Self::Kept];

    /// The word, as `--stream` takes it and the line names it.
    const fn word(self) -> &'static str {
        match self {
            Self::Own => "own",
            Self::Kept => "kept",
        }
    }

    /// The way `word` names, if it names one (exactly, case included).
    fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|way| way.word() == word)
    }
}

/// (ACIB-WAYS) How a gesture goes about its stream and its clearing; the default is the way of
/// every gesture before ACIB-WAYS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TouchWays {
    pub streams: Streams,
    pub clearing: Clearing,
    pub stream: StreamWay,
}

/// (ACIB-WAYS) Which legs `stream` starts, and whether it leaves them on (`--leave-on`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StreamWays {
    pub streams: Streams,
    pub leave_on: bool,
}

/// (ACIB-WAYS) `value`, when it is not its type's default: what a line names of a way, which it
/// names only when the command line asked for another than the default.
pub fn unless_default<T: Default + PartialEq>(value: T) -> Option<T> {
    (value != T::default()).then_some(value)
}

/// (ACIB-WAYS) The way the word `given` names, read by `from_word`; the default when none is
/// given; `None` for a word that names none.
fn chosen<T: Default>(given: Option<&str>, from_word: fn(&str) -> Option<T>) -> Option<T> {
    match given {
        None => Some(T::default()),
        Some(word) => from_word(word),
    }
}

/// (ACIB-WAYS) The ways a gesture's command line names: `--streams`, `--clearing` and `--stream`,
/// each its default when not given; `None` for a word of none of them, for `--leave-on`, which is
/// `stream`'s alone, and for `--stream kept` beside any `--streams` (a kept stream is started by
/// none).
fn touch_ways(options: &TouchOptions) -> Option<TouchWays> {
    if options.leave_on {
        return None;
    }
    let stream = chosen(options.stream.as_deref(), StreamWay::from_word)?;
    if stream == StreamWay::Kept && options.streams.is_some() {
        return None;
    }
    Some(TouchWays {
        streams: chosen(options.streams.as_deref(), Streams::from_word)?,
        clearing: chosen(options.clearing.as_deref(), Clearing::from_word)?,
        stream,
    })
}

/// (ACIB-WAYS) The ways `stream`'s command line names: `--streams` (its default when not given)
/// and `--leave-on`; `None` for a word of no way. The options `stream` does not take are
/// [`stream_hold`]'s to refuse.
pub fn stream_ways(options: &TouchOptions) -> Option<StreamWays> {
    Some(StreamWays {
        streams: chosen(options.streams.as_deref(), Streams::from_word)?,
        leave_on: options.leave_on,
    })
}

/// (ACIB-WAYS) The legs `release`'s command line names (`--streams`, its default when not given);
/// `None` for a word of no way, and for any other option of the touch commands.
pub fn release_streams(options: &TouchOptions) -> Option<Streams> {
    let TouchOptions {
        frame,
        orientation,
        at,
        from,
        to,
        points,
        hold_ms,
        duration_ms,
        segment_ms,
        pauses_ms,
        streams,
        clearing,
        stream,
        leave_on,
        repeat,
        every_ms,
    } = options;
    let others = [
        frame,
        orientation,
        at,
        from,
        to,
        points,
        segment_ms,
        pauses_ms,
        clearing,
        stream,
    ]
    .iter()
    .all(|text| text.is_none())
        && hold_ms.is_none()
        && duration_ms.is_none()
        && !*leave_on
        && repeat.is_none()
        && every_ms.is_none();
    if !others {
        return None;
    }
    chosen(streams.as_deref(), Streams::from_word)
}

/// What `tap`, `long-tap`, `swipe` or `drag` asks: the command, the frame and how it is read, the
/// gesture, its points already in the normalized space, (ACIB-WAYS) how many times it is pressed
/// (`tap --repeat`; once of every other) and how it goes about its stream and its clearing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TouchRequest {
    pub command: CommandName,
    pub frame: FrameSize,
    pub orientation: FrameOrientation,
    pub gesture: Gesture,
    pub repeat: Repeat,
    pub ways: TouchWays,
}

/// The gesture the touch command `command` (`tap`, `long-tap`, `swipe` or `drag`) asks with
/// `options`, under a command whose deadline is `timeout_ms`: `--frame` and `--orientation`
/// always, a frame that cannot be read in that orientation refused; `tap` `--at`; `long-tap`
/// `--at` and `--hold-ms`; `swipe` `--from`, `--to` and `--duration-ms`; `drag` `--points`
/// (`x,y;x,y;…`, 2 to [`MAX_DRAG_POINTS`]), `--segment-ms` (one per segment) and `--pauses-ms`
/// (one per segment, 0 for none; all 0 when not given). Every point inside the frame, every
/// duration 1 to [`MAX_GESTURE_MS`] (a pause 0 to it), the whole gesture at most
/// [`MAX_GESTURE_MS`], and with [`RESERVE_MS`] no longer than `timeout_ms`: else `None`, which the
/// command line answers `command_line_invalid`. Any option of another touch command is refused.
/// (ACIB-WAYS) `--streams`, `--clearing` and `--stream` are read by [`touch_ways`]; `tap`'s
/// `--repeat` and `--every-ms` by [`repeat_of`], and the whole gesture's length is then from its
/// first press to its last lift ([`Repeat::span_ms`]).
pub fn touch_request(
    command: &str,
    options: &TouchOptions,
    timeout_ms: u64,
) -> Option<TouchRequest> {
    let ways = touch_ways(options)?;
    let repeat = repeat_of(command, options)?;
    let frame = FrameSize::from_text(options.frame.as_deref()?)?;
    let orientation = FrameOrientation::from_word(options.orientation.as_deref()?)?;
    if !orientation.fits(frame) {
        return None;
    }
    let point = |text: &str| normalize(Pixel::from_text(text)?, frame, orientation);
    let duration = |ms: u64| (1..=MAX_GESTURE_MS).contains(&ms).then_some(ms);
    let TouchOptions {
        at,
        from,
        to,
        points,
        hold_ms,
        duration_ms,
        segment_ms,
        pauses_ms,
        ..
    } = options;
    let given = (
        at.as_deref(),
        from.as_deref(),
        to.as_deref(),
        points.as_deref(),
        *hold_ms,
        *duration_ms,
        segment_ms.as_deref(),
        pauses_ms.as_deref(),
    );
    let (command, gesture) = match (command, given) {
        ("tap", (Some(at), None, None, None, None, None, None, None)) => {
            (CommandName::Tap, Gesture::tap(point(at)?))
        }
        ("long-tap", (Some(at), None, None, None, hold, None, None, None)) => (
            CommandName::LongTap,
            Gesture::long_tap(point(at)?, duration(hold.unwrap_or(DEFAULT_LONG_TAP_MS))?),
        ),
        ("swipe", (None, Some(from), Some(to), None, None, ms, None, None)) => (
            CommandName::Swipe,
            Gesture::swipe(
                point(from)?,
                point(to)?,
                duration(ms.unwrap_or(DEFAULT_SWIPE_MS))?,
            ),
        ),
        ("drag", (None, None, None, Some(points), None, None, Some(segments), pauses)) => {
            let points: Vec<Normalized> = points.split(';').map(point).collect::<Option<_>>()?;
            if !(2..=MAX_DRAG_POINTS).contains(&points.len()) {
                return None;
            }
            let segments: Vec<u64> = numbers(segments)?
                .into_iter()
                .map(duration)
                .collect::<Option<_>>()?;
            let pauses: Vec<u64> = match pauses {
                None => vec![0; points.len() - 1],
                Some(pauses) => numbers(pauses)?
                    .into_iter()
                    .map(|ms| (ms <= MAX_GESTURE_MS).then_some(ms))
                    .collect::<Option<_>>()?,
            };
            (
                CommandName::Drag,
                Gesture::drag(&points, &segments, &pauses)?,
            )
        }
        _ => return None,
    };
    let planned = repeat.span_ms(&gesture);
    (planned <= MAX_GESTURE_MS && planned.checked_add(RESERVE_MS)? <= timeout_ms).then_some(
        TouchRequest {
            command,
            frame,
            orientation,
            gesture,
            repeat,
            ways,
        },
    )
}

/// How long `stream` holds the stream, from `options` (`--hold-ms` alone, 0 to
/// [`MAX_GESTURE_MS`], default [`DEFAULT_STREAM_HOLD_MS`]) under a command whose deadline is
/// `timeout_ms` (the hold and [`RESERVE_MS`] no longer than it); `None` for any other option.
/// (ACIB-WAYS) `--streams` and `--leave-on` are `stream`'s too, read by [`stream_ways`];
/// `--clearing`, `--stream`, `--repeat` and `--every-ms` are not.
pub fn stream_hold(options: &TouchOptions, timeout_ms: u64) -> Option<u64> {
    let TouchOptions {
        frame,
        orientation,
        at,
        from,
        to,
        points,
        hold_ms,
        duration_ms,
        segment_ms,
        pauses_ms,
        streams: _,
        clearing,
        stream,
        leave_on: _,
        repeat,
        every_ms,
    } = options;
    let others = [
        frame,
        orientation,
        at,
        from,
        to,
        points,
        segment_ms,
        pauses_ms,
        clearing,
        stream,
    ]
    .iter()
    .all(|text| text.is_none())
        && duration_ms.is_none()
        && repeat.is_none()
        && every_ms.is_none();
    let hold = hold_ms.unwrap_or(DEFAULT_STREAM_HOLD_MS);
    (others && hold <= MAX_GESTURE_MS && hold.checked_add(RESERVE_MS)? <= timeout_ms)
        .then_some(hold)
}

/// A list of decimal numbers joined by `,`.
fn numbers(text: &str) -> Option<Vec<u64>> {
    text.split(',').map(number::<u64>).collect()
}

/// A report the runner sends, each on the main touchscreen surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Report {
    /// The clearing: every identity of [`IDENTITIES`] lifted, at the centre of the screen.
    LiftAll,
    /// [`IDENTITY`] touching at the point.
    Touch(Normalized),
    /// [`IDENTITY`] lifted at the point.
    Lift(Normalized),
}

impl Report {
    /// The contacts of the report, by identity, whether touching and where: what `hid.rs` hands
    /// the library's `send_multitouch`.
    pub fn contacts(self) -> Vec<(u8, bool, Normalized)> {
        match self {
            Self::LiftAll => IDENTITIES
                .iter()
                .map(|&identity| {
                    let centre = Normalized {
                        x: NORMALIZED_CENTRE,
                        y: NORMALIZED_CENTRE,
                    };
                    (identity, false, centre)
                })
                .collect(),
            Self::Touch(point) => vec![(IDENTITY, true, point)],
            Self::Lift(point) => vec![(IDENTITY, false, point)],
        }
    }
}

/// Why a report was not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsent {
    /// The library failed it, with an error of this kind.
    Failed(ErrorKind),
    /// Its deadline came first (before it was handed over, or while it was being written).
    Late,
}

impl Unsent {
    /// The error's kind, if the library gave an error.
    fn kind(self) -> Option<ErrorKind> {
        match self {
            Self::Failed(kind) => Some(kind),
            Self::Late => None,
        }
    }
}

/// The step of a gesture the runner enters: the stages `release_all`, `gesture` and `release`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Clearing,
    Pressing,
    Lifting,
}

/// What the runner sends through and waits on: the phone's HID service (`hid.rs`), or a test's.
/// Times are durations from one start the pad keeps.
pub(crate) trait Pad {
    /// Now.
    fn now(&self) -> Duration;
    /// The runner enters `phase`.
    fn enter(&mut self, phase: Phase);
    /// Returns once `at` has come (at once when it has).
    async fn wait_until(&mut self, at: Duration);
    /// Sends `report`, or gives it up when `by` comes first ([`Unsent::Late`]).
    async fn send(&mut self, report: Report, by: Duration) -> Result<(), Unsent>;
}

/// How the touches of a gesture ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    /// Every report of the schedule was sent.
    Completed,
    /// A report failed (`send_error_kind`); none after it was sent.
    SendFailed,
    /// The gesture's deadline came before its last report was sent.
    DeadlineReached,
}

/// What the runner did (the line's `gesture`): whether the clearing was sent (and the kind of its
/// error), whether the press was sent, how many touch reports were sent (the press among them),
/// how the touches ended (and the kind of a failed one's error), whether the lift was sent (and
/// the kind of its error). `ended` and `released` are named only once a touch was tried, and then
/// always: whatever ended the touches, the lift is sent. (ACIB-WAYS) Whether the clearing was asked
/// for (`clearing`) is not a member of its own here: the line names `clearing` beside the gesture
/// when it was not. Of `tap --repeat`, `reports` is the number of presses sent (the lifts between
/// them are not counted); the line names the presses asked for beside it (`repeat`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Performed {
    #[serde(skip)]
    pub clearing: Clearing,
    pub cleared: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clear_error_kind: Option<ErrorKind>,
    pub pressed: bool,
    pub reports: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<Ended>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub send_error_kind: Option<ErrorKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_error_kind: Option<ErrorKind>,
}

impl Performed {
    /// The problem the runner's work answers, with its error's kind: the clearing failed
    /// (`release_all_failed`), or no time was left for the clearing or the gesture (`no_time_left`;
    /// nothing was pressed); the lift not sent (`release_failed`, before any other: the phone may
    /// hold the press); a touch failed (`touch_send_failed`); the deadline came first
    /// (`gesture_deadline_reached`); none when every report and the lift were sent. (ACIB-WAYS) A
    /// clearing not asked for (`--clearing off`) is no problem: it was not sent.
    pub fn problem(&self) -> Option<(Problem, Option<ErrorKind>)> {
        if !self.cleared && self.clearing == Clearing::On {
            return Some(match self.clear_error_kind {
                Some(kind) => (Problem::ReleaseAllFailed, Some(kind)),
                None => (Problem::NoTimeLeft, None),
            });
        }
        let ended = match self.ended {
            None => return Some((Problem::NoTimeLeft, None)),
            Some(ended) => ended,
        };
        if self.released == Some(false) {
            return Some((Problem::ReleaseFailed, self.release_error_kind));
        }
        match ended {
            Ended::Completed => None,
            Ended::SendFailed => Some((Problem::TouchSendFailed, self.send_error_kind)),
            Ended::DeadlineReached => Some((Problem::GestureDeadlineReached, None)),
        }
    }
}

/// [`perform_with`] with the clearing sent, as every gesture sends it unless `--clearing off`
/// says not to: the runner the tests of ACIB-TOUCH drive.
#[cfg(test)]
pub(crate) async fn perform<P: Pad>(
    pad: &mut P,
    gesture: &Gesture,
    gesture_by: Duration,
    release_by: Duration,
) -> Performed {
    perform_with(
        pad,
        gesture,
        gesture_by,
        release_by,
        Clearing::On,
        Repeat::default(),
    )
    .await
}

/// How the touches end when one of their reports (ACIB-WAYS: a lift between two presses among
/// them) was not sent: the library failed it (`send_error_kind`), or its deadline came first.
fn cut_short(unsent: Unsent, performed: &mut Performed) -> Ended {
    match unsent {
        Unsent::Failed(kind) => {
            performed.send_error_kind = Some(kind);
            Ended::SendFailed
        }
        Unsent::Late => Ended::DeadlineReached,
    }
}

/// Sends `gesture` through `pad`: first the clearing ([`Report::LiftAll`], by `gesture_by`;
/// failed or late, nothing is pressed); then, when the whole schedule ([`Gesture::plan`]) still
/// ends by `gesture_by`, each touch at its time, each by `gesture_by`, until the last is sent, one
/// fails, or `gesture_by` comes; then, however the touches ended, the lift of [`IDENTITY`] where
/// the last touch was tried, by `release_by` (of a completed gesture, at its planned time).
/// (ACIB-WAYS) With `clearing` [`Clearing::Off`] the clearing is not sent (`cleared` false, no
/// problem of its own): the press is the first report. With `repeat` above one press the schedule
/// is pressed that many times at its offsets ([`Repeat`]), each press but the last lifted at its
/// planned time, by `gesture_by`, inside the stage `gesture`; the whole schedule, from the first
/// press to the last lift ([`Repeat::span_ms`]), is what must end by `gesture_by`; a press or a
/// lift between two not sent ends the touches as a touch not sent does, and the last lift follows.
pub(crate) async fn perform_with<P: Pad>(
    pad: &mut P,
    gesture: &Gesture,
    gesture_by: Duration,
    release_by: Duration,
    clearing: Clearing,
    repeat: Repeat,
) -> Performed {
    let plan = gesture.plan();
    // From the first press to the last lift: of one press, the schedule's own lift.
    let span = plan.lift.at + repeat.offset(repeat.count.saturating_sub(1));
    let mut performed = Performed {
        clearing,
        cleared: false,
        clear_error_kind: None,
        pressed: false,
        reports: 0,
        ended: None,
        send_error_kind: None,
        released: None,
        release_error_kind: None,
    };
    if clearing == Clearing::On {
        pad.enter(Phase::Clearing);
        match pad.send(Report::LiftAll, gesture_by).await {
            Ok(()) => performed.cleared = true,
            Err(unsent) => {
                performed.clear_error_kind = unsent.kind();
                return performed;
            }
        }
    }
    let start = pad.now();
    if start + span > gesture_by {
        return performed;
    }
    pad.enter(Phase::Pressing);
    let mut ended = Ended::Completed;
    let mut last = gesture.press;
    'presses: for press in 0..repeat.count {
        let from = start + repeat.offset(press);
        for touch in &plan.touches {
            pad.wait_until(from + touch.at).await;
            last = touch.point;
            if let Err(unsent) = pad.send(Report::Touch(touch.point), gesture_by).await {
                ended = cut_short(unsent, &mut performed);
                break 'presses;
            }
            performed.reports += 1;
        }
        if press + 1 < repeat.count {
            pad.wait_until(from + plan.lift.at).await;
            if let Err(unsent) = pad.send(Report::Lift(last), gesture_by).await {
                ended = cut_short(unsent, &mut performed);
                break 'presses;
            }
        }
    }
    performed.pressed = performed.reports > 0;
    performed.ended = Some(ended);
    if ended == Ended::Completed {
        pad.wait_until(start + span).await;
    }
    pad.enter(Phase::Lifting);
    match pad.send(Report::Lift(last), release_by).await {
        Ok(()) => performed.released = Some(true),
        Err(unsent) => {
            performed.released = Some(false);
            performed.release_error_kind = unsent.kind();
        }
    }
    performed
}

/// (ACIB-FRONT) What the clearing of `release` did: whether it was sent, and the kind of its error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cleared {
    pub cleared: bool,
    pub error_kind: Option<ErrorKind>,
}

impl Cleared {
    /// The problem it answers, with its error's kind: none when it was sent; `release_all_failed`
    /// when the library failed it; `no_time_left` when its deadline came first.
    pub fn problem(self) -> Option<(Problem, Option<ErrorKind>)> {
        match (self.cleared, self.error_kind) {
            (true, _) => None,
            (false, Some(kind)) => Some((Problem::ReleaseAllFailed, Some(kind))),
            (false, None) => Some((Problem::NoTimeLeft, None)),
        }
    }
}

/// (ACIB-FRONT) `release`'s one report through `pad`: the clearing ([`Report::LiftAll`], every
/// identity of [`IDENTITIES`] lifted), by `by`, and nothing else: no press, no touch, no lift of a
/// contact of its own. With nothing held on the phone it lifts nothing, as the clearing at the
/// start of every gesture does.
pub(crate) async fn release_all<P: Pad>(pad: &mut P, by: Duration) -> Cleared {
    pad.enter(Phase::Clearing);
    match pad.send(Report::LiftAll, by).await {
        Ok(()) => Cleared {
            cleared: true,
            error_kind: None,
        },
        Err(unsent) => Cleared {
            cleared: false,
            error_kind: unsent.kind(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{self, Request, Target};

    fn ms(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    fn at(x: u16, y: u16) -> Normalized {
        Normalized { x, y }
    }

    /// A pad of the tests: a clock of its own that each send moves on by `cost` and each wait to
    /// its time; the sends it was given, each with when it ended; the send numbered `fails` (from
    /// 0, the clearing among them) failing with `connection_failed`, and the lift failing when
    /// `lift_fails`. A send that would end after its `by` ends at `by`, late.
    struct TestPad {
        now: Duration,
        cost: Duration,
        fails: Option<usize>,
        lift_fails: bool,
        tried: usize,
        sent: Vec<(Duration, Report)>,
        phases: Vec<Phase>,
    }

    impl TestPad {
        fn new(cost: Duration) -> Self {
            Self {
                now: Duration::ZERO,
                cost,
                fails: None,
                lift_fails: false,
                tried: 0,
                sent: Vec::new(),
                phases: Vec::new(),
            }
        }
    }

    impl Pad for TestPad {
        fn now(&self) -> Duration {
            self.now
        }

        fn enter(&mut self, phase: Phase) {
            self.phases.push(phase);
        }

        async fn wait_until(&mut self, at: Duration) {
            self.now = self.now.max(at);
        }

        async fn send(&mut self, report: Report, by: Duration) -> Result<(), Unsent> {
            let tried = self.tried;
            self.tried += 1;
            if self.now > by || self.now + self.cost > by {
                self.now = self.now.max(by);
                return Err(Unsent::Late);
            }
            self.now += self.cost;
            let lift = matches!(report, Report::Lift(_));
            if self.fails == Some(tried) || (lift && self.lift_fails) {
                return Err(Unsent::Failed(ErrorKind::ConnectionFailed));
            }
            self.sent.push((self.now, report));
            Ok(())
        }
    }

    /// `future` run to its end on a current-thread runtime of its own (nothing in it sleeps: the
    /// pad's clock is its own).
    fn on_a_runtime<F: Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime")
            .block_on(future)
    }

    /// The request of a touch command line, when it parses.
    fn touch_line(line: &[&str]) -> Option<TouchRequest> {
        let arguments: Vec<String> = line.iter().map(|argument| (*argument).to_owned()).collect();
        match args::parse(&arguments)?.request {
            Request::Touch { device, touch } => {
                assert_eq!(device, Target::Number(4));
                Some(touch)
            }
            _ => None,
        }
    }

    /// A pixel of a frame lands at the centre of its share of the normalized space: of an axis of
    /// `L` pixels, pixel `p` at `⌊(p + ½) · 65536 / L⌋`, never above 65535. In portrait the four
    /// corners and the centre of a 750 × 1334 frame; in `landscape_right` and `landscape_left` the
    /// four corners of a 1334 × 750 frame turned onto the panel (the turns are not yet seen on a
    /// phone, T6: what is asserted is the formulas the README writes). A pixel outside the frame
    /// has no place (never moved into it), and a frame that cannot be read in its orientation is
    /// refused.
    #[test]
    fn a_frame_pixel_lands_at_its_normalized_place() {
        // Axes of 4 and 2 pixels: each pixel's centre, exactly.
        assert_eq!(
            (0..4).map(|p| axis(p, 4)).collect::<Vec<_>>(),
            [8_192, 24_576, 40_960, 57_344]
        );
        assert_eq!(axis(0, 2), 16_384);
        assert_eq!(axis(1, 2), 49_152);
        assert_eq!(axis(0, 1), NORMALIZED_CENTRE);
        assert_eq!(axis(65_535, 65_536), NORMALIZED_MOST);

        let portrait = FrameSize {
            width: 750,
            height: 1334,
        };
        let place = |x, y, size, orientation| normalize(Pixel { x, y }, size, orientation);
        let upright = FrameOrientation::Portrait;
        assert_eq!(place(0, 0, portrait, upright), Some(at(43, 24)));
        assert_eq!(place(749, 0, portrait, upright), Some(at(65_492, 24)));
        assert_eq!(place(0, 1333, portrait, upright), Some(at(43, 65_511)));
        assert_eq!(
            place(749, 1333, portrait, upright),
            Some(at(65_492, 65_511))
        );
        assert_eq!(place(375, 667, portrait, upright), Some(at(32_811, 32_792)));
        assert_eq!(place(750, 0, portrait, upright), None);
        assert_eq!(place(0, 1334, portrait, upright), None);

        let landscape = FrameSize {
            width: 1334,
            height: 750,
        };
        let right = FrameOrientation::LandscapeRight;
        assert_eq!(place(0, 0, landscape, right), Some(at(65_492, 24)));
        assert_eq!(place(1333, 0, landscape, right), Some(at(65_492, 65_511)));
        assert_eq!(place(0, 749, landscape, right), Some(at(43, 24)));
        assert_eq!(place(1333, 749, landscape, right), Some(at(43, 65_511)));
        let left = FrameOrientation::LandscapeLeft;
        assert_eq!(place(0, 0, landscape, left), Some(at(43, 65_511)));
        assert_eq!(place(1333, 0, landscape, left), Some(at(43, 24)));
        assert_eq!(place(0, 749, landscape, left), Some(at(65_492, 65_511)));
        assert_eq!(place(1333, 749, landscape, left), Some(at(65_492, 24)));
        assert_eq!(place(1334, 0, landscape, left), None);

        // A tap's line names its frame, its orientation and its point where the formulas put it.
        let tap = touch_line(&[
            "tap",
            "--device",
            "4",
            "--frame",
            "1334x750",
            "--orientation",
            "landscape_right",
            "--at",
            "0,0",
        ])
        .expect("a tap parses");
        assert_eq!(tap.command, CommandName::Tap);
        assert_eq!(tap.frame, landscape);
        assert_eq!(tap.gesture.points(), [at(65_492, 24)]);
        for refused in [
            ["--frame", "750x1334", "--orientation", "landscape_left"],
            ["--frame", "1334x750", "--orientation", "portrait"],
            [
                "--frame",
                "750x1334",
                "--orientation",
                "portrait_upside_down",
            ],
            ["--frame", "0x1334", "--orientation", "portrait"],
        ] {
            let mut line = vec!["tap", "--device", "4", "--at", "0,0"];
            line.extend(refused);
            assert_eq!(touch_line(&line), None, "{line:?}");
        }
    }

    /// A gesture's schedule ends at its planned length: a tap's lift at 50 ms, a long tap's at its
    /// hold, a swipe's touches every 16 ms or less on the straight line, the last at its end, a
    /// drag's segments and pauses in their order. The runner sends nothing but the clearing when
    /// that length no longer ends by the gesture's deadline (`no_time_left`, nothing pressed), and
    /// a command line whose gesture and the reserve kept for the lift and the stream's stop do not
    /// fit its `--timeout-ms` is refused.
    #[test]
    fn a_gesture_is_planned_within_its_deadline_less_the_reserve() {
        let tap = Gesture::tap(at(100, 200)).plan();
        assert_eq!(
            tap.touches,
            [Timed {
                at: ms(0),
                point: at(100, 200)
            }]
        );
        assert_eq!(
            tap.lift,
            Timed {
                at: ms(TAP_HOLD_MS),
                point: at(100, 200)
            }
        );
        assert_eq!(Gesture::long_tap(at(1, 2), 1_500).plan().lift.at, ms(1_500));

        let swipe = Gesture::swipe(at(0, 0), at(1_000, 2_000), 40).plan();
        let times: Vec<Duration> = swipe.touches.iter().map(|touch| touch.at).collect();
        assert_eq!(times, [ms(0), ms(13), ms(26), ms(40)]);
        assert_eq!(swipe.touches[1].point, at(333, 667));
        assert_eq!(swipe.touches[3].point, at(1_000, 2_000));
        assert_eq!(
            swipe.lift,
            Timed {
                at: ms(40),
                point: at(1_000, 2_000)
            }
        );

        let drag = Gesture::drag(&[at(0, 0), at(16, 0), at(16, 16)], &[16, 16], &[150, 0])
            .expect("a drag of three points");
        assert_eq!(drag.duration_ms(), 182);
        assert_eq!(drag.points(), [at(0, 0), at(16, 0), at(16, 16)]);
        let times: Vec<Duration> = drag.plan().touches.iter().map(|touch| touch.at).collect();
        assert_eq!(times, [ms(0), ms(16), ms(182)]);
        assert_eq!(drag.plan().lift.at, ms(182));
        assert_eq!(Gesture::drag(&[at(0, 0)], &[], &[]), None);
        assert_eq!(
            Gesture::drag(&[at(0, 0), at(1, 1)], &[10, 10], &[0, 0]),
            None
        );

        // 1 000 ms of hold left of a gesture deadline at 1 000 ms, the clearing taking 5: no time.
        let mut pad = TestPad::new(ms(5));
        let long = Gesture::long_tap(at(10, 10), 1_000);
        let performed = on_a_runtime(perform(&mut pad, &long, ms(1_000), ms(2_000)));
        assert_eq!(pad.sent, [(ms(5), Report::LiftAll)]);
        assert!(performed.cleared && !performed.pressed);
        assert_eq!((performed.ended, performed.released), (None, None));
        assert_eq!(performed.problem(), Some((Problem::NoTimeLeft, None)));
        // The same gesture with 5 ms more: pressed, held, lifted at its time.
        let mut pad = TestPad::new(ms(5));
        let performed = on_a_runtime(perform(&mut pad, &long, ms(1_005), ms(2_000)));
        assert_eq!(
            pad.sent,
            [
                (ms(5), Report::LiftAll),
                (ms(10), Report::Touch(at(10, 10))),
                (ms(1_010), Report::Lift(at(10, 10))),
            ]
        );
        assert_eq!(
            pad.phases,
            [Phase::Clearing, Phase::Pressing, Phase::Lifting]
        );
        assert_eq!(performed.ended, Some(Ended::Completed));
        assert_eq!(performed.released, Some(true));
        assert_eq!(performed.problem(), None);

        let line = |hold: &str, timeout: &str| {
            touch_line(&[
                "long-tap",
                "--device",
                "4",
                "--frame",
                "750x1334",
                "--orientation",
                "portrait",
                "--at",
                "10,10",
                "--hold-ms",
                hold,
                "--timeout-ms",
                timeout,
            ])
        };
        let fits = 1_000 + RESERVE_MS;
        assert!(line("1000", &fits.to_string()).is_some());
        assert_eq!(line("1000", &(fits - 1).to_string()), None);
        assert_eq!(line("60001", "120000"), None);
        assert_eq!(line("0", "30000"), None);
    }

    /// (Workflow #479 IOS-RUN fix round 2) A drag goes through as many points as the Runtime's
    /// path drag sends: two and 32 points parse, every point as given, one report at least for
    /// each segment of 1 ms; 33 points and a single point are refused.
    #[test]
    fn a_drag_takes_as_many_points_as_the_runtimes_path_drag() {
        assert_eq!(MAX_DRAG_POINTS, 32);
        let drag = |count: u32| {
            let points = (0..count)
                .map(|index| format!("{index},{index}"))
                .collect::<Vec<_>>()
                .join(";");
            let segments = vec!["1"; count.saturating_sub(1).max(1) as usize].join(",");
            touch_line(&[
                "drag",
                "--device",
                "4",
                "--frame",
                "750x1334",
                "--orientation",
                "portrait",
                "--points",
                points.as_str(),
                "--segment-ms",
                segments.as_str(),
            ])
        };
        let most = drag(32).expect("a drag of 32 points parses");
        assert_eq!(most.command, CommandName::Drag);
        let points = most.gesture.points();
        assert_eq!(points.len(), 32);
        assert_eq!(points[31], at(axis(31, 750), axis(31, 1334)));
        assert_eq!(most.gesture.duration_ms(), 31);
        assert_eq!(most.gesture.plan().touches.len(), 32);
        assert!(drag(2).is_some());
        assert_eq!(drag(33), None);
        assert_eq!(drag(1), None);
    }

    /// Whatever ends a gesture, the contact it pressed is lifted, with the same identity, where
    /// its last touch was tried: a touch that fails (`touch_send_failed`), a gesture whose
    /// deadline comes first because its sends are slow (`gesture_deadline_reached`: the lift is
    /// sent after that deadline and by its own), and one that completes. A lift that cannot be
    /// sent answers `release_failed` before any other problem. A clearing that fails presses
    /// nothing.
    #[test]
    fn a_failed_send_and_a_passed_deadline_still_lift_the_contact() {
        let swipe = Gesture::swipe(at(0, 0), at(3_200, 0), 64);
        let points: Vec<Normalized> = swipe.plan().touches.iter().map(|t| t.point).collect();
        assert_eq!(points.len(), 5);

        // The third touch (the fourth send) fails: two touches sent, the lift at the third's place.
        let mut pad = TestPad::new(ms(1));
        pad.fails = Some(3);
        let performed = on_a_runtime(perform(&mut pad, &swipe, ms(10_000), ms(11_000)));
        assert_eq!(
            pad.sent.last().map(|(_, report)| *report),
            Some(Report::Lift(points[2]))
        );
        assert_eq!(performed.reports, 2);
        assert_eq!(performed.ended, Some(Ended::SendFailed));
        assert_eq!(performed.released, Some(true));
        assert_eq!(
            performed.problem(),
            Some((Problem::TouchSendFailed, Some(ErrorKind::ConnectionFailed)))
        );

        // Each send takes 30 ms: the schedule (64 ms) fits a deadline at 120 ms, its sends do not.
        let mut pad = TestPad::new(ms(30));
        let performed = on_a_runtime(perform(&mut pad, &swipe, ms(120), ms(1_120)));
        assert_eq!(performed.ended, Some(Ended::DeadlineReached));
        assert!(performed.pressed);
        assert_eq!(performed.released, Some(true));
        let (lifted_at, lift) = *pad.sent.last().expect("the lift was sent");
        assert!(matches!(lift, Report::Lift(_)), "{lift:?}");
        assert!(
            lifted_at > ms(120) && lifted_at <= ms(1_120),
            "{lifted_at:?}"
        );
        assert_eq!(
            performed.problem(),
            Some((Problem::GestureDeadlineReached, None))
        );

        // The lift itself fails after a failed touch: `release_failed` comes first.
        let mut pad = TestPad::new(ms(1));
        pad.fails = Some(2);
        pad.lift_fails = true;
        let performed = on_a_runtime(perform(&mut pad, &swipe, ms(10_000), ms(11_000)));
        assert_eq!(performed.released, Some(false));
        assert_eq!(
            performed.problem(),
            Some((Problem::ReleaseFailed, Some(ErrorKind::ConnectionFailed)))
        );

        // Completed: every touch, then the lift at the planned end, where the swipe ended.
        let mut pad = TestPad::new(Duration::ZERO);
        let performed = on_a_runtime(perform(&mut pad, &swipe, ms(10_000), ms(11_000)));
        assert_eq!(performed.reports, 5);
        assert_eq!(pad.sent.last(), Some(&(ms(64), Report::Lift(at(3_200, 0)))));
        assert_eq!(performed.problem(), None);

        // The clearing fails: nothing pressed, nothing to lift.
        let mut pad = TestPad::new(ms(1));
        pad.fails = Some(0);
        let performed = on_a_runtime(perform(&mut pad, &swipe, ms(10_000), ms(11_000)));
        assert!(pad.sent.is_empty());
        assert!(!performed.cleared && !performed.pressed);
        assert_eq!(performed.released, None);
        assert_eq!(
            performed.problem(),
            Some((Problem::ReleaseAllFailed, Some(ErrorKind::ConnectionFailed)))
        );
        assert_eq!(
            Report::LiftAll
                .contacts()
                .iter()
                .map(|c| (c.0, c.1))
                .collect::<Vec<_>>(),
            [(0, false), (1, false), (2, false), (3, false), (4, false)]
        );
        assert_eq!(
            Report::Lift(at(5, 6)).contacts(),
            [(IDENTITY, false, at(5, 6))]
        );
    }

    /// (ACIB-FRONT) `release` with nothing pressed and no stream left on by an earlier run: its
    /// command line takes the device and a `--timeout-ms` longer than the reserve, and nothing
    /// else; its runner sends the clearing alone, one report lifting every identity, and nothing
    /// else (no press, no touch, no lift of a contact of its own); and its line, its own stream
    /// started and every stream stopped, answers `cleared` true and `stopped` true and no problem
    /// (status 0), whatever was held or on before it. A clearing the library fails answers
    /// `release_all_failed`, one its deadline comes before `no_time_left`, nothing sent.
    #[test]
    fn release_with_nothing_pressed_and_no_stream_left_on_succeeds() {
        use crate::answer::{Line, Part, ReleaseLine, StreamFacts};
        fn request(line: &[&str]) -> Option<Request> {
            let arguments: Vec<String> =
                line.iter().map(|argument| (*argument).to_owned()).collect();
            args::parse(&arguments).map(|invocation| invocation.request)
        }
        assert_eq!(
            request(&["release", "--device", "4"]),
            Some(Request::Release {
                device: Target::Number(4),
                streams: Streams::AudioVideo,
            })
        );
        let over_reserve = (RESERVE_MS + 1).to_string();
        let reserve = RESERVE_MS.to_string();
        assert!(
            request(&[
                "release",
                "--device",
                "4",
                "--timeout-ms",
                over_reserve.as_str()
            ])
            .is_some()
        );
        let refused: Vec<Vec<&str>> = vec![
            vec!["release"],
            vec!["release", "--device", "4", "--timeout-ms", reserve.as_str()],
            vec!["release", "--device", "4", "--at", "1,1"],
            vec!["release", "--device", "4", "--bundle", "com.example.app"],
            vec!["release", "--device", "4", "--wait-ms", "10"],
            vec!["release", "--device", "4", "--expect", "portrait"],
        ];
        for line in refused {
            assert_eq!(request(&line), None, "{line:?}");
        }

        // Nothing held: the clearing alone, sent by its deadline.
        let mut pad = TestPad::new(ms(3));
        let cleared = on_a_runtime(release_all(&mut pad, ms(1_000)));
        assert_eq!(pad.sent, [(ms(3), Report::LiftAll)]);
        assert_eq!(pad.phases, [Phase::Clearing]);
        assert_eq!(
            cleared,
            Cleared {
                cleared: true,
                error_kind: None
            }
        );
        assert_eq!(cleared.problem(), None);
        let line = Line::Release(ReleaseLine {
            command: CommandName::Release,
            device: 4,
            streams: None,
            cleared: cleared.cleared,
            clear_error_kind: cleared.error_kind,
            stream: StreamFacts {
                start_sent: true,
                audio_started: true,
                video_started: true,
                stopped: Some(true),
                stop_error_kind: None,
                audio_datagrams: 0,
                video_datagrams: 0,
            },
            stopped_status: Some(Part::answered(&serde_json::json!({"running": false}))),
            problem: None,
            error_kind: None,
            stage_ms: None,
        });
        assert_eq!(
            serde_json::to_string(&line).expect("a line serializes"),
            r#"{"command":"release","device":4,"cleared":true,"stream":{"start_sent":true,"audio_started":true,"video_started":true,"stopped":true,"audio_datagrams":0,"video_datagrams":0},"stopped_status":{"outcome":"answered","shape":{"kind":"dictionary","count":1,"members":[{"name":"running","kind":"boolean","value":false}]}}}"#
        );
        assert!(line.answered());

        // The library fails the clearing: nothing sent, `release_all_failed`.
        let mut pad = TestPad::new(ms(1));
        pad.fails = Some(0);
        let failed = on_a_runtime(release_all(&mut pad, ms(1_000)));
        assert!(pad.sent.is_empty());
        assert_eq!(
            failed.problem(),
            Some((Problem::ReleaseAllFailed, Some(ErrorKind::ConnectionFailed)))
        );
        // Its deadline comes before it is sent: nothing sent, `no_time_left`.
        let mut pad = TestPad::new(ms(5));
        let late = on_a_runtime(release_all(&mut pad, ms(4)));
        assert!(pad.sent.is_empty());
        assert_eq!(late.problem(), Some((Problem::NoTimeLeft, None)));
    }
}

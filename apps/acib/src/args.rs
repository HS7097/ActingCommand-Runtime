// SPDX-License-Identifier: AGPL-3.0-only

//! The command line of `acib` (board #479, ACIB-0 to ACIB-3):
//!
//! ```text
//! acib devices     [--key-salt-env <NAME> [--binding-salt-env <NAME2>]] [--timeout-ms <ms>]
//! acib info        <device>                                [--timeout-ms <ms>]
//! acib services    <device> [--service <name>]             [--timeout-ms <ms>]
//! acib images      <device>                                [--timeout-ms <ms>]
//! acib apps        <device> --contains <text> [--max-matching <m>] [--timeout-ms <ms>]
//! acib screenshot  <device> --out <file|-> [--via <way>]   [--timeout-ms <ms>]
//! acib orientation <device> [--via <reader>] [--usb-only]  [--timeout-ms <ms>]
//! acib running     <device> --bundle <id>                  [--timeout-ms <ms>]
//! acib launch      <device> --bundle <id> [--relaunch] [--via <launcher>] [--timeout-ms <ms>]
//! acib stop        <device> --bundle <id> [--via appservice] [--signal <signal>] [--wait-ms <ms>]
//!                  [--timeout-ms <ms>]
//! acib stop        <device> --bundle <id> --via <kill> [--wait-ms <ms>] [--timeout-ms <ms>]
//! acib probe       <device> [--wait-ms <ms>]               [--timeout-ms <ms>]
//! acib hid-probe   <device> [--usb-only] [--wait-ms <ms>]  [--timeout-ms <ms>]
//! acib stream      <device> [--hold-ms <ms>] [--streams <s>]
//!                  [--leave-on|--usb-only [--verify-decode]] [--timeout-ms <ms>]
//! acib tap         <device> <frame> --at <x,y> [--repeat <n> [--every-ms <ms>]] [<ways>]
//!                  [--timeout-ms <ms>]
//! acib long-tap    <device> <frame> --at <x,y> [--hold-ms <ms>] [<ways>] [--timeout-ms <ms>]
//! acib swipe       <device> <frame> --from <x,y> --to <x,y> [--duration-ms <ms>] [<ways>]
//!                  [--timeout-ms <ms>]
//! acib drag        <device> <frame> --points <x,y;x,y;…> --segment-ms <ms,…> [--pauses-ms <ms,…>]
//!                  [<ways>] [--timeout-ms <ms>]
//! acib release     <device> [--streams <s>]                [--timeout-ms <ms>]
//! acib front       <device> --bundle <id> --expect <shape> [--timeout-ms <ms>]
//! acib app-state-probe <device> --bundle <id> [--wait-ms <ms>] [--timeout-ms <ms>]
//! ```
//!
//! (ACIB-FRONT) `<shape>` is `portrait` or `landscape` ([`Expected`]); `--expect` is `front`'s
//! alone. `release` takes no option but the device, (ACIB-WAYS) `--streams`, and a `--timeout-ms`
//! longer than the reserve the touch commands keep ([`gesture::RESERVE_MS`]). `app-state-probe`
//! takes `--wait-ms` as
//! `probe` does.
//!
//! (ACIB-WAYS) `<s>` is `audio_video` (the default) or `video` ([`gesture::Streams`]); `<ways>` is
//! any of `--streams <s>`, `--clearing <on|off>` (default `on`) and `--stream <own|kept>` (default
//! `own`), `--stream kept` without `--streams`; `--leave-on` is a flag without a value, `stream`'s
//! alone. `tap` alone takes `--repeat <n>` (1 to [`gesture::MAX_REPEAT`], default 1) and, beside a
//! `--repeat` above 1, `--every-ms <ms>` ([`gesture::MIN_EVERY_MS`] to [`gesture::MAX_EVERY_MS`],
//! default [`gesture::DEFAULT_EVERY_MS`]): its presses at one point in one run. A command line that
//! names none of them asks what it asked before.
//!
//! (ACIB-TOUCH) `<frame>` is `--frame <width>x<height> --orientation <o>`, the frame the pixels
//! are of and how it is read (`portrait`, `landscape_right` or `landscape_left`); what the touch
//! commands take is judged in `gesture.rs` ([`gesture::touch_request`], [`gesture::stream_hold`]):
//! a point outside the frame, a gesture longer than its bound or, with the reserve kept for its
//! lift and the stream's stop, longer than `--timeout-ms`, is refused. `hid-probe` takes
//! `--wait-ms` as `probe` does.
//!
//! (ACIB-3b, second round) `<name>` is one remote service's name as the discovery handshake
//! lists it (ASCII letters and digits, `.`, `-` and `_`); `--wait-ms` is how long `probe` waits
//! for each of its ways (1 to [`MAX_WAIT_MS`], default [`DEFAULT_WAIT_MS`]). (ACIB-3d) `<kill>`
//! is one of the words of [`StopWay`], the way `stop` sends its kill requests (ACIB-DEFAULT: only
//! when `--via` names it); of `stop`, `--wait-ms` is how long it waits for the answers to them, of
//! a way that asks for answers (1 to [`MAX_WAIT_MS`], default [`DEFAULT_KILL_WAIT_MS`]).
//!
//! (ACIB-APPSVC) `<launcher>` is `appservice` ([`ServiceWay`]: CoreDevice's application service)
//! or `instruments` (the instruments server's process control). `stop --via appservice` ends each
//! process by the application service's signal in place of a kill request, `<signal>` one of the
//! words of [`Signal`] (default [`DEFAULT_SIGNAL`]), and its `--wait-ms` is how long it waits for
//! the answers to the signals, in all. (ACIB-DEFAULT, since 0.12.132) The application service is
//! the default of both: `launch` and `stop` without `--via` ask what `--via appservice` asks, and
//! `stop` without `--via` and without `--signal` sends `kill`; `--signal` is taken beside `stop` of
//! the application service alone (without `--via` or with `--via appservice`). `launch --via
//! instruments` and `stop --via <kill>`, the defaults of before, ask what they asked before.
//!
//! `<device>` is `--device <n>`, the device's usbmuxd session number as `acib devices` lists
//! it, or, in its place, `--device-key <key> --key-salt-env <NAME>`: the listed device whose
//! key under the salt of the environment variable `NAME` is `<key>` (`sha256:` and 64 lowercase
//! hexadecimal digits). `devices` takes `--key-salt-env` alone to add each row's key, and
//! `--binding-salt-env` only beside it. `<text>` is what the bundle identifiers asked for hold,
//! at least three characters. `<m>` is the most identifiers `apps` names (1 to
//! [`MAX_MATCHING_LIMIT`]). `<file>` is where the picture is written, a path that must not exist
//! yet, and `-` the standard output ([`Out`]). `<way>` is one of the words of [`Way`] (default
//! [`DEFAULT_WAY`]), `<reader>` one of [`Reader`]'s (default: each in turn). `<id>` is one
//! bundle identifier, written in the characters Apple allows in one (ASCII letters and digits,
//! `-` and `.`). `--relaunch` is a flag without a value, taken by `launch` alone. Anything else
//! is refused with `command_line_invalid`: an option given twice, `--device` beside
//! `--device-key`, either of `--device-key` and `--key-salt-env` without the other, a key or a
//! variable name that cannot be one, a bundle identifier that cannot be one, an option the
//! command does not take.
//! `--usb-only` requires the key and salt variable on `hid-probe`, `stream`, `orientation` or one of
//! the four gestures ([`USB_ONLY_COMMANDS`]), never a mux number or `--leave-on`. Only
//! `stream --usb-only` takes `--verify-decode`.

use crate::answer::{CommandName, Expected, Reader, ServiceWay, Signal, StopWay, Way};
use crate::gesture::{self, StreamWays, Streams, TouchOptions, TouchRequest};
use crate::key;
use crate::redact;

/// How long a command may take when `--timeout-ms` does not say.
pub const DEFAULT_TIMEOUT_MS: u64 = 30_000;
/// The fewest characters `--contains` takes: `apps` answers what was asked for, never the
/// whole list.
pub const SHORTEST_CONTAINS: usize = 3;
/// The most bundle identifiers `apps` names when `--max-matching` does not say: more matching
/// ones answer `too_many_matching` with the counts alone.
pub const DEFAULT_MAX_MATCHING: usize = 5;
/// The largest bound `--max-matching` takes: a larger one is refused with
/// `command_line_invalid`, so no call names more identifiers than this.
pub const MAX_MATCHING_LIMIT: usize = 20;
/// The way `screenshot` takes its picture when `--via` does not say: the screen capture
/// service, which answers one request with a picture in the format asked for.
pub const DEFAULT_WAY: Way = Way::ScreenCapture;
/// The `--out` that names the standard output in place of a file.
pub const STANDARD_OUTPUT: &str = "-";
/// The flag of `launch` that ends the application first; it takes no value.
const RELAUNCH: &str = "--relaunch";
/// (ACIB-WAYS) The flag of `stream` that leaves the stream on; it takes no value.
const LEAVE_ON: &str = "--leave-on";
/// The commands that take `--usb-only`, a flag without a value: the two that read or show the screen
/// stream, and (since 0.12.205) the read before a gesture and the gestures.
const USB_ONLY_COMMANDS: [&str; 7] = [
    "hid-probe",
    "stream",
    "orientation",
    "tap",
    "long-tap",
    "swipe",
    "drag",
];
/// How long `probe` waits for each way when `--wait-ms` does not say.
pub const DEFAULT_WAIT_MS: u64 = 4_000;
/// (ACIB-3d) How long `stop` waits for the answers to its kill requests, of a way that asks for
/// them, when `--wait-ms` does not say; (ACIB-APPSVC) of the application service, for the answers
/// to its signals, in all.
pub const DEFAULT_KILL_WAIT_MS: u64 = 5_000;
/// (ACIB-APPSVC) The word of `launch`'s way through the instruments server's process control;
/// (ACIB-DEFAULT) the default up to 0.12.131, taken since only when `--via` names it: the same
/// request and the same line as before.
const LAUNCH_BY_INSTRUMENTS: &str = "instruments";
/// (ACIB-APPSVC) The signal `stop` of the application service sends when `--signal` does not say
/// (the coordinator's ruling): `kill`; (ACIB-DEFAULT) of `stop` without `--via` too.
pub const DEFAULT_SIGNAL: Signal = Signal::Kill;
/// The longest wait `--wait-ms` takes.
pub const MAX_WAIT_MS: u64 = 120_000;
/// The longest service name `--service` takes.
const LONGEST_SERVICE_NAME: usize = 240;

/// The device a command asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// `--device <n>`: the usbmuxd session number `acib devices` lists.
    Number(u32),
    /// `--device-key <key> --key-salt-env <NAME>`: the listed device whose key under the salt of
    /// the environment variable `salt_variable` is `key`.
    Key {
        key: String,
        salt_variable: String,
        usb_only: bool,
    },
}

impl Target {
    pub fn usb_only(&self) -> bool {
        matches!(self, Self::Key { usb_only: true, .. })
    }
}

/// The environment variables `devices` reads the salts of its keys from: `device_key` under the
/// first, `binding_key` under the second when it is given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyVariables {
    pub key: String,
    pub binding: Option<String>,
}

/// Where `screenshot` puts the picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    /// A new file at this path.
    File(String),
    /// The standard output, after the line (`--out -`, which the line names as `"out": "-"`):
    /// no file is written.
    Stdout,
}

/// What a command line asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Devices(Option<KeyVariables>),
    Info(Target),
    Services(Target),
    Images(Target),
    Apps {
        device: Target,
        contains: String,
        max_matching: usize,
    },
    Screenshot {
        device: Target,
        out: Out,
        via: Way,
    },
    /// `orientation`: the reader `--via` names, or each reader in turn.
    Orientation {
        device: Target,
        via: Option<Reader>,
    },
    /// `running`: whether the bundle is installed and runs, and its processes' pids.
    Running {
        device: Target,
        bundle: String,
    },
    /// `launch` (ACIB-DEFAULT: `launch --via instruments`): the bundle launched by the instruments
    /// server's process control, ended first when `relaunch` says so.
    Launch {
        device: Target,
        bundle: String,
        relaunch: bool,
    },
    /// `stop` (ACIB-DEFAULT: `stop --via <kill>`): the application's own processes ended (not its
    /// extensions'), (ACIB-3d) their kill requests sent the way `via` names, their answers, of a
    /// way that asks for them, waited for `wait_ms`.
    Stop {
        device: Target,
        bundle: String,
        via: StopWay,
        wait_ms: u64,
    },
    /// (ACIB-APPSVC) `launch --via appservice`, (ACIB-DEFAULT) and `launch` without `--via`: the
    /// bundle launched by CoreDevice's application service, ended first when `relaunch` says so.
    LaunchByService {
        device: Target,
        bundle: String,
        relaunch: bool,
    },
    /// (ACIB-APPSVC) `stop --via appservice`, (ACIB-DEFAULT) and `stop` without `--via`: the
    /// application's own processes ended by the application service's signal `signal`, its answers
    /// waited for `wait_ms` in all.
    StopBySignal {
        device: Target,
        bundle: String,
        signal: Signal,
        wait_ms: u64,
    },
    /// `services --service <name>`: what the discovery handshake says of one service.
    ServiceByName {
        device: Target,
        name: String,
    },
    /// `probe`: the ways of asking the application service, each waited for `wait_ms`.
    Probe {
        device: Target,
        wait_ms: u64,
    },
    /// (ACIB-TOUCH) `hid-probe`: the display service's two read-only answers and the HID service's
    /// list of surfaces, each waited for `wait_ms`.
    HidProbe {
        device: Target,
        wait_ms: u64,
    },
    /// (ACIB-TOUCH) `stream`: the screen's media stream started, held `hold_ms`, stopped;
    /// (ACIB-WAYS) of the legs `ways` names, and left on when it says so.
    Stream {
        device: Target,
        hold_ms: u64,
        ways: StreamWays,
        verify_decode: bool,
    },
    /// (ACIB-TOUCH) `tap`, `long-tap`, `swipe` or `drag`: one gesture.
    Touch {
        device: Target,
        touch: TouchRequest,
    },
    /// (ACIB-FRONT) `release`: every contact lifted and the stream stopped, no gesture;
    /// (ACIB-WAYS) its own stream of the legs `streams` names.
    Release {
        device: Target,
        streams: Streams,
    },
    /// (ACIB-FRONT) `front`: whether the bundle's application runs and the interface orientation
    /// is of the shape `expect`.
    Front {
        device: Target,
        bundle: String,
        expect: Expected,
    },
    /// (ACIB-FRONT) `app-state-probe`: the application state notifications listened to for
    /// `wait_ms`, the bundle's alone kept.
    AppStateProbe {
        device: Target,
        bundle: String,
        wait_ms: u64,
    },
}

impl Request {
    /// The command's name.
    pub fn name(&self) -> CommandName {
        match self {
            Self::Devices(_) => CommandName::Devices,
            Self::Info(_) => CommandName::Info,
            Self::Services(_) => CommandName::Services,
            Self::Images(_) => CommandName::Images,
            Self::Apps { .. } => CommandName::Apps,
            Self::Screenshot { .. } => CommandName::Screenshot,
            Self::Orientation { .. } => CommandName::Orientation,
            Self::Running { .. } => CommandName::Running,
            Self::Launch { .. } | Self::LaunchByService { .. } => CommandName::Launch,
            Self::Stop { .. } | Self::StopBySignal { .. } => CommandName::Stop,
            Self::ServiceByName { .. } => CommandName::Services,
            Self::Probe { .. } => CommandName::Probe,
            Self::HidProbe { .. } => CommandName::HidProbe,
            Self::Stream { .. } => CommandName::Stream,
            Self::Touch { touch, .. } => touch.command,
            Self::Release { .. } => CommandName::Release,
            Self::Front { .. } => CommandName::Front,
            Self::AppStateProbe { .. } => CommandName::AppStateProbe,
        }
    }

    /// The device number the command line names, if it names one (`--device`; a device named
    /// by its key has its number only once it is found).
    pub fn device(&self) -> Option<u32> {
        match self.target()? {
            Target::Number(number) => Some(*number),
            Target::Key { .. } => None,
        }
    }

    /// The device the command asks, if it asks one.
    pub fn target(&self) -> Option<&Target> {
        match self {
            Self::Devices(_) => None,
            Self::Info(device)
            | Self::Services(device)
            | Self::Images(device)
            | Self::Apps { device, .. }
            | Self::Screenshot { device, .. }
            | Self::Orientation { device, .. }
            | Self::Running { device, .. }
            | Self::Launch { device, .. }
            | Self::Stop { device, .. }
            | Self::LaunchByService { device, .. }
            | Self::StopBySignal { device, .. }
            | Self::ServiceByName { device, .. }
            | Self::Probe { device, .. }
            | Self::HidProbe { device, .. }
            | Self::Stream { device, .. }
            | Self::Touch { device, .. }
            | Self::Release { device, .. }
            | Self::Front { device, .. }
            | Self::AppStateProbe { device, .. } => Some(device),
        }
    }

    /// The way the command takes a picture, if it takes one.
    pub fn via(&self) -> Option<Way> {
        match self {
            Self::Screenshot { via, .. } => Some(*via),
            Self::Devices(_)
            | Self::Info(_)
            | Self::Services(_)
            | Self::Images(_)
            | Self::Apps { .. }
            | Self::Orientation { .. }
            | Self::Running { .. }
            | Self::Launch { .. }
            | Self::Stop { .. }
            | Self::LaunchByService { .. }
            | Self::StopBySignal { .. }
            | Self::ServiceByName { .. }
            | Self::Probe { .. }
            | Self::HidProbe { .. }
            | Self::Stream { .. }
            | Self::Touch { .. }
            | Self::Release { .. }
            | Self::Front { .. }
            | Self::AppStateProbe { .. } => None,
        }
    }

    /// (ACIB-3d) The way `stop` sends its kill requests; `None` of every other command
    /// (ACIB-APPSVC: and of `stop --via appservice`, which sends none: [`Request::service_way`]).
    pub fn stop_way(&self) -> Option<StopWay> {
        match self {
            Self::Stop { via, .. } => Some(*via),
            Self::Devices(_)
            | Self::Info(_)
            | Self::Services(_)
            | Self::Images(_)
            | Self::Apps { .. }
            | Self::Screenshot { .. }
            | Self::Orientation { .. }
            | Self::Running { .. }
            | Self::Launch { .. }
            | Self::LaunchByService { .. }
            | Self::StopBySignal { .. }
            | Self::ServiceByName { .. }
            | Self::Probe { .. }
            | Self::HidProbe { .. }
            | Self::Stream { .. }
            | Self::Touch { .. }
            | Self::Release { .. }
            | Self::Front { .. }
            | Self::AppStateProbe { .. } => None,
        }
    }

    /// (ACIB-APPSVC) The application service, of `launch` and `stop` given `--via appservice`
    /// (ACIB-DEFAULT: or no `--via`); `None` of every other command line.
    pub fn service_way(&self) -> Option<ServiceWay> {
        match self {
            Self::LaunchByService { .. } | Self::StopBySignal { .. } => {
                Some(ServiceWay::AppService)
            }
            Self::Devices(_)
            | Self::Info(_)
            | Self::Services(_)
            | Self::Images(_)
            | Self::Apps { .. }
            | Self::Screenshot { .. }
            | Self::Orientation { .. }
            | Self::Running { .. }
            | Self::Launch { .. }
            | Self::Stop { .. }
            | Self::ServiceByName { .. }
            | Self::Probe { .. }
            | Self::HidProbe { .. }
            | Self::Stream { .. }
            | Self::Touch { .. }
            | Self::Release { .. }
            | Self::Front { .. }
            | Self::AppStateProbe { .. } => None,
        }
    }
}

/// A parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invocation {
    pub request: Request,
    /// The time the whole command may take, in milliseconds (at least 1).
    pub timeout_ms: u64,
}

/// The options of a command line, each given once at most.
#[derive(Default)]
struct Options {
    usb_only: bool,
    verify_decode: bool,
    device: Option<u32>,
    device_key: Option<String>,
    key_salt: Option<String>,
    binding_salt: Option<String>,
    timeout_ms: Option<u64>,
    contains: Option<String>,
    max_matching: Option<usize>,
    out: Option<Out>,
    via: Option<String>,
    bundle: Option<String>,
    relaunch: bool,
    service: Option<String>,
    wait_ms: Option<u64>,
    /// (ACIB-FRONT) `front`'s `--expect`, as given.
    expect: Option<String>,
    /// (ACIB-APPSVC) `stop --via appservice`'s `--signal`, as given.
    signal: Option<String>,
    /// (ACIB-TOUCH) The options only the touch commands take.
    touch: TouchOptions,
}

/// The command line after the program's name; `None` when it is not one of the twenty commands
/// with their options (an option given twice, an unknown option, a number that is not one, a
/// text too short, a bound of 0 or above [`MAX_MATCHING_LIMIT`], an empty `--out`, a way or a
/// reader that is not one of its command's words, a key that is not written as a key, a
/// variable name that is empty or holds `=` or NUL, a bundle identifier that is not written as
/// one, `--device` beside `--device-key`, one of `--device-key` and `--key-salt-env` without
/// the other, `--binding-salt-env` without `--key-salt-env` or on another command than
/// `devices`, `--relaunch` on another command than `launch`, `--service` on another command than
/// `services` or not written as a service's name, `--wait-ms` on another command than `probe`
/// and (ACIB-3d) `stop` or outside 1 to [`MAX_WAIT_MS`]; ACIB-TOUCH: or `hid-probe`; the six touch
/// commands and their options, the options on another command, and what `gesture.rs` refuses of
/// them; ACIB-FRONT: `release` with any option but the device or a `--timeout-ms` not longer than
/// [`gesture::RESERVE_MS`], `front` without `--bundle` or without `--expect` of a word of
/// [`Expected`], `--expect` on another command, `app-state-probe` without `--bundle`; ACIB-WAYS:
/// `--streams`, `--clearing` or `--stream` of a word not theirs or on a command that does not take
/// it, `--leave-on` on another command than `stream`, `--stream kept` beside `--streams`;
/// ACIB-APPSVC: `launch`'s `--via` of a word other than `instruments` and `appservice`, `--signal`
/// of a word not [`Signal`]'s or beside anything but `stop` of the application service,
/// ACIB-DEFAULT: without `--via` or with `--via appservice`). Every option but
/// `--relaunch`, `--usb-only`, `--verify-decode` and (ACIB-WAYS) `--leave-on` takes the argument after it
/// as its value, whatever it is.
pub fn parse(arguments: &[String]) -> Option<Invocation> {
    let (command, given) = arguments.split_first()?;
    let mut options = Options::default();
    let mut rest = given.iter();
    while let Some(option) = rest.next() {
        if option == "--verify-decode" {
            if options.verify_decode || command != "stream" {
                return None;
            }
            options.verify_decode = true;
            continue;
        }
        if option == "--usb-only" {
            if options.usb_only || !USB_ONLY_COMMANDS.contains(&command.as_str()) {
                return None;
            }
            options.usb_only = true;
            continue;
        }
        if option.as_str() == RELAUNCH {
            if options.relaunch {
                return None;
            }
            options.relaunch = true;
            continue;
        }
        if option.as_str() == LEAVE_ON {
            if options.touch.leave_on {
                return None;
            }
            options.touch.leave_on = true;
            continue;
        }
        let value = rest.next()?;
        match option.as_str() {
            "--device" if options.device.is_none() => {
                options.device = Some(number::<u32>(value)?);
            }
            "--device-key" if options.device_key.is_none() => {
                options.device_key = Some(key_text(value)?);
            }
            "--key-salt-env" if options.key_salt.is_none() => {
                options.key_salt = Some(variable(value)?);
            }
            "--binding-salt-env" if options.binding_salt.is_none() => {
                options.binding_salt = Some(variable(value)?);
            }
            "--timeout-ms" if options.timeout_ms.is_none() => {
                options.timeout_ms = Some(number::<u64>(value).filter(|ms| *ms > 0)?);
            }
            "--contains" if options.contains.is_none() => options.contains = Some(text(value)?),
            "--max-matching" if options.max_matching.is_none() => {
                options.max_matching = Some(
                    number::<usize>(value)
                        .filter(|most| (1..=MAX_MATCHING_LIMIT).contains(most))?,
                );
            }
            "--out" if options.out.is_none() => options.out = Some(out(value)?),
            "--via" if options.via.is_none() => options.via = Some(value.clone()),
            "--bundle" if options.bundle.is_none() => options.bundle = Some(bundle(value)?),
            "--service" if options.service.is_none() => {
                options.service = Some(service_name(value)?);
            }
            "--wait-ms" if options.wait_ms.is_none() => {
                options.wait_ms =
                    Some(number::<u64>(value).filter(|ms| (1..=MAX_WAIT_MS).contains(ms))?);
            }
            "--expect" if options.expect.is_none() => options.expect = Some(value.clone()),
            "--signal" if options.signal.is_none() => options.signal = Some(value.clone()),
            option => touch_option(&mut options.touch, option, value)?,
        }
    }
    let timeout_ms = options.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS);
    let request = match command.as_str() {
        "devices" => devices(options)?,
        _ => on_a_device(command, options, timeout_ms)?,
    };
    Some(Invocation {
        request,
        timeout_ms,
    })
}

/// `devices`, which takes no option but the two salts' variables, the second only beside the
/// first.
fn devices(options: Options) -> Option<Request> {
    let Options {
        usb_only: false,
        verify_decode: false,
        device: None,
        device_key: None,
        key_salt,
        binding_salt,
        timeout_ms: _,
        contains: None,
        max_matching: None,
        out: None,
        via: None,
        bundle: None,
        relaunch: false,
        service: None,
        wait_ms: None,
        expect: None,
        signal: None,
        touch,
    } = options
    else {
        return None;
    };
    if !touch.is_empty() {
        return None;
    }
    match (key_salt, binding_salt) {
        (None, None) => Some(Request::Devices(None)),
        (Some(key), binding) => Some(Request::Devices(Some(KeyVariables { key, binding }))),
        (None, Some(_)) => None,
    }
}

/// A command on one device: `--device`, or `--device-key` with `--key-salt-env`, and the
/// command's own options; (ACIB-TOUCH) of a touch command, judged against `timeout_ms`.
fn on_a_device(command: &str, options: Options, timeout_ms: u64) -> Option<Request> {
    let Options {
        usb_only,
        verify_decode,
        device,
        device_key,
        key_salt,
        binding_salt: None,
        timeout_ms: _,
        contains,
        max_matching,
        out,
        via,
        bundle,
        relaunch,
        service,
        wait_ms,
        expect,
        signal,
        touch,
    } = options
    else {
        return None;
    };
    // (ACIB-APPSVC) `--signal`, a word of [`Signal`]; taken beside `stop --via appservice` alone
    // (checked once the request is known, below).
    let signal = match signal {
        None => None,
        Some(word) => Some(Signal::from_word(&word)?),
    };
    if verify_decode && (!usb_only || timeout_ms > DEFAULT_TIMEOUT_MS) {
        return None;
    }
    let target = match (device, device_key, key_salt) {
        (Some(number), None, None) if !usb_only => Target::Number(number),
        (None, Some(key), Some(salt_variable)) if !usb_only || !touch.leave_on => Target::Key {
            key,
            salt_variable,
            usb_only,
        },
        _ => return None,
    };
    // (ACIB-TOUCH) The options of the touch commands, which no other command takes; (ACIB-WAYS)
    // `release` takes `--streams` alone of them (`gesture::release_streams`).
    let touching = matches!(
        command,
        "stream" | "tap" | "long-tap" | "swipe" | "drag" | "release"
    );
    if !touching && !touch.is_empty() {
        return None;
    }
    // (ACIB-FRONT) `--expect`, which `front` alone takes, and requires.
    let expected = match (command, expect) {
        ("front", Some(word)) => Some(Expected::from_word(&word)?),
        (_, None) => None,
        (_, Some(_)) => return None,
    };
    // The options only `services` (`--service`) and `probe` and (ACIB-3d) `stop` (`--wait-ms`)
    // take, and the others.
    let own = (service, wait_ms);
    let request = match (
        command,
        contains,
        max_matching,
        out,
        via,
        bundle,
        relaunch,
        own,
    ) {
        ("info", None, None, None, None, None, false, (None, None)) => Request::Info(target),
        ("services", None, None, None, None, None, false, (None, None)) => {
            Request::Services(target)
        }
        ("services", None, None, None, None, None, false, (Some(name), None)) => {
            Request::ServiceByName {
                device: target,
                name,
            }
        }
        ("images", None, None, None, None, None, false, (None, None)) => Request::Images(target),
        ("apps", Some(contains), max_matching, None, None, None, false, (None, None)) => {
            Request::Apps {
                device: target,
                contains,
                max_matching: max_matching.unwrap_or(DEFAULT_MAX_MATCHING),
            }
        }
        ("screenshot", None, None, Some(out), via, None, false, (None, None)) => {
            Request::Screenshot {
                device: target,
                out,
                via: match via {
                    None => DEFAULT_WAY,
                    Some(word) => Way::from_word(&word)?,
                },
            }
        }
        ("orientation", None, None, None, via, None, false, (None, None)) => Request::Orientation {
            device: target,
            via: match via {
                None => None,
                Some(word) => Some(Reader::from_word(&word)?),
            },
        },
        ("running", None, None, None, None, Some(bundle), false, (None, None)) => {
            Request::Running {
                device: target,
                bundle,
            }
        }
        // (ACIB-DEFAULT) The application service, named or not; `--via instruments`, the default
        // of before, only when named.
        ("launch", None, None, None, via, Some(bundle), relaunch, (None, None)) => {
            match other_way(via.as_deref()) {
                None => Request::LaunchByService {
                    device: target,
                    bundle,
                    relaunch,
                },
                Some(LAUNCH_BY_INSTRUMENTS) => Request::Launch {
                    device: target,
                    bundle,
                    relaunch,
                },
                Some(_) => return None,
            }
        }
        ("stop", None, None, None, via, Some(bundle), false, (None, wait_ms)) => {
            let wait_ms = wait_ms.unwrap_or(DEFAULT_KILL_WAIT_MS);
            match other_way(via.as_deref()) {
                // (ACIB-APPSVC) The application service's signal in place of a kill request;
                // (ACIB-DEFAULT) named or not.
                None => Request::StopBySignal {
                    device: target,
                    bundle,
                    signal: signal.unwrap_or(DEFAULT_SIGNAL),
                    wait_ms,
                },
                // (ACIB-DEFAULT) A way of the kill requests, the default of before, only when
                // named.
                Some(word) => Request::Stop {
                    device: target,
                    bundle,
                    via: StopWay::from_word(word)?,
                    wait_ms,
                },
            }
        }
        ("probe", None, None, None, None, None, false, (None, wait_ms)) => Request::Probe {
            device: target,
            wait_ms: wait_ms.unwrap_or(DEFAULT_WAIT_MS),
        },
        ("hid-probe", None, None, None, None, None, false, (None, wait_ms)) => Request::HidProbe {
            device: target,
            wait_ms: wait_ms.unwrap_or(DEFAULT_WAIT_MS),
        },
        ("stream", None, None, None, None, None, false, (None, None)) => Request::Stream {
            device: target,
            hold_ms: gesture::stream_hold(&touch, timeout_ms)?,
            ways: gesture::stream_ways(&touch)?,
            verify_decode,
        },
        (
            "tap" | "long-tap" | "swipe" | "drag",
            None,
            None,
            None,
            None,
            None,
            false,
            (None, None),
        ) => Request::Touch {
            device: target,
            touch: gesture::touch_request(command, &touch, timeout_ms)?,
        },
        ("release", None, None, None, None, None, false, (None, None))
            if timeout_ms > gesture::RESERVE_MS =>
        {
            Request::Release {
                device: target,
                streams: gesture::release_streams(&touch)?,
            }
        }
        ("front", None, None, None, None, Some(bundle), false, (None, None)) => Request::Front {
            device: target,
            bundle,
            expect: expected?,
        },
        ("app-state-probe", None, None, None, None, Some(bundle), false, (None, wait_ms)) => {
            Request::AppStateProbe {
                device: target,
                bundle,
                wait_ms: wait_ms.unwrap_or(DEFAULT_WAIT_MS),
            }
        }
        _ => return None,
    };
    // (ACIB-APPSVC) `--signal` beside any other command line is refused.
    if signal.is_some() && !matches!(request, Request::StopBySignal { .. }) {
        return None;
    }
    Some(request)
}

/// (ACIB-DEFAULT) The word of the `--via` of `launch` or `stop` (`via`, as given) when it names
/// another way than the application service, their default; `None` without `--via` and with
/// `--via appservice`.
fn other_way(via: Option<&str>) -> Option<&str> {
    via.filter(|word| ServiceWay::from_word(word).is_none())
}

/// (ACIB-TOUCH) An option of the touch commands, `--hold-ms` and `--duration-ms` (ACIB-WAYS: and
/// `--repeat` and `--every-ms`) read as numbers, the others kept as given (ACIB-WAYS: `--streams`,
/// `--clearing` and `--stream` among them); `None` for another option, or one given twice.
fn touch_option(touch: &mut TouchOptions, option: &str, value: &str) -> Option<()> {
    let slot = match option {
        "--frame" => &mut touch.frame,
        "--orientation" => &mut touch.orientation,
        "--at" => &mut touch.at,
        "--from" => &mut touch.from,
        "--to" => &mut touch.to,
        "--points" => &mut touch.points,
        "--segment-ms" => &mut touch.segment_ms,
        "--pauses-ms" => &mut touch.pauses_ms,
        "--streams" => &mut touch.streams,
        "--clearing" => &mut touch.clearing,
        "--stream" => &mut touch.stream,
        "--hold-ms" => return once(&mut touch.hold_ms, number(value)?),
        "--duration-ms" => return once(&mut touch.duration_ms, number(value)?),
        "--repeat" => return once(&mut touch.repeat, number(value)?),
        "--every-ms" => return once(&mut touch.every_ms, number(value)?),
        _ => return None,
    };
    once(slot, value.to_owned())
}

/// `value` in `slot`, when `slot` holds none yet.
fn once<T>(slot: &mut Option<T>, value: T) -> Option<()> {
    if slot.is_some() {
        return None;
    }
    *slot = Some(value);
    Some(())
}

/// A decimal number of ASCII digits only (no sign, no space).
pub fn number<T: std::str::FromStr>(text: &str) -> Option<T> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// The text of `--contains`, when it has at least [`SHORTEST_CONTAINS`] characters.
fn text(value: &str) -> Option<String> {
    if value.chars().count() >= SHORTEST_CONTAINS {
        Some(value.to_owned())
    } else {
        None
    }
}

/// Where `--out` puts the picture: the standard output for `-`, else the file at the path, when
/// it is not empty (whether it exists is the command's to check; a file named `-` is `./-`).
fn out(value: &str) -> Option<Out> {
    match value {
        "" => None,
        STANDARD_OUTPUT => Some(Out::Stdout),
        path => Some(Out::File(path.to_owned())),
    }
}

/// The bundle identifier of `--bundle`, when it is written as one is.
fn bundle(value: &str) -> Option<String> {
    redact::is_bundle_identifier(value).then(|| value.to_owned())
}

/// The remote service's name of `--service`, when it is written as one is: not empty, not too
/// long, made only of ASCII letters and digits, `.`, `-` and `_`.
fn service_name(value: &str) -> Option<String> {
    let own_characters = value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    (!value.is_empty() && value.len() <= LONGEST_SERVICE_NAME && own_characters)
        .then(|| value.to_owned())
}

/// The key of `--device-key`, when it is written as a key is.
fn key_text(value: &str) -> Option<String> {
    key::is_key_text(value).then(|| value.to_owned())
}

/// The name of an environment variable a salt is read from, when a variable can have it: not
/// empty, without `=` and NUL. Whether it is set is the command's to read.
fn variable(value: &str) -> Option<String> {
    if value.is_empty() || value.contains(['=', '\0']) {
        None
    } else {
        Some(value.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &[&str]) -> Option<Invocation> {
        let arguments: Vec<String> = line.iter().map(|argument| (*argument).to_owned()).collect();
        parse(&arguments)
    }

    #[test]
    fn the_four_commands_parse_with_their_options() {
        assert_eq!(
            parsed(&["devices"]),
            Some(Invocation {
                request: Request::Devices(None),
                timeout_ms: DEFAULT_TIMEOUT_MS,
            })
        );
        assert_eq!(
            parsed(&["info", "--device", "3"]),
            Some(Invocation {
                request: Request::Info(Target::Number(3)),
                timeout_ms: DEFAULT_TIMEOUT_MS,
            })
        );
        assert_eq!(
            parsed(&["services", "--timeout-ms", "45000", "--device", "12"]),
            Some(Invocation {
                request: Request::Services(Target::Number(12)),
                timeout_ms: 45_000,
            })
        );
        assert_eq!(
            parsed(&["images", "--device", "0", "--timeout-ms", "1"]),
            Some(Invocation {
                request: Request::Images(Target::Number(0)),
                timeout_ms: 1,
            })
        );
        assert_eq!(
            parsed(&["devices", "--timeout-ms", "500"]).map(|invocation| invocation.timeout_ms),
            Some(500)
        );
    }

    #[test]
    fn every_other_command_line_is_refused() {
        let lines: &[&[&str]] = &[
            &[],
            &["help"],
            &["DEVICES"],
            &["devices", "--device", "3"],
            &["info"],
            &["info", "--device"],
            &["info", "--device", ""],
            &["info", "--device", "-1"],
            &["info", "--device", "+3"],
            &["info", "--device", "0x3"],
            &["info", "--device", " 3"],
            &["info", "--device", "4294967296"],
            &["info", "--device", "3", "--device", "3"],
            &["info", "--device", "3", "--timeout-ms", "0"],
            &[
                "info",
                "--device",
                "3",
                "--timeout-ms",
                "1",
                "--timeout-ms",
                "1",
            ],
            &["info", "--device", "3", "--verbose"],
            &["info", "--device=3"],
            &["services", "3"],
            &["images", "--device", "3", "extra"],
        ];
        for line in lines {
            assert_eq!(parsed(line), None, "{line:?}");
        }
    }

    /// `apps` needs `--device` and `--contains` of at least three characters (counted as
    /// characters, not bytes) and takes `--max-matching` of 1 to [`MAX_MATCHING_LIMIT`] (default
    /// [`DEFAULT_MAX_MATCHING`]); no other command takes `--contains` or `--max-matching`.
    #[test]
    fn the_apps_command_takes_a_text_of_three_characters_or_more() {
        assert_eq!(
            parsed(&["apps", "--device", "3", "--contains", "game"]),
            Some(Invocation {
                request: Request::Apps {
                    device: Target::Number(3),
                    contains: "game".to_owned(),
                    max_matching: DEFAULT_MAX_MATCHING,
                },
                timeout_ms: DEFAULT_TIMEOUT_MS,
            })
        );
        assert_eq!(
            parsed(&[
                "apps",
                "--contains",
                "Abc",
                "--timeout-ms",
                "9000",
                "--device",
                "4"
            ]),
            Some(Invocation {
                request: Request::Apps {
                    device: Target::Number(4),
                    contains: "Abc".to_owned(),
                    max_matching: DEFAULT_MAX_MATCHING,
                },
                timeout_ms: 9_000,
            })
        );
        assert_eq!(
            parsed(&["apps", "--device", "3", "--contains", "äöü"])
                .map(|invocation| invocation.request),
            Some(Request::Apps {
                device: Target::Number(3),
                contains: "äöü".to_owned(),
                max_matching: DEFAULT_MAX_MATCHING,
            })
        );
        for (bound, most) in [("1", 1), ("12", 12)] {
            assert_eq!(
                parsed(&[
                    "apps",
                    "--max-matching",
                    bound,
                    "--device",
                    "3",
                    "--contains",
                    "game"
                ])
                .map(|invocation| invocation.request),
                Some(Request::Apps {
                    device: Target::Number(3),
                    contains: "game".to_owned(),
                    max_matching: most,
                }),
                "--max-matching {bound}"
            );
        }
        let refused: &[&[&str]] = &[
            &["apps"],
            &["apps", "--device", "3"],
            &["apps", "--contains", "game"],
            &["apps", "--device", "3", "--contains"],
            &["apps", "--device", "3", "--contains", ""],
            &["apps", "--device", "3", "--contains", "ga"],
            &["apps", "--device", "3", "--contains", "äö"],
            &[
                "apps",
                "--device",
                "3",
                "--contains",
                "game",
                "--contains",
                "game",
            ],
            &["devices", "--contains", "game"],
            &["info", "--device", "3", "--contains", "game"],
            &["services", "--device", "3", "--contains", "game"],
            &["images", "--device", "3", "--contains", "game"],
            &[
                "apps",
                "--device",
                "3",
                "--contains",
                "game",
                "--max-matching",
                "0",
            ],
            &[
                "apps",
                "--device",
                "3",
                "--contains",
                "game",
                "--max-matching",
                "-1",
            ],
            &[
                "apps",
                "--device",
                "3",
                "--contains",
                "game",
                "--max-matching",
                "2",
                "--max-matching",
                "2",
            ],
            &["apps", "--device", "3", "--max-matching", "2"],
            &["images", "--device", "3", "--max-matching", "2"],
            &["devices", "--max-matching", "2"],
        ];
        for line in refused {
            assert_eq!(parsed(line), None, "{line:?}");
        }
    }

    /// `--max-matching` takes at most 20: exactly the limit is taken, one more (or any larger
    /// bound) is refused as a command line (`command_line_invalid`).
    #[test]
    fn max_matching_takes_its_limit_of_twenty_and_refuses_one_more() {
        let line = |bound| {
            parsed(&[
                "apps",
                "--device",
                "3",
                "--contains",
                "game",
                "--max-matching",
                bound,
            ])
        };
        assert_eq!(
            line("20").map(|invocation| invocation.request),
            Some(Request::Apps {
                device: Target::Number(3),
                contains: "game".to_owned(),
                max_matching: 20,
            })
        );
        for bound in ["21", "10000", "18446744073709551616"] {
            assert_eq!(line(bound), None, "--max-matching {bound}");
        }
    }

    #[test]
    fn a_request_names_its_command_and_its_device() {
        assert_eq!(Request::Devices(None).name(), CommandName::Devices);
        assert_eq!(Request::Devices(None).device(), None);
        assert_eq!(Request::Info(Target::Number(3)).name(), CommandName::Info);
        assert_eq!(Request::Services(Target::Number(4)).device(), Some(4));
        assert_eq!(
            Request::Images(Target::Number(5)).name(),
            CommandName::Images
        );
        assert_eq!(Request::Images(Target::Number(5)).device(), Some(5));
        assert_eq!(Request::Info(key_target()).device(), None);
        let orientation = Request::Orientation {
            device: Target::Number(7),
            via: None,
        };
        assert_eq!(orientation.name(), CommandName::Orientation);
        assert_eq!(orientation.device(), Some(7));
        assert_eq!(orientation.via(), None);
    }

    /// `screenshot` needs `--device` and a non-empty `--out`, takes `--via` with a word of
    /// [`Way`] (default [`DEFAULT_WAY`]) and `--timeout-ms`, in any order, and names its
    /// command, its device and its way.
    #[test]
    fn the_screenshot_command_takes_a_device_a_file_and_a_way() {
        assert_eq!(
            parsed(&["screenshot", "--device", "3", "--out", "screen.png"]),
            Some(Invocation {
                request: Request::Screenshot {
                    device: Target::Number(3),
                    out: Out::File("screen.png".to_owned()),
                    via: Way::ScreenCapture,
                },
                timeout_ms: DEFAULT_TIMEOUT_MS,
            })
        );
        for (word, way) in [
            ("screen_capture", Way::ScreenCapture),
            ("instruments", Way::Instruments),
        ] {
            assert_eq!(
                parsed(&[
                    "screenshot",
                    "--via",
                    word,
                    "--out",
                    "shots/one.png",
                    "--timeout-ms",
                    "60000",
                    "--device",
                    "4",
                ]),
                Some(Invocation {
                    request: Request::Screenshot {
                        device: Target::Number(4),
                        out: Out::File("shots/one.png".to_owned()),
                        via: way,
                    },
                    timeout_ms: 60_000,
                }),
                "--via {word}"
            );
        }
        let request = Request::Screenshot {
            device: Target::Number(6),
            out: Out::File("screen.png".to_owned()),
            via: Way::Instruments,
        };
        assert_eq!(request.name(), CommandName::Screenshot);
        assert_eq!(request.device(), Some(6));
        assert_eq!(request.via(), Some(Way::Instruments));
        assert_eq!(Request::Info(Target::Number(3)).via(), None);
        assert_eq!(Request::Devices(None).via(), None);
    }

    /// Every other `screenshot` line is refused, no other command takes `--out` or `--via`, and
    /// there is no command for the application in front (the library offers no way to ask).
    #[test]
    fn every_other_screenshot_line_is_refused() {
        let lines: &[&[&str]] = &[
            &["screenshot"],
            &["screenshot", "--device", "3"],
            &["screenshot", "--out", "screen.png"],
            &["screenshot", "--device", "3", "--out"],
            &["screenshot", "--device", "3", "--out", ""],
            &[
                "screenshot",
                "--device",
                "3",
                "--out",
                "a.png",
                "--out",
                "b.png",
            ],
            &[
                "screenshot",
                "--device",
                "3",
                "--out",
                "a.png",
                "--via",
                "instruments",
                "--via",
                "instruments",
            ],
            &[
                "screenshot",
                "--device",
                "3",
                "--out",
                "a.png",
                "--via",
                "SCREEN_CAPTURE",
            ],
            &[
                "screenshot",
                "--device",
                "3",
                "--out",
                "a.png",
                "--via",
                "screenshotr",
            ],
            &["screenshot", "--device", "3", "--out", "a.png", "--via", ""],
            &[
                "screenshot",
                "--device",
                "3",
                "--out",
                "a.png",
                "--contains",
                "game",
            ],
            &[
                "screenshot",
                "--device",
                "3",
                "--out",
                "a.png",
                "--max-matching",
                "2",
            ],
            &["devices", "--out", "a.png"],
            &["info", "--device", "3", "--out", "a.png"],
            &["images", "--device", "3", "--via", "instruments"],
            &[
                "apps",
                "--device",
                "3",
                "--contains",
                "game",
                "--out",
                "a.png",
            ],
            &["foreground", "--device", "3", "--is", "com.example.app"],
        ];
        for line in lines {
            assert_eq!(parsed(line), None, "{line:?}");
        }
    }

    use crate::key::tests::VECTOR_KEY;

    /// The variable name the tests give `--key-salt-env`.
    const SALT_VARIABLE: &str = "ACIB_TEST_KEY_SALT";

    /// The device named by [`VECTOR_KEY`] under the salt of [`SALT_VARIABLE`].
    fn key_target() -> Target {
        Target::Key {
            key: VECTOR_KEY.to_owned(),
            salt_variable: SALT_VARIABLE.to_owned(),
            usb_only: false,
        }
    }

    /// The request of `line`, when it parses.
    fn request(line: &[&str]) -> Option<Request> {
        parsed(line).map(|invocation| invocation.request)
    }

    /// Each command on a device takes `--device-key <key> --key-salt-env <NAME>` in place of
    /// `--device <n>`, the two in any order and among the command's other options.
    #[test]
    fn a_device_key_with_its_salt_variable_names_the_device_in_place_of_its_number() {
        let by_key = ["--device-key", VECTOR_KEY, "--key-salt-env", SALT_VARIABLE];
        let cases: Vec<(Vec<&str>, Request)> = vec![
            (vec!["info"], Request::Info(key_target())),
            (vec!["services"], Request::Services(key_target())),
            (vec!["images"], Request::Images(key_target())),
            (
                vec!["apps", "--contains", "game"],
                Request::Apps {
                    device: key_target(),
                    contains: "game".to_owned(),
                    max_matching: DEFAULT_MAX_MATCHING,
                },
            ),
            (
                vec!["screenshot", "--out", "screen.png"],
                Request::Screenshot {
                    device: key_target(),
                    out: Out::File("screen.png".to_owned()),
                    via: DEFAULT_WAY,
                },
            ),
            (
                vec!["orientation"],
                Request::Orientation {
                    device: key_target(),
                    via: None,
                },
            ),
        ];
        for (line, expected) in cases {
            let mut first = line.clone();
            first.extend(by_key);
            assert_eq!(request(&first), Some(expected.clone()), "{first:?}");
            let mut last = vec![line[0], "--key-salt-env", SALT_VARIABLE];
            last.extend(&line[1..]);
            last.extend(["--device-key", VECTOR_KEY]);
            assert_eq!(request(&last), Some(expected), "{last:?}");
        }
    }

    /// `--device` beside `--device-key` is refused, and so is either of `--device-key` and
    /// `--key-salt-env` without the other, a key not written as one, a variable name a variable
    /// cannot have, a flag given twice, `--binding-salt-env` on a command on a device, and a
    /// command on a device that names none.
    #[test]
    fn every_refused_pair_of_the_device_flags() {
        let digits = &VECTOR_KEY["sha256:".len()..];
        let upper = format!("sha256:{}", digits.to_uppercase());
        let short = format!("sha256:{}", &digits[1..]);
        let lines: Vec<Vec<&str>> = vec![
            vec![
                "info",
                "--device",
                "3",
                "--device-key",
                VECTOR_KEY,
                "--key-salt-env",
                SALT_VARIABLE,
            ],
            vec!["info", "--device", "3", "--device-key", VECTOR_KEY],
            vec!["info", "--device", "3", "--key-salt-env", SALT_VARIABLE],
            vec!["info", "--device-key", VECTOR_KEY],
            vec!["info", "--key-salt-env", SALT_VARIABLE],
            vec!["screenshot", "--device-key", VECTOR_KEY, "--out", "a.png"],
            vec!["orientation", "--key-salt-env", SALT_VARIABLE],
            vec![
                "info",
                "--device-key",
                upper.as_str(),
                "--key-salt-env",
                SALT_VARIABLE,
            ],
            vec![
                "info",
                "--device-key",
                short.as_str(),
                "--key-salt-env",
                SALT_VARIABLE,
            ],
            vec![
                "info",
                "--device-key",
                digits,
                "--key-salt-env",
                SALT_VARIABLE,
            ],
            vec!["info", "--device-key", "", "--key-salt-env", SALT_VARIABLE],
            vec!["info", "--device-key", VECTOR_KEY, "--key-salt-env", ""],
            vec!["info", "--device-key", VECTOR_KEY, "--key-salt-env", "A=B"],
            vec!["info", "--device-key", VECTOR_KEY, "--key-salt-env", "A\0B"],
            vec![
                "info",
                "--device-key",
                VECTOR_KEY,
                "--device-key",
                VECTOR_KEY,
                "--key-salt-env",
                SALT_VARIABLE,
            ],
            vec![
                "info",
                "--device-key",
                VECTOR_KEY,
                "--key-salt-env",
                SALT_VARIABLE,
                "--key-salt-env",
                SALT_VARIABLE,
            ],
            vec![
                "info",
                "--device-key",
                VECTOR_KEY,
                "--key-salt-env",
                SALT_VARIABLE,
                "--binding-salt-env",
                "ACIB_BINDING",
            ],
            vec![
                "info",
                "--device",
                "3",
                "--binding-salt-env",
                "ACIB_BINDING",
            ],
            vec!["orientation"],
        ];
        for line in lines {
            assert_eq!(parsed(&line), None, "{line:?}");
        }
    }

    /// `devices` takes `--key-salt-env` for each row's `device_key`, and `--binding-salt-env`
    /// for its `binding_key` only beside it; it takes neither `--device` nor `--device-key`.
    #[test]
    fn devices_takes_a_key_salt_variable_and_a_binding_salt_variable_beside_it() {
        assert_eq!(
            request(&["devices", "--key-salt-env", SALT_VARIABLE]),
            Some(Request::Devices(Some(KeyVariables {
                key: SALT_VARIABLE.to_owned(),
                binding: None,
            })))
        );
        assert_eq!(
            request(&[
                "devices",
                "--binding-salt-env",
                "ACIB_BINDING",
                "--timeout-ms",
                "900",
                "--key-salt-env",
                SALT_VARIABLE,
            ]),
            Some(Request::Devices(Some(KeyVariables {
                key: SALT_VARIABLE.to_owned(),
                binding: Some("ACIB_BINDING".to_owned()),
            })))
        );
        let refused: &[&[&str]] = &[
            &["devices", "--binding-salt-env", "ACIB_BINDING"],
            &["devices", "--key-salt-env", ""],
            &["devices", "--key-salt-env", "A=B"],
            &[
                "devices",
                "--key-salt-env",
                SALT_VARIABLE,
                "--binding-salt-env",
                "",
            ],
            &[
                "devices",
                "--key-salt-env",
                SALT_VARIABLE,
                "--key-salt-env",
                SALT_VARIABLE,
            ],
            &[
                "devices",
                "--key-salt-env",
                SALT_VARIABLE,
                "--binding-salt-env",
                "ACIB_BINDING",
                "--binding-salt-env",
                "ACIB_BINDING",
            ],
            &["devices", "--device-key", VECTOR_KEY],
            &[
                "devices",
                "--device-key",
                VECTOR_KEY,
                "--key-salt-env",
                SALT_VARIABLE,
            ],
            &[
                "devices",
                "--key-salt-env",
                SALT_VARIABLE,
                "--via",
                "springboard",
            ],
        ];
        for line in refused {
            assert_eq!(parsed(line), None, "{line:?}");
        }
    }

    /// `--out -` is the standard output; any other non-empty `--out` a file, `./-` the file
    /// named `-`.
    #[test]
    fn out_dash_is_the_standard_output() {
        let out_of = |value| match request(&["screenshot", "--device", "3", "--out", value]) {
            Some(Request::Screenshot { out, .. }) => Some(out),
            _ => None,
        };
        assert_eq!(out_of("-"), Some(Out::Stdout));
        assert_eq!(out_of("./-"), Some(Out::File("./-".to_owned())));
        assert_eq!(out_of("--"), Some(Out::File("--".to_owned())));
        assert_eq!(out_of(""), None);
        assert_eq!(
            request(&[
                "screenshot",
                "--out",
                "-",
                "--via",
                "instruments",
                "--device-key",
                VECTOR_KEY,
                "--key-salt-env",
                SALT_VARIABLE,
            ]),
            Some(Request::Screenshot {
                device: key_target(),
                out: Out::Stdout,
                via: Way::Instruments,
            })
        );
        assert_eq!(
            parsed(&["orientation", "--device", "3", "--out", "-"]),
            None
        );
    }

    /// `orientation` takes a device, `--via` with a word of [`Reader`] (without it: each reader
    /// in turn) and `--timeout-ms`; `--via` takes only its own command's words.
    #[test]
    fn the_orientation_command_takes_a_device_and_a_reader() {
        assert_eq!(
            parsed(&["orientation", "--device", "3"]),
            Some(Invocation {
                request: Request::Orientation {
                    device: Target::Number(3),
                    via: None,
                },
                timeout_ms: DEFAULT_TIMEOUT_MS,
            })
        );
        for (word, reader) in [
            ("springboard", Reader::Springboard),
            ("springboard_shim", Reader::SpringboardShim),
        ] {
            assert_eq!(
                parsed(&[
                    "orientation",
                    "--timeout-ms",
                    "8000",
                    "--via",
                    word,
                    "--device",
                    "5",
                ]),
                Some(Invocation {
                    request: Request::Orientation {
                        device: Target::Number(5),
                        via: Some(reader),
                    },
                    timeout_ms: 8_000,
                }),
                "--via {word}"
            );
        }
        let refused: &[&[&str]] = &[
            &["orientation", "--device", "3", "--via", ""],
            &["orientation", "--device", "3", "--via", "screen_capture"],
            &["orientation", "--device", "3", "--via", "SPRINGBOARD"],
            &["orientation", "--device", "3", "--via", "devicecontrol"],
            &[
                "orientation",
                "--device",
                "3",
                "--via",
                "springboard",
                "--via",
                "springboard",
            ],
            &["orientation", "--device", "3", "--contains", "game"],
            &["orientation", "--device", "3", "--max-matching", "2"],
            &["orientation", "--device", "3", "--out", "a.png"],
            &[
                "screenshot",
                "--device",
                "3",
                "--out",
                "a.png",
                "--via",
                "springboard",
            ],
            &["info", "--device", "3", "--via", "springboard"],
        ];
        for line in refused {
            assert_eq!(parsed(line), None, "{line:?}");
        }
    }

    /// The bundle the application commands' tests ask for.
    const BUNDLE: &str = "com.example.app";

    /// `running`, `launch` and `stop` take a device (by its number or by its key) and
    /// `--bundle`, in any order, with `--timeout-ms`; `launch` takes `--relaunch`, a flag
    /// without a value, anywhere among its options; each names its command and its device.
    /// (ACIB-3d) `stop` takes `--via` with a word of [`StopWay`] (ACIB-DEFAULT: each only when
    /// named; without `--via`, `launch` and `stop` take the application service, `stop` its
    /// [`DEFAULT_SIGNAL`]) and `--wait-ms` of 1 to [`MAX_WAIT_MS`] (without it:
    /// [`DEFAULT_KILL_WAIT_MS`]), in any order, and names its way; no other command has a way of
    /// `stop`.
    #[test]
    fn the_application_commands_take_a_device_and_a_bundle() {
        assert_eq!(
            parsed(&["running", "--device", "3", "--bundle", BUNDLE]),
            Some(Invocation {
                request: Request::Running {
                    device: Target::Number(3),
                    bundle: BUNDLE.to_owned(),
                },
                timeout_ms: DEFAULT_TIMEOUT_MS,
            })
        );
        assert_eq!(
            parsed(&[
                "stop",
                "--bundle",
                BUNDLE,
                "--timeout-ms",
                "9000",
                "--device",
                "4"
            ]),
            Some(Invocation {
                request: Request::StopBySignal {
                    device: Target::Number(4),
                    bundle: BUNDLE.to_owned(),
                    signal: DEFAULT_SIGNAL,
                    wait_ms: DEFAULT_KILL_WAIT_MS,
                },
                timeout_ms: 9_000,
            })
        );
        for way in StopWay::ALL {
            let stop = request(&[
                "stop",
                "--via",
                way.word(),
                "--device",
                "4",
                "--wait-ms",
                "120000",
                "--bundle",
                BUNDLE,
            ]);
            assert_eq!(
                stop,
                Some(Request::Stop {
                    device: Target::Number(4),
                    bundle: BUNDLE.to_owned(),
                    via: way,
                    wait_ms: MAX_WAIT_MS,
                }),
                "{way:?}"
            );
            assert_eq!(stop.as_ref().and_then(Request::stop_way), Some(way));
            assert_eq!(stop.as_ref().and_then(Request::via), None);
        }
        assert_eq!(
            request(&[
                "stop",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--wait-ms",
                "1"
            ]),
            Some(Request::StopBySignal {
                device: Target::Number(4),
                bundle: BUNDLE.to_owned(),
                signal: DEFAULT_SIGNAL,
                wait_ms: 1,
            })
        );
        let launch = |relaunch| Request::LaunchByService {
            device: Target::Number(5),
            bundle: BUNDLE.to_owned(),
            relaunch,
        };
        assert_eq!(
            request(&["launch", "--device", "5", "--bundle", BUNDLE]),
            Some(launch(false))
        );
        for line in [
            ["launch", "--relaunch", "--device", "5", "--bundle", BUNDLE],
            ["launch", "--device", "5", "--relaunch", "--bundle", BUNDLE],
            ["launch", "--device", "5", "--bundle", BUNDLE, "--relaunch"],
        ] {
            assert_eq!(request(&line), Some(launch(true)), "{line:?}");
        }
        for (identifier, read) in [
            ("COM.Example.App-2", "COM.Example.App-2"),
            ("a", "a"),
            ("com.example.app.widget", "com.example.app.widget"),
        ] {
            assert_eq!(
                request(&["running", "--bundle", identifier, "--device", "3"]),
                Some(Request::Running {
                    device: Target::Number(3),
                    bundle: read.to_owned(),
                }),
                "{identifier}"
            );
        }
        let by_key = ["--device-key", VECTOR_KEY, "--key-salt-env", SALT_VARIABLE];
        let cases: Vec<(Vec<&str>, Request, CommandName)> = vec![
            (
                vec!["running", "--bundle", BUNDLE],
                Request::Running {
                    device: key_target(),
                    bundle: BUNDLE.to_owned(),
                },
                CommandName::Running,
            ),
            (
                vec!["launch", "--relaunch", "--bundle", BUNDLE],
                Request::LaunchByService {
                    device: key_target(),
                    bundle: BUNDLE.to_owned(),
                    relaunch: true,
                },
                CommandName::Launch,
            ),
            (
                vec!["stop", "--bundle", BUNDLE],
                Request::StopBySignal {
                    device: key_target(),
                    bundle: BUNDLE.to_owned(),
                    signal: DEFAULT_SIGNAL,
                    wait_ms: DEFAULT_KILL_WAIT_MS,
                },
                CommandName::Stop,
            ),
        ];
        for (line, expected, name) in cases {
            let mut keyed = line.clone();
            keyed.extend(by_key);
            assert_eq!(request(&keyed), Some(expected.clone()), "{keyed:?}");
            assert_eq!(expected.name(), name);
            assert_eq!(expected.device(), None);
            assert_eq!(expected.via(), None);
            assert_eq!(expected.stop_way(), None);
            assert_eq!(
                expected.service_way(),
                (name != CommandName::Running).then_some(ServiceWay::AppService)
            );
        }
        assert_eq!(launch(true).name(), CommandName::Launch);
        assert_eq!(launch(true).device(), Some(5));
        assert_eq!(launch(true).stop_way(), None);
    }

    /// `--bundle` is required by `running`, `launch` and `stop` and taken by no other command;
    /// it takes one bundle identifier written in its own characters, once; `--relaunch` is
    /// taken by `launch` alone, once, and takes no value; the device flags are refused in the
    /// same pairs as before.
    #[test]
    fn every_other_application_command_line_is_refused() {
        let lines: Vec<Vec<&str>> = vec![
            // --bundle is required.
            vec!["running", "--device", "3"],
            vec!["launch", "--device", "3"],
            vec!["launch", "--device", "3", "--relaunch"],
            vec!["stop", "--device", "3"],
            vec!["running", "--device", "3", "--bundle"],
            // --bundle takes a bundle identifier, once.
            vec!["running", "--device", "3", "--bundle", ""],
            vec![
                "running",
                "--device",
                "3",
                "--bundle",
                "com.example.end_game",
            ],
            vec![
                "running",
                "--device",
                "3",
                "--bundle",
                "com.example.app two",
            ],
            vec!["stop", "--device", "3", "--bundle", "com.example.\u{e4}pp"],
            vec!["launch", "--device", "3", "--bundle", "com/example/app"],
            vec![
                "running", "--device", "3", "--bundle", BUNDLE, "--bundle", BUNDLE,
            ],
            // --relaunch is launch's alone, once, without a value.
            vec!["running", "--device", "3", "--bundle", BUNDLE, "--relaunch"],
            vec!["stop", "--relaunch", "--device", "3", "--bundle", BUNDLE],
            vec![
                "launch",
                "--device",
                "3",
                "--bundle",
                BUNDLE,
                "--relaunch",
                "--relaunch",
            ],
            vec![
                "launch",
                "--device",
                "3",
                "--bundle",
                BUNDLE,
                "--relaunch",
                "true",
            ],
            vec!["info", "--device", "3", "--relaunch"],
            vec!["devices", "--relaunch"],
            // No other command takes --bundle; the application commands take no other option.
            vec!["info", "--device", "3", "--bundle", BUNDLE],
            vec![
                "apps",
                "--device",
                "3",
                "--contains",
                "app",
                "--bundle",
                BUNDLE,
            ],
            vec!["devices", "--bundle", BUNDLE],
            vec![
                "running",
                "--device",
                "3",
                "--bundle",
                BUNDLE,
                "--via",
                "springboard",
            ],
            vec![
                "launch", "--device", "3", "--bundle", BUNDLE, "--out", "a.png",
            ],
            vec![
                "stop",
                "--device",
                "3",
                "--bundle",
                BUNDLE,
                "--contains",
                "app",
            ],
            vec!["RUNNING", "--device", "3", "--bundle", BUNDLE],
            // (ACIB-3d) `stop`'s `--via` takes only its own words, once; its `--wait-ms` 1 to
            // the most; `running` and `launch` take neither.
            vec!["stop", "--device", "3", "--bundle", BUNDLE, "--via", ""],
            vec![
                "stop", "--device", "3", "--bundle", BUNDLE, "--via", "ARCHIVED",
            ],
            vec![
                "stop",
                "--device",
                "3",
                "--bundle",
                BUNDLE,
                "--via",
                "instruments",
            ],
            vec![
                "stop", "--device", "3", "--bundle", BUNDLE, "--via", "library", "--via", "library",
            ],
            vec![
                "stop",
                "--device",
                "3",
                "--bundle",
                BUNDLE,
                "--wait-ms",
                "0",
            ],
            vec![
                "stop",
                "--device",
                "3",
                "--bundle",
                BUNDLE,
                "--wait-ms",
                "120001",
            ],
            vec![
                "running", "--device", "3", "--bundle", BUNDLE, "--via", "archived",
            ],
            vec![
                "launch",
                "--device",
                "3",
                "--bundle",
                BUNDLE,
                "--via",
                "primitive",
            ],
            vec![
                "launch",
                "--device",
                "3",
                "--bundle",
                BUNDLE,
                "--wait-ms",
                "10",
            ],
            vec![
                "screenshot",
                "--device",
                "3",
                "--out",
                "a.png",
                "--via",
                "archived",
            ],
            // The device flags, refused as before.
            vec!["running", "--bundle", BUNDLE],
            vec![
                "launch",
                "--device",
                "3",
                "--device-key",
                VECTOR_KEY,
                "--key-salt-env",
                SALT_VARIABLE,
                "--bundle",
                BUNDLE,
            ],
            vec!["stop", "--device-key", VECTOR_KEY, "--bundle", BUNDLE],
            vec![
                "running",
                "--key-salt-env",
                SALT_VARIABLE,
                "--bundle",
                BUNDLE,
            ],
            vec![
                "launch",
                "--device",
                "3",
                "--key-salt-env",
                SALT_VARIABLE,
                "--bundle",
                BUNDLE,
            ],
            vec![
                "stop",
                "--device-key",
                VECTOR_KEY,
                "--key-salt-env",
                SALT_VARIABLE,
                "--binding-salt-env",
                "ACIB_BINDING",
                "--bundle",
                BUNDLE,
            ],
            vec![
                "running", "--device", "3", "--device", "3", "--bundle", BUNDLE,
            ],
        ];
        for line in lines {
            assert_eq!(parsed(&line), None, "{line:?}");
        }
    }

    /// (ACIB-APPSVC) `launch` takes `--via instruments` (ACIB-DEFAULT: its default up to 0.12.131)
    /// and `--via appservice`, beside `--relaunch` or not, in any order; `stop` takes
    /// `--via appservice` with `--signal` of a word of [`Signal`] (without it, `kill`) and
    /// `--wait-ms`, in any order. Each names its command, its device and the application service as
    /// its way, and no way of a picture or of `stop`'s kill requests; no command line of another
    /// way, and no other command line, names the application service. Refused: another word of
    /// `launch`'s `--via` (case included), the way given twice; `--signal` of a word not its own,
    /// given twice, beside another way of `stop`, on `launch` or on any other command; `--via
    /// appservice` on any other command; `launch --via appservice` with `--wait-ms`; `stop --via
    /// appservice` with `--relaunch`.
    #[test]
    fn launch_and_stop_take_the_application_service_as_their_way() {
        let launch = |relaunch| Request::Launch {
            device: Target::Number(5),
            bundle: BUNDLE.to_owned(),
            relaunch,
        };
        assert_eq!(
            request(&[
                "launch",
                "--via",
                "instruments",
                "--device",
                "5",
                "--bundle",
                BUNDLE
            ]),
            Some(launch(false))
        );
        assert_eq!(
            request(&[
                "launch",
                "--relaunch",
                "--device",
                "5",
                "--bundle",
                BUNDLE,
                "--via",
                "instruments"
            ]),
            Some(launch(true))
        );
        let by_service = |relaunch| Request::LaunchByService {
            device: Target::Number(5),
            bundle: BUNDLE.to_owned(),
            relaunch,
        };
        for (line, relaunch) in [
            (
                vec![
                    "launch",
                    "--device",
                    "5",
                    "--bundle",
                    BUNDLE,
                    "--via",
                    "appservice",
                ],
                false,
            ),
            (
                vec![
                    "launch",
                    "--via",
                    "appservice",
                    "--relaunch",
                    "--device",
                    "5",
                    "--bundle",
                    BUNDLE,
                ],
                true,
            ),
            (
                vec![
                    "launch",
                    "--device",
                    "5",
                    "--relaunch",
                    "--bundle",
                    BUNDLE,
                    "--via",
                    "appservice",
                ],
                true,
            ),
        ] {
            let asked = request(&line).unwrap_or_else(|| panic!("{line:?} parses"));
            assert_eq!(asked, by_service(relaunch), "{line:?}");
            assert_eq!(asked.name(), CommandName::Launch);
            assert_eq!(asked.device(), Some(5));
            assert_eq!(asked.service_way(), Some(ServiceWay::AppService));
            assert_eq!((asked.via(), asked.stop_way()), (None, None));
        }
        let by_signal = |signal, wait_ms| Request::StopBySignal {
            device: Target::Number(4),
            bundle: BUNDLE.to_owned(),
            signal,
            wait_ms,
        };
        assert_eq!(DEFAULT_SIGNAL, Signal::Kill);
        assert_eq!(
            request(&[
                "stop",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--via",
                "appservice"
            ]),
            Some(by_signal(DEFAULT_SIGNAL, DEFAULT_KILL_WAIT_MS))
        );
        for signal in Signal::ALL {
            let line = [
                "stop",
                "--signal",
                signal.word(),
                "--wait-ms",
                "1",
                "--via",
                "appservice",
                "--bundle",
                BUNDLE,
                "--device",
                "4",
            ];
            let asked = request(&line).unwrap_or_else(|| panic!("{line:?} parses"));
            assert_eq!(asked, by_signal(signal, 1), "{signal:?}");
            assert_eq!(asked.name(), CommandName::Stop);
            assert_eq!(asked.device(), Some(4));
            assert_eq!(asked.service_way(), Some(ServiceWay::AppService));
            assert_eq!((asked.via(), asked.stop_way()), (None, None));
        }
        for line in [
            vec![
                "launch",
                "--device",
                "5",
                "--bundle",
                BUNDLE,
                "--via",
                "instruments",
            ],
            vec![
                "stop", "--device", "4", "--bundle", BUNDLE, "--via", "archived",
            ],
            vec!["running", "--device", "4", "--bundle", BUNDLE],
        ] {
            let asked = request(&line);
            assert!(asked.is_some(), "{line:?} parses");
            assert_eq!(
                asked.as_ref().and_then(Request::service_way),
                None,
                "{line:?}"
            );
        }

        let refused: Vec<Vec<&str>> = vec![
            vec!["launch", "--device", "5", "--bundle", BUNDLE, "--via", ""],
            vec![
                "launch",
                "--device",
                "5",
                "--bundle",
                BUNDLE,
                "--via",
                "AppService",
            ],
            vec![
                "launch",
                "--device",
                "5",
                "--bundle",
                BUNDLE,
                "--via",
                "Instruments",
            ],
            vec![
                "launch",
                "--device",
                "5",
                "--bundle",
                BUNDLE,
                "--via",
                "app_service",
            ],
            vec![
                "launch", "--device", "5", "--bundle", BUNDLE, "--via", "archived",
            ],
            vec![
                "launch",
                "--device",
                "5",
                "--bundle",
                BUNDLE,
                "--via",
                "appservice",
                "--via",
                "appservice",
            ],
            vec![
                "launch",
                "--device",
                "5",
                "--bundle",
                BUNDLE,
                "--via",
                "appservice",
                "--wait-ms",
                "10",
            ],
            vec![
                "launch",
                "--device",
                "5",
                "--bundle",
                BUNDLE,
                "--via",
                "appservice",
                "--signal",
                "kill",
            ],
            vec![
                "launch", "--device", "5", "--bundle", BUNDLE, "--signal", "kill",
            ],
            vec![
                "stop",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--via",
                "appservice",
                "--signal",
                "",
            ],
            vec![
                "stop",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--via",
                "appservice",
                "--signal",
                "KILL",
            ],
            vec![
                "stop",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--via",
                "appservice",
                "--signal",
                "9",
            ],
            vec![
                "stop",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--via",
                "appservice",
                "--signal",
                "kill",
                "--signal",
                "kill",
            ],
            vec![
                "stop",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--via",
                "appservice",
                "--relaunch",
            ],
            vec![
                "stop",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--via",
                "appservice",
                "--wait-ms",
                "0",
            ],
            vec![
                "stop",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--via",
                "APPSERVICE",
            ],
            vec![
                "stop", "--device", "4", "--bundle", BUNDLE, "--via", "archived", "--signal",
                "term",
            ],
            vec![
                "running",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--via",
                "appservice",
            ],
            vec![
                "front",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--expect",
                "portrait",
                "--via",
                "appservice",
            ],
            vec![
                "screenshot",
                "--device",
                "4",
                "--out",
                "a.png",
                "--via",
                "appservice",
            ],
            vec![
                "running", "--device", "4", "--bundle", BUNDLE, "--signal", "kill",
            ],
            vec!["info", "--device", "4", "--signal", "term"],
            vec!["devices", "--signal", "kill"],
            vec![
                "tap",
                "--device",
                "4",
                "--frame",
                "750x1334",
                "--orientation",
                "portrait",
                "--at",
                "10,10",
                "--signal",
                "kill",
            ],
        ];
        for line in refused {
            assert_eq!(parsed(&line), None, "{line:?}");
        }
    }

    /// The request of `line` with `more` after it, when it parses.
    fn request_with(line: &[&str], more: &[&str]) -> Option<Request> {
        request(&[line, more].concat())
    }

    /// (ACIB-DEFAULT) `launch` and `stop` without `--via` take the application service, by the
    /// device's number or its key: `launch`, beside `--relaunch` or not, asks what `launch --via
    /// appservice` asks; `stop` without `--signal` asks what `stop --via appservice --signal kill`
    /// asks and waits [`DEFAULT_KILL_WAIT_MS`], and with `--signal` and `--wait-ms` what
    /// `stop --via appservice` asks with them. Each names its command and the application service
    /// as its way, and no way of `stop`'s kill requests. The ways of before, named, ask what they
    /// asked before and name no application service: `launch --via instruments`, beside
    /// `--relaunch` or not, and `stop --via` each word of [`StopWay`]. Refused: `--signal` beside a
    /// way of the kill requests, of a word not its own, given twice, or on `launch`; `--wait-ms` on
    /// `launch`; `--relaunch` on `stop`; a word of `--via` that is not its command's.
    #[test]
    fn launch_and_stop_without_a_way_take_the_application_service() {
        for relaunch in [false, true] {
            let mut line = vec!["launch", "--device", "5", "--bundle", BUNDLE];
            if relaunch {
                line.insert(1, "--relaunch");
            }
            let asked = request(&line);
            assert_eq!(
                asked,
                Some(Request::LaunchByService {
                    device: Target::Number(5),
                    bundle: BUNDLE.to_owned(),
                    relaunch,
                }),
                "{line:?}"
            );
            assert_eq!(asked, request_with(&line, &["--via", "appservice"]));
            let asked = asked.unwrap_or_else(|| panic!("{line:?} parses"));
            assert_eq!(asked.name(), CommandName::Launch);
            assert_eq!(asked.service_way(), Some(ServiceWay::AppService));
            assert_eq!((asked.via(), asked.stop_way()), (None, None));

            let named = request_with(&line, &["--via", "instruments"]);
            assert_eq!(
                named,
                Some(Request::Launch {
                    device: Target::Number(5),
                    bundle: BUNDLE.to_owned(),
                    relaunch,
                }),
                "{line:?}"
            );
            assert_eq!(named.as_ref().and_then(Request::service_way), None);
        }

        let stop = parsed(&["stop", "--bundle", BUNDLE, "--device", "4"]);
        assert_eq!(
            stop,
            Some(Invocation {
                request: Request::StopBySignal {
                    device: Target::Number(4),
                    bundle: BUNDLE.to_owned(),
                    signal: Signal::Kill,
                    wait_ms: DEFAULT_KILL_WAIT_MS,
                },
                timeout_ms: DEFAULT_TIMEOUT_MS,
            })
        );
        assert_eq!(
            stop,
            parsed(&[
                "stop",
                "--bundle",
                BUNDLE,
                "--device",
                "4",
                "--via",
                "appservice",
                "--signal",
                "kill",
            ])
        );
        let stop = stop.map(|invocation| invocation.request);
        assert_eq!(stop.as_ref().map(Request::name), Some(CommandName::Stop));
        assert_eq!(
            stop.as_ref().and_then(Request::service_way),
            Some(ServiceWay::AppService)
        );
        assert_eq!(stop.as_ref().and_then(Request::stop_way), None);
        for signal in Signal::ALL {
            let line = [
                "stop",
                "--signal",
                signal.word(),
                "--wait-ms",
                "300",
                "--bundle",
                BUNDLE,
                "--device-key",
                VECTOR_KEY,
                "--key-salt-env",
                SALT_VARIABLE,
            ];
            let asked = request(&line);
            assert_eq!(
                asked,
                Some(Request::StopBySignal {
                    device: key_target(),
                    bundle: BUNDLE.to_owned(),
                    signal,
                    wait_ms: 300,
                }),
                "{signal:?}"
            );
            assert_eq!(asked, request_with(&line, &["--via", "appservice"]));
        }
        for way in StopWay::ALL {
            let named = request(&[
                "stop",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--via",
                way.word(),
            ]);
            assert_eq!(
                named,
                Some(Request::Stop {
                    device: Target::Number(4),
                    bundle: BUNDLE.to_owned(),
                    via: way,
                    wait_ms: DEFAULT_KILL_WAIT_MS,
                }),
                "{way:?}"
            );
            assert_eq!(named.as_ref().and_then(Request::stop_way), Some(way));
            assert_eq!(named.as_ref().and_then(Request::service_way), None);
        }

        let refused: Vec<Vec<&str>> = vec![
            vec![
                "stop", "--device", "4", "--bundle", BUNDLE, "--via", "archived", "--signal",
                "kill",
            ],
            vec![
                "stop", "--device", "4", "--bundle", BUNDLE, "--signal", "KILL",
            ],
            vec![
                "stop", "--device", "4", "--bundle", BUNDLE, "--signal", "kill", "--signal", "kill",
            ],
            vec![
                "launch", "--device", "5", "--bundle", BUNDLE, "--signal", "kill",
            ],
            vec![
                "launch",
                "--device",
                "5",
                "--bundle",
                BUNDLE,
                "--wait-ms",
                "10",
            ],
            vec!["stop", "--device", "4", "--bundle", BUNDLE, "--relaunch"],
            vec![
                "stop",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--via",
                "instruments",
            ],
            vec![
                "launch", "--device", "5", "--bundle", BUNDLE, "--via", "archived",
            ],
        ];
        for line in refused {
            assert_eq!(parsed(&line), None, "{line:?}");
        }
    }

    /// (ACIB-DEFAULT) The help of `launch` and `stop` says the application service is their
    /// default. This file's synopsis writes `stop`'s `--via appservice` and `--signal` as optional
    /// and its ways of the kill requests as named, and its text says what a command line without
    /// `--via` asks; the README's items write each command line so, say it, and say why; and
    /// neither says any longer that the application service is the default of neither or that
    /// `instruments` or `archived` is the default. Each read as the README's other pinned
    /// sentences are, every run of blanks as one space (of this file, its lines that open with
    /// `//!`, without it).
    #[test]
    fn the_help_says_the_application_service_is_the_default_of_launch_and_stop() {
        let flat = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let synopsis: Vec<&str> = include_str!("args.rs")
            .lines()
            .filter(|line| line.starts_with("//!"))
            .collect();
        for line in [
            "//! acib launch      <device> --bundle <id> [--relaunch] [--via <launcher>] [--timeout-ms <ms>]",
            "//! acib stop        <device> --bundle <id> [--via appservice] [--signal <signal>] [--wait-ms <ms>]",
            "//! acib stop        <device> --bundle <id> --via <kill> [--wait-ms <ms>] [--timeout-ms <ms>]",
        ] {
            assert!(synopsis.contains(&line), "the synopsis lacks: {line}");
        }
        let doc = flat(
            &synopsis
                .iter()
                .map(|line| line.trim_start_matches("//!"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        let readme = flat(include_str!("../README.md"));
        let said = "(ACIB-DEFAULT, since 0.12.132) The application service is the default of both: `launch` and `stop` without `--via` ask what `--via appservice` asks, and `stop` without `--via` and without `--signal` sends `kill`;";
        assert!(doc.contains(said), "the synopsis lacks: {said}");
        for sentence in [
            "- `acib launch --device <n> --bundle <id> [--relaunch] [--via appservice|instruments]`",
            "- `acib stop --device <n> --bundle <id> --via <kill> [--wait-ms <ms>]`",
            "- `acib stop --device <n> --bundle <id> [--via appservice] [--signal kill|term] [--wait-ms <ms>]`",
            "- `acib launch --device <n> --bundle <id> [--relaunch] [--via appservice]`",
            "**(ACIB-DEFAULT) Since 0.12.132 the application service is the default of both:** `launch` and `stop` without `--via` ask what they ask with `--via appservice`, and `stop` without `--signal` sends `kill`;",
            "**Why it is the default (ACIB-DEFAULT, the coordinator's ruling).** On a phone, an application launched through the instruments server's process control froze some minutes later, while one launched through the application service did not, in three runs in a row, and the application service's `stop` ended the application each time.",
        ] {
            assert!(readme.contains(sentence), "the README lacks: {sentence}");
        }
        for stale in [
            "the default of neither",
            "**`archived` is the default**",
            "`instruments`, the default,",
            "(the default: the instruments server's",
        ] {
            assert!(!readme.contains(stale), "the README still says: {stale}");
            assert!(!doc.contains(stale), "the synopsis still says: {stale}");
        }
    }

    /// (ACIB-3b, second round) `probe` takes a device (by its number or its key), `--wait-ms`
    /// of 1 to [`MAX_WAIT_MS`] (default [`DEFAULT_WAIT_MS`]) and `--timeout-ms`; `services`
    /// takes `--service` with one service's name. No other command takes either, each is taken
    /// once, and a wait or a name that cannot be one is refused.
    #[test]
    fn the_probe_and_a_service_by_name_take_their_options() {
        assert_eq!(
            parsed(&["probe", "--device", "3"]),
            Some(Invocation {
                request: Request::Probe {
                    device: Target::Number(3),
                    wait_ms: DEFAULT_WAIT_MS,
                },
                timeout_ms: DEFAULT_TIMEOUT_MS,
            })
        );
        assert_eq!(
            parsed(&[
                "probe",
                "--timeout-ms",
                "60000",
                "--wait-ms",
                "120000",
                "--device-key",
                VECTOR_KEY,
                "--key-salt-env",
                SALT_VARIABLE,
            ]),
            Some(Invocation {
                request: Request::Probe {
                    device: key_target(),
                    wait_ms: MAX_WAIT_MS,
                },
                timeout_ms: 60_000,
            })
        );
        let by_name = request(&[
            "services",
            "--service",
            "com.apple.coredevice.appservice",
            "--device",
            "4",
        ]);
        assert_eq!(
            by_name,
            Some(Request::ServiceByName {
                device: Target::Number(4),
                name: "com.apple.coredevice.appservice".to_owned(),
            })
        );
        let underscored = "com.example.insecure_proxy.shim-remote";
        assert_eq!(
            request(&["services", "--device", "4", "--service", underscored]),
            Some(Request::ServiceByName {
                device: Target::Number(4),
                name: underscored.to_owned(),
            })
        );
        let probe = Request::Probe {
            device: Target::Number(5),
            wait_ms: 1,
        };
        assert_eq!(probe.name(), CommandName::Probe);
        assert_eq!(probe.device(), Some(5));
        assert_eq!(probe.via(), None);
        let named = Request::ServiceByName {
            device: Target::Number(6),
            name: "com.example.one".to_owned(),
        };
        assert_eq!(named.name(), CommandName::Services);
        assert_eq!(named.device(), Some(6));
        assert_eq!(named.via(), None);

        let long = "a".repeat(LONGEST_SERVICE_NAME + 1);
        let refused: Vec<Vec<&str>> = vec![
            vec!["probe"],
            vec!["probe", "--device", "3", "--wait-ms", "0"],
            vec!["probe", "--device", "3", "--wait-ms", "120001"],
            vec!["probe", "--device", "3", "--wait-ms", "-1"],
            vec!["probe", "--device", "3", "--wait-ms", ""],
            vec![
                "probe",
                "--device",
                "3",
                "--wait-ms",
                "10",
                "--wait-ms",
                "10",
            ],
            vec!["probe", "--device", "3", "--bundle", "com.example.app"],
            vec!["probe", "--device", "3", "--service", "com.example.one"],
            vec!["probe", "--device", "3", "--via", "screen_capture"],
            vec!["PROBE", "--device", "3"],
            vec!["services", "--device", "3", "--service", ""],
            vec!["services", "--device", "3", "--service", "com.example one"],
            vec!["services", "--device", "3", "--service", "com/example"],
            vec!["services", "--device", "3", "--service", long.as_str()],
            vec![
                "services",
                "--device",
                "3",
                "--service",
                "com.example.one",
                "--service",
                "com.example.one",
            ],
            vec!["services", "--device", "3", "--wait-ms", "10"],
            vec!["services", "--service", "com.example.one"],
            vec!["info", "--device", "3", "--service", "com.example.one"],
            vec![
                "running",
                "--device",
                "3",
                "--bundle",
                "com.example.app",
                "--wait-ms",
                "10",
            ],
            vec!["devices", "--service", "com.example.one"],
            vec!["devices", "--wait-ms", "10"],
        ];
        for line in refused {
            assert_eq!(parsed(&line), None, "{line:?}");
        }
    }

    /// (ACIB-WAYS) `--streams` (`audio_video`, `video`; default `audio_video`) is taken by
    /// `stream`, the four gestures and `release`; `--clearing` (`on`, `off`; default `on`) and
    /// `--stream` (`own`, `kept`; default `own`) by the four gestures alone; `--leave-on`, a flag
    /// without a value, by `stream` alone. Without them each request is the one of before (its
    /// ways the defaults); a word that is not one of an option's (case included, empty), an option
    /// given twice, an option on a command that does not take it, and `--stream kept` beside any
    /// `--streams` are refused (`command_line_invalid`).
    #[test]
    fn the_ways_of_the_touch_commands_take_their_words_on_their_commands_alone() {
        use crate::gesture::{Clearing, StreamWay, TouchWays};
        let gestures: [Vec<&str>; 4] = [
            vec!["tap", "--at", "10,10"],
            vec!["long-tap", "--at", "10,10"],
            vec!["swipe", "--from", "10,10", "--to", "20,20"],
            vec!["drag", "--points", "10,10;20,20", "--segment-ms", "100"],
        ];
        let frame = [
            "--device",
            "4",
            "--frame",
            "750x1334",
            "--orientation",
            "portrait",
        ];
        let with = |base: &[&'static str], extra: &[&'static str]| -> Vec<&'static str> {
            let mut line = base.to_vec();
            line.extend_from_slice(extra);
            line
        };
        let ways_of = |line: &[&str]| match request(line) {
            Some(Request::Touch { touch, .. }) => Some(touch.ways),
            _ => None,
        };
        let default = TouchWays {
            streams: Streams::AudioVideo,
            clearing: Clearing::On,
            stream: StreamWay::Own,
        };
        assert_eq!(TouchWays::default(), default);
        for gesture in &gestures {
            let line = with(gesture, &frame);
            assert_eq!(ways_of(&line), Some(default), "{line:?}");
            for (extra, ways) in [
                (vec!["--streams", "audio_video"], default),
                (
                    vec!["--streams", "video"],
                    TouchWays {
                        streams: Streams::Video,
                        ..default
                    },
                ),
                (vec!["--clearing", "on"], default),
                (
                    vec!["--clearing", "off"],
                    TouchWays {
                        clearing: Clearing::Off,
                        ..default
                    },
                ),
                (vec!["--stream", "own"], default),
                (
                    vec!["--stream", "kept"],
                    TouchWays {
                        stream: StreamWay::Kept,
                        ..default
                    },
                ),
                (
                    vec!["--clearing", "off", "--stream", "kept"],
                    TouchWays {
                        clearing: Clearing::Off,
                        stream: StreamWay::Kept,
                        ..default
                    },
                ),
                (
                    vec!["--stream", "own", "--streams", "video", "--clearing", "off"],
                    TouchWays {
                        streams: Streams::Video,
                        clearing: Clearing::Off,
                        stream: StreamWay::Own,
                    },
                ),
            ] {
                let line = with(&with(gesture, &extra), &frame);
                assert_eq!(ways_of(&line), Some(ways), "{line:?}");
            }
            let refused: Vec<Vec<&'static str>> = vec![
                vec!["--streams", "audio"],
                vec!["--streams", "VIDEO"],
                vec!["--streams", ""],
                vec!["--clearing", "no"],
                vec!["--clearing", "OFF"],
                vec!["--stream", "shared"],
                vec!["--stream", ""],
                vec!["--streams", "video", "--streams", "video"],
                vec!["--clearing", "off", "--clearing", "off"],
                vec!["--stream", "kept", "--stream", "kept"],
                vec!["--stream", "kept", "--streams", "video"],
                vec!["--streams", "audio_video", "--stream", "kept"],
                vec!["--leave-on"],
            ];
            for extra in refused {
                let line = with(&with(gesture, &frame), &extra);
                assert_eq!(parsed(&line), None, "{line:?}");
            }
        }

        let stream = |extra: &[&'static str]| request(&with(&["stream", "--device", "4"], extra));
        for verb in ["hid-probe", "stream"] {
            let mut line = [
                verb,
                "--usb-only",
                "--device-key",
                VECTOR_KEY,
                "--key-salt-env",
                SALT_VARIABLE,
            ];
            assert!(request(&line).unwrap().target().unwrap().usb_only());
            assert!(request(&[verb, "--device", "4", "--usb-only"]).is_none());
            assert!(request(&with(&line, &["--leave-on"])).is_none());
            assert!(request(&with(&line, &["--usb-only"])).is_none());
            let verify = with(&line, &["--verify-decode"]);
            if verb == "stream" {
                assert!(matches!(
                    request(&verify),
                    Some(Request::Stream {
                        verify_decode: true,
                        ..
                    })
                ));
                assert!(request(&with(&verify, &["--leave-on"])).is_none());
                assert!(request(&with(&verify, &["--verify-decode"])).is_none());
                assert!(request(&with(&verify, &["--timeout-ms", "30001"])).is_none());
                assert!(request(&with(&["stream", "--verify-decode"], &line[2..])).is_none());
            } else {
                assert!(request(&verify).is_none());
            }
            line[0] = "release";
            assert!(request(&line).is_none());
        }
        // Since 0.12.205 the read before a gesture and the four gestures take it too: of a phone
        // named by its key, once, and nothing else of their line changes.
        let keyed = [
            "--device-key",
            VECTOR_KEY,
            "--key-salt-env",
            SALT_VARIABLE,
            "--frame",
            "750x1334",
            "--orientation",
            "portrait",
        ];
        for gesture in &gestures {
            let line = with(gesture, &keyed);
            let over_usb = with(&line, &["--usb-only"]);
            assert!(!request(&line).unwrap().target().unwrap().usb_only());
            assert!(request(&over_usb).unwrap().target().unwrap().usb_only());
            assert_eq!(ways_of(&over_usb), ways_of(&line));
            assert!(request(&with(&over_usb, &["--usb-only"])).is_none());
            assert!(request(&with(&with(gesture, &frame), &["--usb-only"])).is_none());
        }
        let orientation = [
            "orientation",
            "--via",
            "springboard",
            "--usb-only",
            "--device-key",
            VECTOR_KEY,
            "--key-salt-env",
            SALT_VARIABLE,
        ];
        assert!(request(&orientation).unwrap().target().unwrap().usb_only());
        assert!(request(&["orientation", "--device", "4", "--usb-only"]).is_none());
        let screenshot = with(&["screenshot", "--out", "-"], &orientation[3..]);
        assert!(request(&screenshot).is_none());
        assert_eq!(
            request(&["stream", "--device", "4"]),
            Some(Request::Stream {
                device: Target::Number(4),
                hold_ms: gesture::DEFAULT_STREAM_HOLD_MS,
                verify_decode: false,
                ways: StreamWays {
                    streams: Streams::AudioVideo,
                    leave_on: false,
                },
            })
        );
        assert_eq!(
            StreamWays::default(),
            StreamWays {
                streams: Streams::AudioVideo,
                leave_on: false,
            }
        );
        assert_eq!(
            stream(&["--leave-on", "--streams", "video", "--hold-ms", "0"]),
            Some(Request::Stream {
                device: Target::Number(4),
                hold_ms: 0,
                verify_decode: false,
                ways: StreamWays {
                    streams: Streams::Video,
                    leave_on: true,
                },
            })
        );
        assert_eq!(
            stream(&["--streams", "audio_video", "--leave-on"]),
            Some(Request::Stream {
                device: Target::Number(4),
                hold_ms: gesture::DEFAULT_STREAM_HOLD_MS,
                verify_decode: false,
                ways: StreamWays {
                    streams: Streams::AudioVideo,
                    leave_on: true,
                },
            })
        );
        assert_eq!(
            request(&["release", "--device", "4"]),
            Some(Request::Release {
                device: Target::Number(4),
                streams: Streams::AudioVideo,
            })
        );
        assert_eq!(
            request(&["release", "--streams", "video", "--device", "4"]),
            Some(Request::Release {
                device: Target::Number(4),
                streams: Streams::Video,
            })
        );

        let refused: &[&[&str]] = &[
            &["stream", "--device", "4", "--streams", "audio"],
            &["stream", "--device", "4", "--leave-on", "--leave-on"],
            &["stream", "--device", "4", "--leave-on", "true"],
            &["stream", "--device", "4", "--clearing", "off"],
            &["stream", "--device", "4", "--stream", "kept"],
            &["release", "--device", "4", "--streams", "Video"],
            &["release", "--device", "4", "--clearing", "off"],
            &["release", "--device", "4", "--stream", "own"],
            &["release", "--device", "4", "--leave-on"],
            &["info", "--device", "4", "--streams", "video"],
            &["hid-probe", "--device", "4", "--streams", "video"],
            &["hid-probe", "--device", "4", "--clearing", "off"],
            &[
                "screenshot",
                "--device",
                "4",
                "--out",
                "a.png",
                "--stream",
                "kept",
            ],
            &[
                "front",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--expect",
                "portrait",
                "--streams",
                "video",
            ],
            &["launch", "--device", "4", "--bundle", BUNDLE, "--leave-on"],
            &["devices", "--leave-on"],
            &["devices", "--streams", "video"],
        ];
        for line in refused {
            assert_eq!(parsed(line), None, "{line:?}");
        }
    }

    /// (ACIB-WAYS) `tap` takes `--repeat <n>` (1 to 20, default 1) and, beside a `--repeat` above
    /// 1, `--every-ms <ms>` (50 to 60000, default 700): its presses at its one point. The whole of
    /// them, from the first press to the last lift, is held to a gesture's bounds as one gesture's
    /// length is (at most 60000 ms, and with the 3000 ms reserve within `--timeout-ms`).
    /// `--repeat 1` asks the tap of before. A count or an interval out of its bounds or not a
    /// number, `--every-ms` without a `--repeat` above 1, either given twice, and either on another
    /// command are refused (`command_line_invalid`).
    #[test]
    fn tap_repeat_takes_its_count_and_its_interval_on_tap_alone() {
        use crate::gesture::{Repeat, TAP_HOLD_MS};
        let tap = [
            "tap",
            "--device",
            "4",
            "--frame",
            "750x1334",
            "--orientation",
            "portrait",
            "--at",
            "10,10",
        ];
        let touch_of = |extra: &[&'static str]| {
            let mut line = tap.to_vec();
            line.extend_from_slice(extra);
            match request(&line) {
                Some(Request::Touch { touch, .. }) => Some(touch),
                _ => None,
            }
        };
        let Some(Request::Touch { touch: once, .. }) = request(&tap) else {
            panic!("a tap parses");
        };
        assert_eq!(
            once.repeat,
            Repeat {
                count: 1,
                every_ms: gesture::DEFAULT_EVERY_MS,
            }
        );
        assert_eq!(once.repeat, Repeat::default());
        assert_eq!(once.repeat.span_ms(&once.gesture), TAP_HOLD_MS);
        assert_eq!(touch_of(&["--repeat", "1"]), Some(once));
        let three = touch_of(&["--repeat", "3", "--every-ms", "200"]).expect("three presses");
        assert_eq!(
            three.repeat,
            Repeat {
                count: 3,
                every_ms: 200,
            }
        );
        assert_eq!(three.repeat.span_ms(&three.gesture), 2 * 200 + TAP_HOLD_MS);
        assert_eq!(
            touch_of(&["--every-ms", "50", "--repeat", "20"]).map(|touch| touch.repeat),
            Some(Repeat {
                count: 20,
                every_ms: 50,
            })
        );
        assert_eq!(
            touch_of(&["--repeat", "5"]).map(|touch| touch.repeat),
            Some(Repeat {
                count: 5,
                every_ms: 700,
            })
        );
        // 19 × 3000 + 50 = 57050 ms: with the reserve, 60050 ms of `--timeout-ms` and no less.
        assert!(
            touch_of(&[
                "--repeat",
                "20",
                "--every-ms",
                "3000",
                "--timeout-ms",
                "60050"
            ])
            .is_some()
        );
        for refused in [
            vec![
                "--repeat",
                "20",
                "--every-ms",
                "3000",
                "--timeout-ms",
                "60049",
            ],
            vec!["--repeat", "20", "--every-ms", "3000"],
            // 60000 + 50 ms: longer than a gesture is.
            vec![
                "--repeat",
                "2",
                "--every-ms",
                "60000",
                "--timeout-ms",
                "120000",
            ],
            vec!["--repeat", "0"],
            vec!["--repeat", "21"],
            vec!["--repeat", "-1"],
            vec!["--repeat", ""],
            vec!["--repeat", "two"],
            vec!["--repeat", "3", "--every-ms", "49"],
            vec!["--repeat", "3", "--every-ms", "60001"],
            vec!["--repeat", "3", "--every-ms", ""],
            vec!["--every-ms", "200"],
            vec!["--repeat", "1", "--every-ms", "200"],
            vec!["--repeat", "2", "--repeat", "2"],
            vec!["--repeat", "2", "--every-ms", "100", "--every-ms", "100"],
        ] {
            assert_eq!(touch_of(&refused), None, "{refused:?}");
        }
        let elsewhere: &[&[&str]] = &[
            &[
                "long-tap",
                "--device",
                "4",
                "--frame",
                "750x1334",
                "--orientation",
                "portrait",
                "--at",
                "10,10",
                "--repeat",
                "2",
            ],
            &[
                "swipe",
                "--device",
                "4",
                "--frame",
                "750x1334",
                "--orientation",
                "portrait",
                "--from",
                "10,10",
                "--to",
                "20,20",
                "--repeat",
                "2",
            ],
            &[
                "drag",
                "--device",
                "4",
                "--frame",
                "750x1334",
                "--orientation",
                "portrait",
                "--points",
                "10,10;20,20",
                "--segment-ms",
                "100",
                "--repeat",
                "2",
            ],
            &[
                "long-tap",
                "--device",
                "4",
                "--frame",
                "750x1334",
                "--orientation",
                "portrait",
                "--at",
                "10,10",
                "--every-ms",
                "100",
            ],
            &["stream", "--device", "4", "--repeat", "2"],
            &["stream", "--device", "4", "--every-ms", "100"],
            &["release", "--device", "4", "--repeat", "2"],
            &["info", "--device", "4", "--repeat", "2"],
            &[
                "launch", "--device", "4", "--bundle", BUNDLE, "--repeat", "2",
            ],
        ];
        for line in elsewhere {
            assert_eq!(parsed(line), None, "{line:?}");
        }
    }
}

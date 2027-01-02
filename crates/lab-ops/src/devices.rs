// SPDX-License-Identifier: AGPL-3.0-only

//! `actingctl devices list|bind|unbind` (Workflow #398 RD-1c; model-398 v1.1 §3.3, §10.1;
//! `contracts/device-binding.md`, "Choosing a device"), the CLI original of the MCP tools
//! `ac_devices`, `ac_device_bind` and `ac_device_unbind` (`mcp::devices`). A person or an agent
//! picks the device of a handset instance from what adb discovers, and the choice goes into the
//! state root's private binding file, the one place a device serial lives.
//!
//! - `list` runs the install root's adb once (`adb devices -l`; Workflow #337, the adb of
//!   `<install root>\tools\platform-tools\`) and answers one row per device: its `handle`
//!   (`<transport>:<transport_id>`, the adb server's session number, never a device value), its
//!   `transport` (Workflow #515 DEVICE-ROW, [`row_transport`]: `usb` when the row has a `usb:`
//!   segment; else `tcp` when its serial is a network address, a wireless-debugging service or an
//!   emulator's console, and `usb` otherwise), `state`, `model`, the aliases the private file binds
//!   it to (`bound_aliases`, Workflow #479 G1) and, for a loopback `tcp` row (an emulator), its
//!   `endpoint`.
//! - `bind <alias> <handle>` checks that the selected configuration has the alias as a handset,
//!   reads the list again, and writes the device of `handle` for the alias into the private
//!   file, with the time and the channel (`cli` here, `mcp` for the tool).
//! - `unbind <alias>` removes the alias's binding. Since 0.12.200 (Workflow #513 hot slice 6) an
//!   application of a phone that has several is refused before anything is written
//!   ([`phone_applications`]).
//! - #398 DB-1 (`contracts/device-binding.md`, "Choosing a device"): `bind <alias> <handle>
//!   --config <file>` checks the alias in the candidate configuration `file` instead, by the same
//!   rules and codes, and writes into the private file of the state root `file` names, the one a
//!   check-config of `file` reads, so that a new installation binds its handset before its
//!   configuration passes check-config and is switched in: no `--state-root` is taken, and no
//!   configuration of a root is read (fix round 1): the install root's adb
//!   is that of `--root`, else of the root the program runs from by its place
//!   (`locate::root_of_place`); the answer names `config`. `--bound-via ui` writes the channel
//!   `ui` (the installer's); without it the channel is the caller's, as before.
//! - #398 DB-2 (`contracts/device-binding.md`, "Choosing a device"; register §1.467): `list` also
//!   lists for a root that has nothing selected: with neither `--state-root` nor `--config` it
//!   reads no binding, takes its adb as a bind against a candidate does (`--root`, else the root
//!   the program runs from by its place) and says so (`bindings_unread`); `list --config <file>`
//!   reads the bindings of the state root a candidate names. A row may carry `device_key`, the
//!   contract's fingerprint of the device's serial ([`Keyer`]) under the caller's salt
//!   (`--key-salt`, [`KeySalt`]), else under the installation's own secret (the selected or
//!   candidate configuration's `secret_fingerprint_salt`), else none. `bind <alias> --device-key
//!   <key>` names the device by its key in place of the handle, found in a fresh listing
//!   (`device_key_unknown` when no row carries it). Every bind refuses a row that cannot be a
//!   handset's device (`device_row_unbindable`): adb reports it in another state than `device`,
//!   or its transport is not the one the handset declares.
//! - #398 DB-2 fix round 1: a listing never refuses for want of a key. Where the selected
//!   configuration cannot be read for the installation's secret, its rows carry no `device_key`
//!   and the answer says so (`device_keys_unmade` `config_unreadable`, the reader's refusal its
//!   `cause`); `bindings_unread` carries the place's refusal as its `cause` where the Lab's row
//!   located no state root ([`dispatch_unlocated`]); a row refused for its state carries the
//!   state's word (`device_link_state`).
//!
//! - Workflow #479 F-2 (`contracts/device-binding.md`, "An iOS handset"; register §1.482): `list`
//!   lists the phones `acib devices` sees beside adb's rows, each `{device_key?, system: "ios",
//!   transport, bound_aliases?}`, its key made by `acib` under the caller's salt, else the
//!   installation's own secret, by the same function; `acib` is the install root's
//!   `tools\acib.exe`, started as adb is (standard input from nowhere, pipes for its output and
//!   errors), and a salt reaches it only as a variable of that one child's environment under the
//!   Lab's fixed names ([`ACIB_KEY_SALT_VARIABLE`], [`ACIB_BINDING_SALT_VARIABLE`]), never an
//!   argument. Fix round 1: `acib` is given its own deadline ([`ACIB_TIMEOUT_MS`]) and the Lab
//!   waits for it a little longer, reading a bounded amount of its output ([`wait_acib`]); past
//!   either it ends its child. When `acib` is not installed and no iOS handset is configured the
//!   listing is as before; otherwise an iOS listing that fails is the member
//!   `ios_devices_unlisted` `{why}` (`ios_list_problem`) beside the Android rows, never the
//!   listing's failure. `bind` of an iOS
//!   handset names its phone by the listing's `device_key`, has `acib` find it and answer its key
//!   under the installation's secret, and writes the iOS row; a key or handle of the other device
//!   system is `device_row_unbindable` `system_mismatch`.
//! - Workflow #479 G1 (`contracts/device-binding.md`, "Choosing a device"): one device may be bound
//!   to the members of one device group. A row names every alias the private file binds its device
//!   to (`bound_aliases`, in the file's order); `bind` binds a device another alias holds only when
//!   every alias of it names, in the selected or candidate configuration, the `device_group` of the
//!   alias bound, and looks at nothing else of the configuration ([`within_group`]); otherwise
//!   `device_bindings_invalid` `duplicate_serial`, as before, and nothing is written. Since 0.12.200
//!   (Workflow #513 hot slice 6) the other handsets of that group are bound to the device with it, in
//!   the same write ([`with_group`]), and the answer names them (`changed_aliases`).
//!
//! None of them starts the Runtime or records anything in the ledger. The next start reads the
//! file and records the binding by fingerprint, so a change answers `restart_required`; since
//! 0.12.200 (Workflow #513 hot slice 6, [`dispatch_live`]) the Runtime that runs on the state root is
//! asked to take the file at once ([`Asked`]): taken, `restart_required` is false and `applied` true;
//! left to the next start, `applied` is false and `not_applied` says why; refused while somebody has
//! the phone, or because a start would refuse the file too, the file is put back and the refusal is the
//! answer. `binding_file` says which file is there then ([`FileNow`]). No Runtime there, a candidate
//! configuration, and the other callers of [`bind`] and [`unbind`]: as before. No
//! answer, outcome value or developer line names a device serial: adb's own text has every
//! serial the file binds replaced by the device's label `[device:handset:<alias>]`
//! (`raw_text_redacted`, model-398 §3.5 rule 4). Nothing of this module ever holds an
//! identifier of an iOS phone: `acib` keeps it and answers only salted keys.

use crate::binding_apply::Asked;
use crate::cli_line;
use crate::codes::{
    ActingctlCode, ArgumentProblem, DeviceRowProblem, InstallLocation, InstallRefusal,
    IosListProblem,
};
use crate::front::Connection;
use crate::{overview, runtime_facts};
use actingcommand_contract::adb_child::{DEFAULT_ADB_SERVER_PORT, adb_command};
use actingcommand_contract::codes::{
    ContractCode, RuntimeContractCode, SanitizationCode, SharedCode,
};
use actingcommand_contract::outcome::{CauseRelation, Code, Detail, IoOp, Outcome, RawSource};
use actingcommand_contract::{
    CONFIG_OVERRIDES_FACT_KEY, CONFIG_SELECTION_FACT_KEY, DEVICE_BINDINGS_FILE, DeviceBinding,
    DeviceBindingProblem, DeviceBindings, DeviceBindingsFile, DeviceBoundVia, DeviceLinkState,
    DeviceSystem, FactValue, HandsetBindingExpectation, HandsetBindingFile, HandsetBindingTarget,
    InstanceDeviceKind, InstanceId, MAX_DEVICE_BINDINGS_FILE_BYTES, OwnerEpoch,
    RuntimeControlPlaneStatus, RuntimeErrorCode, RuntimeFactRecord, RuntimeFactScope,
    RuntimeHandsetBinding, SecretField, SecretFingerprinter, device_bindings_path,
    device_bindings_schema, device_key_valid, handset_registry_sha256, parse_device_bindings,
    read_device_bindings, read_device_bindings_file,
};
use actingcommand_host_metrics::{
    LoopbackListener, ProcessImage, loopback_listener, process_image,
};
use actingcommand_ledger::Sha256SecretFingerprinter;
use actingcommand_runtime_client::{ClientCode, RuntimeClient};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod guarded;
pub use guarded::{
    BindingSnapshot, GroupBinding, PreparedBinding, PreparedGroupBinding, binding_snapshot,
    binding_ticket_valid, group_binding_snapshot, group_binding_ticket_valid, prepare_binding,
    prepare_group_binding,
};

pub const COMMAND: &str = "devices";
pub const LIST: &str = "list";
pub const BIND: &str = "bind";
pub const UNBIND: &str = "unbind";
/// #398 DB-1: `bind`'s candidate configuration, a file, in place of `--state-root`; #398 DB-2:
/// `list`'s too.
pub const CONFIG_FLAG: &str = "--config";
/// #398 DB-1: the channel `bind` writes; absent, the caller's own.
pub const BOUND_VIA_FLAG: &str = "--bound-via";
/// #398 DB-2: the salt the caller makes the device keys with ([`KeySalt`]), as text on the command
/// line (for scripts and tests: a command line is visible to the user's other processes).
pub const KEY_SALT_FLAG: &str = "--key-salt";
/// #398 DB-2 (the coordinator's addition to ruling 2): the same salt read from the environment
/// variable this flag names, of the Lab's own process: the form for a salt no other process may
/// see (the installer's).
pub const KEY_SALT_ENV_FLAG: &str = "--key-salt-env";
/// Ask for the effective bindings beside this listing, only in the installed key domain.
pub const WITH_RUNTIME_FLAG: &str = "--with-runtime";
/// Only a complete, matching comparison can supply a confirmation for a later binding change.
pub const BINDING_TICKET_FLAG: &str = "--binding-ticket";
/// The name of the complete, already bound group to review, never one of its aliases.
pub const GROUP_BINDING_TICKET_FLAG: &str = "--group-binding-ticket";
/// #398 DB-2: `bind`'s device key, in place of its handle.
pub const DEVICE_KEY_FLAG: &str = "--device-key";
/// #398 DB-2: the shortest salt, in bytes: the bound actingd holds the installation's own secret
/// (`secret_fingerprint_salt`) to.
pub const MIN_KEY_SALT_BYTES: usize = 16;
/// #398 DB-2: the longest salt, in bytes, the installation's own secret's bound too.
pub const MAX_KEY_SALT_BYTES: usize = 1024;
/// #398 DB-1: the one word [`BOUND_VIA_FLAG`] takes.
const UI: &str = "ui";
/// #398 DB-1: the member of `bind`'s answer that names the candidate configuration the alias was
/// checked in.
const CONFIG_MEMBER: &str = "config";
/// #398 DB-2: the member of a row, and of a bind by key's answer, that carries the device key.
const DEVICE_KEY_MEMBER: &str = "device_key";
/// Workflow #479 G1: the member of a row that names every alias the private file binds its device
/// to, in the file's order.
const BOUND_ALIASES_MEMBER: &str = "bound_aliases";
/// #398 DB-2: the member of a listing that read no binding, and the one word it says why with: no
/// state root is known (none was given or located, and no candidate configuration named one).
/// Fix round 1: `{why, cause?}` ([`not_done`]), the place's refusal its cause where a place was
/// asked ([`dispatch_unlocated`]).
const BINDINGS_UNREAD_MEMBER: &str = "bindings_unread";
const STATE_ROOT_UNKNOWN: &str = "state_root_unknown";
/// #398 DB-2 fix round 1: the member of a listing whose rows carry no `device_key` because the
/// selected configuration, which provides the installation's secret, cannot be read or decoded,
/// and the one word it says why with; `{why, cause}`, the reader's refusal its cause.
const DEVICE_KEYS_UNMADE_MEMBER: &str = "device_keys_unmade";
const CONFIG_UNREADABLE: &str = "config_unreadable";
/// #398 DB-2 fix round 1: the members of [`BINDINGS_UNREAD_MEMBER`] and
/// [`DEVICE_KEYS_UNMADE_MEMBER`]: the word, and the refusal that caused it as an outcome envelope.
const WHY_MEMBER: &str = "why";
const CAUSE_MEMBER: &str = "cause";
/// Workflow #513 hot slice 6: the members of `bind`'s and `unbind`'s answer that say whether only a
/// restart takes the change; whether the Runtime that runs took it; and, when it did not, why, as an
/// outcome envelope.
const RESTART_REQUIRED_MEMBER: &str = "restart_required";
const APPLIED_MEMBER: &str = "applied";
const NOT_APPLIED_MEMBER: &str = "not_applied";
/// Workflow #513 hot slice 6: the member of the answer, and of a refusal, of a change the Runtime was asked
/// to take, that says which private binding file is there now ([`FileNow`]).
const BINDING_FILE_MEMBER: &str = "binding_file";
/// Workflow #513 hot slice 6: the member of `bind`'s answer that names every alias whose row it wrote, the
/// alias named first, when it bound others of its device group too ([`with_group`]).
const CHANGED_ALIASES_MEMBER: &str = "changed_aliases";
/// Workflow #513 hot slice 6: the developer texts of a change the Runtime refused, by what became of the
/// file: put back, changed by another hand meanwhile, not put back. While somebody has the phone, and
/// ([`NO_START_TEXTS`]) when a start would refuse the file too.
const IN_USE_TEXTS: [&str; 3] = [
    "somebody has the phone: nothing changed, the private binding file is as it was; hand the phone back \
     or let its run end, then run the command again",
    "somebody has the phone, and the Runtime changed nothing; the private binding file was changed again \
     meanwhile, so it was not put back and the next start reads it as it is",
    "the Runtime refused the change, and the private binding file could not be put back: the next start \
     reads the change",
];
const NO_START_TEXTS: [&str; 3] = [
    "a start of the Runtime would refuse this binding, for the refusal's cause: nothing changed, the \
     private binding file is as it was",
    "a start of the Runtime would refuse this binding, for the refusal's cause; the private binding file \
     was changed again meanwhile, so it was not put back and the next start reads it as it is",
    "a start of the Runtime would refuse this binding, for the refusal's cause, and the private binding \
     file could not be put back: the next start reads the change and refuses it",
];
/// Workflow #513 hot slice 6: and of a change no answer settles.
const UNKNOWN_TEXT: &str = "the private binding file holds the change, and whether the Runtime took it is not known: \
     read the instance's status, or restart the Runtime, whose next start reads the file";
/// Workflow #513 hot slice 6: the developer text of an `unbind` of one of a phone's several applications
/// ([`phone_applications`]), which its refusal names.
const TOGETHER_TEXT: &str = "one phone has all the applications in aliases: taking it from one of them, or from all, is not \
     supported yet, and nothing changed; to take the phone away, take these applications out of the \
     configuration first (instance remove)";
/// #398 DB-2: the configuration member that holds the installation's own secret.
const SECRET_MEMBER: &str = "secret_fingerprint_salt";
/// #398 DB-2: the state adb reports for an authorized device that is online, the one state a
/// handset's device is bound in.
const STATE_DEVICE: &str = "device";
/// The transports of a row; a handset that declares none is on USB (actingd's reading).
const USB: &str = "usb";
const TCP: &str = "tcp";
/// Workflow #515 DEVICE-ROW: the services adb's wireless debugging names a device by in its serial
/// (a paired device's connection, its pairing, and the older discovery's service): a row whose
/// serial holds one is `tcp`.
const WIRELESS_SERVICES: [&str; 3] = [
    "._adb-tls-connect._tcp",
    "._adb-tls-pairing._tcp",
    "._adb._tcp",
];
/// Workflow #515 DEVICE-ROW: the serial adb gives a local emulator it found by its console port,
/// `emulator-<digits>`, before its digits.
const EMULATOR_CONSOLE_PREFIX: &str = "emulator-";
/// Workflow #479 F-2: the environment variables the Lab gives `acib` its salts under, in that one
/// child's environment alone: the salt of the rows' keys (`acib devices --key-salt-env`) and the
/// installation's own secret (`--binding-salt-env`), whose keys are the private file's.
pub const ACIB_KEY_SALT_VARIABLE: &str = "ACTINGCOMMAND_ACIB_KEY_SALT";
pub const ACIB_BINDING_SALT_VARIABLE: &str = "ACTINGCOMMAND_ACIB_BINDING_SALT";
/// Workflow #479 F-2: the member of a listing that has no iOS rows because `acib` gave none, and
/// the member of a row, and of an iOS bind's answer, that names its device system.
const IOS_DEVICES_UNLISTED_MEMBER: &str = "ios_devices_unlisted";
const SYSTEM_MEMBER: &str = "system";
/// Workflow #479 F-2: the connections `acib devices` names a phone's row by, the iOS rows'
/// `transport`.
const ACIB_CONNECTIONS: [&str; 3] = ["usb", "network", "unknown"];
const USAGE: &str = "usage: actinglab devices [--config <file>] [--root <install root>] [--key-salt <text> | --key-salt-env <NAME>]\n       actinglab devices bind <instance> (<handle> | --device-key <key> [--key-salt <text> | --key-salt-env <NAME>]) [--config <file>] [--root <install root>] [--bound-via ui]\n       actinglab devices unbind <instance>";

/// One run of `adb devices -l`: what it printed, or why it printed nothing.
pub enum AdbRun {
    Printed(String),
    /// adb did not start.
    NotStarted(std::io::Error),
    /// adb ended with a failure: its exit code and its error text, verbatim.
    Failed {
        exit_code: Option<i32>,
        stderr: String,
    },
}

/// Runs `adb devices -l` with the adb at `adb`; since 0.12.195 on the adb server of `server_port`
/// (`adb_gate.server_port`), started as every adb child is
/// (`actingcommand_contract::adb_child`).
pub fn run_adb(adb: &Path, server_port: u16) -> AdbRun {
    let mut command = adb_command(adb, server_port);
    command.args(["devices", "-l"]);
    crate::child::hide_window(&mut command);
    match command.output() {
        Err(error) => AdbRun::NotStarted(error),
        Ok(output) if output.status.success() => {
            AdbRun::Printed(String::from_utf8_lossy(&output.stdout).into_owned())
        }
        Ok(output) => AdbRun::Failed {
            exit_code: output.status.code(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        },
    }
}

/// Workflow #479 F-2: one run of `acib`: its arguments and the variables of that one child's
/// environment. A salt is only ever a value of `environment`, under the Lab's own names
/// ([`ACIB_KEY_SALT_VARIABLE`], [`ACIB_BINDING_SALT_VARIABLE`]); `removed` names the variable of
/// the Lab's own process a caller's salt was read from (`--key-salt-env`), which the child does not
/// inherit. Its `Debug` shows the variables' names and none of their values.
pub struct AcibCall {
    pub arguments: Vec<String>,
    pub environment: Vec<(&'static str, String)>,
    pub removed: Vec<String>,
}

impl fmt::Debug for AcibCall {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AcibCall")
            .field("arguments", &self.arguments)
            .field(
                "environment",
                &self
                    .environment
                    .iter()
                    .map(|(name, _)| *name)
                    .collect::<Vec<_>>(),
            )
            .field("removed", &self.removed)
            .finish()
    }
}

/// Workflow #479 F-2: what one run of `acib` gave.
pub enum AcibRun {
    /// It ended with status 0: its standard output, one JSON line.
    Answered(Vec<u8>),
    /// It ended with another status: its standard output, its problem line.
    Refused(Vec<u8>),
    /// It did not start.
    NotStarted(std::io::Error),
    /// Workflow #479 F-2 fix round 1: it had not ended with its answer when the Lab's wait
    /// ([`ACIB_WAIT_MS`]) passed, and the Lab ended it.
    Overdue,
    /// Workflow #479 F-2 fix round 1: it printed more than [`ACIB_OUTPUT_LIMIT_BYTES`] on one of
    /// its two streams, and the Lab ended it.
    TooLong,
    /// Workflow #479 F-2 fix round 1: the Lab asked it to end (past its wait, past its cap, or
    /// after a stream or its state could not be read) and ending it failed: it may still run.
    /// Fix round 2: this cause alone.
    NotEnded,
    /// Workflow #479 F-2 fix round 2: the Lab could not read whether it had ended, so it ended it,
    /// and ending it succeeded: it runs no more, and what it answered is not known.
    StateUnread,
}

/// Workflow #479 F-2 fix round 1: the deadline the Lab gives `acib` for one call (`--timeout-ms`):
/// 10 s, well under the 30 s the installer waits for a Lab call (register §1.475), so a listing
/// whose wait for Apple's device service runs out still answers adb's rows in time.
pub const ACIB_TIMEOUT_MS: u64 = 10_000;
/// Workflow #479 F-2 fix round 1: how long the Lab waits for `acib`, a little above its own
/// deadline: a child still running then is ended (it is the Lab's own child) and the call answers
/// `no_answer_in_time`.
pub const ACIB_WAIT_MS: u64 = 12_000;
/// Workflow #479 F-2 fix round 1: the most the Lab reads of each of `acib`'s two streams (its
/// output, and its errors, which are read and dropped); a child that prints more is ended and the
/// call answers `answer_too_long`. A `devices` line of many phones is a few kilobytes.
pub const ACIB_OUTPUT_LIMIT_BYTES: usize = 64 * 1024;
/// How often the Lab looks whether `acib` ended.
const ACIB_POLL_MS: u64 = 10;

/// Workflow #479 F-2 fix round 1: the bounds of one wait for `acib` ([`wait_acib`]).
#[derive(Debug, Clone, Copy)]
pub struct AcibBounds {
    /// The longest the Lab waits for the child to end with its answer.
    pub wait: Duration,
    /// The most read of each of its two streams.
    pub output_limit: usize,
    /// The time between two looks.
    pub poll: Duration,
}

impl AcibBounds {
    /// The bounds of [`run_acib`]: [`ACIB_WAIT_MS`], [`ACIB_OUTPUT_LIMIT_BYTES`] and a look every
    /// 10 ms.
    pub const fn lab() -> Self {
        Self {
            wait: Duration::from_millis(ACIB_WAIT_MS),
            output_limit: ACIB_OUTPUT_LIMIT_BYTES,
            poll: Duration::from_millis(ACIB_POLL_MS),
        }
    }
}

/// Workflow #479 F-2 fix round 1: a started `acib` as [`wait_acib`] follows it: the Lab's own
/// child process, or a test's scripted one.
pub trait AcibChild {
    /// Whether it ended, `Some(true)` with status 0; `None` while it runs.
    fn ended(&mut self) -> std::io::Result<Option<bool>>;
    /// Ends it and waits for its end.
    fn end(&mut self) -> std::io::Result<()>;
}

impl AcibChild for Child {
    fn ended(&mut self) -> std::io::Result<Option<bool>> {
        self.try_wait()
            .map(|status| status.map(|status| status.success()))
    }

    fn end(&mut self) -> std::io::Result<()> {
        self.kill()?;
        self.wait().map(|_| ())
    }
}

/// Workflow #479 F-2 fix round 1: the clock a wait for `acib` reads: the wall clock in
/// [`run_acib`], a test's own in its tests.
pub trait AcibClock {
    /// The time since the wait began.
    fn elapsed(&self) -> Duration;
    /// Waits `span` before the next look.
    fn pause(&self, span: Duration);
}

/// The wall clock of one wait, from its start.
struct WallClock(Instant);

impl AcibClock for WallClock {
    fn elapsed(&self) -> Duration {
        self.0.elapsed()
    }

    fn pause(&self, span: Duration) {
        std::thread::sleep(span);
    }
}

/// Workflow #479 F-2: runs `acib` at `acib` as `call` says, started as adb is: standard input from
/// nowhere, its output and errors through pipes (register §1.475), and the salts in its own
/// environment alone. Fix round 1: the call carries `acib`'s own deadline ([`ACIB_TIMEOUT_MS`],
/// [`AcibSalts::call`]), and the Lab waits for it within [`AcibBounds::lab`] ([`wait_acib`]).
pub fn run_acib(acib: &Path, call: &AcibCall) -> AcibRun {
    let mut command = Command::new(acib);
    command
        .args(&call.arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in &call.removed {
        command.env_remove(name);
    }
    for (name, value) in &call.environment {
        command.env(name, value);
    }
    crate::child::hide_window(&mut command);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return AcibRun::NotStarted(error),
    };
    let clock = WallClock(Instant::now());
    match (child.stdout.take(), child.stderr.take()) {
        (Some(stdout), Some(stderr)) => wait_acib(
            &mut child,
            Box::new(stdout),
            Box::new(stderr),
            AcibBounds::lab(),
            &clock,
        ),
        // Both were asked for as pipes, so both are there; without them no line can be read.
        _ => ended_as(&mut child, AcibRun::Refused(Vec::new())),
    }
}

/// Workflow #479 F-2 fix round 1: what one reader of a stream of `acib` read to the stream's end.
enum StreamRead {
    /// Its bytes (none for the errors, which are dropped).
    Ended(Vec<u8>),
    /// More than the limit.
    TooLong,
    /// The read failed.
    Failed,
}

/// Which of `acib`'s two streams a [`StreamRead`] is of.
#[derive(Clone, Copy)]
enum AcibStream {
    Output,
    Errors,
}

/// Reads `stream` to its end, at most `limit` bytes, keeping them when `keep` is set.
fn read_bounded(mut stream: Box<dyn Read + Send>, limit: usize, keep: bool) -> StreamRead {
    let mut kept = Vec::new();
    let mut read = 0_usize;
    let mut buffer = [0_u8; 8192];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => return StreamRead::Ended(kept),
            Ok(count) => {
                read = read.saturating_add(count);
                if read > limit {
                    return StreamRead::TooLong;
                }
                if keep {
                    kept.extend_from_slice(&buffer[..count]);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return StreamRead::Failed,
        }
    }
}

/// `child`'s run as `run` once it is ended; [`AcibRun::NotEnded`] when ending it fails.
fn ended_as(child: &mut dyn AcibChild, run: AcibRun) -> AcibRun {
    match child.end() {
        Ok(()) => run,
        Err(_) => AcibRun::NotEnded,
    }
}

/// Workflow #479 F-2 fix round 1: follows the started `acib` `child`, whose standard output and
/// errors are `output` and `errors`, within `bounds` on `clock`. Each stream is read on a thread
/// of its own, at most `bounds.output_limit` bytes (the errors read and dropped), so a child that
/// fills a pipe never blocks. The run is the child's answer once it ended and both streams
/// reached their end; a stream past the limit ends the child, [`AcibRun::TooLong`]; a child (or
/// a stream) not at its end when `bounds.wait` has passed is ended, [`AcibRun::Overdue`]; a
/// stream that cannot be read ends the child, as a line the Lab cannot read
/// ([`AcibRun::Refused`] with nothing). Fix round 2, one word each: a state that cannot be read
/// ends the child, [`AcibRun::StateUnread`]; ending the child failing, whatever asked for it, is
/// [`AcibRun::NotEnded`].
pub fn wait_acib(
    child: &mut dyn AcibChild,
    output: Box<dyn Read + Send>,
    errors: Box<dyn Read + Send>,
    bounds: AcibBounds,
    clock: &dyn AcibClock,
) -> AcibRun {
    let (sender, receiver) = mpsc::channel();
    for (stream, which) in [(output, AcibStream::Output), (errors, AcibStream::Errors)] {
        let sender = sender.clone();
        let limit = bounds.output_limit;
        let keep = matches!(which, AcibStream::Output);
        // A reader the wait no longer listens to ends with its stream (the ended child's pipe);
        // nothing joins it, and what it would send has nobody left to read it.
        let _reader = std::thread::spawn(move || {
            let read = read_bounded(stream, limit, keep);
            sender.send((which, read)).ok();
        });
    }
    drop(sender);
    let mut answer = None;
    let mut errors_read = false;
    let mut status = None;
    loop {
        while let Ok((which, read)) = receiver.try_recv() {
            match (which, read) {
                (_, StreamRead::TooLong) => return end_unless(child, status, AcibRun::TooLong),
                (_, StreamRead::Failed) => {
                    return end_unless(child, status, AcibRun::Refused(Vec::new()));
                }
                (AcibStream::Output, StreamRead::Ended(bytes)) => answer = Some(bytes),
                (AcibStream::Errors, StreamRead::Ended(_)) => errors_read = true,
            }
        }
        if status.is_none() {
            match child.ended() {
                Ok(ended) => status = ended,
                // Fix round 2: whether it ended is not known here, so the Lab ends it; ended, the
                // state that could not be read is the word, else `not_ended` (`ended_as`).
                Err(_) => return ended_as(child, AcibRun::StateUnread),
            }
        }
        if let (Some(success), true) = (status, errors_read)
            && let Some(answer) = answer.take()
        {
            return if success {
                AcibRun::Answered(answer)
            } else {
                AcibRun::Refused(answer)
            };
        }
        if clock.elapsed() >= bounds.wait {
            return end_unless(child, status, AcibRun::Overdue);
        }
        clock.pause(bounds.poll);
    }
}

/// `run` for `child`, ended first unless it already ended (`status` is some).
fn end_unless(child: &mut dyn AcibChild, status: Option<bool>, run: AcibRun) -> AcibRun {
    if status.is_some() {
        run
    } else {
        ended_as(child, run)
    }
}

/// Workflow #479 F-2: the salts of one `acib devices` call: the rows' keys under `key`, and the
/// keys under the installation's own secret beside them (`binding`); `removed`, the variable of
/// the Lab's process a caller's salt came from.
struct AcibSalts<'a> {
    key: Option<&'a [u8]>,
    binding: Option<&'a [u8]>,
    removed: Option<&'a str>,
}

impl AcibSalts<'_> {
    /// The call: `devices`, `--key-salt-env` naming the Lab's variable when there is a key salt,
    /// and `--binding-salt-env` when there is a secret too; the salts as those variables' values.
    /// Fix round 1: and `--timeout-ms` [`ACIB_TIMEOUT_MS`], `acib`'s own deadline.
    fn call(&self) -> AcibCall {
        let mut arguments = vec!["devices".to_owned()];
        let mut environment = Vec::new();
        if let Some(key) = self.key {
            arguments.push("--key-salt-env".to_owned());
            arguments.push(ACIB_KEY_SALT_VARIABLE.to_owned());
            environment.push((
                ACIB_KEY_SALT_VARIABLE,
                String::from_utf8_lossy(key).into_owned(),
            ));
            if let Some(binding) = self.binding {
                arguments.push("--binding-salt-env".to_owned());
                arguments.push(ACIB_BINDING_SALT_VARIABLE.to_owned());
                environment.push((
                    ACIB_BINDING_SALT_VARIABLE,
                    String::from_utf8_lossy(binding).into_owned(),
                ));
            }
        }
        arguments.push("--timeout-ms".to_owned());
        arguments.push(ACIB_TIMEOUT_MS.to_string());
        AcibCall {
            arguments,
            environment,
            removed: self.removed.map(str::to_owned).into_iter().collect(),
        }
    }
}

/// Workflow #479 F-2: one phone `acib devices` lists: its connection, its key under the call's key
/// salt and its key under the installation's secret, each when the call gave its salt. No
/// identifier of the phone.
struct IosListed {
    connection: String,
    device_key: Option<String>,
    binding_key: Option<String>,
}

/// Workflow #479 F-2: the line `acib devices` answers.
#[derive(Deserialize)]
struct AcibDevicesLine {
    devices: Vec<AcibDevice>,
}

#[derive(Deserialize)]
struct AcibDevice {
    connection: String,
    #[serde(default)]
    device_key: Option<String>,
    #[serde(default)]
    binding_key: Option<String>,
}

/// Workflow #479 F-2: the line `acib` answers when it refuses: its problem word.
#[derive(Deserialize)]
struct AcibProblemLine {
    problem: String,
}

/// Workflow #479 F-2: the phones `acib` at `acib` lists under `salts`, in its order; `None` when no
/// iOS phone is to be listed (`acib` is not installed and `ios_configured` is false: the listing
/// is as before). Otherwise [`ios_phones`].
fn ios_listing(
    acib: &Path,
    ios_configured: bool,
    salts: &AcibSalts<'_>,
    run: &dyn Fn(&Path, &AcibCall) -> AcibRun,
) -> Option<Result<Vec<IosListed>, IosListProblem>> {
    (ios_configured || acib.is_file()).then(|| ios_phones(acib, salts, run))
}

/// Workflow #479 F-2: the phones `acib` at `acib` lists under `salts`, in its order. `acib` not
/// installed (no file there; nothing is started), not started, refusing or answering a line this
/// does not read is its word of `ios_list_problem`.
fn ios_phones(
    acib: &Path,
    salts: &AcibSalts<'_>,
    run: &dyn Fn(&Path, &AcibCall) -> AcibRun,
) -> Result<Vec<IosListed>, IosListProblem> {
    if !acib.is_file() {
        return Err(IosListProblem::NotInstalled);
    }
    ios_rows(acib, salts, run)
}

/// Workflow #479 F-2: one `acib devices` run under `salts` and its rows; a key not of the
/// contract's form, or a connection `acib` does not name, is a line this does not read.
fn ios_rows(
    acib: &Path,
    salts: &AcibSalts<'_>,
    run: &dyn Fn(&Path, &AcibCall) -> AcibRun,
) -> Result<Vec<IosListed>, IosListProblem> {
    let line = match run(acib, &salts.call()) {
        AcibRun::NotStarted(_) => return Err(IosListProblem::NotStarted),
        // Workflow #479 F-2 fix round 1: past the Lab's wait, past its cap, or not ended; fix
        // round 2: or ended because its state could not be read.
        AcibRun::Overdue => return Err(IosListProblem::NoAnswerInTime),
        AcibRun::TooLong => return Err(IosListProblem::AnswerTooLong),
        AcibRun::NotEnded => return Err(IosListProblem::NotEnded),
        AcibRun::StateUnread => return Err(IosListProblem::StateUnreadable),
        AcibRun::Refused(stdout) => {
            return Err(serde_json::from_slice::<AcibProblemLine>(&stdout)
                .ok()
                .and_then(|refused| {
                    IosListProblem::ALL
                        .iter()
                        .copied()
                        .find(|word| word.as_str() == refused.problem)
                })
                .unwrap_or(IosListProblem::AnswerUnreadable));
        }
        AcibRun::Answered(stdout) => serde_json::from_slice::<AcibDevicesLine>(&stdout)
            .map_err(|_| IosListProblem::AnswerUnreadable)?,
    };
    let key_of = |key: Option<String>, given: bool| match (key, given) {
        (Some(key), true) if device_key_valid(&key) => Ok(Some(key)),
        (None, false) => Ok(None),
        _ => Err(IosListProblem::AnswerUnreadable),
    };
    line.devices
        .into_iter()
        .map(|device| {
            if !ACIB_CONNECTIONS.contains(&device.connection.as_str()) {
                return Err(IosListProblem::AnswerUnreadable);
            }
            Ok(IosListed {
                connection: device.connection,
                device_key: key_of(device.device_key, salts.key.is_some())?,
                binding_key: key_of(
                    device.binding_key,
                    salts.key.is_some() && salts.binding.is_some(),
                )?,
            })
        })
        .collect()
}

/// One device row of `adb devices -l`.
struct Listed {
    serial: String,
    state: String,
    /// Workflow #515 DEVICE-ROW: [`USB`] or [`TCP`], as [`row_transport`] reads the row.
    transport: &'static str,
    transport_id: Option<String>,
    model: Option<String>,
}

impl Listed {
    fn transport(&self) -> &'static str {
        self.transport
    }

    /// `<transport>:<transport_id>`; none when adb gave no transport id.
    fn handle(&self) -> Option<String> {
        self.transport_id
            .as_ref()
            .map(|id| format!("{}:{id}", self.transport()))
    }
}

/// The device rows of `adb devices -l`: after the header, one line per device, its serial, its
/// state and `key:value` words; the adb server's own `*` lines are not devices. Workflow #515
/// DEVICE-ROW: a row's transport is [`row_transport`]'s reading of its serial and its `usb:` word.
fn parse_listing(text: &str) -> Vec<Listed> {
    text.lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty() && !line.starts_with("List of devices") && !line.starts_with('*')
        })
        .filter_map(listed_row)
        .collect()
}

fn listed_row(line: &str) -> Option<Listed> {
    let mut words = line.split_whitespace();
    let serial = words.next()?.to_owned();
    let state = words.next()?.to_owned();
    let mut usb_word = false;
    let mut transport_id = None;
    let mut model = None;
    for word in words {
        if word.starts_with("usb:") {
            usb_word = true;
        } else if let Some(id) = word.strip_prefix("transport_id:") {
            transport_id = Some(id.to_owned());
        } else if let Some(name) = word.strip_prefix("model:") {
            model = Some(name.to_owned());
        }
    }
    Some(Listed {
        transport: row_transport(&serial, usb_word),
        serial,
        state,
        transport_id,
        model,
    })
}

/// For a comparison every row must be accounted for. `run_adb` preserves the old listing's
/// lossy decoding: a replacement character anywhere means we cannot establish that this was
/// lossless, even on a line we would otherwise skip. `lines` accepts both LF and CRLF.
fn complete_listing(text: &str) -> Option<Vec<Listed>> {
    if !text.ends_with('\n') || text.contains(char::REPLACEMENT_CHARACTER) {
        return None;
    }
    let mut header = false;
    let mut rows = Vec::new();
    for line in text.lines() {
        if line.chars().any(|c| c.is_control() && c != '\t') {
            return None;
        }
        let line = line.trim();
        if line.is_empty() || line.starts_with("* daemon ") {
            continue;
        }
        if !header {
            if line != "List of devices attached" {
                return None;
            }
            header = true;
            continue;
        }
        if line.starts_with("List of devices") || line.starts_with('*') {
            return None;
        }
        let row = listed_row(line)?;
        // A key:value word where the state should be is not a state. No optional word
        // (in particular usb: or transport_id:) is needed, including on a Windows host.
        if row.state.contains(':') {
            return None;
        }
        rows.push(row);
    }
    header.then_some(rows)
}

/// Workflow #515 DEVICE-ROW (`contracts/device-binding.md`, "Choosing a device"): the transport of
/// the row of `adb devices -l` whose serial is `serial`, `usb_word` telling whether the row has a
/// `usb:` word. adb writes that word only on a system that names a device's USB path, and Windows
/// does not: there the row of a device plugged in by USB has none. So a row with the word is
/// [`USB`], as before; one without it is read by the form of its serial: [`TCP`] for a network
/// serial ([`network_serial`]) or a local emulator's console serial, `emulator-<digits>`, and
/// [`USB`] for any other. Reads nothing of the system.
fn row_transport(serial: &str, usb_word: bool) -> &'static str {
    if !usb_word && (network_serial(serial) || emulator_console_serial(serial)) {
        TCP
    } else {
        USB
    }
}

/// Workflow #515 DEVICE-ROW: whether `serial` names a device on the network: `<host>:<port>`, the
/// host an IPv4 address, a host name or an IPv6 address in brackets (with its zone or without),
/// the port a decimal number of a TCP port; or a serial that holds one of adb's
/// wireless-debugging services ([`WIRELESS_SERVICES`]).
fn network_serial(serial: &str) -> bool {
    if WIRELESS_SERVICES
        .iter()
        .any(|service| serial.contains(service))
    {
        return true;
    }
    let Some((host, port)) = serial.rsplit_once(':') else {
        return false;
    };
    if !port.bytes().all(|byte| byte.is_ascii_digit()) || port.parse::<u16>().is_err() {
        return false;
    }
    match host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
    {
        Some(bracketed) => {
            let address = bracketed
                .split_once('%')
                .map_or(bracketed, |(address, _zone)| address);
            address.parse::<Ipv6Addr>().is_ok()
        }
        None => host.parse::<Ipv4Addr>().is_ok() || host_name(host),
    }
}

/// Workflow #515 DEVICE-ROW: whether `host` is a host name: labels of ASCII letters, digits and
/// hyphens, separated by dots, none empty and none beginning or ending with a hyphen.
fn host_name(host: &str) -> bool {
    host.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

/// Workflow #515 DEVICE-ROW: whether `serial` is a local emulator's console serial,
/// `emulator-<digits>` ([`EMULATOR_CONSOLE_PREFIX`]): an emulator, never a device on USB.
fn emulator_console_serial(serial: &str) -> bool {
    serial
        .strip_prefix(EMULATOR_CONSOLE_PREFIX)
        .is_some_and(|port| !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit()))
}

/// The parts of `actingd.config.json` a binding checks.
#[derive(Deserialize)]
struct ConfigFile {
    instances: Vec<ConfigInstance>,
}

#[derive(Deserialize)]
struct ConfigInstance {
    alias: String,
    #[serde(default)]
    device: Option<ConfigDevice>,
    /// Workflow #479 G1: the entry's `device_group`, read as it is written: a bind compares the
    /// text alone ([`ConfigInstance::device_group`]) and refuses nothing else of the member, whose
    /// rules are actingd's.
    #[serde(default)]
    device_group: Option<Value>,
}

#[derive(Deserialize)]
struct ConfigDevice {
    kind: InstanceDeviceKind,
    /// #398 DB-2: a handset's transport; absent, [`USB`], as actingd reads it.
    #[serde(default)]
    transport: Option<String>,
    /// Workflow #479 F-2: a handset's device system; absent, Android, as actingd reads it.
    #[serde(default)]
    system: Option<String>,
}

impl ConfigInstance {
    /// Workflow #479 F-2: whether the entry is an iOS handset (`device.kind` `handset`,
    /// `device.system` `ios`); actingd refuses any other use of `system`.
    fn ios_handset(&self) -> bool {
        self.device.as_ref().is_some_and(|device| {
            device.kind == InstanceDeviceKind::Handset
                && device.system.as_deref() == Some(DeviceSystem::Ios.as_str())
        })
    }

    /// Workflow #479 G1: the device group the entry names, when it names one as text.
    fn device_group(&self) -> Option<&str> {
        self.device_group.as_ref().and_then(Value::as_str)
    }
}

/// #398 DB-2: a salt the caller gives for the device keys (`--key-salt <text>`, or
/// `--key-salt-env <NAME>`, the variable of the Lab's own process): [`MIN_KEY_SALT_BYTES`] to
/// [`MAX_KEY_SALT_BYTES`] bytes of text, the bounds of the installation's own secret. The
/// installer makes a random one for each run and gives it to the listing and to the bind. It is
/// never printed, logged or written: its `Debug` shows none of it, and no answer, outcome value
/// or developer line carries it. Workflow #479 F-2: it remembers the variable it was read from,
/// which `acib`'s environment does not inherit (the salt reaches `acib` under the Lab's own name).
pub struct KeySalt {
    bytes: Vec<u8>,
    variable: Option<String>,
}

impl KeySalt {
    /// The salt `text`; one outside the bounds is `actingctl_usage_invalid` naming
    /// [`KEY_SALT_FLAG`], `out_of_range` with the bounds (never the text).
    pub fn new(text: &str) -> Result<Self, Outcome> {
        Self::given(text, KEY_SALT_FLAG)
    }

    /// The salt `text`, given by `flag`; one outside the bounds is refused naming `flag`.
    fn given(text: &str, flag: &str) -> Result<Self, Outcome> {
        if !(MIN_KEY_SALT_BYTES..=MAX_KEY_SALT_BYTES).contains(&text.len()) {
            return Err(
                cli_line::usage_invalid(Some(flag), ArgumentProblem::OutOfRange)
                    .range_min(MIN_KEY_SALT_BYTES)
                    .range_max(MAX_KEY_SALT_BYTES),
            );
        }
        Ok(Self {
            bytes: text.as_bytes().to_vec(),
            variable: None,
        })
    }

    /// #398 DB-2: the salt of the environment variable `name` of this process, as `environment`
    /// reads it (`std::env::var_os` in [`dispatch`]). A name that no variable can have (empty, or
    /// holding `=` or NUL) is `actingctl_usage_invalid` [`KEY_SALT_ENV_FLAG`] `not_recognised`; a
    /// variable that is unset, empty or not UTF-8 `unusable`; one outside the bounds
    /// `out_of_range`. No refusal carries the value; the flag names the variable.
    fn from_environment(
        name: &str,
        environment: &dyn Fn(&str) -> Option<OsString>,
    ) -> Result<Self, Outcome> {
        let refused = |problem| cli_line::usage_invalid(Some(KEY_SALT_ENV_FLAG), problem);
        if name.is_empty() || name.contains(['=', '\0']) {
            return Err(refused(ArgumentProblem::NotRecognised));
        }
        let value = environment(name).ok_or_else(|| refused(ArgumentProblem::Unusable))?;
        let text = value
            .to_str()
            .filter(|text| !text.is_empty())
            .ok_or_else(|| refused(ArgumentProblem::Unusable))?;
        let mut salt = Self::given(text, KEY_SALT_ENV_FLAG)?;
        salt.variable = Some(name.to_owned());
        Ok(salt)
    }

    /// Workflow #479 INST-H: the salt of the environment variable `name` of this process, read and
    /// refused as `--key-salt-env <NAME>` is (`KEY_SALT_ENV_FLAG` named, never the value): the Lab's
    /// `instance add --handset` and `instance device --handset` take it the same way.
    pub fn of_variable(name: &str) -> Result<Self, Outcome> {
        Self::from_environment(name, &|name: &str| std::env::var_os(name))
    }
}

impl fmt::Debug for KeySalt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("KeySalt(<redacted>)")
    }
}

/// #398 DB-2 (`contracts/device-binding.md`, "Identity, label and fingerprint"): what a row's
/// device key is made with. The key is the contract's fingerprint of the device's serial, made by
/// the one function the ledger fingerprints a handset's serial with (`Sha256SecretFingerprinter`,
/// the field `device_serial`), keyed by the caller's salt or by the installation's own secret:
/// `sha256:` and 64 lowercase hexadecimal digits, the same at every listing while its key is the
/// same, never the serial. Under the installation's secret it is the fingerprint the ledger
/// records for the device (`runtime.instance_bound`'s `device.fingerprint`).
struct Keyer(Sha256SecretFingerprinter);

impl Keyer {
    /// The keys of `salt`, a salt or a secret of [`MIN_KEY_SALT_BYTES`] bytes at least, so never
    /// empty, the one thing the fingerprinter refuses; were it refused, `fingerprinter_failed`.
    fn new(salt: &[u8]) -> Result<Self, Outcome> {
        Sha256SecretFingerprinter::new(salt)
            .map(Self)
            .map_err(|_| Outcome::new(SanitizationCode::FingerprinterFailed))
    }

    /// The device key of `serial`; a fingerprint the contract refuses is its refusal's code.
    fn device_key(&self, serial: &str) -> Result<String, Outcome> {
        self.0
            .fingerprint(SecretField::DeviceSerial, serial)
            .map(|fingerprint| fingerprint.as_str().to_owned())
            .map_err(|error| Outcome::new(error.code()))
    }
}

/// #398 DB-2: the installation's own secret the configuration `document` provides: its
/// `secret_fingerprint_salt` when that is text of [`MIN_KEY_SALT_BYTES`] to
/// [`MAX_KEY_SALT_BYTES`] bytes, the bounds actingd holds it to; none otherwise (a configuration
/// without one, or with one actingd refuses, provides no secret).
fn secret_of(document: &Value) -> Option<Vec<u8>> {
    document
        .get(SECRET_MEMBER)
        .and_then(Value::as_str)
        .filter(|secret| (MIN_KEY_SALT_BYTES..=MAX_KEY_SALT_BYTES).contains(&secret.len()))
        .map(|secret| secret.as_bytes().to_vec())
}

/// The configuration `config` as one JSON document, read as [`configured_instances`] reads it
/// (`config_read_failed`, `config_decode_failed`, each with its `path`).
fn configuration_document(config: &Path) -> Result<Value, Outcome> {
    let bytes = configuration_bytes(config)?;
    serde_json::from_slice::<Value>(&bytes).map_err(|error| decode_failed(config, &error))
}

/// Since 0.12.195: the port of the adb server the configuration `document` names
/// (`adb_gate.server_port`), adb's own when it names none; one that is no port is
/// `config_value_invalid` naming the key, as at a start.
fn server_port_of(document: &Value) -> Result<u16, Outcome> {
    actingcommand_runtime_config::adb_gate::server_port(document)
        .map_err(|failure| failure.outcome())
}

/// Workflow #479 F-2: whether the configuration `document` has an iOS handset.
fn ios_configured(document: &Value) -> bool {
    ConfigFile::deserialize(document)
        .is_ok_and(|file| file.instances.iter().any(ConfigInstance::ios_handset))
}

/// The install root's programs a `devices` call runs: its adb and (Workflow #479 F-2) its acib;
/// since 0.12.195 with the port of the adb server the adb asks.
struct Tools {
    adb: PathBuf,
    acib: PathBuf,
    server_port: u16,
}

impl Tools {
    /// These tools with their adb on the server of `server_port`.
    fn on(self, server_port: u16) -> Self {
        Self {
            server_port,
            ..self
        }
    }
}

/// The tools of the install root `install_root`: `<install root>\tools\platform-tools\adb.exe`
/// and `<install root>\tools\acib.exe`. Workflow #479 F-3a: the acib is the contract's one
/// place (`acib_path`), the one the Runtime's capture of an iOS handset runs too. Since 0.12.195:
/// the adb on adb's own server port until a configuration that was read names another
/// ([`Tools::on`]).
fn tools_of(install_root: &Path) -> Tools {
    Tools {
        adb: install_root
            .join("tools")
            .join("platform-tools")
            .join("adb.exe"),
        acib: actingcommand_contract::acib_path(install_root),
        server_port: DEFAULT_ADB_SERVER_PORT,
    }
}

/// The configuration of the install root and its tools, found as the Lab's `packs` finds
/// them (command table D5): `root`'s, else those of the install root this executable runs from.
/// Its adb is `<install root>\tools\platform-tools\adb.exe`, its acib
/// `<install root>\tools\acib.exe`.
fn install(root: Option<&Path>) -> Result<(PathBuf, Tools), Outcome> {
    let config = crate::packs::selected_config(root).map_err(|error| error.outcome())?;
    let install_root = root
        .map(Path::to_path_buf)
        .or_else(crate::packs::executable_install_root)
        .ok_or_else(|| Outcome::new(ActingctlCode::InstallRootUnresolved))?;
    Ok((config, tools_of(&install_root)))
}

/// #398 DB-1 fix round 1: the adb a bind against a candidate configuration lists the devices
/// with: that of `root` (`--root`) when it is given, else that of the install root the program
/// at `program` runs from by its place alone (`locate::root_of_place`). No configuration of the root
/// is read, so a root whose files are laid and that has none yet binds. Neither root:
/// `install_root_unresolved`. Workflow #479 F-2: and the acib of that root. Since 0.12.200 an A/B
/// installation's is refused as the installer refuses it (`locate::refuse_ab_root`), a program in a
/// slot too.
fn candidate_tools(root: Option<&Path>, program: Option<&Path>) -> Result<Tools, Outcome> {
    let install_root = match (root, program) {
        (Some(root), _) => {
            crate::locate::refuse_ab_root(InstallLocation::Status, root)?;
            Some(root.to_path_buf())
        }
        (None, Some(program)) => crate::locate::root_of_place(program)?,
        (None, None) => None,
    };
    install_root
        .map(|install_root| tools_of(&install_root))
        .ok_or_else(|| Outcome::new(ActingctlCode::InstallRootUnresolved))
}

/// The private binding file of `state_root`; one that breaks its rules is
/// `device_bindings_invalid` with the file's `path` and its `device_binding_problem`.
fn bindings(state_root: &Path) -> Result<DeviceBindings, Outcome> {
    read_device_bindings(state_root).map_err(|problem| {
        Outcome::new(ActingctlCode::DeviceBindingsInvalid)
            .path(device_bindings_path(state_root))
            .device_binding_problem(problem)
    })
}

/// adb's text with every serial `bindings` binds replaced by its device's label, and whether one
/// was (model-398 §3.5 rule 4).
fn redacted(text: &str, bindings: &DeviceBindings) -> (String, bool) {
    let mut text = text.to_owned();
    let mut replaced = false;
    // Workflow #479 F-2: an iOS row holds no serial, so adb's text cannot name it.
    for (serial, alias) in bindings
        .iter()
        .filter_map(|binding| binding.serial().map(|serial| (serial, &binding.alias)))
    {
        if text.contains(serial) {
            text = text.replace(serial, &format!("[device:handset:{alias}]"));
            replaced = true;
        }
    }
    (text, replaced)
}

/// The device rows the adb of `tools` lists now; a run that gives none is `device_list_failed` with
/// the adb (`adb_path`), caused by the OS's failure to start it or by adb's own
/// (`foreign_adb_error`, its exit code and its error text with the bound serials replaced).
fn listing(
    tools: &Tools,
    bindings: &DeviceBindings,
    run: &dyn Fn(&Path, u16) -> AdbRun,
) -> Result<Vec<Listed>, Outcome> {
    listing_for(tools, bindings, run, false)
}

fn listing_for(
    tools: &Tools,
    bindings: &DeviceBindings,
    run: &dyn Fn(&Path, u16) -> AdbRun,
    with_runtime: bool,
) -> Result<Vec<Listed>, Outcome> {
    let adb = tools.adb.as_path();
    let failed = Outcome::new(ActingctlCode::DeviceListFailed).adb_path(adb);
    match run(adb, tools.server_port) {
        // The process succeeded but its listing is not usable. The text may contain serials;
        // there is no foreign error message to attach.
        AdbRun::Printed(text) if with_runtime => complete_listing(&text).ok_or(failed),
        AdbRun::Printed(text) => Ok(parse_listing(&text)),
        AdbRun::NotStarted(error) => {
            Err(failed.caused_by(Outcome::from_io_error(&error, IoOp::Spawn).path(adb)))
        }
        AdbRun::Failed { exit_code, stderr } => {
            let (text, replaced) = redacted(&stderr, bindings);
            let mut cause = Outcome::new(ContractCode::ForeignAdbError)
                .raw_source(RawSource::Adb)
                .raw_text(text);
            if replaced {
                cause = cause.raw_text_redacted(true);
            }
            if let Some(exit_code) = exit_code {
                cause = cause.exit_code(i64::from(exit_code));
            }
            Err(failed.caused_by(cause))
        }
    }
}

/// `{devices: [{handle?, device_key?, transport, state, model?, bound_aliases?, endpoint?}]}`:
/// every device adb lists now, in its order, with the aliases the private file of `state_root`
/// binds it to (Workflow #479 G1: all of them, in the file's order). No row names a serial; a
/// loopback `tcp` row (an emulator) names its `endpoint`. #398 DB-2:
/// each row carries its `device_key` when the selected configuration provides the installation's
/// own secret ([`list_from`], the state root given); fix round 1: one that cannot be read provides
/// none, and the answer says so (`device_keys_unmade`).
pub fn list(
    state_root: &Path,
    root: Option<&Path>,
    run: &dyn Fn(&Path, u16) -> AdbRun,
) -> Result<Value, Outcome> {
    let against = Against::StateRoot(state_root.to_path_buf());
    let request = ListRequest {
        against: &against,
        root,
        key_salt: None,
        unlocated: None,
    };
    list_from(&request, None, run)
}

/// #398 DB-2: one listing: whose private binding file it reads (`against`), the install root a
/// call names (`--root`) and the caller's salt (`--key-salt`). Fix round 1: and, where a place was
/// asked for the state root and located none, its refusal (`unlocated`), the cause of
/// `bindings_unread`.
pub struct ListRequest<'a> {
    pub against: &'a Against,
    pub root: Option<&'a Path>,
    pub key_salt: Option<&'a KeySalt>,
    pub unlocated: Option<&'a Outcome>,
}

/// #398 DB-2 (`contracts/device-binding.md`, "Choosing a device"): [`list`] for the program at
/// `program`, whose place names the install root where neither the state root nor `root` does.
/// - Against a state root: its bindings, and the adb of the install root found as before
///   ([`install`]: `root`, else the root the executable runs from); the device keys under the salt,
///   else under the selected configuration's secret (read as `bind` reads it). Fix round 1: a configuration that cannot be read or decoded provides no
///   secret, so the rows carry no key and the answer says so, the reader's refusal
///   (`config_read_failed`, `config_decode_failed`) its cause (`device_keys_unmade`
///   `config_unreadable`); the listing is not refused for it. Since 0.12.195 the adb asks the
///   server of the configuration's `adb_gate.server_port`, here and against a candidate; a value
///   that is no port refuses the call (`config_value_invalid`).
/// - Against a candidate configuration: the bindings of the state root it names, the adb of
///   `root`, else of the root the program runs from by its place ([`candidate_tools`]; no
///   configuration of that root is read), the keys under the salt, else under the candidate's secret.
/// - Against neither: no binding is read, the adb as against a candidate, the keys under the salt
///   alone; the answer says that the bindings were not read, and why (`bindings_unread`
///   `state_root_unknown`), so that no row's missing `bound_aliases` reads as "nothing is bound";
///   fix round 1: the request's `unlocated` its cause.
pub fn list_from(
    request: &ListRequest<'_>,
    program: Option<&Path>,
    run: &dyn Fn(&Path, u16) -> AdbRun,
) -> Result<Value, Outcome> {
    list_with_acib(request, program, run, &run_acib)
}

/// Workflow #479 F-2 (`contracts/device-binding.md`, "An iOS handset"): [`list_from`] with `acib`
/// for its run of `acib devices` ([`run_acib`] in [`list_from`]; a test's scripted `acib`). After
/// adb's rows come the phones `acib` lists, each `{device_key?, system: "ios", transport,
/// bound_aliases?}`: its key under the caller's salt, else under the installation's own secret
/// (the rule of adb's rows), and the aliases of the iOS rows of the private file whose key is the
/// phone's key under that secret. A salt reaches `acib` only as a variable of its environment
/// ([`AcibSalts`]). When `acib` is not installed and the configuration this listing reads has no
/// iOS handset nothing is asked and the answer is as before; otherwise a listing `acib` did not
/// give is the member `ios_devices_unlisted` `{why}` beside adb's rows, and the listing answers.
pub fn list_with_acib(
    request: &ListRequest<'_>,
    program: Option<&Path>,
    run: &dyn Fn(&Path, u16) -> AdbRun,
    acib: &dyn Fn(&Path, &AcibCall) -> AcibRun,
) -> Result<Value, Outcome> {
    let salt = request.key_salt.map(|salt| salt.bytes.as_slice());
    let (bindings, tools, secret, unmade, ios_configured) = match request.against {
        Against::StateRoot(state_root) => {
            let bindings = bindings(state_root)?;
            let (config, tools) = install(request.root)?;
            // Workflow #479 F-2: the secret is read beside a caller's salt too, for the iOS rows'
            // keys under it (the binding keys); its refusal is said only where the rows' keys
            // needed it, as before. Since 0.12.195: and the adb server of the same configuration,
            // adb's own where it cannot be read, which refuses no listing.
            let document = configuration_document(&config);
            let server_port = document
                .as_ref()
                .map_or(Ok(DEFAULT_ADB_SERVER_PORT), server_port_of)?;
            let (secret, unmade, ios_configured) = match (salt, document) {
                (_, Ok(document)) => (secret_of(&document), None, ios_configured(&document)),
                (Some(_), Err(_)) => (None, None, false),
                (None, Err(refused)) => (None, Some(refused), false),
            };
            (
                Some(bindings),
                tools.on(server_port),
                secret,
                unmade,
                ios_configured,
            )
        }
        Against::Candidate(file) => {
            let tools = candidate_tools(request.root, program)?;
            let candidate = read_candidate(file)?;
            let ios_configured = candidate.instances.iter().any(ConfigInstance::ios_handset);
            (
                Some(bindings(&candidate.state_root)?),
                tools.on(candidate.server_port),
                candidate.secret,
                None,
                ios_configured,
            )
        }
        Against::Unnamed => (
            None,
            candidate_tools(request.root, program)?,
            None,
            None,
            false,
        ),
    };
    let key_salt = salt.or(secret.as_deref());
    let keyer = key_salt.map(Keyer::new).transpose()?;
    let salts = AcibSalts {
        key: key_salt,
        binding: secret.as_deref(),
        removed: request.key_salt.and_then(|salt| salt.variable.as_deref()),
    };
    let Discovered {
        devices, unlisted, ..
    } = discovered(
        &Devices {
            tools: &tools,
            run,
            acib,
        },
        bindings.as_ref(),
        keyer.as_ref(),
        &salts,
        ios_configured,
        false,
    )?;
    let detail = cli_line::detail().unwrap_or(Detail::Full);
    let mut answer = Map::new();
    answer.insert("devices".to_owned(), Value::Array(devices));
    if bindings.is_none() {
        answer.insert(
            BINDINGS_UNREAD_MEMBER.to_owned(),
            not_done(STATE_ROOT_UNKNOWN, request.unlocated, detail),
        );
    }
    if let Some(refused) = &unmade {
        answer.insert(
            DEVICE_KEYS_UNMADE_MEMBER.to_owned(),
            not_done(CONFIG_UNREADABLE, Some(refused), detail),
        );
    }
    if let Some(problem) = unlisted {
        answer.insert(
            IOS_DEVICES_UNLISTED_MEMBER.to_owned(),
            not_done(problem.as_str(), None, detail),
        );
    }
    Ok(Value::Object(answer))
}

/// A new binding may use the Android row of this exact listing, never a second scan. Only
/// the public rows leave this module.
#[derive(Default)]
struct Discovered {
    devices: Vec<Value>,
    unlisted: Option<IosListProblem>,
    android: Vec<Listed>,
}

/// The single listing both forms use. The comparison never asks a device for anything else.
fn discovered(
    source: &Devices<'_>,
    bindings: Option<&DeviceBindings>,
    keyer: Option<&Keyer>,
    salts: &AcibSalts<'_>,
    ios_configured: bool,
    with_runtime: bool,
) -> Result<Discovered, Outcome> {
    let unread = DeviceBindings::default();
    let listed = listing_for(
        source.tools,
        bindings.unwrap_or(&unread),
        source.run,
        with_runtime,
    )?;
    let mut devices = rows(&listed, bindings, keyer)?;
    let unlisted = match ios_listing(&source.tools.acib, ios_configured, salts, source.acib) {
        None => None,
        // The installed comparison asked for both keys under exactly the same salt.
        Some(Ok(phones))
            if with_runtime
                && phones
                    .iter()
                    .any(|phone| phone.device_key != phone.binding_key) =>
        {
            Some(IosListProblem::AnswerUnreadable)
        }
        Some(Ok(phones)) => {
            devices.extend(ios_device_rows(&phones, bindings));
            None
        }
        Some(Err(problem)) => Some(problem),
    };
    Ok(Discovered {
        devices,
        unlisted,
        android: listed,
    })
}

/// The same byte image supplies the listing and every file key, including phones that are
/// absent from USB. Only a confirmed missing file binds nothing; an unreadable file refuses.
fn binding_image(state_root: &Path) -> Result<Option<Vec<u8>>, Outcome> {
    let path = device_bindings_path(state_root);
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Outcome::new(ActingctlCode::DeviceBindingsInvalid)
            .path(&path)
            .device_binding_problem(DeviceBindingProblem::Unreadable)
            .caused_by(Outcome::from_io_error(&error, IoOp::Read))),
        Ok(metadata) if !metadata.is_file() => {
            Err(Outcome::new(ActingctlCode::DeviceBindingsInvalid)
                .path(&path)
                .device_binding_problem(DeviceBindingProblem::Unreadable))
        }
        Ok(_) => overview::read_bounded(&path, MAX_DEVICE_BINDINGS_FILE_BYTES).map(Some),
    }
}

fn rows_from_image(state_root: &Path, file: Option<&[u8]>) -> Result<DeviceBindings, Outcome> {
    file.map(parse_device_bindings)
        .transpose()
        .map(Option::unwrap_or_default)
        .map_err(|problem| {
            Outcome::new(ActingctlCode::DeviceBindingsInvalid)
                .path(device_bindings_path(state_root))
                .device_binding_problem(problem)
        })
}

fn same_place(left: &Path, right: &Path) -> bool {
    matches!(
        (fs::canonicalize(left), fs::canonicalize(right)),
        (Ok(left), Ok(right)) if left == right
    )
}

/// Unavailable evidence is not a negative reading. Preserve a registered cause as a typed
/// code until the display boundary; the remaining words describe incomplete observations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BindingProblem {
    Registered(Code),
    RuntimeFileUnavailable,
    RuntimeFilesChanged,
    RuntimeImageMismatch,
    RuntimeListenerUnavailable,
    RuntimeListenerMismatch,
    RuntimeProcessUnavailable,
    RuntimeProcessMismatch,
    ConfigSelectionUnavailable,
    IosDevicesUnlisted,
    RuntimeSelectionChanged,
    ConfigUnreadable,
    BindingFileUnreadable,
    BindingInputsChanged,
    ConfigurationIncomplete,
    InstanceRegistryMismatch,
    MissingHandsetBindings,
    HandsetRegistryMismatch,
    BindingAliasUnknown,
    BindingSystemMismatch,
    DeviceKeyInvalid,
    DeviceKeyMissing,
    AmbiguousUsbDevice,
    UsbBindingMismatch,
    BindingGroupMismatch,
    GroupSourceInvalid,
    EvidenceUnavailable,
}

impl BindingProblem {
    fn as_str(self) -> &'static str {
        match self {
            Self::Registered(code) => code.as_str(),
            Self::RuntimeFileUnavailable => "runtime_file_unavailable",
            Self::RuntimeFilesChanged => "runtime_files_changed",
            Self::RuntimeImageMismatch => "runtime_image_mismatch",
            Self::RuntimeListenerUnavailable => "runtime_listener_unavailable",
            Self::RuntimeListenerMismatch => "runtime_listener_mismatch",
            Self::RuntimeProcessUnavailable => "runtime_process_unavailable",
            Self::RuntimeProcessMismatch => "runtime_process_mismatch",
            Self::ConfigSelectionUnavailable => "config_selection_unavailable",
            Self::IosDevicesUnlisted => IOS_DEVICES_UNLISTED_MEMBER,
            Self::RuntimeSelectionChanged => "runtime_selection_changed",
            Self::ConfigUnreadable => CONFIG_UNREADABLE,
            Self::BindingFileUnreadable => "binding_file_unreadable",
            Self::BindingInputsChanged => "binding_inputs_changed",
            Self::ConfigurationIncomplete => "configuration_incomplete",
            Self::InstanceRegistryMismatch => "instance_registry_mismatch",
            Self::MissingHandsetBindings => "missing_handset_bindings",
            Self::HandsetRegistryMismatch => "handset_registry_mismatch",
            Self::BindingAliasUnknown => "binding_alias_unknown",
            Self::BindingSystemMismatch => "binding_system_mismatch",
            Self::DeviceKeyInvalid => DeviceBindingProblem::DeviceKeyInvalid.as_str(),
            Self::DeviceKeyMissing => "device_key_missing",
            Self::AmbiguousUsbDevice => "ambiguous_usb_device",
            Self::UsbBindingMismatch => "usb_binding_mismatch",
            Self::BindingGroupMismatch => "binding_group_mismatch",
            Self::GroupSourceInvalid => InstallRefusal::BindingSourceInvalid.as_str(),
            Self::EvidenceUnavailable => "binding_evidence_unavailable",
        }
    }
}

fn binding_read_manifest(root: &Path, purpose: ReadFor<'_>) -> Result<Value, BindingProblem> {
    let revision = match purpose {
        ReadFor::Comparison => 50,
        ReadFor::Ticket | ReadFor::Change => 51,
        ReadFor::GroupTicket(_) | ReadFor::GroupChange => 52,
    };
    match runtime_facts::runtime_manifest_for(root, revision) {
        Ok(Some(manifest)) => Ok(manifest),
        Ok(None) => Err(BindingProblem::Registered(
            ClientCode::RuntimeOperationUnsupported.code(),
        )),
        Err(_) => Err(BindingProblem::Registered(
            ActingctlCode::InstallBuildManifestUnreadable.code(),
        )),
    }
}

const DAEMON: &str = "actingcommand-actingd.exe";

#[derive(PartialEq, Eq)]
struct BindingOwner {
    image: ProcessImage,
    program: BindingFile,
    manifest: BindingFile,
}

#[derive(PartialEq, Eq)]
struct BindingFile {
    created: SystemTime,
    modified: SystemTime,
    size: u64,
}

/// A later installation at the same path cannot speak for an earlier process.
fn binding_file(path: &Path, started: SystemTime) -> Result<BindingFile, BindingProblem> {
    let file = fs::metadata(path).map_err(|_| BindingProblem::RuntimeFileUnavailable)?;
    let created = file
        .created()
        .map_err(|_| BindingProblem::RuntimeFileUnavailable)?;
    let modified = file
        .modified()
        .map_err(|_| BindingProblem::RuntimeFileUnavailable)?;
    if !file.is_file() || created > started || modified > started {
        return Err(BindingProblem::RuntimeFilesChanged);
    }
    Ok(BindingFile {
        created,
        modified,
        size: file.len(),
    })
}

/// Only the explicit comparison reads this file, once. Check the same manifest that declared
/// the capability; never open a path obtained from its rows.
fn check_binding_program(
    program: &Path,
    size: u64,
    manifest: &Value,
) -> Result<(), BindingProblem> {
    use sha2::{Digest, Sha256};
    let mismatch = BindingProblem::RuntimeImageMismatch;
    let mut files = manifest["files"]
        .as_array()
        .ok_or(mismatch)?
        .iter()
        .filter(|file| {
            file["path"]
                .as_str()
                .is_some_and(|name| name.eq_ignore_ascii_case(DAEMON))
        });
    let row = files.next().ok_or(mismatch)?;
    if files.next().is_some() || size == 0 || row["size_bytes"].as_u64() != Some(size) {
        return Err(mismatch);
    }
    let expected = row["sha256"].as_str().ok_or(mismatch)?;
    let file = fs::File::open(program).map_err(|_| BindingProblem::RuntimeFileUnavailable)?;
    let mut hash = Sha256::new();
    let read = std::io::copy(&mut file.take(size.saturating_add(1)), &mut hash)
        .map_err(|_| BindingProblem::RuntimeFileUnavailable)?;
    if read != size || !expected.eq_ignore_ascii_case(&format!("{:x}", hash.finalize())) {
        return Err(mismatch);
    }
    Ok(())
}

/// Bind the running process to this installation before sending the optional Status member.
/// The creation time also distinguishes a reused process id. No process query means no proof.
fn binding_owner(
    client: &RuntimeClient,
    root: &Path,
    state_root: &Path,
) -> Result<BindingOwner, BindingProblem> {
    client
        .verify_current_owner(state_root)
        .map_err(|error| BindingProblem::Registered(error.code()))?;
    let info = client.runtime_info();
    // loopback_listener identifies the owner of 127.0.0.1 only, not another local address.
    if info.host() != "127.0.0.1" {
        return Err(BindingProblem::RuntimeListenerUnavailable);
    }
    match loopback_listener(info.port()) {
        Ok(LoopbackListener::Process(pid)) if pid == info.pid() => {}
        Ok(_) => return Err(BindingProblem::RuntimeListenerMismatch),
        Err(_) => return Err(BindingProblem::RuntimeListenerUnavailable),
    }
    let image = process_image(info.pid()).ok_or(BindingProblem::RuntimeProcessUnavailable)?;
    let created = image
        .created_at_windows_100ns
        .checked_sub(116_444_736_000_000_000)
        .ok_or(BindingProblem::RuntimeProcessUnavailable)?;
    let started = UNIX_EPOCH
        .checked_add(Duration::from_nanos(
            created
                .checked_mul(100)
                .ok_or(BindingProblem::RuntimeProcessUnavailable)?,
        ))
        .ok_or(BindingProblem::RuntimeProcessUnavailable)?;
    let program = fs::canonicalize(root)
        .map_err(|_| {
            BindingProblem::Registered(RuntimeContractCode::InstallRootUnavailable.code())
        })?
        .join("runtime")
        .join(DAEMON);
    if created / 10_000 > info.started_at_unix_ms()
        || fs::canonicalize(&image.path).map_err(|_| BindingProblem::RuntimeProcessUnavailable)?
            != program
    {
        return Err(BindingProblem::RuntimeProcessMismatch);
    }
    Ok(BindingOwner {
        image,
        program: binding_file(&program, started)?,
        manifest: binding_file(&runtime_facts::manifest_of(root), started)?,
    })
}

/// One complete config.selection fact on the same connection, including the observation and
/// config version, so a change during the read cannot be silently folded into the comparison.
#[derive(PartialEq, Eq)]
struct BindingSelection {
    record: RuntimeFactRecord,
    version: u64,
    overrides: Option<RuntimeFactRecord>,
}

fn binding_selection(
    client: &RuntimeClient,
    hash: &str,
    ticket: bool,
) -> Result<BindingSelection, BindingProblem> {
    let keys = [CONFIG_SELECTION_FACT_KEY, CONFIG_OVERRIDES_FACT_KEY];
    let facts = client
        .runtime_fact_snapshot_kept(if ticket { &keys[..] } else { &keys[..1] }, true)
        .map_err(|error| BindingProblem::Registered(error.code()))?;
    let snapshot = &facts.snapshot;
    let record = snapshot
        .records
        .iter()
        .find(|record| record.key == CONFIG_SELECTION_FACT_KEY)
        .ok_or(BindingProblem::ConfigSelectionUnavailable)?;
    let overrides = snapshot
        .records
        .iter()
        .find(|record| record.key == CONFIG_OVERRIDES_FACT_KEY);
    if snapshot.records.len() != 1 + usize::from(overrides.is_some())
        || (!ticket && overrides.is_some())
    {
        return Err(BindingProblem::ConfigSelectionUnavailable);
    }
    let version = facts
        .config_version
        .ok_or(BindingProblem::ConfigSelectionUnavailable)?;
    if snapshot.parts != 1
        || record.source != actingcommand_contract::OriginModule::Runtime
        || record.ttl_ms.is_some()
        || !matches!(&record.value, FactValue::RecordList(rows) if rows.len() == 1)
    {
        return Err(BindingProblem::ConfigSelectionUnavailable);
    }
    if overview::running_selection(snapshot, "config_sha256") != Some(hash) {
        return Err(BindingProblem::Registered(
            ActingctlCode::ConfigGenerationMismatch.code(),
        ));
    }
    if ticket && !guarded::complete_selection(record, overrides, version) {
        return Err(BindingProblem::ConfigSelectionUnavailable);
    }
    Ok(BindingSelection {
        record: record.clone(),
        version,
        overrides: overrides.cloned(),
    })
}

struct BindingProof {
    view: Value,
    status: RuntimeControlPlaneStatus,
    selection: BindingSelection,
    manifest: Value,
    hash: String,
    file: Option<Vec<u8>>,
}

struct BindingRead {
    discovery: Discovered,
    proof: Result<BindingProof, BindingProblem>,
    bindings: DeviceBindings,
    keyer: Keyer,
}

struct Enumeration<'a> {
    run: &'a dyn Fn(&Path, u16) -> AdbRun,
    acib: &'a dyn Fn(&Path, &AcibCall) -> AcibRun,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReadFor<'a> {
    Comparison,
    Ticket,
    Change,
    GroupTicket(&'a str),
    GroupChange,
}

/// The same owner, files, selection and registry checks for listing, preparation and settlement.
/// An unbind or a check of an existing operation does not enumerate any device.
fn read_bindings(
    installed: &Path,
    root: &Path,
    state_root: &Path,
    connection: Connection<'_>,
    enumeration: Option<Enumeration<'_>>,
    purpose: ReadFor<'_>,
) -> Result<BindingRead, Outcome> {
    const CONFIG_LIMIT: u64 = 1024 * 1024; // locate::configured_state_root
    let ticket = purpose != ReadFor::Comparison;
    if !same_place(installed, root) {
        return Err(cli_line::usage_invalid(
            Some("--root"),
            ArgumentProblem::Conflicting,
        ));
    }
    let (config, tools) = install(Some(installed))?;
    let bytes = overview::read_bounded(&config, CONFIG_LIMIT)?;
    let document: Value =
        serde_json::from_slice(&bytes).map_err(|error| decode_failed(&config, &error))?;
    let selected = crate::locate::state_root_of(&document, &config)?;
    if !same_place(&selected, state_root) {
        return Err(Outcome::new(ActingctlCode::InstallStateRootUnresolved));
    }
    let secret = secret_of(&document)
        .ok_or_else(|| Outcome::new(ActingctlCode::DeviceBindingSecretMissing))?;
    let keyer = Keyer::new(&secret)?;
    let file = binding_image(state_root)?;
    let bindings = rows_from_image(state_root, file.as_deref())?;
    let tools = tools.on(server_port_of(&document)?);
    let hash = actingcommand_runtime_config::sha256_text(&bytes);
    let before = binding_read_manifest(installed, purpose).and_then(|manifest| {
        let client = connection
            .reach(state_root, |config| config)
            .map_err(|error| BindingProblem::Registered(error.code()))?;
        let owner = binding_owner(&client, installed, state_root)?;
        check_binding_program(Path::new(&owner.image.path), owner.program.size, &manifest)?;
        let selection = binding_selection(&client, &hash, ticket)?;
        Ok((client, owner, selection, manifest))
    });
    if let Err(why) = &before {
        match purpose {
            ReadFor::Change => return Err(guarded::unconfirmed(*why)),
            ReadFor::GroupChange => return Err(guarded::group_unconfirmed(*why)),
            _ => {}
        }
    }
    // adb may mention a phone that is no longer in the file. Its raw error text cannot be
    // made safe by substituting only the serials still bound.
    let discovery = if let Some(Enumeration { run, acib }) = enumeration {
        let redacted_run = |path: &Path, port| match run(path, port) {
            AdbRun::Failed { exit_code, .. } => AdbRun::Failed {
                exit_code,
                stderr: "[redacted]".to_owned(),
            },
            other => other,
        };
        discovered(
            &Devices {
                tools: &tools,
                run: &redacted_run,
                acib,
            },
            Some(&bindings),
            Some(&keyer),
            &AcibSalts {
                key: Some(&secret),
                binding: Some(&secret),
                removed: None,
            },
            ios_configured(&document),
            true,
        )?
    } else {
        Discovered::default()
    };
    let proof = before.and_then(|(client, owner, selection, manifest)| {
        if discovery.unlisted.is_some() {
            return Err(BindingProblem::IosDevicesUnlisted);
        }
        if binding_owner(&client, installed, state_root)? != owner {
            return Err(BindingProblem::RuntimeProcessMismatch);
        }
        if binding_read_manifest(installed, purpose)? != manifest {
            return Err(BindingProblem::RuntimeFilesChanged);
        }
        let status = client
            .status_with_handset_bindings()
            .map_err(|error| BindingProblem::Registered(error.code()))?;
        if status.source().is_none()
            || status.owner_epoch() != client.runtime_info().owner_epoch()
            || binding_selection(&client, &hash, ticket)? != selection
            || binding_owner(&client, installed, state_root)? != owner
        {
            return Err(BindingProblem::RuntimeSelectionChanged);
        }
        if !same_place(installed, root)
            || !same_place(&selected, state_root)
            || overview::read_bounded(&config, CONFIG_LIMIT)
                .map_err(|_| BindingProblem::ConfigUnreadable)?
                != bytes
            || binding_image(state_root).map_err(|_| BindingProblem::BindingFileUnreadable)? != file
        {
            return Err(BindingProblem::BindingInputsChanged);
        }
        if binding_read_manifest(installed, purpose)? != manifest {
            return Err(BindingProblem::RuntimeFilesChanged);
        }
        let view = compare_bindings(
            &status,
            &document,
            &bindings,
            file.is_some(),
            &keyer,
            &discovery.devices,
        )?;
        if matches!(purpose, ReadFor::GroupTicket(_) | ReadFor::GroupChange) {
            guarded::check_group_declarations(&document, &status)?;
        }
        Ok(BindingProof {
            view,
            status,
            selection,
            manifest,
            hash,
            file,
        })
    });
    Ok(BindingRead {
        discovery,
        proof,
        bindings,
        keyer,
    })
}

/// An installed listing only. A missing comparison leaves the usual discovery rows and says
/// exactly why no conclusion can be drawn. Neither the Runtime nor either file is changed.
fn list_with_runtime(
    installed: &Path,
    root: &Path,
    state_root: &Path,
    connection: Connection<'_>,
    run: &dyn Fn(&Path, u16) -> AdbRun,
    acib: &dyn Fn(&Path, &AcibCall) -> AcibRun,
    purpose: ReadFor<'_>,
) -> Result<Map<String, Value>, Outcome> {
    let read = read_bindings(
        installed,
        root,
        state_root,
        connection,
        Some(Enumeration { run, acib }),
        purpose,
    )?;
    let Discovered {
        devices, unlisted, ..
    } = read.discovery;
    let comparison = read.proof.and_then(|mut proof| {
        if proof.view["state"] == "matched" {
            match purpose {
                ReadFor::Ticket => {
                    let value = guarded::ticket(installed, state_root, &proof, &devices)?;
                    proof.view["binding_ticket"] = json!(value);
                }
                ReadFor::GroupTicket(group) => {
                    let (value, members) =
                        guarded::group_ticket(installed, state_root, &proof, &devices, group)?;
                    proof.view["group_binding_ticket"] = json!(value);
                    proof.view["group"] = members;
                }
                _ => {}
            }
        }
        Ok(proof.view)
    });
    let mut answer = Map::new();
    answer.insert("devices".to_owned(), Value::Array(devices));
    if let Some(problem) = unlisted {
        answer.insert(
            IOS_DEVICES_UNLISTED_MEMBER.to_owned(),
            json!({"why": problem.as_str()}),
        );
    }
    answer.insert(
        "runtime_bindings".to_owned(),
        comparison.unwrap_or_else(|why| json!({"state": "unavailable", "why": why.as_str()})),
    );
    Ok(answer)
}

/// Join the loaded configuration to the registry by *both* identity fields. An absent
/// handset row cannot be interpreted as an unbound handset. Keep the ordinary configuration
/// reader permissive: a candidate used by a plain listing need not even have instance ids.
fn check_registration(
    status: &RuntimeControlPlaneStatus,
    document: &Value,
) -> Result<(), BindingProblem> {
    #[derive(Deserialize)]
    struct Registered {
        instance_id: InstanceId,
        #[serde(flatten)]
        entry: ConfigInstance,
    }
    let mut configured = Vec::<Registered>::deserialize(&document["instances"])
        .map_err(|_| BindingProblem::ConfigurationIncomplete)?;
    configured.sort_by(|a, b| a.entry.alias.cmp(&b.entry.alias));
    if configured.len() != status.instances().len() {
        return Err(BindingProblem::InstanceRegistryMismatch);
    }
    let mut phones = status
        .handset_bindings()
        .ok_or(BindingProblem::MissingHandsetBindings)?
        .iter();
    for (registered, instance) in configured.iter().zip(status.instances()) {
        let entry = &registered.entry;
        if registered.instance_id != instance.instance_id()
            || entry.alias != instance.instance_alias()
        {
            return Err(BindingProblem::InstanceRegistryMismatch);
        }
        if let Some(device) = &entry.device
            && device.kind == InstanceDeviceKind::Handset
        {
            let phone = phones
                .next()
                .ok_or(BindingProblem::MissingHandsetBindings)?;
            if phone.instance_alias != entry.alias
                || phone.instance_id != registered.instance_id
                || phone.system.as_str()
                    != device
                        .system
                        .as_deref()
                        .unwrap_or(DeviceSystem::Android.as_str())
                || entry
                    .device_group
                    .as_ref()
                    .is_some_and(|value| !value.is_string())
                || phone.device_group.as_deref() != entry.device_group()
            {
                return Err(BindingProblem::HandsetRegistryMismatch);
            }
        }
    }
    if phones.next().is_some() {
        return Err(BindingProblem::HandsetRegistryMismatch);
    }
    Ok(())
}

/// The effective rows are complete independently of the list. Index the file by those aliases,
/// never by which phones happened to answer. The second projection describes only USB rows
/// of this very listing (including an offline or unauthorized one, whose state stays in devices).
fn compare_bindings(
    status: &RuntimeControlPlaneStatus,
    document: &Value,
    bindings: &DeviceBindings,
    present: bool,
    keyer: &Keyer,
    devices: &[Value],
) -> Result<Value, BindingProblem> {
    check_registration(status, document)?;
    let phones = status
        .handset_bindings()
        .ok_or(BindingProblem::MissingHandsetBindings)?;
    let mut file = BTreeMap::new();
    for binding in bindings.iter() {
        let index = phones
            .binary_search_by(|phone| phone.instance_alias.cmp(&binding.alias))
            .map_err(|_| BindingProblem::BindingAliasUnknown)?;
        if phones[index].system != binding.system() {
            return Err(BindingProblem::BindingSystemMismatch);
        }
        let key = match binding.serial() {
            Some(serial) => keyer.device_key(serial).map_err(|_| {
                BindingProblem::Registered(SanitizationCode::FingerprinterFailed.code())
            })?,
            None => binding
                .device_key()
                .ok_or(BindingProblem::DeviceKeyInvalid)?
                .to_owned(),
        };
        file.insert(binding.alias.as_str(), key);
    }
    let file_key = |alias: &str| file.get(alias).map(String::as_str);
    let state = |same| if same { "matched" } else { "different" };
    let mut listed = BTreeSet::new();
    let mut usb = Vec::new();
    for device in devices.iter().filter(|device| device["transport"] == USB) {
        let key = device[DEVICE_KEY_MEMBER]
            .as_str()
            .ok_or(BindingProblem::DeviceKeyMissing)?;
        let system = device[SYSTEM_MEMBER]
            .as_str()
            .unwrap_or(DeviceSystem::Android.as_str());
        if !listed.insert((system, key)) {
            return Err(BindingProblem::AmbiguousUsbDevice);
        }
        let owners = |runtime: bool| {
            phones
                .iter()
                .filter(|phone| {
                    let chosen = if runtime {
                        phone.device_key.as_deref()
                    } else {
                        file_key(&phone.instance_alias)
                    };
                    phone.system.as_str() == system && chosen == Some(key)
                })
                .map(|phone| phone.instance_alias.as_str())
                .collect::<BTreeSet<_>>()
        };
        let effective = owners(true);
        let saved = owners(false);
        let aliases = device
            .get(BOUND_ALIASES_MEMBER)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<BTreeSet<_>>();
        if aliases != saved {
            return Err(BindingProblem::UsbBindingMismatch);
        }
        usb.push(json!({
            "system": system, "device_key": key, "state": state(effective == saved),
            "effective_aliases": effective, "file_aliases": saved,
        }));
    }
    let mut same = true;
    let mut instances = Vec::new();
    let mut groups = BTreeMap::new();
    let mut shared = BTreeMap::new();
    for phone in phones {
        let effective = phone.device_key.as_deref();
        let saved = file_key(&phone.instance_alias);
        let group = phone.device_group.as_deref();
        let system = phone.system.as_str();
        if let Some(name) = group
            && let Some(other) = groups.insert(name, (system, saved))
            && other != (system, saved)
        {
            return Err(BindingProblem::BindingGroupMismatch);
        }
        if let Some(key) = saved
            && let Some(other) = shared.insert((system, key), group)
            && (group.is_none() || group != other)
        {
            return Err(BindingProblem::BindingGroupMismatch);
        }
        let presence = |key: Option<&str>| match key {
            None => "unbound",
            Some(key) if listed.contains(&(system, key)) => "listed",
            Some(_) => "not_listed",
        };
        same &= effective == saved;
        instances.push(json!({
            "instance_id": phone.instance_id, "instance_alias": phone.instance_alias,
            "system": system, "device_group": group, "state": state(effective == saved),
            "effective_device_key": effective, "file_device_key": saved,
            "effective_usb": presence(effective), "file_usb": presence(saved),
        }));
    }
    Ok(json!({
        "state": state(same), "owner_epoch": status.owner_epoch(),
        "file_state": if present { "present" } else { "absent" },
        "instances": instances, "usb": usb,
    }))
}

/// Workflow #479 F-2: the rows of the phones `acib` listed, in its order: each with its key under
/// the listing's salt when it was given one, `system` `ios`, its connection as its `transport`,
/// and the aliases of the private file's iOS rows whose key is its key under the installation's
/// secret (Workflow #479 G1: all of them). No identifier of a phone: `acib` answered none.
fn ios_device_rows(phones: &[IosListed], bindings: Option<&DeviceBindings>) -> Vec<Value> {
    phones
        .iter()
        .map(|phone| {
            let mut row = Map::new();
            if let Some(device_key) = &phone.device_key {
                row.insert(DEVICE_KEY_MEMBER.to_owned(), json!(device_key));
            }
            row.insert(SYSTEM_MEMBER.to_owned(), json!(DeviceSystem::Ios.as_str()));
            row.insert("transport".to_owned(), json!(phone.connection));
            if let Some(binding_key) = phone.binding_key.as_deref() {
                bound_aliases(&mut row, bindings, |binding| {
                    binding.device_key() == Some(binding_key)
                });
            }
            Value::Object(row)
        })
        .collect()
}

/// Workflow #479 G1 (`contracts/device-binding.md`, "Choosing a device"): the member
/// `bound_aliases` of `row`, every alias of the rows of `bindings` that `same` picks out as the
/// row's device, in the file's order; no member when none is (or no binding was read).
fn bound_aliases(
    row: &mut Map<String, Value>,
    bindings: Option<&DeviceBindings>,
    same: impl Fn(&DeviceBinding) -> bool,
) {
    let aliases = bindings
        .into_iter()
        .flat_map(DeviceBindings::iter)
        .filter(|&binding| same(binding))
        .map(|binding| binding.alias.as_str())
        .collect::<Vec<_>>();
    if !aliases.is_empty() {
        row.insert(BOUND_ALIASES_MEMBER.to_owned(), json!(aliases));
    }
}

/// #398 DB-2 fix round 1: what a listing did not do, as its member says it: `{why, cause?}`, the
/// word `why` and, when a refusal kept it from it, that refusal as an outcome envelope in `detail`
/// (`cause`). No serial: the refusals a listing keeps name paths and codes.
fn not_done(why: &str, cause: Option<&Outcome>, detail: Detail) -> Value {
    let mut member = Map::new();
    member.insert(WHY_MEMBER.to_owned(), json!(why));
    if let Some(cause) = cause {
        member.insert(
            CAUSE_MEMBER.to_owned(),
            cli_line::outcome_value(cause, detail),
        );
    }
    Value::Object(member)
}

/// The rows of `listed`, in adb's order: each with its handle, its device key when `keyer` makes
/// them, its transport, state and model, the aliases `bindings` binds it to (Workflow #479 G1:
/// all of them) and, for a loopback `tcp` row (an emulator), its `endpoint`.
fn rows(
    listed: &[Listed],
    bindings: Option<&DeviceBindings>,
    keyer: Option<&Keyer>,
) -> Result<Vec<Value>, Outcome> {
    listed
        .iter()
        .map(|listed| -> Result<Value, Outcome> {
            let mut row = Map::new();
            if let Some(handle) = listed.handle() {
                row.insert("handle".to_owned(), json!(handle));
            }
            if let Some(keyer) = keyer {
                row.insert(
                    DEVICE_KEY_MEMBER.to_owned(),
                    json!(keyer.device_key(&listed.serial)?),
                );
            }
            row.insert("transport".to_owned(), json!(listed.transport()));
            row.insert("state".to_owned(), json!(listed.state));
            if let Some(model) = &listed.model {
                row.insert("model".to_owned(), json!(model));
            }
            bound_aliases(&mut row, bindings, |binding| {
                binding.serial() == Some(listed.serial.as_str())
            });
            let loopback = listed
                .serial
                .parse::<SocketAddr>()
                .is_ok_and(|address| address.ip().is_loopback());
            if listed.transport() == TCP && loopback {
                row.insert("endpoint".to_owned(), json!(listed.serial));
            }
            Ok(Value::Object(row))
        })
        .collect()
}

/// One binding request: the handset's alias and the handle of the device `list` showed.
pub struct Bind<'a> {
    pub alias: &'a str,
    pub handle: &'a str,
    pub via: DeviceBoundVia,
}

impl<'a> Bind<'a> {
    /// #398 DB-2: the request [`bound`] writes.
    fn by_handle(&self) -> Request<'a> {
        Request {
            alias: self.alias,
            chosen: Chosen::Handle(self.handle),
            via: self.via,
        }
    }
}

/// #398 DB-2: how a bind names its device.
#[derive(Clone, Copy)]
enum Chosen<'a> {
    /// The row of this handle.
    Handle(&'a str),
    /// The row of this device key, made with the salt (absent: the installation's secret).
    Key {
        device_key: &'a str,
        salt: Option<&'a KeySalt>,
    },
}

/// #398 DB-2: one binding [`bound`] writes: the alias, how its device is named, the channel.
struct Request<'a> {
    alias: &'a str,
    chosen: Chosen<'a>,
    via: DeviceBoundVia,
}

/// #398 DB-2: how [`bound`] finds the device in its listing. Workflow #479 F-2: a key keeps the
/// salt it was made with, which `acib` is asked under when no adb row carries the key.
enum Finder<'a> {
    Handle(&'a str),
    Key {
        device_key: &'a str,
        keyer: Keyer,
        key_salt: Vec<u8>,
    },
}

/// Binds the device of `handle` to the handset `alias`: `{alias, handle, model?,
/// restart_required: true}`. An alias the selected configuration does not have is
/// `instance_unknown`; one that is not a handset `device_kind_unsupported`; a handle adb does not
/// list now `device_handle_unknown`; a binding the file's rules refuse, or (Workflow #479 G1) a
/// device already bound to an alias outside the alias's device group ([`within_group`]),
/// `device_bindings_invalid`; a file that cannot be written `device_bindings_write_failed`.
/// #398 DB-2: a row that cannot be a handset's device is `device_row_unbindable` ([`bindable`]).
pub fn bind(
    state_root: &Path,
    root: Option<&Path>,
    request: &Bind<'_>,
    run: &dyn Fn(&Path, u16) -> AdbRun,
) -> Result<Value, Outcome> {
    let against = Against::StateRoot(state_root.to_path_buf());
    bind_against(&against, root, None, &request.by_handle(), run, &run_acib)
        .map(|(answer, _)| answer)
}

/// #398 DB-2 (`contracts/device-binding.md`, "Choosing a device"): the binding `request` against
/// the state root (its configuration the selected one, its adb found by [`install`]), against the
/// candidate configuration (its adb by [`candidate_tools`] for the program at `program`, the answer
/// naming the file as `config`), or against neither (`--state-root` `required`). [`bind`],
/// [`bind_candidate_from`] and [`dispatch_in`] call it. A device named by its key is found in a
/// fresh listing by the key under the request's salt, else under the installation's own secret
/// (the selected configuration's, read as `bind` reads it, or the candidate's); neither is
/// `actingctl_usage_invalid` [`KEY_SALT_FLAG`] `required`, no row with the key
/// `device_key_unknown`. The binding written is the one a bind by the row's handle writes; the
/// answer by key is `{alias, device_key, handle?, model?, restart_required: true}` and, against a
/// candidate, `config`. Workflow #479 F-2: `acib` runs `acib devices` ([`run_acib`] but in a
/// test); an iOS handset is bound by [`bound_ios`].
fn bind_against(
    against: &Against,
    root: Option<&Path>,
    program: Option<&Path>,
    request: &Request<'_>,
    run: &dyn Fn(&Path, u16) -> AdbRun,
    acib: &dyn Fn(&Path, &AcibCall) -> AcibRun,
) -> Result<(Value, WrittenBindings), Outcome> {
    match against {
        Against::StateRoot(state_root) => {
            let (config, tools) = install(root)?;
            let instances = configured_instances(&config)?;
            let document = configuration_document(&config)?;
            let tools = tools.on(server_port_of(&document)?);
            let secret = || -> Result<Option<Vec<u8>>, Outcome> { Ok(secret_of(&document)) };
            let devices = Devices {
                tools: &tools,
                run,
                acib,
            };
            bound(state_root, &devices, &instances, request, &secret)
                .map(|(answer, written)| (Value::Object(answer), written))
        }
        Against::Candidate(file) => {
            let tools = candidate_tools(root, program)?;
            let candidate = read_candidate(file)?;
            let tools = tools.on(candidate.server_port);
            let secret = || -> Result<Option<Vec<u8>>, Outcome> { Ok(candidate.secret.clone()) };
            let devices = Devices {
                tools: &tools,
                run,
                acib,
            };
            let (mut answer, written) = bound(
                &candidate.state_root,
                &devices,
                &candidate.instances,
                request,
                &secret,
            )?;
            answer.insert(
                CONFIG_MEMBER.to_owned(),
                Value::String(file.to_string_lossy().into_owned()),
            );
            Ok((Value::Object(answer), written))
        }
        Against::Unnamed => Err(cli_line::usage_invalid(
            Some("--state-root"),
            ArgumentProblem::Required,
        )),
    }
}

/// #398 DB-1 (`contracts/device-binding.md`, "Choosing a device"): [`bind`] against the candidate
/// configuration `file` in place of the selected one. The alias is checked in `file` by the same
/// rules and codes, and the binding goes into the private file of the state root `file` names,
/// which a check-config of `file` reads; no configuration of the install root is read, and it is
/// asked for its adb alone ([`candidate_tools`]: `root`, else the root this program runs from by its
/// place). A file that cannot be read is `config_read_failed`, one that does not decode
/// `config_decode_failed`, each with its `path`; one without an absolute `state_root` is
/// `install_state_root_unresolved` with `config_path`. The answer is [`bind`]'s and `config`, the
/// file as given.
pub fn bind_candidate(
    file: &Path,
    root: Option<&Path>,
    request: &Bind<'_>,
    run: &dyn Fn(&Path, u16) -> AdbRun,
) -> Result<Value, Outcome> {
    let program = std::env::current_exe().and_then(fs::canonicalize).ok();
    bind_candidate_from(file, root, program.as_deref(), request, run)
}

/// #398 DB-1 fix round 1: [`bind_candidate`] for the program at `program` (this process's own,
/// canonical, in [`bind_candidate`]), whose place names the install root when `root` is not
/// given, so that a test binds as a program in a given place does.
pub fn bind_candidate_from(
    file: &Path,
    root: Option<&Path>,
    program: Option<&Path>,
    request: &Bind<'_>,
    run: &dyn Fn(&Path, u16) -> AdbRun,
) -> Result<Value, Outcome> {
    let against = Against::Candidate(file.to_path_buf());
    bind_against(
        &against,
        root,
        program,
        &request.by_handle(),
        run,
        &run_acib,
    )
    .map(|(answer, _)| answer)
}

/// Workflow #479 F-2: where a bind lists the devices: the install root's tools and the runs of its
/// adb and its acib.
struct Devices<'a> {
    tools: &'a Tools,
    run: &'a dyn Fn(&Path, u16) -> AdbRun,
    acib: &'a dyn Fn(&Path, &AcibCall) -> AcibRun,
}

/// The binding of `request` into the private file of `state_root`: its alias checked among
/// `instances` (the configuration's), the device read from adb at `adb`, by its handle or by its
/// key (#398 DB-2: under the request's salt, else under `secret`, the installation's, read only
/// for a bind by key), and refused before anything is written when it cannot be the handset's
/// ([`bindable`]). The answer's members. Workflow #479 F-2: an iOS handset is bound by
/// [`bound_ios`]; a key no adb row carries that `acib` lists under the same salt is an iOS phone's,
/// `device_row_unbindable` `system_mismatch` ([`unknown_key`]). Workflow #479 G1: a device other
/// aliases hold is bound only within the alias's device group ([`within_group`]). Since 0.12.200 that
/// group is bound to it whole ([`with_group`]).
fn bound(
    state_root: &Path,
    devices: &Devices<'_>,
    instances: &[ConfigInstance],
    request: &Request<'_>,
    secret: &dyn Fn() -> Result<Option<Vec<u8>>, Outcome>,
) -> Result<(Map<String, Value>, WrittenBindings), Outcome> {
    let instance = instances
        .iter()
        .find(|instance| instance.alias == request.alias)
        .ok_or_else(|| {
            Outcome::new(RuntimeErrorCode::InstanceUnknown).instance_selector(request.alias)
        })?;
    let declared = match &instance.device {
        Some(device) if device.kind == InstanceDeviceKind::Handset => {
            device.transport.as_deref().unwrap_or(USB)
        }
        _ => return Err(Outcome::new(ActingctlCode::DeviceKindUnsupported).alias(request.alias)),
    };
    if instance.ios_handset() {
        return bound_ios(state_root, devices, instances, request, secret);
    }
    let (original, bindings) = OriginalBindings::read(state_root)?;
    let (mut kept, listed) = android_binding_rows(
        state_root, devices, instances, request, declared, secret, &bindings,
    )?;
    let changed = with_group(instances, request.alias, &mut kept);
    let written = original.write(state_root, kept)?;
    let mut answer = Map::new();
    answer.insert("alias".to_owned(), json!(request.alias));
    match request.chosen {
        Chosen::Handle(handle) => {
            answer.insert("handle".to_owned(), json!(handle));
        }
        Chosen::Key { device_key, .. } => {
            answer.insert(DEVICE_KEY_MEMBER.to_owned(), json!(device_key));
            if let Some(handle) = listed.handle() {
                answer.insert("handle".to_owned(), json!(handle));
            }
        }
    }
    if let Some(model) = &listed.model {
        answer.insert("model".to_owned(), json!(model));
    }
    name_changed(&mut answer, &changed);
    answer.insert(RESTART_REQUIRED_MEMBER.to_owned(), json!(true));
    Ok((answer, written))
}

/// Workflow #513 hot slice 6 (since 0.12.200; `contracts/device-binding.md`, "Choosing a device"): the
/// other handsets of `alias`'s device group in `instances` bound to the device of `alias`'s new row, the
/// last of `rows`, with its time and channel: a start takes a group of several bound to one device, and
/// no group a member of which is bound elsewhere or to nothing. A member whose row binds it to that
/// device already keeps its row. An entry of the group that is no handset of `alias`'s device system is
/// passed over: no start takes a group of both, whatever the file binds. The aliases whose rows are
/// new, `alias` first; it alone when it names no group.
fn with_group(
    instances: &[ConfigInstance],
    alias: &str,
    rows: &mut Vec<DeviceBinding>,
) -> Vec<String> {
    let mut changed = vec![alias.to_owned()];
    let named = instances.iter().find(|instance| instance.alias == alias);
    let (Some(named), Some(row)) = (named, rows.last().cloned()) else {
        return changed;
    };
    let Some(group) = named.device_group() else {
        return changed;
    };
    for member in instances.iter().filter(|member| {
        member.alias != alias
            && member.device_group() == Some(group)
            && has_handset(instances, &member.alias)
            && member.ios_handset() == named.ios_handset()
    }) {
        let bound_there = rows
            .iter()
            .any(|old| old.alias == member.alias && old.bound_device() == row.bound_device());
        if bound_there {
            continue;
        }
        rows.retain(|old| old.alias != member.alias);
        let mut moved = row.clone();
        moved.alias.clone_from(&member.alias);
        rows.push(moved);
        changed.push(member.alias.clone());
    }
    changed
}

/// Workflow #513 hot slice 6: [`CHANGED_ALIASES_MEMBER`] of `answer`, when a bind wrote more rows than the
/// one of the alias it names.
fn name_changed(answer: &mut Map<String, Value>, changed: &[String]) {
    if changed.len() > 1 {
        answer.insert(CHANGED_ALIASES_MEMBER.to_owned(), json!(changed));
    }
}

/// Workflow #479 INST-HA: the rows of the private file of `state_root` once the Android handset
/// `request.alias`, whose transport is `declared`, is bound by [`bound`]'s rules and refusals (its
/// own row replaced), and the adb row it is bound to; nothing is written. The device is read from
/// adb by its handle or by its key (under the request's salt, else under `secret`, read only for a
/// bind by key) and refused before anything is written when it cannot be the handset's
/// ([`bindable`]); a key no adb row carries that `acib` lists is an iOS phone's ([`unknown_key`]);
/// a device other aliases hold is bound only within the alias's device group ([`within_group`]).
fn android_binding_rows(
    state_root: &Path,
    devices: &Devices<'_>,
    instances: &[ConfigInstance],
    request: &Request<'_>,
    declared: &str,
    secret: &dyn Fn() -> Result<Option<Vec<u8>>, Outcome>,
    bindings: &DeviceBindings,
) -> Result<(Vec<DeviceBinding>, Listed), Outcome> {
    let finder = match request.chosen {
        Chosen::Handle(handle) => Finder::Handle(handle),
        Chosen::Key { device_key, salt } => {
            let (keyer, key_salt) = key_maker(salt, secret)?;
            Finder::Key {
                device_key,
                keyer,
                key_salt,
            }
        }
    };
    let rows = listing(devices.tools, bindings, devices.run)?;
    let listed = match &finder {
        Finder::Handle(handle) => rows
            .into_iter()
            .find(|listed| listed.handle().as_deref() == Some(*handle))
            .ok_or_else(|| Outcome::new(ActingctlCode::DeviceHandleUnknown).handle(*handle))?,
        Finder::Key {
            device_key,
            keyer,
            key_salt,
        } => match keyed(rows, keyer, device_key)? {
            Some(listed) => listed,
            None => {
                let removed = match request.chosen {
                    Chosen::Key { salt, .. } => salt.and_then(|salt| salt.variable.as_deref()),
                    Chosen::Handle(_) => None,
                };
                return Err(unknown_key(
                    devices,
                    key_salt,
                    removed,
                    device_key,
                    request.alias,
                ));
            }
        },
    };
    bindable(&listed, declared, request.alias)?;
    within_group(state_root, bindings, instances, request.alias, |binding| {
        binding.serial() == Some(listed.serial.as_str())
    })?;
    let mut kept = bindings
        .iter()
        .filter(|binding| binding.alias != request.alias)
        .cloned()
        .collect::<Vec<_>>();
    kept.push(DeviceBinding::new(
        request.alias,
        listed.serial.clone(),
        now_unix_ms()?,
        request.via,
    ));
    Ok((kept, listed))
}

/// Workflow #479 F-2: the refusal of a bind of an Android handset by `device_key`, which no adb
/// row carries under `key_salt`: when the install root's `acib` lists a phone with that key under
/// the same salt, the key is an iOS phone's, `device_row_unbindable` `system_mismatch` (no handle:
/// a phone has none); otherwise, `acib` not installed or not answering included,
/// `device_key_unknown` as before.
fn unknown_key(
    devices: &Devices<'_>,
    key_salt: &[u8],
    removed: Option<&str>,
    device_key: &str,
    alias: &str,
) -> Outcome {
    let salts = AcibSalts {
        key: Some(key_salt),
        binding: None,
        removed,
    };
    let ios = devices.tools.acib.is_file()
        && ios_rows(&devices.tools.acib, &salts, devices.acib).is_ok_and(|phones| {
            phones
                .iter()
                .any(|phone| phone.device_key.as_deref() == Some(device_key))
        });
    if ios {
        Outcome::new(ActingctlCode::DeviceRowUnbindable)
            .alias(alias)
            .device_row_problem(DeviceRowProblem::SystemMismatch)
    } else {
        Outcome::new(ActingctlCode::DeviceKeyUnknown)
    }
}

/// Workflow #479 F-2 (`contracts/device-binding.md`, "An iOS handset"): the binding of the iOS
/// handset `request.alias` into the private file of `state_root`. Its phone is named by the
/// listing's `device_key`, under the request's salt, else under the installation's own secret;
/// `acib` lists the phones under that salt and under the secret, and the row written holds the
/// phone's key under the secret (what the Runtime records as its fingerprint), never an
/// identifier. Before anything is written: a handle is adb's, an Android device's
/// (`device_row_unbindable` `system_mismatch` when adb lists it, `device_handle_unknown`
/// otherwise); a
/// configuration without the secret is `device_binding_secret_missing`; a listing `acib` did not
/// give is `device_ios_list_failed` with its `ios_list_problem`; a key no phone carries is an
/// Android device's when adb lists one with it under the same salt (`system_mismatch`), else
/// `device_key_unknown`; a phone bound to another alias is `device_bindings_invalid`
/// `duplicate_serial`, as an Android device is (Workflow #479 G1: an alias outside the alias's
/// device group in `instances`, [`within_group`]). The answer is `{alias, device_key, system:
/// "ios", restart_required: true}`.
fn bound_ios(
    state_root: &Path,
    devices: &Devices<'_>,
    instances: &[ConfigInstance],
    request: &Request<'_>,
    secret: &dyn Fn() -> Result<Option<Vec<u8>>, Outcome>,
) -> Result<(Map<String, Value>, WrittenBindings), Outcome> {
    let (original, bindings) = OriginalBindings::read(state_root)?;
    let (mut kept, device_key) =
        ios_binding_rows(state_root, devices, instances, request, secret, &bindings)?;
    let changed = with_group(instances, request.alias, &mut kept);
    let written = original.write(state_root, kept)?;
    let mut answer = Map::new();
    answer.insert("alias".to_owned(), json!(request.alias));
    answer.insert(DEVICE_KEY_MEMBER.to_owned(), json!(device_key));
    answer.insert(SYSTEM_MEMBER.to_owned(), json!(DeviceSystem::Ios.as_str()));
    name_changed(&mut answer, &changed);
    answer.insert(RESTART_REQUIRED_MEMBER.to_owned(), json!(true));
    Ok((answer, written))
}

/// Workflow #479 INST-H: the rows of the private file of `state_root` once the iOS handset
/// `request.alias` is bound by [`bound_ios`]'s rules and refusals (its own row replaced), and the
/// key the request named; nothing is written.
fn ios_binding_rows(
    state_root: &Path,
    devices: &Devices<'_>,
    instances: &[ConfigInstance],
    request: &Request<'_>,
    secret: &dyn Fn() -> Result<Option<Vec<u8>>, Outcome>,
    bindings: &DeviceBindings,
) -> Result<(Vec<DeviceBinding>, String), Outcome> {
    let mismatch = |handle: Option<String>| {
        let refused = Outcome::new(ActingctlCode::DeviceRowUnbindable)
            .alias(request.alias)
            .device_row_problem(DeviceRowProblem::SystemMismatch);
        match handle {
            Some(handle) => refused.handle(handle),
            None => refused,
        }
    };
    let (device_key, salt) = match request.chosen {
        // A handle is adb's: an Android device's, never an iOS phone's.
        Chosen::Handle(handle) => {
            let listed = listing(devices.tools, bindings, devices.run)?
                .into_iter()
                .find(|listed| listed.handle().as_deref() == Some(handle))
                .ok_or_else(|| Outcome::new(ActingctlCode::DeviceHandleUnknown).handle(handle))?;
            return Err(mismatch(listed.handle()));
        }
        Chosen::Key { device_key, salt } => (device_key, salt),
    };
    let secret = secret()?.ok_or_else(|| {
        Outcome::new(ActingctlCode::DeviceBindingSecretMissing).alias(request.alias)
    })?;
    let key_salt = salt.map_or_else(|| secret.clone(), |salt| salt.bytes.clone());
    let salts = AcibSalts {
        key: Some(&key_salt),
        binding: Some(&secret),
        removed: salt.and_then(|salt| salt.variable.as_deref()),
    };
    let list_failed = |problem: IosListProblem| {
        Outcome::new(ActingctlCode::DeviceIosListFailed)
            .alias(request.alias)
            .ios_list_problem(problem)
    };
    let phones = ios_phones(&devices.tools.acib, &salts, devices.acib).map_err(list_failed)?;
    let Some(phone) = phones
        .into_iter()
        .find(|phone| phone.device_key.as_deref() == Some(device_key))
    else {
        // A key of an Android device under the same salt is the other system's.
        let android = Keyer::new(&key_salt).ok().and_then(|keyer| {
            listing(devices.tools, bindings, devices.run)
                .ok()
                .and_then(|rows| keyed(rows, &keyer, device_key).ok().flatten())
        });
        return Err(match android {
            Some(listed) => mismatch(listed.handle()),
            None => Outcome::new(ActingctlCode::DeviceKeyUnknown),
        });
    };
    let binding_key = phone
        .binding_key
        .ok_or_else(|| list_failed(IosListProblem::AnswerUnreadable))?;
    within_group(state_root, bindings, instances, request.alias, |binding| {
        binding.device_key() == Some(binding_key.as_str())
    })?;
    let mut kept = bindings
        .iter()
        .filter(|binding| binding.alias != request.alias)
        .cloned()
        .collect::<Vec<_>>();
    kept.push(DeviceBinding::ios(
        request.alias,
        binding_key,
        now_unix_ms()?,
        request.via,
    ));
    Ok((kept, device_key.to_owned()))
}

/// #398 DB-2: the keyer a bind by key finds its device with: the caller's `salt`, else the
/// installation's own `secret`; neither is `actingctl_usage_invalid` [`KEY_SALT_FLAG`]
/// `required`, since no row could carry a key. Workflow #479 F-2: with the salt it was made with.
fn key_maker(
    salt: Option<&KeySalt>,
    secret: &dyn Fn() -> Result<Option<Vec<u8>>, Outcome>,
) -> Result<(Keyer, Vec<u8>), Outcome> {
    if let Some(salt) = salt {
        let keyer = Keyer::new(&salt.bytes)?;
        return Ok((keyer, salt.bytes.clone()));
    }
    match secret()? {
        Some(secret) => {
            let keyer = Keyer::new(&secret)?;
            Ok((keyer, secret))
        }
        None => Err(cli_line::usage_invalid(
            Some(KEY_SALT_FLAG),
            ArgumentProblem::Required,
        )),
    }
}

/// #398 DB-2: the row of `rows` whose device key under `keyer` is `device_key`, if any.
fn keyed(rows: Vec<Listed>, keyer: &Keyer, device_key: &str) -> Result<Option<Listed>, Outcome> {
    for listed in rows {
        if keyer.device_key(&listed.serial)? == device_key {
            return Ok(Some(listed));
        }
    }
    Ok(None)
}

/// #398 DB-2 (`contracts/device-binding.md`, "Choosing a device"): whether the row `listed` can be
/// the device of the handset `alias`, whose transport is `declared`: adb must report it
/// [`STATE_DEVICE`], the state of an authorized device online (not `unauthorized`, `offline`, `no
/// permissions`, `authorizing`, `recovery` or another), and its transport must be the declared
/// one (a handset on USB is not bound to a `tcp` row, an emulator's loopback row among them).
/// Otherwise `device_row_unbindable` with the alias, the row's handle when it has one, and
/// `device_row_problem` (`state_not_device`, `transport_mismatch`), before anything is written.
/// Fix round 1: `state_not_device` with the row's state as a word of `device_link_state`
/// ([`link_state`]), never the row's own text.
fn bindable(listed: &Listed, declared: &str, alias: &str) -> Result<(), Outcome> {
    let unbindable = || Outcome::new(ActingctlCode::DeviceRowUnbindable).alias(alias);
    let refused = if listed.state != STATE_DEVICE {
        unbindable()
            .device_row_problem(DeviceRowProblem::StateNotDevice)
            .device_link_state(link_state(&listed.state))
    } else if listed.transport() != declared {
        unbindable().device_row_problem(DeviceRowProblem::TransportMismatch)
    } else {
        return Ok(());
    };
    Err(match listed.handle() {
        Some(handle) => refused.handle(handle),
        None => refused,
    })
}

/// Workflow #479 G1 (`contracts/device-binding.md`, "Choosing a device"): whether the device that
/// `same` picks out of `bindings`, the private file of `state_root`, may be bound to `alias` as
/// well: every other alias bound to it names, in `instances` (the selected or the candidate
/// configuration), the `device_group` `alias` names. Nothing else of the configuration is looked
/// at: the group's other rules are check-config's. Otherwise `device_bindings_invalid` with the
/// file's `path` and `duplicate_serial`, as a device bound to another alias was before, and
/// nothing is written.
fn within_group(
    state_root: &Path,
    bindings: &DeviceBindings,
    instances: &[ConfigInstance],
    alias: &str,
    same: impl Fn(&DeviceBinding) -> bool,
) -> Result<(), Outcome> {
    let group_of = |alias: &str| {
        instances
            .iter()
            .find(|instance| instance.alias == alias)
            .and_then(ConfigInstance::device_group)
    };
    let group = group_of(alias);
    let outside = bindings
        .iter()
        .filter(|&binding| binding.alias != alias && same(binding))
        .any(|binding| group.is_none() || group_of(binding.alias.as_str()) != group);
    if outside {
        return Err(Outcome::new(ActingctlCode::DeviceBindingsInvalid)
            .path(device_bindings_path(state_root))
            .device_binding_problem(DeviceBindingProblem::DuplicateSerial));
    }
    Ok(())
}

/// #398 DB-2 fix round 1: the word of `device_link_state` for a row's adb state, the row's second
/// word in `adb devices -l`: `device`, `offline` and `unauthorized` as adb writes them; `no`, the
/// first word of adb's `no permissions` (the listing's words are separated by white space), is
/// `no_permissions`; any other state `other`. The Runtime's link watch reads the whole state `adb
/// track-devices` writes (`actingcommand_device::link_state_of_adb_state`, of a crate this one
/// does not build on), so this reads the listing's form of the same states.
fn link_state(state: &str) -> DeviceLinkState {
    match state {
        STATE_DEVICE => DeviceLinkState::Device,
        "offline" => DeviceLinkState::Offline,
        "unauthorized" => DeviceLinkState::Unauthorized,
        "no" => DeviceLinkState::NoPermissions,
        _ => DeviceLinkState::Other,
    }
}

/// Removes the binding of `alias`: `{alias, unbound, restart_required}`, both true when the file
/// had one and false when it had none (nothing is written then). Since 0.12.200 (Workflow #513 hot
/// slice 6; the install root `root` as [`bind`] takes it) an application of a phone that has several
/// ([`phone_applications`]) is refused before anything is written, `device_bindings_invalid`
/// `group_member_unbound` with all of them as `aliases`: no start takes the file without its row, nor
/// one without a row of any of them. A configuration that is there and cannot be read for it is a
/// warning of the answer (`warnings`); an A/B installation's `root` is no such one: it is refused before
/// anything is written, as [`bind`] refuses it (`locate::refuse_ab_root`).
pub fn unbind(state_root: &Path, root: Option<&Path>, alias: &str) -> Result<Value, Outcome> {
    unbind_held(state_root, root, alias).map(|(answer, _)| answer)
}

fn unbind_held(
    state_root: &Path,
    root: Option<&Path>,
    alias: &str,
) -> Result<(Value, Option<WrittenBindings>), Outcome> {
    if let Some(root) = root {
        crate::locate::refuse_ab_root(InstallLocation::Status, root)?;
    }
    let (original, bindings) = OriginalBindings::read(state_root)?;
    let (together, unread) = phone_applications(root, &bindings, alias);
    if together.len() > 1 {
        return Err(Outcome::new(ActingctlCode::DeviceBindingsInvalid)
            .path(device_bindings_path(state_root))
            .device_binding_problem(DeviceBindingProblem::GroupMemberUnbound)
            .aliases(together));
    }
    let unbound = bindings.get(alias).is_some();
    let written = if unbound {
        Some(
            original.write(
                state_root,
                bindings
                    .iter()
                    .filter(|binding| binding.alias != alias)
                    .cloned()
                    .collect(),
            )?,
        )
    } else {
        None
    };
    let mut answer = json!({"alias": alias, "unbound": unbound, "restart_required": unbound});
    if let Some(unread) = unread {
        answer["warnings"] = json!([cli_line::warning(&unread)]);
    }
    Ok((answer, written))
}

/// Workflow #513 hot slice 6: the applications of the phone of `alias`, which a start takes bound to it
/// together or not at all: the entries of the selected configuration, the one a start reads, that name
/// the `device_group` of `alias`; none for an alias of no group. Where that configuration cannot be
/// read, the aliases `bindings` binds to the device of `alias`, and why it could not be: a file a start
/// takes binds one device to several within one group alone. A program that runs from no install root and
/// is given none has no configuration to read, which is no failure.
fn phone_applications(
    root: Option<&Path>,
    bindings: &DeviceBindings,
    alias: &str,
) -> (Vec<String>, Option<Outcome>) {
    let selected = crate::packs::selected_config(root)
        .map_err(|error| error.outcome())
        .and_then(|config| configured_instances(&config));
    match selected {
        Ok(instances) => {
            let group = instances
                .iter()
                .find(|instance| instance.alias == alias)
                .and_then(ConfigInstance::device_group);
            let members = instances
                .iter()
                .filter(|instance| group.is_some() && instance.device_group() == group)
                .map(|instance| instance.alias.clone())
                .collect();
            (members, None)
        }
        Err(unread) => {
            let device = bindings.get(alias).map(DeviceBinding::bound_device);
            let beside = bindings
                .iter()
                .filter(|binding| Some(binding.bound_device()) == device)
                .map(|binding| binding.alias.clone())
                .collect();
            let nothing_to_read = root.is_none() && unread.is(ActingctlCode::InstallRootUnresolved);
            (beside, (!nothing_to_read).then_some(unread))
        }
    }
}

/// The configured instances of the selected configuration, read as `actingctl packs` reads it:
/// one that cannot be read is `config_read_failed`, one that does not decode
/// `config_decode_failed`, each with its `path`.
fn configured_instances(config: &Path) -> Result<Vec<ConfigInstance>, Outcome> {
    let bytes = configuration_bytes(config)?;
    serde_json::from_slice::<ConfigFile>(&bytes)
        .map(|file| file.instances)
        .map_err(|error| decode_failed(config, &error))
}

/// Workflow #513 hot slice 6: the selected configuration of the install root `root`, found and read as
/// [`bind`] finds and reads it: its path and its bytes.
pub(crate) fn selected_configuration(root: Option<&Path>) -> Result<(PathBuf, Vec<u8>), Outcome> {
    let config = crate::packs::selected_config(root).map_err(|error| error.outcome())?;
    let bytes = configuration_bytes(&config)?;
    Ok((config, bytes))
}

/// The bytes of the configuration `config`; `config_read_failed` with its `path` when they cannot be
/// read.
fn configuration_bytes(config: &Path) -> Result<Vec<u8>, Outcome> {
    fs::read(config).map_err(|error| {
        Outcome::new(SharedCode::ConfigReadFailed)
            .path(config)
            .caused_by(Outcome::from_io_error(&error, IoOp::Read))
    })
}

/// `config_decode_failed` for the configuration `config`, caused by the decoder's refusal.
fn decode_failed(config: &Path, error: &serde_json::Error) -> Outcome {
    Outcome::new(SharedCode::ConfigDecodeFailed)
        .path(config)
        .caused_by(
            Outcome::new(ContractCode::ForeignDataError)
                .raw_source(RawSource::Json)
                .raw_text(error.to_string()),
        )
}

/// #398 DB-1: a candidate configuration's instances and the state root it names; #398 DB-2: and
/// the installation's own secret it provides ([`secret_of`]); since 0.12.195 and the port of its adb
/// server ([`server_port_of`]).
struct Candidate {
    instances: Vec<ConfigInstance>,
    state_root: PathBuf,
    secret: Option<Vec<u8>>,
    server_port: u16,
}

/// #398 DB-1: the candidate configuration `file`, read as the configuration of a root is read
/// ([`configured_instances`]: `config_read_failed`, `config_decode_failed`), and
/// the absolute state root it names, by the rule the Lab locates a state root by
/// (`locate::state_root_of`: `install_state_root_unresolved` with `config_path`).
fn read_candidate(file: &Path) -> Result<Candidate, Outcome> {
    let document = configuration_document(file)?;
    let instances = ConfigFile::deserialize(&document)
        .map_err(|error| decode_failed(file, &error))?
        .instances;
    let state_root = crate::locate::state_root_of(&document, file)?;
    Ok(Candidate {
        instances,
        state_root,
        secret: secret_of(&document),
        server_port: server_port_of(&document)?,
    })
}

/// All cooperating writers of one state root contend in its private directory, not on the file a
/// rename replaces. The installer takes this *after* its own writer lock. A direct bind,
/// including one against a candidate of another installation, takes only this guard.
pub struct BindingWriter {
    state_root: PathBuf,
    directory: PathBuf,
    // Release the writer before unpinning its directory.
    #[cfg(windows)]
    _exclusive: fs::File,
    _held: fs::File,
}

#[cfg(windows)]
fn hold_directory(directory: &Path) -> std::io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_ADD_FILE: u32 = 2;
    const FILE_SHARE_READ: u32 = 1;
    const FILE_SHARE_WRITE: u32 = 2;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    // Pin the directory against deletion or replacement. Its child renames need
    // shared write access even when this process itself holds the directory.
    fs::OpenOptions::new()
        .access_mode(FILE_ADD_FILE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(directory)
}

#[cfg(windows)]
const BINDING_WRITER_FILE: &str = "device-bindings.lock";

#[cfg(windows)]
fn claim_writer(path: &Path) -> std::io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_WRITE_DATA: u32 = 2;
    const DELETE: u32 = 0x0001_0000;
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    // The default handle is non-inheritable. Only a successful exclusive creation
    // gives us a handle: never open, truncate or remove a pre-existing name.
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .access_mode(FILE_WRITE_DATA | DELETE)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(path)
}

#[cfg(not(windows))]
fn hold_directory(directory: &Path) -> std::io::Result<fs::File> {
    let file = fs::File::open(directory)?;
    file.try_lock().map_err(|error| match error {
        fs::TryLockError::WouldBlock => std::io::Error::from(std::io::ErrorKind::WouldBlock),
        fs::TryLockError::Error(error) => error,
    })?;
    Ok(file)
}

/// Takes the binding writer immediately or refuses. No persistent lock or lock service.
pub fn binding_writer(state_root: &Path) -> Result<BindingWriter, Outcome> {
    let directory = private_folder(state_root);
    let failed = |error: std::io::Error, op, at: &Path| {
        Outcome::new(ActingctlCode::DeviceBindingsWriteFailed)
            .path(device_bindings_path(state_root))
            .caused_by(Outcome::from_io_error(&error, op).path(at))
    };
    fs::create_dir_all(&directory).map_err(|error| failed(error, IoOp::CreateDir, &directory))?;
    let canonical = fs::canonicalize(&directory)
        .map_err(|error| failed(error, IoOp::Canonicalize, &directory))?;
    let held = hold_directory(&canonical).map_err(|error| failed(error, IoOp::Lock, &directory))?;
    #[cfg(windows)]
    let exclusive = {
        check_binding_directory(state_root, &canonical)?;
        let path = canonical.join(BINDING_WRITER_FILE);
        claim_writer(&path).map_err(|error| failed(error, IoOp::Lock, &path))?
    };
    let writer = BindingWriter {
        state_root: state_root.to_path_buf(),
        #[cfg(windows)]
        _exclusive: exclusive,
        _held: held,
        directory: canonical,
    };
    writer.check()?;
    Ok(writer)
}

fn check_binding_directory(state_root: &Path, directory: &Path) -> Result<(), Outcome> {
    let changed = || {
        Outcome::new(ActingctlCode::DeviceBindingsWriteFailed)
            .path(device_bindings_path(state_root))
    };
    let resolve = |path: &Path| {
        fs::canonicalize(path).map_err(|error| {
            changed().caused_by(Outcome::from_io_error(&error, IoOp::Canonicalize).path(path))
        })
    };
    if resolve(&private_folder(state_root))? != directory
        || resolve(directory.parent().ok_or_else(changed)?)? != resolve(state_root)?
    {
        return Err(changed());
    }
    Ok(())
}

impl BindingWriter {
    /// Recheck the destination before a commit. A handle on an old directory is no proof
    /// that a changed link still resolves to that directory.
    pub fn check(&self) -> Result<(), Outcome> {
        check_binding_directory(&self.state_root, &self.directory)
    }

    /// The sole destination this guard covers, including a first binding.
    pub fn live(&self) -> PathBuf {
        device_bindings_path(&self.state_root)
    }

    pub fn version(&self) -> Result<HandsetBindingFile, Outcome> {
        self.check()?;
        Ok(file_version(binding_image(&self.state_root)?.as_deref()))
    }

    fn candidate(&self, rows: Vec<DeviceBinding>) -> Result<Vec<u8>, Outcome> {
        let live = self.live();
        let bytes = checked_bytes(&live, rows)?;
        if bytes.len() as u64 > MAX_DEVICE_BINDINGS_FILE_BYTES {
            return Err(Outcome::new(ActingctlCode::DeviceBindingsInvalid)
                .path(live)
                .device_binding_problem(DeviceBindingProblem::Malformed));
        }
        Ok(bytes)
    }

    /// Keep the installer's exact previous version in a new sibling, never at a supplied
    /// arbitrary path. A different live image or a pre-existing destination refuses.
    pub fn backup(&self, old: &Path, expected: &str) -> Result<(), Outcome> {
        self.backup_for(old, expected, InstallLocation::InstanceBinding)
    }

    pub fn backup_group(&self, old: &Path, expected: &str) -> Result<(), Outcome> {
        self.backup_for(old, expected, InstallLocation::InstanceGroupBinding)
    }

    fn backup_for(
        &self,
        old: &Path,
        expected: &str,
        operation: InstallLocation,
    ) -> Result<(), Outcome> {
        self.check()?;
        let failure = || Outcome::new(ActingctlCode::DeviceBindingsWriteFailed).path(self.live());
        let ms = old
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix(DEVICE_BINDINGS_FILE))
            .and_then(|suffix| suffix.strip_prefix(".prev-"))
            .and_then(|suffix| suffix.parse::<u64>().ok())
            .filter(|ms| *ms != 0)
            .ok_or_else(failure)?;
        let kept = self
            .directory
            .join(format!("{DEVICE_BINDINGS_FILE}.prev-{ms}"));
        if old.file_name() != kept.file_name()
            || !old
                .parent()
                .is_some_and(|parent| same_place(parent, &self.directory))
        {
            return Err(failure());
        }
        let changed = || {
            Outcome::new(ActingctlCode::InstallCommandRefused)
                .operation(operation)
                .install_refusal(InstallRefusal::BindingsChanged)
        };
        let bytes = binding_image(&self.state_root)?.ok_or_else(changed)?;
        if binding_digest(&bytes) != expected {
            return Err(changed());
        }
        let failed = |error: std::io::Error, op| {
            failure().caused_by(Outcome::from_io_error(&error, op).path(&kept))
        };
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&kept)
            .map_err(|error| failed(error, IoOp::Create))?;
        output
            .write_all(&bytes)
            .map_err(|error| failed(error, IoOp::Write))?;
        output
            .sync_all()
            .map_err(|error| failed(error, IoOp::Sync))?;
        self.check()?;
        if binding_image(&self.state_root)?.as_ref() != Some(&bytes) {
            return Err(changed());
        }
        Ok(())
    }
}

fn file_version(bytes: Option<&[u8]>) -> HandsetBindingFile {
    match bytes {
        None => HandsetBindingFile::Absent,
        Some(bytes) => HandsetBindingFile::Present {
            sha256: binding_digest(bytes),
        },
    }
}

struct OriginalBindings {
    writer: Option<BindingWriter>,
    before: Option<Vec<u8>>,
}

/// The guard stays held through the existing live apply, including any put-back. Keep the
/// bytes actually written: a later read must never make somebody else's edit ours to undo.
struct WrittenBindings {
    writer: BindingWriter,
    before: Option<Vec<u8>>,
    written: Vec<u8>,
}

impl OriginalBindings {
    fn read(state_root: &Path) -> Result<(Self, DeviceBindings), Outcome> {
        // A refused pre-install bind must create nothing. If the folder isn't there, acquire
        // the guard at the first write and check that the file is still absent under it.
        match fs::symlink_metadata(private_folder(state_root)) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok((
                    Self {
                        writer: None,
                        before: None,
                    },
                    DeviceBindings::default(),
                ));
            }
            Err(error) => {
                return Err(Outcome::new(ActingctlCode::DeviceBindingsInvalid)
                    .path(device_bindings_path(state_root))
                    .device_binding_problem(DeviceBindingProblem::Unreadable)
                    .caused_by(Outcome::from_io_error(&error, IoOp::Read)));
            }
            Ok(_) => {}
        }
        let writer = Some(binding_writer(state_root)?);
        let before = binding_image(state_root)?;
        let rows = rows_from_image(state_root, before.as_deref())?;
        Ok((Self { writer, before }, rows))
    }

    fn write(
        self,
        state_root: &Path,
        bindings: Vec<DeviceBinding>,
    ) -> Result<WrittenBindings, Outcome> {
        let written = checked_bytes(&device_bindings_path(state_root), bindings)?;
        let writer = match self.writer {
            Some(writer) => writer,
            None => binding_writer(state_root)?,
        };
        replace(&writer, self.before.as_deref(), &written)?;
        Ok(WrittenBindings {
            writer,
            before: self.before,
            written,
        })
    }
}

/// The private file replaced whole by `bytes`, through a temporary sibling.
fn replace(writer: &BindingWriter, expected: Option<&[u8]>, bytes: &[u8]) -> Result<(), Outcome> {
    let state_root = &writer.state_root;
    let path = device_bindings_path(state_root);
    let write_failed = |error: &std::io::Error, op: IoOp, at: &Path| {
        Outcome::new(ActingctlCode::DeviceBindingsWriteFailed)
            .path(&path)
            .caused_by(Outcome::from_io_error(error, op).path(at))
    };
    let unchanged = || {
        writer.check()?;
        if binding_image(state_root)?.as_deref() == expected {
            Ok(())
        } else {
            Err(Outcome::new(ActingctlCode::DeviceBindingsWriteFailed).path(&path))
        }
    };
    unchanged()?;
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, bytes).map_err(|error| write_failed(&error, IoOp::Write, &temporary))?;
    unchanged()?;
    fs::rename(&temporary, &path).map_err(|error| write_failed(&error, IoOp::Rename, &path))
}

/// `bindings` as the bytes of the private file at `path`, checked by the file's own rules
/// (`device_bindings_invalid` naming `path`); bytes the encoder refuses are
/// `device_bindings_write_failed`.
fn checked_bytes(path: &Path, bindings: Vec<DeviceBinding>) -> Result<Vec<u8>, Outcome> {
    // Workflow #479 F-2: version 2 when an iOS row is among them, version 1 otherwise, so a file of
    // Android rows alone is written as before.
    let file = DeviceBindingsFile {
        schema: device_bindings_schema(&bindings).to_owned(),
        bindings,
    };
    let bytes = serde_json::to_vec_pretty(&file).map_err(|error| {
        Outcome::new(ActingctlCode::DeviceBindingsWriteFailed)
            .path(path)
            .caused_by(
                Outcome::new(ContractCode::ForeignDataError)
                    .raw_source(RawSource::Json)
                    .raw_text(error.to_string()),
            )
    })?;
    parse_device_bindings(&bytes).map_err(|problem| {
        Outcome::new(ActingctlCode::DeviceBindingsInvalid)
            .path(path)
            .device_binding_problem(problem)
    })?;
    Ok(bytes)
}

/// Workflow #479 INST-H (`contracts/install-cli.md`, "Instances, the first slice", "A handset"):
/// the private binding file a Lab command puts in place with its candidate configuration, written
/// beside the live file as `<file>.new-<ms>.part` and never swapped in here: `live`, the file of
/// the candidate's state root (there or not), and `part`. The Lab checks both with check-config
/// (`--device-bindings <part>`) and swaps them in by its own journalled operation.
/// `read_sha256` identifies the exact bytes used to choose the rows (none: no file). Even when
/// there is no change and thus no part, a move needs this version through its last check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedBindings {
    pub live: PathBuf,
    pub part: Option<PathBuf>,
    pub read_sha256: Option<String>,
}

impl StagedBindings {
    fn unchanged(state_root: &Path, read_sha256: Option<String>) -> Self {
        Self {
            live: device_bindings_path(state_root),
            part: None,
            read_sha256,
        }
    }
}

/// Workflow #479 INST-H fix round 1: the folder of the private binding file of `state_root`, where
/// the Lab's `instance add --handset` and `instance device` keep the file's parts and the copies
/// their swaps and undos keep, which the Lab's `leftovers` lists.
pub fn private_folder(state_root: &Path) -> PathBuf {
    let live = device_bindings_path(state_root);
    live.parent()
        .map_or_else(|| state_root.to_path_buf(), Path::to_path_buf)
}

/// Workflow #479 INST-H fix round 1: the SHA-256 (lowercase hex) of the private binding file of
/// `state_root`, none when it is not there; `device_bindings_write_failed` naming it when it is
/// there and cannot be read.
pub fn live_sha256(state_root: &Path) -> Result<Option<String>, Outcome> {
    Ok(private_bytes(state_root)?.as_deref().map(binding_digest))
}

fn binding_digest(bytes: &[u8]) -> String {
    format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(bytes))
}

/// Parse and fingerprint one read. A later read, even just to decide whether the row already
/// matches, could describe a different phone than the one the candidate was composed against.
fn staging_bindings(state_root: &Path) -> Result<(DeviceBindings, Option<String>), Outcome> {
    let Some(bytes) = private_bytes(state_root)? else {
        return Ok((DeviceBindings::default(), None));
    };
    let rows = if bytes.len() as u64 > MAX_DEVICE_BINDINGS_FILE_BYTES {
        Err(DeviceBindingProblem::Malformed)
    } else {
        parse_device_bindings(&bytes)
    }
    .map_err(|problem| {
        Outcome::new(ActingctlCode::DeviceBindingsInvalid)
            .path(device_bindings_path(state_root))
            .device_binding_problem(problem)
    })?;
    Ok((rows, Some(binding_digest(&bytes))))
}

/// The private binding file of `state_root` as it is, by the rule of [`live_sha256`].
fn private_bytes(state_root: &Path) -> Result<Option<Vec<u8>>, Outcome> {
    let live = device_bindings_path(state_root);
    match fs::read(&live) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Outcome::new(ActingctlCode::DeviceBindingsWriteFailed)
            .path(&live)
            .caused_by(Outcome::from_io_error(&error, IoOp::Read).path(&live))),
    }
}

/// Workflow #479 INST-H: one iOS handset the Lab binds with its candidate configuration: the
/// candidate `config` (the alias is checked in it, and its state root's private file is the one
/// changed), the install root whose `acib` and adb a bind by key lists with, the phone's key from
/// `devices` and the salt it was listed under (none: the candidate's own secret), and the runs of
/// the two programs.
pub struct IosBinding<'a> {
    pub config: &'a Path,
    pub install_root: &'a Path,
    pub alias: &'a str,
    pub device_key: &'a str,
    pub salt: Option<&'a KeySalt>,
    pub acib: &'a dyn Fn(&Path, &AcibCall) -> AcibRun,
    pub adb: &'a dyn Fn(&Path, u16) -> AdbRun,
}

/// Workflow #479 INST-H: the private file of the candidate's state root with the iOS handset
/// `asked.alias` bound as `devices bind <alias> --device-key <key> --config <candidate>` binds it
/// (its rules and refusals; `bound_via` `cli`; the alias's own row replaced), staged as a part
/// ([`stage`]); the live file is not touched, so a refusal leaves it as it was. Workflow #479
/// INST-H fix round 1: no part when the live file binds the alias to that phone already (its row
/// compared by its alias, its system and its key, never its time or channel): nothing is staged and
/// nothing is to be put in place.
pub fn stage_ios_binding(asked: &IosBinding<'_>, ms: u64) -> Result<StagedBindings, Outcome> {
    let candidate = read_candidate(asked.config)?;
    let tools = tools_of(asked.install_root).on(candidate.server_port);
    let devices = Devices {
        tools: &tools,
        run: asked.adb,
        acib: asked.acib,
    };
    let instance = candidate
        .instances
        .iter()
        .find(|instance| instance.alias == asked.alias)
        .ok_or_else(|| {
            Outcome::new(RuntimeErrorCode::InstanceUnknown).instance_selector(asked.alias)
        })?;
    if !instance.ios_handset() {
        return Err(Outcome::new(ActingctlCode::DeviceKindUnsupported).alias(asked.alias));
    }
    let request = Request {
        alias: asked.alias,
        chosen: Chosen::Key {
            device_key: asked.device_key,
            salt: asked.salt,
        },
        via: DeviceBoundVia::Cli,
    };
    let secret = || -> Result<Option<Vec<u8>>, Outcome> { Ok(candidate.secret.clone()) };
    let (live, read_sha256) = staging_bindings(&candidate.state_root)?;
    let (rows, _) = ios_binding_rows(
        &candidate.state_root,
        &devices,
        &candidate.instances,
        &request,
        &secret,
        &live,
    )?;
    // Fix round 1: the alias bound to that phone already is no change (the new row is the last).
    let bound_already = rows.last().is_some_and(|row| {
        live.get(asked.alias).and_then(DeviceBinding::device_key) == row.device_key()
    });
    if bound_already {
        return Ok(StagedBindings::unchanged(
            &candidate.state_root,
            read_sha256,
        ));
    }
    stage(&candidate.state_root, rows, ms, read_sha256)
}

/// Workflow #479 INST-HA: one Android handset the Lab binds with its candidate configuration, as
/// [`IosBinding`] names an iOS one: the candidate `config`, the install root whose adb (and `acib`,
/// which tells an iOS phone's key) a bind by key lists with, the key `devices` listed its adb row
/// by and the salt it was listed under (none: the candidate's own secret), and the runs of the two
/// programs.
pub struct AndroidBinding<'a> {
    pub config: &'a Path,
    pub install_root: &'a Path,
    pub alias: &'a str,
    pub device_key: &'a str,
    pub salt: Option<&'a KeySalt>,
    pub acib: &'a dyn Fn(&Path, &AcibCall) -> AcibRun,
    pub adb: &'a dyn Fn(&Path, u16) -> AdbRun,
}

/// Workflow #479 INST-HA (`contracts/install-cli.md`, "An Android handset"): the private file of
/// the candidate's state root with the Android handset `asked.alias` bound as `devices bind <alias>
/// --device-key <key> --config <candidate>` binds it (its rules and refusals: an alias the
/// candidate has not `instance_unknown`, one that is no Android handset `device_kind_unsupported`,
/// a row that cannot be its device `device_row_unbindable`, an iOS phone's key `system_mismatch`, a
/// key no row carries `device_key_unknown`, a device bound outside its group `duplicate_serial`;
/// `bound_via` `cli`; the alias's own row replaced), staged as a part ([`stage`]); the live file is
/// not touched, so a refusal leaves it as it was. No part when the live file binds the alias to that
/// device already (its row compared by its alias and its serial, never its time or channel):
/// nothing is staged and nothing is to be put in place.
pub fn stage_android_binding(
    asked: &AndroidBinding<'_>,
    ms: u64,
) -> Result<StagedBindings, Outcome> {
    let candidate = read_candidate(asked.config)?;
    let tools = tools_of(asked.install_root).on(candidate.server_port);
    let devices = Devices {
        tools: &tools,
        run: asked.adb,
        acib: asked.acib,
    };
    let instance = candidate
        .instances
        .iter()
        .find(|instance| instance.alias == asked.alias)
        .ok_or_else(|| {
            Outcome::new(RuntimeErrorCode::InstanceUnknown).instance_selector(asked.alias)
        })?;
    let declared = match &instance.device {
        Some(device) if device.kind == InstanceDeviceKind::Handset && !instance.ios_handset() => {
            device.transport.as_deref().unwrap_or(USB)
        }
        _ => return Err(Outcome::new(ActingctlCode::DeviceKindUnsupported).alias(asked.alias)),
    };
    let request = Request {
        alias: asked.alias,
        chosen: Chosen::Key {
            device_key: asked.device_key,
            salt: asked.salt,
        },
        via: DeviceBoundVia::Cli,
    };
    let secret = || -> Result<Option<Vec<u8>>, Outcome> { Ok(candidate.secret.clone()) };
    let (live, read_sha256) = staging_bindings(&candidate.state_root)?;
    let (rows, _) = android_binding_rows(
        &candidate.state_root,
        &devices,
        &candidate.instances,
        &request,
        declared,
        &secret,
        &live,
    )?;
    // The alias bound to that device already is no change (the new row is the last).
    let bound_already = rows
        .last()
        .is_some_and(|row| live.get(asked.alias).and_then(DeviceBinding::serial) == row.serial());
    if bound_already {
        return Ok(StagedBindings::unchanged(
            &candidate.state_root,
            read_sha256,
        ));
    }
    stage(&candidate.state_root, rows, ms, read_sha256)
}

/// Workflow #479 INST-H: the private file of the candidate `config`'s state root without the row
/// of `alias`, staged as a part ([`stage`]); no part when the file holds no row of it, so nothing is
/// to be put in place. The live file is not touched.
pub fn stage_unbinding(config: &Path, alias: &str, ms: u64) -> Result<StagedBindings, Outcome> {
    stage_unbinding_all(config, &[alias.to_owned()], ms)
}

/// Workflow #513 hot slice 5 (since 0.12.198): [`stage_unbinding`] of every alias of `aliases`, in one
/// part; no part when the file holds a row of none of them.
pub fn stage_unbinding_all(
    config: &Path,
    aliases: &[String],
    ms: u64,
) -> Result<StagedBindings, Outcome> {
    let candidate = read_candidate(config)?;
    let (bindings, read_sha256) = staging_bindings(&candidate.state_root)?;
    let (gone, kept): (Vec<_>, Vec<_>) = bindings
        .iter()
        .cloned()
        .partition(|binding| aliases.contains(&binding.alias));
    if gone.is_empty() {
        return Ok(StagedBindings::unchanged(
            &candidate.state_root,
            read_sha256,
        ));
    }
    stage(&candidate.state_root, kept, ms, read_sha256)
}

/// Workflow #513 hot slice 5 (since 0.12.198; `contracts/install-cli.md`, "The applications of one
/// phone"): the aliases whose rows in the private file of the candidate `config`'s state root no start
/// of `config` takes: no handset of it has the alias, and the row's device is bound to another alias
/// too, whether a handset of it has that one or not (fix round 1: the rule of a start,
/// `duplicate_serial`; such a row of a device of its own only is noted, `device_binding_unused`).
/// Read only; none, in the usual case.
pub fn rows_left_beside(config: &Path) -> Result<Vec<String>, Outcome> {
    let candidate = read_candidate(config)?;
    let bindings = bindings(&candidate.state_root)?;
    Ok(bindings
        .iter()
        .filter(|row| !has_handset(&candidate.instances, &row.alias))
        .filter(|row| shares_device(&bindings, row))
        .map(|row| row.alias.clone())
        .collect())
}

/// Since 0.12.205 (`contracts/install-cli.md`, "A handset"): the handsets of the candidate `config`
/// without a row in the private binding file it goes in with, in the configuration's order: `part`,
/// the file a command staged for it, else the private file of the state root it names (not there, it
/// binds nothing). check-config notes each and refuses nothing for one, and a start schedules nothing
/// on it; so a command that adds a handset asks here whether its own is bound. Read only, and no
/// binding file is read for a configuration without a handset.
pub fn unbound_handsets(config: &Path, part: Option<&Path>) -> Result<Vec<String>, Outcome> {
    let candidate = read_candidate(config)?;
    let handsets = candidate
        .instances
        .iter()
        .map(|instance| instance.alias.as_str())
        .filter(|alias| has_handset(&candidate.instances, alias))
        .collect::<Vec<_>>();
    if handsets.is_empty() {
        return Ok(Vec::new());
    }
    let bindings = match part {
        None => bindings(&candidate.state_root)?,
        Some(part) => read_device_bindings_file(part).map_err(|problem| {
            Outcome::new(ActingctlCode::DeviceBindingsInvalid)
                .path(part)
                .device_binding_problem(problem)
        })?,
    };
    Ok(handsets
        .into_iter()
        .filter(|alias| bindings.get(alias).is_none())
        .map(str::to_owned)
        .collect())
}

/// Whether `instances` has a handset `alias`.
fn has_handset(instances: &[ConfigInstance], alias: &str) -> bool {
    instances.iter().any(|instance| {
        instance.alias == alias
            && instance
                .device
                .as_ref()
                .is_some_and(|device| device.kind == InstanceDeviceKind::Handset)
    })
}

/// Whether `bindings` binds the device of `row`, one of its rows, to another alias too.
fn shares_device(bindings: &DeviceBindings, row: &DeviceBinding) -> bool {
    bindings
        .iter()
        .any(|other| other.alias != row.alias && other.bound_device() == row.bound_device())
}

/// Workflow #513 hot slice 5 fix round 1: what a private binding file has of one alias ([`row_of`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AliasRow {
    /// No row of it.
    Absent,
    /// Its row, the only one of its device: a start whose configuration has no such handset notes it
    /// (`device_binding_unused`) and binds nothing by it.
    Alone,
    /// Its row beside another alias's of the same device: a start whose configuration has no such
    /// handset refuses the file (`duplicate_serial`).
    Shared,
}

/// Workflow #513 hot slice 5 fix round 1: what the private binding file at `file` (the live one or a
/// kept copy) has of `alias`; a file that is not there has no row. `None` when it cannot be read or
/// breaks the file's rules, so that it says nothing.
pub fn row_of(file: &Path, alias: &str) -> Option<AliasRow> {
    let bytes = match fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Some(AliasRow::Absent);
        }
        Err(_) => return None,
    };
    let bindings = parse_device_bindings(&bytes).ok()?;
    Some(match bindings.get(alias) {
        None => AliasRow::Absent,
        Some(row) if shares_device(&bindings, row) => AliasRow::Shared,
        Some(_) => AliasRow::Alone,
    })
}

/// Workflow #513 hot slice 5 fix round 1: whether the configuration file at `config` has a handset
/// `alias`. `None` when it is not there, cannot be read or does not decode, so that it says nothing.
pub fn handset_in(config: &Path, alias: &str) -> Option<bool> {
    let bytes = fs::read(config).ok()?;
    let file = serde_json::from_slice::<ConfigFile>(&bytes).ok()?;
    Some(has_handset(&file.instances, alias))
}

/// Workflow #513 hot slice 5 (since 0.12.198; `contracts/install-cli.md`, "The applications of one
/// phone"): the aliases the private file of the configuration `config`'s state root binds to the phone
/// `devices` lists by `device_key` under `salt` (none: the installation's own secret), in the file's
/// order. An iOS row holds the phone's key under that secret alone, so under another salt none of its
/// rows is told. Read only: no device is asked, and nothing is shown of the file but the aliases.
pub fn aliases_of_phone(
    config: &Path,
    device_key: &str,
    salt: Option<&KeySalt>,
) -> Result<Vec<String>, Outcome> {
    let candidate = read_candidate(config)?;
    let secret = || -> Result<Option<Vec<u8>>, Outcome> { Ok(candidate.secret.clone()) };
    let (keyer, _) = key_maker(salt, &secret)?;
    let bindings = bindings(&candidate.state_root)?;
    let mut aliases = Vec::new();
    for binding in bindings.iter() {
        let same = match binding.serial() {
            Some(serial) => keyer.device_key(serial)? == device_key,
            None => salt.is_none() && binding.device_key() == Some(device_key),
        };
        if same {
            aliases.push(binding.alias.clone());
        }
    }
    Ok(aliases)
}

/// Workflow #479 INST-H: `bindings` checked by the file's rules ([`checked_bytes`]) and written as
/// `<private file>.new-<ms>.part` beside the private file of `state_root` (its folder created when
/// missing, as a bind creates it), `<ms>` the first free one from `ms`, created new and flushed;
/// `device_bindings_write_failed` naming the private file when that fails. Fix round 1: with
/// `read_sha256`, the live file's SHA-256 as read before its rows.
fn stage(
    state_root: &Path,
    bindings: Vec<DeviceBinding>,
    ms: u64,
    read_sha256: Option<String>,
) -> Result<StagedBindings, Outcome> {
    let bytes = checked_bytes(&device_bindings_path(state_root), bindings)?;
    stage_bytes(state_root, &bytes, ms, read_sha256).map(|(staged, _)| staged)
}

/// Also return the actual suffix. A part with the proposed number can already exist.
fn stage_bytes(
    state_root: &Path,
    bytes: &[u8],
    ms: u64,
    read_sha256: Option<String>,
) -> Result<(StagedBindings, u64), Outcome> {
    let live = device_bindings_path(state_root);
    let write_failed = |error: &std::io::Error, op: IoOp, at: &Path| {
        Outcome::new(ActingctlCode::DeviceBindingsWriteFailed)
            .path(&live)
            .caused_by(Outcome::from_io_error(error, op).path(at))
    };
    let directory = live.parent().unwrap_or(state_root);
    fs::create_dir_all(directory)
        .map_err(|error| write_failed(&error, IoOp::CreateDir, directory))?;
    let mut ms = ms;
    loop {
        let part = live.with_file_name(format!("{DEVICE_BINDINGS_FILE}.new-{ms}.part"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&part)
        {
            Ok(mut file) => {
                file.write_all(bytes)
                    .map_err(|error| write_failed(&error, IoOp::Write, &part))?;
                file.sync_all()
                    .map_err(|error| write_failed(&error, IoOp::Sync, &part))?;
                return Ok((
                    StagedBindings {
                        live: live.clone(),
                        part: Some(part),
                        read_sha256,
                    },
                    ms,
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && ms < u64::MAX => {
                ms += 1
            }
            Err(error) => return Err(write_failed(&error, IoOp::Create, &part)),
        }
    }
}

fn now_unix_ms() -> Result<u64, Outcome> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .ok_or_else(|| Outcome::new(ActingctlCode::ClockUnavailable))
}

/// The flags and words of one `devices` call.
struct Parsed {
    action: &'static str,
    with_runtime: bool,
    binding_ticket: bool,
    group_binding_ticket: Option<String>,
    alias: Option<String>,
    handle: Option<String>,
    /// #398 DB-2: `bind --device-key <key>`, in place of the handle.
    device_key: Option<String>,
    /// #398 DB-2: the caller's salt, `--key-salt` or `--key-salt-env`.
    key_salt: Option<KeySalt>,
    against: Against,
    root: Option<PathBuf>,
    /// #398 DB-1: `bind --bound-via ui`; absent, the command's own channel, `cli`.
    bound_via: Option<DeviceBoundVia>,
}

/// Where a `devices` call reads and writes the private binding file.
pub enum Against {
    /// The state root `--state-root` names; `bind` checks its alias in the selected configuration.
    StateRoot(PathBuf),
    /// #398 DB-1: `bind --config <file>`: the candidate configuration, which names its own state
    /// root; #398 DB-2: `list --config <file>` too.
    Candidate(PathBuf),
    /// #398 DB-2: neither: `list` reads no binding; `bind` and `unbind` refuse it
    /// (`--state-root` `required`).
    Unnamed,
}

/// Workflow #434 LAB-5B1 (test builds and, since Workflow #434 LW-1, the feature `test-hooks`, for
/// `core_ops::handed_refusal`): [`parse`]'s refusal of the words [`dispatch`] is given
/// (its command's word first), if any. #398 DB-2: in no environment (nothing is read): a
/// `--key-salt-env` names an unset variable here.
#[cfg(any(test, feature = "test-hooks"))]
pub(crate) fn parse_refusal(arguments: &[OsString]) -> Option<Outcome> {
    parse(&arguments[1..], &|_: &str| -> Option<OsString> { None }).err()
}

/// `devices <list|bind <alias> <handle>|unbind <alias>>` and the flags `flags_of` names for the
/// action, each at most once and with a value except the listing's `--with-runtime` switch;
/// any other word, a repeated flag or a missing value
/// is `actingctl_usage_invalid` naming it (`argument`, `argument_problem`; Workflow #382
/// A1-FLAG). #398 DB-1: `bind` takes `--config <file>` in place of `--state-root` (both:
/// `--state-root` `conflicting`; neither: `--state-root` `required`) and `--bound-via ui` (another
/// word: `not_recognised`). #398 DB-2: `list` takes `--config` too, and neither it nor
/// `--state-root` (it then reads no binding); `bind` takes `--device-key <key>` in place of its
/// handle (neither: `handle` `required`; both: `--device-key` `conflicting`); both take the salt
/// as `--key-salt <text>` or `--key-salt-env <NAME>`, read from `environment` ([`KeySalt`]; both
/// forms: `--key-salt-env` `conflicting`; on `bind` without `--device-key` the salt's flag
/// `conflicting`).
fn parse(
    arguments: &[OsString],
    environment: &dyn Fn(&str) -> Option<OsString>,
) -> Result<Parsed, Outcome> {
    let usage = |argument: &str, problem: ArgumentProblem| {
        Outcome::new(ActingctlCode::ActingctlUsageInvalid)
            .argument(argument)
            .argument_problem(problem)
    };
    let word = |index: usize, name: &str| -> Result<String, Outcome> {
        let word = arguments
            .get(index)
            .ok_or_else(|| usage(name, ArgumentProblem::Required))?
            .to_str()
            .ok_or_else(|| usage(name, ArgumentProblem::NotUtf8))?;
        if word.starts_with("--") || word.trim().is_empty() {
            return Err(usage(name, ArgumentProblem::Required));
        }
        Ok(word.to_owned())
    };
    let action = match word(0, "action")?.as_str() {
        LIST => LIST,
        BIND => BIND,
        UNBIND => UNBIND,
        other => return Err(usage(other, ArgumentProblem::Unknown)),
    };
    let (alias, handle, mut index) = match action {
        // #398 DB-2: the handle is the word after the alias when one stands there: a device key
        // may take its place.
        BIND => {
            let alias = word(1, "alias")?;
            match arguments.get(2) {
                Some(given) => {
                    let given = given
                        .to_str()
                        .ok_or_else(|| usage("handle", ArgumentProblem::NotUtf8))?;
                    if given.starts_with("--") {
                        (Some(alias), None, 2)
                    } else if given.trim().is_empty() {
                        return Err(usage("handle", ArgumentProblem::Required));
                    } else {
                        (Some(alias), Some(given.to_owned()), 3)
                    }
                }
                None => (Some(alias), None, 2),
            }
        }
        UNBIND => (Some(word(1, "alias")?), None, 2),
        _ => (None, None, 1),
    };
    let takes = crate::flags_of(COMMAND, Some(action)).unwrap_or_default();
    let mut state_root = None;
    let mut root = None;
    let mut config = None;
    let mut bound_via = None;
    let mut device_key = None;
    let mut with_runtime = false;
    let mut binding_ticket = false;
    let mut group_binding_ticket = None;
    // #398 DB-2: the salt and the flag that gave it.
    let mut key_salt: Option<(KeySalt, &str)> = None;
    while index < arguments.len() {
        let text = arguments[index]
            .to_str()
            .ok_or_else(|| usage("flag", ArgumentProblem::NotUtf8))?;
        let Some(flag) = takes.iter().copied().find(|flag| *flag == text) else {
            return Err(usage(text, ArgumentProblem::Unknown));
        };
        if flag == WITH_RUNTIME_FLAG || flag == BINDING_TICKET_FLAG {
            let switch = if flag == WITH_RUNTIME_FLAG {
                &mut with_runtime
            } else {
                &mut binding_ticket
            };
            if *switch {
                return Err(usage(flag, ArgumentProblem::Repeated));
            }
            *switch = true;
            index += 1;
            continue;
        }
        let value = arguments
            .get(index + 1)
            .ok_or_else(|| usage(flag, ArgumentProblem::ValueMissing))?;
        index += 2;
        if flag == GROUP_BINDING_TICKET_FLAG {
            let group = value
                .to_str()
                .ok_or_else(|| usage(flag, ArgumentProblem::NotUtf8))?;
            if group.len() > 64 || actingcommand_contract::validate_instance_alias(group).is_err() {
                return Err(usage(flag, ArgumentProblem::Unusable));
            }
            if group_binding_ticket.replace(group.to_owned()).is_some() {
                return Err(usage(flag, ArgumentProblem::Repeated));
            }
            continue;
        }
        // #398 DB-1: the channel, whose one word is `ui`.
        if flag == BOUND_VIA_FLAG {
            if value.to_str() != Some(UI) {
                return Err(usage(flag, ArgumentProblem::NotRecognised));
            }
            if bound_via.replace(DeviceBoundVia::Ui).is_some() {
                return Err(usage(flag, ArgumentProblem::Repeated));
            }
            continue;
        }
        // #398 DB-2: the salt, as text or from a variable of this process; one form, once.
        if flag == KEY_SALT_FLAG || flag == KEY_SALT_ENV_FLAG {
            if let Some((_, first)) = &key_salt {
                return Err(if *first == flag {
                    usage(flag, ArgumentProblem::Repeated)
                } else {
                    usage(KEY_SALT_ENV_FLAG, ArgumentProblem::Conflicting)
                });
            }
            let text = value
                .to_str()
                .ok_or_else(|| usage(flag, ArgumentProblem::NotUtf8))?;
            let salt = if flag == KEY_SALT_FLAG {
                KeySalt::new(text)?
            } else {
                KeySalt::from_environment(text, environment)?
            };
            key_salt = Some((salt, flag));
            continue;
        }
        // #398 DB-2: the device key, in place of the handle.
        if flag == DEVICE_KEY_FLAG {
            let text = value
                .to_str()
                .ok_or_else(|| usage(flag, ArgumentProblem::NotUtf8))?;
            if device_key.replace(text.to_owned()).is_some() {
                return Err(usage(flag, ArgumentProblem::Repeated));
            }
            continue;
        }
        let slot = if flag == "--root" {
            &mut root
        } else if flag == CONFIG_FLAG {
            &mut config
        } else {
            &mut state_root
        };
        if slot.replace(PathBuf::from(value)).is_some() {
            return Err(usage(flag, ArgumentProblem::Repeated));
        }
    }
    // #398 DB-2: `bind` names its device by its handle or by its key, never both; a salt goes
    // with the key.
    if action == BIND {
        match (&handle, &device_key) {
            (None, None) => return Err(usage("handle", ArgumentProblem::Required)),
            (Some(_), Some(_)) => {
                return Err(usage(DEVICE_KEY_FLAG, ArgumentProblem::Conflicting));
            }
            _ => {}
        }
        if let (Some((_, flag)), None) = (&key_salt, &device_key) {
            return Err(usage(flag, ArgumentProblem::Conflicting));
        }
    }
    // #398 DB-1: the state root `--state-root` names, or the candidate configuration, which names
    // its own; never both. #398 DB-2: a listing may name neither.
    let against = match (state_root, config) {
        (Some(_), Some(_)) => return Err(usage("--state-root", ArgumentProblem::Conflicting)),
        (Some(state_root), None) => Against::StateRoot(state_root),
        (None, Some(config)) => Against::Candidate(config),
        (None, None) if action == LIST => Against::Unnamed,
        (None, None) => return Err(usage("--state-root", ArgumentProblem::Required)),
    };
    if with_runtime && (key_salt.is_some() || matches!(against, Against::Candidate(_))) {
        return Err(usage(WITH_RUNTIME_FLAG, ArgumentProblem::Conflicting));
    }
    if binding_ticket && !with_runtime {
        return Err(usage(BINDING_TICKET_FLAG, ArgumentProblem::Conflicting));
    }
    if group_binding_ticket.is_some() && (!with_runtime || binding_ticket) {
        return Err(usage(
            GROUP_BINDING_TICKET_FLAG,
            ArgumentProblem::Conflicting,
        ));
    }
    Ok(Parsed {
        action,
        with_runtime,
        binding_ticket,
        group_binding_ticket,
        alias,
        handle,
        device_key,
        key_salt: key_salt.map(|(salt, _)| salt),
        against,
        root,
        bound_via,
    })
}

/// Runs `devices …` when the first argument names it; `None` leaves every other command to the
/// CLI. One result line (Workflow #378 A5): the answer with `device_list_reported` or
/// `device_binding_changed`, or `{outcome}` with the refusal and exit 1.
pub fn dispatch(arguments: &[OsString]) -> Option<cli_line::Exit> {
    dispatch_with(arguments, &run_adb)
}

/// The installed front's listing. The root the caller located, independent of any `--root`
/// supplied by a user, and its connection are used only for an explicit comparison.
pub(crate) fn dispatch_on(
    arguments: &[OsString],
    installed: Option<&Path>,
    connection: Connection<'_>,
) -> Option<cli_line::Exit> {
    dispatch_answer(
        arguments,
        &run_adb,
        &run_acib,
        &|name| std::env::var_os(name),
        None,
        None,
        installed.map(|root| (root, connection)),
    )
}

/// #398 DB-1: [`dispatch`] with `run` for its run of `adb devices -l` ([`run_adb`] in
/// [`dispatch`]; a test's own listing), so that a test reads what a command line binds.
pub fn dispatch_with(
    arguments: &[OsString],
    run: &dyn Fn(&Path, u16) -> AdbRun,
) -> Option<cli_line::Exit> {
    dispatch_in(arguments, run, &|name: &str| std::env::var_os(name))
}

/// #398 DB-2: [`dispatch_with`] in the environment `environment` (this process's own,
/// `std::env::var_os`, in [`dispatch_with`]), which `--key-salt-env` reads its variable from, so
/// that a test gives a variable without touching the environment of the process that runs it.
pub fn dispatch_in(
    arguments: &[OsString],
    run: &dyn Fn(&Path, u16) -> AdbRun,
    environment: &dyn Fn(&str) -> Option<OsString>,
) -> Option<cli_line::Exit> {
    dispatch_answer(arguments, run, &run_acib, environment, None, None, None)
}

/// Workflow #513 hot slice 6: what asks the Runtime that runs on the state root to take the private
/// binding file just written (`binding_apply::ask`), given the install root the command line names, if
/// any.
pub type AskRuntime<'a> = &'a dyn Fn(Option<&Path>) -> Asked;

/// Workflow #513 hot slice 6 (since 0.12.200; `contracts/device-binding.md`, "Choosing a device"):
/// [`dispatch`], a `bind` or an `unbind` against the state root then taken in use by the Runtime that
/// runs there, as `ask` asks it ([`LiveChange::settled`]). Every other command line answers as
/// [`dispatch`].
pub fn dispatch_live(arguments: &[OsString], ask: AskRuntime<'_>) -> Option<cli_line::Exit> {
    dispatch_live_in(
        arguments,
        &run_adb,
        &|name: &str| std::env::var_os(name),
        ask,
    )
}

/// Workflow #513 hot slice 6: [`dispatch_live`] with `run` and in `environment`, as [`dispatch_in`]
/// takes them, so that a test binds with its own listing and its own Runtime's answer.
pub fn dispatch_live_in(
    arguments: &[OsString],
    run: &dyn Fn(&Path, u16) -> AdbRun,
    environment: &dyn Fn(&str) -> Option<OsString>,
    ask: AskRuntime<'_>,
) -> Option<cli_line::Exit> {
    dispatch_answer(
        arguments,
        run,
        &run_acib,
        environment,
        None,
        Some(ask),
        None,
    )
}

/// Workflow #513 hot slice 6: a change of the private binding file of `state_root` the Runtime is asked
/// to take: the file as it was before (`None`: it was not there), and what asks.
struct LiveChange<'a> {
    change: WrittenBindings,
    ask: AskRuntime<'a>,
}

/// Workflow #513 hot slice 6: which private binding file is there once the Runtime was asked to take a
/// change of it.
#[derive(Debug, Clone, Copy)]
enum FileNow {
    /// The one the command wrote.
    New,
    /// The one of before, put back.
    Restored,
    /// Another hand's, which changed it meanwhile and which is left as it is.
    ChangedElsewhere,
}

impl FileNow {
    const fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Restored => "restored",
            Self::ChangedElsewhere => "changed_elsewhere",
        }
    }

    /// The line of a change that was not made, or of which nothing is known: `outcome` and the file there
    /// is now, exit 1, with `text` for the developer.
    fn refused(self, outcome: &Outcome, text: &str) -> cli_line::Exit {
        let mut members = Map::new();
        members.insert(BINDING_FILE_MEMBER.to_owned(), json!(self.as_str()));
        cli_line::finish(Some(members), outcome, true, Some(text))
    }
}

impl LiveChange<'_> {
    /// The line of the change `answer` tells of, written, once the Runtime was asked:
    ///
    /// - no Runtime runs there: `answer` and `code`, as before;
    /// - taken in use: `restart_required` false, `applied` true;
    /// - left to the next start: `restart_required` true, `applied` false, `not_applied` why;
    /// - refused while somebody has the phone, or because a start would refuse the file too: the file put
    ///   back and the refusal, exit 1 ([`Self::given_up`]);
    /// - no answer: the client's failure, exit 1; the file keeps the change.
    ///
    /// Each but the first says which file is there now ([`FileNow`]).
    fn settled(
        &self,
        root: Option<&Path>,
        mut answer: Map<String, Value>,
        code: ActingctlCode,
    ) -> cli_line::Exit {
        match (self.ask)(root) {
            Asked::NoRuntime => return cli_line::success(answer, &Outcome::new(code)),
            Asked::InEffect => {
                answer.insert(RESTART_REQUIRED_MEMBER.to_owned(), json!(false));
                answer.insert(APPLIED_MEMBER.to_owned(), json!(true));
            }
            Asked::AtNextStart(why) => {
                let detail = cli_line::detail().unwrap_or(Detail::Full);
                answer.insert(APPLIED_MEMBER.to_owned(), json!(false));
                answer.insert(
                    NOT_APPLIED_MEMBER.to_owned(),
                    cli_line::outcome_value(&why, detail),
                );
            }
            Asked::InUse(refused) => return self.given_up(refused, IN_USE_TEXTS),
            Asked::NoStartTakes(refused) => return self.given_up(refused, NO_START_TEXTS),
            Asked::Unknown(outcome) => return FileNow::New.refused(&outcome, UNKNOWN_TEXT),
        }
        answer.insert(BINDING_FILE_MEMBER.to_owned(), json!(FileNow::New.as_str()));
        cli_line::success(answer, &Outcome::new(code))
    }

    /// The line of a change the Runtime refused (`refused`) and that is not left to its next start: the
    /// file put back and the refusal, exit 1. A file another hand changed meanwhile is left as it is; one
    /// that cannot be put back is `device_bindings_write_failed`, the refusal beside it, and stays the one
    /// `written`. `texts`: the developer's line of the three, in that order.
    fn given_up(&self, refused: Outcome, texts: [&str; 3]) -> cli_line::Exit {
        let [restored, elsewhere, kept] = texts;
        match self.put_back() {
            Ok(true) => FileNow::Restored.refused(&refused, restored),
            Ok(false) => FileNow::ChangedElsewhere.refused(&refused, elsewhere),
            Err(failed) => {
                FileNow::New.refused(&failed.joined(CauseRelation::Related, refused), kept)
            }
        }
    }

    /// The private file as it was before the change, one that was not there as a file that binds
    /// nothing; `false`, and nothing written, when it is no longer the one the change wrote (`written`).
    fn put_back(&self) -> Result<bool, Outcome> {
        let WrittenBindings {
            writer,
            before,
            written,
        } = &self.change;
        let state_root = &writer.state_root;
        if binding_image(state_root)?.as_ref() != Some(written) {
            return Ok(false);
        }
        match before {
            Some(before) => replace(writer, Some(written), before)?,
            None => replace(
                writer,
                Some(written),
                &checked_bytes(&device_bindings_path(state_root), Vec::new())?,
            )?,
        }
        Ok(true)
    }
}

/// Workflow #479 F-2: [`dispatch_in`] with `acib` for its run of `acib devices` ([`run_acib`] in
/// [`dispatch_in`]; a test's scripted `acib`, which sees the call's arguments and environment).
pub fn dispatch_in_with_acib(
    arguments: &[OsString],
    run: &dyn Fn(&Path, u16) -> AdbRun,
    acib: &dyn Fn(&Path, &AcibCall) -> AcibRun,
    environment: &dyn Fn(&str) -> Option<OsString>,
) -> Option<cli_line::Exit> {
    dispatch_answer(arguments, run, acib, environment, None, None, None)
}

/// #398 DB-2 fix round 1: [`dispatch`] of the words the Lab's row `devices` gives where its place
/// located no state root (`core_ops::unlocated_words`): `located` is the place's refusal, which the
/// answer's `bindings_unread` carries as its cause, so that the real cause (a configuration that
/// cannot be read or names no state root) is not lost.
pub fn dispatch_unlocated(arguments: &[OsString], located: &Outcome) -> Option<cli_line::Exit> {
    dispatch_unlocated_with(arguments, located, &run_adb, &|name: &str| {
        std::env::var_os(name)
    })
}

/// #398 DB-2 fix round 1: [`dispatch_unlocated`] with `run` and in `environment`, as
/// [`dispatch_in`] takes them, so that a test lists with its own `adb devices -l`.
pub fn dispatch_unlocated_with(
    arguments: &[OsString],
    located: &Outcome,
    run: &dyn Fn(&Path, u16) -> AdbRun,
    environment: &dyn Fn(&str) -> Option<OsString>,
) -> Option<cli_line::Exit> {
    dispatch_answer(
        arguments,
        run,
        &run_acib,
        environment,
        Some(located),
        None,
        None,
    )
}

/// The answer of [`dispatch_in`] and [`dispatch_unlocated_with`]: `unlocated`, the refusal of a
/// place that located no state root, is the cause of a listing's `bindings_unread`. Workflow #479
/// F-2: `acib` runs `acib devices`. Workflow #513 hot slice 6: with `ask`, a change of the state root's
/// file is taken in use by the Runtime that runs there ([`dispatch_live`]).
fn dispatch_answer(
    arguments: &[OsString],
    run: &dyn Fn(&Path, u16) -> AdbRun,
    acib: &dyn Fn(&Path, &AcibCall) -> AcibRun,
    environment: &dyn Fn(&str) -> Option<OsString>,
    unlocated: Option<&Outcome>,
    ask: Option<AskRuntime<'_>>,
    installed: Option<(&Path, Connection<'_>)>,
) -> Option<cli_line::Exit> {
    if arguments.first()?.to_str()? != COMMAND {
        return None;
    }
    let parsed = match parse(&arguments[1..], environment) {
        Ok(parsed) => parsed,
        Err(outcome) => return Some(cli_line::failure(&outcome, Some(USAGE))),
    };
    let root = parsed.root.as_deref();
    if parsed.with_runtime {
        let (Some((located, connection)), Against::StateRoot(state_root), Some(root)) =
            (installed, &parsed.against, root)
        else {
            let unresolved = Outcome::new(ActingctlCode::InstallRootUnresolved);
            return Some(cli_line::refused(unlocated.unwrap_or(&unresolved), None));
        };
        return Some(
            match list_with_runtime(
                located,
                root,
                state_root,
                connection,
                run,
                acib,
                match parsed.group_binding_ticket.as_deref() {
                    Some(group) => ReadFor::GroupTicket(group),
                    None if parsed.binding_ticket => ReadFor::Ticket,
                    None => ReadFor::Comparison,
                },
            ) {
                Ok(answer) => {
                    cli_line::success(answer, &Outcome::new(ActingctlCode::DeviceListReported))
                }
                Err(outcome) => cli_line::refused(&outcome, None),
            },
        );
    }
    let program = std::env::current_exe().and_then(fs::canonicalize).ok();
    let answer = match (parsed.action, parsed.alias.as_deref()) {
        (BIND, Some(alias)) => {
            // #398 DB-2: by the handle, or by the device key under the caller's salt.
            let chosen = match (parsed.handle.as_deref(), parsed.device_key.as_deref()) {
                (Some(handle), _) => Chosen::Handle(handle),
                (None, Some(device_key)) => Chosen::Key {
                    device_key,
                    salt: parsed.key_salt.as_ref(),
                },
                (None, None) => {
                    return Some(cli_line::failure(
                        &cli_line::usage_invalid(Some("handle"), ArgumentProblem::Required),
                        Some(USAGE),
                    ));
                }
            };
            let request = Request {
                alias,
                chosen,
                via: parsed.bound_via.unwrap_or(DeviceBoundVia::Cli),
            };
            bind_against(
                &parsed.against,
                root,
                program.as_deref(),
                &request,
                run,
                acib,
            )
            .map(|(answer, write)| (answer, ActingctlCode::DeviceBindingChanged, Some(write)))
        }
        (UNBIND, Some(alias)) => match &parsed.against {
            Against::StateRoot(state_root) => unbind_held(state_root, root, alias)
                .map(|(answer, write)| (answer, ActingctlCode::DeviceBindingChanged, write)),
            // `--config` is `bind`'s and `list`'s alone (`flags_of`): `unbind` refuses it as
            // unknown, and a state root is required.
            Against::Candidate(_) => Err(cli_line::usage_invalid(
                Some(CONFIG_FLAG),
                ArgumentProblem::Unknown,
            )),
            Against::Unnamed => Err(cli_line::usage_invalid(
                Some("--state-root"),
                ArgumentProblem::Required,
            )),
        },
        _ => {
            let request = ListRequest {
                against: &parsed.against,
                root,
                key_salt: parsed.key_salt.as_ref(),
                unlocated,
            };
            list_with_acib(&request, program.as_deref(), run, acib)
                .map(|answer| (answer, ActingctlCode::DeviceListReported, None))
        }
    };
    Some(match answer {
        Ok((answer, code, written)) => {
            let members = cli_line::members(answer, COMMAND);
            // An unbind that found no binding wrote nothing the Runtime could take.
            match (parsed.against, ask, written) {
                (Against::StateRoot(_), Some(ask), Some(change)) => {
                    LiveChange { change, ask }.settled(root, members, code)
                }
                _ => cli_line::success(members, &Outcome::new(code)),
            }
        }
        Err(outcome) => {
            let together = outcome
                .value("device_binding_problem")
                .and_then(Value::as_str)
                == Some(DeviceBindingProblem::GroupMemberUnbound.as_str());
            cli_line::failure(&outcome, together.then_some(TOGETHER_TEXT))
        }
    })
}

// Test-only: Workflow #398 RD-1c, model-398 v1.1 §12 rows RD-1c-T1, T2, T3 and T5, with a fake
// `adb devices -l` (neutral serials, a hand-written listing) and no device.
#[cfg(test)]
mod tests {
    use super::*;
    use actingcommand_contract::outcome::Category;
    use tempfile::TempDir;

    const PHONE: &str = "node.phone";
    const SECOND_PHONE: &str = "node.phone-b";
    const EMULATOR: &str = "node.emulator";
    // A handset on USB, a loopback emulator and a handset that has not allowed debugging yet.
    const LISTING: &str = "List of devices attached\n\
        TESTSERIAL0001         device usb:1-1 product:neutral model:Neutral_Phone device:neutral transport_id:7\n\
        127.0.0.1:5555         device product:neutral_emu model:Neutral_Emulator device:neutral transport_id:3\n\
        TESTSERIAL0002         unauthorized usb:1-2 transport_id:8\n\n";

    // An install root without slots whose configuration has two handsets and an emulator, and
    // an empty state root.
    fn roots() -> (TempDir, TempDir) {
        let install = TempDir::new().expect("install root");
        fs::write(
            install.path().join("actingd.config.json"),
            json!({
                "instances": [
                    {"alias": PHONE, "device": {"kind": "handset", "transport": "usb"}},
                    {"alias": SECOND_PHONE, "device": {"kind": "handset"}},
                    {"alias": EMULATOR, "port": 5555},
                ],
            })
            .to_string(),
        )
        .expect("write the configuration");
        (install, TempDir::new().expect("state root"))
    }

    fn listed(_: &Path, _: u16) -> AdbRun {
        AdbRun::Printed(LISTING.to_owned())
    }

    fn request<'a>(alias: &'a str, handle: &'a str) -> Bind<'a> {
        Bind {
            alias,
            handle,
            via: DeviceBoundVia::Cli,
        }
    }

    // T1: one row per listed device with its handle, transport, state, model and bound aliases
    // (Workflow #479 G1: a list), a loopback endpoint for the emulator, and no serial anywhere in
    // the answer.
    #[test]
    fn rd1c_t1_list_answers_each_device_by_handle_and_never_its_serial() {
        use actingcommand_contract::{
            ExecutionBackendProvenance, IdentifierIssuer, RuntimeInstanceStatus,
        };

        let (install, state) = roots();
        bind(
            state.path(),
            Some(install.path()),
            &request(PHONE, "usb:7"),
            &listed,
        )
        .expect("bind the phone");
        let answer = list(state.path(), Some(install.path()), &listed).expect("the list");
        // The ordinary listing keeps its old tolerance: no heading and a stray incomplete
        // row leave exactly the same answer. Such output cannot support a comparison.
        let partial = format!(
            "{}TESTSERIAL0003\n",
            LISTING.split_once('\n').expect("heading").1
        );
        assert_eq!(
            list(state.path(), Some(install.path()), &|_, _| AdbRun::Printed(
                partial.clone()
            ))
            .expect("the ordinary listing"),
            answer
        );
        assert_eq!(
            answer,
            json!({"devices": [
                {"handle": "usb:7", "transport": "usb", "state": "device", "model": "Neutral_Phone", "bound_aliases": [PHONE]},
                {"handle": "tcp:3", "transport": "tcp", "state": "device", "model": "Neutral_Emulator", "endpoint": "127.0.0.1:5555"},
                {"handle": "usb:8", "transport": "usb", "state": "unauthorized"},
            ]})
        );
        let text = answer.to_string();
        assert!(
            !text.contains("TESTSERIAL0001") && !text.contains("TESTSERIAL0002"),
            "{text}"
        );

        // Compare a group, an iOS phone not on USB and a handset with no phone at all.
        let issuer = IdentifierIssuer::new().expect("issuer");
        let epoch = *issuer.mint_owner_epoch().expect("owner").transport();
        let keyer = Keyer::new(b"neutral-list-domain").expect("installation keyer");
        let key = keyer
            .device_key("TESTSERIAL0001")
            .expect("the listed phone");
        let ios = keyer.device_key("neutral-ios").expect("the iOS key");
        let mut configured = Vec::new();
        let mut instances = Vec::new();
        let mut phones = Vec::new();
        for alias in [PHONE, SECOND_PHONE, "node.tablet", "node.unbound"] {
            let id = *issuer.mint_instance_id().expect("id").transport();
            let (system, group, device_key) = match alias {
                "node.tablet" => (DeviceSystem::Ios, None, Some(ios.clone())),
                "node.unbound" => (DeviceSystem::Android, None, None),
                _ => (
                    DeviceSystem::Android,
                    Some("neutral.group".to_owned()),
                    Some(key.clone()),
                ),
            };
            instances.push(
                RuntimeInstanceStatus::new(alias, id, false, 0, false, false, false)
                    .expect("instance")
                    .with_backend_metadata(ExecutionBackendProvenance::PhysicalDevice, None),
            );
            configured.push(json!({
                "alias": alias, "instance_id": id, "device_group": group,
                "device": {"kind": "handset", "system": system}
            }));
            phones.push(RuntimeHandsetBinding {
                instance_alias: alias.to_owned(),
                instance_id: id,
                system,
                device_group: group,
                device_key,
            });
        }
        let mut document = json!({"instances": configured});
        let bytes = checked_bytes(
            &device_bindings_path(state.path()),
            vec![
                DeviceBinding::new(SECOND_PHONE, "TESTSERIAL0001", 1, DeviceBoundVia::Cli),
                DeviceBinding::new(PHONE, "TESTSERIAL0001", 1, DeviceBoundVia::Cli),
                DeviceBinding::ios("node.tablet", &ios, 1, DeviceBoundVia::Cli),
            ],
        )
        .expect("bindings");
        let saved = parse_device_bindings(&bytes).expect("the file");
        let devices = rows(&parse_listing(LISTING), Some(&saved), Some(&keyer)).expect("rows");
        let status = RuntimeControlPlaneStatus::new(epoch, instances).expect("status");
        let compare = |status: &RuntimeControlPlaneStatus, config: &Value| {
            compare_bindings(status, config, &saved, true, &keyer, &devices)
        };
        assert_eq!(
            compare(&status, &document),
            Err(BindingProblem::MissingHandsetBindings)
        );
        let matched = status
            .clone()
            .with_handset_bindings(phones.clone())
            .expect("bound group");
        let read = compare(&matched, &document).expect("same bindings");
        assert_eq!(read["state"], "matched");
        assert_eq!(read["owner_epoch"], json!(epoch));
        assert_eq!(
            read["usb"][0]["effective_aliases"],
            json!([PHONE, SECOND_PHONE])
        );
        assert_eq!(read["instances"][2]["effective_usb"], "not_listed");
        assert_eq!(read["instances"][2]["file_device_key"], ios);
        assert_eq!(read["instances"][3]["effective_usb"], "unbound");
        assert!(read["instances"][3]["effective_device_key"].is_null());

        // Condition the existing listing on its exact file, registration and selection. An
        // authorized second Android phone can be chosen without changing any other row.
        let writer = binding_writer(state.path()).expect("installer's guard");
        fs::write(writer.live(), &bytes).expect("the compared file");
        let hash = actingcommand_runtime_config::sha256_text(document.to_string().as_bytes());
        let selection = actingcommand_contract::ConfigSelection {
            config_sha256: hash.clone(),
            defaults_sha256: actingcommand_runtime_config::shipped_defaults_sha256(),
            config_generation: None,
        }
        .to_fact_record(42, actingcommand_contract::OriginModule::Runtime);
        let proof = || BindingProof {
            status: matched.clone(),
            view: read.clone(),
            hash: hash.clone(),
            file: Some(bytes.clone()),
            manifest: json!({}),
            selection: BindingSelection {
                record: selection.clone(),
                version: 9_007_199_254_740_992,
                overrides: None,
            },
        };
        let input = |enumerate| {
            let discovery = if enumerate {
                let android = parse_listing(&LISTING.replace("unauthorized", "device"));
                let devices = rows(&android, Some(&saved), Some(&keyer)).expect("both phones");
                Discovered {
                    android,
                    devices,
                    unlisted: None,
                }
            } else {
                Discovered::default()
            };
            BindingRead {
                discovery,
                proof: Ok(proof()),
                bindings: saved.clone(),
                keyer: Keyer::new(b"neutral-list-domain").expect("installation keyer"),
            }
        };
        let ticket_for = |proof: &BindingProof, devices: &[Value]| {
            guarded::ticket(install.path(), state.path(), proof, devices).expect("ticket")
        };
        let mut both = input(true).discovery.devices;
        let ticket = ticket_for(&proof(), &both);
        assert!(binding_ticket_valid(&ticket));
        assert!(!binding_ticket_valid(&format!("{ticket}:")));
        assert!(!ticket.contains("TESTSERIAL") && !ticket.contains(&key));
        both[0]["handle"] = json!("usb:100");
        both.reverse();
        assert_eq!(ticket_for(&proof(), &both), ticket);
        let mut later = proof();
        later.selection.version += 1;
        assert_ne!(ticket_for(&later, &both), ticket);
        let mut same = input(true);
        same.discovery.devices.extend(ios_device_rows(
            &[IosListed {
                connection: USB.to_owned(),
                device_key: Some(ios.clone()),
                binding_key: Some(ios.clone()),
            }],
            Some(&saved),
        ));
        let same_ticket = ticket_for(&proof(), &same.discovery.devices);
        let unchanged = guarded::prepare(
            &writer,
            install.path(),
            same,
            "node.tablet",
            &same_ticket,
            &HandsetBindingTarget::Bind {
                device_key: ios.clone(),
            },
            23,
        )
        .expect("already on that phone");
        assert!(unchanged.staged.part.is_none() && unchanged.expected.is_none());
        let chosen = HandsetBindingTarget::Bind {
            device_key: keyer.device_key("TESTSERIAL0002").expect("other phone"),
        };
        let attempt = |alias: &str, expect: &str, target: &HandsetBindingTarget| {
            guarded::prepare(
                &writer,
                install.path(),
                input(target.device_key().is_some()),
                alias,
                expect,
                target,
                23,
            )
        };
        assert!(attempt(PHONE, &ticket, &chosen).is_err(), "a group");
        assert!(
            attempt("node.tablet", &ticket, &chosen).is_err(),
            "different system"
        );
        assert!(
            attempt(
                "node.unbound",
                &ticket,
                &HandsetBindingTarget::Bind {
                    device_key: key.clone()
                }
            )
            .is_err(),
            "occupied"
        );
        assert!(
            attempt("node.unbound", &ticket_for(&proof(), &devices), &chosen).is_err(),
            "USB state changed"
        );
        let prepared = attempt("node.unbound", &ticket, &chosen).expect("first bind");
        let expected = prepared.expected.expect("dry run");
        assert_eq!(expected.stage_ms, Some(23));
        assert_eq!(expected.previous_file, writer.version().expect("original"));
        let staged = fs::read(prepared.staged.part.expect("part")).expect("read part");
        assert_eq!(binding_digest(&staged), expected.candidate_sha256);
        let staged = parse_device_bindings(&staged).expect("new file");
        assert!(saved.iter().eq(staged.iter().take(3)));
        assert_eq!(
            staged.get("node.unbound").and_then(DeviceBinding::serial),
            Some("TESTSERIAL0002")
        );
        let removed = attempt("node.tablet", &ticket, &HandsetBindingTarget::Unbind)
            .expect("release the unlisted phone without discovery");
        assert_eq!(removed.expected.expect("dry run").stage_ms, Some(24));
        let removed = fs::read(removed.staged.part.expect("part")).expect("read part");
        assert!(
            parse_device_bindings(&removed)
                .expect("unbound")
                .iter()
                .eq(saved.iter().take(2))
        );

        // A named group confirms every id in alias order even though its private rows
        // happen to be in the opposite order. One part must retain both original slots.
        let group = "neutral.group";
        let issue = |proof: &BindingProof, listing: &[Value], name: &str| {
            guarded::group_ticket(install.path(), state.path(), proof, listing, name)
        };
        let (whole, shown) = issue(&proof(), &both, group).expect("complete phone group");
        assert!(group_binding_ticket_valid(&whole) && !binding_ticket_valid(&whole));
        assert!(!group_binding_ticket_valid(&ticket));
        assert_eq!(shown["device_group"], group);
        assert_eq!(shown["device_key"], key);
        assert_eq!(
            shown["members"],
            json!([
                {"instance_alias": PHONE, "instance_id": phones[0].instance_id},
                {"instance_alias": SECOND_PHONE, "instance_id": phones[1].instance_id}
            ])
        );
        assert!(
            issue(&proof(), &both, PHONE).is_err(),
            "an alias is not a group"
        );
        assert_ne!(issue(&later, &both, group).expect("later").0, whole);
        let mut mixed = document.clone();
        mixed["instances"][3]["device_group"] = json!(group);
        mixed["instances"][3]["device"]["kind"] = json!("emulator");
        assert_eq!(
            guarded::check_group_declarations(&mixed, &matched),
            Err(BindingProblem::GroupSourceInvalid)
        );
        let [a, b] = [phones[0].instance_id, phones[1].instance_id];
        let to = chosen.device_key().expect("target");
        let move_group = |members: &[InstanceId], shown: &str, device_key: &str| {
            guarded::prepare_group(
                &writer,
                install.path(),
                input(true),
                &GroupBinding {
                    device_group: group,
                    members,
                    ticket: shown,
                    device_key,
                },
                30,
            )
        };
        for wrong in [
            vec![a],
            vec![a, a],
            vec![b, a],
            vec![a, b, phones[2].instance_id],
        ] {
            assert!(move_group(&wrong, &whole, to).is_err());
        }
        assert!(move_group(&[a, b], &ticket, to).is_err(), "single ticket");
        assert!(move_group(&[a, b], &whole, &key).is_err(), "same phone");
        assert!(move_group(&[a, b], &whole, &ios).is_err(), "other system");
        let old_usb = issue(&proof(), &devices, group).expect("earlier listing").0;
        assert!(
            move_group(&[a, b], &old_usb, to).is_err(),
            "target was not usable"
        );
        let moved = move_group(&[a, b], &whole, to).expect("all applications together");
        assert!(moved.expected.matches_registry(&phones));
        let part = fs::read(moved.staged.part.expect("one part")).expect("group part");
        assert_eq!(binding_digest(&part), moved.expected.candidate_sha256);
        assert!(
            parse_device_bindings(&part)
                .expect("group rows")
                .iter()
                .eq([
                    DeviceBinding::new(SECOND_PHONE, "TESTSERIAL0002", 30, DeviceBoundVia::Cli),
                    DeviceBinding::new(PHONE, "TESTSERIAL0002", 30, DeviceBoundVia::Cli),
                    saved.get("node.tablet").expect("unrelated").clone(),
                ]
                .iter())
        );

        // One explicitly named iOS member is a whole group too. Its original phone need
        // not be listed; only the selected replacement needs to be present on USB.
        let solo = "neutral.solo";
        let mut single = input(true);
        let next = keyer.device_key("neutral-next-ios").expect("another phone");
        single.discovery.devices.extend(ios_device_rows(
            &[IosListed {
                connection: USB.to_owned(),
                device_key: Some(next.clone()),
                binding_key: Some(next.clone()),
            }],
            Some(&saved),
        ));
        let mut roster = phones.clone();
        roster[2].device_group = Some(solo.to_owned());
        let mut declared = document.clone();
        declared["instances"][2]["device_group"] = json!(solo);
        let observed = single.proof.as_mut().expect("observation");
        observed.status = matched
            .clone()
            .with_handset_bindings(roster)
            .expect("named singleton");
        observed.hash = actingcommand_runtime_config::sha256_text(declared.to_string().as_bytes());
        observed.selection.record = actingcommand_contract::ConfigSelection {
            config_sha256: observed.hash.clone(),
            defaults_sha256: actingcommand_runtime_config::shipped_defaults_sha256(),
            config_generation: None,
        }
        .to_fact_record(43, actingcommand_contract::OriginModule::Runtime);
        observed.view = compare_bindings(
            &observed.status,
            &declared,
            &saved,
            true,
            &keyer,
            &single.discovery.devices,
        )
        .expect("the iOS binding matches");
        let (confirmed, summary) =
            issue(observed, &single.discovery.devices, solo).expect("singleton");
        assert_eq!(summary["members"].as_array().expect("members").len(), 1);
        let switched = guarded::prepare_group(
            &writer,
            install.path(),
            single,
            &GroupBinding {
                device_group: solo,
                members: &[phones[2].instance_id],
                ticket: &confirmed,
                device_key: &next,
            },
            31,
        )
        .expect("one named member");
        let part = fs::read(switched.staged.part.expect("singleton part")).expect("part");
        let switched = parse_device_bindings(&part).expect("iOS rows");
        assert!(switched.iter().take(2).eq(saved.iter().take(2)));
        assert_eq!(
            switched
                .get("node.tablet")
                .and_then(DeviceBinding::device_key),
            Some(next.as_str())
        );
        assert!(fs::read(writer.live()).expect("unchanged live") == bytes);
        let mut elsewhere = bytes.clone();
        elsewhere.push(b'\n');
        fs::write(writer.live(), &elsewhere).expect("another hand's edit");
        assert!(attempt("node.unbound", &ticket, &chosen).is_err());
        assert!(move_group(&[a, b], &whole, to).is_err());
        assert!(fs::read(writer.live()).expect("foreign edit") == elsewhere);
        drop(writer);

        let old = keyer.device_key("neutral-previous").expect("offline phone");
        for phone in &mut phones[..2] {
            phone.device_key = Some(old.clone());
        }
        let live = status.with_handset_bindings(phones).expect("old group");
        let read = compare(&live, &document).expect("file differs");
        assert_eq!(read["state"], "different");
        assert_eq!(read["instances"][0]["effective_device_key"], old);
        assert_eq!(read["instances"][1]["file_device_key"], key);
        assert_eq!(read["usb"][0]["effective_aliases"], json!([]));
        assert_eq!(read["usb"][0]["file_aliases"], json!([PHONE, SECOND_PHONE]));
        assert!(!read.to_string().contains("TESTSERIAL"));
        let absent = compare_bindings(
            &live,
            &document,
            &DeviceBindings::default(),
            false,
            &keyer,
            &[],
        )
        .expect("confirmed absence");
        assert_eq!(absent["file_state"], "absent");
        assert_eq!(absent["state"], "different");
        // At a first install the same confirmed absence agrees with a registered, unbound phone.
        let empty = RuntimeControlPlaneStatus::new(epoch, vec![matched.instances()[3].clone()])
            .expect("one application")
            .with_handset_bindings(vec![matched.handset_bindings().unwrap()[3].clone()])
            .expect("unbound handset");
        let first = compare_bindings(
            &empty,
            &json!({"instances": [document["instances"][3]]}),
            &DeviceBindings::default(),
            false,
            &keyer,
            &[],
        )
        .expect("no file and no binding");
        assert_eq!(first["file_state"], "absent");
        assert_eq!(first["state"], "matched");
        let missing = BindingProof {
            view: first,
            status: empty,
            file: None,
            ..proof()
        };
        let absent_ticket = ticket_for(&missing, &[]);
        let present = BindingProof {
            file: Some(
                checked_bytes(&device_bindings_path(state.path()), vec![]).expect("empty file"),
            ),
            ..missing
        };
        assert_ne!(ticket_for(&present, &[]), absent_ticket);
        document["instances"][0]["instance_id"] = document["instances"][1]["instance_id"].clone();
        assert_eq!(
            compare(&matched, &document),
            Err(BindingProblem::InstanceRegistryMismatch)
        );
    }

    // T2: binding writes the device's serial for the alias into the private file, with the
    // channel; the answer is the alias, the handle, the model and restart_required, no serial.
    #[test]
    fn rd1c_t2_bind_writes_the_serial_for_the_alias_and_answers_without_it() {
        let (install, state) = roots();
        let answer = bind(
            state.path(),
            Some(install.path()),
            &request(PHONE, "usb:7"),
            &listed,
        )
        .expect("bind the phone");
        assert_eq!(
            answer,
            json!({"alias": PHONE, "handle": "usb:7", "model": "Neutral_Phone", "restart_required": true})
        );
        let bindings = read_device_bindings(state.path()).expect("the private file");
        let binding = bindings.get(PHONE).expect("the phone's binding");
        assert_eq!(
            (binding.serial(), binding.bound_via),
            (Some("TESTSERIAL0001"), DeviceBoundVia::Cli)
        );
        assert!(binding.bound_at_unix_ms > 0);
        #[cfg(windows)]
        {
            // The first bind left no permanent lock. A file we did not create must
            // prevent another write, retain its bytes and leave the binding readable.
            let path = private_folder(state.path()).join(BINDING_WRITER_FILE);
            fs::File::create_new(&path)
                .expect("the writer released its name")
                .write_all(b"already here")
                .expect("unrelated content");
            let blocked = unbind(state.path(), Some(install.path()), PHONE)
                .expect_err("never reuse an existing name");
            assert!(blocked.is(ActingctlCode::DeviceBindingsWriteFailed));
            let [cause] = blocked.causes() else {
                panic!("the original lock failure: {blocked}");
            };
            assert!(cause.outcome().is(ContractCode::ForeignOsError));
            assert_eq!(
                cause.outcome().value("io_op"),
                Some(&json!(IoOp::Lock.as_str()))
            );
            assert!(cause.outcome().value("os_error").is_some());
            assert_eq!(
                fs::read(&path).expect("still there").as_slice(),
                b"already here"
            );
            assert_eq!(
                read_device_bindings(state.path()).expect("readable"),
                bindings
            );
        }
    }

    // T3: an unlisted handle is device_handle_unknown, an alias that is no handset
    // device_kind_unsupported, one the configuration does not have instance_unknown, a device
    // already bound to another alias device_bindings_invalid (duplicate_serial), and adb that
    // fails device_list_failed with adb's text, the bound serial replaced by its label. No
    // refusal names a serial, and none writes the file.
    #[test]
    fn rd1c_t3_each_refusal_carries_its_code_and_names_no_serial() {
        let (install, state) = roots();
        let root = Some(install.path());
        bind(state.path(), root, &request(PHONE, "usb:7"), &listed).expect("bind the phone");
        let refused = |request: &Bind<'_>, run: &dyn Fn(&Path, u16) -> AdbRun| {
            bind(state.path(), root, request, run).expect_err("a refusal")
        };
        let unknown_handle = refused(&request(PHONE, "usb:99"), &listed);
        assert!(
            unknown_handle.is(ActingctlCode::DeviceHandleUnknown)
                && unknown_handle.value("handle") == Some(&json!("usb:99")),
            "{unknown_handle}"
        );
        let not_handset = refused(&request(EMULATOR, "tcp:3"), &listed);
        assert!(
            not_handset.is(ActingctlCode::DeviceKindUnsupported)
                && not_handset.value("alias") == Some(&json!(EMULATOR)),
            "{not_handset}"
        );
        let unknown_alias = refused(&request("node.unknown", "usb:7"), &listed);
        assert!(
            unknown_alias.is(RuntimeErrorCode::InstanceUnknown),
            "{unknown_alias}"
        );
        let twice = refused(&request(SECOND_PHONE, "usb:7"), &listed);
        assert!(
            twice.is(ActingctlCode::DeviceBindingsInvalid)
                && twice.value("device_binding_problem") == Some(&json!("duplicate_serial")),
            "{twice}"
        );
        let failing = |_: &Path, _: u16| AdbRun::Failed {
            exit_code: Some(1),
            stderr: "error: device 'TESTSERIAL0001' not found\n".to_owned(),
        };
        let adb_failed = refused(&request(PHONE, "usb:7"), &failing);
        assert!(
            adb_failed.is(ActingctlCode::DeviceListFailed)
                && adb_failed.category() == Category::Error,
            "{adb_failed}"
        );
        let envelope = serde_json::to_string(&adb_failed.envelope(Detail::Full))
            .expect("an envelope serialises");
        assert!(
            !envelope.contains("TESTSERIAL0001")
                && envelope.contains("[device:handset:node.phone]"),
            "{envelope}"
        );
        for refusal in [
            &unknown_handle,
            &not_handset,
            &unknown_alias,
            &twice,
            &adb_failed,
        ] {
            let text = format!("{refusal}");
            assert!(!text.contains("TESTSERIAL"), "{text}");
        }

        // A comparison cannot borrow another install or state, or send a new member to an
        // older Runtime. The user's one listing is still useful where the comparison is not.
        let installed = install.path();
        let config = installed.join("actingd.config.json");
        let mut document = configuration_document(&config).expect("configuration");
        document["state_root"] = json!(state.path());
        document[SECRET_MEMBER] = json!("neutral-secret-key");
        fs::write(&config, document.to_string()).expect("installed configuration");
        {
            // Same directory through a different spelling, and through the pre-install
            // candidate path. Holding one guard must reject both, but still allow reads.
            let writer = binding_writer(state.path()).expect("binding writer");
            let other = private_folder(state.path()).join("..");
            assert!(same_place(state.path(), &other));
            assert!(binding_writer(&other).is_err());
            let original = binding_image(state.path()).expect("file").expect("bound");
            let blocked =
                bind_candidate_from(&config, root, None, &request(PHONE, "usb:7"), &listed)
                    .expect_err("candidate writer blocked");
            assert!(blocked.is(ActingctlCode::DeviceBindingsWriteFailed));
            assert!(unbind(&other, root, PHONE).is_err());
            assert_eq!(
                binding_image(state.path()).expect("readable"),
                Some(original.clone())
            );
            let version = binding_digest(&original);
            let kept = writer.live().with_extension("json.prev-1");
            assert!(writer.backup(&kept, &binding_digest(b"another")).is_err());
            let conflict = writer
                .backup_group(&kept, &binding_digest(b"another"))
                .expect_err("group backup must retain its own refusal");
            assert_eq!(
                conflict.value("operation"),
                Some(&json!("install_instance_group_binding"))
            );
            assert!(!kept.exists());
            writer.backup(&kept, &version).expect("same version");
            assert!(writer.backup(&kept, &version).is_err());
            assert!(fs::read(&kept).expect("kept") == original);
            // The same guard must allow the writer's own rename and put-back
            // without admitting another writer against the new file in between.
            let empty = checked_bytes(&writer.live(), Vec::new()).expect("empty bindings");
            replace(&writer, Some(&original), &empty).expect("replace under the guard");
            assert!(binding_writer(&other).is_err());
            assert!(binding_image(&other).expect("new file").as_deref() == Some(empty.as_slice()));
            replace(&writer, Some(&empty), &original).expect("put back under the guard");
            assert!(binding_image(&other).expect("original file") == Some(original));
        }
        drop(binding_writer(state.path()).expect("the guard releases"));
        let manifest = runtime_facts::manifest_of(installed);
        fs::create_dir_all(manifest.parent().expect("folder")).expect("runtime folder");
        // The capability of a replacement executable cannot be used for an older one.
        let image = manifest.with_file_name(DAEMON);
        let payload = b"neutral program";
        fs::write(&image, payload).expect("stand-in");
        let size = payload.len() as u64;
        let files = json!({"files": [{
            "path": DAEMON, "size_bytes": size, "sha256": binding_digest(payload)
        }]});
        assert_eq!(check_binding_program(&image, size, &files), Ok(()));
        fs::write(&image, b"another program").expect("same size, different image");
        assert_eq!(
            check_binding_program(&image, size, &files),
            Err(BindingProblem::RuntimeImageMismatch)
        );
        assert!(binding_file(&image, UNIX_EPOCH).is_err(), "a later file");
        let calls = std::cell::Cell::new(0);
        let read = |root: &Path, state_root: &Path, output: &str| {
            list_with_runtime(
                installed,
                root,
                state_root,
                Connection::per_call(),
                &|_, _| {
                    calls.set(calls.get() + 1);
                    AdbRun::Printed(output.to_owned())
                },
                &|_, _| panic!("no iOS handset"),
                ReadFor::Comparison,
            )
        };
        assert!(read(state.path(), state.path(), LISTING).is_err());
        assert!(read(installed, installed, LISTING).is_err());
        assert_eq!(calls.get(), 0);
        for (range, why) in [
            (json!([18, 49]), "runtime_operation_unsupported"),
            (json!([51, 51]), "runtime_operation_unsupported"),
            (json!([null, 50]), "runtime_operation_unsupported"),
            (json!([18, 50]), "runtime_info_unavailable"),
        ] {
            fs::write(
                &manifest,
                json!({"interfaces": {
                    "schema_version": "actingcommand.component-interfaces.v1",
                    "speaks": {"runtime-client": range}
                }})
                .to_string(),
            )
            .expect("manifest");
            let count = calls.get();
            let answer = read(installed, state.path(), LISTING).expect("the ordinary listing");
            assert_eq!(calls.get(), count + 1);
            assert_eq!(
                answer["runtime_bindings"],
                json!({"state": "unavailable", "why": why})
            );
            assert_eq!(answer["devices"][0]["bound_aliases"], json!([PHONE]));
            assert!(!json!(answer).to_string().contains("TESTSERIAL"));
        }
        for (text, count) in [
            ("List of devices attached\n", 0),
            ("List of devices attached\r\n\r\n", 0),
            (
                "* daemon not running; starting now at tcp:5037\r\n* daemon started successfully\r\nList of devices attached\r\nTESTSERIAL0001\tdevice\r\n\r\n",
                1,
            ),
            (
                "List of devices attached\nTESTSERIAL0002 offline\nTESTSERIAL0003 no permissions\n",
                2,
            ),
        ] {
            let answer = read(installed, state.path(), text).expect("complete listing");
            assert_eq!(answer["devices"].as_array().expect("rows").len(), count);
        }
        // The last manifest admits the comparison but not a binding ticket. No Runtime
        // discovery or new request may be attempted for that ticket.
        let refused = list_with_runtime(
            installed,
            installed,
            state.path(),
            Connection::per_call(),
            &listed,
            &|_, _| panic!("no iOS handset"),
            ReadFor::Ticket,
        )
        .expect("listing with unsupported ticket");
        assert_eq!(
            refused["runtime_bindings"],
            json!({"state": "unavailable", "why": "runtime_operation_unsupported"})
        );
        fs::write(
            &manifest,
            json!({"interfaces": {
                "schema_version": "actingcommand.component-interfaces.v1",
                "speaks": {"runtime-client": [18, 51]}
            }})
            .to_string(),
        )
        .expect("only the ungrouped operation");
        let group = list_with_runtime(
            installed,
            installed,
            state.path(),
            Connection::per_call(),
            &listed,
            &|_, _| panic!("no iOS handset"),
            ReadFor::GroupTicket("neutral.group"),
        )
        .expect("listing without a group ticket");
        assert_eq!(group["runtime_bindings"], refused["runtime_bindings"]);
        let lossy = String::from_utf8_lossy(b"List of devices attached\nTESTSERIAL\xff device\n");
        for text in [
            "",
            "* daemon started successfully\n",
            "TESTSERIAL0001 device\n",
            "List of devices\n",
            "List of devices attached\nList of devices attached\n",
            "List of devices attached\nTESTSERIAL0001 device",
            "List of devices attached\nTESTSERIAL0001 device\nTESTSERIAL0002\n",
            "List of devices attached\nTESTSERIAL0001 transport_id:7\n",
            lossy.as_ref(),
        ] {
            let before = calls.get();
            let failure = read(installed, state.path(), text).expect_err("an incomplete listing");
            assert_eq!(calls.get(), before + 1);
            assert!(failure.is(ActingctlCode::DeviceListFailed));
            assert!(failure.value("adb_path").is_some());
            assert!(failure.causes().is_empty());
            let line = cli_line::outcome_value(&failure, Detail::Full).to_string();
            assert!(!line.contains("TESTSERIAL") && !line.contains("List of devices"));
        }
        let bindings = read_device_bindings(state.path()).expect("the private file");
        assert_eq!(
            bindings
                .iter()
                .map(|binding| binding.alias.as_str())
                .collect::<Vec<_>>(),
            [PHONE]
        );
    }

    // T5: unbinding removes the alias's binding, which the Runtime's reader no longer finds (a
    // start then registers the handset unbound, RD-1b-T4), and keeps the others; an alias
    // without a binding answers unbound false and writes nothing.
    #[test]
    fn rd1c_t5_unbind_removes_the_binding_the_runtime_reads_and_keeps_the_others() {
        let (install, state) = roots();
        let root = Some(install.path());
        bind(state.path(), root, &request(PHONE, "usb:7"), &listed).expect("bind the phone");
        let second = |_: &Path, _: u16| {
            AdbRun::Printed(
                "List of devices attached\nTESTSERIAL0002 device usb:1-2 model:Neutral_Phone_B transport_id:9\n"
                    .to_owned(),
            )
        };
        bind(state.path(), root, &request(SECOND_PHONE, "usb:9"), &second)
            .expect("bind the second phone");
        assert_eq!(
            unbind(state.path(), root, PHONE).expect("unbind the phone"),
            json!({"alias": PHONE, "unbound": true, "restart_required": true})
        );
        let bindings = read_device_bindings(state.path()).expect("the private file");
        assert!(bindings.get(PHONE).is_none());
        assert_eq!(
            bindings.get(SECOND_PHONE).and_then(DeviceBinding::serial),
            Some("TESTSERIAL0002")
        );
        assert_eq!(
            unbind(state.path(), root, PHONE).expect("unbind it again"),
            json!({"alias": PHONE, "unbound": false, "restart_required": false})
        );
    }

    // Workflow #515 DEVICE-ROW: the transport each form of serial is read as, with a `usb:` word
    // and without one (the rows of a system that prints no USB path).
    #[test]
    fn device_row_515_t1_a_row_is_tcp_by_a_network_or_emulator_serial_and_usb_otherwise() {
        let cases = [
            // A serial of no address form: usb, with the word and without it.
            ("NEUTRALSERIAL01", true, USB),
            ("NEUTRALSERIAL01", false, USB),
            // <host>:<port>: an IPv4 address, a loopback one, a host name, an IPv6 address in
            // brackets, a loopback one and one with its zone.
            ("192.0.2.10:5555", false, TCP),
            ("127.0.0.1:5555", false, TCP),
            ("neutral-host.test:5555", false, TCP),
            ("[2001:db8::10]:5555", false, TCP),
            ("[::1]:5555", false, TCP),
            ("[fe80::10%neutral0]:5555", false, TCP),
            // adb's wireless-debugging services.
            ("adb-NEUTRAL02-AbCdEf._adb-tls-connect._tcp", false, TCP),
            ("adb-NEUTRAL02-AbCdEf._adb-tls-pairing._tcp", false, TCP),
            ("adb-NEUTRALSERIAL01._adb._tcp", false, TCP),
            // A local emulator's console.
            ("emulator-5554", false, TCP),
            // A `usb:` word makes the row usb whatever its serial, as before.
            ("192.0.2.10:5555", true, USB),
            ("emulator-5554", true, USB),
            // Near misses: no port, an empty host, an empty port, a port that is no number, one
            // past the last TCP port, an IPv6 address without brackets, a host name ending with a
            // hyphen, an emulator without its number.
            ("192.0.2.10", false, USB),
            (":5555", false, USB),
            ("neutral-host.test:", false, USB),
            ("neutral-host.test:port", false, USB),
            ("192.0.2.10:65536", false, USB),
            ("2001:db8::10", false, USB),
            ("neutral-:5555", false, USB),
            ("emulator-", false, USB),
            ("emulator-neutral", false, USB),
        ];
        for (serial, usb_word, transport) in cases {
            assert_eq!(
                row_transport(serial, usb_word),
                transport,
                "{serial}, usb word {usb_word}"
            );
        }
    }

    // Workflow #515 DEVICE-ROW: adb on a system that prints no USB path. A phone plugged in by USB,
    // a device at a network address, an emulator by its console, a device by its wireless service
    // and an emulator's loopback row; no row has a `usb:` word.
    const UNPATHED_LISTING: &str = "List of devices attached\n\
        NEUTRALSERIAL01        device product:neutral model:Neutral_Phone device:neutral transport_id:21\n\
        192.0.2.10:5555        device product:neutral model:Neutral_Phone_Net device:neutral transport_id:22\n\
        emulator-5554          device product:neutral_emu model:Neutral_Emulator device:neutral transport_id:23\n\
        adb-NEUTRAL02-AbCdEf._adb-tls-connect._tcp device product:neutral model:Neutral_Phone_Wireless device:neutral transport_id:24\n\
        127.0.0.1:5555         device product:neutral_emu model:Neutral_Emulator device:neutral transport_id:25\n\n";

    fn unpathed(_: &Path, _: u16) -> AdbRun {
        AdbRun::Printed(UNPATHED_LISTING.to_owned())
    }

    // Workflow #515 DEVICE-ROW: on that listing the phone's row, which has neither a `usb:` word
    // nor an address, is usb with the handle usb:<id> and binds to the handset that declares usb
    // and to the one that declares no transport; each other row is tcp and refused
    // transport_mismatch for both, the loopback row with its endpoint as before; nothing is
    // written by a refusal and no answer names a serial.
    #[test]
    fn device_row_515_t2_a_row_without_a_usb_word_or_an_address_binds_to_a_usb_handset() {
        let (install, state) = roots();
        let root = Some(install.path());
        let answer = list(state.path(), root, &unpathed).expect("the list");
        assert_eq!(
            answer,
            json!({"devices": [
                {"handle": "usb:21", "transport": "usb", "state": "device", "model": "Neutral_Phone"},
                {"handle": "tcp:22", "transport": "tcp", "state": "device", "model": "Neutral_Phone_Net"},
                {"handle": "tcp:23", "transport": "tcp", "state": "device", "model": "Neutral_Emulator"},
                {"handle": "tcp:24", "transport": "tcp", "state": "device", "model": "Neutral_Phone_Wireless"},
                {"handle": "tcp:25", "transport": "tcp", "state": "device", "model": "Neutral_Emulator", "endpoint": "127.0.0.1:5555"},
            ]})
        );
        let mut printed = answer.to_string();

        for handle in ["tcp:22", "tcp:23", "tcp:24", "tcp:25"] {
            for alias in [PHONE, SECOND_PHONE] {
                let refused = bind(state.path(), root, &request(alias, handle), &unpathed)
                    .expect_err("a tcp row is no handset's device");
                assert!(
                    refused.is(ActingctlCode::DeviceRowUnbindable)
                        && refused.value("alias") == Some(&json!(alias))
                        && refused.value("handle") == Some(&json!(handle))
                        && refused.value("device_row_problem")
                            == Some(&json!("transport_mismatch")),
                    "{refused}"
                );
                printed.push_str(&format!("\n{refused}"));
            }
        }
        assert!(
            !device_bindings_path(state.path()).exists(),
            "no refusal writes the private file"
        );

        // The handset that declares usb.
        let bound =
            bind(state.path(), root, &request(PHONE, "usb:21"), &unpathed).expect("bind the phone");
        assert_eq!(
            bound,
            json!({"alias": PHONE, "handle": "usb:21", "model": "Neutral_Phone", "restart_required": true})
        );
        let bindings = read_device_bindings(state.path()).expect("the private file");
        assert_eq!(
            bindings.get(PHONE).and_then(DeviceBinding::serial),
            Some("NEUTRALSERIAL01")
        );
        let relisted = list(state.path(), root, &unpathed).expect("the list again");
        assert_eq!(
            relisted["devices"][0]["bound_aliases"],
            json!([PHONE]),
            "{relisted}"
        );
        printed.push_str(&format!("\n{bound}\n{relisted}"));

        // The handset that declares no transport, in another state root.
        let (other_install, other_state) = roots();
        let bound = bind(
            other_state.path(),
            Some(other_install.path()),
            &request(SECOND_PHONE, "usb:21"),
            &unpathed,
        )
        .expect("bind the second phone");
        assert_eq!(
            bound,
            json!({"alias": SECOND_PHONE, "handle": "usb:21", "model": "Neutral_Phone", "restart_required": true})
        );
        printed.push_str(&format!("\n{bound}"));

        for serial in [
            "NEUTRALSERIAL01",
            "192.0.2.10",
            "emulator-5554",
            "adb-NEUTRAL02",
        ] {
            assert!(!printed.contains(serial), "{serial} in {printed}");
        }
    }
}

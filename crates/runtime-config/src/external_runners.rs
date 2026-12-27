// SPDX-License-Identifier: AGPL-3.0-only

//! The `external_runners` section (Workflow #501 S2; `contracts/runtime-config.md`, "External
//! runners"): the programs an external step of a package may run on this machine, each with its
//! executable and every file it reads as code or configuration, and, where the person wrote one,
//! the SHA-256 of each.
//!
//! - **The key.** One top-level key, [`EXTERNAL_RUNNERS`]: an object of runner identifiers (1 to
//!   [`MAX_RUNNER_ID_BYTES`] bytes of `a-z`, `0-9` and `_`), each `{kind?, home?, instance?,
//!   program, sha256?, files?, args?, max_ms, handshake_ms?, device_access, capture_interval_ms?,
//!   probe?, label?, describe?}`,
//!   an entry of `files` `{path, sha256?}` (Workflow #501 S4 fix round 1: `handshake_ms`, how long the host
//!   waits for the program's reply to its greeting, 1000 to 600000, by default 30000; Workflow
//!   #501 P2: `device_access` `lent` or `proxy`, and `capture_interval_ms`, the shortest time
//!   between two frames a `proxy` program's run takes for it, 200 to 10000, by default 1000; a
//!   `lent` program takes no frame through the Runtime, so its value decides nothing). No default:
//!   the
//!   defaults file holds no runner, and a file that does not name the key renders no row and has
//!   none. Not settable, as `store_foreground`: only a person widens the list, in the
//!   configuration file, and the Runtime takes it at its next start or (Workflow #501 E1) when that
//!   file is applied while it runs (`ApplyInstanceChange` of a file that changes this section
//!   alone), so no instruction can add a program. No member names a working directory; the Runtime
//!   fixes it.
//! - **What a person is shown** (External runners E3, `actingd-config` revision 67): `label`, one
//!   line of 1 to [`MAX_RUNNER_LABEL_BYTES`] bytes, and `describe` `{file, name, version}`
//!   ([`RunnerDescription`]), where the program's own name and version are read: one of the
//!   runner's files, of JSON, and two JSON pointers into it. The Runtime checks their shape, keeps
//!   them with the entry and reads neither for a run; the Lab shows them.
//! - **One copy, one application** (External runners R1, `actingd-config` revision 71; the owner's
//!   direction of 12-27: an external program is only ever attached to a configured application, and
//!   one copy of it to one at most). `kind` is what a package's external step names, of an
//!   identifier's form, by default the entry's own identifier; `home` the program's own folder,
//!   which is the copy; `instance` the alias of the application the entry is attached to, none when
//!   left out ([`ExternalRunners::unattached`]: an entry of before revision 71 is read so, and the
//!   assembly notes it, `external_runner_not_attached`). An attached entry has a `home`, and its
//!   `program` lies in it or an argument of `args` holds [`HOME_PLACEHOLDER`], which a start of the
//!   program is given as the entry's `home` ([`ExternalRunner::filled_args`]), so that the folder
//!   compared and the folder the program is told are one text. Two entries whose `home` is one
//!   folder or lies in the other's, or one of which registers a program or a file in the other's
//!   `home`, are one copy registered twice (fix round 1 of R2: so are two of which one is attached
//!   and an argument of it names the other's `home` or a path in it), and one application has one
//!   entry of a `kind` at most: each refuses the section. How two folders are compared, and what of
//!   an argument is a path, is `crate::runner_home`'s. An
//!   application's side of it is read from here and stored nowhere else:
//!   [`ExternalRunners::attached_to`], [`ExternalRunners::attached`].
//! - **The probe.** `probe` `{level?, max_events?, max_bytes?}` ([`RunnerProbe`]) says what the
//!   host keeps of what the program reports during one external step and the most one step keeps:
//!   `level` `off`, `events` or `frames` (the events and the images), by default `events`;
//!   `max_events` 1 to 1000000, by default 10000; `max_bytes` (events and images together)
//!   1048576 to 8589934592, by default 1073741824. A member left out takes its default, a runner
//!   without `probe` all three; the defaults are the section's schema, not rows of the defaults
//!   file.
//! - **Digests are optional** (the owner's direction of 12-14: a digest never holds up an update
//!   of a program or of its resources). One left out is no mistake: that file is only checked to
//!   be there. One written is checked at every check.
//! - **Refusals**, each `config_value_invalid` naming the key, at start and in check-config, with
//!   one `config_value_problem` per mistake: a value or member of another JSON type
//!   `wrong_type`; an identifier outside its form `runner_id_invalid`; a required member left out
//!   `required_missing`; a member the entry does not take `member_unknown`; a path that is not
//!   absolute `path_not_absolute`; a digest written that is not 64 lowercase hexadecimal digits
//!   `sha256_invalid`; `max_ms` outside 1 to [`MAX_RUN_MS`], or `handshake_ms`,
//!   `capture_interval_ms`, `probe.max_events` or `probe.max_bytes` outside its bounds,
//!   `out_of_range` (with the range); a `device_access` other than `lent` and `proxy`
//!   `device_access_unknown`; a `probe.level` other than `off`, `events` and `frames`
//!   `probe_level_unknown`; a `label` that is not one line of its length `label_invalid`; a
//!   `describe.name` or `.version` that is no JSON pointer `pointer_invalid`, and a
//!   `describe.file` that is neither the runner's program nor one of its `files`
//!   `describe_file_unregistered`. A member `probe` does not take is `member_unknown`, as one a runner
//!   or a file does not take. External runners R1: a `kind` outside an identifier's form
//!   `runner_id_invalid`; a `home` that is no absolute path on a drive of this machine without `..`
//!   `path_not_absolute`; an `instance` without `home`, or whose `home` neither holds the program
//!   nor is named by an argument, `required_missing`; an `instance` no application of the
//!   configuration has `instance_unknown` ([`ExternalRunners::refuse_unknown_instances`], which only
//!   the assembly can ask; `alias` what the entry names, when an alias can be that text); one copy
//!   registered twice `runner_home_shared` and one kind twice on one application
//!   `runner_kind_repeated`, each naming the later of the two entries in identifier order, the
//!   earlier by its key (`keys`) and the application that one is attached to (`alias`, when it is).
//!   Every refusal but that of an entry's own identifier (`runner_id_invalid`, whose identifier no
//!   token can carry) and one of the whole section's type names the runner (`external_runner`) and,
//!   for a mistake of its program or of an entry of `files`, the file by its place
//!   (`external_runner_file`), never by its path.
//! - **The files.** [`ExternalRunners::unavailable`] (actingd's assembly: a start and
//!   check-config) and [`ExternalRunners::recheck`] (the host, before each start of a program)
//!   look at what is at each place first, then open the program and each file for reading, on
//!   Windows sharing them for reading only, and compare the SHA-256 of each that has one written,
//!   read in bounded chunks, with it. A place where no file is, or where a folder or another thing
//!   that is no regular file is, is `missing`; a file that cannot be read `unreadable`; another
//!   digest `sha256_mismatch`. The assembly refuses none of them (fix round 2 of the review): it
//!   sets each runner with such a file aside as unavailable, naming the runner, the file by its
//!   place (`external_runner_file`: 0 the program, n the n-th entry of `files`) and the state,
//!   never the path, and the Runtime starts. The recheck refuses such a file as
//!   `external_runner_hash_mismatch` with the same values, and an identifier the section does not
//!   have as `external_runner_unknown`; it is the check that keeps a program from running. On a
//!   match it hands back the program, its fixed leading arguments, the longest a run may take,
//!   the longest its handshake may take, the device access, the shortest time between two of a
//!   proxy program's frames, the probe in effect and whether the program's digest was checked,
//!   with
//!   every file still open, so that none can be written, renamed or deleted until the caller drops
//!   it (once the program has started).
//! - **The folders on the disk** (External runners R1, [`ExternalRunners::home_problems`]). The
//!   section's own rule reads no disk, and what the disk says may change after the section was
//!   written: a folder is replaced by a link to another one. So the assembly compares the folders
//!   again as the operating system resolves them, and refuses nothing over it: two entries that are
//!   one copy there are both set aside (`home_shared`, each naming the other by its key, `keys`),
//!   and so is one whose `home` is no folder now or cannot be resolved (`home_unresolved`, the
//!   operating system's failure as the cause) or, fix round 1 of R2, leads to a network share (the
//!   same word, no cause), since nothing then says whose copy it is. Each is
//!   `external_runner_unavailable` as a file that does not pass is, before it when both are so, with
//!   `external_runner_file` 0 though the finding is of the folder: the two words say it is. A
//!   section without a `home` is compared with nothing and read as before. External runners R2: the
//!   recheck compares them again before each start of a program and refuses a runner so found
//!   (`external_runner_hash_mismatch`, the same `state`).
//! - **Which runner a run may use** is not a name's but an application's (External runners R2): the
//!   host finds the entry by the `kind` its package names and the application the run is of
//!   ([`ExternalRunners::attached`]) and rechecks that one; with none attached the run ends
//!   `external_runner_unknown`, whatever other application has one of that kind.
//!
//! External runners E2: [`ExternalRunner::failing_files`] reads the same files the same way for a
//! person (the Lab's `external-runner check`) and names every one that does not pass, not only the
//! first.
//!
//! External runners L1: the Lab's rows that change an entry ask here what this section would say of
//! it: [`ExternalRunners::one_copy_with`] whether it is a copy registered already, by the comparison
//! above, and which part of the entry is ([`OneCopy`]), [`runner_home_valid`] whether a folder may be
//! a `home`, and [`home_in_text`] an argument with `{home}` in place of that folder. Fix round 1 of
//! L1: and what no configuration is refused by, whether an argument names a folder beside the `home`
//! ([`names_another_folder`]) or the one the program was moved from ([`names_folder_left`]).
//! External runners L2: and whose copy a folder is before there is an entry to ask about
//! ([`ExternalRunners::holder_of`]).
//!
//! Since 0.12.194: [`adb_guard`] checks the adb guard the Runtime hands every external program in
//! place of adb, the installation's own file, which no member of the section names.
//!
//! This module starts no process; the host (Workflow #501 S4) calls the recheck before any layer
//! of a run whose package has an external step, and again before each start of its program.

use crate::codes::{ConfigCode, ConfigValueProblem};
use crate::effective::{ConfigFailure, RunnerAtFault};
use crate::runner_home::{self, Place};
use crate::table::{
    DefaultSource, FilePath, KeyName, KeyRange, KeyRow, NotSettable, Settable, ValueType,
};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Code, FileState, IoOp, Outcome};
use actingcommand_contract::{FactScalar, validate_instance_alias};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

/// The section's one key, a top-level member of the configuration file.
pub const EXTERNAL_RUNNERS: &str = "external_runners";
/// The longest runner identifier, in bytes. Schema.
pub const MAX_RUNNER_ID_BYTES: usize = 32;
/// The longest a run of an external runner may be allowed on this machine, in milliseconds: half
/// an hour. Schema.
pub const MAX_RUN_MS: u64 = 1_800_000;
/// `device_access` `lent`: the Runtime closes its own session of the instance for the run, and the
/// program connects to the device itself.
pub const DEVICE_ACCESS_LENT: &str = "lent";
/// Workflow #501 P2: `device_access` `proxy`: the program connects to no device; the run takes
/// every frame and sends every input it asks for, through its own capture and input.
pub const DEVICE_ACCESS_PROXY: &str = "proxy";

/// External runners R1: what stands in an argument of `args` for the entry's own `home`.
pub const HOME_PLACEHOLDER: &str = "{home}";

/// External runners E3: the longest `label`, in bytes. Schema.
pub const MAX_RUNNER_LABEL_BYTES: usize = 128;
/// External runners E3: the longest JSON pointer of `describe`, in bytes. Schema.
const MAX_POINTER_BYTES: usize = 256;

/// The members of one runner.
/// External runners R1: what a package names it by, the program's own folder, and the application
/// it is attached to.
const KIND: &str = "kind";
const HOME: &str = "home";
const INSTANCE: &str = "instance";
const PROGRAM: &str = "program";
const SHA256: &str = "sha256";
const FILES: &str = "files";
const ARGS: &str = "args";
const MAX_MS: &str = "max_ms";
const DEVICE_ACCESS: &str = "device_access";
const PROBE: &str = "probe";
/// Workflow #501 S4 fix round 1: how long the host waits for the program's reply to its greeting.
const HANDSHAKE_MS: &str = "handshake_ms";
/// Workflow #501 P2: the shortest time between two frames a proxy program's run takes for it.
const CAPTURE_INTERVAL_MS: &str = "capture_interval_ms";
/// External runners E3: what a person is shown.
const LABEL: &str = "label";
const DESCRIBE: &str = "describe";
const RUNNER_MEMBERS: [&str; 14] = [
    KIND,
    HOME,
    INSTANCE,
    PROGRAM,
    SHA256,
    FILES,
    ARGS,
    MAX_MS,
    HANDSHAKE_MS,
    DEVICE_ACCESS,
    CAPTURE_INTERVAL_MS,
    PROBE,
    LABEL,
    DESCRIBE,
];
/// The members of one entry of `files`.
const PATH: &str = "path";
const FILE_MEMBERS: [&str; 2] = [PATH, SHA256];
/// The members of a runner's `probe`, each optional.
const LEVEL: &str = "level";
const MAX_EVENTS: &str = "max_events";
const MAX_BYTES: &str = "max_bytes";
const PROBE_MEMBERS: [&str; 3] = [LEVEL, MAX_EVENTS, MAX_BYTES];
/// External runners E3: the members of a runner's `describe`, each required.
const DESCRIBE_FILE: &str = "file";
const DESCRIBE_NAME: &str = "name";
const DESCRIBE_VERSION: &str = "version";
const DESCRIBE_MEMBERS: [&str; 3] = [DESCRIBE_FILE, DESCRIBE_NAME, DESCRIBE_VERSION];

/// `max_ms`'s range, as a refusal reports it.
const MAX_MS_RANGE: KeyRange = KeyRange::Integer {
    min: 1,
    max: MAX_RUN_MS as i64,
};

/// `handshake_ms` (Workflow #501 S4 fix round 1, the review's fourth finding): one second to ten
/// minutes, by default thirty seconds, the time an adapter takes to start and load its engine
/// before it answers, with room. Schema.
const RUNNER_HANDSHAKE_MS: BoundedMember = BoundedMember {
    min: 1_000,
    max: 600_000,
    default: 30_000,
};

/// `capture_interval_ms` (Workflow #501 P2): 200 milliseconds to ten seconds, by default one
/// second. A proxy program's capture sooner than it after the last one is answered once it has
/// passed, never refused. Schema.
const RUNNER_CAPTURE_INTERVAL_MS: BoundedMember = BoundedMember {
    min: 200,
    max: 10_000,
    default: 1_000,
};

/// `probe.level` when the runner leaves it out. Schema.
const DEFAULT_PROBE_LEVEL: ProbeLevel = ProbeLevel::Events;
/// `probe.max_events`: one to a million events a step, by default ten thousand. Schema.
const PROBE_MAX_EVENTS: BoundedMember = BoundedMember {
    min: 1,
    max: 1_000_000,
    default: 10_000,
};
/// `probe.max_bytes`: 1 MiB to 8 GiB a step, events and images together, by default 1 GiB.
/// Schema.
const PROBE_MAX_BYTES: BoundedMember = BoundedMember {
    min: 1 << 20,
    max: 8 << 30,
    default: 1 << 30,
};

/// How many bytes of a file one read takes while its digest is computed.
const READ_CHUNK_BYTES: usize = 64 * 1024;

/// One row: the whole section is one object key.
// Interface anchor `actingd-config` revision 49 (contracts/component-interfaces.md): a Runtime
// before Workflow #501 S2 refuses a file that names the key, because the file denies unknown
// members; a file that does not name it keeps its revision. Interface anchor `actingd-config`
// revision 51 (Workflow #501 P2): a runner's `device_access` `proxy` and its member
// `capture_interval_ms`, which a Runtime before it refuses (`device_access_unknown`,
// `member_unknown`); a file that names neither keeps its revision. Interface anchor
// `actingd-config` revision 67 (External runners E3): a runner's members `label` and `describe`,
// which a Runtime before it refuses (`member_unknown`); a file that names neither keeps its
// revision. Interface anchor `actingd-config` revision 71 (External runners R1): a runner's members
// `kind`, `home` and `instance`, which a Runtime before it refuses the same way; a file that names
// none keeps its revision and is read as before, its runners attached to no application.
pub(crate) static ROWS: &[KeyRow] = &[KeyRow {
    name: KeyName::Exact(EXTERNAL_RUNNERS),
    file_path: FilePath::Key,
    value_type: ValueType::Object,
    range: KeyRange::Any,
    default: DefaultSource::None,
    // As `store_foreground.allowed_application_ids`: only a person widens the list, in the
    // configuration file, and the Runtime takes it (and checks its files) at its next start.
    // Workflow #501 E1: or when it applies that file while it runs, which reads the file itself
    // again; no instruction carries a value of this key, so the key stays not settable.
    settable: Settable::No(NotSettable::ReadAtAssembly),
    reader: "#501 S2",
    since: "0.12.165",
}];

/// How an external runner reaches the device while it runs (`device_access`). The list is closed;
/// a later revision adds a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceAccess {
    /// `lent`: the Runtime lends the device for the run and the program connects to it itself.
    Lent,
    /// Workflow #501 P2: `proxy`: the program reaches the device only through requests, which the
    /// run serves with its own capture and input.
    Proxy,
}

impl DeviceAccess {
    /// Every word the section takes, in declaration order.
    pub const ALL: &'static [Self] = &[Self::Lent, Self::Proxy];

    /// The word as the configuration file writes it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lent => DEVICE_ACCESS_LENT,
            Self::Proxy => DEVICE_ACCESS_PROXY,
        }
    }

    fn parse(word: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|access| access.as_str() == word)
    }
}

/// What the host keeps of what an external runner reports during one external step
/// (`probe.level`). The list is closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeLevel {
    /// `off`: nothing.
    Off,
    /// `events`: its events, not its images; the default.
    Events,
    /// `frames`: its events and its images.
    Frames,
}

impl ProbeLevel {
    /// Every word `probe.level` takes, in declaration order.
    pub const ALL: &'static [Self] = &[Self::Off, Self::Events, Self::Frames];

    /// The word as the configuration file writes it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Events => "events",
            Self::Frames => "frames",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|level| level.as_str() == word)
    }
}

/// A runner's `probe` in effect: what the host keeps of what the program reports during one
/// external step, and the most one step keeps. A member the section leaves out takes its default,
/// a runner without `probe` all three ([`RunnerProbe::default`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunnerProbe {
    pub level: ProbeLevel,
    /// The most events one step keeps.
    pub max_events: u64,
    /// The most bytes one step keeps, events and images together.
    pub max_bytes: u64,
}

impl Default for RunnerProbe {
    /// `events`, 10000 events and 1073741824 bytes a step.
    fn default() -> Self {
        Self {
            level: DEFAULT_PROBE_LEVEL,
            max_events: PROBE_MAX_EVENTS.default,
            max_bytes: PROBE_MAX_BYTES.default,
        }
    }
}

/// An optional integer member of `probe`: its bounds and the value it takes when left out.
struct BoundedMember {
    min: u64,
    max: u64,
    default: u64,
}

impl BoundedMember {
    /// The member's value: the default when left out; another JSON type `wrong_type`; outside
    /// the bounds `out_of_range`, with them.
    fn read(&self, value: Option<&Value>) -> Result<u64, ConfigFailure> {
        let Some(value) = value else {
            return Ok(self.default);
        };
        if !value.is_i64() && !value.is_u64() {
            return Err(invalid(ConfigValueProblem::WrongType));
        }
        value
            .as_u64()
            .filter(|number| (self.min..=self.max).contains(number))
            .ok_or_else(|| {
                invalid(ConfigValueProblem::OutOfRange).with_range(KeyRange::Integer {
                    min: self.min as i64,
                    max: self.max as i64,
                })
            })
    }
}

/// A file the section names: its absolute path and, when written, its SHA-256 in lowercase
/// hexadecimal; a file without one is only checked to be there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerFile {
    pub path: PathBuf,
    pub sha256: Option<String>,
}

/// External runners E3: where a runner's program says its own name and version (`describe`): one of
/// the runner's registered files, of JSON, and two JSON pointers into it. Nothing here reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerDescription {
    pub file: PathBuf,
    /// The JSON pointers of the name and of the version.
    pub name: String,
    pub version: String,
}

/// One external runner as the section declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalRunner {
    /// Its identifier, the member name of its entry.
    pub id: String,
    /// External runners R1: what a package's external step names (`kind`), the identifier when left
    /// out, so an entry that writes it at that default is the same entry.
    pub kind: String,
    /// External runners R1: the program's own folder, as written, when written: one copy of the
    /// program is one `home`. An entry with an `instance` has it.
    pub home: Option<PathBuf>,
    /// External runners R1: the alias of the application it is attached to; `None` for one attached
    /// to no application.
    pub instance: Option<String>,
    /// The executable.
    pub program: RunnerFile,
    /// The files it reads as code or configuration, in the file's order; may be empty.
    pub files: Vec<RunnerFile>,
    /// The fixed arguments put before the ones a package gives, in order, as written; may be empty.
    /// A start of the program takes [`ExternalRunner::filled_args`].
    pub args: Vec<String>,
    /// The longest one run may take on this machine, in milliseconds.
    pub max_ms: u64,
    /// Workflow #501 S4 fix round 1: the longest the host waits for the program's reply to its
    /// greeting, from its start, in milliseconds (`handshake_ms`, 30000 when left out); a step's
    /// limit, when shorter, bounds it.
    pub handshake_ms: u64,
    pub device_access: DeviceAccess,
    /// Workflow #501 P2: the shortest time between two frames a `proxy` program's run takes for
    /// it, in milliseconds (`capture_interval_ms`, 1000 when left out).
    pub capture_interval_ms: u64,
    /// What the host keeps of what the program reports during one step.
    pub probe: RunnerProbe,
    /// External runners E3: the name a person is shown, when written; no run reads it.
    pub label: Option<String>,
    /// External runners E3: where the program's own name and version are read, when written; no
    /// run reads it.
    pub describe: Option<RunnerDescription>,
}

/// The `external_runners` section in effect, its runners in identifier order; empty for a
/// configuration that does not name it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExternalRunners {
    runners: Vec<ExternalRunner>,
}

/// What the recheck of one runner hands back when every file matches: what a start of the program
/// takes, with every file open for reading only, so that none can be written, renamed or deleted
/// until this value is dropped. The caller keeps it until the program has started.
#[derive(Debug)]
pub struct VerifiedRunner {
    id: String,
    program: PathBuf,
    args: Vec<String>,
    max_ms: u64,
    handshake_ms: u64,
    device_access: DeviceAccess,
    capture_interval_ms: u64,
    probe: RunnerProbe,
    program_sha256_checked: bool,
    _held: Vec<File>,
}

impl VerifiedRunner {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The executable's absolute path.
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// The fixed leading arguments, in order; External runners R1: `{home}` in them filled.
    pub fn args(&self) -> &[String] {
        &self.args
    }

    /// The longest one run may take on this machine, in milliseconds.
    pub const fn max_ms(&self) -> u64 {
        self.max_ms
    }

    /// Workflow #501 S4 fix round 1: the longest the host waits for the program's reply to its
    /// greeting, in milliseconds, written or at its default.
    pub const fn handshake_ms(&self) -> u64 {
        self.handshake_ms
    }

    pub const fn device_access(&self) -> DeviceAccess {
        self.device_access
    }

    /// Workflow #501 P2: the shortest time between two frames a `proxy` program's run takes for
    /// it, in milliseconds, written or at its default.
    pub const fn capture_interval_ms(&self) -> u64 {
        self.capture_interval_ms
    }

    /// The runner's probe in effect: its level and the most one step keeps, each member the
    /// section leaves out at its default.
    pub const fn probe(&self) -> RunnerProbe {
        self.probe
    }

    /// Whether this recheck compared the program's SHA-256: `true` when the section writes one
    /// (and it matched), `false` when it leaves it out and the program was only found there. The
    /// host records it with the run.
    pub const fn program_sha256_checked(&self) -> bool {
        self.program_sha256_checked
    }
}

/// Why a runner may not start: `external_runner_unknown`, or `external_runner_hash_mismatch` with
/// the file's place and state (and, for a file that cannot be read, the operating system's failure
/// as the cause). Both are the contract's shared codes, which a run's external step emits too.
#[derive(Debug, Clone)]
pub struct RunnerRefusal {
    code: SharedCode,
    runner: String,
    file: Option<(usize, FileState)>,
    os_cause: Option<Outcome>,
    /// External runners R1: the runners that are the same copy (`home_shared`), by identifier.
    same_copy: Vec<String>,
}

impl RunnerRefusal {
    fn unknown(runner: &str) -> Self {
        Self {
            code: SharedCode::ExternalRunnerUnknown,
            runner: runner.to_owned(),
            file: None,
            os_cause: None,
            same_copy: Vec::new(),
        }
    }

    fn file(runner: &str, index: usize, problem: FileProblem) -> Self {
        Self {
            code: SharedCode::ExternalRunnerHashMismatch,
            runner: runner.to_owned(),
            file: Some((index, problem.state)),
            os_cause: problem.os_cause,
            same_copy: Vec::new(),
        }
    }

    /// External runners R1: a refusal over the runner's folder, `problem`'s state one of the two
    /// words of a `home`. Its codes require the place of a file, and the folder is none, so it says
    /// 0, the program's, which the folder keeps from starting; the word says it is the folder.
    fn home(runner: &str, problem: FileProblem, same_copy: Vec<String>) -> Self {
        Self {
            same_copy,
            ..Self::file(runner, 0, problem)
        }
    }

    pub const fn code(&self) -> SharedCode {
        self.code
    }

    /// The runner the refusal names.
    pub fn runner(&self) -> &str {
        &self.runner
    }

    /// The file's place: 0 the program, n the n-th entry of `files`; `None` for an unknown runner.
    /// External runners R1: 0 too for a refusal over the runner's folder.
    pub fn file_index(&self) -> Option<usize> {
        self.file.map(|(index, _)| index)
    }

    /// The file's state: `missing`, `sha256_mismatch` or `unreadable`; External runners R1: the
    /// folder's, `home_shared` or `home_unresolved`.
    pub fn file_state(&self) -> Option<FileState> {
        self.file.map(|(_, state)| state)
    }

    /// The refusal as an outcome: `external_runner` (left out for an identifier the section's form
    /// does not take), and for a file `external_runner_file` and `state`, never its path.
    pub fn outcome(&self) -> Outcome {
        self.outcome_as(self.code)
    }

    /// The start's warning for a runner its assembly set aside ([`ExternalRunners::unavailable`]):
    /// `external_runner_unavailable` with this refusal's values and cause; External runners R1: and,
    /// for `home_shared`, the runners that are the same copy by their keys (`keys`).
    pub fn unavailable_warning(&self) -> Outcome {
        let warning = self.outcome_as(ConfigCode::ExternalRunnerUnavailable);
        if self.same_copy.is_empty() {
            return warning;
        }
        warning.keys(self.same_copy.iter().map(|other| runner_key(other)))
    }

    fn outcome_as(&self, code: impl Into<Code>) -> Outcome {
        let mut outcome = Outcome::new(code);
        if runner_id_valid(&self.runner) {
            outcome = outcome.external_runner(self.runner.clone());
        }
        if let Some((index, state)) = self.file {
            outcome = outcome.external_runner_file(index).state(state);
        }
        match &self.os_cause {
            Some(cause) => outcome.caused_by(cause.clone()),
            None => outcome,
        }
    }
}

/// Why one file does not match: its state, with the operating system's failure behind a file that
/// cannot be read.
struct FileProblem {
    state: FileState,
    os_cause: Option<Outcome>,
}

impl FileProblem {
    const fn of(state: FileState) -> Self {
        Self {
            state,
            os_cause: None,
        }
    }

    fn unreadable(error: &std::io::Error, op: IoOp) -> Self {
        Self {
            state: FileState::Unreadable,
            os_cause: Some(Outcome::from_io_error(error, op)),
        }
    }

    /// External runners R1: a `home` that is no folder of a drive of this machine now, or that
    /// `failed` the operating system.
    fn home_unresolved(failed: Option<(&std::io::Error, IoOp)>) -> Self {
        Self {
            state: FileState::HomeUnresolved,
            os_cause: failed.map(|(error, op)| Outcome::from_io_error(error, op)),
        }
    }
}

/// External runners R1: the key of the entry of the runner `id`, as `keys` names it.
pub(crate) fn runner_key(id: &str) -> String {
    format!("{EXTERNAL_RUNNERS}.{id}")
}

/// Whether `id` is a runner identifier: 1 to [`MAX_RUNNER_ID_BYTES`] bytes of `a-z`, `0-9` and
/// `_`.
pub fn runner_id_valid(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_RUNNER_ID_BYTES
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// External runners L1: whether `path` may be a runner's `home`: absolute, on a drive of this machine
/// and without `..`. What is there is not looked at.
pub fn runner_home_valid(path: &Path) -> bool {
    runner_home::folder_named(path)
}

/// External runners L1: the argument `text` of an entry with [`HOME_PLACEHOLDER`] in place of `home`
/// wherever a path in it is that folder or lies in it; `None` when none does and, fix round 1, when
/// the program would not be told the same text, letter for letter: filled with `home` as a start
/// fills it, another case or `/` for `\` would come back as `home` writes it, and a JSON text or a
/// web address may not stay what it was.
pub fn home_in_text(text: &str, home: &Path) -> Option<String> {
    runner_home::named_in(text, home, HOME_PLACEHOLDER)
        .filter(|named| filled(named, home) == filled(text, home))
}

/// External runners R1: `argument` as a start of the program is given it: [`HOME_PLACEHOLDER`] in it
/// filled with `home` as it is written.
fn filled(argument: &str, home: &Path) -> String {
    argument.replace(HOME_PLACEHOLDER, &home.to_string_lossy())
}

/// External runners L1: where `path` lies below `home`, by the letters as two homes are compared:
/// empty for the folder itself, `None` for a path elsewhere.
pub fn path_in_home(path: &Path, home: &Path) -> Option<PathBuf> {
    runner_home::below(path, home)
}

/// Fix round 1 of L1: whether the argument `text` names, anywhere in it, a path on a drive that is
/// neither `home` nor in it, by the letters or as the disk resolves the two now.
pub fn names_another_folder(text: &str, home: &Path) -> bool {
    runner_home::names_another(text, home)
}

/// Fix round 1 of L1: whether the argument `text` still names the folder `left`, or a place in it, that
/// is not in the folder `now` its program was moved to, however it is written.
pub fn names_folder_left(text: &str, left: &Path, now: &Path) -> bool {
    runner_home::names_left(text, left, now)
}

/// Whether `digest` is a SHA-256 as the section writes it: 64 lowercase hexadecimal digits.
fn sha256_valid(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn invalid(problem: ConfigValueProblem) -> ConfigFailure {
    ConfigFailure::invalid_value(EXTERNAL_RUNNERS, problem)
}

/// `value` as an object whose every member is one of `allowed`.
fn object<'a>(value: &'a Value, allowed: &[&str]) -> Result<&'a Map<String, Value>, ConfigFailure> {
    let members = value
        .as_object()
        .ok_or_else(|| invalid(ConfigValueProblem::WrongType))?;
    if members.keys().any(|name| !allowed.contains(&name.as_str())) {
        return Err(invalid(ConfigValueProblem::MemberUnknown));
    }
    Ok(members)
}

fn required<'a>(members: &'a Map<String, Value>, name: &str) -> Result<&'a Value, ConfigFailure> {
    members
        .get(name)
        .ok_or_else(|| invalid(ConfigValueProblem::RequiredMissing))
}

fn text(value: &Value) -> Result<&str, ConfigFailure> {
    value
        .as_str()
        .ok_or_else(|| invalid(ConfigValueProblem::WrongType))
}

/// A file of `members`: its absolute path at `path_member` and its digest at `sha256`, when the
/// section writes one.
fn runner_file(
    members: &Map<String, Value>,
    path_member: &str,
) -> Result<RunnerFile, ConfigFailure> {
    let path = Path::new(text(required(members, path_member)?)?);
    if !path.is_absolute() {
        return Err(invalid(ConfigValueProblem::PathNotAbsolute));
    }
    let sha256 = members.get(SHA256).map(text).transpose()?;
    if sha256.is_some_and(|digest| !sha256_valid(digest)) {
        return Err(invalid(ConfigValueProblem::Sha256Invalid));
    }
    Ok(RunnerFile {
        path: path.to_path_buf(),
        sha256: sha256.map(str::to_owned),
    })
}

/// An optional list member: empty when left out.
fn list<'a>(members: &'a Map<String, Value>, name: &str) -> Result<&'a [Value], ConfigFailure> {
    match members.get(name) {
        None => Ok(&[][..]),
        Some(Value::Array(items)) => Ok(items.as_slice()),
        Some(_) => Err(invalid(ConfigValueProblem::WrongType)),
    }
}

fn max_ms(value: &Value) -> Result<u64, ConfigFailure> {
    if !value.is_i64() && !value.is_u64() {
        return Err(invalid(ConfigValueProblem::WrongType));
    }
    value
        .as_u64()
        .filter(|ms| (1..=MAX_RUN_MS).contains(ms))
        .ok_or_else(|| invalid(ConfigValueProblem::OutOfRange).with_range(MAX_MS_RANGE))
}

/// A runner's `probe` (module doc, "The probe"): every default when it is left out.
fn probe(value: Option<&Value>) -> Result<RunnerProbe, ConfigFailure> {
    let Some(value) = value else {
        return Ok(RunnerProbe::default());
    };
    let members = object(value, &PROBE_MEMBERS)?;
    let level = match members.get(LEVEL) {
        None => DEFAULT_PROBE_LEVEL,
        Some(word) => ProbeLevel::parse(text(word)?)
            .ok_or_else(|| invalid(ConfigValueProblem::ProbeLevelUnknown))?,
    };
    Ok(RunnerProbe {
        level,
        max_events: PROBE_MAX_EVENTS.read(members.get(MAX_EVENTS))?,
        max_bytes: PROBE_MAX_BYTES.read(members.get(MAX_BYTES))?,
    })
}

/// External runners E3: a runner's `label`, when written: one line of 1 to
/// [`MAX_RUNNER_LABEL_BYTES`] bytes.
fn label(value: Option<&Value>) -> Result<Option<String>, ConfigFailure> {
    let Some(value) = value else {
        return Ok(None);
    };
    let label = text(value)?;
    let one_line = !label.trim().is_empty()
        && label.len() <= MAX_RUNNER_LABEL_BYTES
        && !label.chars().any(char::is_control);
    if one_line {
        Ok(Some(label.to_owned()))
    } else {
        Err(invalid(ConfigValueProblem::LabelInvalid))
    }
}

/// External runners E3: whether `pointer` is a JSON pointer to a member (RFC 6901: `/` before each
/// of its parts, `~` only in `~0` and `~1`) of at most [`MAX_POINTER_BYTES`] bytes.
fn pointer_valid(pointer: &str) -> bool {
    pointer.starts_with('/')
        && pointer.len() <= MAX_POINTER_BYTES
        && !pointer.chars().any(char::is_control)
        && pointer
            .split('~')
            .skip(1)
            .all(|rest| rest.starts_with(['0', '1']))
}

/// External runners E3: a runner's `describe`, when written, its file one of `registered` (the
/// runner's program and files).
fn describe(
    value: Option<&Value>,
    registered: &[&RunnerFile],
) -> Result<Option<RunnerDescription>, ConfigFailure> {
    let Some(value) = value else {
        return Ok(None);
    };
    let members = object(value, &DESCRIBE_MEMBERS)?;
    let file = Path::new(text(required(members, DESCRIBE_FILE)?)?);
    if !file.is_absolute() {
        return Err(invalid(ConfigValueProblem::PathNotAbsolute));
    }
    let pointer = |name: &str| {
        let pointer = text(required(members, name)?)?;
        if pointer_valid(pointer) {
            Ok(pointer.to_owned())
        } else {
            Err(invalid(ConfigValueProblem::PointerInvalid))
        }
    };
    let (name, version) = (pointer(DESCRIBE_NAME)?, pointer(DESCRIBE_VERSION)?);
    if !registered.iter().any(|known| known.path == file) {
        return Err(invalid(ConfigValueProblem::DescribeFileUnregistered));
    }
    Ok(Some(RunnerDescription {
        file: file.to_path_buf(),
        name,
        version,
    }))
}

/// External runners R1: a runner's `kind`, of an identifier's form; its identifier `id` when left
/// out.
fn kind(id: &str, value: Option<&Value>) -> Result<String, ConfigFailure> {
    let kind = value.map(text).transpose()?.unwrap_or(id);
    if runner_id_valid(kind) {
        Ok(kind.to_owned())
    } else {
        Err(invalid(ConfigValueProblem::RunnerIdInvalid))
    }
}

/// External runners R1: a runner's `home`, when written: a folder's absolute path on a drive of this
/// machine (`runner_home::folder_named`). What is there is the assembly's to look at.
fn home(value: Option<&Value>) -> Result<Option<PathBuf>, ConfigFailure> {
    let Some(value) = value else {
        return Ok(None);
    };
    let home = Path::new(text(value)?);
    if runner_home::folder_named(home) {
        Ok(Some(home.to_path_buf()))
    } else {
        Err(invalid(ConfigValueProblem::PathNotAbsolute))
    }
}

/// External runners R1: a runner's `instance`, when written: a text an application's alias can be,
/// since no application has another (`instance_unknown`). Whether one has it is the assembly's to ask
/// ([`ExternalRunners::refuse_unknown_instances`]).
fn instance(value: Option<&Value>) -> Result<Option<String>, ConfigFailure> {
    let Some(alias) = value.map(text).transpose()? else {
        return Ok(None);
    };
    if validate_instance_alias(alias).is_ok() {
        Ok(Some(alias.to_owned()))
    } else {
        Err(invalid(ConfigValueProblem::InstanceUnknown))
    }
}

/// External runners R1: an entry attached to an application has a `home`, and that folder is the one
/// its program is of: the program lies in it, or an argument tells the program of it
/// ([`HOME_PLACEHOLDER`]). Without either the folder compared with the others' would say nothing of
/// what the program loads.
fn attachable(
    home: Option<&Path>,
    program: &RunnerFile,
    args: &[String],
) -> Result<(), ConfigFailure> {
    let tied = home.is_some_and(|home| {
        Place::written(home).holds(&Place::written(&program.path))
            || args.iter().any(|arg| arg.contains(HOME_PLACEHOLDER))
    });
    if tied {
        Ok(())
    } else {
        Err(invalid(ConfigValueProblem::RequiredMissing))
    }
}

/// Fix round 1 of L1: what of an entry one of its paths is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunnerPart {
    /// Its `home`.
    Home,
    /// Its program (0) or the n-th entry of its `files` (n).
    File(usize),
    /// The argument of `args` at this place, from 0.
    Argument(usize),
}

impl RunnerPart {
    /// Where the part is written, as a JSON pointer into the entry: `/home`, `/program`, `/files/<n>`
    /// or `/args/<n>`, each list counted from 0.
    pub fn json_pointer(self) -> String {
        match self {
            Self::Home => format!("/{HOME}"),
            Self::File(0) => format!("/{PROGRAM}"),
            Self::File(place) => format!("/{FILES}/{}", place - 1),
            Self::Argument(at) => format!("/{ARGS}/{at}"),
        }
    }
}

/// External runners L1: a registered runner that is one copy of a program with the entry asked about
/// ([`ExternalRunners::one_copy_with`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OneCopy<'a> {
    pub runner: &'a ExternalRunner,
    /// The folder of that copy: the registered runner's `home`, or the `home` of the entry asked
    /// about where that is the folder the registered one uses beside its own, or without one.
    pub folder: &'a Path,
    /// Fix round 1: what of the entry asked about is that copy: its `home`, which is the folder, lies
    /// in it or around it, or holds what the registered runner uses; else, its `home` another one, the
    /// first of its program, files and arguments that is in the folder.
    pub part: RunnerPart,
}

/// External runners R1: where one runner is: its `home`, when it has one that resolves, and its
/// program and files; fix round 1 of R2: and what its arguments name, when it is attached to an
/// application ([`named_places`]).
struct RunnerPlaces {
    home: Option<Place>,
    /// Its program and files and what its arguments name, each beside what of the entry it is.
    used: Vec<(RunnerPart, Place)>,
}

/// Fix round 1 of R2: where the paths lie that the arguments of `runner` name
/// (`runner_home::paths_named`), each argument as a start of the program is given it, `{home}`
/// filled, and each path as `place` finds it. None for a runner attached to no application: no run
/// starts it, and an entry of before attaches nothing, whatever its arguments name.
fn named_places(
    runner: &ExternalRunner,
    place: impl Fn(&Path) -> Option<Place>,
) -> Vec<(RunnerPart, Place)> {
    if runner.instance.is_none() {
        return Vec::new();
    }
    runner
        .filled_args()
        .iter()
        .enumerate()
        .flat_map(|(at, argument)| {
            runner_home::paths_named(argument).map(move |path| (RunnerPart::Argument(at), path))
        })
        .filter_map(|(part, path)| place(path).map(|place| (part, place)))
        .collect()
}

impl RunnerPlaces {
    /// By the letters of its entry (`Place::written`).
    fn written(runner: &ExternalRunner) -> Self {
        let mut used = runner
            .registered()
            .enumerate()
            .map(|(index, file)| (RunnerPart::File(index), Place::written(&file.path)))
            .collect::<Vec<_>>();
        used.extend(named_places(runner, |path| Some(Place::written(path))));
        Self {
            home: runner.home.as_deref().map(Place::written),
            used,
        }
    }

    /// As the disk resolves them now (`Place::on_disk`), and why its `home` does not, when it does
    /// not. A program or a file that does not resolve is left out here: the look at the files
    /// themselves names it (`open_checked`). Of a path an argument names, a file to be made perhaps,
    /// it is the nearest folder that is there (`Place::nearest_on_disk`).
    fn on_disk(runner: &ExternalRunner) -> (Self, Option<FileProblem>) {
        let (home, unresolved) = match runner.home.as_deref().map(folder_on_disk) {
            None => (None, None),
            Some(Ok(place)) => (Some(place), None),
            Some(Err(problem)) => (None, Some(problem)),
        };
        let mut used = runner
            .registered()
            .enumerate()
            .filter_map(|(index, file)| {
                let place = Place::on_disk(&file.path).ok()?;
                Some((RunnerPart::File(index), place))
            })
            .collect::<Vec<_>>();
        used.extend(named_places(runner, Place::nearest_on_disk));
        (Self { home, used }, unresolved)
    }

    /// Whether this runner and `other` are one copy of a program: the `home` of one is the other's
    /// or lies in it, or the program or a file of one, or a path its arguments name, lies in the
    /// other's `home`.
    fn same_copy(&self, other: &Self) -> bool {
        self.reaches_into(other).is_some() || other.reaches_into(self).is_some()
    }

    /// The first of this runner's `home`, its program, its files and the paths its arguments name that
    /// is or lies in `other`'s `home`; `None` when none does.
    fn reaches_into(&self, other: &Self) -> Option<RunnerPart> {
        let folder = other.home.as_ref()?;
        if self.home.as_ref().is_some_and(|home| folder.holds(home)) {
            return Some(RunnerPart::Home);
        }
        self.used
            .iter()
            .find(|(_, place)| folder.holds(place))
            .map(|(part, _)| *part)
    }

    /// Fix round 1 of L1: what of this runner makes it one copy with `other`, and whether the copy is
    /// `other`'s own `home` ([`OneCopy`]); `None` when the two are not one ([`Self::same_copy`]).
    fn copy_of(&self, other: &Self) -> Option<(RunnerPart, bool)> {
        let own = self.reaches_into(other);
        match other.reaches_into(self) {
            Some(theirs) => {
                let of_homes = [own, Some(theirs)].contains(&Some(RunnerPart::Home));
                Some((RunnerPart::Home, of_homes))
            }
            None => own.map(|part| (part, true)),
        }
    }
}

/// External runners R1: the folder at `home` as the disk resolves it now; `home_unresolved` when no
/// folder is there or the operating system does not say what is; fix round 1 of R2: and when it is
/// on no drive of this machine, a drive letter mapped to a network share (`Place::on_a_drive`).
fn folder_on_disk(home: &Path) -> Result<Place, FileProblem> {
    let failed = |error: std::io::Error, op| FileProblem::home_unresolved(Some((&error, op)));
    let metadata = std::fs::metadata(home).map_err(|error| failed(error, IoOp::Metadata))?;
    if !metadata.is_dir() {
        return Err(FileProblem::home_unresolved(None));
    }
    let place = Place::on_disk(home).map_err(|error| failed(error, IoOp::Canonicalize))?;
    if place.on_a_drive() {
        Ok(place)
    } else {
        Err(FileProblem::home_unresolved(None))
    }
}

/// External runners R1 (module documentation, *One copy, one application*): the first two of
/// `runners`, in identifier order, that are one copy by the letters of their entries, or of one
/// `kind` on one application. A section without a `home` attaches no runner and has nothing to
/// compare.
fn refuse_pairs(runners: &[ExternalRunner]) -> Result<(), ConfigFailure> {
    if runners.iter().all(|runner| runner.home.is_none()) {
        return Ok(());
    }
    let placed = runners
        .iter()
        .map(|runner| (runner, RunnerPlaces::written(runner)))
        .collect::<Vec<_>>();
    for (at, (later, places)) in placed.iter().enumerate() {
        for (earlier, others) in &placed[..at] {
            let one_kind = later.instance.is_some()
                && later.instance == earlier.instance
                && later.kind == earlier.kind;
            let problem = if places.same_copy(others) {
                ConfigValueProblem::RunnerHomeShared
            } else if one_kind {
                ConfigValueProblem::RunnerKindRepeated
            } else {
                continue;
            };
            return Err(invalid(problem).of_runner_at_fault(RunnerAtFault {
                runner: later.id.clone(),
                file: None,
                beside: Some(earlier.id.clone()),
                alias: earlier.instance.clone(),
            }));
        }
    }
    Ok(())
}

/// A refusal of runner `id`'s shape naming the runner and, for a mistake of its program (0) or of
/// the n-th entry of its `files` (n), the file by its place, never by its path (fix round 2 of the
/// review: with several runners, the refusal says which one and where).
fn of_runner(id: &str, file: Option<usize>) -> impl Fn(ConfigFailure) -> ConfigFailure + '_ {
    move |failure| failure.with_external_runner(id, file)
}

fn parse_runner(id: &str, entry: &Value) -> Result<ExternalRunner, ConfigFailure> {
    if !runner_id_valid(id) {
        // The identifier is the mistake, and `external_runner` takes only one of its form.
        return Err(invalid(ConfigValueProblem::RunnerIdInvalid));
    }
    let members = object(entry, &RUNNER_MEMBERS).map_err(of_runner(id, None))?;
    let program = runner_file(members, PROGRAM).map_err(of_runner(id, Some(0)))?;
    let files = list(members, FILES)
        .map_err(of_runner(id, None))?
        .iter()
        .enumerate()
        .map(|(at, item)| {
            object(item, &FILE_MEMBERS)
                .and_then(|file| runner_file(file, PATH))
                .map_err(of_runner(id, Some(at + 1)))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let args = list(members, ARGS)
        .and_then(|items| {
            items
                .iter()
                .map(|item| text(item).map(str::to_owned))
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(of_runner(id, None))?;
    let kind = kind(id, members.get(KIND)).map_err(of_runner(id, None))?;
    let home = home(members.get(HOME)).map_err(of_runner(id, None))?;
    let instance = instance(members.get(INSTANCE)).map_err(of_runner(id, None))?;
    if instance.is_some() {
        attachable(home.as_deref(), &program, &args).map_err(of_runner(id, None))?;
    }
    let max_ms = required(members, MAX_MS)
        .and_then(max_ms)
        .map_err(of_runner(id, None))?;
    let handshake_ms = RUNNER_HANDSHAKE_MS
        .read(members.get(HANDSHAKE_MS))
        .map_err(of_runner(id, None))?;
    let device_access = required(members, DEVICE_ACCESS)
        .and_then(text)
        .and_then(|word| {
            DeviceAccess::parse(word)
                .ok_or_else(|| invalid(ConfigValueProblem::DeviceAccessUnknown))
        })
        .map_err(of_runner(id, None))?;
    let capture_interval_ms = RUNNER_CAPTURE_INTERVAL_MS
        .read(members.get(CAPTURE_INTERVAL_MS))
        .map_err(of_runner(id, None))?;
    let probe = probe(members.get(PROBE)).map_err(of_runner(id, None))?;
    let label = label(members.get(LABEL)).map_err(of_runner(id, None))?;
    let registered = std::iter::once(&program).chain(&files).collect::<Vec<_>>();
    let describe = describe(members.get(DESCRIBE), &registered).map_err(of_runner(id, None))?;
    Ok(ExternalRunner {
        id: id.to_owned(),
        kind,
        home,
        instance,
        program,
        files,
        args,
        max_ms,
        handshake_ms,
        device_access,
        capture_interval_ms,
        probe,
        label,
        describe,
    })
}

/// Opens `path` for reading; on Windows it shares the file for reading only, so that nobody
/// writes, renames or deletes it while the handle is open.
#[cfg(windows)]
fn open_read_only_shared(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    /// `FILE_SHARE_READ`.
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
}

/// Opens `path` for reading (no share mode outside Windows).
#[cfg(not(windows))]
fn open_read_only_shared(path: &Path) -> std::io::Result<File> {
    OpenOptions::new().read(true).open(path)
}

/// The file opened by [`open_read_only_shared`] when it is a regular file and, when `file` names
/// a SHA-256, has that digest; a file without one is not read.
fn open_checked(file: &RunnerFile) -> Result<File, FileProblem> {
    // What is at the place, before it is opened (fix round 2 of the review): Windows refuses to
    // open a folder for reading (access denied), which would read as `unreadable`; a folder, like
    // anything else that is no regular file, is no file there.
    match std::fs::metadata(&file.path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err(FileProblem::of(FileState::Missing)),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err(FileProblem::of(FileState::Missing));
        }
        Err(error) => return Err(FileProblem::unreadable(&error, IoOp::Metadata)),
    }
    let mut handle = match open_read_only_shared(&file.path) {
        Ok(handle) => handle,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err(FileProblem::of(FileState::Missing));
        }
        Err(error) => return Err(FileProblem::unreadable(&error, IoOp::Open)),
    };
    match handle.metadata() {
        Ok(metadata) if metadata.is_file() => {}
        // What was opened is no regular file (the place changed since it was looked at): no file
        // is there.
        Ok(_) => return Err(FileProblem::of(FileState::Missing)),
        Err(error) => return Err(FileProblem::unreadable(&error, IoOp::Metadata)),
    }
    let Some(expected) = file.sha256.as_deref() else {
        return Ok(handle);
    };
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; READ_CHUNK_BYTES];
    loop {
        match handle.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => hasher.update(&buffer[..read]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(FileProblem::unreadable(&error, IoOp::Read)),
        }
    }
    if format!("{:x}", hasher.finalize()) == expected {
        Ok(handle)
    } else {
        Err(FileProblem::of(FileState::Sha256Mismatch))
    }
}

/// Since 0.12.194 (`contracts/linear-steps.md`, "External steps", "The adb guard"): the adb guard
/// of the installation at `install_root`, checked now: the file at its one place
/// (`actingcommand_contract::external_adb::adb_guard_path`) has the SHA-256 the Tools' own
/// `BUILD-MANIFEST.json` lists for it. The guard's path when it passes, else its state: `missing`,
/// `sha256_mismatch`, or `unreadable`, also for a manifest that does not read or does not list the
/// guard, which leaves nothing to check it against. Nothing stays open. The guard belongs to the
/// installation, not to the section: no member names it and none turns it off.
pub fn adb_guard(install_root: &Path) -> Result<PathBuf, FileState> {
    listed_tool(
        install_root,
        actingcommand_contract::external_adb::ADB_GUARD_FILE,
    )
    .map(|(path, _)| path)
}

/// The file `listed` of the installation's Tools, by its name in their own `BUILD-MANIFEST.json`
/// (`/` between its parts), checked now against the SHA-256 that manifest gives it: its path and that
/// SHA-256 in lowercase when it passes, else its state, as [`adb_guard`] says them.
pub fn listed_tool(install_root: &Path, listed: &str) -> Result<(PathBuf, String), FileState> {
    let path = listed
        .split('/')
        .fold(install_root.join("tools"), |path, part| path.join(part));
    if !path.is_file() {
        return Err(FileState::Missing);
    }
    let sha256 = listed_sha256(install_root, listed).ok_or(FileState::Unreadable)?;
    let tool = RunnerFile {
        path,
        sha256: Some(sha256.clone()),
    };
    match open_checked(&tool) {
        Ok(_) => Ok((tool.path, sha256)),
        Err(problem) => Err(problem.state),
    }
}

/// The SHA-256 the installation's Tools give the file `listed` in their own `BUILD-MANIFEST.json`, in
/// lowercase; `None` for a manifest that does not read or does not list it. The file itself is not
/// looked at.
pub fn listed_sha256(install_root: &Path, listed: &str) -> Option<String> {
    let bytes = std::fs::read(install_root.join("tools").join("BUILD-MANIFEST.json")).ok()?;
    let manifest = serde_json::from_slice::<Value>(&bytes).ok()?;
    manifest
        .get("files")?
        .as_array()?
        .iter()
        .find(|file| file.get(PATH).and_then(Value::as_str) == Some(listed))?
        .get(SHA256)?
        .as_str()
        .map(str::to_ascii_lowercase)
}

impl ExternalRunner {
    /// The program, then each file of `files`, in the order of their places.
    fn registered(&self) -> impl Iterator<Item = &RunnerFile> {
        std::iter::once(&self.program).chain(&self.files)
    }

    /// External runners R1: `args` as a start of the program takes them: [`HOME_PLACEHOLDER`] in each
    /// filled with the entry's `home` as it is written; each as written when the entry has none.
    pub fn filled_args(&self) -> Vec<String> {
        let Some(home) = &self.home else {
            return self.args.clone();
        };
        self.args.iter().map(|arg| filled(arg, home)).collect()
    }

    /// The program (0) and each file of `files` (n, its n-th entry), each opened and checked when
    /// the iterator reaches it.
    fn opened(&self) -> impl Iterator<Item = Result<File, RunnerRefusal>> {
        self.registered().enumerate().map(move |(index, file)| {
            open_checked(file).map_err(|problem| RunnerRefusal::file(&self.id, index, problem))
        })
    }

    /// The program, then each file in order, each opened and checked; the first that does not
    /// match refuses the runner.
    fn open_files(&self) -> Result<Vec<File>, RunnerRefusal> {
        self.opened().collect()
    }

    /// External runners E2: every file of the runner that does not pass now, in the order of their
    /// places, each read as [`ExternalRunners::recheck`] reads it; empty exactly when a recheck
    /// now would find no fault with a file (External runners R2: it looks at the folders too,
    /// [`ExternalRunners::home_problems`]). Nothing stays open.
    pub fn failing_files(&self) -> Vec<RunnerRefusal> {
        self.opened().filter_map(Result::err).collect()
    }
}

impl ExternalRunners {
    /// Reads and checks the section (module doc, "Refusals").
    pub fn parse(value: &Value) -> Result<Self, ConfigFailure> {
        let table = value
            .as_object()
            .ok_or_else(|| invalid(ConfigValueProblem::WrongType))?;
        let mut runners = table
            .iter()
            .map(|(id, entry)| parse_runner(id, entry))
            .collect::<Result<Vec<_>, _>>()?;
        runners.sort_by(|left, right| left.id.cmp(&right.id));
        refuse_pairs(&runners)?;
        Ok(Self { runners })
    }

    /// External runners R1: refuses the first runner attached to an application that none of
    /// `aliases`, the configured applications', names (`instance_unknown`, with what the entry
    /// writes as `alias`). Only the assembly has the aliases, so only a start, check-config and the
    /// reading of a change ask it.
    pub fn refuse_unknown_instances<'a>(
        &self,
        aliases: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), ConfigFailure> {
        let aliases = aliases.into_iter().collect::<BTreeSet<_>>();
        for runner in &self.runners {
            if let Some(alias) = runner.instance.as_deref()
                && !aliases.contains(alias)
            {
                return Err(
                    invalid(ConfigValueProblem::InstanceUnknown).of_runner_at_fault(
                        RunnerAtFault {
                            runner: runner.id.clone(),
                            file: None,
                            beside: None,
                            alias: Some(alias.to_owned()),
                        },
                    ),
                );
            }
        }
        Ok(())
    }

    /// The section from the key's value in effect: none when the configuration does not carry it.
    pub(crate) fn in_effect(value: Option<FactScalar>) -> Result<Self, ConfigFailure> {
        match value {
            None => Ok(Self::default()),
            Some(FactScalar::String(text)) => serde_json::from_str::<Value>(&text)
                .map_err(|_| invalid(ConfigValueProblem::WrongType))
                .and_then(|value| Self::parse(&value)),
            Some(_) => Err(invalid(ConfigValueProblem::WrongType)),
        }
    }

    /// The runners, in identifier order.
    pub fn runners(&self) -> &[ExternalRunner] {
        &self.runners
    }

    /// The runner named `id`.
    pub fn get(&self, id: &str) -> Option<&ExternalRunner> {
        self.runners.iter().find(|runner| runner.id == id)
    }

    /// External runners R1: the runner of `kind` attached to the application `alias`, the one its
    /// packages' external steps of that kind may run; `None` when none is. There is one at most.
    pub fn attached(&self, kind: &str, alias: &str) -> Option<&ExternalRunner> {
        self.attached_to(alias).find(|runner| runner.kind == kind)
    }

    /// External runners R1: every runner attached to the application `alias`, what it may use, in
    /// identifier order; none by default.
    pub fn attached_to(&self, alias: &str) -> impl Iterator<Item = &ExternalRunner> {
        self.runners
            .iter()
            .filter(move |runner| runner.instance.as_deref() == Some(alias))
    }

    /// External runners L1: the first runner, in identifier order, of another identifier than `runner`
    /// that is one copy with it, by the letters of their entries or as the disk resolves them now: what
    /// keeps `runner` from being registered beside it. The first alone refuses a section; the second
    /// would set both aside at the next start. Fix round 1: with what of `runner` it is, and the
    /// folder ([`OneCopy`]).
    pub fn one_copy_with<'a>(&'a self, runner: &'a ExternalRunner) -> Option<OneCopy<'a>> {
        // Without a `home` on either side there is nothing to compare, and nothing is looked at.
        if runner.home.is_none() && self.runners.iter().all(|other| other.home.is_none()) {
            return None;
        }
        self.copy_beside(
            Some(&runner.id),
            runner.home.as_deref(),
            &RunnerPlaces::written(runner),
            &RunnerPlaces::on_disk(runner).0,
        )
    }

    /// External runners L2: the first runner, in identifier order, whose copy the folder `home` is, by
    /// the comparison [`Self::one_copy_with`] makes of an entry that has that folder and nothing else:
    /// what keeps any other runner from being attached by it, asked before there is an entry.
    pub fn holder_of<'a>(&'a self, home: &'a Path) -> Option<OneCopy<'a>> {
        let at = |place: Option<Place>| RunnerPlaces {
            home: place,
            used: Vec::new(),
        };
        self.copy_beside(
            None,
            Some(home),
            &at(Some(Place::written(home))),
            &at(folder_on_disk(home).ok()),
        )
    }

    /// The first runner, in identifier order, of another identifier than `id` that is one copy with
    /// what has the folder `home` and is where `written` and `on_disk` say.
    fn copy_beside<'a>(
        &'a self,
        id: Option<&str>,
        home: Option<&'a Path>,
        written: &RunnerPlaces,
        on_disk: &RunnerPlaces,
    ) -> Option<OneCopy<'a>> {
        self.runners
            .iter()
            .filter(|other| id != Some(other.id.as_str()))
            .find_map(|other| {
                let (part, of_the_other) = written
                    .copy_of(&RunnerPlaces::written(other))
                    .or_else(|| on_disk.copy_of(&RunnerPlaces::on_disk(other).0))?;
                let folder = if of_the_other {
                    other.home.as_deref()
                } else {
                    home
                };
                Some(OneCopy {
                    runner: other,
                    folder: folder?,
                    part,
                })
            })
    }

    /// External runners R1: every runner attached to no application, in identifier order; one whose
    /// entry was written before `actingd-config` revision 71 among them.
    pub fn unattached(&self) -> impl Iterator<Item = &ExternalRunner> {
        self.runners
            .iter()
            .filter(|runner| runner.instance.is_none())
    }

    /// External runners R1: what the assembly notes of each runner of [`Self::unattached`]:
    /// `external_runner_not_attached` naming it. Nothing is refused over it.
    pub fn unattached_notes(&self) -> Vec<Outcome> {
        self.unattached()
            .map(|runner| {
                Outcome::new(ConfigCode::ExternalRunnerNotAttached)
                    .external_runner(runner.id.clone())
            })
            .collect()
    }

    /// External runners R1 (module documentation, *The folders on the disk*): the runners whose
    /// `home` does not hold on the disk now, in identifier order: `home_unresolved` for one that is
    /// no folder there, cannot be resolved or leads to a network share, `home_shared` for each of two
    /// that are one copy there, naming the other. Nothing is read for a section without a `home`.
    pub fn home_problems(&self) -> Vec<RunnerRefusal> {
        if self.runners.iter().all(|runner| runner.home.is_none()) {
            return Vec::new();
        }
        let (places, unresolved): (Vec<_>, Vec<_>) =
            self.runners.iter().map(RunnerPlaces::on_disk).unzip();
        self.runners
            .iter()
            .zip(unresolved)
            .enumerate()
            .filter_map(|(at, (runner, unresolved))| {
                if let Some(problem) = unresolved {
                    return Some(RunnerRefusal::home(&runner.id, problem, Vec::new()));
                }
                let same_copy = self
                    .runners
                    .iter()
                    .zip(&places)
                    .enumerate()
                    .filter(|(other, (_, others))| *other != at && places[at].same_copy(others))
                    .map(|(_, (other, _))| other.id.clone())
                    .collect::<Vec<_>>();
                (!same_copy.is_empty()).then(|| {
                    RunnerRefusal::home(
                        &runner.id,
                        FileProblem::of(FileState::HomeShared),
                        same_copy,
                    )
                })
            })
            .collect()
    }

    /// actingd's assembly (a start and check-config; fix round 2 of the review): each runner's
    /// program and files read as [`Self::recheck`] reads them, in identifier order, and for each
    /// runner one of whose files does not pass now the refusal of its first such file: the runners
    /// the assembly sets aside as unavailable. It refuses no configuration: a program or a file
    /// updated, moved or deleted never keeps the Runtime from starting; the recheck before each
    /// start of a program keeps that program from running. Nothing stays open. External runners R1:
    /// one whose folder does not hold ([`Self::home_problems`]) is set aside over that instead.
    pub fn unavailable(&self) -> Vec<RunnerRefusal> {
        // Both in identifier order, one for a runner at most.
        let mut homes = self.home_problems().into_iter().peekable();
        self.runners
            .iter()
            .filter_map(|runner| {
                homes
                    .next_if(|home| home.runner == runner.id)
                    .or_else(|| runner.open_files().err())
            })
            .collect()
    }

    /// The host's check before each start of the program of the runner named `id`: its program
    /// and files read again as [`Self::unavailable`] reads them, and on a match what a start
    /// takes, the probe in effect and whether the program's digest was compared, the files still
    /// open (`VerifiedRunner`). An identifier the section does not have is
    /// `external_runner_unknown`; a file that does not match `external_runner_hash_mismatch`,
    /// whatever the assembly found for the runner at the start. External runners R2: so is a runner
    /// whose folder does not hold on the disk now ([`Self::home_problems`]: it became one with
    /// another runner's, or it is gone), over that and not over a file, as [`Self::unavailable`]
    /// says it. The folders are looked at with the runner's files open, which keeps the folder that
    /// holds one of them from being replaced meanwhile. Which runner a run may ask for is the
    /// host's to find first ([`Self::attached`]).
    pub fn recheck(&self, id: &str) -> Result<VerifiedRunner, RunnerRefusal> {
        let runner = self.get(id).ok_or_else(|| RunnerRefusal::unknown(id))?;
        let opened = runner.open_files();
        if let Some(refusal) = self
            .home_problems()
            .into_iter()
            .find(|refusal| refusal.runner == runner.id)
        {
            return Err(refusal);
        }
        let held = opened?;
        Ok(VerifiedRunner {
            id: runner.id.clone(),
            program: runner.program.path.clone(),
            args: runner.filled_args(),
            max_ms: runner.max_ms,
            handshake_ms: runner.handshake_ms,
            device_access: runner.device_access,
            capture_interval_ms: runner.capture_interval_ms,
            probe: runner.probe,
            program_sha256_checked: runner.program.sha256.is_some(),
            _held: held,
        })
    }
}

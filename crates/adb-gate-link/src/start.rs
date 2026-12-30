// SPDX-License-Identifier: AGPL-3.0-only

//! What the gate of an installation is started with, and its start. A gate reads no configuration, so
//! everything it goes by is said here: the port every adb looks for its server on, the port the real
//! server has, and the one adb that passes, the file the installed Tools list.
//!
//! It is started as the watchdog's tick starts the Runtime: without a window, outside the job of whoever
//! starts it, so that it outlives the tick or the Runtime that did, and with its output in a log. Where
//! that job lets no process leave it, WMI starts the gate instead (`wmi`, since 0.12.200). There is no
//! third way: in that job the gate, and the adb server it starts, would end with whoever started it.

use crate::codes::AdbGateTrouble;
use crate::wmi;
use crate::words::{Status, Trouble};
use actingcommand_contract::adb_child::{ADB_GATE_FILE, DEFAULT_ADB_SERVER_PORT};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::process_start::process_start_lock;
use actingcommand_contract::{INSTALL_ROOT_ENV, INSTALL_SELECTION_ENV};
use actingcommand_runtime_config::adb_gate::Rules;
use actingcommand_runtime_config::{listed_sha256, listed_tool};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;

/// The log every gate of an installation writes, in `<install root>\watchdog\`.
pub const LOG_FILE: &str = "adb-gate.log";
/// The one before it.
const LOG_BEFORE: &str = "adb-gate.log.1";
/// How long the log may get before the next start begins a new one.
const LOG_BYTES: u64 = 1024 * 1024;

/// The protected adb by its name in the Tools' manifest.
const PROTECTED_ADB: &str = "platform-tools/adb.exe";

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const NORMAL_PRIORITY_CLASS: u32 = 0x0000_0020;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

/// Which gate the one of an installation is: everything it is started with but what it judges by
/// ([`Rules`]), which it is told anew while it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateStart {
    pub program: PathBuf,
    /// In lowercase hexadecimal digits, as every SHA-256 here.
    pub program_sha256: String,
    /// The port the gate stands on.
    pub port: u16,
    /// The port of the adb server behind it.
    pub server_port: u16,
    pub protected_adb: PathBuf,
    pub protected_sha256: String,
}

impl GateStart {
    /// The start of the gate of the installation at `install_root` whose adb server is on
    /// `server_port`: its program and its adb as the installed Tools list them, each checked now.
    pub fn of(install_root: &Path, server_port: u16) -> Result<Self, Trouble> {
        let install_root = plain(install_root);
        let tool = |listed: &str, unready| {
            listed_tool(&install_root, listed).map_err(|state| {
                Trouble::of(unready)
                    .with_program(&install_root.join("tools").join(listed.replace('/', "\\")))
                    .with_state(state)
            })
        };
        let (program, program_sha256) = tool(ADB_GATE_FILE, AdbGateTrouble::GateUnready)?;
        let (protected_adb, protected_sha256) = tool(PROTECTED_ADB, AdbGateTrouble::AdbUnready)?;
        Ok(Self {
            program,
            program_sha256,
            port: DEFAULT_ADB_SERVER_PORT,
            server_port,
            protected_adb,
            protected_sha256,
        })
    }

    /// Whether the gate that answered `status` was started with this.
    pub fn is(&self, status: &Status) -> bool {
        self.is_of_the_installation_of(status)
            && self.program_sha256 == status.program_sha256
            && self.port == status.port
            && self.server_port == status.server_port
            && self.protected_sha256 == status.protected_sha256
            && same_place(&self.protected_adb, &status.protected_adb)
    }

    /// Whether the gate that answered `status` was started from the place of this one's program, an
    /// earlier build among them.
    pub fn is_of_the_installation_of(&self, status: &Status) -> bool {
        same_place(&self.program, &status.program)
    }

    /// The gate's options, `rules` the ones it begins with.
    pub(crate) fn arguments(&self, rules: &Rules) -> Vec<OsString> {
        let allow = rules.allow.iter().map(|allowed| {
            let mut value = OsString::from(format!("{}=", allowed.sha256));
            value.push(&allowed.program);
            ("--allow", value)
        });
        [
            ("--port", self.port.to_string().into()),
            ("--server-port", self.server_port.to_string().into()),
            ("--protected-adb", self.protected_adb.clone().into()),
            ("--protected-sha256", self.protected_sha256.clone().into()),
            ("--mode", rules.mode.word().into()),
            (
                "--check-device-registration",
                rules.check_device_registration.to_string().into(),
            ),
        ]
        .into_iter()
        .chain(allow)
        .flat_map(|(option, value): (&str, OsString)| [option.into(), value])
        .collect()
    }

    /// Starts the gate with `rules`, its log in the watchdog's folder of `install_root`: its process
    /// id, or the outcome of a gate that does not stand because there is none. The system refuses a
    /// process that is to leave a job which lets none go with [`ERROR_ACCESS_DENIED`]; WMI is asked
    /// then, and for no other refusal.
    pub fn start(&self, install_root: &Path, rules: &Rules) -> Result<u32, Outcome> {
        let install_root = plain(install_root);
        let refused = |why, error: &io::Error| {
            let number = error.raw_os_error();
            Trouble::of(why)
                .with_program(&self.program)
                .with_os_error(number.and_then(|number| u32::try_from(number).ok()))
                .not_standing()
        };
        let folder = install_root.join("watchdog");
        let log = open_log(&folder)
            .and_then(|log| Ok([log.try_clone()?, log]))
            .map_err(|error| refused(AdbGateTrouble::LogRefused, &error))?;
        match self.start_outside_the_job(&install_root, rules, log) {
            Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
                let mut arguments: Vec<OsString> =
                    vec!["--log".into(), folder.join(LOG_FILE).into()];
                arguments.extend(self.arguments(rules));
                wmi::start(&self.program, &arguments, &install_root)
            }
            started => started.map_err(|error| refused(AdbGateTrouble::StartRefused, &error)),
        }
    }

    fn start_outside_the_job(
        &self,
        install_root: &Path,
        rules: &Rules,
        [output, error]: [File; 2],
    ) -> io::Result<u32> {
        let mut command = Command::new(&self.program);
        command
            .args(self.arguments(rules))
            .current_dir(install_root)
            .env_remove(INSTALL_ROOT_ENV)
            .env_remove(INSTALL_SELECTION_ENV)
            .stdin(Stdio::null())
            .stdout(output)
            .stderr(error)
            .creation_flags(
                CREATE_NO_WINDOW
                    | CREATE_BREAKAWAY_FROM_JOB
                    | CREATE_NEW_PROCESS_GROUP
                    | NORMAL_PRIORITY_CLASS,
            );
        let _start = process_start_lock();
        command.spawn().map(|gate| gate.id())
    }
}

/// Opens the log in `folder`, and first puts one that grew too long aside, whichever way the gate is
/// started.
fn open_log(folder: &Path) -> io::Result<File> {
    fs::create_dir_all(folder)?;
    let log = folder.join(LOG_FILE);
    if fs::metadata(&log).is_ok_and(|log| log.len() > LOG_BYTES) {
        // A log that cannot be put aside is only longer than it should be.
        let _ = fs::rename(&log, folder.join(LOG_BEFORE));
    }
    OpenOptions::new().create(true).append(true).open(log)
}

/// The folder an installation would be whose adb the file at `adb` is, by its place alone:
/// `tools\platform-tools\adb.exe` below it. `None` for a file at any other place. Nothing is looked at.
pub fn installation_by_place(adb: &Path) -> Option<&Path> {
    PROTECTED_ADB
        .rsplit('/')
        .chain(["tools"])
        .try_fold(adb, |path, name| {
            let above = path.parent()?;
            path.file_name()?
                .eq_ignore_ascii_case(name)
                .then_some(above)
        })
}

/// The SHA-256, in lowercase, the Tools of the installation at `install_root` list for its adb. `None`
/// where there is no installation, which has a `runtime\BUILD-MANIFEST.json`, and where its Tools' own
/// manifest cannot be read or does not list one.
pub fn listed_adb(install_root: &Path) -> Option<String> {
    let runtime = install_root.join("runtime").join("BUILD-MANIFEST.json");
    if !runtime.is_file() {
        return None;
    }
    listed_sha256(install_root, PROTECTED_ADB)
}

/// Whether two paths lead to one place. The file there may be another one by now, or gone while it is
/// being replaced; two paths that lead nowhere are compared as they are written.
pub(crate) fn same_place(one: &Path, other: &Path) -> bool {
    match (fs::canonicalize(one), fs::canonicalize(other)) {
        (Ok(one), Ok(other)) => one == other,
        _ => plain(one)
            .as_os_str()
            .eq_ignore_ascii_case(plain(other).as_os_str()),
    }
}

/// `path` without the prefix the system's own spelling of a path has, which not every program takes.
fn plain(path: &Path) -> PathBuf {
    path.to_str()
        .and_then(|text| text.strip_prefix(r"\\?\"))
        .filter(|rest| rest.as_bytes().get(1) == Some(&b':'))
        .map_or_else(|| path.to_owned(), PathBuf::from)
}

// SPDX-License-Identifier: AGPL-3.0-only

//! What a program and the gate say to each other over the control channel, a line of JSON each. A
//! program asks ([`Ask`]), the gate answers each ask with one [`Answer`]. After [`Ask::ServeDevices`] the
//! gate asks instead, about one target at a time ([`AskedDevice`]). The gate says no device's name
//! and nothing of a request but its class; the one device it is told of, which an external step lends
//! ([`Loan`]), it says to nobody.

use crate::codes::{AdbGateCode, AdbGateRefusal, AdbGateTrouble};
use actingcommand_contract::adb_child::DEFAULT_ADB_SERVER_PORT;
use actingcommand_contract::adb_request::{
    AdbRequestClass, device_token, may_be_local_port, same_port_token,
};
use actingcommand_contract::external_adb::AdbRefusal;
use actingcommand_contract::outcome::{FileState, Outcome};
use actingcommand_runtime_config::adb_gate::{AllowedProgram, Mode, Rules};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};

/// What a program asks the gate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    /// Which gate it is and how it stands.
    Status,
    /// From now on judge by `rules`, in place of the ones before as a whole.
    JudgeBy { rules: Rules },
    /// What was judged so far, and what there is to record.
    Counts,
    /// The first `news` of [`Counts::news`] are recorded and need not be said again, and so are `lost`
    /// of [`Counts::news_lost`].
    Recorded { news: u64, lost: u64 },
    /// Since 0.12.198: have the processes of an external step's job reach the device of `loan` alone, for
    /// as long as this line lasts.
    Lend { loan: Loan },
    /// Let this installation's Runtime answer questions of device ownership on this line alone. The
    /// word is a new one since 0.12.205, when a question came to say more ([`AskedDevice`]): a gate and
    /// a Runtime that differ in that part here, before any question.
    #[serde(rename = "serve_asked_devices")]
    ServeDevices,
    /// Leave the port to the gate that asks: listen no more and end every connection. The gate takes
    /// its place back when the one that asks goes away without having said [`Self::Taken`].
    HandOver,
    /// The gate that asked has the place; the one that hears it ends.
    Taken,
    /// End, and start no adb server any more; the one that runs goes on. Nobody takes the gate's place,
    /// but whoever keeps one starts another at its next look.
    Leave,
}

/// What an external step lends its program (`contracts/linear-steps.md`, "External steps", "The adb
/// gate").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Loan {
    /// The number of the job the program and whatever it starts run in
    /// (`actingcommand_contract::adb_lent::step_job_name`).
    pub job: u32,
    /// The one device, as adb names it; none for a program that is to reach no device by adb.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

/// What the gate answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer {
    Status(Box<Status>),
    Counts(Box<Counts>),
    /// The port is left; `stood` says whether the gate had it, `mode` is the one it judged by.
    HandedOver {
        mode: Mode,
        stood: bool,
    },
    /// Since 0.12.198: the gate goes by the loan until the line ends.
    Lent,
    /// From here on this line carries only questions from the gate and the Runtime's answers.
    ServingDevices,
    /// Since 0.12.198: the gate keeps no loan, since the system does not show it the job; the system's
    /// number.
    JobUnseen {
        os_error: u32,
    },
    /// Another program is taking the place right now.
    Busy,
    /// The gate ends now. [`Status::server`] is who listens on the server's port as it does,
    /// [`Place::Pending`] when nobody.
    Leaving(Box<Status>),
    NotUnderstood,
}

/// The one target the gate asks the Runtime about, without its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AskedDevice {
    /// The SHA-256 of its normalised name ([`device_token`]).
    pub token: [u8; 32],
    /// Since 0.12.205: whether its name says that it may be reached through a port of this machine
    /// ([`may_be_local_port`]), behind which an emulator the Runtime cannot place now may be.
    pub local_port: bool,
    /// Since 0.12.205: the SHA-256 of 127.0.0.1 with the target's port, whatever host its name says
    /// ([`same_port_token`]); none where that names no port. A managed device on that port may be this
    /// target under another name of its host.
    pub same_port: Option<[u8; 32]>,
}

impl AskedDevice {
    /// The device adb knows as `name`; none where that is no single device's name.
    pub fn named(name: &str) -> Option<Self> {
        Some(Self {
            token: device_token(name)?,
            local_port: may_be_local_port(name),
            same_port: same_port_token(name),
        })
    }
}

/// What the Runtime can say about a single target now. Only `Unmanaged` rules out ownership.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceOwnership {
    Managed,
    Unmanaged,
    Unknown,
}

/// Which gate answers and how it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// The file the gate was started from and the SHA-256 it had then.
    pub program: PathBuf,
    pub program_sha256: String,
    pub process_id: u32,
    /// The port it stands on.
    pub port: u16,
    /// The port of the adb server behind it.
    pub server_port: u16,
    pub protected_adb: PathBuf,
    pub protected_sha256: String,
    /// When this gate began, in milliseconds of the Unix time: what it counts, it counts from then.
    pub began_ms: u64,
    pub mode: Mode,
    /// The programs that pass beside the protected adb.
    pub allow: Vec<AllowedProgram>,
    /// An older gate can still hand over its port; only a successful handshake proves support.
    #[serde(default = "check_by_default")]
    pub check_device_registration: bool,
    /// Whether the gate has its port.
    pub stand: Place,
    /// Whether the protected adb's server listens on the server's port.
    pub server: Place,
    /// Whether this gate started that server; it took on one that was there otherwise.
    pub server_started: bool,
    pub closed: Closed,
    /// Since 0.12.198: what the gate left at its last look for other programs' adb servers on other ports
    /// than adb's own. An earlier build's gate looks for none and does not say it; it is told apart by the
    /// rest of its answer all the same.
    #[serde(default)]
    pub left_servers: Vec<LeftServer>,
    /// Since 0.12.198: the servers of the protected adb the same look found on other ports, which are not
    /// the real one. Nothing ends them.
    #[serde(default)]
    pub protected_elsewhere: Vec<ProtectedServer>,
}

fn check_by_default() -> bool {
    Rules::default().check_device_registration
}

impl Status {
    /// What the gate judges by.
    pub fn rules(&self) -> Rules {
        Rules {
            mode: self.mode,
            allow: self.allow.clone(),
            check_device_registration: self.check_device_registration,
        }
    }
}

/// Who has a port, as far as the gate is concerned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Place {
    /// It was not looked at yet, or is being handed over.
    Pending,
    /// The process that should have it has it.
    Held {
        process_id: u32,
    },
    Trouble(Trouble),
}

/// What keeps the gate from its place, the adb server from its port or an external step from being known to
/// the gate, or why another program's server was left, and whom it is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trouble {
    pub kind: AdbGateTrouble,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<PathBuf>,
    /// The system's number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os_error: Option<u32>,
    /// What is wrong with a file of the Tools; a gate does not say it.
    #[serde(skip)]
    pub state: Option<FileState>,
}

impl Trouble {
    pub const fn of(kind: AdbGateTrouble) -> Self {
        Self {
            kind,
            process_id: None,
            program: None,
            os_error: None,
            state: None,
        }
    }

    pub fn with_process(mut self, process_id: u32) -> Self {
        self.process_id = Some(process_id);
        self
    }

    pub fn with_program(mut self, program: &Path) -> Self {
        self.program = Some(program.to_owned());
        self
    }

    pub fn with_os_error(mut self, os_error: Option<u32>) -> Self {
        self.os_error = os_error;
        self
    }

    pub fn with_state(mut self, state: FileState) -> Self {
        self.state = Some(state);
        self
    }

    /// The outcome of a gate this keeps from standing.
    pub fn not_standing(&self) -> Outcome {
        self.outcome(AdbGateCode::AdbGateNotStanding)
    }

    /// The outcome of an adb server this keeps from its port.
    pub fn server_unready(&self) -> Outcome {
        self.outcome(AdbGateCode::AdbGateServerUnready)
    }

    /// The outcome of an external step whose program this keeps the gate from knowing.
    pub fn step_untold(&self) -> Outcome {
        self.outcome(AdbGateCode::AdbGateStepUntold)
    }

    fn outcome(&self, about: AdbGateCode) -> Outcome {
        let mut outcome = Outcome::new(about).adb_gate_trouble(self.kind);
        if let Some(process_id) = self.process_id {
            outcome = outcome.pid(process_id);
        }
        if let Some(program) = &self.program {
            outcome = outcome.program(program);
        }
        if let Some(os_error) = self.os_error {
            outcome = outcome.os_error(os_error);
        }
        if let Some(state) = self.state {
            outcome = outcome.state(state);
        }
        outcome
    }
}

impl fmt::Display for Trouble {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.kind.as_str())?;
        if let Some(process_id) = self.process_id {
            write!(formatter, ", process {process_id}")?;
        }
        if let Some(program) = &self.program {
            write!(formatter, ", {}", program.display())?;
        }
        if let Some(os_error) = self.os_error {
            write!(formatter, ", os error {os_error}")?;
        }
        Ok(())
    }
}

/// The adb servers the gate ended: to have its port, and other programs' on other ports.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Closed {
    /// All of them.
    pub count: u64,
    /// The last one that was said: each on the gate's own port, and of those on others the first of each
    /// program. The further ones are counted alone ([`Counts::closed`]).
    pub last: Option<ClosedServer>,
}

impl Closed {
    /// The outcome of the last one that was said.
    pub fn outcome(&self) -> Option<Outcome> {
        self.last.as_ref().map(|last| last.outcome(self.count))
    }
}

/// One of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedServer {
    pub process_id: u32,
    pub program: PathBuf,
    /// Since 0.12.198: the SHA-256 of that file, by which it is the same program at another place. It is
    /// told of one on another port than the gate's, where the file could be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// The port it was ended for, the lowest it listened on where that is not adb's own. An earlier build's
    /// gate ends none on another port and does not say it.
    #[serde(default = "adbs_own_port")]
    pub port: u16,
    /// In milliseconds of the Unix time.
    pub at_ms: u64,
}

const fn adbs_own_port() -> u16 {
    DEFAULT_ADB_SERVER_PORT
}

impl ClosedServer {
    /// Its outcome: it is the `count`th this gate ended.
    fn outcome(&self, count: u64) -> Outcome {
        Outcome::new(AdbGateCode::AdbGateServerClosed)
            .pid(self.process_id)
            .program(&self.program)
            .adb_port(self.port)
            .at_unix_ms(self.at_ms)
            .count(count)
    }
}

/// Since 0.12.198: how often the adb servers of one program were ended on other ports than the gate's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedProgram {
    pub count: u64,
    /// When the first was, in milliseconds of the Unix time.
    pub first_ms: u64,
    /// The last one, whose program it is.
    pub last: ClosedServer,
}

/// Since 0.12.198: a server of the protected adb on another port than the real one's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtectedServer {
    pub process_id: u32,
    /// The lowest port it listens on.
    pub port: u16,
}

/// What is, or may be, another program's adb server on another port than adb's own, and was left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftServer {
    /// Why, and which process of which program, as far as that is known.
    pub trouble: Trouble,
    /// The lowest port it listens on; none where the system does not say who listens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

impl LeftServer {
    /// Its outcome, as it was found at `at_ms`.
    fn outcome(&self, at_ms: u64) -> Outcome {
        let outcome = self
            .trouble
            .outcome(AdbGateCode::AdbGateServerLeft)
            .at_unix_ms(at_ms);
        match self.port {
            Some(port) => outcome.adb_port(port),
            None => outcome,
        }
    }
}

/// Something the gate did, or refused for the first time, for whoever records it. Each is said until it
/// is [`Ask::Recorded`], in the order they came.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum News {
    /// A program was refused for a reason it was not refused for before.
    Refused(Refused),
    /// An adb server that was not the real one was ended, the `count`th this gate ended. On another port
    /// than the gate's it is said of the first of each program alone, and the further ones are counted
    /// ([`Counts::closed`]).
    Closed { server: ClosedServer, count: u64 },
    /// Since 0.12.198: another program's adb server on another port than adb's own was left; said once a
    /// day at most for each program and each reason.
    Left { server: LeftServer, at_ms: u64 },
    /// The real adb server is the process `process_id` from here on: this gate `started` it, or took
    /// on one that was there.
    Server {
        process_id: u32,
        started: bool,
        at_ms: u64,
    },
    /// This gate took the place of the gate `process_id`, which ended; none where that one could not
    /// say who it was.
    Relieved {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        process_id: Option<u32>,
        at_ms: u64,
    },
}

/// The first refusal of one program for one reason. What nobody could tell is left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refused {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub class: AdbRequestClass,
    pub refusal: AdbGateRefusal,
    /// What the step does not lend, in the adb guard's words, where a program of an external step is
    /// refused for that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adb_refusal: Option<AdbRefusal>,
    pub at_ms: u64,
}

impl News {
    /// Its outcome, said by the gate that answered `status`.
    pub fn outcome(&self, status: &Status) -> Outcome {
        match self {
            Self::Refused(refused) => {
                let mut outcome = Outcome::new(AdbGateCode::AdbGateProgramRefused)
                    .adb_gate_refusal(refused.refusal)
                    .adb_request(refused.class)
                    .adb_path(&status.protected_adb)
                    .at_unix_ms(refused.at_ms);
                if let Some(refusal) = refused.adb_refusal {
                    outcome = outcome.adb_refusal(refusal);
                }
                if let Some(program) = &refused.program {
                    outcome = outcome.program(program);
                }
                if let Some(sha256) = &refused.sha256 {
                    // As the key table writes a digest; the list of the programs that pass takes it so.
                    outcome = outcome.actual_sha256(format!("sha256:{sha256}"));
                }
                outcome
            }
            Self::Closed { server, count } => server.outcome(*count),
            Self::Left { server, at_ms } => server.outcome(*at_ms),
            Self::Server {
                process_id,
                started,
                at_ms,
            } => Outcome::new(if *started {
                AdbGateCode::AdbGateServerStarted
            } else {
                AdbGateCode::AdbGateServerTakenOn
            })
            .pid(*process_id)
            .adb_port(status.server_port)
            .at_unix_ms(*at_ms),
            Self::Relieved { process_id, at_ms } => {
                let outcome = Outcome::new(AdbGateCode::AdbGateRelieved)
                    .pid(status.process_id)
                    .at_unix_ms(*at_ms);
                match process_id {
                    Some(process_id) => outcome.replaced_pid(*process_id),
                    None => outcome,
                }
            }
        }
    }
}

/// What the gate judged so far.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Counts {
    pub rows: Vec<Counted>,
    /// What found no row of its own.
    pub rest: Option<Counted>,
    /// What was not recorded yet.
    pub news: Vec<News>,
    /// How many more there were that the gate had no room for, each refusal of a program that found no
    /// place among the first refusals counted, and each server of one that found none in `closed`.
    pub news_lost: u64,
    /// Since 0.12.198: the programs whose adb servers the gate ended on other ports than its own, one of
    /// them for each place of its file. An earlier build's gate ends none there and does not say it.
    #[serde(default)]
    pub closed: Vec<ClosedProgram>,
}

/// How often one program asked one class of request and what became of it. What nobody could tell is
/// left out.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Counted {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<AdbRequestClass>,
    pub for_a_device: bool,
    /// Whether it was let through.
    pub passed: bool,
    /// Why it was refused, or would have been.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<AdbGateRefusal>,
    /// As [`Refused::adb_refusal`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adb_refusal: Option<AdbRefusal>,
    pub count: u64,
    pub first_ms: u64,
    pub last_ms: u64,
}

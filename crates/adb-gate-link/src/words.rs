// SPDX-License-Identifier: AGPL-3.0-only

//! What a program and the gate say to each other over the control channel, a line of JSON each. A
//! program asks ([`Ask`]), the gate answers each ask with one [`Answer`]. No device's name and nothing
//! of a request is ever said, only its class.

use crate::codes::{AdbGateCode, AdbGateTrouble};
use actingcommand_contract::outcome::{FileState, Outcome};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};

/// What becomes of who does not pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Refuses who does not pass.
    Enforce,
    /// Lets everyone through and counts who would be refused.
    Observe,
    /// Lets everyone through.
    Off,
}

impl Mode {
    const ALL: [Self; 3] = [Self::Enforce, Self::Observe, Self::Off];

    const fn word(self) -> &'static str {
        match self {
            Self::Enforce => "enforce",
            Self::Observe => "observe",
            Self::Off => "off",
        }
    }

    pub fn named(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.word() == word)
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.word())
    }
}

/// What a program asks the gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    /// Which gate it is and how it stands.
    Status,
    /// From now on judge by `mode`.
    SetMode { mode: Mode },
    /// What was judged so far.
    Counts,
    /// Leave the port to the gate that asks: listen no more and end every connection. The gate takes
    /// its place back when the one that asks goes away without having said [`Self::Taken`].
    HandOver,
    /// The gate that asked has the place; the one that hears it ends.
    Taken,
    /// End, and start no adb server any more; the one that runs goes on. Nobody takes the gate's place,
    /// but whoever keeps one starts another at its next look.
    Leave,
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
    /// Another program is taking the place right now.
    Busy,
    /// The gate ends now. [`Status::server`] is who listens on the server's port as it does,
    /// [`Place::Pending`] when nobody.
    Leaving(Box<Status>),
    NotUnderstood,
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
    pub mode: Mode,
    /// Whether the gate has its port.
    pub stand: Place,
    /// Whether the protected adb's server listens on the server's port.
    pub server: Place,
    pub closed: Closed,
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

/// What keeps the gate from its place or the adb server from its port, and whom it is about.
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

/// The adb servers the gate ended to have its port.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Closed {
    pub count: u64,
    pub last: Option<ClosedServer>,
}

impl Closed {
    /// The outcome of the last of them, which was ended on `port`.
    pub fn outcome(&self, port: u16) -> Option<Outcome> {
        self.last.as_ref().map(|last| {
            Outcome::new(AdbGateCode::AdbGateServerClosed)
                .pid(last.process_id)
                .program(&last.program)
                .adb_port(port)
                .at_unix_ms(last.at_ms)
                .count(self.count)
        })
    }
}

/// One of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedServer {
    pub process_id: u32,
    pub program: PathBuf,
    /// In milliseconds of the Unix time.
    pub at_ms: u64,
}

/// What the gate judged so far.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Counts {
    pub rows: Vec<Counted>,
    /// What found no row of its own.
    pub rest: Option<Counted>,
    /// The first refusal of each program for each reason: `count` is 1 and `advice` what the program
    /// was told.
    pub refused: Vec<Counted>,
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
    pub class: Option<String>,
    pub for_a_device: bool,
    /// Whether it was let through.
    pub passed: bool,
    /// Why it was refused, or would have been.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advice: Option<String>,
    pub count: u64,
    pub first_ms: u64,
    pub last_ms: u64,
}

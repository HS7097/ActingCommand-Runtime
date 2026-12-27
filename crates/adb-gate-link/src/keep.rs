// SPDX-License-Identifier: AGPL-3.0-only

//! Keeping the gate of an installation: it is asked which one it is, and one is started where none
//! answers or the one that does was started with something else, an earlier build or another port. A
//! new gate takes the place of an earlier one itself (`apps/adb-gate/src/relieve.rs`).
//!
//! What cannot be done is said, never hidden, and stops nothing else: the Runtime's own adb goes to the
//! server's port directly and starts a server there where it finds none.
//!
//! A gate that is started ends the adb server it finds on adb's own port. So whoever keeps one goes by
//! the port a Runtime uses, never by one a file merely names: the Runtime by the port it started with,
//! the watchdog's tick by the configuration only while no Runtime runs ([`look`] otherwise).
//!
//! The gate of another installation of this machine is left alone: two that replaced each other in
//! turn would cut every connection each time.

use crate::codes::{AdbGateCode, AdbGateTrouble};
use crate::pipe::{Line, Unanswered};
use crate::start::GateStart;
use crate::words::{Answer, Ask, Place, Status, Trouble};
use actingcommand_contract::adb_child::DEFAULT_ADB_SERVER_PORT;
use actingcommand_contract::outcome::Outcome;
use std::io;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

/// How long a gate that stands has to answer; one that does not counts as none.
const ANSWER: Duration = Duration::from_secs(2);
/// How long a gate that was started has to answer in its place, an earlier one's leaving included.
const START: Duration = Duration::from_secs(10);
const LOOK: Duration = Duration::from_millis(100);

/// What keeping asks of the machine; the program's is [`InstalledGates`] and a test passes its own.
pub trait Gates {
    /// The gate on `port`, asked now.
    fn status(&self, port: u16) -> Result<Status, Unanswered>;
    /// What the installation's gate is started with.
    fn wanted(&self, server_port: u16) -> Result<GateStart, Trouble>;
    /// Starts it; its process id.
    fn start(&self, gate: &GateStart) -> io::Result<u32>;
    /// The gate on the port of `gate` once it is that one, or the last answer there was in the time a
    /// start has.
    fn status_once(&self, gate: &GateStart) -> Result<Status, Unanswered>;
}

/// The gates of this machine, for the installation at this root.
pub struct InstalledGates(pub PathBuf);

impl Gates for InstalledGates {
    fn status(&self, port: u16) -> Result<Status, Unanswered> {
        let until = Instant::now() + ANSWER;
        match Line::open(port, until)?.ask(Ask::Status, until)? {
            Answer::Status(status) => Ok(*status),
            _ => Err(Unanswered::Garbled),
        }
    }

    fn wanted(&self, server_port: u16) -> Result<GateStart, Trouble> {
        GateStart::of(&self.0, server_port)
    }

    fn start(&self, gate: &GateStart) -> io::Result<u32> {
        gate.start(&self.0)
    }

    fn status_once(&self, gate: &GateStart) -> Result<Status, Unanswered> {
        let until = Instant::now() + START;
        loop {
            thread::sleep(LOOK);
            let answered = self.status(gate.port);
            if answered.as_ref().is_ok_and(|status| gate.is(status)) || Instant::now() >= until {
                return answered;
            }
        }
    }
}

/// How the gate stands once it was looked after.
#[derive(Debug, Clone, Default)]
pub struct Kept {
    /// What the gate that stands says of itself.
    pub status: Option<Status>,
    /// What there is to say: a gate that was started, and what is wrong, in this order.
    pub said: Vec<Outcome>,
}

impl Kept {
    /// How the gate that answered `status` stands.
    fn standing(status: Status) -> Self {
        let mut said = Vec::new();
        if let Place::Trouble(trouble) = &status.stand {
            said.push(trouble.not_standing());
        }
        if let Place::Trouble(trouble) = &status.server {
            said.push(trouble.server_unready());
        }
        Self {
            status: Some(status),
            said,
        }
    }

    /// What the gate says of the adb server it ended last. It says so for as long as it runs, so
    /// whoever writes a log goes by when that was.
    pub fn closed(&self) -> Option<Outcome> {
        let status = self.status.as_ref()?;
        status.closed.outcome(status.port)
    }

    /// Says `trouble` before anything else.
    fn but(mut self, trouble: &Trouble) -> Self {
        self.said.insert(0, trouble.not_standing());
        self
    }
}

/// Keeps the gate of the installation at `install_root`, whose adb server is on `server_port`. On adb's
/// own port there is none: nothing is asked, read or started.
pub fn keep(install_root: PathBuf, server_port: u16) -> Kept {
    keep_with(&InstalledGates(install_root), server_port)
}

/// [`keep`] on `gates`.
pub fn keep_with(gates: &dyn Gates, server_port: u16) -> Kept {
    if server_port == DEFAULT_ADB_SERVER_PORT {
        return Kept::default();
    }
    let answered = gates.status(DEFAULT_ADB_SERVER_PORT);
    if let Err(Unanswered::Refused(os_error)) = answered {
        return Kept::default()
            .but(&Trouble::of(AdbGateTrouble::ChannelRefused).with_os_error(Some(os_error)));
    }
    let there = answered.map_or_else(|_| Kept::default(), Kept::standing);
    let wanted = match gates.wanted(server_port) {
        Ok(wanted) => wanted,
        // The gate that stands, if one does, goes on: the Tools may be halfway through an update.
        Err(unready) => return there.but(&unready),
    };
    if let Some(status) = &there.status {
        if wanted.is(status) {
            return there;
        }
        if !wanted.is_of_the_installation_of(status) {
            let other = Trouble::of(AdbGateTrouble::OtherInstallation)
                .with_process(status.process_id)
                .with_program(&status.program);
            return there.but(&other);
        }
    }
    let started = match gates.start(&wanted) {
        Ok(started) => started,
        Err(error) => {
            let refused = Trouble::of(AdbGateTrouble::StartRefused)
                .with_program(&wanted.program)
                .with_os_error(
                    error
                        .raw_os_error()
                        .and_then(|number| u32::try_from(number).ok()),
                );
            return there.but(&refused);
        }
    };
    match gates.status_once(&wanted) {
        Ok(status) if wanted.is(&status) => {
            // Another starter may have been first; the one started here then ended by itself.
            let own = status.process_id == started;
            let mut kept = Kept::standing(status);
            if own {
                kept.said.insert(
                    0,
                    Outcome::new(AdbGateCode::AdbGateStarted)
                        .pid(started)
                        .program(&wanted.program),
                );
            }
            kept
        }
        Ok(status) => {
            let earlier = Trouble::of(AdbGateTrouble::NotReplaced).with_process(status.process_id);
            Kept::standing(status).but(&earlier)
        }
        Err(_) => Kept::default().but(
            &Trouble::of(AdbGateTrouble::Silent)
                .with_process(started)
                .with_program(&wanted.program),
        ),
    }
}

/// How the gate of the installation at `install_root` stands, asked and nothing done.
pub fn look(install_root: PathBuf, server_port: u16) -> Kept {
    if server_port == DEFAULT_ADB_SERVER_PORT {
        return Kept::default();
    }
    match InstalledGates(install_root).status(DEFAULT_ADB_SERVER_PORT) {
        Ok(status) => Kept::standing(status),
        Err(Unanswered::Nobody) => Kept::default().but(&Trouble::of(AdbGateTrouble::Absent)),
        Err(Unanswered::Refused(os_error)) => Kept::default()
            .but(&Trouble::of(AdbGateTrouble::ChannelRefused).with_os_error(Some(os_error))),
        Err(Unanswered::Silent | Unanswered::Garbled) => {
            Kept::default().but(&Trouble::of(AdbGateTrouble::Silent))
        }
    }
}

/// Holds the channel of the gate that stands on adb's own port until that gate ends, and returns then;
/// at once when none can be held.
pub fn stands_until_it_ends() {
    if let Ok(mut line) = Line::open(DEFAULT_ADB_SERVER_PORT, Instant::now() + ANSWER) {
        line.ends(None);
    }
}

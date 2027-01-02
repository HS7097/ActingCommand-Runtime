// SPDX-License-Identifier: AGPL-3.0-only

//! Keeping the gate of an installation: it is asked which one it is, and one is started where none
//! answers or the one that does was started with something else, an earlier build or another port. A
//! new gate takes the place of an earlier one itself (`apps/adb-gate/src/relieve.rs`).
//!
//! What cannot be done is said, never hidden, and stops nothing else: the Runtime's own adb goes to the
//! server's port directly and starts a server there where it finds none.
//!
//! A gate that is started ends the adb server it finds on adb's own port, and other programs' on other
//! ports. So whoever keeps one goes by the port a Runtime uses, never by one a file merely names: the
//! Runtime by the port it started with, the watchdog's tick by the configuration only while no Runtime
//! runs ([`look`] otherwise).
//!
//! The gate of another installation of this machine is left alone: two that replaced each other in
//! turn would cut every connection each time.
//!
//! A gate keeps nothing across its end, so it is started with the rules it judges by, the configuration
//! file's. One that stands is told them too while no Runtime runs ([`RulesFor`]); a Runtime tells it the
//! ones in effect itself (`crates/runtime-host/src/host/adb_gate.rs`), over [`InstalledGate`].

use crate::asked::{DeviceQueries, HeldLoan, KeptGate};
use crate::codes::{AdbGateCode, AdbGateTrouble};
use crate::pipe::{Line, Unanswered};
use crate::start::{GateStart, same_place};
use crate::words::{Answer, Ask, Loan, Place, Status, Trouble};
use actingcommand_contract::adb_child::{ADB_GATE_FILE, DEFAULT_ADB_SERVER_PORT};
use actingcommand_contract::outcome::Outcome;
use actingcommand_runtime_config::adb_gate::Rules;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// How long a gate that stands has to answer; one that does not counts as none.
const ANSWER: Duration = Duration::from_secs(2);
/// How long a gate that was started has to answer in its place, an earlier one's leaving included. One that
/// WMI was asked for is told when that is over at the latest (`wmi`).
pub(crate) const START: Duration = Duration::from_secs(10);
const LOOK: Duration = Duration::from_millis(100);

/// What keeping asks of the machine; the program's is [`InstalledGates`] and a test passes its own.
pub trait Gates {
    /// The gate on `port`, asked now.
    fn status(&self, port: u16) -> Result<Status, Unanswered>;
    /// What the installation's gate is started with.
    fn wanted(&self, server_port: u16) -> Result<GateStart, Trouble>;
    /// Starts it with `rules`; its process id, or what there is to say of the gate that does not stand.
    fn start(&self, gate: &GateStart, rules: &Rules) -> Result<u32, Outcome>;
    /// Has the gate that stands judge by `rules`; how it stands then.
    fn tell(&self, rules: &Rules) -> Result<Status, Unanswered>;
    /// The gate on the port of `gate` once it is that one, or the last answer there was in the time a
    /// start has.
    fn status_once(&self, gate: &GateStart) -> Result<Status, Unanswered>;
}

/// The gates of this machine, for the installation at this root.
pub struct InstalledGates(pub PathBuf);

/// The answer of the gate on `port` to `ask`, on a line of its own.
fn answer(port: u16, ask: Ask) -> Result<Answer, Unanswered> {
    let until = Instant::now() + ANSWER;
    Line::open(port, until)?.ask(ask, until)
}

fn status_answered(port: u16, ask: Ask) -> Result<Status, Unanswered> {
    match answer(port, ask)? {
        Answer::Status(status) => Ok(*status),
        _ => Err(Unanswered::Garbled),
    }
}

impl Gates for InstalledGates {
    fn status(&self, port: u16) -> Result<Status, Unanswered> {
        status_answered(port, Ask::Status)
    }

    fn tell(&self, rules: &Rules) -> Result<Status, Unanswered> {
        let rules = rules.clone();
        status_answered(DEFAULT_ADB_SERVER_PORT, Ask::JudgeBy { rules })
    }

    fn wanted(&self, server_port: u16) -> Result<GateStart, Trouble> {
        GateStart::of(&self.0, server_port)
    }

    fn start(&self, gate: &GateStart, rules: &Rules) -> Result<u32, Outcome> {
        gate.start(&self.0, rules)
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

/// A gate of this installation, normally on adb's own port.
pub struct InstalledGate {
    program: PathBuf,
    port: u16,
}

impl InstalledGate {
    /// The gate of the installation at `install_root`.
    pub fn of(install_root: &Path) -> Self {
        Self::on(install_root, DEFAULT_ADB_SERVER_PORT)
    }

    /// The same installation's gate on an explicitly chosen port.
    pub fn on(install_root: &Path, port: u16) -> Self {
        Self {
            program: install_root.join("tools").join(ADB_GATE_FILE),
            port,
        }
    }
}

impl KeptGate for InstalledGate {
    fn ask(&self, ask: Ask) -> Result<Answer, Trouble> {
        // Only device_queries can verify and hold the dedicated line.
        if ask == Ask::ServeDevices {
            return Err(untold(Unanswered::Garbled));
        }
        ask_own(&self.program, ask, |ask| answer(self.port, ask))
    }

    fn lend(&self, loan: &Loan) -> Result<Box<dyn HeldLoan>, Trouble> {
        let until = Instant::now() + ANSWER;
        let mut line = Line::open(self.port, until).map_err(untold)?;
        let ask = Ask::Lend { loan: loan.clone() };
        match ask_own(&self.program, ask, |ask| line.ask(ask, until))? {
            Answer::Lent => Ok(Box::new(HeldLine(line))),
            Answer::JobUnseen { os_error } => {
                Err(Trouble::of(AdbGateTrouble::JobUnseen).with_os_error(Some(os_error)))
            }
            _ => Err(untold(Unanswered::Garbled)),
        }
    }

    fn device_queries(&self) -> Result<Box<dyn DeviceQueries>, Trouble> {
        let until = Instant::now() + ANSWER;
        Line::open(self.port, until)
            .map_err(untold)?
            .device_queries(&self.program, until)
    }
}

/// The line a loan was told on, whose end is the loan's.
struct HeldLine(Line);

impl HeldLoan for HeldLine {
    fn stands(&mut self) -> bool {
        !self.0.ends(Some(Instant::now()))
    }
}

/// The answer to `ask` of the gate `there` reaches, where that is the one started from `program`. Whose
/// gate it is comes first and is all another installation's is ever asked: nothing is told to it.
pub(crate) fn ask_own(
    program: &Path,
    ask: Ask,
    mut there: impl FnMut(Ask) -> Result<Answer, Unanswered>,
) -> Result<Answer, Trouble> {
    let status = match there(Ask::Status).map_err(untold)? {
        Answer::Status(status) => status,
        _ => return Err(untold(Unanswered::Garbled)),
    };
    if !same_place(program, &status.program) {
        return Err(of_another_installation(&status));
    }
    if ask == Ask::Status {
        return Ok(Answer::Status(status));
    }
    there(ask).map_err(untold)
}

/// What it means that the gate gave no answer.
pub(crate) fn untold(why: Unanswered) -> Trouble {
    match why {
        Unanswered::Nobody => Trouble::of(AdbGateTrouble::Absent),
        Unanswered::Refused(os_error) => {
            Trouble::of(AdbGateTrouble::ChannelRefused).with_os_error(Some(os_error))
        }
        Unanswered::Silent | Unanswered::Garbled => Trouble::of(AdbGateTrouble::Silent),
    }
}

fn of_another_installation(status: &Status) -> Trouble {
    Trouble::of(AdbGateTrouble::OtherInstallation)
        .with_process(status.process_id)
        .with_program(&status.program)
}

/// Which gate the rules given to [`keep`] are for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RulesFor {
    /// One that is started alone: a Runtime runs and tells the one that stands what is in effect.
    AStart,
    /// The one that stands too: no Runtime runs, and the configuration file is all there is.
    WhoeverStands,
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
        self.status.as_ref()?.closed.outcome()
    }

    /// This gate once it judges by `rules`, told them where it goes by others.
    fn judging_by(self, gates: &dyn Gates, rules: &Rules) -> Self {
        if self
            .status
            .as_ref()
            .is_none_or(|status| status.rules() == *rules)
        {
            return self;
        }
        match gates.tell(rules) {
            Ok(status) if status.rules() == *rules => Self {
                status: Some(status),
                ..self
            },
            Ok(_) => self.but(&untold(Unanswered::Garbled)),
            Err(why) => self.but(&untold(why)),
        }
    }

    /// Says `trouble` before anything else.
    fn but(self, trouble: &Trouble) -> Self {
        self.saying(trouble.not_standing())
    }

    /// Says `first` before anything else.
    fn saying(mut self, first: Outcome) -> Self {
        self.said.insert(0, first);
        self
    }
}

/// Keeps the gate of the installation at `install_root`, whose adb server is on `server_port`, and has
/// the one `rules_for` names judge by `rules`. On adb's own port there is none: nothing is asked, read
/// or started.
pub fn keep(install_root: PathBuf, server_port: u16, rules: &Rules, rules_for: RulesFor) -> Kept {
    keep_with(&InstalledGates(install_root), server_port, rules, rules_for)
}

/// [`keep`] on `gates`.
pub fn keep_with(gates: &dyn Gates, server_port: u16, rules: &Rules, rules_for: RulesFor) -> Kept {
    if server_port == DEFAULT_ADB_SERVER_PORT {
        return Kept::default();
    }
    let answered = gates.status(DEFAULT_ADB_SERVER_PORT);
    if let Err(refused @ Unanswered::Refused(_)) = answered {
        return Kept::default().but(&untold(refused));
    }
    let there = answered.map_or_else(|_| Kept::default(), Kept::standing);
    let wanted = match gates.wanted(server_port) {
        Ok(wanted) => wanted,
        // The gate that stands, if one does, goes on: the Tools may be halfway through an update.
        Err(unready) => return there.but(&unready),
    };
    if let Some(status) = &there.status {
        if wanted.is(status) {
            return match rules_for {
                RulesFor::AStart => there,
                RulesFor::WhoeverStands => there.judging_by(gates, rules),
            };
        }
        if !wanted.is_of_the_installation_of(status) {
            let other = of_another_installation(status);
            return there.but(&other);
        }
    }
    let started = match gates.start(&wanted, rules) {
        Ok(started) => started,
        Err(not_started) => return there.saying(not_started),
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
        Err(why) => Kept::default().but(&untold(why)),
    }
}

/// Holds the channel of the gate that stands on adb's own port until that gate ends, and returns then;
/// at once when none can be held.
pub fn stands_until_it_ends() {
    if let Ok(mut line) = Line::open(DEFAULT_ADB_SERVER_PORT, Instant::now() + ANSWER) {
        line.ends(None);
    }
}

// SPDX-License-Identifier: AGPL-3.0-only

//! The gate's judgment of one request: who asks (`peer.rs`) and what is asked
//! (`actingcommand_contract::adb_request`, the classification the adb guard judges by too).
//!
//! What touches the whole server is refused to everyone, in every mode, the protected adb's own
//! request among them; so is what is no request of adb's protocol. Of the rest, a program that
//! passes may ask everything, and any other nothing: refused under `enforce`, let through and
//! counted as one that would be refused under `observe`, let through without a look under `off`. The
//! mode says too whether an adb server on the gate's port is ended (`occupant.rs`), and another program's
//! on any other port (`elsewhere.rs`).
//!
//! A program of an external step passes neither way: it may ask what the step lends it and nothing else
//! (`loans.rs`), in the same modes.

use crate::loans::{Loan, Loans, Narrowed};
use crate::peer::{
    Connection, Known, Machine, NamedProgram, Peer, Standing, Untold, Unusable, tell, unusable,
};
use crate::record::{FirstRefusal, Judged, Records, Said, Times};
pub(crate) use actingcommand_adb_gate_link::Mode;
use actingcommand_adb_gate_link::{
    AdbGateRefusal, Answer, ClosedProgram, ClosedServer, Loan as Lent, News, Rules,
};
use actingcommand_contract::adb_lent::STEP_JOBS;
use actingcommand_contract::adb_request::{AdbRequestClass, request_class};
use actingcommand_contract::external_adb::AdbRefusal;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

/// Why a request is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Refusal {
    /// It touches the server every device is reached through.
    WholeServer,
    /// It is no request of adb's protocol, so nobody can say what it asks.
    NoRequest,
    /// An adb that is not the protected one asks, and the protected one is there to be used.
    OtherAdb,
    /// An adb asks while none passes as the protected one, for what is wrong with that one's file.
    NoProtectedAdb(Unusable),
    /// The adb server itself asks.
    TheServer,
    /// A program that is not on the list asks.
    NotListed,
    /// Nobody can say who asks.
    Untold(Untold),
    /// A program of an external step asks for what the step does not lend it: what of it, in the adb
    /// guard's words.
    Step(AdbRefusal),
    /// A program of an external step asks, and nobody says now what that step lends.
    StepUntold,
}

impl Refusal {
    /// The word it is handed on by.
    pub(crate) const fn word(self) -> AdbGateRefusal {
        match self {
            Self::WholeServer => AdbGateRefusal::WholeServer,
            Self::NoRequest => AdbGateRefusal::NoRequest,
            Self::OtherAdb => AdbGateRefusal::OtherAdb,
            Self::NoProtectedAdb(_) => AdbGateRefusal::NoProtectedAdb,
            Self::TheServer => AdbGateRefusal::TheServer,
            Self::NotListed => AdbGateRefusal::NotListed,
            Self::Untold(_) => AdbGateRefusal::Untold,
            Self::Step(_) => AdbGateRefusal::ExternalStep,
            Self::StepUntold => AdbGateRefusal::ExternalStepUntold,
        }
    }

    /// What of a request an external step does not lend; `None` for every other refusal.
    pub(crate) const fn not_lent(self) -> Option<AdbRefusal> {
        match self {
            Self::Step(refusal) => Some(refusal),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Judgment {
    Allowed,
    /// Let through, since the mode only observes.
    WouldRefuse(Refusal),
    Refused(Refusal),
}

/// One connection to the gate, as its judgments need it: who is on the other end, told when the gate
/// takes the connection and the same for every judgment, and whether a device was chosen. Under `off`
/// nobody is looked at then; who is on the other end is told at the first judgment that asks for it.
pub(crate) struct Caller {
    connection: Connection,
    peer: Option<Peer>,
    chose_a_device: bool,
    /// Whether that device is the one a step lends this program, judged as that when it was chosen, and
    /// whether the request judged last chooses it.
    chose_the_lent: bool,
    chooses_the_lent: bool,
    /// What is done with the answer to the request judged last.
    narrowed: Option<Narrowed>,
}

impl Caller {
    /// The server took this connection's choice of a device.
    pub(crate) fn chose(&mut self) {
        self.chose_a_device = true;
        self.chose_the_lent = self.chooses_the_lent;
    }

    /// What is done with the answer to the request judged last where it does not go back as it comes.
    pub(crate) fn narrowed(&mut self) -> Option<Narrowed> {
        self.narrowed.take()
    }
}

/// The time of a record, in milliseconds of the Unix time.
pub(crate) type Clock = Box<dyn Fn() -> u64 + Send + Sync>;

/// Where the gate says what it says of its judgments at once.
pub(crate) type Notice = Box<dyn Fn(&Said) + Send + Sync>;

pub(crate) struct Gate {
    known: Known,
    /// The port the gate stands on.
    port: u16,
    server_port: u16,
    mode: Mutex<Mode>,
    machine: Box<dyn Machine>,
    clock: Clock,
    notice: Notice,
    records: Mutex<Records>,
    /// What the external steps that run lend their programs.
    loans: Loans,
}

impl Gate {
    /// The gate on `port` before the adb server on `server_port`, which lets `known` pass and begins
    /// by judging by `mode`.
    pub(crate) fn new(
        known: Known,
        (port, server_port): (u16, u16),
        mode: Mode,
        machine: Box<dyn Machine>,
        clock: Clock,
        notice: Notice,
    ) -> Self {
        Self {
            known,
            port,
            server_port,
            mode: Mutex::new(mode),
            machine,
            clock,
            notice,
            records: Mutex::default(),
            loans: Loans::default(),
        }
    }

    pub(crate) fn port(&self) -> u16 {
        self.port
    }

    pub(crate) fn server_port(&self) -> u16 {
        self.server_port
    }

    pub(crate) fn known(&self) -> &Known {
        &self.known
    }

    pub(crate) fn machine(&self) -> &dyn Machine {
        self.machine.as_ref()
    }

    /// Now, in the time of a record.
    pub(crate) fn now(&self) -> u64 {
        (self.clock)()
    }

    pub(crate) fn mode(&self) -> Mode {
        *self.mode.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// From now on every request is judged by the mode of `rules`, those of the connections there are
    /// already too, and whoever connects by its list. `false`, and nothing changes, where the list names
    /// a program the gate could not tell.
    pub(crate) fn judge_by(&self, rules: &Rules) -> bool {
        let listed = rules.allow.iter().map(NamedProgram::listed);
        let Some(listed) = listed.collect::<Option<Vec<_>>>() else {
            return false;
        };
        self.known.list(listed);
        self.set_mode(rules.mode);
        true
    }

    /// From now on the programs of an external step reach what `lent` says and nothing else, for as long as
    /// what is given is held; else what to answer to whoever told it: the gate goes by no loan it cannot
    /// tell the job of.
    pub(crate) fn lend(&self, lent: Lent) -> Result<Arc<Loan>, Answer> {
        let Lent { job, device } = lent;
        if job >= STEP_JOBS || device.as_deref() == Some("") {
            return Err(Answer::NotUnderstood);
        }
        self.machine
            .sees_step_job(job)
            .map_err(|os_error| Answer::JobUnseen { os_error })?;
        Ok(self.loans.lend(job, device))
    }

    pub(crate) fn set_mode(&self, mode: Mode) {
        *self.mode.lock().unwrap_or_else(PoisonError::into_inner) = mode;
    }

    /// What was judged so far, a row for each program, class, device or none, and judgment, but for
    /// [`Self::rest`].
    pub(crate) fn rows(&self) -> Vec<(Judged, Times)> {
        self.records().rows()
    }

    /// What was judged once the rows were full and has none of its own.
    pub(crate) fn rest(&self) -> Option<Times> {
        self.records().rest()
    }

    /// The first refusal of every program for every reason so far.
    #[cfg(test)]
    pub(crate) fn refused(&self) -> Vec<FirstRefusal> {
        self.records().refused()
    }

    /// Keeps what the gate itself did until it is recorded.
    pub(crate) fn note(&self, news: News) {
        self.records().note(news);
    }

    /// Counts `server`, which the gate ended on another port than its own, the `ended`th of all it ended.
    /// Whether it was the first of its program, which is said and kept until it is recorded.
    pub(crate) fn closed_elsewhere(&self, server: ClosedServer, ended: u64) -> bool {
        let said = self.records().closed(server, ended);
        if let Some(said) = &said {
            (self.notice)(said);
        }
        matches!(said, Some(Said::Closed(_)))
    }

    /// The programs whose servers were ended on other ports so far, and how often.
    pub(crate) fn closed_programs(&self) -> Vec<ClosedProgram> {
        self.records().closed_programs()
    }

    /// What waits to be recorded, the first refusals among it, and how much was lost.
    pub(crate) fn news(&self) -> (Vec<News>, u64) {
        self.records().news()
    }

    /// The first `news` of them are recorded, and that `lost` were lost.
    pub(crate) fn recorded(&self, news: usize, lost: u64) {
        self.records().recorded(news, lost);
    }

    fn records(&self) -> MutexGuard<'_, Records> {
        self.records.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Why nobody passes as the protected adb now; `None` when it is there as expected.
    pub(crate) fn no_protected_adb(&self) -> Option<Refusal> {
        unusable(self.machine.as_ref(), &self.known.protected).map(Refusal::NoProtectedAdb)
    }

    /// The connection the gate took from `client` at `accepted_at`, a moment ago: a client that only
    /// says something and ends may be gone by the time its request is read.
    pub(crate) fn caller(&self, client: SocketAddrV4, accepted_at: u64) -> Caller {
        let connection = Connection {
            client,
            gate: SocketAddrV4::new(Ipv4Addr::LOCALHOST, self.port),
            accepted_at,
        };
        Caller {
            connection,
            peer: (self.mode() != Mode::Off).then(|| self.tell(&connection)),
            chose_a_device: false,
            chose_the_lent: false,
            chooses_the_lent: false,
            narrowed: None,
        }
    }

    fn tell(&self, connection: &Connection) -> Peer {
        let mut peer = tell(
            self.machine.as_ref(),
            &self.known,
            self.server_port,
            connection,
        );
        if let Standing::OfAStep(job) = peer.standing {
            peer.loan = self.loans.of(job);
        }
        peer
    }

    /// Judges `request`, the next one of `caller` without its length; `None` for bytes that are no
    /// request. Every request of a connection comes here, the one behind a choice of a device as
    /// the first.
    pub(crate) fn judge(
        &self,
        caller: &mut Caller,
        request: Option<&[u8]>,
    ) -> (AdbRequestClass, Judgment) {
        // The gate's own port leads to the server too.
        let class = request.map_or(AdbRequestClass::Unrecognised, |request| {
            request_class(request, &[self.server_port, self.port])
        });
        let to_everyone = match (request, class) {
            (None, _) => Some(Refusal::NoRequest),
            (_, AdbRequestClass::WholeServer) => Some(Refusal::WholeServer),
            _ => None,
        };
        let mode = self.mode();
        caller.narrowed = None;
        caller.chooses_the_lent = false;
        if mode == Mode::Off && to_everyone.is_none() {
            return (class, Judgment::Allowed);
        }
        let peer = caller
            .peer
            .get_or_insert_with(|| self.tell(&caller.connection));
        let of_a_step = matches!(peer.standing, Standing::OfAStep(_));
        let asked = match request {
            Some(request) if of_a_step => {
                self.judge_by_loan(&peer.loan, request, caller.chose_the_lent)
            }
            _ => refusal_of(peer.standing).map_or(Ok(None), Err),
        };
        let judgment = match (to_everyone, &asked, mode) {
            // What a step does not lend is told in the adb guard's words, this too.
            (Some(Refusal::WholeServer), Err(refusal @ Refusal::Step(_)), _)
            | (None, Err(refusal), Mode::Enforce) => Judgment::Refused(*refusal),
            (Some(refusal), _, _) => Judgment::Refused(refusal),
            (None, Err(refusal), _) => Judgment::WouldRefuse(*refusal),
            (None, Ok(_), _) => Judgment::Allowed,
        };
        if of_a_step && judgment == Judgment::Allowed {
            caller.chooses_the_lent = class == AdbRequestClass::Choice;
            // A gate that only observes changes no answer either; what the step's program chose and made
            // it has to know as one that enforces does, or it would take what comes after for refused.
            caller.narrowed = asked.unwrap_or_default().filter(|narrowed| {
                mode == Mode::Enforce || matches!(narrowed, Narrowed::Forward { .. })
            });
        }
        let judged = Judged {
            program: peer.program.clone(),
            class,
            for_a_device: caller.chose_a_device
                || request.is_some_and(|request| names_a_device(request, class)),
            judgment,
        };
        self.record(judged);
        (class, judgment)
    }

    /// What becomes of `request`, of a program of the external step that lends it `loan`: what is done
    /// with its answer where it passes and that does not go back as it is.
    fn judge_by_loan(
        &self,
        loan: &Weak<Loan>,
        request: &[u8],
        chosen: bool,
    ) -> Result<Option<Narrowed>, Refusal> {
        let loan = loan.upgrade().ok_or(Refusal::StepUntold)?;
        let ports = [self.server_port, self.port];
        loan.judge(self.machine.as_ref(), ports, request, chosen)
            .map_err(Refusal::Step)
    }

    fn record(&self, judged: Judged) {
        let at_ms = (self.clock)();
        let refused = match judged.judgment {
            Judgment::Refused(refusal) => Some(FirstRefusal {
                program: judged.program.clone(),
                class: judged.class,
                refusal,
                at_ms,
                advice: self.advice(refusal),
            }),
            Judgment::Allowed | Judgment::WouldRefuse(_) => None,
        };
        let news = {
            let mut records = self.records();
            let full = records.count(judged, at_ms);
            [refused.and_then(|refused| records.first(refused)), full]
        };
        for said in news.iter().flatten() {
            (self.notice)(said);
        }
    }

    /// One line for a person: why, and what lets the program through where something does. It is the
    /// refused program's answer too.
    pub(crate) fn advice(&self, refusal: Refusal) -> String {
        let protected = self.known.protected.path.display();
        match refusal {
            Refusal::WholeServer => {
                "it would stop, empty or take over the adb server every program of this machine \
                 shares, which nobody may"
                    .to_owned()
            }
            Refusal::NoRequest => "it is no request of adb's protocol".to_owned(),
            Refusal::OtherAdb => {
                format!("this machine's adb server takes one adb alone; use {protected}")
            }
            Refusal::NoProtectedAdb(Unusable::Missing) => format!(
                "this machine's adb server takes one adb alone, {protected}, and that file is not \
                 there or cannot be read; no adb passes until it is back"
            ),
            Refusal::NoProtectedAdb(Unusable::OtherBytes) => format!(
                "this machine's adb server takes one adb alone, {protected}, and the file there is \
                 not the expected one, of SHA-256 {}; no adb passes until the file or what the gate \
                 expects is put right",
                self.known.protected.digest
            ),
            Refusal::TheServer => "the adb server itself asks, which it does for a device with a \
                                   way back to this port; a device does not reach the adb server"
                .to_owned(),
            Refusal::NotListed => format!(
                "a program that speaks to the adb server itself has to be on the gate's list, by \
                 its path and SHA-256; or let it use {protected}"
            ),
            Refusal::Untold(untold) => {
                format!("the program that asks could not be told: {untold}")
            }
            Refusal::Step(refusal) => format!(
                "an external step of ActingCommand started this program, which may use the one device \
                 the step lends it and nothing else of adb: {refusal}"
            ),
            Refusal::StepUntold => {
                "an external step of ActingCommand started this program, and which device that step \
                 lends is not known here now"
                    .to_owned()
            }
        }
    }
}

/// Why who is on the other end does not pass; `None` for one that does.
fn refusal_of(standing: Standing) -> Option<Refusal> {
    match standing {
        Standing::Protected | Standing::Listed => None,
        Standing::OtherAdb => Some(Refusal::OtherAdb),
        Standing::NoProtectedAdb(unusable) => Some(Refusal::NoProtectedAdb(unusable)),
        Standing::TheServer => Some(Refusal::TheServer),
        Standing::NotListed => Some(Refusal::NotListed),
        Standing::Untold(untold) => Some(Refusal::Untold(untold)),
        // What it may ask is its loan's to say.
        Standing::OfAStep(_) => Some(Refusal::StepUntold),
    }
}

/// Whether `request`, of the class `class`, is for a device though the connection chose none.
fn names_a_device(request: &[u8], class: AdbRequestClass) -> bool {
    !request.starts_with(b"host:")
        || matches!(
            class,
            AdbRequestClass::Choice | AdbRequestClass::Connection | AdbRequestClass::Forward
        )
}

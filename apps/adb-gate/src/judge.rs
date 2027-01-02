// SPDX-License-Identifier: AGPL-3.0-only

//! The gate's judgment of one request: who asks (`peer.rs`) and what is asked
//! (`actingcommand_contract::adb_request`, the classification the adb guard judges by too).
//!
//! Every mode protects the shared server, admits only the installation's own adb and binds a program
//! of an external step to its loan (`loans.rs`). Other direct clients may ask device-independent
//! questions. For a particular device the gate checks the current list and, if needed, asks the
//! Runtime whether it manages that device, and of a name without a port also whether it manages one of
//! that host the server has. Only an unlisted client's access to a known managed device
//! can pass as a would-be refusal under `observe`. An ambiguous target is never an unmanaged one.
//!
//! The mode says too whether another program's adb server is ended (`occupant.rs`, `elsewhere.rs`).

use crate::loans::{Loan, Loans, Narrowed, forward_for};
use crate::peer::{
    Connection, Known, Machine, NamedProgram, Peer, Policy, Standing, Untold, Unusable, tell,
    unusable,
};
use crate::record::{FirstRefusal, Judged, Records, Said, Times};
pub(crate) use actingcommand_adb_gate_link::Mode;
use actingcommand_adb_gate_link::{
    AdbGateRefusal, Answer, AskedDevice, ClosedProgram, ClosedServer, DeviceOwnership,
    Loan as Lent, News, Rules,
};
use actingcommand_contract::adb_lent::STEP_JOBS;
use actingcommand_contract::adb_request::{
    AdbRequestClass, RequestTarget, request_class, request_target,
};
use actingcommand_contract::external_adb::AdbRefusal;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};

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
    /// A program that is not on the list asks for a managed device.
    NotListed,
    /// The request does not unambiguously name the device it affects.
    TargetUnknown,
    /// The Runtime could not tell whether it manages this device.
    RegistryUnavailable,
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
            Self::TargetUnknown => AdbGateRefusal::TargetUnknown,
            Self::RegistryUnavailable => AdbGateRefusal::RegistryUnavailable,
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
/// takes the connection, and the last choice the server accepted. No permission is cached.
pub(crate) struct Caller {
    peer: Peer,
    chose_a_device: bool,
    /// The name for a direct client's next service; never part of a record.
    selected: Option<String>,
    /// What is done with the answer to the request judged last.
    narrowed: Option<Narrowed>,
}

impl Caller {
    /// The server took this connection's choice of a device.
    pub(crate) fn chose(&mut self, request: &[u8]) {
        self.chose_a_device = true;
        self.selected = match request_target(request, AdbRequestClass::Choice, None) {
            RequestTarget::Device(name) => Some(name.to_owned()),
            RequestTarget::Query | RequestTarget::Unknown => None,
        };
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

/// One line to the Runtime, with at most one question in flight.
type DeviceLine = Arc<Mutex<dyn FnMut(AskedDevice) -> DeviceOwnership + Send>>;
/// Time for overlapping clients to share the line, apart from the pipe's own answer deadline.
const QUEUE: Duration = Duration::from_millis(200);

pub(crate) struct Gate {
    known: Known,
    /// The port the gate stands on.
    port: u16,
    server_port: u16,
    devices: Mutex<Option<DeviceLine>>,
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
        known.policy().mode = mode;
        Self {
            known,
            port,
            server_port,
            devices: Mutex::default(),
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
        self.known.policy().mode
    }

    pub(crate) fn set_check_device_registration(&self, enabled: bool) {
        self.known.policy().check_device_registration = enabled;
    }

    #[cfg(test)]
    pub(crate) fn check_device_registration(&self) -> bool {
        self.known.policy().check_device_registration
    }

    pub(crate) fn rules(&self) -> Rules {
        let policy = self.known.policy().clone();
        policy.rules()
    }

    /// Every request, even on an existing connection, uses the new rules together. A bad list
    /// changes nothing.
    pub(crate) fn judge_by(&self, rules: &Rules) -> bool {
        let listed = rules.allow.iter().map(NamedProgram::listed);
        let Some(listed) = listed.collect::<Option<Vec<_>>>() else {
            return false;
        };
        *self.known.policy() = Policy {
            mode: rules.mode,
            check_device_registration: rules.check_device_registration,
            listed: listed.into(),
        };
        true
    }

    /// Replacing a line need not wait for a question on the old one.
    pub(crate) fn register_devices(
        &self,
        resolve: impl FnMut(AskedDevice) -> DeviceOwnership + Send + 'static,
    ) {
        let line: DeviceLine = Arc::new(Mutex::new(resolve));
        let old = self
            .devices
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(line);
        drop(old);
    }

    fn ownership(&self, asked: AskedDevice) -> DeviceOwnership {
        let current = || self.devices.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(line) = current().clone() else {
            return DeviceOwnership::Unknown;
        };
        // Only the line is contended here. Wait briefly for a previous question, never resend one.
        let until = Instant::now() + QUEUE;
        let mut resolve = loop {
            match line.try_lock() {
                Ok(resolve) => break resolve,
                Err(TryLockError::Poisoned(_)) => return DeviceOwnership::Unknown,
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(2)),
            }
            if Instant::now() >= until {
                return DeviceOwnership::Unknown;
            }
        };
        let active = || {
            current()
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(active, &line))
        };
        if !active() {
            return DeviceOwnership::Unknown;
        }
        let answer = resolve(asked);
        if active() {
            answer
        } else {
            DeviceOwnership::Unknown
        }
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

    #[cfg(test)]
    pub(crate) fn set_mode(&self, mode: Mode) {
        self.known.policy().mode = mode;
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
        let mut peer = tell(
            self.machine.as_ref(),
            &self.known,
            self.server_port,
            &connection,
        );
        if let Standing::OfAStep(job) = peer.standing {
            peer.loan = self.loans.of(job);
        }
        Caller {
            peer,
            chose_a_device: false,
            selected: None,
            narrowed: None,
        }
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
        let policy = self.known.policy().clone();
        let peer = &caller.peer;
        caller.narrowed = None;
        let asked = match (request, &peer.standing) {
            (None, _) => Err(Refusal::NoRequest),
            (Some(request), Standing::OfAStep(job)) => {
                self.judge_by_loan(peer, *job, request, caller.chose_a_device)
            }
            (_, _) if class == AdbRequestClass::WholeServer => Err(Refusal::WholeServer),
            (_, Standing::Protected) => Ok(None),
            (Some(request), Standing::Direct(program)) => self
                .judge_direct(&policy, program, request, class, caller.selected.as_deref())
                .map(|()| None),
            (_, Standing::OtherAdb) => Err(Refusal::OtherAdb),
            (_, Standing::NoProtectedAdb(why)) => Err(Refusal::NoProtectedAdb(*why)),
            (_, Standing::TheServer) => Err(Refusal::TheServer),
            (_, Standing::Untold(why)) => Err(Refusal::Untold(*why)),
        };
        let judgment = match asked {
            // What a step does not lend is told in the adb guard's words, this too.
            Err(refusal @ Refusal::Step(_)) => Judgment::Refused(refusal),
            _ if class == AdbRequestClass::WholeServer => Judgment::Refused(Refusal::WholeServer),
            Err(Refusal::NotListed) if policy.mode == Mode::Observe => {
                Judgment::WouldRefuse(Refusal::NotListed)
            }
            Err(refusal) => Judgment::Refused(refusal),
            Ok(narrowed) => {
                caller.narrowed = narrowed;
                Judgment::Allowed
            }
        };
        if policy.mode != Mode::Off || judgment != Judgment::Allowed {
            self.record(Judged {
                program: peer.program.clone(),
                class,
                for_a_device: caller.chose_a_device
                    || request.is_some_and(|request| names_a_device(request, class)),
                judgment,
            });
        }
        (class, judgment)
    }

    fn judge_direct(
        &self,
        policy: &Policy,
        program: &NamedProgram,
        request: &[u8],
        class: AdbRequestClass,
        selected: Option<&str>,
    ) -> Result<(), Refusal> {
        let name = match request_target(request, class, selected) {
            RequestTarget::Query => return Ok(()),
            RequestTarget::Unknown => return Err(Refusal::TargetUnknown),
            RequestTarget::Device(name) => name,
        };
        if class == AdbRequestClass::Forward
            && !forward_for(
                self.machine(),
                [self.server_port, self.port],
                request,
                name,
                selected.is_some(),
            )
        {
            return Err(Refusal::TargetUnknown);
        }
        if policy.mode == Mode::Off
            || !policy.check_device_registration
            || policy.lists(self.machine(), program)
        {
            return Ok(());
        }
        self.unmanaged(name)?;
        if name.contains(':') {
            return Ok(());
        }
        // adb takes a name without a port for the device of that host too, whatever port it is on there.
        let rows = self
            .machine()
            .devices(self.server_port)
            .ok_or(Refusal::TargetUnknown)?;
        let rows = String::from_utf8_lossy(&rows);
        of_the_host(&rows, name).try_for_each(|device| self.unmanaged(device))
    }

    /// Passes where the Runtime says that it does not manage the device `name`.
    fn unmanaged(&self, name: &str) -> Result<(), Refusal> {
        let asked = AskedDevice::named(name).ok_or(Refusal::TargetUnknown)?;
        match self.ownership(asked) {
            DeviceOwnership::Managed => Err(Refusal::NotListed),
            DeviceOwnership::Unmanaged => Ok(()),
            DeviceOwnership::Unknown => Err(Refusal::RegistryUnavailable),
        }
    }

    /// The live loan decides what a step may ask and which answers need narrowing.
    fn judge_by_loan(
        &self,
        peer: &Peer,
        job: u32,
        request: &[u8],
        chosen: bool,
    ) -> Result<Option<Narrowed>, Refusal> {
        // A new or overlapping loan cannot grant a connection made under another one permission.
        if !peer.loan.ptr_eq(&self.loans.of(job)) {
            return Err(Refusal::StepUntold);
        }
        let ports = [self.server_port, self.port];
        let judged = peer.loan.upgrade().ok_or(Refusal::StepUntold)?.judge(
            self.machine.as_ref(),
            ports,
            request,
            chosen,
        );
        // Looking up a forward may have waited for the server. Recheck with our own hold gone.
        if !peer.loan.ptr_eq(&self.loans.of(job)) {
            return Err(Refusal::StepUntold);
        }
        judged.map_err(Refusal::Step)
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
                "this device is managed by ActingCommand; a direct client must be on the gate's \
                 list by path and SHA-256, or use {protected}"
            ),
            Refusal::TargetUnknown => "the affected device could not be determined; name one \
                                      device explicitly and use only its own port forwards"
                .to_owned(),
            Refusal::RegistryUnavailable => format!(
                "this device may be one managed by ActingCommand: it has the same port as a managed \
                 device, which an unlisted client may not reach under another name, or the Runtime \
                 did not answer or could not tell; a direct client must be on the gate's list by \
                 path and SHA-256, or use {protected}"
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

/// The devices of `rows`, adb's list of them, whose names are the host `name` with a port.
fn of_the_host<'l>(rows: &'l str, name: &'l str) -> impl Iterator<Item = &'l str> {
    rows.lines().filter_map(move |row| {
        let device = row.split('\t').next()?;
        let (host, _) = device.rsplit_once(':')?;
        host.eq_ignore_ascii_case(name).then_some(device)
    })
}

/// Whether `request`, of the class `class`, is for a device though the connection chose none.
fn names_a_device(request: &[u8], class: AdbRequestClass) -> bool {
    !request.starts_with(b"host:")
        || matches!(
            class,
            AdbRequestClass::Choice | AdbRequestClass::Connection | AdbRequestClass::Forward
        )
}

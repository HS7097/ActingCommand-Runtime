// SPDX-License-Identifier: AGPL-3.0-only

//! The host's part in the adb gate (since 0.12.197; `contracts/runtime-config.md`, "What the Runtime
//! records of the gate"): the program that stands on adb's own port once the adb server is on another
//! judges who connects by rules it is told, and keeps what it did in its own memory alone. This watch
//! tells it the rules in effect and records what it has to say. Starting a gate is actingd's and the
//! watchdog's (`actingcommand_adb_gate_link`).
//!
//! - **No gate, no watch.** While the adb server is on adb's own port, the default, and in a Runtime
//!   that runs from no installation, actingd hands the host no gate ([`RuntimeHostConfig::with_adb_gate`])
//!   and there is no thread, no question and no record.
//! - **The rules.** The mode, program list and device check in effect are compared with what the gate says
//!   it goes by at every look, one every [`LOOK_MS`], and at once after an instruction changed one of
//!   them; the gate is told them where they differ. So a gate that was started anew, which begins with
//!   the configuration file's, has them within a look, and nothing has to be remembered of it.
//! - **The devices.** On a line of its own the gate asks about one target at a time, by its digest,
//!   whether it may be a port of this machine and the digest of its port alone. Each answer is of the
//!   registered set then, even under a pause. Neither a device nor a previous answer is consulted. Since
//!   0.12.205 an emulator whose port is not known now leaves only the targets undecided that may be a port
//!   of this machine, and a managed device whose port is known those with that port at another name of a
//!   host; a registered set that stays taken for some tens of milliseconds leaves any. Losing the line
//!   leaves the gate without an answer until it takes another.
//! - **What it did.** Each first refusal of a program for a reason, each adb server it ended on adb's own
//!   port, since 0.12.198 the first one it ended of each program on another, each one of another program's
//!   it left there (once a day at most for each program and reason), the real server it started or took on
//!   and the earlier gate whose place it took is one
//!   `runtime.lifecycle_observed` record of the phase `device_state_observed`, severity by its code: none
//!   of it is a failure of the Runtime's. The gate says each until it is told that it is recorded, so a
//!   Runtime that was not there loses none of a gate that was. The first refusal is a warning, for
//!   everyone to see: what was wanted, why it was refused, and by its code what lets it through; who it
//!   was a page shows in its `forensic` profile alone, and the fact below everywhere.
//! - **What is refused again** is counted by the gate. Every [`COUNTS_MS`] each program whose count
//!   grew is one record with the count since the gate began, the [`COUNTED_APART`] that grew most apart
//!   and the others together. A program that runs from another place each time, told by its name and its
//!   bytes, is one program here.
//! - **Whose adb server is ended again** (since 0.12.198) is the same: something may start one on another
//!   port again each time the gate ends it, every few seconds for days. The first of each program is one
//!   record, a warning, and the further ones are in one record every [`COUNTS_MS`] with their count. A
//!   program is told by its adb's bytes here, wherever they lie.
//! - **What the gate had no room for.** Its tables end at a thousand entries. How much it could not keep
//!   for the record is one warning when it is first heard of and at most one every [`COUNTS_MS`] from
//!   then on, and once something was judged that has no row of its own the fact's row says that its counts
//!   are not whole ([`COUNTS_INCOMPLETE`]).
//! - **A gate that does not answer**, or that has not its port or its server, for [`LASTS_MS`] is one
//!   record too, once for as long as it lasts: that nothing is recorded then does not mean that nothing
//!   was refused.
//! - **How it stands** is the first row of the runtime fact [`ADB_GATE_FACT_KEY`], and **who was refused
//!   last** the rows behind it, one for each program and reason, the [`NAMED_LAST`] refused last. It is
//!   recorded when how it stands changes, somebody new is among them or an adb server that was ended is
//!   recorded, and, for how often and when last any of it happened, with the counts; `status` of the Lab
//!   shows it.
//!
//! - **What an external step lends** (since 0.12.198; `contracts/linear-steps.md`, "External steps", "The
//!   adb gate"; [`HostShared::step_at_gate`]). Right before the program of a step starts, the gate is told
//!   the job it will run in and the one device it is lent, and forgets both once the program's tree has
//!   ended, or this process has. Without a job visible across sessions the program is not started.
//!   When the job has such a name but the gate does not answer, the watch tells it again every
//!   [`WATCH_TICK`] while the step runs, as it does a gate that came in place of the one that was told.
//!
//! Nothing the gate says or does not say stops the Runtime, whose own adb does not go through it; only a
//! failure of the ledger does, as everywhere.

use super::*;
use crate::codes::ConfigHostLocation;
use actingcommand_adb_gate_link::{
    AdbGateCode, AdbGateRefusal, AdbGateTrouble, Answer, Ask, AskedDevice, ClosedServer, Counts,
    DeviceOwnership, HeldLoan, KeptGate, LeftServer, Loan, News, Place, Rules, Status, Trouble,
};
use actingcommand_contract::adb_request::AdbRequestClass;
use actingcommand_contract::external_adb::AdbRefusal;
use actingcommand_contract::outcome::Category;
use actingcommand_contract::{ADB_GATE_FACT_KEY, FactScalar, FactValue};
use actingcommand_device::{NamedProcessTree, ProcessTreeSystemError};
use actingcommand_execution_kernel::HandsetEndpoint;
use actingcommand_runtime_config::adb_gate::{
    ALLOW, AdbGateConfig, CHECK_DEVICE_REGISTRATION, MODE,
};
use std::ffi::OsString;

/// How often the watch looks whether there is something to do and whether the Runtime stops.
const WATCH_TICK: Duration = Duration::from_millis(250);
/// How far apart two looks at the gate are.
const LOOK_MS: u64 = 10_000;
/// How long the gate has not to answer, or to be without its port or its server, before that is
/// recorded: one that is replaced by a later build, or was just started, is there again long before.
const LASTS_MS: u64 = 30_000;
/// How far apart two records of what one program was refused again are, at least, and two of how much the
/// gate had no room for.
const COUNTS_MS: u64 = 3_600_000;
/// How many programs have a record of their own then.
const COUNTED_APART: usize = 20;
/// How many programs the watch knows as said already; past them it begins anew.
const KNOWN_PROGRAMS: usize = 1000;
/// How many of the refused ones the fact names.
const NAMED_LAST: usize = 20;
/// How often the registration is tried for one question of the gate's while somebody else has it, and the
/// pause between two tries: some tens of milliseconds in all, far within the second the gate waits for
/// its answer.
const REGISTRATION_TRIES: u32 = 11;
const REGISTRATION_PAUSE: Duration = Duration::from_millis(5);

/// One row of the fact.
type Row = BTreeMap<String, FactScalar>;

/// The members of the fact's rows that change with every refusal, which alone is no reason to record it.
const REFUSED_REQUESTS: &str = "refused_requests";
const LAST_REFUSED_AT: &str = "last_refused_at_unix_ms";
/// The members of the first row that change with every adb server the gate ends, which alone is none
/// either: how many and when the last one was; and, of the program whose server was ended last on another
/// port than adb's own, where its adb lies, how often, on which port and when.
const CLOSED_SERVERS: &str = "closed_servers";
const LAST_CLOSED_AT: &str = "last_closed_at_unix_ms";
const ELSEWHERE_PROGRAM: &str = "closed_elsewhere_program";
const ELSEWHERE_SERVERS: &str = "closed_elsewhere_servers";
const ELSEWHERE_PORT: &str = "closed_elsewhere_port";
const ELSEWHERE_AT: &str = "closed_elsewhere_at_unix_ms";
/// All of them.
const COUNTED: [&str; 8] = [
    REFUSED_REQUESTS,
    LAST_REFUSED_AT,
    CLOSED_SERVERS,
    LAST_CLOSED_AT,
    ELSEWHERE_PROGRAM,
    ELSEWHERE_SERVERS,
    ELSEWHERE_PORT,
    ELSEWHERE_AT,
];
/// The member that says whether there is more than the row counts.
const COUNTS_INCOMPLETE: &str = "counts_incomplete";

pub(super) struct AdbGateWatch {
    /// The gate the Runtime keeps; none where there is to be none.
    gate: Option<Arc<dyn KeptGate>>,
    threads: Mutex<Vec<JoinHandle<RuntimeHostResult<()>>>>,
    /// An instruction changed the rules: the next tick looks at once.
    changed: AtomicBool,
    /// Held by the watch alone, while it records.
    memory: Mutex<Memory>,
    /// The external steps that run now, and what the gate goes by of each.
    steps: Mutex<Steps>,
}

/// The external steps that run now, each by a number of its own.
#[derive(Default)]
struct Steps {
    next: u64,
    running: BTreeMap<u64, Step>,
}

struct Step {
    loan: Loan,
    /// The gate goes by the loan while this is held; none where none took it yet.
    held: Option<Box<dyn HeldLoan>>,
}

/// One external step the watch has the gate know of; dropped, the gate forgets it.
pub(super) struct StepLoan<'a> {
    watch: &'a AdbGateWatch,
    number: u64,
}

impl Drop for StepLoan<'_> {
    fn drop(&mut self) {
        // The line goes once the lock is let go.
        let ended = self.watch.steps().running.remove(&self.number);
        drop(ended);
    }
}

/// Only a Runtime without a gate may start an external step in an unnamed job.
pub(super) enum StepAtGate<'a> {
    NoGate,
    Named {
        // The gate forgets the loan before the job goes, and with it the name another step may get.
        _loan: StepLoan<'a>,
        job: NamedProcessTree,
    },
    Refused {
        os_error: Option<u32>,
    },
}

/// A program and why it is refused: the program by its file's name and its bytes, wherever it lies.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Stranger {
    name: Option<OsString>,
    sha256: Option<String>,
    refusal: AdbGateRefusal,
    /// What an external step does not lend it, where that is why.
    adb_refusal: Option<AdbRefusal>,
}

impl Stranger {
    fn of(
        program: Option<&Path>,
        sha256: Option<&String>,
        refusal: AdbGateRefusal,
        adb_refusal: Option<AdbRefusal>,
    ) -> Self {
        Self {
            name: program
                .and_then(Path::file_name)
                .map(|name| name.to_ascii_lowercase()),
            sha256: sha256.cloned(),
            refusal,
            adb_refusal,
        }
    }
}

/// How often one [`Stranger`] was refused since the gate began, or let through since the gate only
/// observes.
#[derive(Debug, Clone, Default)]
struct Total {
    /// Where the program lay the last time, and what it asked.
    program: Option<PathBuf>,
    class: Option<AdbRequestClass>,
    count: u64,
    first_ms: u64,
    last_ms: u64,
}

/// By who and whether it was let through.
type Totals = BTreeMap<(Stranger, bool), Total>;

/// A program whose adb server the gate ended on another port than adb's own: by its adb's bytes, wherever
/// that lies, and by its place where nobody could read them. The name is adb's own each time.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Closer {
    Bytes(String),
    Place(PathBuf),
}

impl Closer {
    fn of(server: &ClosedServer) -> Self {
        match &server.sha256 {
            Some(sha256) => Self::Bytes(sha256.clone()),
            None => Self::Place(server.program.clone()),
        }
    }
}

/// How often the servers of each were ended since the gate began, and the last one.
type Closers<'c> = BTreeMap<Closer, (u64, &'c ClosedServer)>;

/// What the watch keeps from one look to the next. All of it can be lost: the gate says again what was
/// not recorded, and a count is the whole one since the gate began.
#[derive(Default)]
struct Memory {
    next_look_ms: u64,
    next_counts_ms: Option<u64>,
    /// From when on it is recorded again how much the gate had no room for.
    next_lost_ms: u64,
    stand: Lasting,
    server: Lasting,
    /// Whose first refusal was recorded.
    said: BTreeSet<Stranger>,
    /// Of whose servers on other ports the first one was.
    closers: BTreeSet<Closer>,
    /// Whether a server that was ended was recorded and the fact not yet.
    closed: bool,
    /// Which gate `counted`, `closed_counted` and `named` are of: its process and when it began.
    gate: Option<(u32, u64)>,
    /// The counts recorded last.
    counted: BTreeMap<(Stranger, bool), u64>,
    closed_counted: BTreeMap<Closer, u64>,
    /// Whom the fact named once already: one that is refused by turns with more than [`NAMED_LAST`]
    /// others comes and goes there with the counts alone.
    named: BTreeSet<Stranger>,
}

/// Something that is wrong with the gate, for as long as it is.
#[derive(Default)]
struct Lasting(Option<Wrong>);

struct Wrong {
    kind: AdbGateTrouble,
    since_ms: u64,
    said: bool,
}

impl Lasting {
    /// Whether `trouble`, which there is at `now_ms`, is to be recorded now: once, when it has lasted
    /// for [`LASTS_MS`].
    fn is_due(&mut self, trouble: Option<&Trouble>, now_ms: u64) -> bool {
        let Some(trouble) = trouble else {
            self.0 = None;
            return false;
        };
        let before = self.0.take().filter(|wrong| wrong.kind == trouble.kind);
        let wrong = self.0.insert(before.unwrap_or(Wrong {
            kind: trouble.kind,
            since_ms: now_ms,
            said: false,
        }));
        let due = !wrong.said && now_ms.saturating_sub(wrong.since_ms) >= LASTS_MS;
        wrong.said |= due;
        due
    }
}

impl AdbGateWatch {
    pub(super) fn new(gate: Option<Arc<dyn KeptGate>>) -> Self {
        Self {
            gate,
            threads: Mutex::default(),
            changed: AtomicBool::new(false),
            memory: Mutex::default(),
            steps: Mutex::default(),
        }
    }

    /// The steps whatever state the lock is in: one left behind would have the gate go by it still.
    fn steps(&self) -> std::sync::MutexGuard<'_, Steps> {
        self.steps
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Has the gate go by `loan` until what is given is dropped, and why it does not yet.
    fn lend(&self, gate: &dyn KeptGate, loan: Loan) -> (StepLoan<'_>, Option<Trouble>) {
        // Not under the lock: a gate that does not answer takes seconds.
        let (held, trouble) = match gate.lend(&loan) {
            Ok(held) => (Some(held), None),
            Err(trouble) => (None, Some(trouble)),
        };
        let mut steps = self.steps();
        let number = steps.next;
        steps.next += 1;
        steps.running.insert(number, Step { loan, held });
        let step = StepLoan {
            watch: self,
            number,
        };
        (step, trouble)
    }

    /// Tells `gate` each loan again that it does not go by: one it did not take before, and one another
    /// gate had taken.
    fn lend_again(&self, gate: &dyn KeptGate) {
        let untold = self
            .steps()
            .running
            .iter_mut()
            .filter_map(|(number, step)| {
                let stands = step.held.as_mut().is_some_and(|held| held.stands());
                (!stands).then(|| (*number, step.loan.clone()))
            })
            .collect::<Vec<_>>();
        for (number, loan) in untold {
            // Not under the lock either: a step that ends meanwhile waits for no gate, and what its loan
            // was told on goes right here.
            let Ok(held) = gate.lend(&loan) else {
                // Why was recorded when the step began, or is once the gate has been away for a while; of a
                // gate that came meanwhile and does not see the job nothing is.
                continue;
            };
            if let Some(step) = self.steps().running.get_mut(&number) {
                step.held = Some(held);
            }
        }
    }

    /// An instruction set or cleared `keys`: where one is a rule of the gate's, the next tick tells it.
    pub(super) fn settings_changed<'k>(&self, mut keys: impl Iterator<Item = &'k str>) {
        if keys.any(|key| matches!(key, MODE | ALLOW | CHECK_DEVICE_REGISTRATION)) {
            self.changed.store(true, Ordering::Release);
        }
    }
}

/// Starts the watch where the Runtime keeps a gate; a second call does nothing. Where it keeps none,
/// what an earlier start recorded of one is recorded empty, and nothing else is done.
pub(super) fn start(shared: &Arc<HostShared>) -> RuntimeHostResult<()> {
    if shared.adb_gate.gate.is_none() {
        return shared.forget_adb_gate();
    }
    let mut threads = lock(&shared.adb_gate.threads, HostLocation::RecordAdbGate)?;
    if !threads.is_empty() {
        return Ok(());
    }
    // A look at the gate may take seconds. A device question never waits behind it, and cannot
    // hold up a loan or the next look.
    type Watch = fn(&HostShared) -> RuntimeHostResult<()>;
    for (name, run) in [
        ("actingcommand-runtime-adb-gate-watch", watch_loop as Watch),
        ("actingcommand-runtime-adb-gate-devices", device_loop),
    ] {
        let watched = Arc::clone(shared);
        let started = thread::Builder::new().name(name.to_owned()).spawn(move || {
            let result = run(&watched);
            if let Err(error) = &result {
                watched.fatal.mark(error.clone())?;
            }
            result
        });
        let Ok(started) = started else {
            drop(threads);
            let error = RuntimeHostError::fatal(
                HostCode::RuntimeMonitorSpawnFailed,
                HostLocation::RecordAdbGate,
                RuntimeErrorCode::RuntimeHalted,
            );
            shared.fatal.mark(error.clone())?;
            return Err(error);
        };
        threads.push(started);
    }
    Ok(())
}

/// Joins the watch, which ends with the shutdown request.
pub(super) fn stop(shared: &HostShared) -> RuntimeHostResult<()> {
    let threads = std::mem::take(&mut *lock(
        &shared.adb_gate.threads,
        HostLocation::RecordAdbGate,
    )?);
    let mut result = Ok(());
    for thread in threads {
        result = result.and(join_runtime_thread(
            Some(thread),
            HostLocation::RecordAdbGate,
        ));
    }
    result
}

/// Only a failure the Runtime does not survive ends the watch early, and marks the Runtime.
fn watch_loop(shared: &HostShared) -> RuntimeHostResult<()> {
    while !shared.fatal.is_shutdown_requested() {
        shared.adb_gate_tick()?;
        thread::sleep(WATCH_TICK);
    }
    Ok(())
}

/// Serve one line at a time, dropping it on any failure. Report the first trouble until a new
/// line answers; a gate started anew gets the registered set at its very first question.
fn device_loop(shared: &HostShared) -> RuntimeHostResult<()> {
    let Some(gate) = &shared.adb_gate.gate else {
        return Ok(());
    };
    let mut reported = false;
    while !shared.fatal.is_shutdown_requested() {
        let trouble = match gate.device_queries() {
            Ok(mut line) => {
                reported = false;
                loop {
                    if shared.fatal.is_shutdown_requested() {
                        return Ok(());
                    }
                    let asked = match line.next(Instant::now() + WATCH_TICK) {
                        Ok(Some(asked)) => asked,
                        Ok(None) => continue,
                        Err(trouble) => break trouble,
                    };
                    let pause = || thread::sleep(REGISTRATION_PAUSE);
                    let ownership = shared.adb_device_ownership(asked, pause)?;
                    if shared.fatal.is_shutdown_requested() {
                        return Ok(());
                    }
                    if let Err(trouble) = line.answer(ownership) {
                        break trouble;
                    }
                }
            }
            Err(trouble) => trouble,
        };
        if shared.fatal.is_shutdown_requested() {
            return Ok(());
        }
        if !reported {
            let mut warning = Outcome::new(AdbGateCode::AdbGateRegistryUnavailable)
                .adb_gate_trouble(trouble.kind);
            if let Some(number) = trouble.os_error {
                warning = warning.os_error(number);
            }
            shared.record_adb_gate(warning)?;
            reported = true;
        }
        thread::sleep(WATCH_TICK);
    }
    Ok(())
}

/// What the gate says of itself and of what it judged, once it goes by `rules`.
fn asked(gate: &dyn KeptGate, rules: &Rules) -> Result<(Status, Counts), Trouble> {
    let status = |answer: Answer| match answer {
        Answer::Status(status) => Ok(*status),
        _ => Err(Trouble::of(AdbGateTrouble::Silent)),
    };
    let mut stands = status(gate.ask(Ask::Status)?)?;
    if stands.rules() != *rules {
        stands = status(gate.ask(Ask::JudgeBy {
            rules: rules.clone(),
        })?)?;
        if stands.rules() != *rules {
            return Err(Trouble::of(AdbGateTrouble::Silent));
        }
    }
    match gate.ask(Ask::Counts)? {
        Answer::Counts(counts) => Ok((stands, *counts)),
        _ => Err(Trouble::of(AdbGateTrouble::Silent)),
    }
}

/// What is wrong at a place of the gate's.
const fn wrong_at(place: &Place) -> Option<&Trouble> {
    match place {
        Place::Trouble(trouble) => Some(trouble),
        Place::Pending | Place::Held { .. } => None,
    }
}

/// Who was refused, and who would have been, how often by now. What found no row of its own in the gate
/// says nothing of either; that there is any is said beside the counts ([`COUNTS_INCOMPLETE`]).
fn totals(counts: &Counts) -> Totals {
    let mut totals = Totals::new();
    for row in &counts.rows {
        let Some(refusal) = row.refusal else {
            continue;
        };
        let who = Stranger::of(
            row.program.as_deref(),
            row.sha256.as_ref(),
            refusal,
            row.adb_refusal,
        );
        let total = totals.entry((who, row.passed)).or_default();
        if total.count == 0 || row.first_ms < total.first_ms {
            total.first_ms = row.first_ms;
        }
        total.count += row.count;
        if row.last_ms >= total.last_ms {
            total.last_ms = row.last_ms;
            total.program.clone_from(&row.program);
            total.class = row.class;
        }
    }
    totals
}

/// Whose adb servers the gate ended on other ports than adb's own.
fn closers(counts: &Counts) -> Closers<'_> {
    let mut closers = Closers::new();
    for row in &counts.closed {
        let (count, last) = closers
            .entry(Closer::of(&row.last))
            .or_insert((0, &row.last));
        *count += row.count;
        if row.last.at_ms >= last.at_ms {
            *last = &row.last;
        }
    }
    closers
}

/// Whether `who` is new to `known`, which knows it from here on. A full one begins anew.
fn is_new<T: Ord>(known: &mut BTreeSet<T>, who: T) -> bool {
    if known.len() >= KNOWN_PROGRAMS {
        known.clear();
    }
    known.insert(who)
}

impl HostShared {
    /// The registration, tried [`REGISTRATION_TRIES`] times at most with `pause` between two; none
    /// while somebody else has it all that time.
    fn registration_soon(
        &self,
        mut pause: impl FnMut(),
    ) -> RuntimeHostResult<Option<MutexGuard<'_, BTreeMap<InstanceId, RegisteredInstance>>>> {
        for tried in 0..REGISTRATION_TRIES {
            if tried > 0 {
                pause();
            }
            match self.registered_instances.try_lock() {
                Ok(registered) => return Ok(Some(registered)),
                Err(TryLockError::WouldBlock) => {}
                Err(TryLockError::Poisoned(_)) => {
                    return Err(lock_poison_error(HostLocation::RecordAdbGate));
                }
            }
        }
        Ok(None)
    }

    /// The same short registration lock as admission, removal and rebinding, waited for by `pause`
    /// and never for long. No pipe or device operation under it. A pause, a missing lease or a
    /// disconnected phone releases no binding.
    fn adb_device_ownership(
        &self,
        asked: AskedDevice,
        pause: impl FnMut(),
    ) -> RuntimeHostResult<DeviceOwnership> {
        let Some(registered) = self.registration_soon(pause)? else {
            return Ok(DeviceOwnership::Unknown);
        };
        let mut other = DeviceOwnership::Unmanaged;
        for instance in registered.values() {
            if instance.provenance() == ExecutionBackendProvenance::FixtureSimulation {
                continue;
            }
            let unresolved = instance.unresolved_emulator().is_some();
            if unresolved || instance.endpoint_pending() {
                // A stopped emulator has no assigned port. Do not guess one from its index.
                let stopped = !unresolved
                    && matches!(
                        instance.emulator_state,
                        actingcommand_contract::EmulatorRunningState::Off { .. }
                    );
                // Any other may be behind whatever may be a port of this machine. A phone on USB is
                // judged without it, and a host's name without a port that reads as a phone's serial
                // is no hole: the gate asks about that host's devices by their whole names too.
                if !stopped && asked.local_port {
                    other = DeviceOwnership::Unknown;
                }
                continue;
            }
            let Some(endpoint) = instance.bound_adb_endpoint() else {
                // Nothing says what this one is, so it may be any device.
                other = DeviceOwnership::Unknown;
                continue;
            };
            let bound = match endpoint.handset() {
                Some(HandsetEndpoint::Ios(_) | HandsetEndpoint::Unbound) => continue,
                Some(HandsetEndpoint::Bound(phone)) => AskedDevice::named(phone.serial().adb_arg()),
                // An explicit serial predating handset bindings is redacted in the host's
                // audit label. Only the provider's in-memory application target has its value.
                None if endpoint.serial_configured() => self
                    .execution()?
                    .external_runner_device(&instance.instance_alias)
                    .and_then(|device| AskedDevice::named(&device.address)),
                None if endpoint.host().parse::<std::net::Ipv6Addr>().is_ok() => {
                    AskedDevice::named(&format!("[{}]:{}", endpoint.host(), endpoint.port()))
                }
                None => AskedDevice::named(&format!("{}:{}", endpoint.host(), endpoint.port())),
            };
            let Some(bound) = bound else {
                other = DeviceOwnership::Unknown;
                continue;
            };
            if bound.token == asked.token {
                return Ok(DeviceOwnership::Managed);
            }
            // The same port behind another name of a host: nobody here can say that the two names are
            // not of one host, so it may be this device.
            if bound.same_port.is_some() && bound.same_port == asked.same_port {
                other = DeviceOwnership::Unknown;
            }
        }
        Ok(other)
    }

    /// The section in effect; a failure of it is the Runtime's, since every change of it is checked.
    fn adb_gate_section(&self) -> RuntimeHostResult<AdbGateConfig> {
        lock(&self.runtime_config, ConfigHostLocation::ReadRuntimeConfig)?
            .adb_gate()
            .map_err(|failure| {
                RuntimeHostError::fatal(
                    failure.failure_code(),
                    ConfigHostLocation::ReadRuntimeConfig,
                    RuntimeErrorCode::RuntimeHalted,
                )
                .with_outcome_values(|outcome| failure.with_values(outcome))
            })
    }

    /// A gate in another session must be able to identify the job, even one that takes over later.
    /// Refuse before lending or starting if no such job could be made. A gate that does not answer
    /// for a globally named job is told again by the watch. Either trouble is a warning under `links`.
    pub(super) fn step_at_gate(
        &self,
        operation_label: &str,
        runner: &str,
        device: Option<&str>,
        links: &EventLinksDraft,
    ) -> Result<StepAtGate<'_>, RequestFailure> {
        let Some(gate) = &self.adb_gate.gate else {
            return Ok(StepAtGate::NoGate);
        };
        let named = NamedProcessTree::new().and_then(|job| match job.session_alone() {
            Some(number) => Err(ProcessTreeSystemError::Os(number)),
            None => Ok(job),
        });
        let (at_gate, trouble) = match named {
            Ok(job) => {
                let (loan, trouble) = self.adb_gate.lend(
                    gate.as_ref(),
                    Loan {
                        job: job.number(),
                        device: device.map(str::to_owned),
                    },
                );
                (StepAtGate::Named { _loan: loan, job }, trouble)
            }
            Err(error) => {
                let os_error = match error {
                    ProcessTreeSystemError::Os(number) => Some(number),
                    ProcessTreeSystemError::Io(_) | ProcessTreeSystemError::Unsupported => None,
                };
                let unnamed = Trouble::of(AdbGateTrouble::JobUnnamed).with_os_error(os_error);
                (StepAtGate::Refused { os_error }, Some(unnamed))
            }
        };
        if let Some(trouble) = trouble {
            let untold = trouble
                .step_untold()
                .pack_operation_id(operation_label)
                .external_runner(runner);
            self.warn_external_step(untold, links.clone())?;
        }
        Ok(at_gate)
    }

    /// One tick: what the gate does not know of the external steps that run, and a look at the gate when
    /// one is due, or when an instruction changed its rules.
    fn adb_gate_tick(&self) -> RuntimeHostResult<()> {
        let Some(gate) = &self.adb_gate.gate else {
            return Ok(());
        };
        self.adb_gate.lend_again(gate.as_ref());
        let now_ms = self.monotonic_ms()?;
        let changed = self.adb_gate.changed.swap(false, Ordering::AcqRel);
        {
            let mut memory = lock(&self.adb_gate.memory, HostLocation::RecordAdbGate)?;
            if !changed && now_ms < memory.next_look_ms {
                return Ok(());
            }
            memory.next_look_ms = now_ms.saturating_add(LOOK_MS);
        }
        let section = self.adb_gate_section()?;
        // Not under the lock: a gate that does not answer takes seconds.
        let seen = asked(gate.as_ref(), &section.rules);
        let mut memory = lock(&self.adb_gate.memory, HostLocation::RecordAdbGate)?;
        let said = match &seen {
            Ok((status, counts)) => {
                self.record_what_the_gate_did(gate.as_ref(), &mut memory, (status, counts), now_ms)?
            }
            Err(trouble) => Err(trouble.clone()),
        };
        match (seen, said) {
            (Ok((status, counts)), Ok(())) => {
                self.record_how_the_gate_stands(&mut memory, &status, &counts, now_ms)
            }
            (_, Err(trouble)) | (Err(trouble), Ok(())) => {
                self.record_a_silent_gate(&mut memory, section.server_port, &trouble, now_ms)
            }
        }
    }

    /// Records what the gate has to say and tells it so; its trouble where it does not hear that, and
    /// then it says it again. How much it had no room for it goes on counting while its tables are full,
    /// at every refusal of a program new to them: that is recorded, and told to be, once in [`COUNTS_MS`].
    fn record_what_the_gate_did(
        &self,
        gate: &dyn KeptGate,
        memory: &mut Memory,
        (status, counts): (&Status, &Counts),
        now_ms: u64,
    ) -> RuntimeHostResult<Result<(), Trouble>> {
        for news in &counts.news {
            if let News::Refused(refused) = news {
                let who = Stranger::of(
                    refused.program.as_deref(),
                    refused.sha256.as_ref(),
                    refused.refusal,
                    refused.adb_refusal,
                );
                // The same program from another place: it is counted, not said once more.
                if !is_new(&mut memory.said, who) {
                    continue;
                }
            }
            if let News::Closed { server, .. } = news {
                // The same here; one on the gate's own port is said each time, since the gate took that
                // port with it.
                if server.port != status.port && !is_new(&mut memory.closers, Closer::of(server)) {
                    continue;
                }
                memory.closed = true;
            }
            self.record_adb_gate(news.outcome(status))?;
        }
        let lost = if now_ms >= memory.next_lost_ms {
            counts.news_lost
        } else {
            0
        };
        if lost > 0 {
            memory.next_lost_ms = now_ms.saturating_add(COUNTS_MS);
            self.record_adb_gate(
                Outcome::new(AdbGateCode::AdbGateNewsLost)
                    .pid(status.process_id)
                    .count(lost),
            )?;
        }
        if counts.news.is_empty() && lost == 0 {
            return Ok(Ok(()));
        }
        let recorded = Ask::Recorded {
            news: u64::try_from(counts.news.len()).unwrap_or(u64::MAX),
            lost,
        };
        Ok(gate.ask(recorded).map(|_| ()))
    }

    /// Records what is wrong with the gate that answers, who was refused again, and how it stands.
    fn record_how_the_gate_stands(
        &self,
        memory: &mut Memory,
        status: &Status,
        counts: &Counts,
        now_ms: u64,
    ) -> RuntimeHostResult<()> {
        let stand = wrong_at(&status.stand);
        if memory.stand.is_due(stand, now_ms)
            && let Some(trouble) = stand
        {
            self.record_adb_gate(trouble.not_standing())?;
        }
        let server = wrong_at(&status.server);
        if memory.server.is_due(server, now_ms)
            && let Some(trouble) = server
        {
            self.record_adb_gate(trouble.server_unready())?;
        }

        let which = Some((status.process_id, status.began_ms));
        if memory.gate != which {
            memory.gate = which;
            memory.counted.clear();
            memory.closed_counted.clear();
            memory.named.clear();
        }
        let (totals, closers) = (totals(counts), closers(counts));
        let due_ms = *memory
            .next_counts_ms
            .get_or_insert(now_ms.saturating_add(COUNTS_MS));
        let due = now_ms >= due_ms;
        if due {
            memory.next_counts_ms = Some(now_ms.saturating_add(COUNTS_MS));
            self.record_refused_again(memory, &totals)?;
            self.record_closed_again(memory, &closers)?;
        }
        let incomplete = counts.rest.is_some();
        let mut rows = vec![standing_row(status, &totals, incomplete, &closers)];
        let mut new = std::mem::take(&mut memory.closed);
        for (who, total) in refused_last(&totals) {
            rows.push(refused_row(who, total));
            new |= memory.named.insert(who.clone());
        }
        self.record_adb_gate_rows(rows, due || new)
    }

    /// One record for each program that was refused, or let through though it does not pass, more often
    /// than was recorded: the ones that grew most apart, the others together.
    fn record_refused_again(&self, memory: &mut Memory, totals: &Totals) -> RuntimeHostResult<()> {
        let mut grown = totals
            .iter()
            .filter_map(|(who, total)| {
                let before = memory.counted.get(who).copied().unwrap_or(0);
                // One that was refused once has its record already.
                let news = total.count > before && (who.1 || total.count > 1);
                news.then_some((total.count - before, who, total))
            })
            .collect::<Vec<_>>();
        grown.sort_by_key(|(growth, _, _)| std::cmp::Reverse(*growth));
        let others = grown.split_off(grown.len().min(COUNTED_APART));
        for (_, (who, passed), total) in &grown {
            let mut outcome = refused_again(*passed)
                .adb_gate_refusal(who.refusal)
                .count(total.count)
                .at_unix_ms(total.last_ms);
            if let Some(refusal) = who.adb_refusal {
                outcome = outcome.adb_refusal(refusal);
            }
            if let Some(program) = &total.program {
                outcome = outcome.program(program);
            }
            self.record_adb_gate(outcome)?;
        }
        for passed in [false, true] {
            let of_them = others
                .iter()
                .filter(|(_, who, _)| who.1 == passed)
                .map(|(_, _, total)| *total)
                .collect::<Vec<_>>();
            if let Some(last_ms) = of_them.iter().map(|total| total.last_ms).max() {
                let count = of_them.iter().map(|total| total.count).sum::<u64>();
                self.record_adb_gate(refused_again(passed).count(count).at_unix_ms(last_ms))?;
            }
        }
        memory.counted = totals
            .iter()
            .map(|(who, total)| (who.clone(), total.count))
            .collect();
        Ok(())
    }

    /// The same of the programs whose adb servers were ended on other ports: one record for each of which more
    /// were than was recorded, the ones that grew most apart, the others together.
    fn record_closed_again(
        &self,
        memory: &mut Memory,
        closers: &Closers<'_>,
    ) -> RuntimeHostResult<()> {
        let mut grown = closers
            .iter()
            .filter_map(|(who, (count, last))| {
                let before = memory.closed_counted.get(who).copied().unwrap_or(0);
                // One that was ended once has its record already.
                let news = *count > before && *count > 1;
                news.then_some((count.saturating_sub(before), *count, *last))
            })
            .collect::<Vec<_>>();
        grown.sort_by_key(|(growth, _, _)| std::cmp::Reverse(*growth));
        let others = grown.split_off(grown.len().min(COUNTED_APART));
        for (_, count, last) in &grown {
            self.record_adb_gate(
                closed_again(*count, last.at_ms)
                    .program(&last.program)
                    .adb_port(last.port),
            )?;
        }
        if let Some(last_ms) = others.iter().map(|(_, _, last)| last.at_ms).max() {
            let count = others.iter().map(|(_, count, _)| count).sum::<u64>();
            self.record_adb_gate(closed_again(count, last_ms))?;
        }
        memory.closed_counted = closers
            .iter()
            .map(|(who, (count, _))| (who.clone(), *count))
            .collect();
        Ok(())
    }

    /// The gate gave no answer: once that has lasted it is recorded, and the row says so.
    fn record_a_silent_gate(
        &self,
        memory: &mut Memory,
        server_port: u16,
        trouble: &Trouble,
        now_ms: u64,
    ) -> RuntimeHostResult<()> {
        if !memory.stand.is_due(Some(trouble), now_ms) {
            return Ok(());
        }
        self.record_adb_gate(trouble.not_standing())?;
        let mut row = Row::from([
            ("answers".to_owned(), FactScalar::Boolean(false)),
            ("server_port".to_owned(), integer(u64::from(server_port))),
        ]);
        put_place(&mut row, "stand", &Place::Trouble(trouble.clone()));
        self.record_adb_gate_rows(vec![row], false)
    }

    /// One `runtime.lifecycle_observed` record of `outcome`, whose category is its severity, in the phase
    /// `device_state_observed`, which takes any outcome; it names no instance. A warning is a line of the
    /// daemon's log too. It is no `runtime.failed`: most of these are no failure, and one of those without
    /// an instance ends every fact that lists that type in its `invalidate_on`.
    fn record_adb_gate(&self, outcome: Outcome) -> RuntimeHostResult<()> {
        if outcome.category() > Category::Info {
            self.fatal.report_warning(&outcome);
        }
        let recorded = self.events.system_links().and_then(|links| {
            self.append_event_raw(
                // The envelope derives the record's severity from the outcome's category.
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                links,
                RuntimePayloadDraft::lifecycle_observed(
                    self.owner_epoch,
                    RuntimeLifecyclePhase::DeviceStateObserved { outcome },
                    AuditInput::new(),
                ),
            )
        });
        self.unless_fatal(recorded.map(|_| ()))
    }

    /// Records `rows`, how the gate stands and who was refused last, where they say something else than
    /// the ones before. Whom they name and how often anything happened ([`COUNTED`]) alone counts only `now`.
    fn record_adb_gate_rows(&self, rows: Vec<Row>, now: bool) -> RuntimeHostResult<()> {
        let stored = lock(&self.runtime_facts, HostLocation::RecordAdbGate)?
            .get(&RuntimeFactScope::Runtime, ADB_GATE_FACT_KEY)
            .cloned();
        let stands = |rows: &[Row]| {
            let mut row = rows.first().cloned().unwrap_or_default();
            row.retain(|member, _| !COUNTED.contains(&member.as_str()));
            row
        };
        let same = stored.as_ref().is_some_and(|record| match &record.value {
            FactValue::RecordList(before) => {
                *before == rows || (!now && stands(before) == stands(&rows))
            }
            _ => false,
        });
        if same {
            return Ok(());
        }
        self.record_adb_gate_fact(rows, stored.map(|record| record.observed_at_unix_ms))
    }

    /// What an earlier start recorded of a gate is recorded empty where the Runtime keeps none.
    fn forget_adb_gate(&self) -> RuntimeHostResult<()> {
        let stored = lock(&self.runtime_facts, HostLocation::RecordAdbGate)?
            .get(&RuntimeFactScope::Runtime, ADB_GATE_FACT_KEY)
            .cloned();
        match stored {
            Some(record) if !matches!(&record.value, FactValue::RecordList(rows) if rows.is_empty()) => {
                self.record_adb_gate_fact(Vec::new(), Some(record.observed_at_unix_ms))
            }
            _ => Ok(()),
        }
    }

    /// Records `rows`, observed now and after the record before it.
    fn record_adb_gate_fact(
        &self,
        rows: Vec<Row>,
        before_unix_ms: Option<u64>,
    ) -> RuntimeHostResult<()> {
        let now = self.runtime_clock_sample()?.unix_ms;
        let recorded = self.record_runtime_fact(RuntimeFactRecord {
            scope: RuntimeFactScope::Runtime,
            key: ADB_GATE_FACT_KEY.to_owned(),
            value: FactValue::RecordList(rows),
            observed_at_unix_ms: before_unix_ms
                .map_or(now, |before| now.max(before.saturating_add(1))),
            source: OriginModule::Runtime,
            ttl_ms: None,
        });
        self.unless_fatal(recorded.map(|_| ()))
    }

    /// `done`, but a failure the Runtime survives is a line of the daemon's log and the watch goes on.
    fn unless_fatal(&self, done: RuntimeHostResult<()>) -> RuntimeHostResult<()> {
        match done {
            Err(error) if !error.is_fatal() => {
                self.fatal.report_warning(&error.outcome());
                Ok(())
            }
            done => done,
        }
    }
}

/// The record of who was refused again, or let through again since the gate only observes.
fn refused_again(passed: bool) -> Outcome {
    Outcome::new(if passed {
        AdbGateCode::AdbGateRefusalsObserved
    } else {
        AdbGateCode::AdbGateRefusalsCounted
    })
}

/// The record of whose adb servers were ended again on other ports, `count` by now, the last at `at_ms`.
fn closed_again(count: u64, at_ms: u64) -> Outcome {
    Outcome::new(AdbGateCode::AdbGateClosesCounted)
        .count(count)
        .at_unix_ms(at_ms)
}

fn integer(number: u64) -> FactScalar {
    FactScalar::Integer(i64::try_from(number).unwrap_or(i64::MAX))
}

/// Writes who has a place of the gate's, in the words of the gate's own answer.
fn put_place(row: &mut Row, name: &str, place: &Place) {
    let mut process = None;
    let is = match place {
        Place::Pending => "pending",
        Place::Held { process_id } => {
            process = Some(*process_id);
            "held"
        }
        Place::Trouble(trouble) => {
            process = trouble.process_id;
            row.insert(
                format!("{name}_trouble"),
                FactScalar::String(trouble.kind.as_str().to_owned()),
            );
            "trouble"
        }
    };
    row.insert(name.to_owned(), FactScalar::String(is.to_owned()));
    if let Some(process) = process {
        row.insert(format!("{name}_process_id"), integer(u64::from(process)));
    }
}

/// The [`NAMED_LAST`] that were refused last, the last one first.
fn refused_last(totals: &Totals) -> Vec<(&Stranger, &Total)> {
    let mut refused = totals
        .iter()
        .filter(|((_, passed), _)| !passed)
        .map(|((who, _), total)| (who, total))
        .collect::<Vec<_>>();
    refused.sort_by_key(|(_, total)| std::cmp::Reverse(total.last_ms));
    refused.truncate(NAMED_LAST);
    refused
}

/// The fact's row of one that was refused (`contracts/runtime-fact-store.md`, `provider.adb_gate`):
/// `program` and `sha256` as an entry of `adb_gate.allow` takes them. What nobody could tell is left out.
fn refused_row(who: &Stranger, total: &Total) -> Row {
    let text = |text: &str| FactScalar::String(text.to_owned());
    let mut row = Row::from([
        ("refusal".to_owned(), text(who.refusal.as_str())),
        (
            "first_refused_at_unix_ms".to_owned(),
            FactScalar::TimestampMs(total.first_ms),
        ),
        (
            LAST_REFUSED_AT.to_owned(),
            FactScalar::TimestampMs(total.last_ms),
        ),
        (REFUSED_REQUESTS.to_owned(), integer(total.count)),
    ]);
    if let Some(program) = &total.program {
        row.insert("program".to_owned(), text(&program.to_string_lossy()));
    }
    if let Some(sha256) = &who.sha256 {
        row.insert("sha256".to_owned(), text(&format!("sha256:{sha256}")));
    }
    if let Some(refusal) = who.adb_refusal {
        row.insert("adb_refusal".to_owned(), text(refusal.as_str()));
    }
    if let Some(class) = total.class {
        row.insert("request".to_owned(), text(class.as_str()));
    }
    row
}

/// The fact's first row of a gate that answers (`contracts/runtime-fact-store.md`, `provider.adb_gate`);
/// `incomplete` where it judged more than `totals` can say.
fn standing_row(status: &Status, totals: &Totals, incomplete: bool, closers: &Closers<'_>) -> Row {
    let refused = totals
        .iter()
        .filter(|((_, passed), _)| !passed)
        .map(|((who, _), total)| (who, total))
        .collect::<Vec<_>>();
    // One program is one, for however many reasons it was refused.
    let programs = refused
        .iter()
        .map(|(who, _)| (&who.name, &who.sha256))
        .collect::<BTreeSet<_>>()
        .len();
    let requests = refused.iter().map(|(_, total)| total.count).sum::<u64>();
    let mut row = Row::from([
        ("answers".to_owned(), FactScalar::Boolean(true)),
        (
            "server_port".to_owned(),
            integer(u64::from(status.server_port)),
        ),
        (
            "mode".to_owned(),
            FactScalar::String(status.mode.word().to_owned()),
        ),
        (
            "check_device_registration".to_owned(),
            FactScalar::Boolean(status.check_device_registration),
        ),
        (
            "allowed_programs".to_owned(),
            integer(status.allow.len() as u64),
        ),
        (
            "server_started".to_owned(),
            FactScalar::Boolean(status.server_started),
        ),
        (
            "began_at_unix_ms".to_owned(),
            FactScalar::TimestampMs(status.began_ms),
        ),
        ("refused_programs".to_owned(), integer(programs as u64)),
        (REFUSED_REQUESTS.to_owned(), integer(requests)),
        (
            COUNTS_INCOMPLETE.to_owned(),
            FactScalar::Boolean(incomplete),
        ),
        (CLOSED_SERVERS.to_owned(), integer(status.closed.count)),
        (
            "left_servers".to_owned(),
            integer(status.left_servers.len() as u64),
        ),
    ]);
    put_place(&mut row, "stand", &status.stand);
    put_place(&mut row, "server", &status.server);
    if let Some(last_ms) = refused.iter().map(|(_, total)| total.last_ms).max() {
        row.insert(LAST_REFUSED_AT.to_owned(), FactScalar::TimestampMs(last_ms));
    }
    let text = |text: &str| FactScalar::String(text.to_owned());
    let elsewhere = closers.values().max_by_key(|(_, last)| last.at_ms);
    // The gate's own answer has the time of the last one it said; the further ones are in its counts.
    let said = status.closed.last.as_ref().map(|last| last.at_ms);
    if let Some(last_ms) = said.max(elsewhere.map(|(_, last)| last.at_ms)) {
        row.insert(LAST_CLOSED_AT.to_owned(), FactScalar::TimestampMs(last_ms));
    }
    if let Some((count, last)) = elsewhere {
        let program = text(&last.program.to_string_lossy());
        row.insert(ELSEWHERE_PROGRAM.to_owned(), program);
        row.insert(ELSEWHERE_SERVERS.to_owned(), integer(*count));
        row.insert(ELSEWHERE_PORT.to_owned(), integer(u64::from(last.port)));
        row.insert(ELSEWHERE_AT.to_owned(), FactScalar::TimestampMs(last.at_ms));
    }
    if let Some(protected) = status.protected_elsewhere.first() {
        for (member, number) in [
            (
                "protected_elsewhere",
                status.protected_elsewhere.len() as u64,
            ),
            ("protected_elsewhere_port", u64::from(protected.port)),
            (
                "protected_elsewhere_process_id",
                u64::from(protected.process_id),
            ),
        ] {
            row.insert(member.to_owned(), integer(number));
        }
    }
    if let Some(left) = named_of(&status.left_servers) {
        let trouble = &left.trouble;
        row.insert(
            "left_server_trouble".to_owned(),
            text(trouble.kind.as_str()),
        );
        if let Some(program) = &trouble.program {
            let program = text(&program.to_string_lossy());
            row.insert("left_server_program".to_owned(), program);
        }
        if let Some(port) = left.port {
            row.insert("left_server_port".to_owned(), integer(u64::from(port)));
        }
    }
    row
}

/// The one of the servers the gate left that the row names: one that is another program's for sure before
/// one nobody can tell, else the first.
fn named_of(left: &[LeftServer]) -> Option<&LeftServer> {
    left.iter()
        .find(|server| server.trouble.kind != AdbGateTrouble::ElsewhereUntold)
        .or(left.first())
}

#[cfg(test)]
impl RuntimeHost {
    /// Test only: one tick, as the watch's thread runs it.
    pub(crate) fn adb_gate_tick_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(HostLocation::RecordAdbGate)?
            .adb_gate_tick()
    }

    /// Test only: has the gate go by `loan`, as a step that begins does, runs `during` with why it does not
    /// yet, and ends the step.
    pub(crate) fn lend_at_gate_for_test(
        &self,
        loan: Loan,
        during: impl FnOnce(Option<AdbGateTrouble>),
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::RecordAdbGate)?;
        let gate = shared.adb_gate.gate.as_deref().expect("a gate");
        let (step, trouble) = shared.adb_gate.lend(gate, loan);
        during(trouble.map(|trouble| trouble.kind));
        drop(step);
        Ok(())
    }

    /// Test only: what the Runtime answers the gate of `asked` while the caller has the registration for
    /// the first `held_for` pauses, and how long it paused in all; no pause is really waited out.
    pub(crate) fn device_ownership_for_test(
        &self,
        asked: AskedDevice,
        held_for: u32,
    ) -> RuntimeHostResult<(DeviceOwnership, Duration)> {
        let shared = self.shared_ref(HostLocation::RecordAdbGate)?;
        let registration = || lock(&shared.registered_instances, HostLocation::RecordAdbGate);
        let mut held = (held_for > 0).then(registration).transpose()?;
        let mut pauses = 0;
        let ownership = shared.adb_device_ownership(asked, || {
            pauses += 1;
            if pauses >= held_for {
                drop(held.take());
                // A thread of the Runtime's own that has it just then is done with it.
                drop(registration());
            }
        })?;
        Ok((ownership, REGISTRATION_PAUSE * pauses))
    }

    /// Test only: how the gate stands and who was refused last as the store holds it; `None` without a
    /// record.
    pub(crate) fn adb_gate_rows_for_test(&self) -> RuntimeHostResult<Option<Vec<Row>>> {
        let shared = self.shared_ref(HostLocation::RecordAdbGate)?;
        let facts = lock(&shared.runtime_facts, HostLocation::RecordAdbGate)?;
        Ok(facts
            .get(&RuntimeFactScope::Runtime, ADB_GATE_FACT_KEY)
            .map(|record| match &record.value {
                FactValue::RecordList(rows) => rows.clone(),
                other => panic!("a record list: {other:?}"),
            }))
    }
}

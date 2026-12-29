// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #501 S4 (`contracts/linear-steps.md`, "External steps"; the coordinator's rulings E5
//! to E8, H2, H3 and PR3 to PR5): the host's half of an external step of the `lent` form and
//! (Workflow #501 P2, "The proxy" below) of the `proxy` form. The kernel orders the step and asks
//! the run's runtime
//! (`RuntimeContainedTask::external_step`, in `contained_task.rs`); this module holds what that
//! answer is made of.
//!
//! - **The run of the program** ([`run_lent_step`]): the runner's program starts in a process tree
//!   of its own (`actingcommand_device::run_process_tree`, its standard input and output the
//!   channel of the line protocol, `contracts/external-proxy.md`). The Runtime greets it (`hello`:
//!   the protocol, a nonce made for this run, `lent`, the probe's level) and waits at most the
//!   runner's `handshake_ms` from the start (fix round 1: the configuration's, 30 s when it names
//!   none), or the step's limit when that is shorter, for its `ready`, which carries the nonce back
//!   with its own name and version and its engine's version. Only then is the device lent
//!   ([`LendDevice`]): the instance's own session is closed, and a close that is not confirmed
//!   lends nothing. Fix round 1 (the coordinator's seventh item): once the close is confirmed the
//!   Runtime writes the handshake's third step, `begin`; the program touches the device only after
//!   it. After the handshake a `lent` stream carries the probe's `event` and `image` messages
//!   alone; anything else is a protocol error, the tree is ended and nothing more is read. The
//!   step's limit (the least of the configuration's `max_ms` of the runner, the step's own and,
//!   fix round 1, the time the run has left before its deadline less [`DEADLINE_MARGIN`]), the
//!   run's stop (its deadline, a person's pause whose drain timed out, a stop of the run, the
//!   host's shutdown, and fix round 1 a key that is no longer the run's) and every failed
//!   handshake or protocol end the whole tree, whose job is then confirmed empty; a tree that
//!   cannot be confirmed empty is [`StepDisposition::TreeUnconfirmed`], which fences its instance
//!   alone.
//! - **Why it failed** (fix round 1, the review's third finding): a handshake that failed names
//!   how ([`ExternalHandshakeFailure`]) and, when the program exited first, its exit code; a start
//!   that failed names where ([`ExternalRunStage`]) and the system's error; a wait or a read that
//!   failed names which and the system's error; a tree not confirmed empty how many processes the
//!   last count found. The first bytes the program wrote before a failed handshake or a refused
//!   frame are kept as a bounded excerpt, an attachment of this machine's ledger only.
//! - **The probe** ([`ProbeKeeper`]): the events the program sends are kept, one line each, in
//!   one streamed attachment a step (a `report.text` artifact of the run, its redaction state
//!   pending): a header line, then each event with its number, the time the Runtime received it
//!   (Unix milliseconds and milliseconds since the step's start), the sender's own time, its topic,
//!   the run's last frame and its bytes as they came (a JSON string when they are UTF-8 and the
//!   line fits a diagnostic record's bound, else base64, marked so). At most the runner's
//!   `probe.max_events` events and `probe.max_bytes` bytes are kept; past either nothing more is
//!   kept, each message still counted, and one warning says so. This build keeps no images: a
//!   runner whose level is `frames` is greeted with `events` (one warning), and each image is read,
//!   checked, counted and dropped. Fix round 1: an event whose frame is whole but whose body is
//!   over an event's bound is not kept and counted as dropped, the program going on; a stream
//!   that ended inside a message leaves the probe incomplete (that message counted as one event
//!   received and dropped).
//! - **The lent device** ([`ExternalSteps`]): from the start of the program to the end of its
//!   tree the instance is marked lent. A keyless read-only observation of it is refused
//!   (`device_lent_external`) and the monitor's probe of it waits; every other path that opens a
//!   session waits for the run's key, which the run holds, as before. Fix round 1: the run's lease
//!   is marked lent too, so that a pre-emption waits for the end of the tree as it waits for a
//!   destructive step ([`HostShared::lend_instance`]); and a tree not confirmed empty keeps the
//!   instance marked lent until its fence is lifted ([`LentInstance::hold_until_unfenced`]).
//!   External runners R2: in either form such a tree also keeps the instance's copy of the runner
//!   in use until then, with the fence itself (`HostShared::fence_unconfirmed_tree`), so no change
//!   of the external runners gives that copy to another application (`runner_change.rs`).
//! - **The arguments** ([`fill_argument`]): the configuration's fixed arguments first, then the
//!   step's own, each placeholder filled: `{adb_path}` (since 0.12.194 the adb guard, never the
//!   instance's own adb, `external_adb.rs`) and `{device_address}` from the instance's
//!   binding, `{work_dir}` the runner's own folder under the state root's private area (External
//!   runners R2: by its entry's identifier, so each copy of a program has its own),
//!   `{var:<name>}` the run's value of a `choice` (its text) or an `integer` (in decimal) variable.
//!   A filled value that holds `://` or a NUL character, or a variable of which the run holds no
//!   such value, refuses the step before anything starts.
//! - **The proxy** (Workflow #501 P2, [`run_proxy_step`]): a runner whose `device_access` is
//!   `proxy` reaches no device. Its program is greeted as a `lent` one is, with the opaque device
//!   id made for this run, and once its `ready` is checked the run serves its requests, one at a
//!   time on the run's own worker thread, with no endpoint, no token and no thread of its own: no
//!   session is closed and nothing is lent (`contracts/external-proxy.md` has no `begin` for this
//!   form). Every request goes through [`ProxyService`], whose host is the run's own capture and
//!   input exit (its stop, deadline and pause, the fence, the run's key, the
//!   intents and outcomes), never the device layer. A capture's answer is the device's own frame
//!   under an id made for the step, from 1; a capture sooner than the runner's
//!   `capture_interval_ms` after the last one is answered once it has passed, the run's stop and
//!   the step's limit read at least every 25 ms meanwhile. Fix round 1 (the review's first and
//!   seventh findings): what the program writes while a capture waits is taken as it comes, its
//!   probe messages into the probe and bytes out of the protocol ending the step there; its next
//!   request, once whole, is held unserved and nothing past it is read until the capture is
//!   answered, so at most one frame waits. An input must name the last frame handed and lie
//!   within it: another frame is answered `refused` and ends the step
//!   (`external_proxy_input_frame_stale`), a point outside it ends the stream (`value_invalid`).
//!   Fix round 1 (the fourth finding): an application's action answered `ok` leaves no frame
//!   handed, so an input before the next capture is such an input. A key outside the key
//!   vocabulary, or an input the instance's backend cannot send, is answered `unsupported` and the
//!   step goes on. A gate that refuses a request is answered `refused` and ends the step with that
//!   gate's own failure; fix round 1 (the sixth finding): only a gate that does not stop the run
//!   (the fence) has its `refused` written, the run's own stop ending the tree
//!   without an answer, and (the third finding) a `refused` the program does not take changes
//!   nothing. Any other answer it does not take ends the serving: its exit within
//!   [`FINAL_READ_BOUND`] ends the step as its exit does, else the write's failure does. While the
//!   program is awaited the run's stop and the step's limit are read at least every 25 ms; once
//!   either came nothing more is read or served, and the tree is ended. Fix round 1 (the fifth
//!   finding): a step whose program had an input sent or an application's action done says so
//!   ([`LentRun::device_moved`]), and the host drops the instance's page fact.

use super::*;
use actingcommand_contract::external_proxy::{
    Action, Answer, AnswerResult, Event, FrameImage, Image, Inbound, MAGIC, MAX_BODY_BYTES,
    MAX_HEADER_BYTES, OversizedEvent, PREFIX_BYTES, Ready, Refusal, Request, ServerState,
    WireFrame, read_frame,
};
use actingcommand_contract::{
    ExternalHandshake, ExternalHashCheck, ExternalProbeLevel, ExternalProbeSummary,
    ExternalProxyCounts, ExternalStepOutput, ExternalStepResult, MAX_TASK_DIAGNOSTIC_RECORD_BYTES,
};
use actingcommand_device::{
    PROCESS_TREE_CONFIRM_BOUND, ProcessTreeChannel, ProcessTreeChannelIo, ProcessTreeChannelRead,
    ProcessTreeChannelWrite, ProcessTreeEnd, ProcessTreeOutput, ProcessTreeRequest,
    ProcessTreeStartFailure, ProcessTreeStartStep, ProcessTreeStdio, ProcessTreeSystem,
    ProcessTreeSystemError, run_process_tree,
};
use actingcommand_execution_kernel::{
    ExternalArgument, ExternalHandshakeFailure, ExternalRunStage, ExternalStepAnswer,
};
use std::cell::Cell;

/// Fix round 1 (the review's sixth finding, its first point; the coordinator's eighth item): how
/// much of the run's time before its deadline a step's limit leaves free, the bound the end of a
/// process tree takes to confirm it empty. A program at its limit is then ended, and its tree
/// confirmed, before the run's deadline: it never runs past the package's timeout, and an exit
/// with 0 just before its limit leaves the run time to go on. A run that has less left starts no
/// program (`external_run_timed_out`).
pub(crate) const DEADLINE_MARGIN: Duration = PROCESS_TREE_CONFIRM_BOUND;

/// The most bytes of the program's standard error kept as the step's attachment (E8); what is
/// past them is read and dropped, and the result says the output was cut.
pub(crate) const ERROR_OUTPUT_LIMIT: usize = 256 * 1024;

/// The most bytes of a refused stream kept as its excerpt, from where the refused frame began;
/// fix round 1: also of what a program wrote before its handshake failed, from its first byte.
pub(crate) const PROTOCOL_EXCERPT_BYTES: usize = 256;

/// The schema of the probe attachment's header line.
pub(crate) const PROBE_SCHEMA: &str = "actingcommand.runtime.external-probe.v1";

/// One turn's wait for what the program writes (the poll of the process tree's runner).
const TURN_READ: Duration = Duration::from_millis(25);

/// How long the read after the program's own exit waits at most for what it wrote last.
const FINAL_READ_BOUND: Duration = Duration::from_secs(2);

/// Workflow #501 P2: how long the Runtime tries to write a `refused` answer before it ends the
/// program: an answer to a program whose step ends anyway, never a wait for it.
const REFUSED_WRITE_BOUND: Duration = Duration::from_secs(2);

/// The folder of every runner's working directory, under the state root's private area.
const WORK_FOLDER: &str = "external-runners";

/// What marks a place on another machine: no filled argument holds it.
const URL_MARK: &str = "://";

/// How an instance is marked lent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LendState {
    /// A run's program runs on it now.
    Running,
    /// Fix round 1 (the review's second finding): the tree of a program that ran on it could not
    /// be confirmed empty and the instance was fenced: it stays lent while that fence holds.
    UntilUnfenced,
}

/// The host's state of external steps: where each runner's working directory is, and the
/// instances whose device a run lends to a runner now (memory only).
pub(super) struct ExternalSteps {
    /// `<state root>\private`.
    private_root: PathBuf,
    /// Since 0.12.194: the install root whose Tools hold the adb guard (`external_adb.rs`).
    install_root: Option<PathBuf>,
    /// Since 0.12.194: where the machine's adb server is read (`external_adb.rs`).
    adb_server: super::external_adb::AdbServerSource,
    lent: Mutex<BTreeMap<InstanceId, LendState>>,
    /// External runners R2, tests only: what the steps' programs are started among in place of this
    /// machine's processes.
    #[cfg(test)]
    process_tree_for_test: Mutex<Option<TestProcessTree>>,
}

/// External runners R2, tests only: the processes a test gives the host's external steps.
#[cfg(test)]
pub(crate) type TestProcessTree = Arc<dyn ProcessTreeSystem + Send + Sync>;

/// External runners R2, tests only: `given` as a run of a step's program takes it.
#[cfg(test)]
pub(super) fn process_tree_of_test(given: &TestProcessTree) -> &dyn ProcessTreeSystem {
    &**given
}

impl ExternalSteps {
    pub(super) fn new(
        private_root: PathBuf,
        install_root: Option<PathBuf>,
        adb_server: super::external_adb::AdbServerSource,
    ) -> Self {
        Self {
            private_root,
            install_root,
            adb_server,
            lent: Mutex::new(BTreeMap::new()),
            #[cfg(test)]
            process_tree_for_test: Mutex::new(None),
        }
    }

    /// Since 0.12.194: where the machine's adb server is read.
    pub(super) const fn adb_server(&self) -> &super::external_adb::AdbServerSource {
        &self.adb_server
    }

    /// Since 0.12.194: the install root the Runtime runs from, if any.
    pub(super) fn install_root(&self) -> Option<&Path> {
        self.install_root.as_deref()
    }

    /// The working directory of the runner whose entry of `external_runners` is `registration` (C1:
    /// not the configuration's to name), made when it is not there. External runners R2: it goes by
    /// the entry's own identifier and not by the kind a package names, so two copies of one program
    /// never share one; an entry that writes no `kind`, as every one of before, is named by its
    /// identifier, so its directory is where it was.
    pub(super) fn work_dir(&self, registration: &str) -> std::io::Result<PathBuf> {
        let directory = self.private_root.join(WORK_FOLDER).join(registration);
        fs::create_dir_all(&directory)?;
        Ok(directory)
    }

    /// External runners R2, tests only: the processes a test gave the steps, if it gave any.
    #[cfg(test)]
    pub(super) fn process_tree_for_test(&self) -> Option<TestProcessTree> {
        self.process_tree_for_test
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

/// An instance marked lent, and its run's lease marked lent, until it is given back (dropped) or
/// handed to its fence ([`Self::hold_until_unfenced`]).
pub(super) struct LentInstance<'a> {
    host: &'a HostShared,
    instance_id: InstanceId,
    token: LeaseToken,
    /// The instance's admission guard, under which the lease's mark changes.
    admission: Arc<Mutex<()>>,
    /// The marks were given back or handed on already.
    settled: bool,
}

impl LentInstance<'_> {
    /// Fix round 1 (the review's second finding): the program's tree could not be confirmed empty
    /// and its instance was fenced: the instance stays marked lent until that fence is lifted
    /// ([`HostShared::instance_lent`]), since what the program started may still drive its device;
    /// the lease's mark ends, the lease ending with its run.
    pub(super) fn hold_until_unfenced(mut self) {
        self.end_lease_lend();
        if let Some(state) = self
            .host
            .external_steps
            .lent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_mut(&self.instance_id)
        {
            *state = LendState::UntilUnfenced;
        }
        self.settled = true;
    }

    /// The lease's lend ends, under the instance's admission guard. A lease that is gone or
    /// another's (the scheduler's refusal) has no lend to end: the lend's mark went with it.
    fn end_lease_lend(&self) {
        let _admission = self
            .admission
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = self
            .host
            .scheduler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .set_lease_lent(&self.token, false);
    }
}

impl Drop for LentInstance<'_> {
    fn drop(&mut self) {
        if self.settled {
            return;
        }
        self.end_lease_lend();
        // The mark is taken off whatever state the lock is in: a lent mark left behind would keep
        // the instance's observations refused until a restart.
        self.host
            .external_steps
            .lent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.instance_id);
    }
}

impl HostShared {
    /// Marks the instance of `token` lent until the returned value is given back (E6), and (fix
    /// round 1, the review's first finding) the run's lease of `token` lent, under the instance's
    /// admission guard, so that a pre-emption of it waits for the end of the program's tree as it
    /// waits for a destructive step. A lock of the guard, the scheduler or the lent table that
    /// failed is the Runtime's (fatal); the scheduler's refusal of the token (its lease gone or
    /// another's) is not: the run's key is no longer its own, and the run ends with that refusal.
    pub(super) fn lend_instance(&self, token: &LeaseToken) -> RuntimeHostResult<LentInstance<'_>> {
        let instance_id = token.instance_id();
        let admission = self
            .instance_guard(instance_id)
            .map_err(|failure| *failure.error)?;
        {
            let _admission = lock(&admission, HostLocation::LockInstanceAdmission)?;
            self.check_external_emulator(instance_id)?;
            lock(&self.scheduler, HostLocation::ExternalDeviceLend)?
                .set_lease_lent(token, true)
                .map_err(|error| {
                    RuntimeHostError::scheduler(HostLocation::ExternalDeviceLend, &error)
                        .naming_lease(token.lease_id())
                })?;
            lock(&self.external_steps.lent, HostLocation::ExternalDeviceLend)?
                .insert(instance_id, LendState::Running);
        }
        Ok(LentInstance {
            host: self,
            instance_id,
            token: token.clone(),
            admission,
            settled: false,
        })
    }

    /// Whether `instance_id`'s device is lent to an external runner now: a run's program runs on
    /// it, or (fix round 1) the tree of one could not be confirmed empty and the instance is still
    /// fenced. A mark whose fence was lifted is taken off here.
    pub(super) fn instance_lent(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        let state = lock(&self.external_steps.lent, HostLocation::ExternalDeviceLend)?
            .get(&instance_id)
            .copied();
        match state {
            None => Ok(false),
            Some(LendState::Running) => Ok(true),
            Some(LendState::UntilUnfenced) => {
                if self.resource_fenced(instance_id)? {
                    return Ok(true);
                }
                let mut lent = lock(&self.external_steps.lent, HostLocation::ExternalDeviceLend)?;
                if lent.get(&instance_id) == Some(&LendState::UntilUnfenced) {
                    lent.remove(&instance_id);
                }
                Ok(false)
            }
        }
    }

    /// Fix round 1 (the review's first finding): whether the run's key `token` is still its own:
    /// the scheduler holds its lease and it has not lapsed. `None` while it is; else the
    /// scheduler's refusal of it (`lease_expired` for one that lapsed). A hold for another emulator
    /// cuts the lend short even with a valid key.
    pub(super) fn external_key_refusal(
        &self,
        token: &LeaseToken,
    ) -> RuntimeHostResult<Option<actingcommand_scheduler::SchedulerError>> {
        self.check_external_emulator(token.instance_id())?;
        let now = self.monotonic_ms()?;
        let scheduler = lock(&self.scheduler, HostLocation::ExternalDeviceLend)?;
        Ok(match scheduler.connection_for_token(token) {
            Err(error) => Some(error),
            Ok(_) if token.expires_at_monotonic_ms() <= now => {
                Some(actingcommand_scheduler::SchedulerError::LeaseExpired)
            }
            Ok(_) => None,
        })
    }

    /// Fix round 1: the failure of a run whose key is no longer its own once its program's tree
    /// ended: the scheduler's refusal of the key, which ends the run alone; `None` while the key is
    /// the run's. A lock that failed is the Runtime's.
    pub(super) fn external_key_lost(&self, token: &LeaseToken) -> Option<RequestFailure> {
        match self.external_key_refusal(token) {
            Ok(None) => None,
            Ok(Some(error)) => Some(RequestFailure::request(
                RuntimeHostError::scheduler(HostLocation::RunExternalStep, &error)
                    .naming_lease(token.lease_id()),
                RuntimeReceiptState::Failed,
                None,
            )),
            Err(error) => Some(run_failure(error)),
        }
    }

    /// E6: a keyless read-only observation of an instance whose device is lent now is refused
    /// before anything is captured, as a device group refuses one of a member whose device another
    /// member holds: `scheduler.denied` and the failure's record under `links`, then a denied
    /// receipt, `device_lent_external` (`alias`, `operation` `observe_readonly`).
    pub(super) fn refuse_observation_of_lent_instance(
        &self,
        instance_alias: &str,
        instance_id: InstanceId,
        links: EventLinksDraft,
    ) -> Result<(), RequestFailure> {
        if !self
            .instance_lent(instance_id)
            .map_err(RequestFailure::poison_without_terminal)?
        {
            return Ok(());
        }
        let error = RuntimeHostError::request(
            HostCode::DeviceLentExternal,
            ContractLocation::ObserveReadonly,
            RuntimeErrorCode::InvalidRequest,
        )
        .with_outcome_values(|outcome| outcome.alias(instance_alias));
        let denied = self
            .append_event_raw(
                EventSeverity::Warning,
                EventSource::Scheduler,
                OriginModule::Scheduler,
                EventActor::Scheduler,
                links.clone(),
                SchedulerPayloadDraft::denied(
                    EventAction::ScheduleAdmit,
                    DiagnosticCode::RuntimeDiagnostic,
                    AuditInput::new(),
                ),
            )
            .map_err(RequestFailure::poison_without_terminal)?;
        self.record_required_failure(&error, &denied, links)
            .map_err(RequestFailure::poison_without_terminal)?;
        Err(RequestFailure::request(
            error,
            RuntimeReceiptState::Denied,
            Some(terminal(&denied)),
        ))
    }
}

/// The lend of the device once the program answered its handshake: the close of the instance's
/// own session. A close that is not confirmed lends nothing.
pub(crate) trait LendDevice {
    type Failure;
    fn lend(&mut self) -> Result<(), Self::Failure>;
}

/// What keeps the probe messages of one step.
pub(crate) trait ProbeSink {
    /// An event, received `step_ms` milliseconds after the step's start.
    fn event(&mut self, event: Event, step_ms: u64);
    /// Fix round 1: an event whose body was over an event's bound, received `step_ms`
    /// milliseconds after the step's start: counted, never kept.
    fn oversized_event(&mut self, event: OversizedEvent, step_ms: u64);
    /// An image, received `step_ms` milliseconds after the step's start.
    fn image(&mut self, image: &Image, step_ms: u64);
    /// Fix round 1: the stream ended inside a message after the handshake (the program's exit,
    /// its limit or the run's stop came while it wrote it): that message is counted as one event
    /// received and not kept.
    fn cut(&mut self);
    /// Workflow #501 P2: the run handed a proxy program a frame it took, `frame_id` the run's own
    /// id of it; the events after it name it as the run's last frame.
    fn last_frame(&mut self, _frame_id: String) {}
}

/// Why the Runtime ended the program itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Abort {
    /// The handshake failed, how.
    Handshake(ExternalHandshakeFailure),
    /// After the handshake, the stream broke the protocol.
    Protocol(Refusal),
    /// The device could not be lent.
    Lend,
    /// Reading the program's output failed.
    Read(ProcessTreeSystemError),
    /// Workflow #501 P2: a gate of the run refused a proxy request (its failure is kept beside).
    Gate,
    /// Workflow #501 P2: a proxy input named another frame than the last one handed.
    FrameStale,
    /// Workflow #501 P2: writing an answer to a proxy request failed; fix round 1: and the program
    /// still ran [`FINAL_READ_BOUND`] after it.
    Write(ProcessTreeSystemError),
}

/// How the program of one step ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LentEnd {
    /// It exited by itself after its handshake (its `begin` written).
    Exited { exit_code: u32 },
    /// Its handshake failed (`reason`); `exit_code` when it exited before the handshake ended.
    HandshakeFailed {
        reason: ExternalHandshakeFailure,
        exit_code: Option<u32>,
    },
    /// After the handshake its stream broke the protocol.
    ProtocolInvalid(Refusal),
    /// The step's limit came first.
    TimedOut,
    /// The run's stop came first.
    Stopped,
    /// It could not be started: why.
    SpawnFailed(ProcessTreeStartFailure),
    /// The wait for it (`stage` `wait`), or the read of its output (`read`), failed with `error`;
    /// Workflow #501 P2: or the write of an answer to a proxy program (`write`), which it had not
    /// exited [`FINAL_READ_BOUND`] after.
    WaitFailed {
        stage: ExternalRunStage,
        error: ProcessTreeSystemError,
    },
    /// It answered its handshake and the device could not be lent.
    LendRefused,
    /// Workflow #501 P2: a gate of the run refused one of a proxy program's requests
    /// ([`LentRun::gate_failure`]).
    GateRefused,
    /// Workflow #501 P2: a proxy program's input named another frame than the last one handed to
    /// it.
    InputFrameStale,
}

/// What one run of a step's program did.
pub(crate) struct LentRun<F> {
    pub(crate) end: LentEnd,
    /// The device was lent (its session closed after the handshake).
    pub(crate) lent: bool,
    /// The program's reply to the greeting.
    pub(crate) ready: Option<Ready>,
    /// Why the device could not be lent.
    pub(crate) lend_failure: Option<F>,
    /// Workflow #501 P2: the failure of the gate that refused a proxy request, the step's end.
    pub(crate) gate_failure: Option<F>,
    /// Workflow #501 P2: what a proxy program had its run make for it; `None` for a lent step.
    pub(crate) proxy: Option<ExternalProxyCounts>,
    /// Workflow #501 P2: how many of a proxy program's requests were answered `unsupported`.
    pub(crate) unsupported: u64,
    /// Workflow #501 P2 fix round 1 (the review's fifth finding): the run sent an input or did an
    /// application's action for a proxy program, so what the device shows may be another page
    /// than the one the run last recognized; `false` for a lent step and for a proxy step that had
    /// none (captures alone).
    pub(crate) device_moved: bool,
    /// The tree's job was confirmed empty at the end (or nothing was started).
    pub(crate) tree_confirmed: bool,
    /// How many processes the last count of the tree's job found; `None` when it failed or none
    /// was made.
    pub(crate) tree_remaining: Option<u32>,
    /// The first call of the end of the tree that failed.
    pub(crate) tree_failure: Option<ProcessTreeSystemError>,
    /// Standard error, as collected.
    pub(crate) error_output: ProcessTreeOutput,
    /// From the run's beginning to the end of its tree.
    pub(crate) elapsed: Duration,
    /// The first bytes of a refused stream, from where the refused frame began; fix round 1: of
    /// what the program wrote before its handshake failed, from its first byte.
    pub(crate) excerpt: Option<Vec<u8>>,
}

/// One run of a step's program.
pub(crate) struct LentStep<'a> {
    pub(crate) program: &'a Path,
    pub(crate) arguments: &'a [String],
    pub(crate) directory: &'a Path,
    /// Since 0.12.194: the variables the adb guard reads (`external_adb.rs`), which the program
    /// starts with besides the user's own environment.
    pub(crate) environment: &'a [(String, String)],
    /// The step's limit: the least of the runner's `max_ms`, the step's own and the run's time
    /// left (less [`DEADLINE_MARGIN`]).
    pub(crate) limit: Duration,
    /// Fix round 1 (the review's fourth finding): the runner's `handshake_ms`; the handshake has
    /// at most the lesser of it and the limit, from the program's start.
    pub(crate) handshake: Duration,
    /// The stream the greeting opened (`ServerState::open`) and the greeting's frame.
    pub(crate) server: ServerState,
    pub(crate) greeting: WireFrame,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// The greeting is still to write.
    Greet,
    /// The greeting is out; the reply comes next.
    AwaitReady,
    /// Fix round 1: the reply came and the device is lent; the `begin` is still to write.
    Begin,
    /// The handshake is done; only probe messages may come.
    Lent,
    /// The program's output ended.
    Ended,
}

/// The Runtime's side of the channel of one step.
struct LentChannel<'a, L: LendDevice, H> {
    stage: Stage,
    greeting: Vec<u8>,
    /// The `begin`'s bytes, once the device is lent.
    begin: Vec<u8>,
    server: ServerState,
    buffer: Vec<u8>,
    limit: Duration,
    handshake: Duration,
    ready: Option<Ready>,
    lent: bool,
    /// The `begin` was written: the handshake is done.
    begun: bool,
    exited: bool,
    lend: &'a mut L,
    lend_failure: Option<L::Failure>,
    probe: &'a mut dyn ProbeSink,
    abort: &'a Cell<Option<Abort>>,
    excerpt: Option<Vec<u8>>,
    /// What stays held until the program started (the runner's files, open for reading only).
    held: Option<H>,
}

/// The next whole frame at the head of `bytes` and its length; `Ok(None)` while it is not whole.
/// The magic and the lengths are judged as soon as their bytes are there.
fn next_frame(bytes: &[u8]) -> Result<Option<(WireFrame, usize)>, Refusal> {
    let head = bytes.len().min(MAGIC.len());
    if bytes[..head] != MAGIC[..head] {
        return Err(Refusal::MagicMismatch);
    }
    let Some(prefix) = bytes.get(..PREFIX_BYTES) else {
        return Ok(None);
    };
    let length = |at: usize| {
        u32::from_be_bytes([prefix[at], prefix[at + 1], prefix[at + 2], prefix[at + 3]])
    };
    let (header, body) = (length(4), length(8));
    if header > MAX_HEADER_BYTES {
        return Err(Refusal::HeaderTooLong);
    }
    if body > MAX_BODY_BYTES {
        return Err(Refusal::BodyTooLong);
    }
    let total = PREFIX_BYTES + header as usize + body as usize;
    let Some(mut whole) = bytes.get(..total) else {
        return Ok(None);
    };
    match read_frame(&mut whole) {
        Ok(Some(frame)) => Ok(Some((frame, total))),
        Ok(None) => Ok(None),
        Err(proxy_read_error) => Err(match proxy_read_error {
            actingcommand_contract::external_proxy::ReadError::Refused(refusal) => refusal,
            actingcommand_contract::external_proxy::ReadError::Io(_) => Refusal::Truncated,
        }),
    }
}

/// How a refusal before the program's `ready` reads as a failed handshake.
const fn handshake_failure_of(refusal: Refusal) -> ExternalHandshakeFailure {
    match refusal {
        Refusal::NonceMismatch => ExternalHandshakeFailure::NonceMismatch,
        Refusal::ProtocolMismatch => ExternalHandshakeFailure::ProtocolMismatch,
        _ => ExternalHandshakeFailure::OutputBeforeReply,
    }
}

impl<L: LendDevice, H> LentChannel<'_, L, H> {
    fn stop(&self, abort: Abort) {
        if self.abort.get().is_none() {
            self.abort.set(Some(abort));
        }
    }

    /// The time since the program's start, on the process tree's clock.
    fn elapsed(&self, io: &ProcessTreeChannelIo<'_>) -> Duration {
        self.limit
            .saturating_sub(io.time_left().unwrap_or_default())
    }

    /// The handshake's time left; `None` once it passed.
    fn handshake_left(&self, io: &ProcessTreeChannelIo<'_>) -> Option<Duration> {
        self.handshake
            .checked_sub(self.elapsed(io))
            .filter(|left| !left.is_zero())
    }

    fn step_ms(&self, io: &ProcessTreeChannelIo<'_>) -> u64 {
        u64::try_from(self.elapsed(io).as_millis()).unwrap_or(u64::MAX)
    }

    /// One read of the program's output, at most `within`, and every whole frame it completed.
    fn read_turn(&mut self, io: &mut ProcessTreeChannelIo<'_>, within: Duration) {
        match io.read(within) {
            ProcessTreeChannelRead::Bytes(bytes) => {
                self.buffer.extend_from_slice(&bytes);
                self.take_frames(io);
            }
            ProcessTreeChannelRead::Ended => self.stage = Stage::Ended,
            ProcessTreeChannelRead::DeadlineReached | ProcessTreeChannelRead::Stopped => {}
            ProcessTreeChannelRead::Failed(error) => self.stop(Abort::Read(error)),
        }
    }

    fn take_frames(&mut self, io: &ProcessTreeChannelIo<'_>) {
        while self.abort.get().is_none() {
            let (frame, used) = match next_frame(&self.buffer) {
                Ok(None) => return,
                Ok(Some(frame)) => frame,
                Err(refusal) => {
                    let end = self.buffer.len().min(PROTOCOL_EXCERPT_BYTES);
                    let excerpt = self.buffer[..end].to_vec();
                    self.refuse(refusal, excerpt);
                    return;
                }
            };
            let excerpt = self.buffer[..used.min(PROTOCOL_EXCERPT_BYTES)].to_vec();
            self.buffer.drain(..used);
            match self.server.accept(frame) {
                Ok(Inbound::Ready(ready)) => self.take_ready(ready),
                Ok(Inbound::Event(event)) => {
                    let step_ms = self.step_ms(io);
                    self.probe.event(event, step_ms);
                }
                // Fix round 1: a whole frame within the frame's bound whose body is over an
                // event's: not kept, and the program goes on.
                Ok(Inbound::OversizedEvent(event)) => {
                    let step_ms = self.step_ms(io);
                    self.probe.oversized_event(event, step_ms);
                }
                Ok(Inbound::Image(image)) => {
                    let step_ms = self.step_ms(io);
                    self.probe.image(&image, step_ms);
                }
                // A lent stream refuses every request itself (`lent_frame`); none comes here.
                Ok(Inbound::Request(_)) => self.refuse(Refusal::LentFrame, excerpt),
                Err(refusal) => self.refuse(refusal, excerpt),
            }
        }
    }

    /// The stream broke the protocol: before the reply, the handshake failed (fix round 1: a nonce
    /// or a protocol of another, else something else written first); after it, the stream is
    /// refused (H3). Nothing more is read either way.
    fn refuse(&mut self, refusal: Refusal, excerpt: Vec<u8>) {
        self.excerpt = Some(excerpt);
        if self.ready.is_none() {
            self.stop(Abort::Handshake(handshake_failure_of(refusal)));
        } else {
            self.stop(Abort::Protocol(refusal));
        }
    }

    /// The reply came: the device is lent, unless the program already exited; fix round 1: once
    /// it is, the `begin` is the next thing written.
    fn take_ready(&mut self, ready: Ready) {
        self.ready = Some(ready);
        if self.exited {
            return;
        }
        match self.lend.lend() {
            Ok(()) => self.lent = true,
            Err(failure) => {
                self.lend_failure = Some(failure);
                self.stop(Abort::Lend);
                return;
            }
        }
        match self.server.begin() {
            Ok(frame) => {
                // A write into memory does not fail.
                let _ = frame.write_to(&mut self.begin);
                if self.stage != Stage::Ended {
                    self.stage = Stage::Begin;
                }
            }
            // The stream took the `ready` of a lent greeting just now: it makes its `begin`.
            Err(refusal) => self.stop(Abort::Protocol(refusal)),
        }
    }
}

impl<L: LendDevice, H> ProcessTreeChannel for LentChannel<'_, L, H> {
    fn serve(&mut self, io: &mut ProcessTreeChannelIo<'_>) {
        // The program started: its files may be written again (C2).
        self.held = None;
        if self.abort.get().is_some() {
            return;
        }
        match self.stage {
            Stage::Greet => {
                let Some(left) = self.handshake_left(io) else {
                    return self.stop(Abort::Handshake(ExternalHandshakeFailure::InputRefused));
                };
                match io.write(&self.greeting, left) {
                    ProcessTreeChannelWrite::Written => self.stage = Stage::AwaitReady,
                    ProcessTreeChannelWrite::DeadlineReached
                    | ProcessTreeChannelWrite::Failed(_) => {
                        self.stop(Abort::Handshake(ExternalHandshakeFailure::InputRefused));
                    }
                    ProcessTreeChannelWrite::Stopped => {}
                }
            }
            Stage::AwaitReady => {
                let Some(left) = self.handshake_left(io) else {
                    return self.stop(Abort::Handshake(ExternalHandshakeFailure::NoReply));
                };
                self.read_turn(io, left.min(TURN_READ));
            }
            // Fix round 1: the third step, once the device is lent: the program may begin. A
            // program that does not take it within the handshake's time is ended, and the device
            // comes back.
            Stage::Begin => match io.write(&self.begin, self.handshake) {
                ProcessTreeChannelWrite::Written => {
                    self.begun = true;
                    self.stage = Stage::Lent;
                }
                ProcessTreeChannelWrite::DeadlineReached | ProcessTreeChannelWrite::Failed(_) => {
                    self.stop(Abort::Handshake(ExternalHandshakeFailure::InputRefused));
                }
                ProcessTreeChannelWrite::Stopped => {}
            },
            Stage::Lent => self.read_turn(io, TURN_READ),
            // An output that ended before the reply leaves the program its handshake's time to
            // exit, which tells its exit code; past it the handshake failed.
            Stage::Ended => {
                if self.ready.is_none() && self.handshake_left(io).is_none() {
                    self.stop(Abort::Handshake(ExternalHandshakeFailure::OutputEnded));
                }
            }
        }
    }

    fn finish(&mut self, io: &mut ProcessTreeChannelIo<'_>) {
        self.exited = true;
        if self.abort.get().is_some() || self.stage == Stage::Greet {
            return;
        }
        let Some(first) = io.time_left() else {
            return;
        };
        while self.abort.get().is_none() && self.stage != Stage::Ended {
            let Some(now) = io.time_left() else {
                return;
            };
            let Some(left) = FINAL_READ_BOUND
                .checked_sub(first.saturating_sub(now))
                .filter(|left| !left.is_zero())
            else {
                return;
            };
            match io.read(left.min(TURN_READ)) {
                ProcessTreeChannelRead::Bytes(bytes) => {
                    self.buffer.extend_from_slice(&bytes);
                    self.take_frames(io);
                }
                ProcessTreeChannelRead::Ended => self.stage = Stage::Ended,
                ProcessTreeChannelRead::DeadlineReached => {}
                ProcessTreeChannelRead::Stopped | ProcessTreeChannelRead::Failed(_) => return,
            }
        }
    }
}

/// Runs the program of one step through `system` (module doc, "The run of the program"): its
/// greeting, its handshake within the step's `handshake` or its limit, the lend through `lend`
/// once it answered and then its `begin`, its probe messages into `probe`, and the end of its
/// whole tree at its exit, its limit, `stop`, a failed handshake or a broken stream. `held` stays
/// held until the program started.
pub(crate) fn run_lent_step<L: LendDevice, H>(
    system: &dyn ProcessTreeSystem,
    step: LentStep<'_>,
    stop: &dyn Fn() -> bool,
    lend: &mut L,
    probe: &mut dyn ProbeSink,
    held: H,
) -> LentRun<L::Failure> {
    let LentStep {
        program,
        arguments,
        directory,
        environment,
        limit,
        handshake,
        server,
        greeting,
    } = step;
    let abort = Cell::new(None);
    let mut greeting_bytes = Vec::new();
    // A write into memory does not fail.
    let _ = greeting.write_to(&mut greeting_bytes);
    let mut channel = LentChannel {
        stage: Stage::Greet,
        greeting: greeting_bytes,
        begin: Vec::new(),
        server,
        buffer: Vec::new(),
        limit,
        handshake: handshake.min(limit),
        ready: None,
        lent: false,
        begun: false,
        exited: false,
        lend,
        lend_failure: None,
        probe,
        abort: &abort,
        excerpt: None,
        held: Some(held),
    };
    let stopped = || abort.get().is_some() || stop();
    let run = run_process_tree(
        system,
        ProcessTreeRequest {
            program,
            arguments,
            directory,
            environment,
            time_limit: limit,
            stop: &stopped,
            output_limit: ERROR_OUTPUT_LIMIT,
            stdio: ProcessTreeStdio::Channel(&mut channel),
        },
    );
    let LentChannel {
        ready,
        lent,
        begun,
        lend_failure,
        excerpt,
        buffer,
        probe,
        ..
    } = channel;
    let end = lent_end(&run.end, abort.get(), begun);
    // Fix round 1 (the review's sixth finding, its second point): the stream ended inside a
    // message after the handshake: the probe did not get every message. A refused frame is the
    // protocol's failure, not this.
    if ready.is_some() && !buffer.is_empty() && !matches!(end, LentEnd::ProtocolInvalid(_)) {
        probe.cut();
    }
    // Fix round 1 (the review's third finding): a failed handshake keeps the first bytes the
    // program wrote, when it wrote any, as a refused frame keeps its own.
    let excerpt = match end {
        LentEnd::HandshakeFailed { .. } if excerpt.is_none() && !buffer.is_empty() => {
            Some(buffer[..buffer.len().min(PROTOCOL_EXCERPT_BYTES)].to_vec())
        }
        _ => excerpt,
    };
    LentRun {
        end,
        lent,
        ready,
        lend_failure,
        gate_failure: None,
        proxy: None,
        unsupported: 0,
        device_moved: false,
        tree_confirmed: run.cleanup.confirmed,
        tree_remaining: run.cleanup.remaining,
        tree_failure: run.cleanup.failure,
        error_output: run.error_output,
        elapsed: run.elapsed,
        excerpt,
    }
}

/// How a step's program ended: the Runtime's own reason first, else the process tree's end. A
/// program that exited before its `begin` was written (`begun`) failed its handshake.
fn lent_end(end: &ProcessTreeEnd, abort: Option<Abort>, begun: bool) -> LentEnd {
    let exit_code = match end {
        ProcessTreeEnd::Exited { exit_code } => Some(*exit_code),
        _ => None,
    };
    match abort {
        Some(Abort::Handshake(reason)) => return LentEnd::HandshakeFailed { reason, exit_code },
        Some(Abort::Protocol(refusal)) => return LentEnd::ProtocolInvalid(refusal),
        Some(Abort::Lend) => return LentEnd::LendRefused,
        Some(Abort::Read(error)) => {
            return LentEnd::WaitFailed {
                stage: ExternalRunStage::Read,
                error,
            };
        }
        // Workflow #501 P2: the ends of a proxy step's requests.
        Some(Abort::Gate) => return LentEnd::GateRefused,
        Some(Abort::FrameStale) => return LentEnd::InputFrameStale,
        Some(Abort::Write(error)) => {
            return LentEnd::WaitFailed {
                stage: ExternalRunStage::Write,
                error,
            };
        }
        None => {}
    }
    match end {
        ProcessTreeEnd::Exited { exit_code } if begun => LentEnd::Exited {
            exit_code: *exit_code,
        },
        ProcessTreeEnd::Exited { exit_code } => LentEnd::HandshakeFailed {
            reason: ExternalHandshakeFailure::Exited,
            exit_code: Some(*exit_code),
        },
        ProcessTreeEnd::DeadlineReached => LentEnd::TimedOut,
        ProcessTreeEnd::Stopped => LentEnd::Stopped,
        ProcessTreeEnd::StartFailed(failure) => LentEnd::SpawnFailed(*failure),
        ProcessTreeEnd::WaitFailed(error) => LentEnd::WaitFailed {
            stage: ExternalRunStage::Wait,
            error: *error,
        },
    }
}

/// Workflow #501 P2: a frame the run took for a proxy program, as the device layer holds it.
pub(crate) struct ProxyFrame {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixel_format: actingcommand_contract::external_proxy::PixelFormat,
    /// Its pixels, rows top to bottom without padding, neither encoded nor converted.
    pub(crate) pixels: Vec<u8>,
    /// The run's own id of the frame, which the probe's lines name as the run's last frame.
    pub(crate) run_frame_id: Option<String>,
}

/// Workflow #501 P2: why the run did not do what a proxy program asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProxyDenied<F> {
    /// The run does not do it here (a key its instance's input does not send, an input the
    /// instance's backend cannot send): nothing happened, the program is answered `unsupported`
    /// and the step goes on.
    Unsupported,
    /// A gate of the run refused it (the run's stop, its deadline, a pause, a fence of its
    /// instance, a key no longer the run's): the step ends with `F`, that gate's
    /// own failure. Fix round 1 (the review's sixth finding): the program is answered `refused`
    /// only when the gate does not stop the run (the fence); the run's own stop
    /// (a stop of it, its deadline, a pause, its key) has its tree ended without an answer.
    Refused(F),
}

/// Workflow #501 P2: what a proxy program's requests are served with (module doc, "The proxy"):
/// the run's own capture and input, each through the run's gates and records; the host's is the
/// run itself (`contained_task.rs`), never the device layer.
pub(crate) trait ProxyService {
    type Failure;
    /// One frame of the device, the run's own capture.
    fn capture(&mut self) -> Result<ProxyFrame, ProxyDenied<Self::Failure>>;
    /// One input, in the device's pixels, decided on the frame the run took last.
    fn input(&mut self, action: InputAction) -> Result<(), ProxyDenied<Self::Failure>>;
    /// One action on the instance's assigned application.
    fn application(
        &mut self,
        action: ApplicationLifecycleAction,
    ) -> Result<(), ProxyDenied<Self::Failure>>;
}

/// Workflow #501 P2: one run of a proxy step's program.
pub(crate) struct ProxyStep<'a> {
    pub(crate) program: &'a Path,
    pub(crate) arguments: &'a [String],
    pub(crate) directory: &'a Path,
    /// The step's limit, as a lent step's ([`LentStep::limit`]).
    pub(crate) limit: Duration,
    /// The runner's `handshake_ms`; the handshake has at most the lesser of it and the limit.
    pub(crate) handshake: Duration,
    /// The runner's `capture_interval_ms`: the shortest time from one capture to the next.
    pub(crate) capture_interval: Duration,
    /// The stream the greeting opened (`ServerState::open`, `proxy` with the run's device id) and
    /// the greeting's frame.
    pub(crate) server: ServerState,
    pub(crate) greeting: WireFrame,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProxyStage {
    /// The greeting is still to write.
    Greet,
    /// The greeting is out; the reply comes next.
    AwaitReady,
    /// The handshake is done: requests and probe messages come.
    Serving,
    /// The program's output ended.
    Ended,
}

/// What serving one request came to.
enum Served<F> {
    /// The answer to write; the step goes on.
    Answer(AnswerResult),
    /// The frame a capture is answered with.
    Frame(ProxyFrame),
    /// A gate refused it: `refused` is written, unless the run's stop came with it (fix round 1),
    /// and the step ends with the gate's failure.
    Refused(F),
    /// The input named another frame than the last one handed (or none is handed): `refused` is
    /// written and the step ends.
    FrameStale,
    /// A point of the input lies outside the frame it names: the stream is refused
    /// (`value_invalid`).
    OffFrame,
    /// The run's stop or the step's limit came, or the output ended, before the request was
    /// served: nothing is served or written.
    Halted,
    /// A read while a capture waited for its interval failed.
    ReadFailed(ProcessTreeSystemError),
}

/// Workflow #501 P2: the key a proxy program's key request names, as a key step presses it: a
/// word of the key vocabulary alone (today `back`); `None` for any other word.
fn proxy_key(word: &str) -> Option<InputAction> {
    actingcommand_execution_kernel::StepKey::from_word(word)
        .map(actingcommand_execution_kernel::StepKey::action)
}

/// Workflow #501 P2: the pointer input `action` asks for, in the device's pixels, when each of
/// its points lies within a frame of `width` by `height`; `None` when one does not (a key, a
/// capture and an application's action are no pointer input either). A stroke is one press
/// through its points inside the whole frame.
fn pointer_input(action: &Action, width: u32, height: u32) -> Option<InputAction> {
    let inside = |x: i32, y: i32| {
        u32::try_from(x).is_ok_and(|x| x < width) && u32::try_from(y).is_ok_and(|y| y < height)
    };
    let side = |length: u32| i32::try_from(length).unwrap_or(i32::MAX);
    match action {
        Action::Tap { x, y, .. } if inside(*x, *y) => Some(InputAction::Tap { x: *x, y: *y }),
        Action::Swipe {
            x1,
            y1,
            x2,
            y2,
            duration_ms,
            ..
        } if inside(*x1, *y1) && inside(*x2, *y2) => Some(InputAction::Swipe {
            x1: *x1,
            y1: *y1,
            x2: *x2,
            y2: *y2,
            duration_ms: *duration_ms,
        }),
        Action::LongTap {
            x, y, duration_ms, ..
        } if inside(*x, *y) => Some(InputAction::LongTap {
            x: *x,
            y: *y,
            duration_ms: *duration_ms,
        }),
        Action::Drag {
            points,
            segment_duration_ms,
            corner_hold_ms,
            ..
        } if points.iter().all(|point| inside(point.x, point.y)) => {
            Some(InputAction::SingleTouchPathDragV1 {
                box_x: 0,
                box_y: 0,
                box_width: side(width),
                box_height: side(height),
                points: points.clone(),
                segment_duration_ms: segment_duration_ms.clone(),
                corner_hold_ms: *corner_hold_ms,
            })
        }
        _ => None,
    }
}

/// Workflow #501 P2: the Runtime's side of the channel of one proxy step.
struct ProxyChannel<'a, S: ProxyService, H> {
    stage: ProxyStage,
    greeting: Vec<u8>,
    server: ServerState,
    buffer: Vec<u8>,
    limit: Duration,
    handshake: Duration,
    capture_interval: Duration,
    ready: Option<Ready>,
    exited: bool,
    service: &'a mut S,
    gate_failure: Option<S::Failure>,
    probe: &'a mut dyn ProbeSink,
    abort: &'a Cell<Option<Abort>>,
    /// The run's stop (its deadline, a stop or a pause of it, a key no longer its own, the host's
    /// shutdown), read before each request is served.
    run_stop: &'a dyn Fn() -> bool,
    excerpt: Option<Vec<u8>>,
    /// What stays held until the program started (the runner's files, open for reading only).
    held: Option<H>,
    /// The last frame handed to the program: its id (from 1) and its size; `None` before the
    /// first, and (fix round 1) after an application's action until the next capture.
    handed: Option<(u64, u32, u32)>,
    /// Fix round 1: the id of the frame handed last, 0 before the first: the next one's is the
    /// one after it, so no id comes twice in a step.
    last_id: u64,
    /// When the last capture began, from the program's start on the tree's clock.
    last_capture: Option<Duration>,
    counts: ExternalProxyCounts,
    unsupported: u64,
    /// Fix round 1 (the review's first finding): the request read whole while a capture waited
    /// for its interval, with its excerpt: served once that capture is answered, nothing past it
    /// read until then.
    held_request: Option<(Request, Vec<u8>)>,
    /// Fix round 1 (the review's third finding): the program took no answer: the write's failure
    /// and when it came. Nothing more is served; its exit within [`FINAL_READ_BOUND`] ends the
    /// step, else the failure does.
    input_broken: Option<(ProcessTreeSystemError, Duration)>,
    /// Fix round 1 (the review's fifth finding): an input was sent, or an application's action
    /// done, for the program.
    moved: bool,
}

impl<S: ProxyService, H> ProxyChannel<'_, S, H> {
    fn stop(&self, abort: Abort) {
        if self.abort.get().is_none() {
            self.abort.set(Some(abort));
        }
    }

    /// The time since the program's start, on the process tree's clock.
    fn elapsed(&self, io: &ProcessTreeChannelIo<'_>) -> Duration {
        self.limit
            .saturating_sub(io.time_left().unwrap_or_default())
    }

    /// The handshake's time left; `None` once it passed.
    fn handshake_left(&self, io: &ProcessTreeChannelIo<'_>) -> Option<Duration> {
        self.handshake
            .checked_sub(self.elapsed(io))
            .filter(|left| !left.is_zero())
    }

    fn step_ms(&self, io: &ProcessTreeChannelIo<'_>) -> u64 {
        u64::try_from(self.elapsed(io).as_millis()).unwrap_or(u64::MAX)
    }

    /// Whether nothing more is served: the step ended already, the run's stop came, or the
    /// step's limit did. Read before each request and at every turn of a capture's wait, so no
    /// request is served once either came.
    fn halted(&self, io: &ProcessTreeChannelIo<'_>) -> bool {
        self.abort.get().is_some() || (self.run_stop)() || io.time_left().is_none()
    }

    /// One read of the program's output, at most `within`, and every whole frame it completed.
    fn read_turn(&mut self, io: &mut ProcessTreeChannelIo<'_>, within: Duration) {
        match io.read(within) {
            ProcessTreeChannelRead::Bytes(bytes) => {
                self.buffer.extend_from_slice(&bytes);
                self.take_frames(io);
            }
            ProcessTreeChannelRead::Ended => self.stage = ProxyStage::Ended,
            ProcessTreeChannelRead::DeadlineReached | ProcessTreeChannelRead::Stopped => {}
            ProcessTreeChannelRead::Failed(error) => self.stop(Abort::Read(error)),
        }
    }

    /// Takes the whole frames read, one at a time, each request served and answered before the
    /// next frame is taken; fix round 1: a request held while a capture waited first.
    fn take_frames(&mut self, io: &mut ProcessTreeChannelIo<'_>) {
        while !self.halted(io) {
            let (request, excerpt) = match self.held_request.take() {
                Some(held) => held,
                None => {
                    let Some((frame, excerpt)) = self.next_whole() else {
                        return;
                    };
                    let Some(request) = self.take_frame(io, frame, excerpt) else {
                        continue;
                    };
                    request
                }
            };
            // A program that exited reads no answer, nor (fix round 1) one that took none: what
            // it asked is not served.
            if self.exited || self.input_broken.is_some() {
                continue;
            }
            if !self.serve_request(io, &request, excerpt) {
                return;
            }
        }
    }

    /// Fix round 1 (the review's first and seventh findings): the whole frames read while a
    /// capture waits for its interval, taken as they come: the probe's messages into the probe,
    /// bytes out of the protocol ending the step here. The first whole request is held unserved
    /// for after the capture's answer, and nothing past it is taken.
    fn take_while_waiting(&mut self, io: &ProcessTreeChannelIo<'_>) {
        while self.abort.get().is_none() && self.held_request.is_none() {
            let Some((frame, excerpt)) = self.next_whole() else {
                return;
            };
            self.held_request = self.take_frame(io, frame, excerpt);
        }
    }

    /// The next whole frame read, taken off the buffer with its excerpt; `None` while none is
    /// whole, and once the bytes at the buffer's head broke the protocol (refused here, nothing
    /// after them taken).
    fn next_whole(&mut self) -> Option<(WireFrame, Vec<u8>)> {
        match next_frame(&self.buffer) {
            Ok(None) => None,
            Ok(Some((frame, used))) => {
                let excerpt = self.buffer[..used.min(PROTOCOL_EXCERPT_BYTES)].to_vec();
                self.buffer.drain(..used);
                Some((frame, excerpt))
            }
            Err(refusal) => {
                let end = self.buffer.len().min(PROTOCOL_EXCERPT_BYTES);
                let excerpt = self.buffer[..end].to_vec();
                self.refuse(refusal, excerpt);
                None
            }
        }
    }

    /// One whole frame: the reply taken, a probe message handed to the probe, a frame the stream
    /// does not take refused; a request handed back with its excerpt, for its caller to serve or
    /// hold.
    fn take_frame(
        &mut self,
        io: &ProcessTreeChannelIo<'_>,
        frame: WireFrame,
        excerpt: Vec<u8>,
    ) -> Option<(Request, Vec<u8>)> {
        match self.server.accept(frame) {
            Ok(Inbound::Ready(ready)) => self.take_ready(ready),
            Ok(Inbound::Event(event)) => {
                let step_ms = self.step_ms(io);
                self.probe.event(event, step_ms);
            }
            Ok(Inbound::OversizedEvent(event)) => {
                let step_ms = self.step_ms(io);
                self.probe.oversized_event(event, step_ms);
            }
            Ok(Inbound::Image(image)) => {
                let step_ms = self.step_ms(io);
                self.probe.image(&image, step_ms);
            }
            Ok(Inbound::Request(request)) => return Some((request, excerpt)),
            Err(refusal) => self.refuse(refusal, excerpt),
        }
        None
    }

    /// The stream broke the protocol: before the reply, the handshake failed; after it, the
    /// stream is refused. Nothing more is read either way.
    fn refuse(&mut self, refusal: Refusal, excerpt: Vec<u8>) {
        self.excerpt = Some(excerpt);
        if self.ready.is_none() {
            self.stop(Abort::Handshake(handshake_failure_of(refusal)));
        } else {
            self.stop(Abort::Protocol(refusal));
        }
    }

    /// The reply came and was checked: the run serves the program's requests from now on. No
    /// session is closed, nothing is lent and no `begin` is written (`contracts/external-proxy.md`,
    /// "Handshake": the third step is the `lent` form's alone).
    fn take_ready(&mut self, ready: Ready) {
        self.ready = Some(ready);
        if self.stage != ProxyStage::Ended {
            self.stage = ProxyStage::Serving;
        }
    }

    /// Serves `request` and writes its answer; `false` once nothing more is taken.
    fn serve_request(
        &mut self,
        io: &mut ProcessTreeChannelIo<'_>,
        request: &Request,
        excerpt: Vec<u8>,
    ) -> bool {
        // The stop and the limit once more, right before anything of the run is asked.
        if self.halted(io) {
            return false;
        }
        let served = match &request.action {
            Action::Capture => self.serve_capture(io),
            Action::Application { action } => match self.service.application(*action) {
                Ok(()) => {
                    // Fix round 1 (the review's fourth finding): the action changed what the
                    // device shows, so the frame handed last is no frame an input is decided on
                    // any more: one before the next capture is refused as on another frame.
                    self.handed = None;
                    self.moved = true;
                    Served::Answer(AnswerResult::Done)
                }
                Err(denied) => self.denied(denied),
            },
            input => self.serve_input(input),
        };
        match served {
            Served::Answer(result) => {
                self.answer(io, request, result);
                true
            }
            Served::Frame(frame) => {
                self.answer_frame(io, request, frame);
                true
            }
            // Fix round 1 (the review's third and sixth findings): the `refused` is written only
            // while the run's stop has not come (a gate that stops the run ends the tree without
            // an answer), and one the program does not take changes nothing: the step ends with
            // the gate's own failure either way.
            Served::Refused(failure) => {
                self.gate_failure = Some(failure);
                self.answer(io, request, AnswerResult::Refused);
                self.stop(Abort::Gate);
                false
            }
            Served::FrameStale => {
                self.answer(io, request, AnswerResult::Refused);
                self.stop(Abort::FrameStale);
                false
            }
            Served::OffFrame => {
                self.refuse(Refusal::ValueInvalid, excerpt);
                false
            }
            Served::Halted => false,
            Served::ReadFailed(error) => {
                self.stop(Abort::Read(error));
                false
            }
        }
    }

    fn denied(&mut self, denied: ProxyDenied<S::Failure>) -> Served<S::Failure> {
        match denied {
            ProxyDenied::Unsupported => {
                self.unsupported = self.unsupported.saturating_add(1);
                Served::Answer(AnswerResult::Unsupported)
            }
            ProxyDenied::Refused(failure) => Served::Refused(failure),
        }
    }

    /// A capture: once the interval since the last one passed (the run's stop and the step's
    /// limit read at every turn of at most 25 ms), the run's own capture. Fix round 1 (the
    /// review's first and seventh findings): what the program sends meanwhile is taken as it comes
    /// (its probe messages into the probe, bytes out of the protocol ending the step at once);
    /// its next request, once whole, waits for after this answer and nothing more is read until
    /// then, so the buffer never holds more than the frame it is reading and what came with it.
    fn serve_capture(&mut self, io: &mut ProcessTreeChannelIo<'_>) -> Served<S::Failure> {
        if let Some(last) = self.last_capture {
            let due = last.saturating_add(self.capture_interval);
            loop {
                if self.halted(io) {
                    return Served::Halted;
                }
                let Some(wait) = due
                    .checked_sub(self.elapsed(io))
                    .filter(|wait| !wait.is_zero())
                else {
                    break;
                };
                if self.held_request.is_some() {
                    io.pause(wait.min(TURN_READ));
                    continue;
                }
                match io.read(wait.min(TURN_READ)) {
                    ProcessTreeChannelRead::Bytes(bytes) => {
                        self.buffer.extend_from_slice(&bytes);
                        self.take_while_waiting(io);
                    }
                    ProcessTreeChannelRead::DeadlineReached => {}
                    ProcessTreeChannelRead::Stopped => return Served::Halted,
                    // A program that closed its output takes no answer.
                    ProcessTreeChannelRead::Ended => {
                        self.stage = ProxyStage::Ended;
                        return Served::Halted;
                    }
                    ProcessTreeChannelRead::Failed(error) => return Served::ReadFailed(error),
                }
            }
        }
        if self.halted(io) {
            return Served::Halted;
        }
        self.last_capture = Some(self.elapsed(io));
        match self.service.capture() {
            Ok(frame) => Served::Frame(frame),
            Err(denied) => self.denied(denied),
        }
    }

    /// An input: it names the last frame handed and lies within it, then the run's own input.
    fn serve_input(&mut self, input: &Action) -> Served<S::Failure> {
        let Some((_, width, height)) = self.handed.filter(|(id, _, _)| input.frame() == Some(*id))
        else {
            return Served::FrameStale;
        };
        let action = match input {
            Action::Key { key, .. } => match proxy_key(key) {
                Some(action) => action,
                None => return self.denied(ProxyDenied::Unsupported),
            },
            pointer => match pointer_input(pointer, width, height) {
                Some(action) => action,
                None => return Served::OffFrame,
            },
        };
        match self.service.input(action) {
            Ok(()) => {
                self.counts.inputs = self.counts.inputs.saturating_add(1);
                self.moved = true;
                Served::Answer(AnswerResult::Done)
            }
            Err(denied) => self.denied(denied),
        }
    }

    /// The answer `result` to `request` ([`Self::write`]). An answer of the Runtime's own is made
    /// to its request's kind and never refused by its codec.
    fn answer(
        &mut self,
        io: &mut ProcessTreeChannelIo<'_>,
        request: &Request,
        result: AnswerResult,
    ) {
        // A `refused` is the answer of a step that ends anyway.
        let courtesy = matches!(result, AnswerResult::Refused);
        match (Answer {
            seq: request.seq,
            result,
        })
        .encode(request)
        {
            Ok(frame) => self.write(io, &frame, courtesy),
            Err(refusal) => self.stop(Abort::Protocol(refusal)),
        }
    }

    /// A capture's answer: the frame under the next id. A frame the protocol cannot carry (over a
    /// frame's bound, or pixels that do not fill its size) is answered `unsupported`, and the
    /// frame handed last stays the program's last.
    fn answer_frame(
        &mut self,
        io: &mut ProcessTreeChannelIo<'_>,
        request: &Request,
        frame: ProxyFrame,
    ) {
        let id = self.last_id.saturating_add(1);
        let ProxyFrame {
            width,
            height,
            pixel_format,
            pixels,
            run_frame_id,
        } = frame;
        let answer = Answer {
            seq: request.seq,
            result: AnswerResult::Frame(FrameImage {
                id,
                width,
                height,
                pixel_format,
                pixels,
            }),
        };
        match answer.encode(request) {
            Ok(wire) => {
                self.last_id = id;
                self.handed = Some((id, width, height));
                self.counts.captures = self.counts.captures.saturating_add(1);
                if let Some(run_frame_id) = run_frame_id {
                    self.probe.last_frame(run_frame_id);
                }
                self.write(io, &wire, false);
            }
            Err(_) => {
                self.unsupported = self.unsupported.saturating_add(1);
                self.answer(io, request, AnswerResult::Unsupported);
            }
        }
    }

    /// Writes `frame`, an answer, within the step's time left; a `courtesy` (a `refused`, whose
    /// step ends anyway) within [`REFUSED_WRITE_BOUND`].
    fn write(&mut self, io: &mut ProcessTreeChannelIo<'_>, frame: &WireFrame, courtesy: bool) {
        let mut bytes = Vec::new();
        // A write into memory does not fail.
        let _ = frame.write_to(&mut bytes);
        let within = if courtesy {
            REFUSED_WRITE_BOUND
        } else {
            io.time_left().unwrap_or_default()
        };
        match io.write(&bytes, within) {
            ProcessTreeChannelWrite::Written => {}
            // The run's stop or the step's limit (or a refused answer's own bound): the runner
            // ends the tree.
            ProcessTreeChannelWrite::DeadlineReached | ProcessTreeChannelWrite::Stopped => {}
            // Fix round 1 (the review's third finding): a `refused` the program does not take
            // changes nothing: its step ends with its own code.
            ProcessTreeChannelWrite::Failed(_) if courtesy => {}
            // Any other answer it does not take: nothing more is served, and the program's own
            // exit decides the step if it comes within the final read's bound (`serve`).
            ProcessTreeChannelWrite::Failed(error) => {
                if self.input_broken.is_none() {
                    self.input_broken = Some((error, self.elapsed(io)));
                }
            }
        }
    }
}

impl<S: ProxyService, H> ProcessTreeChannel for ProxyChannel<'_, S, H> {
    fn serve(&mut self, io: &mut ProcessTreeChannelIo<'_>) {
        // The program started: its files may be written again (C2).
        self.held = None;
        if self.abort.get().is_some() {
            return;
        }
        // Fix round 1 (the review's third finding): a program that took no answer is given the
        // final read's bound to exit, its exit then ending the step as any exit does (with its
        // code); one that still runs past it ends with the write's failure.
        if let Some((error, since)) = self.input_broken
            && self.elapsed(io).saturating_sub(since) >= FINAL_READ_BOUND
        {
            return self.stop(Abort::Write(error));
        }
        match self.stage {
            ProxyStage::Greet => {
                let Some(left) = self.handshake_left(io) else {
                    return self.stop(Abort::Handshake(ExternalHandshakeFailure::InputRefused));
                };
                match io.write(&self.greeting, left) {
                    ProcessTreeChannelWrite::Written => self.stage = ProxyStage::AwaitReady,
                    ProcessTreeChannelWrite::DeadlineReached
                    | ProcessTreeChannelWrite::Failed(_) => {
                        self.stop(Abort::Handshake(ExternalHandshakeFailure::InputRefused));
                    }
                    ProcessTreeChannelWrite::Stopped => {}
                }
            }
            ProxyStage::AwaitReady => {
                let Some(left) = self.handshake_left(io) else {
                    return self.stop(Abort::Handshake(ExternalHandshakeFailure::NoReply));
                };
                self.read_turn(io, left.min(TURN_READ));
            }
            // The next request: a read of at most 25 ms a turn, the run's stop read in it and the
            // runner's stop and limit read after it.
            ProxyStage::Serving => self.read_turn(io, TURN_READ),
            // An output that ended before the reply leaves the program its handshake's time to
            // exit, which tells its exit code; past it the handshake failed.
            ProxyStage::Ended => {
                if self.ready.is_none() && self.handshake_left(io).is_none() {
                    self.stop(Abort::Handshake(ExternalHandshakeFailure::OutputEnded));
                }
            }
        }
    }

    /// After the program's own exit: what it wrote last, at most [`FINAL_READ_BOUND`], for its
    /// probe messages; a request it sent is not served (`exited`). Fix round 1 (the review's
    /// seventh finding): the whole frames already read are taken first, whether or not its output
    /// ended.
    fn finish(&mut self, io: &mut ProcessTreeChannelIo<'_>) {
        self.exited = true;
        if self.abort.get().is_some() || self.stage == ProxyStage::Greet {
            return;
        }
        self.take_frames(io);
        let Some(first) = io.time_left() else {
            return;
        };
        while self.abort.get().is_none() && self.stage != ProxyStage::Ended {
            let Some(now) = io.time_left() else {
                return;
            };
            let Some(left) = FINAL_READ_BOUND
                .checked_sub(first.saturating_sub(now))
                .filter(|left| !left.is_zero())
            else {
                return;
            };
            match io.read(left.min(TURN_READ)) {
                ProcessTreeChannelRead::Bytes(bytes) => {
                    self.buffer.extend_from_slice(&bytes);
                    self.take_frames(io);
                }
                ProcessTreeChannelRead::Ended => self.stage = ProxyStage::Ended,
                ProcessTreeChannelRead::DeadlineReached => {}
                ProcessTreeChannelRead::Stopped | ProcessTreeChannelRead::Failed(_) => return,
            }
        }
    }
}

/// Workflow #501 P2: runs the program of one proxy step through `system` (module doc, "The
/// proxy"): its greeting, its handshake within the step's `handshake` or its limit, then its
/// requests served one at a time through `service` and answered, its probe messages into `probe`,
/// and the end of its whole tree at its exit, its limit, `stop`, a gate's refusal, a failed
/// handshake or a broken stream. `held` stays held until the program started.
pub(crate) fn run_proxy_step<S: ProxyService, H>(
    system: &dyn ProcessTreeSystem,
    step: ProxyStep<'_>,
    stop: &dyn Fn() -> bool,
    service: &mut S,
    probe: &mut dyn ProbeSink,
    held: H,
) -> LentRun<S::Failure> {
    let ProxyStep {
        program,
        arguments,
        directory,
        limit,
        handshake,
        capture_interval,
        server,
        greeting,
    } = step;
    let abort = Cell::new(None);
    let mut greeting_bytes = Vec::new();
    // A write into memory does not fail.
    let _ = greeting.write_to(&mut greeting_bytes);
    let mut channel = ProxyChannel {
        stage: ProxyStage::Greet,
        greeting: greeting_bytes,
        server,
        buffer: Vec::new(),
        limit,
        handshake: handshake.min(limit),
        capture_interval,
        ready: None,
        exited: false,
        service,
        gate_failure: None,
        probe,
        abort: &abort,
        run_stop: stop,
        excerpt: None,
        held: Some(held),
        handed: None,
        last_id: 0,
        last_capture: None,
        counts: ExternalProxyCounts {
            captures: 0,
            inputs: 0,
        },
        unsupported: 0,
        held_request: None,
        input_broken: None,
        moved: false,
    };
    let stopped = || abort.get().is_some() || stop();
    let run = run_process_tree(
        system,
        ProcessTreeRequest {
            program,
            arguments,
            directory,
            // Since 0.12.194: a proxy program reaches no device, so it is handed no adb, the
            // guard neither.
            environment: &[],
            time_limit: limit,
            stop: &stopped,
            output_limit: ERROR_OUTPUT_LIMIT,
            stdio: ProcessTreeStdio::Channel(&mut channel),
        },
    );
    let ProxyChannel {
        ready,
        gate_failure,
        excerpt,
        buffer,
        probe,
        counts,
        unsupported,
        held_request,
        moved,
        ..
    } = channel;
    // The handshake of a proxy step ends with the checked reply.
    let end = lent_end(&run.end, abort.get(), ready.is_some());
    // The stream ended inside a message after the handshake: the probe did not get every message.
    // Whole frames left unread (the run's stop or a gate came first) are no such message, nor
    // (fix round 1) what came behind a request held while a capture waited.
    if ready.is_some()
        && held_request.is_none()
        && !buffer.is_empty()
        && matches!(next_frame(&buffer), Ok(None))
        && !matches!(end, LentEnd::ProtocolInvalid(_))
    {
        probe.cut();
    }
    let excerpt = match end {
        LentEnd::HandshakeFailed { .. } if excerpt.is_none() && !buffer.is_empty() => {
            Some(buffer[..buffer.len().min(PROTOCOL_EXCERPT_BYTES)].to_vec())
        }
        _ => excerpt,
    };
    LentRun {
        end,
        lent: false,
        ready,
        lend_failure: None,
        gate_failure,
        proxy: Some(counts),
        unsupported,
        device_moved: moved,
        tree_confirmed: run.cleanup.confirmed,
        tree_remaining: run.cleanup.remaining,
        tree_failure: run.cleanup.failure,
        error_output: run.error_output,
        elapsed: run.elapsed,
        excerpt,
    }
}

/// Workflow #501 P2: whether an external step of the runner's `device_access` is served on an
/// instance that is a handset (`handset`): only the `lent` form, and the `proxy` form on an
/// emulator. `Some` the answer that refuses it, before anything starts. Fix round 1 (the review's
/// second finding): the run's question before any of its layers runs refuses it first, by the
/// instance's declared device kind; the step's own recheck, by its bound endpoint, stays behind.
pub(crate) const fn proxy_backend_refusal(
    device_access: actingcommand_runtime_config::DeviceAccess,
    handset: bool,
) -> Option<ExternalStepAnswer> {
    if handset
        && matches!(
            device_access,
            actingcommand_runtime_config::DeviceAccess::Proxy
        )
    {
        Some(ExternalStepAnswer::ProxyBackendUnsupported)
    } else {
        None
    }
}

/// An exit code as the ledger keeps it: the operating system's 32 bits, read as signed.
pub(crate) const fn ledger_exit_code(exit_code: u32) -> i32 {
    i32::from_ne_bytes(exit_code.to_ne_bytes())
}

/// Fix round 1: where a start of a process tree stopped, and the system's error when it gave one.
pub(crate) const fn spawn_stage(
    failure: ProcessTreeStartFailure,
) -> (ExternalRunStage, Option<u32>) {
    match failure {
        ProcessTreeStartFailure::ProgramNotAbsolute => (ExternalRunStage::ProgramNotAbsolute, None),
        ProcessTreeStartFailure::DirectoryNotAbsolute => {
            (ExternalRunStage::DirectoryNotAbsolute, None)
        }
        ProcessTreeStartFailure::NulCharacter => (ExternalRunStage::NulCharacter, None),
        ProcessTreeStartFailure::Unsupported => (ExternalRunStage::Unsupported, None),
        ProcessTreeStartFailure::System { step, os_error } => (
            match step {
                ProcessTreeStartStep::Environment => ExternalRunStage::Environment,
                ProcessTreeStartStep::Pipes => ExternalRunStage::Pipes,
                ProcessTreeStartStep::Job => ExternalRunStage::Job,
                ProcessTreeStartStep::HandleList => ExternalRunStage::HandleList,
                ProcessTreeStartStep::Create => ExternalRunStage::Create,
                ProcessTreeStartStep::Assign => ExternalRunStage::Assign,
                ProcessTreeStartStep::Resume => ExternalRunStage::Resume,
            },
            Some(os_error),
        ),
    }
}

/// Fix round 1: the system's error of a call of the process tree: its number when it gave one,
/// else the kind of a pipe's failure.
fn system_error(
    error: ProcessTreeSystemError,
) -> (Option<u32>, Option<actingcommand_contract::outcome::IoKind>) {
    match error {
        ProcessTreeSystemError::Os(number) => (Some(number), None),
        ProcessTreeSystemError::Io(kind) => (
            None,
            Some(actingcommand_contract::outcome::IoKind::from_error_kind(
                kind,
            )),
        ),
        ProcessTreeSystemError::Unsupported => (None, None),
    }
}

/// What the host does with a step's end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StepDisposition {
    /// The kernel's answer.
    Answer(ExternalStepAnswer),
    /// The run's stop ended the step: the run ends with its stop's own code.
    Stopped,
    /// The device could not be lent: the run ends with the close's failure (a fence when the close
    /// was not confirmed).
    LendRefused,
    /// The tree could not be confirmed empty: the instance alone is fenced.
    TreeUnconfirmed,
    /// Workflow #501 P2: a gate of the run refused a proxy request: the run ends with that gate's
    /// own failure ([`LentRun::gate_failure`]).
    GateRefused,
    /// Since 0.12.194 (`external_adb.rs`): the machine's adb server was not the same process once
    /// the program's tree ended: the step fails with `external_adb_server_changed`, `replaced` the
    /// process it was, `process_id` the one that listens in its place, if any.
    AdbServerChanged {
        replaced: u32,
        process_id: Option<u32>,
    },
}

/// The disposition of `run`: a tree not confirmed empty first, whatever else ended the program.
pub(crate) fn disposition<F>(run: &LentRun<F>) -> StepDisposition {
    if !run.tree_confirmed {
        return StepDisposition::TreeUnconfirmed;
    }
    StepDisposition::Answer(match run.end {
        LentEnd::Exited { exit_code } => ExternalStepAnswer::Exited {
            exit_code: ledger_exit_code(exit_code),
        },
        LentEnd::HandshakeFailed { reason, exit_code } => ExternalStepAnswer::HandshakeFailed {
            reason,
            exit_code: exit_code.map(ledger_exit_code),
        },
        LentEnd::ProtocolInvalid(refusal) => ExternalStepAnswer::ProtocolInvalid { refusal },
        LentEnd::TimedOut => ExternalStepAnswer::TimedOut,
        LentEnd::SpawnFailed(failure) => {
            let (stage, os_error) = spawn_stage(failure);
            ExternalStepAnswer::SpawnFailed { stage, os_error }
        }
        LentEnd::WaitFailed { stage, error } => {
            let (os_error, io_kind) = system_error(error);
            ExternalStepAnswer::WaitFailed {
                stage,
                os_error,
                io_kind,
            }
        }
        LentEnd::InputFrameStale => ExternalStepAnswer::InputFrameStale,
        LentEnd::Stopped => return StepDisposition::Stopped,
        LentEnd::LendRefused => return StepDisposition::LendRefused,
        LentEnd::GateRefused => return StepDisposition::GateRefused,
    })
}

/// The step's result (LD4, H5) of `run`: its exit code when it exited (by itself, or before its
/// handshake), its time, its error output's attachment, its handshake, whether its program's hash
/// was checked and its probe's summary. It goes on the step's `task.effect_completed` when the
/// step's disposition is an answer `Exited` (its program exited by itself after its handshake and
/// its tree was confirmed empty: the kernel then records the effect), else on the run's failed or
/// cancelled terminal; that is the caller's.
pub(crate) fn step_result<F>(
    run: &LentRun<F>,
    hash_check: ExternalHashCheck,
    output: Option<ExternalStepOutput>,
    probe: Option<ExternalProbeSummary>,
) -> ExternalStepResult {
    let exit_code = match run.end {
        LentEnd::Exited { exit_code }
        | LentEnd::HandshakeFailed {
            exit_code: Some(exit_code),
            ..
        } => Some(ledger_exit_code(exit_code)),
        _ => None,
    };
    ExternalStepResult {
        exit_code,
        duration_ms: u64::try_from(run.elapsed.as_millis()).unwrap_or(u64::MAX),
        output,
        handshake: run.ready.as_ref().map(|ready| ExternalHandshake {
            adapter_name: ready.adapter_name.clone(),
            adapter_version: ready.adapter_version.clone(),
            engine_version: ready.engine_version.clone(),
        }),
        hash_check,
        // Workflow #501 P2: a proxy step's counts; none for a lent one.
        proxy: run.proxy,
        probe,
    }
}

/// The result of a step whose program did not start: no exit code, no time, no output.
pub(crate) const fn not_started(hash_check: ExternalHashCheck) -> ExternalStepResult {
    ExternalStepResult {
        exit_code: None,
        duration_ms: 0,
        output: None,
        handshake: None,
        hash_check,
        proxy: None,
        probe: None,
    }
}

/// Fix round 1: a step's limit: the lesser of the runner's `max_ms` and the step's own, and, for a
/// run with a deadline, the time it has left before it less [`DEADLINE_MARGIN`] (zero when it has
/// less).
pub(crate) fn step_limit(
    runner_max: Duration,
    step_max: Duration,
    run_left: Option<Duration>,
) -> Duration {
    let limit = runner_max.min(step_max);
    match run_left {
        Some(left) => limit.min(left.saturating_sub(DEADLINE_MARGIN)),
        None => limit,
    }
}

/// One filled argument, or why there is none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Filled {
    Value(String),
    /// `{adb_path}` or `{device_address}` on an instance whose backend gives none.
    BackendUnsupported,
    /// A value that holds `://` or a NUL character, a variable without a value of a `choice` or an
    /// `integer`, or a working directory that is no text.
    Refused,
}

/// `argument` filled (module doc, "The arguments").
pub(crate) fn fill_argument(
    argument: &ExternalArgument,
    device: Option<&actingcommand_execution_kernel::ExternalRunnerDevice>,
    work_dir: &Path,
    variable: &dyn Fn(&str) -> Option<actingcommand_contract::FactValue>,
) -> Filled {
    let value = match argument {
        ExternalArgument::Literal(text) => text.clone(),
        ExternalArgument::AdbPath => match device {
            Some(device) => device.adb_path.clone(),
            None => return Filled::BackendUnsupported,
        },
        ExternalArgument::DeviceAddress => match device {
            Some(device) => device.address.clone(),
            None => return Filled::BackendUnsupported,
        },
        ExternalArgument::WorkDir => match work_dir.to_str() {
            Some(text) => text.to_owned(),
            None => return Filled::Refused,
        },
        ExternalArgument::Variable(name) => match variable(name) {
            Some(actingcommand_contract::FactValue::String(text)) => text,
            Some(actingcommand_contract::FactValue::Integer(number)) => number.to_string(),
            _ => return Filled::Refused,
        },
    };
    if value.contains(URL_MARK) || value.contains('\0') {
        return Filled::Refused;
    }
    Filled::Value(value)
}

/// A nonce for one greeting: sixteen bytes of the system's random generator in lowercase
/// hexadecimal; `None` when the generator failed.
pub(crate) fn greeting_nonce() -> Option<String> {
    let mut bytes = [0_u8; 16];
    actingcommand_host_metrics::fill_system_random(&mut bytes).ok()?;
    Some(hex(&bytes))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Standard base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = u32::from(chunk[0]);
        let second = chunk.get(1).copied().map_or(0, u32::from);
        let third = chunk.get(2).copied().map_or(0, u32::from);
        let triple = (first << 16) | (second << 8) | third;
        for (place, present) in [
            (18, true),
            (12, true),
            (6, chunk.len() > 1),
            (0, chunk.len() > 2),
        ] {
            if present {
                text.push(char::from(ALPHABET[((triple >> place) & 0x3f) as usize]));
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// Where the probe's lines go.
pub(crate) trait ProbeWriter {
    type Failure;
    /// Appends one line (without its line feed).
    fn line(&mut self, line: &[u8]) -> Result<(), Self::Failure>;
}

/// What the probe keeps of one step (module doc, "The probe").
pub(crate) struct ProbeKeeper<'a, W: ProbeWriter> {
    level: ExternalProbeLevel,
    max_events: u64,
    max_bytes: u64,
    events: u64,
    event_bytes: u64,
    frames: u64,
    frame_bytes: u64,
    kept_events: u64,
    kept_bytes: u64,
    dropped: u64,
    /// The bound the probe reached first, `(limit, kept)`.
    cap: Option<(u64, u64)>,
    writer: W,
    failure: Option<W::Failure>,
    now_unix_ms: &'a dyn Fn() -> u64,
    last_frame_id: Option<String>,
}

impl<'a, W: ProbeWriter> ProbeKeeper<'a, W> {
    pub(crate) fn new(
        level: ExternalProbeLevel,
        max_events: u64,
        max_bytes: u64,
        writer: W,
        now_unix_ms: &'a dyn Fn() -> u64,
        last_frame_id: Option<String>,
    ) -> Self {
        Self {
            level,
            max_events,
            max_bytes,
            events: 0,
            event_bytes: 0,
            frames: 0,
            frame_bytes: 0,
            kept_events: 0,
            kept_bytes: 0,
            dropped: 0,
            cap: None,
            writer,
            failure: None,
            now_unix_ms,
            last_frame_id,
        }
    }

    /// The bound reached, `(limit, kept)`: the events' when the events' bound came first, else the
    /// bytes'.
    pub(crate) const fn cap(&self) -> Option<(u64, u64)> {
        self.cap
    }

    /// The step's summary, its events' attachment `events_artifact_id`; `None` for a probe that is
    /// off.
    pub(crate) fn summary(
        &self,
        events_artifact_id: Option<actingcommand_contract::ArtifactId>,
    ) -> Option<ExternalProbeSummary> {
        (self.level != ExternalProbeLevel::Off).then_some(ExternalProbeSummary {
            level: self.level,
            events: self.events,
            event_bytes: self.event_bytes,
            frames: self.frames,
            frame_bytes: self.frame_bytes,
            complete: self.dropped == 0,
            dropped: self.dropped,
            events_artifact_id,
        })
    }

    /// The writer and its first failure, once the step ended.
    pub(crate) fn into_parts(self) -> (W, Option<W::Failure>) {
        (self.writer, self.failure)
    }

    fn drop_one(&mut self) {
        self.dropped = self.dropped.saturating_add(1);
    }
}

/// One event's line: its number, when it was received, the sender's time, its topic, the run's
/// last frame and its bytes (a JSON string, or base64 when they are no UTF-8 or the string would
/// not fit a diagnostic record's bound).
pub(crate) fn event_line(
    event: &Event,
    received_unix_ms: u64,
    received_step_ms: u64,
    last_frame_id: Option<&str>,
) -> Vec<u8> {
    let mut line = serde_json::Map::new();
    line.insert("seq".to_owned(), serde_json::Value::from(event.seq));
    line.insert(
        "received_unix_ms".to_owned(),
        serde_json::Value::from(received_unix_ms),
    );
    line.insert(
        "received_step_ms".to_owned(),
        serde_json::Value::from(received_step_ms),
    );
    if let Some(sent_ms) = event.sent_ms {
        line.insert("sent_ms".to_owned(), serde_json::Value::from(sent_ms));
    }
    line.insert(
        "topic".to_owned(),
        serde_json::Value::String(event.topic.clone()),
    );
    if let Some(frame_id) = last_frame_id {
        line.insert(
            "last_frame_id".to_owned(),
            serde_json::Value::String(frame_id.to_owned()),
        );
    }
    if let Ok(text) = std::str::from_utf8(&event.bytes) {
        let mut utf8 = line.clone();
        utf8.insert("raw".to_owned(), serde_json::Value::String(text.to_owned()));
        if let Ok(bytes) = serde_json::to_vec(&serde_json::Value::Object(utf8))
            && bytes.len() < MAX_TASK_DIAGNOSTIC_RECORD_BYTES
        {
            return bytes;
        }
    }
    line.insert(
        "raw_base64".to_owned(),
        serde_json::Value::String(base64(&event.bytes)),
    );
    serde_json::to_vec(&serde_json::Value::Object(line)).unwrap_or_default()
}

impl<W: ProbeWriter> ProbeSink for ProbeKeeper<'_, W> {
    fn event(&mut self, event: Event, step_ms: u64) {
        let bytes = event.bytes.len() as u64;
        self.events = self.events.saturating_add(1);
        self.event_bytes = self.event_bytes.saturating_add(bytes);
        if self.level == ExternalProbeLevel::Off {
            return;
        }
        if self.cap.is_none() && self.failure.is_none() {
            if self.kept_events >= self.max_events {
                self.cap = Some((self.max_events, self.kept_events));
            } else if self.kept_bytes.saturating_add(bytes) > self.max_bytes {
                self.cap = Some((self.max_bytes, self.kept_bytes));
            }
        }
        if self.cap.is_some() || self.failure.is_some() {
            self.drop_one();
            return;
        }
        let line = event_line(
            &event,
            (self.now_unix_ms)(),
            step_ms,
            self.last_frame_id.as_deref(),
        );
        match self.writer.line(&line) {
            Ok(()) => {
                self.kept_events += 1;
                self.kept_bytes = self.kept_bytes.saturating_add(bytes);
            }
            Err(failure) => {
                self.failure = Some(failure);
                self.drop_one();
            }
        }
    }

    fn oversized_event(&mut self, event: OversizedEvent, _step_ms: u64) {
        self.events = self.events.saturating_add(1);
        self.event_bytes = self.event_bytes.saturating_add(event.body_bytes);
        // No event over its bound is kept: one the probe would have kept is dropped.
        if self.level != ExternalProbeLevel::Off {
            self.drop_one();
        }
    }

    fn image(&mut self, image: &Image, _step_ms: u64) {
        self.frames = self.frames.saturating_add(1);
        self.frame_bytes = self.frame_bytes.saturating_add(image.bytes.len() as u64);
        // This build keeps no image: each one the probe would have kept is dropped.
        if self.level != ExternalProbeLevel::Off {
            self.drop_one();
        }
    }

    fn cut(&mut self) {
        if self.level != ExternalProbeLevel::Off {
            self.events = self.events.saturating_add(1);
            self.drop_one();
        }
    }

    fn last_frame(&mut self, frame_id: String) {
        self.last_frame_id = Some(frame_id);
    }
}

/// The probe's level a runner's configured one is greeted with in this build, and whether it was
/// lowered (`frames` to `events`: no image is kept yet).
pub(crate) const fn greeted_level(
    configured: actingcommand_runtime_config::ProbeLevel,
) -> (actingcommand_contract::external_proxy::ProbeLevel, bool) {
    use actingcommand_contract::external_proxy::ProbeLevel as Greeted;
    use actingcommand_runtime_config::ProbeLevel as Configured;
    match configured {
        Configured::Off => (Greeted::Off, false),
        Configured::Events => (Greeted::Events, false),
        Configured::Frames => (Greeted::Events, true),
    }
}

/// The level a step's result names for a greeted level.
pub(crate) const fn recorded_level(
    greeted: actingcommand_contract::external_proxy::ProbeLevel,
) -> ExternalProbeLevel {
    use actingcommand_contract::external_proxy::ProbeLevel as Greeted;
    match greeted {
        Greeted::Off => ExternalProbeLevel::Off,
        Greeted::Events => ExternalProbeLevel::Events,
        Greeted::Frames => ExternalProbeLevel::Frames,
    }
}

/// The host's lend: the instance's own session closed under its admission guard
/// (`close_instance_resources_result`). A close the kernel could not confirm fenced the instance
/// there (Workflow #403); the run then fails with the fence. Any other failed close lends nothing
/// either and fails the run with it.
pub(super) struct HostLend<'a> {
    pub(super) host: &'a HostShared,
    pub(super) token: &'a LeaseToken,
    pub(super) connection_id: ConnectionId,
    pub(super) links: EventLinksDraft,
}

impl LendDevice for HostLend<'_> {
    type Failure = RequestFailure;

    fn lend(&mut self) -> Result<(), RequestFailure> {
        let instance_id = self.token.instance_id();
        let guard = self.host.instance_guard(instance_id)?;
        let _admission = lock(&guard, HostLocation::LockInstanceAdmission)?;
        // The program's handshake can outlast a watch poll. Do not send begin if the
        // emulator changed after the tree was started.
        self.host
            .check_external_emulator(instance_id)
            .map_err(run_failure)?;
        // The close a lease end makes of the session, under the run's key (`Keep`: nothing of the
        // lease ends): a session whose close failed with its resources confirmed is gone; one the
        // kernel could not confirm, or a close the lapsed lease refused, fences the instance; any
        // other failure is the Runtime's, as at every lease end.
        self.host.close_instance_resources(
            self.token,
            self.connection_id,
            self.links.clone(),
            super::resource_close::LeaseDeviceEnd::Keep,
        )?;
        // A fenced instance is lent to no one: its session may still be open.
        if self
            .host
            .resource_fenced(instance_id)
            .map_err(RequestFailure::poison_without_terminal)?
        {
            return Err(RequestFailure::fence_without_terminal(
                super::resource_fence::resource_fence_error(
                    instance_id,
                    RuntimeErrorCode::BackendOperationFailed,
                ),
            ));
        }
        Ok(())
    }
}

/// `error` as a run's failure that its terminal records: not fatal, its outcome the run's task
/// failure.
pub(super) fn run_failure(error: RuntimeHostError) -> RequestFailure {
    if error.is_fatal() {
        return RequestFailure::poison_without_terminal(error);
    }
    let outcome = error.outcome();
    let mut failure = RequestFailure::request(error, RuntimeReceiptState::Failed, None);
    failure.task_failure = Some(TaskFailureEvidence {
        outcome,
        severe: false,
    });
    failure
}

/// Since 0.12.194 (`contracts/policy-suspension.md`, "A failure that pauses at its first
/// occurrence"): as [`run_failure`], and the failure point's verdict that a scheduled run's task is
/// held at it: no rerun before a person looked and lifted the pause (or its package changed).
pub(super) fn holding_failure(error: RuntimeHostError) -> RequestFailure {
    let mut failure = run_failure(error);
    if let Some(evidence) = &mut failure.task_failure {
        evidence.severe = true;
    }
    failure
}

/// The host's probe attachment: a `report.text` stream of the run, opened at its first line with
/// its header line.
pub(super) struct HostProbeWriter<'a> {
    pub(super) host: &'a HostShared,
    pub(super) context: ArtifactWriteContext,
    pub(super) header: Vec<u8>,
    pub(super) stream: Option<actingcommand_artifact_store::ArtifactStream>,
}

impl ProbeWriter for HostProbeWriter<'_> {
    type Failure = RequestFailure;

    fn line(&mut self, line: &[u8]) -> Result<(), RequestFailure> {
        if self.stream.is_none() {
            let mut stream = self
                .host
                .artifacts
                .begin_stream(
                    ArtifactKind::TextReport,
                    self.context.clone(),
                    ArtifactIssuePolicy::new(
                        ArtifactProducer::ArtifactStore,
                        RetentionClass::DebugFull,
                        ArtifactRedactionState::Pending,
                    ),
                )
                .map_err(super::online_observation::observation_artifact_failure)?;
            let opened = stream
                .append(&self.header)
                .and_then(|()| stream.append(b"\n"));
            if let Err(error) = opened {
                let failure = super::online_observation::observation_artifact_failure(error);
                return Err(match stream.abort() {
                    Ok(()) => failure,
                    Err(cleanup) => {
                        super::online_observation::observation_artifact_failure(cleanup)
                    }
                });
            }
            self.stream = Some(stream);
        }
        let stream = self.stream.as_mut().expect("the probe's stream was opened");
        stream
            .append(line)
            .and_then(|()| stream.append(b"\n"))
            .map_err(super::online_observation::observation_artifact_failure)
    }
}

impl HostProbeWriter<'_> {
    /// Seals the attachment and answers its artifact id; `None` when no line was kept. After a
    /// failed line the stream is abandoned and its failure answered.
    pub(super) fn finish(
        self,
        failed: Option<RequestFailure>,
    ) -> Result<Option<actingcommand_contract::ArtifactId>, RequestFailure> {
        let Some(stream) = self.stream else {
            return failed.map_or(Ok(None), Err);
        };
        if let Some(failure) = failed {
            stream
                .abort()
                .map_err(super::online_observation::observation_artifact_failure)?;
            return Err(failure);
        }
        let mut sink = RuntimeArtifactEventSink {
            ledger: &self.host.ledger,
            events: &self.host.events,
        };
        let stored = self
            .host
            .artifacts
            .seal_stream(stream, &mut sink)
            .map_err(super::online_observation::observation_artifact_failure)?;
        Ok(Some(*stored.reference().artifact_id()))
    }
}

impl HostShared {
    /// One `report.text` attachment of a run, `bytes` as they are (E8: the program's error output;
    /// a refused stream's excerpt), internal: kept in this machine's ledger only. Its artifact id.
    pub(super) fn external_step_attachment(
        &self,
        context: ArtifactWriteContext,
        bytes: &[u8],
    ) -> Result<actingcommand_contract::ArtifactId, RequestFailure> {
        let mut stream = self
            .artifacts
            .begin_stream(
                ArtifactKind::TextReport,
                context,
                ArtifactIssuePolicy::new(
                    ArtifactProducer::ArtifactStore,
                    RetentionClass::DebugFull,
                    ArtifactRedactionState::NotRequired,
                ),
            )
            .map_err(super::online_observation::observation_artifact_failure)?;
        if let Err(error) = stream.append(bytes) {
            let failure = super::online_observation::observation_artifact_failure(error);
            return Err(match stream.abort() {
                Ok(()) => failure,
                Err(cleanup) => super::online_observation::observation_artifact_failure(cleanup),
            });
        }
        let mut sink = RuntimeArtifactEventSink {
            ledger: &self.ledger,
            events: &self.events,
        };
        let stored = self
            .artifacts
            .seal_stream(stream, &mut sink)
            .map_err(super::online_observation::observation_artifact_failure)?;
        Ok(*stored.reference().artifact_id())
    }

    /// A warning of an external step under `links` (`external_probe_cap_reached`,
    /// `external_probe_level_lowered`): one `runtime.failed` record, handed to the daemon's log
    /// too.
    pub(super) fn warn_external_step(
        &self,
        outcome: Outcome,
        links: EventLinksDraft,
    ) -> Result<(), RequestFailure> {
        self.record_external_step(EventSeverity::Warning, outcome, links)
    }

    /// Since 0.12.194: what [`Self::warn_external_step`] writes, of the severity `severity` (an
    /// error for `external_adb_server_changed`).
    pub(super) fn record_external_step(
        &self,
        severity: EventSeverity,
        outcome: Outcome,
        links: EventLinksDraft,
    ) -> Result<(), RequestFailure> {
        let operation = HostLocation::RunExternalStep;
        self.append_event(
            severity,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                outcome.clone(),
                DiagnosticDetailDraft::new(
                    "contained_task",
                    operation,
                    "runtime_host",
                    operation.as_str(),
                ),
                AuditInput::new(),
            ),
        )?;
        self.fatal.report_warning(&outcome);
        Ok(())
    }
}

/// Workflow #501 S4, test builds: the lent marks of an instance as a run's external step makes
/// them.
#[cfg(test)]
impl RuntimeHost {
    /// External runners R2: the programs of the external steps are started among `system` from now
    /// on, and never on this machine.
    pub(crate) fn give_process_tree_for_test(
        &self,
        system: TestProcessTree,
    ) -> RuntimeHostResult<()> {
        let location = crate::codes::test_spellings::TestLocation::LendInstanceForTest;
        let shared = self.shared_ref(location)?;
        *lock(&shared.external_steps.process_tree_for_test, location)? = Some(system);
        Ok(())
    }

    /// Lends `instance_alias`'s device as a run's external step does, until the next call with
    /// `false`.
    pub(crate) fn lend_instance_for_test(
        &self,
        instance_alias: &str,
        lent: bool,
    ) -> RuntimeHostResult<()> {
        let location = crate::codes::test_spellings::TestLocation::LendInstanceForTest;
        let shared = self.shared_ref(location)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let mut marked = lock(&shared.external_steps.lent, location)?;
        if lent {
            marked.insert(instance_id, LendState::Running);
        } else {
            marked.remove(&instance_id);
        }
        Ok(())
    }

    /// Fix round 1: lends the device of the instance of `token` as a run's external step does,
    /// the run's lease marked lent too, and hands the marks to the instance's fence when
    /// `unconfirmed` (a tree not confirmed empty, after its fence), else gives them back.
    pub(crate) fn lend_and_end_for_test(
        &self,
        token: &LeaseToken,
        unconfirmed: bool,
        during: impl FnOnce(),
    ) -> RuntimeHostResult<()> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::LendInstanceForTest)?;
        let mark = shared.lend_instance(token)?;
        during();
        if unconfirmed {
            mark.hold_until_unfenced();
        } else {
            drop(mark);
        }
        Ok(())
    }

    /// Fix round 1: takes `instance_alias`'s fence off as its lift does, without the lift's
    /// records (the test reads only what the lent mark does once no fence holds).
    pub(crate) fn forget_fence_for_test(&self, instance_alias: &str) -> RuntimeHostResult<()> {
        let location = crate::codes::test_spellings::TestLocation::LendInstanceForTest;
        let shared = self.shared_ref(location)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        lock(&shared.resource_fences, location)?.remove(&instance_id);
        Ok(())
    }

    /// Fix round 1: whether `instance_alias`'s device is lent now, as a keyless observation and
    /// the monitor's probe read it.
    pub(crate) fn instance_lent_for_test(&self, instance_alias: &str) -> RuntimeHostResult<bool> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::LendInstanceForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.instance_lent(instance_id)
    }

    /// Fix round 1: whether the run's key `token` is still its own, as a step's stop check reads
    /// it (`None` while it is).
    pub(crate) fn external_key_refusal_for_test(
        &self,
        token: &LeaseToken,
    ) -> RuntimeHostResult<Option<actingcommand_scheduler::SchedulerError>> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::LendInstanceForTest)?
            .external_key_refusal(token)
    }
}

// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #501 S1: the process-tree runner. One program, named by its absolute path, with its
//! arguments and its working directory, runs in a job of its own until it exits, its deadline
//! comes or the caller's stop check says stop; then the runner ends every process left in the job
//! and checks, within a bound, that the job holds none. Workflow #501 S4: the host's external step
//! runs its program through it (`Channel`).
//!
//! - The job is new for each run; it has no name but where the caller has it known to the adb gate by one
//!   ([`NamedProcessTree`], since 0.12.198). It ends every process in it when its last handle closes
//!   (`KILL_ON_JOB_CLOSE`), so a Runtime that ends leaves no process of a tree behind, and a process
//!   of the tree that fails with an unhandled exception dies at once instead of waiting on an error
//!   dialog. The program starts with no window (`CREATE_NO_WINDOW`), with the user's default
//!   environment (none of this process's own, as HOSTDESK-3's start in `desktop.rs`; since 0.12.194
//!   with the variables the request names, since 0.12.195 without adb's own), and suspended
//!   until it is in the job, so nothing it starts is outside the job.
//! - It inherits no handle but its own three standard handles: the start names them in a handle
//!   list, so no other handle of the Runtime reaches the tree. The pipe ends it is given are
//!   inheritable only from just before its start until just after it (then this process closes its
//!   copies); the ends the runner or its caller keeps are never inheritable. Workflow #501 S4 fix
//!   round 1: that stretch holds the process's start lock
//!   (`actingcommand_contract::process_start`), which every other start of a child in the
//!   Runtime's process takes too, so no child started meanwhile inherits those ends.
//! - Whether it leaves this process's job is the judgment of `desktop.rs`
//!   (`DesktopControl::breakaway_allowed`): when this process is in no job, or its job lets a child
//!   leave it, the program starts outside it (`CREATE_BREAKAWAY_FROM_JOB`) and the new job is its
//!   only one; otherwise it starts inside it and the new job nests in this process's job (Windows 8
//!   and later; the new job is empty and has no UI limits, the conditions of nesting). An
//!   assignment the system refuses is a start that failed at its step `assign`, and the suspended
//!   process is ended at once.
//! - The boundary is the one of `adb.rs`'s executor: the stop check and the deadline are read before
//!   the start, at every poll (25 ms) and once more after an exit was seen; an exit seen once either
//!   came does not count. At the end, whatever it is, every process the job still holds is named by
//!   its image file name, the job is terminated, and the count of its processes is read again until
//!   it is zero or [`PROCESS_TREE_CONFIRM_BOUND`] has passed.
//! - Two wirings of the standard streams ([`ProcessTreeStdio`]), under the same wait, deadline,
//!   stop, end of the tree and count: `Collected`, where standard input is given nothing and
//!   standard output and standard error are each kept up to the request's limit (what is past it
//!   is read and dropped, and the output says it was cut); and `Channel`, the one a run whose
//!   program must answer a handshake uses, where the caller writes the program's standard input and
//!   reads its standard output itself, as requests and answers, while the runner waits
//!   ([`ProcessTreeChannel`], [`ProcessTreeChannelIo`]); standard error is kept as in `Collected`.
//!   The runner never reads what the caller reads: the bytes are the caller's, as they came.
//! - A read or a write of the channel never holds its caller: each returns by the earlier of its
//!   own bound and the run's deadline, and as soon as the stop check says stop, whether or not the
//!   program reads its input or writes its output. The blocking calls on the pipes are made by two
//!   threads, one per direction ([`ProcessTreeSystem::channel`]); the caller only waits on them,
//!   at most a poll at a time, and reads the stop check and the deadline between two waits. A
//!   thread left in a call the program does not answer ends when the tree ends and the pipe's other
//!   end closes. (An anonymous pipe's blocking call takes no timeout; overlapped calls need pipes
//!   opened for them, which these are not; the pipes' non-blocking mode is a legacy one the system
//!   tells not to use.)
//! - Every system call goes through [`ProcessTreeSystem`], [`ProcessTree`] and
//!   [`ProcessTreeChannelPipes`], so a test passes a fake system with a clock of its own;
//!   [`SystemProcessTree`] makes the calls on Windows and starts nothing on another platform.

use crate::desktop::{DesktopControl, SystemDesktop};
use std::ffi::OsString;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How long the runner waits for an exit between two reads of the stop check and the deadline (the
/// poll of `adb.rs`'s executor).
const POLL_INTERVAL: Duration = Duration::from_millis(25);

/// How long after the job was terminated the runner reads the count of its processes again before
/// it gives up and reports the tree not confirmed empty.
pub const PROCESS_TREE_CONFIRM_BOUND: Duration = Duration::from_secs(5);

/// How long the runner waits, after the tree was ended, for each reader of a collected stream to
/// reach the stream's end.
const READER_CLOSE_BOUND: Duration = Duration::from_secs(2);

/// The bytes a reader of a stream asks for at a time.
const READ_CHUNK: usize = 8 * 1024;

/// How many chunks of a channel's standard output its reader thread holds before it waits for the
/// caller to read them (so the program waits on a full pipe as it would without the thread).
const CHANNEL_CHUNKS: usize = 16;

/// Why a call of [`ProcessTreeSystem`], [`ProcessTree`] or [`ProcessTreeChannelPipes`] gave no
/// answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessTreeSystemError {
    /// This platform has no job objects.
    Unsupported,
    /// The system call failed with this error number.
    Os(u32),
    /// A read or a write of a pipe failed without an error number of the system: its kind.
    Io(ErrorKind),
}

impl ProcessTreeSystemError {
    fn of_io(error: &std::io::Error) -> Self {
        match error.raw_os_error().map(u32::try_from) {
            Some(Ok(code)) => Self::Os(code),
            _ => Self::Io(error.kind()),
        }
    }
}

/// What one wait on a channel's standard output found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessTreeReceived {
    /// The next bytes the program wrote, as it wrote them (never empty).
    Bytes(Vec<u8>),
    /// Nothing within the wait.
    Nothing,
    /// The stream ended: every process that could write it closed it (the program exited, or the
    /// tree was ended).
    Ended,
}

/// The pipes of a channel, as the system calls them: every call returns within the wait it is
/// given; the program's are [`ProcessTreeSystem::channel`]'s and a test passes its own.
pub trait ProcessTreeChannelPipes {
    /// Queues `bytes` for the program's standard input, after whatever is still queued; returns at
    /// once.
    fn send(&mut self, bytes: &[u8]) -> Result<(), ProcessTreeSystemError>;
    /// Waits at most `wait` until the pipe took every byte queued: `true` once it did.
    fn wait_sent(&mut self, wait: Duration) -> Result<bool, ProcessTreeSystemError>;
    /// Waits at most `wait` for what the program writes on its standard output next.
    fn receive(&mut self, wait: Duration) -> Result<ProcessTreeReceived, ProcessTreeSystemError>;
}

/// How a write of the channel ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessTreeChannelWrite {
    /// The pipe took every byte (the program may not have read them yet).
    Written,
    /// The write's deadline (the earlier of its own bound and the run's) came first; what the pipe
    /// had not taken stays queued, before what a later write queues.
    DeadlineReached,
    /// The stop check said stop first; what the pipe had not taken stays queued.
    Stopped,
    /// The pipe refused the bytes: the program closed its standard input, or it ended.
    Failed(ProcessTreeSystemError),
}

/// How a read of the channel ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessTreeChannelRead {
    /// The next bytes the program wrote on its standard output, as it wrote them (never empty).
    Bytes(Vec<u8>),
    /// The stream ended: the program and every process that held it closed it.
    Ended,
    /// The read's deadline (the earlier of its own bound and the run's) came first.
    DeadlineReached,
    /// The stop check said stop first.
    Stopped,
    /// Reading the pipe failed.
    Failed(ProcessTreeSystemError),
}

/// The channel to the started program, lent to the caller for one turn
/// ([`ProcessTreeChannel::serve`]): its reads and writes wait on the system's clock, never past the
/// run's deadline, and stop as soon as the run's stop check says stop.
pub struct ProcessTreeChannelIo<'a> {
    pipes: &'a mut dyn ProcessTreeChannelPipes,
    system: &'a dyn ProcessTreeSystem,
    /// The run's deadline, on the system's clock.
    deadline: Duration,
    stop: &'a dyn Fn() -> bool,
}

impl ProcessTreeChannelIo<'_> {
    /// The time left before the run's deadline; `None` once it came.
    pub fn time_left(&self) -> Option<Duration> {
        left_until(self.system, self.deadline)
    }

    /// Writes `bytes` to the program's standard input: returns once the pipe took them all, when
    /// the earlier of `within` from now and the run's deadline comes, or as soon as the stop check
    /// says stop.
    pub fn write(&mut self, bytes: &[u8], within: Duration) -> ProcessTreeChannelWrite {
        let until = self.turn_deadline(within);
        if (self.stop)() {
            return ProcessTreeChannelWrite::Stopped;
        }
        if left_until(self.system, until).is_none() {
            return ProcessTreeChannelWrite::DeadlineReached;
        }
        if let Err(error) = self.pipes.send(bytes) {
            return ProcessTreeChannelWrite::Failed(error);
        }
        loop {
            if (self.stop)() {
                return ProcessTreeChannelWrite::Stopped;
            }
            let Some(left) = left_until(self.system, until) else {
                return ProcessTreeChannelWrite::DeadlineReached;
            };
            match self.pipes.wait_sent(left.min(POLL_INTERVAL)) {
                Ok(true) => return ProcessTreeChannelWrite::Written,
                Ok(false) => {}
                Err(error) => return ProcessTreeChannelWrite::Failed(error),
            }
        }
    }

    /// Reads what the program writes on its standard output next: returns with the bytes as soon
    /// as there are some, at the stream's end, when the earlier of `within` from now and the run's
    /// deadline comes, or as soon as the stop check says stop.
    pub fn read(&mut self, within: Duration) -> ProcessTreeChannelRead {
        let until = self.turn_deadline(within);
        loop {
            if (self.stop)() {
                return ProcessTreeChannelRead::Stopped;
            }
            let Some(left) = left_until(self.system, until) else {
                return ProcessTreeChannelRead::DeadlineReached;
            };
            match self.pipes.receive(left.min(POLL_INTERVAL)) {
                Ok(ProcessTreeReceived::Bytes(bytes)) => {
                    return ProcessTreeChannelRead::Bytes(bytes);
                }
                Ok(ProcessTreeReceived::Ended) => return ProcessTreeChannelRead::Ended,
                Ok(ProcessTreeReceived::Nothing) => {}
                Err(error) => return ProcessTreeChannelRead::Failed(error),
            }
        }
    }

    /// Workflow #501 P2 fix round 1: waits without reading or writing anything: returns when the
    /// earliest of `within` from now, a poll (25 ms) and the run's deadline comes, and at once
    /// when the stop check says stop. What a caller waits with while it holds what the program
    /// asked and reads nothing more of it; what the program writes meanwhile stays in its pipe.
    pub fn pause(&self, within: Duration) {
        if (self.stop)() {
            return;
        }
        if let Some(left) = left_until(self.system, self.turn_deadline(within)) {
            self.system.pause(left.min(POLL_INTERVAL));
        }
    }

    /// The earlier of `within` from now and the run's deadline, on the system's clock.
    fn turn_deadline(&self, within: Duration) -> Duration {
        self.system.now().saturating_add(within).min(self.deadline)
    }
}

/// The time left before `deadline` on the clock of `system`; `None` once it came.
fn left_until(system: &dyn ProcessTreeSystem, deadline: Duration) -> Option<Duration> {
    deadline
        .checked_sub(system.now())
        .filter(|left| !left.is_zero())
}

/// The caller's side of a [`ProcessTreeStdio::Channel`] run.
pub trait ProcessTreeChannel {
    /// Called right after the start and then between two polls of the wait, as long as the run
    /// lasts: reads and writes the program's standard input and output through `io`, which
    /// returns at the run's deadline and at its stop whatever the program does. The runner reads
    /// the stop check and the deadline again, and waits a poll for the program's exit, after each
    /// turn.
    fn serve(&mut self, io: &mut ProcessTreeChannelIo<'_>);

    /// Workflow #501 S4: called once more when the started process exited by itself, before its
    /// tree is ended, so that the caller reads what the program wrote after the last turn and
    /// before its exit through `io`, which still returns at the run's deadline and at its stop.
    /// The caller bounds its own reads; by default it reads nothing.
    fn finish(&mut self, _io: &mut ProcessTreeChannelIo<'_>) {}
}

/// How the started process's standard streams are wired.
pub enum ProcessTreeStdio<'a> {
    /// Standard input is given nothing (its write end is closed as soon as the process started,
    /// so a read of it finds its end); standard output and standard error are each kept up to the
    /// request's limit.
    Collected,
    /// Standard input and standard output go to the caller's channel; standard error is kept up to
    /// the request's limit.
    Channel(&'a mut dyn ProcessTreeChannel),
}

/// One run of a process tree.
pub struct ProcessTreeRequest<'a> {
    /// The program, by its absolute path.
    pub program: &'a Path,
    /// Its arguments, each quoted on its command line as the C runtime reads it back.
    pub arguments: &'a [String],
    /// Its working directory, by its absolute path.
    pub directory: &'a Path,
    /// Since 0.12.194: the variables, by name and value, it starts with besides the user's default
    /// environment, each in place of the user's of the same name; empty: that environment alone.
    /// Since 0.12.195 that environment is taken without adb's variables that choose a device or a
    /// server or keep a server from ending.
    pub environment: &'a [(String, String)],
    /// The deadline: how long after the run's beginning the tree is ended, on the system's clock.
    pub time_limit: Duration,
    /// The caller's stop check: once it answers `true`, the tree is ended.
    pub stop: &'a dyn Fn() -> bool,
    /// The most bytes kept of each collected stream.
    pub output_limit: usize,
    /// How the standard streams are wired.
    pub stdio: ProcessTreeStdio<'a>,
}

/// What [`ProcessTreeSystem::start`] starts.
#[derive(Debug, Clone, Copy)]
pub struct ProcessTreeStart<'a> {
    pub program: &'a Path,
    pub arguments: &'a [String],
    pub directory: &'a Path,
    /// The request's variables ([`ProcessTreeRequest::environment`]).
    pub environment: &'a [(String, String)],
    /// Whether the program starts outside this process's job (`true`) or inside it, its new job
    /// then nested in this process's job (`false`).
    pub leave_own_job: bool,
}

/// The step of a start whose system call failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessTreeStartStep {
    /// The user's default environment could not be made.
    Environment,
    /// A pipe could not be made, or its inheritance set.
    Pipes,
    /// The job could not be made, or its limits set.
    Job,
    /// The list of the handles the program inherits could not be made.
    HandleList,
    /// The process could not be created.
    Create,
    /// The process could not be put into its job.
    Assign,
    /// The process, in its job, could not be resumed.
    Resume,
}

/// Why no process tree started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessTreeStartFailure {
    /// The program's path is not absolute: nothing was started.
    ProgramNotAbsolute,
    /// The working directory's path is not absolute: nothing was started.
    DirectoryNotAbsolute,
    /// The program's path, the directory, an argument or a variable holds a NUL character, which
    /// no command line and no environment carries: nothing was started.
    NulCharacter,
    /// This platform has no job objects: nothing was started.
    Unsupported,
    /// The system call of the step `step` failed with the system's error `os_error`.
    System {
        step: ProcessTreeStartStep,
        os_error: u32,
    },
}

/// What [`ProcessTreeSystem::start`] answers when it keeps nothing it started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessTreeStartError {
    pub failure: ProcessTreeStartFailure,
    /// A process the start created before it failed could not be confirmed ended.
    pub process_left: bool,
}

/// One started tree: the system calls on its job and its first process. Dropping it closes the
/// job, which ends whatever it still holds; a job with a name closes with its [`NamedProcessTree`], a
/// moment later.
pub trait ProcessTree {
    /// Waits at most `wait` for the started process to exit: its exit code once it exited,
    /// `None` while it runs.
    fn wait_exit(&mut self, wait: Duration) -> Result<Option<u32>, ProcessTreeSystemError>;
    /// How many processes of the job have not exited.
    fn active_processes(&mut self) -> Result<u32, ProcessTreeSystemError>;
    /// The image file name of each process the job holds now (the file name alone: no folder, no
    /// command line), in the order the system lists them.
    fn image_names(&mut self) -> Result<Vec<String>, ProcessTreeSystemError>;
    /// Terminates every process of the job.
    fn terminate(&mut self) -> Result<(), ProcessTreeSystemError>;
}

/// A process the system started in its job, running, with the ends of its three standard streams
/// this process keeps (none of them inheritable).
pub struct StartedProcessTree {
    pub process_id: u32,
    pub tree: Box<dyn ProcessTree>,
    /// The write end of its standard input: closed at once by a `Collected` run, the channel's in a
    /// `Channel` run.
    pub input: Box<dyn Write + Send>,
    /// The read end of its standard output: collected by a `Collected` run, the channel's in a
    /// `Channel` run.
    pub output: Box<dyn Read + Send>,
    /// The read end of its standard error, collected.
    pub error_output: Box<dyn Read + Send>,
}

/// The system calls of a run; the program's are [`SystemProcessTree`] and a test passes its own.
pub trait ProcessTreeSystem {
    /// Whether a process started now may leave this process's job: `false` when this process is
    /// in a job that lets no child leave it, or that could not be read.
    fn may_leave_own_job(&self) -> bool;
    /// Starts `start` suspended in a new job of its own (which ends its processes when it closes),
    /// with no window, the user's default environment with the start's own variables and no
    /// inherited handle but its three standard ones, then resumes it.
    fn start(
        &self,
        start: &ProcessTreeStart<'_>,
    ) -> Result<StartedProcessTree, ProcessTreeStartError>;
    /// The pipes of a `Channel` run over the started process's standard `input` and `output`,
    /// whose every call returns within the wait it is given.
    fn channel(
        &self,
        input: Box<dyn Write + Send>,
        output: Box<dyn Read + Send>,
    ) -> Box<dyn ProcessTreeChannelPipes>;
    /// The clock the deadline and the bounds are measured by: a monotonic reading from an origin
    /// of the system's own.
    fn now(&self) -> Duration;
    /// Waits `duration` (a test's clock moves instead).
    fn pause(&self, duration: Duration);
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessTreeEnd {
    /// The started process exited by itself with this exit code, before the deadline and the
    /// stop.
    Exited { exit_code: u32 },
    /// The deadline came first.
    DeadlineReached,
    /// The stop check said stop first.
    Stopped,
    /// Nothing ran: why.
    StartFailed(ProcessTreeStartFailure),
    /// The wait for the started process failed.
    WaitFailed(ProcessTreeSystemError),
}

/// What the end of a run did to its tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessTreeCleanup {
    /// The job was read holding no process: every process of the tree is gone (or none started).
    pub confirmed: bool,
    /// How many processes the last count found; `None` when it failed or no count was made.
    pub remaining: Option<u32>,
    /// The image file name of each process the job held when the runner terminated it, as listed
    /// just before; empty when nothing was left to end.
    pub ended_images: Vec<String>,
    /// The first call of the cleanup that failed (a count, the listing or the termination).
    pub failure: Option<ProcessTreeSystemError>,
}

/// One collected stream.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProcessTreeOutput {
    /// The first bytes the stream gave, at most the request's limit.
    pub bytes: Vec<u8>,
    /// The stream gave more than the limit: the rest was read and dropped.
    pub truncated: bool,
    /// How many bytes the stream gave in all, as far as it was read.
    pub total: u64,
    /// The stream was read to its end; `false` when its reader still waited at the close bound,
    /// a read failed or no reader could be started.
    pub read_to_end: bool,
}

/// What one run did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessTreeRun {
    pub end: ProcessTreeEnd,
    /// The started process's id; `None` when nothing started.
    pub process_id: Option<u32>,
    /// The program was started outside this process's job (`false`: inside it, its job nested, or
    /// nothing started).
    pub left_own_job: bool,
    pub cleanup: ProcessTreeCleanup,
    /// Standard output, collected; `None` when it went to the caller's channel.
    pub output: Option<ProcessTreeOutput>,
    /// Standard error, collected.
    pub error_output: ProcessTreeOutput,
    /// From the run's beginning to the end of its cleanup, on the system's clock.
    pub elapsed: Duration,
}

/// Runs `request` through `system`: starts its program in a job of its own, waits for its exit,
/// its deadline or its stop, then ends whatever the job still holds and confirms it empty within
/// [`PROCESS_TREE_CONFIRM_BOUND`].
pub fn run_process_tree(
    system: &dyn ProcessTreeSystem,
    request: ProcessTreeRequest<'_>,
) -> ProcessTreeRun {
    let began = system.now();
    let ProcessTreeRequest {
        program,
        arguments,
        directory,
        environment,
        time_limit,
        stop,
        output_limit,
        mut stdio,
    } = request;
    let collected = matches!(stdio, ProcessTreeStdio::Collected);
    let deadline = began.saturating_add(time_limit);
    let elapsed = || system.now().saturating_sub(began);
    let time_left = || left_until(system, deadline);
    let not_started = |end: ProcessTreeEnd, process_left: bool| ProcessTreeRun {
        end,
        process_id: None,
        left_own_job: false,
        cleanup: ProcessTreeCleanup {
            confirmed: !process_left,
            remaining: (!process_left).then_some(0),
            ended_images: Vec::new(),
            failure: None,
        },
        output: collected.then(ProcessTreeOutput::default),
        error_output: ProcessTreeOutput::default(),
        elapsed: elapsed(),
    };

    if let Some(failure) = refused_command(program, arguments, directory, environment) {
        return not_started(ProcessTreeEnd::StartFailed(failure), false);
    }
    if stop() {
        return not_started(ProcessTreeEnd::Stopped, false);
    }
    if time_left().is_none() {
        return not_started(ProcessTreeEnd::DeadlineReached, false);
    }
    let leave_own_job = system.may_leave_own_job();
    let start = ProcessTreeStart {
        program,
        arguments,
        directory,
        environment,
        leave_own_job,
    };
    let StartedProcessTree {
        process_id,
        mut tree,
        input,
        output,
        error_output,
    } = match system.start(&start) {
        Ok(started) => started,
        Err(error) => {
            return not_started(
                ProcessTreeEnd::StartFailed(error.failure),
                error.process_left,
            );
        }
    };
    let error_reader = OutputReader::spawn(error_output, output_limit);
    let (output_reader, mut pipes) = if collected {
        // Standard input is given nothing: its end comes at once.
        drop(input);
        (Some(OutputReader::spawn(output, output_limit)), None)
    } else {
        (None, Some(system.channel(input, output)))
    };

    let end = loop {
        if stop() {
            break ProcessTreeEnd::Stopped;
        }
        let Some(mut left) = time_left() else {
            break ProcessTreeEnd::DeadlineReached;
        };
        if let (ProcessTreeStdio::Channel(channel), Some(pipes)) = (&mut stdio, pipes.as_mut()) {
            channel.serve(&mut ProcessTreeChannelIo {
                pipes: &mut **pipes,
                system,
                deadline,
                stop,
            });
            if stop() {
                break ProcessTreeEnd::Stopped;
            }
            let Some(after_turn) = time_left() else {
                break ProcessTreeEnd::DeadlineReached;
            };
            left = after_turn;
        }
        match tree.wait_exit(left.min(POLL_INTERVAL)) {
            Ok(Some(exit_code)) => {
                // As `adb.rs`'s executor: an exit seen once the stop or the deadline came does not
                // count.
                if stop() {
                    break ProcessTreeEnd::Stopped;
                }
                if time_left().is_none() {
                    break ProcessTreeEnd::DeadlineReached;
                }
                break ProcessTreeEnd::Exited { exit_code };
            }
            Ok(None) => {}
            Err(error) => break ProcessTreeEnd::WaitFailed(error),
        }
    };
    // Workflow #501 S4: a program that exited by itself may have written its last bytes after the
    // caller's last turn; the caller reads them once before the tree is ended.
    if let (ProcessTreeEnd::Exited { .. }, ProcessTreeStdio::Channel(channel), Some(pipes)) =
        (&end, &mut stdio, pipes.as_mut())
    {
        channel.finish(&mut ProcessTreeChannelIo {
            pipes: &mut **pipes,
            system,
            deadline,
            stop,
        });
    }

    let cleanup = end_tree(system, &mut *tree);
    // Closing the job ends whatever it still holds, one with a name once its `NamedProcessTree` is gone
    // too; the channel's threads end with the pipes.
    drop(tree);
    drop(pipes);
    let spent = elapsed();
    ProcessTreeRun {
        end,
        process_id: Some(process_id),
        left_own_job: leave_own_job,
        cleanup,
        output: output_reader.map(OutputReader::finish),
        error_output: error_reader.finish(),
        elapsed: spent,
    }
}

/// Why `program`, `arguments`, `directory` and `environment` start nothing, if they do not.
fn refused_command(
    program: &Path,
    arguments: &[String],
    directory: &Path,
    environment: &[(String, String)],
) -> Option<ProcessTreeStartFailure> {
    if !program.is_absolute() {
        return Some(ProcessTreeStartFailure::ProgramNotAbsolute);
    }
    if !directory.is_absolute() {
        return Some(ProcessTreeStartFailure::DirectoryNotAbsolute);
    }
    if program.to_string_lossy().contains('\0')
        || directory.to_string_lossy().contains('\0')
        || arguments.iter().any(|argument| argument.contains('\0'))
        || environment
            .iter()
            .any(|(name, value)| name.contains('\0') || value.contains('\0'))
    {
        return Some(ProcessTreeStartFailure::NulCharacter);
    }
    None
}

/// Ends what the job of `tree` still holds: names each process by its image file name, terminates
/// the job, and reads the count of its processes until it is zero or the confirmation bound has
/// passed. A job already empty is only counted.
fn end_tree(system: &dyn ProcessTreeSystem, tree: &mut dyn ProcessTree) -> ProcessTreeCleanup {
    let mut failure = None;
    match tree.active_processes() {
        Ok(0) => {
            return ProcessTreeCleanup {
                confirmed: true,
                remaining: Some(0),
                ended_images: Vec::new(),
                failure: None,
            };
        }
        Ok(_) => {}
        Err(error) => failure = Some(error),
    }
    let ended_images = match tree.image_names() {
        Ok(names) => names,
        Err(error) => {
            failure.get_or_insert(error);
            Vec::new()
        }
    };
    if let Err(error) = tree.terminate() {
        failure.get_or_insert(error);
    }
    let terminated = system.now();
    loop {
        let remaining = match tree.active_processes() {
            Ok(count) => Some(count),
            Err(error) => {
                failure.get_or_insert(error);
                None
            }
        };
        let confirmed = remaining == Some(0);
        if confirmed || system.now().saturating_sub(terminated) >= PROCESS_TREE_CONFIRM_BOUND {
            return ProcessTreeCleanup {
                confirmed,
                remaining,
                ended_images,
                failure,
            };
        }
        system.pause(POLL_INTERVAL);
    }
}

/// What a reader of a collected stream has read.
#[derive(Default)]
struct Collected {
    bytes: Vec<u8>,
    total: u64,
    ended: bool,
}

fn collected_of(collected: &Mutex<Collected>) -> MutexGuard<'_, Collected> {
    collected.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sends the completion signal when a reader thread ends, also while a panic unwinds (as
/// `adb.rs`'s pipe readers). The receiver lives until the signal came or the run gave up on it,
/// so a failed send hides nothing: the run reads what the reader collected either way.
struct ReaderDone(mpsc::Sender<()>);

impl Drop for ReaderDone {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

/// A thread that reads one collected stream to its end, keeping its first bytes up to the limit
/// and reading the rest only to drop it, so the process never waits on a full pipe.
struct OutputReader {
    collected: Arc<Mutex<Collected>>,
    running: Option<(mpsc::Receiver<()>, JoinHandle<()>)>,
}

impl OutputReader {
    /// Starts the reader of `stream`. When no thread can be started, the stream is dropped (so a
    /// write into it fails instead of waiting) and the output reads as not read to its end.
    fn spawn(stream: Box<dyn Read + Send>, limit: usize) -> Self {
        let collected = Arc::new(Mutex::new(Collected::default()));
        let shared = Arc::clone(&collected);
        let (sender, done) = mpsc::channel();
        let running = thread::Builder::new()
            .name("process-tree-output".to_owned())
            .spawn(move || {
                // Declared first, dropped last: the stream is closed before the signal.
                let _done = ReaderDone(sender);
                read_bounded(stream, limit, &shared);
            })
            .ok()
            .map(|handle| (done, handle));
        Self { collected, running }
    }

    /// What the reader collected, once it reached the stream's end or the close bound passed (a
    /// reader still waiting is left to end by itself).
    fn finish(self) -> ProcessTreeOutput {
        let Self { collected, running } = self;
        let mut joined = false;
        if let Some((done, handle)) = running
            && !matches!(
                done.recv_timeout(READER_CLOSE_BOUND),
                Err(RecvTimeoutError::Timeout)
            )
        {
            joined = handle.join().is_ok();
        }
        let collected = collected_of(&collected);
        ProcessTreeOutput {
            bytes: collected.bytes.clone(),
            truncated: collected.total > collected.bytes.len() as u64,
            total: collected.total,
            read_to_end: joined && collected.ended,
        }
    }
}

/// Reads `stream` to its end into `collected`, keeping at most `limit` bytes; a read that fails
/// ends it without its end seen.
fn read_bounded(mut stream: Box<dyn Read + Send>, limit: usize, collected: &Mutex<Collected>) {
    let mut chunk = vec![0u8; READ_CHUNK];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => {
                collected_of(collected).ended = true;
                return;
            }
            Ok(read) => {
                let mut collected = collected_of(collected);
                let room = limit.saturating_sub(collected.bytes.len());
                collected.bytes.extend_from_slice(&chunk[..read.min(room)]);
                collected.total = collected.total.saturating_add(read as u64);
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

/// One chunk of a channel's standard output, or the failure that ended its reading.
type Chunk = Result<Vec<u8>, ProcessTreeSystemError>;

/// The pipes of a channel on two threads, one per direction, so that no call waits longer than it
/// is told: a writer thread writes what is queued into standard input in order and acknowledges
/// each queued piece; a reader thread reads standard output a chunk at a time and holds at most
/// [`CHANNEL_CHUNKS`] chunks the caller has not taken. The calls wait on their channels with the
/// bound they are given. When the pipes are dropped, the writer ends after its current write and
/// the reader after its current read; a write or a read the program does not answer ends when the
/// tree ends and closes the pipe's other end.
struct ThreadedPipes {
    queue: Option<mpsc::Sender<Vec<u8>>>,
    acknowledged: mpsc::Receiver<Result<(), ProcessTreeSystemError>>,
    /// Pieces queued and not yet acknowledged.
    pending: usize,
    write_failure: Option<ProcessTreeSystemError>,
    chunks: mpsc::Receiver<Chunk>,
    ended: bool,
    read_failure: Option<ProcessTreeSystemError>,
}

impl ThreadedPipes {
    fn new(input: Box<dyn Write + Send>, output: Box<dyn Read + Send>) -> Self {
        let (queue, queued) = mpsc::channel::<Vec<u8>>();
        let (acknowledge, acknowledged) = mpsc::channel();
        let writer = thread::Builder::new()
            .name("process-tree-input".to_owned())
            .spawn(move || write_queued(input, &queued, &acknowledge));
        let (deliver, chunks) = mpsc::sync_channel(CHANNEL_CHUNKS);
        let reader = thread::Builder::new()
            .name("process-tree-channel-output".to_owned())
            .spawn(move || read_chunks(output, &deliver));
        Self {
            queue: writer.is_ok().then_some(queue),
            acknowledged,
            pending: 0,
            write_failure: writer
                .err()
                .map(|error| ProcessTreeSystemError::of_io(&error)),
            chunks,
            ended: false,
            read_failure: reader
                .err()
                .map(|error| ProcessTreeSystemError::of_io(&error)),
        }
    }
}

/// The writer thread of [`ThreadedPipes`]: writes each queued piece and acknowledges it, until the
/// queue closes or a write fails.
fn write_queued(
    mut input: Box<dyn Write + Send>,
    queued: &mpsc::Receiver<Vec<u8>>,
    acknowledge: &mpsc::Sender<Result<(), ProcessTreeSystemError>>,
) {
    for bytes in queued {
        let written = input
            .write_all(&bytes)
            .and_then(|()| input.flush())
            .map_err(|error| ProcessTreeSystemError::of_io(&error));
        let failed = written.is_err();
        if acknowledge.send(written).is_err() || failed {
            return;
        }
    }
}

/// The reader thread of [`ThreadedPipes`]: delivers each chunk read, until the stream ends (the
/// thread ends, which tells the end), a read fails (delivered) or nobody takes the chunks.
fn read_chunks(mut output: Box<dyn Read + Send>, deliver: &mpsc::SyncSender<Chunk>) {
    let mut chunk = vec![0u8; READ_CHUNK];
    loop {
        let read = match output.read(&mut chunk) {
            Ok(0) => return,
            Ok(read) => Ok(chunk[..read].to_vec()),
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => Err(ProcessTreeSystemError::of_io(&error)),
        };
        let failed = read.is_err();
        if deliver.send(read).is_err() || failed {
            return;
        }
    }
}

impl ProcessTreeChannelPipes for ThreadedPipes {
    fn send(&mut self, bytes: &[u8]) -> Result<(), ProcessTreeSystemError> {
        if let Some(failure) = self.write_failure {
            return Err(failure);
        }
        let queued = self
            .queue
            .as_ref()
            .is_some_and(|queue| queue.send(bytes.to_vec()).is_ok());
        if !queued {
            // The writer ended after a failed write.
            let failure = ProcessTreeSystemError::Io(ErrorKind::BrokenPipe);
            self.write_failure = Some(failure);
            return Err(failure);
        }
        self.pending += 1;
        Ok(())
    }

    fn wait_sent(&mut self, wait: Duration) -> Result<bool, ProcessTreeSystemError> {
        let until = Instant::now() + wait;
        while self.pending > 0 {
            if let Some(failure) = self.write_failure {
                return Err(failure);
            }
            let left = until.saturating_duration_since(Instant::now());
            match self.acknowledged.recv_timeout(left) {
                Ok(Ok(())) => self.pending -= 1,
                Ok(Err(failure)) => self.write_failure = Some(failure),
                Err(RecvTimeoutError::Timeout) => return Ok(false),
                Err(RecvTimeoutError::Disconnected) => {
                    self.write_failure = Some(ProcessTreeSystemError::Io(ErrorKind::BrokenPipe));
                }
            }
        }
        match self.write_failure {
            Some(failure) => Err(failure),
            None => Ok(true),
        }
    }

    fn receive(&mut self, wait: Duration) -> Result<ProcessTreeReceived, ProcessTreeSystemError> {
        if let Some(failure) = self.read_failure {
            return Err(failure);
        }
        if self.ended {
            return Ok(ProcessTreeReceived::Ended);
        }
        match self.chunks.recv_timeout(wait) {
            Ok(Ok(bytes)) => Ok(ProcessTreeReceived::Bytes(bytes)),
            Ok(Err(failure)) => {
                self.read_failure = Some(failure);
                Err(failure)
            }
            Err(RecvTimeoutError::Timeout) => Ok(ProcessTreeReceived::Nothing),
            Err(RecvTimeoutError::Disconnected) => {
                self.ended = true;
                Ok(ProcessTreeReceived::Ended)
            }
        }
    }
}

/// The command line `program` and `arguments` start with: the program in double quotes, then each
/// argument after one blank, quoted where it needs it as the C runtime reads a command line back
/// (`CommandLineToArgvW`).
#[cfg_attr(not(windows), allow(dead_code))]
fn command_line(program: &Path, arguments: &[String]) -> OsString {
    let mut line = OsString::from("\"");
    line.push(program.as_os_str());
    line.push("\"");
    for argument in arguments {
        line.push(" ");
        line.push(quoted_argument(argument));
    }
    line
}

/// `argument` as one argument of a command line: as it is when it is not empty and holds no blank
/// and no quote; else in double quotes, a quote inside it and the backslashes before it escaped,
/// and the backslashes before the closing quote doubled.
#[cfg_attr(not(windows), allow(dead_code))]
fn quoted_argument(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '\n', '\u{b}', '"']) {
        return argument.to_owned();
    }
    let mut quoted = String::from("\"");
    let mut backslashes = 0usize;
    for character in argument.chars() {
        match character {
            '\\' => backslashes += 1,
            '"' => {
                quoted.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                quoted.push('"');
                backslashes = 0;
            }
            other => {
                quoted.extend(std::iter::repeat_n('\\', backslashes));
                quoted.push(other);
                backslashes = 0;
            }
        }
    }
    quoted.extend(std::iter::repeat_n('\\', backslashes * 2));
    quoted.push('"');
    quoted
}

/// Since 0.12.194: an environment block (`name=value` texts in UTF-16, each ended by a NUL, then one
/// more NUL) of `entries`, the user's own in their order, with `added` in place of any of the same
/// name whatever its case; the block is kept in the order of the names, as the system asks. Since
/// 0.12.195 none of adb's variables the Runtime sets or clears for its own adb children
/// (`actingcommand_contract::adb_child`) is among `entries` any more: a program run here is none of
/// them, and what a person set for their own adb would point its adb at a server past the Runtime's.
#[cfg_attr(not(windows), allow(dead_code))]
fn environment_block(entries: &[Vec<u16>], added: &[(String, String)]) -> Vec<u16> {
    // The name of an entry in upper case, as names are compared; a drive's own entry (`=C:=…`)
    // begins with the sign, which is then part of its name.
    let name = |entry: &[u16]| -> Vec<u16> {
        let end = entry
            .iter()
            .skip(1)
            .position(|unit| *unit == u16::from(b'='))
            .map_or(entry.len(), |at| at + 1);
        String::from_utf16_lossy(&entry[..end])
            .to_uppercase()
            .encode_utf16()
            .collect()
    };
    let mut kept = entries
        .iter()
        .map(|entry| (name(entry), entry.clone()))
        .filter(|(name, _)| {
            !actingcommand_contract::adb_child::is_adb_variable(&String::from_utf16_lossy(name))
        })
        .collect::<Vec<_>>();
    for (added_name, value) in added {
        let entry = format!("{added_name}={value}")
            .encode_utf16()
            .collect::<Vec<_>>();
        let key = name(&entry);
        kept.retain(|(other, _)| *other != key);
        let at = kept
            .iter()
            .position(|(other, _)| *other > key)
            .unwrap_or(kept.len());
        kept.insert(at, (key, entry));
    }
    let mut block = Vec::new();
    for (_, entry) in kept {
        block.extend(entry);
        block.push(0);
    }
    block.push(0);
    block
}

/// The program's monotonic clock, from the first reading of this process.
fn monotonic_now() -> Duration {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed()
}

/// The system calls of a run on this machine: on Windows a job, three pipes and a suspended start;
/// on another platform every start is [`ProcessTreeStartFailure::Unsupported`].
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemProcessTree;

impl ProcessTreeSystem for SystemProcessTree {
    fn may_leave_own_job(&self) -> bool {
        // The judgment `desktop.rs` makes before a host program's start leaves the job.
        matches!(SystemDesktop.breakaway_allowed(), Ok(true))
    }

    #[cfg(windows)]
    fn start(
        &self,
        start: &ProcessTreeStart<'_>,
    ) -> Result<StartedProcessTree, ProcessTreeStartError> {
        os::start(start, None)
    }

    #[cfg(not(windows))]
    fn start(
        &self,
        _start: &ProcessTreeStart<'_>,
    ) -> Result<StartedProcessTree, ProcessTreeStartError> {
        Err(ProcessTreeStartError {
            failure: ProcessTreeStartFailure::Unsupported,
            process_left: false,
        })
    }

    fn channel(
        &self,
        input: Box<dyn Write + Send>,
        output: Box<dyn Read + Send>,
    ) -> Box<dyn ProcessTreeChannelPipes> {
        Box::new(ThreadedPipes::new(input, output))
    }

    fn now(&self) -> Duration {
        monotonic_now()
    }

    fn pause(&self, duration: Duration) {
        thread::sleep(duration);
    }
}

/// Since 0.12.198 (`contracts/linear-steps.md`, "External steps", "The adb gate"): the calls of
/// [`SystemProcessTree`], but the job a tree is started in has one of the names the adb gate knows
/// external steps by (`actingcommand_contract::adb_lent::step_job_name`), so that the gate can ask the
/// system whether a process is of that tree. Every session of the machine sees the name, and the current
/// user alone can open the job. The job is this value's too: it closes, which ends whatever it still holds,
/// once both the tree and this value are gone. For one run.
pub struct NamedProcessTree {
    number: u32,
    session_alone: Option<u32>,
    #[cfg(windows)]
    job: os::OwnedHandle,
}

impl NamedProcessTree {
    /// Makes the job by a name no other job has now, by one of this session alone where the system gives no
    /// machine-wide one; the names are taken in turn, so that one that was just given back is not the next
    /// one's.
    pub fn new() -> Result<Self, ProcessTreeSystemError> {
        #[cfg(windows)]
        {
            let os::NamedJob {
                number,
                job,
                session_alone,
            } = os::named_job().map_err(ProcessTreeSystemError::Os)?;
            Ok(Self {
                number,
                session_alone,
                job,
            })
        }
        #[cfg(not(windows))]
        {
            Err(ProcessTreeSystemError::Unsupported)
        }
    }

    /// The number of its name.
    pub const fn number(&self) -> u32 {
        self.number
    }

    /// The system's number for why its name is one of this session alone, which a gate in another session
    /// does not see; `None` for a machine-wide one.
    pub const fn session_alone(&self) -> Option<u32> {
        self.session_alone
    }
}

impl ProcessTreeSystem for NamedProcessTree {
    fn may_leave_own_job(&self) -> bool {
        SystemProcessTree.may_leave_own_job()
    }

    #[cfg(windows)]
    fn start(
        &self,
        start: &ProcessTreeStart<'_>,
    ) -> Result<StartedProcessTree, ProcessTreeStartError> {
        os::start(start, Some(&self.job))
    }

    #[cfg(not(windows))]
    fn start(
        &self,
        start: &ProcessTreeStart<'_>,
    ) -> Result<StartedProcessTree, ProcessTreeStartError> {
        SystemProcessTree.start(start)
    }

    fn channel(
        &self,
        input: Box<dyn Write + Send>,
        output: Box<dyn Read + Send>,
    ) -> Box<dyn ProcessTreeChannelPipes> {
        SystemProcessTree.channel(input, output)
    }

    fn now(&self) -> Duration {
        SystemProcessTree.now()
    }

    fn pause(&self, duration: Duration) {
        SystemProcessTree.pause(duration);
    }
}

/// The Windows calls: the job, the pipes, the start, and the reads and the termination of a
/// started tree.
#[cfg(windows)]
mod os {
    use super::{
        ProcessTree, ProcessTreeStart, ProcessTreeStartError, ProcessTreeStartFailure,
        ProcessTreeStartStep, ProcessTreeSystemError, StartedProcessTree, command_line,
        environment_block,
    };
    use actingcommand_contract::adb_lent::{MACHINE_WIDE_STEP_JOBS, step_job_name};
    use std::ffi::{OsStr, c_void};
    use std::mem::{size_of, size_of_val, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{
        CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_ACCESS_DENIED,
        ERROR_ALREADY_EXISTS, ERROR_INVALID_HANDLE, ERROR_MORE_DATA, GetLastError, HANDLE,
        HANDLE_FLAG_INHERIT, LocalFree, SetHandleInformation, SetLastError, WAIT_OBJECT_0,
        WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{
        PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Environment::{
        CreateEnvironmentBlock, DestroyEnvironmentBlock,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
        JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectBasicAccountingInformation, JobObjectBasicProcessIdList,
        JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
        TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
        CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
        GetCurrentProcess, GetExitCodeProcess, InitializeProcThreadAttributeList, OpenProcess,
        OpenProcessToken, PROCESS_INFORMATION, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, ResumeThread,
        STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW, TerminateProcess,
        UpdateProcThreadAttribute, WaitForSingleObject,
    };
    use windows_sys::core::BOOL;

    /// `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`: the handles a child inherits, and no other.
    const PROC_THREAD_ATTRIBUTE_HANDLE_LIST: usize = 0x0002_0002;
    /// The exit code the runner gives a process it ends.
    const ENDED_EXIT_CODE: u32 = 1;
    /// How long a start that failed after its process was created waits for that process to end,
    /// in milliseconds.
    const FAILED_START_END_WAIT_MS: u32 = 2_000;
    /// The bytes before the ids of a job's process id list: its two 32-bit counts.
    const ID_LIST_HEADER_BYTES: usize = 8;
    /// The room for ids a job's first listing gives.
    const FIRST_ID_ROOM: usize = 64;
    /// How many listings a job's ids get when the job grows between them.
    const ID_LISTINGS: usize = 4;
    /// The longest program path read, in UTF-16 units (the extended path limit).
    const IMAGE_PATH_UNITS: usize = 32_768;

    pub(super) struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            // SAFETY: the wrapper holds a handle a Win32 call returned, closed exactly once.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    /// The user's default environment block (`CreateEnvironmentBlock` of this process's token,
    /// nothing of this process's own environment), destroyed when it is dropped.
    struct EnvironmentBlock(*mut c_void);

    impl Drop for EnvironmentBlock {
        fn drop(&mut self) {
            // SAFETY: a block `CreateEnvironmentBlock` returned, destroyed exactly once.
            unsafe {
                DestroyEnvironmentBlock(self.0);
            }
        }
    }

    impl EnvironmentBlock {
        /// Since 0.12.194: the block's entries, each without its NUL.
        fn entries(&self) -> Vec<Vec<u16>> {
            let mut entries = Vec::new();
            let mut unit = self.0.cast_const().cast::<u16>();
            loop {
                let mut entry = Vec::new();
                // SAFETY: a live block `CreateEnvironmentBlock` returned: UTF-16 texts each ended
                // by a NUL, the last followed by one more NUL, at which the reading stops.
                unsafe {
                    while unit.read() != 0 {
                        entry.push(unit.read());
                        unit = unit.add(1);
                    }
                    if entry.is_empty() {
                        return entries;
                    }
                    unit = unit.add(1);
                }
                entries.push(entry);
            }
        }
    }

    /// A thread attribute list of one attribute, the handles a child inherits; deleted when it is
    /// dropped.
    struct HandleList {
        /// The list's memory, in words so that it is aligned.
        list: Vec<usize>,
        /// The handles the attribute points to, boxed so that they stay where they are as long as
        /// the list.
        handles: Box<[HANDLE; 3]>,
    }

    impl HandleList {
        fn new(handles: [HANDLE; 3]) -> Result<Self, u32> {
            let mut size = 0usize;
            // SAFETY: no list and a writable size: the call only tells the size a list of one
            // attribute needs (and answers a failure, as documented).
            unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size) };
            if size == 0 {
                return Err(last_error());
            }
            let mut list = vec![0usize; size.div_ceil(size_of::<usize>())];
            // SAFETY: a writable, aligned block of at least `size` bytes.
            let initialized = unsafe {
                InitializeProcThreadAttributeList(
                    list.as_mut_ptr().cast::<c_void>(),
                    1,
                    0,
                    &mut size,
                )
            };
            if initialized == 0 {
                return Err(last_error());
            }
            // From here on its drop deletes the list.
            let mut attributes = Self {
                list,
                handles: Box::new(handles),
            };
            let value = attributes.handles.as_ptr().cast::<c_void>();
            let value_size = size_of_val(&*attributes.handles);
            // SAFETY: an initialized list of one attribute, and the handles it points to, which
            // `attributes` keeps where they are as long as the list.
            let updated = unsafe {
                UpdateProcThreadAttribute(
                    attributes.pointer(),
                    0,
                    PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                    value,
                    value_size,
                    null_mut(),
                    null(),
                )
            };
            if updated == 0 {
                return Err(last_error());
            }
            Ok(attributes)
        }

        fn pointer(&mut self) -> *mut c_void {
            self.list.as_mut_ptr().cast::<c_void>()
        }
    }

    impl Drop for HandleList {
        fn drop(&mut self) {
            // SAFETY: a list `InitializeProcThreadAttributeList` initialized, deleted exactly once.
            unsafe { DeleteProcThreadAttributeList(self.pointer()) };
        }
    }

    /// A started tree: its job and its first process.
    struct SystemTree {
        job: OwnedHandle,
        process: OwnedHandle,
    }

    fn last_error() -> u32 {
        // SAFETY: reads the calling thread's last error.
        unsafe { GetLastError() }
    }

    fn os_error() -> ProcessTreeSystemError {
        ProcessTreeSystemError::Os(last_error())
    }

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(Some(0)).collect()
    }

    fn failed(step: ProcessTreeStartStep, os_error: u32) -> ProcessTreeStartError {
        ProcessTreeStartError {
            failure: ProcessTreeStartFailure::System { step, os_error },
            process_left: false,
        }
    }

    fn io_error_code(error: &std::io::Error) -> u32 {
        error
            .raw_os_error()
            .and_then(|code| u32::try_from(code).ok())
            .unwrap_or(0)
    }

    /// The user's default environment, as the shell starts a program with (HOSTDESK-3's).
    fn user_environment() -> Result<EnvironmentBlock, u32> {
        let mut token: HANDLE = null_mut();
        // SAFETY: this process's pseudo handle, query and duplicate access and a writable handle.
        let opened = unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_IMPERSONATE,
                &mut token,
            )
        };
        if opened == 0 {
            return Err(last_error());
        }
        let token = OwnedHandle(token);
        let mut block: *mut c_void = null_mut();
        // SAFETY: a writable block pointer and a live token; nothing of this process's own
        // environment is inherited.
        if unsafe { CreateEnvironmentBlock(&mut block, token.0, 0) } == 0 {
            return Err(last_error());
        }
        Ok(EnvironmentBlock(block))
    }

    /// A new job that ends its processes when its last handle closes, and lets a process that
    /// fails with an unhandled exception die at once.
    fn new_job() -> Result<OwnedHandle, u32> {
        // SAFETY: no security attributes and no name: a new, unnamed job.
        let job = unsafe { CreateJobObjectW(null(), null()) };
        if job.is_null() {
            return Err(last_error());
        }
        let job = OwnedHandle(job);
        set_limits(&job)?;
        Ok(job)
    }

    /// Since 0.12.198: who reaches a job that has a name: its access list, protected from inheritance, has
    /// one entry, the user's whose steps' names they are. No other account of the machine opens such a job,
    /// to end what is in it or to ask who is; that user's own processes do, in every session.
    struct UserAlone {
        user: String,
        descriptor: PSECURITY_DESCRIPTOR,
    }

    impl UserAlone {
        /// The current user.
        fn new() -> Result<Self, u32> {
            let user = actingcommand_host_metrics::current_user_sid()?;
            let entry = wide(OsStr::new(&format!("D:P(A;;GA;;;{user})")));
            let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
            // SAFETY: a NUL-terminated text, a writable pointer, and no size asked for.
            let made = unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    entry.as_ptr(),
                    SDDL_REVISION_1,
                    &mut descriptor,
                    null_mut(),
                )
            };
            if made == 0 {
                return Err(last_error());
            }
            Ok(Self { user, descriptor })
        }

        /// A new job by the name numbered `number`; the error is the system's number, one of
        /// [`NAME_TAKEN`] where the name is another object's.
        fn job(&self, number: u32) -> Result<OwnedHandle, u32> {
            let name = wide(OsStr::new(&step_job_name(&self.user, number)));
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: self.descriptor,
                // No child is given it.
                bInheritHandle: 0,
            };
            // SAFETY: sets the calling thread's last error, which the next call leaves where it makes a
            // new job.
            unsafe { SetLastError(0) };
            // SAFETY: attributes whose descriptor `self` keeps past the call, and a NUL-terminated name.
            let job = unsafe { CreateJobObjectW(&attributes, name.as_ptr()) };
            let error = last_error();
            if job.is_null() {
                return Err(error);
            }
            let job = OwnedHandle(job);
            // A handle to the job that has the name already, which this is not to be.
            if error == ERROR_ALREADY_EXISTS {
                return Err(error);
            }
            set_limits(&job)?;
            Ok(job)
        }
    }

    impl Drop for UserAlone {
        fn drop(&mut self) {
            // SAFETY: the descriptor the system made for `new`, freed exactly once.
            unsafe {
                LocalFree(self.descriptor);
            }
        }
    }

    /// Why the system gives no job by a name: a job of the user's has it, something nobody here may open,
    /// or something that is no job.
    const NAME_TAKEN: [u32; 3] = [
        ERROR_ALREADY_EXISTS,
        ERROR_ACCESS_DENIED,
        ERROR_INVALID_HANDLE,
    ];

    /// Since 0.12.198: a job by a name of an external step's.
    pub(super) struct NamedJob {
        pub(super) number: u32,
        pub(super) job: OwnedHandle,
        /// Why it has a name of this session alone, the system's number; none for a machine-wide one.
        pub(super) session_alone: Option<u32>,
    }

    /// Since 0.12.198: [`new_job`] by the first machine-wide name nothing has, and by the first of this
    /// session where the system gives none of those; each search begins one name further than the one
    /// before it.
    pub(super) fn named_job() -> Result<NamedJob, u32> {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let user = UserAlone::new()?;
        let begin = MADE.fetch_add(1, Ordering::Relaxed);
        let first_free = |from: u32| -> Result<(u32, OwnedHandle), u32> {
            let mut taken = ERROR_ALREADY_EXISTS;
            for step in 0..MACHINE_WIDE_STEP_JOBS {
                let number = from + begin.wrapping_add(step) % MACHINE_WIDE_STEP_JOBS;
                match user.job(number) {
                    Ok(job) => return Ok((number, job)),
                    Err(error) if NAME_TAKEN.contains(&error) => taken = error,
                    Err(error) => return Err(error),
                }
            }
            Err(taken)
        };
        let ((number, job), session_alone) = match first_free(0) {
            Ok(named) => (named, None),
            Err(error) => (first_free(MACHINE_WIDE_STEP_JOBS)?, Some(error)),
        };
        Ok(NamedJob {
            number,
            job,
            session_alone,
        })
    }

    /// Test only: a new job by the name numbered `number`, as [`named_job`] asks for one.
    #[cfg(test)]
    pub(super) fn job_numbered(number: u32) -> Result<OwnedHandle, u32> {
        UserAlone::new()?.job(number)
    }

    /// One more handle to `job`, of this process.
    fn same_job(job: &OwnedHandle) -> Result<OwnedHandle, u32> {
        let mut same: HANDLE = null_mut();
        // SAFETY: a live job handle of this process, this process's pseudo handle and a writable handle;
        // no child inherits it.
        let duplicated = unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                job.0,
                GetCurrentProcess(),
                &mut same,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            )
        };
        if duplicated == 0 {
            return Err(last_error());
        }
        Ok(OwnedHandle(same))
    }

    /// Has `job` end its processes when its last handle closes, and a process of it that fails with an
    /// unhandled exception die at once.
    fn set_limits(job: &OwnedHandle) -> Result<(), u32> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        // SAFETY: a live job handle and a structure of the size given.
        let set = unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast::<c_void>(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if set == 0 {
            return Err(last_error());
        }
        Ok(())
    }

    /// Sets or clears the inheritance of `handle`.
    fn set_inheritable(handle: HANDLE, inheritable: bool) -> Result<(), u32> {
        let flags = if inheritable { HANDLE_FLAG_INHERIT } else { 0 };
        // SAFETY: a live pipe handle this process owns.
        if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, flags) } == 0 {
            return Err(last_error());
        }
        Ok(())
    }

    /// Waits a moment for `process` to exit: whether it did.
    fn exited_within(process: &OwnedHandle, millis: u32) -> bool {
        // SAFETY: a live process handle with synchronize access (CreateProcess gives all).
        unsafe { WaitForSingleObject(process.0, millis) == WAIT_OBJECT_0 }
    }

    /// Starts `start` in `named`, or in a new job without a name.
    pub(super) fn start(
        start: &ProcessTreeStart<'_>,
        named: Option<&OwnedHandle>,
    ) -> Result<StartedProcessTree, ProcessTreeStartError> {
        use ProcessTreeStartStep as Step;
        let environment = user_environment().map_err(|error| failed(Step::Environment, error))?;
        // Since 0.12.194: the start's own variables; since 0.12.195 the user's without adb's.
        let own_block = environment_block(&environment.entries(), start.environment);
        let job = named
            .map_or_else(new_job, same_job)
            .map_err(|error| failed(Step::Job, error))?;
        let pipe_failed = |error: std::io::Error| failed(Step::Pipes, io_error_code(&error));
        let (input_reader, input_writer) = std::io::pipe().map_err(pipe_failed)?;
        let (output_reader, output_writer) = std::io::pipe().map_err(pipe_failed)?;
        let (error_reader, error_writer) = std::io::pipe().map_err(pipe_failed)?;
        // The three ends the program is given, inheritable until it started (then this process
        // closes them); the three ends kept here never are.
        let given: [HANDLE; 3] = [
            input_reader.as_raw_handle(),
            output_writer.as_raw_handle(),
            error_writer.as_raw_handle(),
        ];
        for kept in [
            input_writer.as_raw_handle(),
            output_reader.as_raw_handle(),
            error_reader.as_raw_handle(),
        ] {
            set_inheritable(kept, false).map_err(|error| failed(Step::Pipes, error))?;
        }
        // Workflow #501 S4 fix round 1 (the review's fifth finding): from the moment the given
        // ends are inheritable until this process closed its copies, no other start of this
        // process runs (`actingcommand_contract::process_start`): a child another thread starts
        // with the standard library inherits every inheritable handle, and one that lives on
        // would hold a pipe of this tree open. An early return lets the lock go with the ends.
        let start_lock = actingcommand_contract::process_start::process_start_lock();
        for handle in given {
            set_inheritable(handle, true).map_err(|error| failed(Step::Pipes, error))?;
        }
        let mut handle_list =
            HandleList::new(given).map_err(|error| failed(Step::HandleList, error))?;
        let application = wide(start.program.as_os_str());
        let mut command = wide(&command_line(start.program, start.arguments));
        let directory = wide(start.directory.as_os_str());
        // SAFETY: an all-zero STARTUPINFOEXW is a valid value; its size is set before use.
        let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = given[0];
        startup.StartupInfo.hStdOutput = given[1];
        startup.StartupInfo.hStdError = given[2];
        startup.lpAttributeList = handle_list.pointer();
        let mut flags = CREATE_SUSPENDED
            | CREATE_NO_WINDOW
            | CREATE_UNICODE_ENVIRONMENT
            | EXTENDED_STARTUPINFO_PRESENT;
        if start.leave_own_job {
            flags |= CREATE_BREAKAWAY_FROM_JOB;
        }
        // SAFETY: an all-zero PROCESS_INFORMATION is a valid value.
        let mut information: PROCESS_INFORMATION = unsafe { zeroed() };
        // SAFETY: NUL-terminated application, command line (writable, as the call requires) and
        // directory; a live environment block of UTF-16 text; inherited handles limited to the
        // list's three, which are live and inheritable; an extended startup structure whose list
        // and handles outlive the call, and an information structure that outlives it.
        let created = unsafe {
            CreateProcessW(
                application.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                1,
                flags,
                own_block.as_ptr().cast::<c_void>(),
                directory.as_ptr(),
                (&raw const startup).cast::<STARTUPINFOW>(),
                &mut information,
            )
        };
        let create_error = (created == 0).then(last_error);
        // The program holds its own copies now: this process closes the ends it gave.
        drop(handle_list);
        drop(input_reader);
        drop(output_writer);
        drop(error_writer);
        drop(start_lock);
        if let Some(error) = create_error {
            return Err(failed(Step::Create, error));
        }
        let process = OwnedHandle(information.hProcess);
        let thread = OwnedHandle(information.hThread);
        // SAFETY: a live job handle and a live process handle with every access.
        if unsafe { AssignProcessToJobObject(job.0, process.0) } == 0 {
            let error = last_error();
            // The process never ran: it is ended alone.
            // SAFETY: a live process handle with every access.
            unsafe { TerminateProcess(process.0, ENDED_EXIT_CODE) };
            return Err(ProcessTreeStartError {
                failure: ProcessTreeStartFailure::System {
                    step: Step::Assign,
                    os_error: error,
                },
                process_left: !exited_within(&process, FAILED_START_END_WAIT_MS),
            });
        }
        // SAFETY: the live handle of the process's first thread, created suspended.
        if unsafe { ResumeThread(thread.0) } == u32::MAX {
            let error = last_error();
            // SAFETY: a live job handle with every access.
            unsafe { TerminateJobObject(job.0, ENDED_EXIT_CODE) };
            return Err(ProcessTreeStartError {
                failure: ProcessTreeStartFailure::System {
                    step: Step::Resume,
                    os_error: error,
                },
                process_left: !exited_within(&process, FAILED_START_END_WAIT_MS),
            });
        }
        drop(thread);
        Ok(StartedProcessTree {
            process_id: information.dwProcessId,
            tree: Box::new(SystemTree { job, process }),
            input: Box::new(input_writer),
            output: Box::new(output_reader),
            error_output: Box::new(error_reader),
        })
    }

    /// The ids of the processes `job` holds (those of a job nested in it too).
    fn job_process_ids(job: HANDLE) -> Result<Vec<usize>, ProcessTreeSystemError> {
        let header_words = ID_LIST_HEADER_BYTES / size_of::<usize>();
        let mut room = FIRST_ID_ROOM;
        for _ in 0..ID_LISTINGS {
            let mut buffer = vec![0usize; header_words + room];
            let bytes = u32::try_from(buffer.len() * size_of::<usize>()).unwrap_or(u32::MAX);
            // SAFETY: a live job handle and a writable, word-aligned block of `bytes` bytes.
            let read = unsafe {
                QueryInformationJobObject(
                    job,
                    JobObjectBasicProcessIdList,
                    buffer.as_mut_ptr().cast::<c_void>(),
                    bytes,
                    null_mut(),
                )
            };
            let error = if read == 0 { last_error() } else { 0 };
            if read == 0 && error != ERROR_MORE_DATA {
                return Err(ProcessTreeSystemError::Os(error));
            }
            // SAFETY: the block begins with the list's two 32-bit counts (zero until written),
            // aligned for them.
            let (assigned, listed) = unsafe {
                let counts = buffer.as_ptr().cast::<u32>();
                (counts.read(), counts.add(1).read())
            };
            if read != 0 {
                let listed = (listed as usize).min(room);
                return Ok(buffer[header_words..header_words + listed].to_vec());
            }
            room = (assigned as usize).saturating_add(16).max(room * 2);
        }
        Err(ProcessTreeSystemError::Os(ERROR_MORE_DATA))
    }

    /// The image file name of the process `process_id` while it is in `job`; `None` when it
    /// cannot be opened (it exited meanwhile), is not in the job or its image cannot be read.
    fn image_file_name(job: HANDLE, process_id: usize) -> Option<String> {
        let process_id = u32::try_from(process_id).ok()?;
        // SAFETY: takes no pointers; a non-null handle is closed by `OwnedHandle`.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id) };
        if handle.is_null() {
            return None;
        }
        let handle = OwnedHandle(handle);
        let mut in_job: BOOL = 0;
        // SAFETY: a live process handle opened for a limited query, a live job handle and a
        // writable result.
        if unsafe { IsProcessInJob(handle.0, job, &mut in_job) } == 0 || in_job == 0 {
            return None;
        }
        let mut buffer = vec![0u16; IMAGE_PATH_UNITS];
        let mut length = u32::try_from(buffer.len()).ok()?;
        // SAFETY: a live handle opened for a limited query, a buffer of `length` units and a
        // writable length.
        let read = unsafe {
            QueryFullProcessImageNameW(
                handle.0,
                PROCESS_NAME_WIN32,
                buffer.as_mut_ptr(),
                &mut length,
            )
        };
        if read == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(buffer.get(..usize::try_from(length).ok()?)?);
        Path::new(&path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    }

    impl ProcessTree for SystemTree {
        fn wait_exit(&mut self, wait: Duration) -> Result<Option<u32>, ProcessTreeSystemError> {
            // Round up so a remainder below a millisecond waits; never INFINITE (u32::MAX).
            let millis = u32::try_from(wait.as_nanos().div_ceil(1_000_000))
                .map_or(u32::MAX - 1, |millis| millis.min(u32::MAX - 1));
            // SAFETY: the live handle of the started process.
            match unsafe { WaitForSingleObject(self.process.0, millis) } {
                WAIT_OBJECT_0 => {}
                WAIT_TIMEOUT => return Ok(None),
                _ => return Err(os_error()),
            }
            let mut exit_code = 0u32;
            // SAFETY: the live handle of the started process and a writable exit code.
            if unsafe { GetExitCodeProcess(self.process.0, &mut exit_code) } == 0 {
                return Err(os_error());
            }
            Ok(Some(exit_code))
        }

        fn active_processes(&mut self) -> Result<u32, ProcessTreeSystemError> {
            let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            // SAFETY: a live job handle and a writable structure of the size given.
            let read = unsafe {
                QueryInformationJobObject(
                    self.job.0,
                    JobObjectBasicAccountingInformation,
                    (&raw mut accounting).cast::<c_void>(),
                    size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    null_mut(),
                )
            };
            if read == 0 {
                return Err(os_error());
            }
            Ok(accounting.ActiveProcesses)
        }

        fn image_names(&mut self) -> Result<Vec<String>, ProcessTreeSystemError> {
            Ok(job_process_ids(self.job.0)?
                .into_iter()
                .filter_map(|process_id| image_file_name(self.job.0, process_id))
                .collect())
        }

        fn terminate(&mut self) -> Result<(), ProcessTreeSystemError> {
            // SAFETY: a live job handle with every access.
            if unsafe { TerminateJobObject(self.job.0, ENDED_EXIT_CODE) } == 0 {
                return Err(os_error());
            }
            Ok(())
        }
    }
}

// Workflow #501 S1: real trees on Windows, of the system's own programs only (its command
// interpreter and its PowerShell): no other program, no device, no network. These tests wait on
// the real clock, so they are not in a gate file (gate files take no clock).
#[cfg(all(test, windows))]
mod tests {
    use super::{
        NamedProcessTree, ProcessTreeChannel, ProcessTreeChannelIo, ProcessTreeChannelRead,
        ProcessTreeChannelWrite, ProcessTreeEnd, ProcessTreeRequest, ProcessTreeRun,
        ProcessTreeStdio, ProcessTreeSystem, SystemProcessTree, environment_block, os,
        run_process_tree,
    };
    use crate::desktop::{DesktopSystem, SystemDesktop};
    use actingcommand_contract::adb_lent::MACHINE_WIDE_STEP_JOBS;
    use std::path::{Path, PathBuf};
    use std::thread;
    use std::time::{Duration, Instant};

    fn system32() -> PathBuf {
        PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot names the system's folder"))
            .join("System32")
    }

    fn interpreter() -> PathBuf {
        system32().join("cmd.exe")
    }

    /// The arguments of the command interpreter that starts another, which starts the system's
    /// PowerShell sleeping for ten minutes; `marker` is on the three command lines.
    fn tree_arguments(marker: &str) -> Vec<String> {
        let interpreter = interpreter();
        let powershell = system32()
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        [
            "/d",
            "/c",
            interpreter.to_str().expect("a UTF-8 system path"),
            "/d",
            "/c",
            powershell.to_str().expect("a UTF-8 system path"),
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Start-Sleep",
            "-Seconds",
            "600",
            "#",
            marker,
        ]
        .into_iter()
        .map(str::to_owned)
        .collect()
    }

    fn run(
        program: &Path,
        arguments: &[String],
        time_limit: Duration,
        stdio: ProcessTreeStdio<'_>,
    ) -> ProcessTreeRun {
        run_among(&SystemProcessTree, program, arguments, time_limit, stdio)
    }

    fn run_among(
        system: &dyn ProcessTreeSystem,
        program: &Path,
        arguments: &[String],
        time_limit: Duration,
        stdio: ProcessTreeStdio<'_>,
    ) -> ProcessTreeRun {
        let directory = std::env::temp_dir();
        let never = || false;
        run_process_tree(
            system,
            ProcessTreeRequest {
                program,
                arguments,
                directory: &directory,
                environment: &[],
                time_limit,
                stop: &never,
                output_limit: 4096,
                // The wiring is invariant over its lifetime, which the caller chose longer than
                // the locals above: the caller's channel is lent again for the request's own
                // lifetime.
                stdio: match stdio {
                    ProcessTreeStdio::Collected => ProcessTreeStdio::Collected,
                    ProcessTreeStdio::Channel(channel) => ProcessTreeStdio::Channel(channel),
                },
            },
        )
    }

    /// The tree's three processes were in the job when it was ended, the job was confirmed empty,
    /// and no process of the machine of those two images carries `marker` on its command line.
    fn assert_tree_ended(run: &ProcessTreeRun, marker: &str) {
        assert!(run.process_id.is_some(), "{run:?}");
        assert!(run.cleanup.confirmed, "{run:?}");
        assert_eq!(run.cleanup.remaining, Some(0), "{run:?}");
        let mut tree: Vec<String> = run
            .cleanup
            .ended_images
            .iter()
            .map(|name| name.to_ascii_lowercase())
            .filter(|name| name == "cmd.exe" || name == "powershell.exe")
            .collect();
        tree.sort();
        assert_eq!(tree, ["cmd.exe", "cmd.exe", "powershell.exe"], "{run:?}");
        let system = SystemDesktop;
        let listed = system
            .processes_named(&["cmd.exe", "powershell.exe"])
            .expect("a listing of the machine's processes");
        let left: Vec<u32> = listed
            .iter()
            .filter(|process| {
                system
                    .process_command_line(process.process_id)
                    .is_some_and(|line| line.contains(marker))
            })
            .map(|process| process.process_id)
            .collect();
        assert!(left.is_empty(), "processes of the tree still run: {left:?}");
    }

    // A collected run of the three-process tree: past its deadline of 5 s the job is ended, the
    // three were in it, it is confirmed empty and none of the three runs on.
    #[test]
    fn s1_a_real_tree_past_its_deadline_is_ended_with_its_child_and_grandchild() {
        let marker = format!("process-tree-s1-collected-{}", std::process::id());

        let run = run(
            &interpreter(),
            &tree_arguments(&marker),
            Duration::from_secs(5),
            ProcessTreeStdio::Collected,
        );

        assert_eq!(run.end, ProcessTreeEnd::DeadlineReached, "{run:?}");
        assert_tree_ended(&run, &marker);
    }

    /// `ERROR_ALREADY_EXISTS`.
    const TAKEN: u32 = 183;

    // Since 0.12.198: the same tree in a job by a name the adb gate knows is ended at its deadline as one
    // in a job without a name, its three processes in it until then and none of them after; the name is
    // taken as long as the job is held, and another job gets it once it is not.
    #[test]
    fn a_tree_in_a_named_job_is_ended_at_its_deadline_and_the_name_is_free_again() {
        let marker = format!("process-tree-named-{}", std::process::id());
        let named = NamedProcessTree::new().expect("a job by a name");

        let run = run_among(
            &named,
            &interpreter(),
            &tree_arguments(&marker),
            Duration::from_secs(5),
            ProcessTreeStdio::Collected,
        );

        assert_eq!(run.end, ProcessTreeEnd::DeadlineReached, "{run:?}");
        assert_tree_ended(&run, &marker);
        let number = named.number();
        assert_eq!(os::job_numbered(number).err(), Some(TAKEN));
        drop(named);
        // Another program of this machine's may have the name for a moment.
        let until = Instant::now() + Duration::from_secs(60);
        while let Err(error) = os::job_numbered(number) {
            assert!(Instant::now() < until, "the name is not free: {error}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    // Since 0.12.198: a job has a name every session sees as long as there is one to be had, then one of
    // this session alone, and says why; the gate sees the one as the other.
    #[test]
    fn a_job_gets_a_name_of_the_session_once_no_machine_wide_one_is_left() {
        let mut machine_wide = Vec::new();
        let last = loop {
            let named = NamedProcessTree::new().expect("a job by a name");
            if named.session_alone().is_some() {
                break named;
            }
            assert!(named.number() < MACHINE_WIDE_STEP_JOBS);
            machine_wide.push(named);
        };
        assert!(
            !machine_wide.is_empty(),
            "the system gives machine-wide names"
        );
        assert_eq!(last.session_alone(), Some(TAKEN));
        assert!(last.number() >= MACHINE_WIDE_STEP_JOBS);
        for named in machine_wide.iter().chain([&last]) {
            assert_eq!(
                actingcommand_host_metrics::sees_step_job(named.number()),
                Ok(())
            );
        }
    }

    /// What a real channel's caller saw: each write and read, and how long it took.
    #[derive(Default)]
    struct Seen {
        writes: Vec<(ProcessTreeChannelWrite, Duration)>,
        reads: Vec<(ProcessTreeChannelRead, Duration)>,
        output: Vec<u8>,
        served: bool,
    }

    /// Writes 8 MiB, which a process that does not read its standard input never takes, then
    /// reads what nobody writes; each bounded at 1 s.
    struct Unanswered(Seen);

    impl ProcessTreeChannel for Unanswered {
        fn serve(&mut self, io: &mut ProcessTreeChannelIo<'_>) {
            if std::mem::replace(&mut self.0.served, true) {
                return;
            }
            let bytes = vec![b'x'; 8 << 20];
            let began = Instant::now();
            let written = io.write(&bytes, Duration::from_secs(1));
            self.0.writes.push((written, began.elapsed()));
            let began = Instant::now();
            let read = io.read(Duration::from_secs(1));
            self.0.reads.push((read, began.elapsed()));
        }
    }

    // A channel run of the same tree, whose processes write nothing on their standard output: a
    // write of 8 MiB returns by its bound of 1 s (taken or not, as the tree reads its input or
    // not) and a read returns at its bound of 1 s, each within a margin of 2 s; past the run's
    // deadline of 4 s its tree is ended as a collected run's.
    #[test]
    fn s1_a_real_channel_never_holds_its_caller_and_its_tree_is_ended() {
        let marker = format!("process-tree-s1-channel-{}", std::process::id());
        let mut caller = Unanswered(Seen::default());

        let run = run(
            &interpreter(),
            &tree_arguments(&marker),
            Duration::from_secs(4),
            ProcessTreeStdio::Channel(&mut caller),
        );

        let margin = Duration::from_secs(3);
        let [(written, write_took)] = caller.0.writes.as_slice() else {
            panic!("one write: {:?}", caller.0.writes);
        };
        assert!(
            matches!(
                written,
                ProcessTreeChannelWrite::Written | ProcessTreeChannelWrite::DeadlineReached
            ),
            "{written:?}"
        );
        assert!(*write_took < margin, "{write_took:?}");
        let [(read, read_took)] = caller.0.reads.as_slice() else {
            panic!("one read: {:?}", caller.0.reads);
        };
        assert_eq!(*read, ProcessTreeChannelRead::DeadlineReached);
        assert!(*read_took < margin, "{read_took:?}");
        assert_eq!(run.end, ProcessTreeEnd::DeadlineReached, "{run:?}");
        assert_eq!(run.output, None);
        assert_tree_ended(&run, &marker);
    }

    /// Asks the command interpreter to print its system's name, reads until it did, asks it to
    /// end, and reads to the end of its output; each turn bounded at 10 s.
    struct Conversation(Seen);

    impl Conversation {
        fn read_until(&mut self, io: &mut ProcessTreeChannelIo<'_>, wanted: Option<&[u8]>) {
            loop {
                if wanted.is_some_and(|wanted| {
                    self.0
                        .output
                        .windows(wanted.len())
                        .any(|window| window == wanted)
                }) {
                    return;
                }
                let began = Instant::now();
                match io.read(Duration::from_secs(10)) {
                    ProcessTreeChannelRead::Bytes(bytes) => self.0.output.extend(bytes),
                    other => {
                        self.0.reads.push((other, began.elapsed()));
                        return;
                    }
                }
            }
        }
    }

    impl ProcessTreeChannel for Conversation {
        fn serve(&mut self, io: &mut ProcessTreeChannelIo<'_>) {
            if std::mem::replace(&mut self.0.served, true) {
                return;
            }
            let began = Instant::now();
            let written = io.write(b"echo s1-%OS%\r\n", Duration::from_secs(10));
            self.0.writes.push((written, began.elapsed()));
            self.read_until(io, Some(b"s1-Windows_NT"));
            let began = Instant::now();
            let written = io.write(b"exit\r\n", Duration::from_secs(10));
            self.0.writes.push((written, began.elapsed()));
            self.read_until(io, None);
        }
    }

    // A channel run of the command interpreter reading its commands from the channel: the
    // request is written, its answer (the system's name, which only the run of the command gives)
    // read, the second request written, then the output read to its end, which comes as the
    // interpreter exits; the run is that exit and leaves no process.
    #[test]
    fn s1_a_real_channel_carries_a_request_and_its_answer_to_the_end() {
        let mut caller = Conversation(Seen::default());

        let run = run(
            &interpreter(),
            &["/d".to_owned(), "/q".to_owned()],
            Duration::from_secs(30),
            ProcessTreeStdio::Channel(&mut caller),
        );

        let seen = &caller.0;
        let writes: Vec<ProcessTreeChannelWrite> =
            seen.writes.iter().map(|(written, _)| *written).collect();
        assert_eq!(
            writes,
            [
                ProcessTreeChannelWrite::Written,
                ProcessTreeChannelWrite::Written
            ]
        );
        assert!(
            seen.output
                .windows(b"s1-Windows_NT".len())
                .any(|window| window == b"s1-Windows_NT"),
            "{}",
            String::from_utf8_lossy(&seen.output)
        );
        let ends: Vec<&ProcessTreeChannelRead> = seen.reads.iter().map(|(read, _)| read).collect();
        assert_eq!(ends, [&ProcessTreeChannelRead::Ended], "{run:?}");
        assert!(matches!(run.end, ProcessTreeEnd::Exited { .. }), "{run:?}");
        assert!(run.cleanup.confirmed, "{run:?}");
    }

    // Since 0.12.195: what a person set of adb's for their own programs is not handed on, whatever
    // the case of its name; every other entry is, in its order, with the request's own between them.
    #[test]
    fn a_programs_environment_holds_none_of_adbs_variables() {
        let wide = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
        let entries = [
            "=C:=C:\\",
            "ADB_REJECT_KILL_SERVER=1",
            "ADB_SERVER_SOCKET=tcp:10.0.0.9:5037",
            "ADB_VENDOR_KEYS=C:\\keys",
            "Android_Adb_Server_Port=5038",
            "ANDROID_ADB_SERVER_ADDRESS=10.0.0.9",
            "ANDROID_HOME=C:\\sdk",
            "ANDROID_SERIAL=SERIAL01",
            "Path=C:\\tools",
        ]
        .map(wide);
        let own = [("NEUTRAL".to_owned(), "own".to_owned())];
        let block = String::from_utf16(&environment_block(&entries, &own)).expect("UTF-16 text");
        assert_eq!(
            block.split('\0').collect::<Vec<_>>(),
            [
                "=C:=C:\\",
                "ADB_VENDOR_KEYS=C:\\keys",
                "ANDROID_HOME=C:\\sdk",
                "NEUTRAL=own",
                "Path=C:\\tools",
                "",
                "",
            ]
        );
    }

    // Since 0.12.194: the command interpreter prints a variable the request names, one it names in
    // place of the user's own (whatever the case of the name), and one of the user's it does not
    // name.
    #[test]
    fn a_real_program_starts_with_the_requests_variables_and_the_users() {
        let directory = std::env::temp_dir();
        let never = || false;
        let run = run_process_tree(
            &SystemProcessTree,
            ProcessTreeRequest {
                program: &interpreter(),
                arguments: &[
                    "/d".to_owned(),
                    "/c".to_owned(),
                    "echo %AC_TREE_TEST%-%PATHEXT%-%SystemRoot%".to_owned(),
                ],
                directory: &directory,
                environment: &[
                    ("AC_TREE_TEST".to_owned(), "two words".to_owned()),
                    ("PathExt".to_owned(), ".named".to_owned()),
                ],
                time_limit: Duration::from_secs(30),
                stop: &never,
                output_limit: 4096,
                stdio: ProcessTreeStdio::Collected,
            },
        );
        assert_eq!(run.end, ProcessTreeEnd::Exited { exit_code: 0 }, "{run:?}");
        let output = run.output.expect("a collected output");
        let text = String::from_utf8_lossy(&output.bytes);
        let root = std::env::var("SystemRoot").expect("SystemRoot names the system's folder");
        assert!(
            text.to_ascii_lowercase()
                .contains(&format!("two words-.named-{root}").to_ascii_lowercase()),
            "{text}"
        );
    }
}

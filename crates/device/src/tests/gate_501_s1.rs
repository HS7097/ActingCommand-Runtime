// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #501 S1: the process-tree runner (`run_process_tree`) through a fake system whose clock
//! moves only while the runner or a read or a write of the channel waits, or the runner pauses.
//! The fake's started process exits at a time on that clock, or never; while it runs its job holds
//! it, a child and a grandchild of neutral names, and the child and the grandchild stay when it
//! exits; a termination ends every process of the job, or (one test) none. Its collected streams
//! are fixed bytes. On a channel it answers each line it reads with `ok <line>`, or reads nothing,
//! and its standard output ends when it exits. Nothing of this machine is started, read or ended.

use crate::process_tree::{
    PROCESS_TREE_CONFIRM_BOUND, ProcessTree, ProcessTreeChannel, ProcessTreeChannelIo,
    ProcessTreeChannelPipes, ProcessTreeChannelRead, ProcessTreeChannelWrite, ProcessTreeEnd,
    ProcessTreeOutput, ProcessTreeReceived, ProcessTreeRequest, ProcessTreeRun, ProcessTreeStart,
    ProcessTreeStartError, ProcessTreeStartFailure, ProcessTreeStartStep, ProcessTreeStdio,
    ProcessTreeSystem, ProcessTreeSystemError, StartedProcessTree, run_process_tree,
};
use std::cell::{Ref, RefCell};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

const RUNNER: &str = "runner.exe";
const CHILD: &str = "child.exe";
const GRANDCHILD: &str = "grandchild.exe";
/// The id the fake gives the process it starts.
const PROCESS_ID: u32 = 4_000;
/// The deadline of every run here.
const LIMIT: Duration = Duration::from_secs(2);

/// One start the runner asked for: program, arguments, directory and whether it leaves the job.
type Start = (PathBuf, Vec<String>, PathBuf, bool);

struct World {
    now: Duration,
    may_leave: bool,
    start_error: Option<ProcessTreeStartError>,
    /// When on the clock the started process exits and its exit code; `None`: never.
    exit: Option<(Duration, u32)>,
    /// The images the job holds beside the started process; they stay when it exits.
    descendants: Vec<&'static str>,
    /// Whether a termination ends the job's processes.
    termination_ends: bool,
    terminated: bool,
    /// Standard output: the bytes a collected run reads; on a channel, what the process wrote
    /// and the caller has not read yet.
    output: Vec<u8>,
    error_output: Vec<u8>,
    /// Whether the process reads its standard input on a channel.
    reads_input: bool,
    /// What it read of it.
    received: Vec<u8>,
    /// What was queued for it and it did not read.
    unread: Vec<u8>,
    starts: Vec<Start>,
    terminations: u32,
}

impl World {
    fn exited(&self) -> bool {
        self.exit.is_some_and(|(at, _)| self.now >= at)
    }

    /// The image names of the processes the job holds now, the started one first.
    fn running(&self) -> Vec<String> {
        if self.terminated && self.termination_ends {
            return Vec::new();
        }
        (!self.exited())
            .then_some(RUNNER)
            .into_iter()
            .chain(self.descendants.iter().copied())
            .map(str::to_owned)
            .collect()
    }
}

struct Fake(Rc<RefCell<World>>);

impl Fake {
    /// A started process that never exits beside its child and grandchild, a termination that
    /// ends them, a job this process may leave, streams that give nothing and a process that reads
    /// its standard input.
    fn new() -> Self {
        Self(Rc::new(RefCell::new(World {
            now: Duration::ZERO,
            may_leave: true,
            start_error: None,
            exit: None,
            descendants: vec![CHILD, GRANDCHILD],
            termination_ends: true,
            terminated: false,
            output: Vec::new(),
            error_output: Vec::new(),
            reads_input: true,
            received: Vec::new(),
            unread: Vec::new(),
            starts: Vec::new(),
            terminations: 0,
        })))
    }

    fn change(self, change: impl FnOnce(&mut World)) -> Self {
        change(&mut self.0.borrow_mut());
        self
    }

    fn world(&self) -> Ref<'_, World> {
        self.0.borrow()
    }
}

impl ProcessTreeSystem for Fake {
    fn may_leave_own_job(&self) -> bool {
        self.0.borrow().may_leave
    }

    fn start(
        &self,
        start: &ProcessTreeStart<'_>,
    ) -> Result<StartedProcessTree, ProcessTreeStartError> {
        let mut world = self.0.borrow_mut();
        world.starts.push((
            start.program.to_path_buf(),
            start.arguments.to_vec(),
            start.directory.to_path_buf(),
            start.leave_own_job,
        ));
        if let Some(error) = world.start_error {
            return Err(error);
        }
        Ok(StartedProcessTree {
            process_id: PROCESS_ID,
            tree: Box::new(FakeTree(Rc::clone(&self.0))),
            input: Box::new(std::io::sink()),
            output: Box::new(Cursor::new(world.output.clone())),
            error_output: Box::new(Cursor::new(world.error_output.clone())),
        })
    }

    fn channel(
        &self,
        _input: Box<dyn Write + Send>,
        _output: Box<dyn Read + Send>,
    ) -> Box<dyn ProcessTreeChannelPipes> {
        Box::new(FakePipes(Rc::clone(&self.0)))
    }

    fn now(&self) -> Duration {
        self.0.borrow().now
    }

    fn pause(&self, duration: Duration) {
        self.0.borrow_mut().now += duration;
    }
}

struct FakeTree(Rc<RefCell<World>>);

impl ProcessTree for FakeTree {
    fn wait_exit(&mut self, wait: Duration) -> Result<Option<u32>, ProcessTreeSystemError> {
        let mut world = self.0.borrow_mut();
        let until = world.now + wait;
        match world.exit {
            Some((at, exit_code)) if at <= until => {
                world.now = world.now.max(at);
                Ok(Some(exit_code))
            }
            _ => {
                world.now = until;
                Ok(None)
            }
        }
    }

    fn active_processes(&mut self) -> Result<u32, ProcessTreeSystemError> {
        Ok(u32::try_from(self.0.borrow().running().len()).expect("a small count"))
    }

    fn image_names(&mut self) -> Result<Vec<String>, ProcessTreeSystemError> {
        Ok(self.0.borrow().running())
    }

    fn terminate(&mut self) -> Result<(), ProcessTreeSystemError> {
        let mut world = self.0.borrow_mut();
        world.terminated = true;
        world.terminations += 1;
        Ok(())
    }
}

/// The fake's channel: what is sent is read at once (and each whole line answered) or, by a
/// process that does not read, never; standard output gives what the process wrote, and ends when
/// it exits.
struct FakePipes(Rc<RefCell<World>>);

impl ProcessTreeChannelPipes for FakePipes {
    fn send(&mut self, bytes: &[u8]) -> Result<(), ProcessTreeSystemError> {
        let mut world = self.0.borrow_mut();
        if !world.reads_input {
            world.unread.extend_from_slice(bytes);
            return Ok(());
        }
        world.received.extend_from_slice(bytes);
        for line in bytes.split_inclusive(|byte| *byte == b'\n') {
            if line.ends_with(b"\n") {
                world.output.extend_from_slice(b"ok ");
                world.output.extend_from_slice(line);
            }
        }
        Ok(())
    }

    fn wait_sent(&mut self, wait: Duration) -> Result<bool, ProcessTreeSystemError> {
        let mut world = self.0.borrow_mut();
        if world.unread.is_empty() {
            return Ok(true);
        }
        world.now += wait;
        Ok(false)
    }

    fn receive(&mut self, wait: Duration) -> Result<ProcessTreeReceived, ProcessTreeSystemError> {
        let mut world = self.0.borrow_mut();
        if !world.output.is_empty() {
            return Ok(ProcessTreeReceived::Bytes(std::mem::take(
                &mut world.output,
            )));
        }
        let until = world.now + wait;
        match world.exit {
            Some((at, _)) if at <= until => {
                world.now = world.now.max(at);
                Ok(ProcessTreeReceived::Ended)
            }
            _ => {
                world.now = until;
                Ok(ProcessTreeReceived::Nothing)
            }
        }
    }
}

/// An absolute folder of no machine's own: the fake starts nothing in it.
fn folder() -> PathBuf {
    std::env::temp_dir().join("process-tree")
}

fn arguments() -> Vec<String> {
    vec!["--once".to_owned(), "two words".to_owned()]
}

/// One run of the fake's program in `folder()`, within `LIMIT`.
fn run(
    fake: &Fake,
    stop: &dyn Fn() -> bool,
    stdio: ProcessTreeStdio<'_>,
    output_limit: usize,
) -> ProcessTreeRun {
    let program = folder().join(RUNNER);
    let directory = folder();
    let arguments = arguments();
    run_process_tree(
        fake,
        ProcessTreeRequest {
            program: &program,
            arguments: &arguments,
            directory: &directory,
            environment: &[],
            time_limit: LIMIT,
            stop,
            output_limit,
            // The wiring is invariant over its lifetime, which the caller chose longer than the
            // locals above: the caller's channel is lent again for the request's own lifetime.
            stdio: match stdio {
                ProcessTreeStdio::Collected => ProcessTreeStdio::Collected,
                ProcessTreeStdio::Channel(channel) => ProcessTreeStdio::Channel(channel),
            },
        },
    )
}

fn never() -> bool {
    false
}

// The deadline comes while the started process runs: the whole tree (started process, child,
// grandchild) is named, terminated once and confirmed empty, the run ends at the deadline itself,
// and the start was asked outside this process's job, which it may leave.
#[test]
fn s1_a_tree_past_its_deadline_is_ended_whole_and_confirmed_empty() {
    let fake = Fake::new();

    let run = run(&fake, &never, ProcessTreeStdio::Collected, 64);

    assert_eq!(run.end, ProcessTreeEnd::DeadlineReached);
    assert_eq!(run.process_id, Some(PROCESS_ID));
    assert!(run.left_own_job);
    assert!(run.cleanup.confirmed, "{run:?}");
    assert_eq!(run.cleanup.remaining, Some(0));
    assert_eq!(run.cleanup.ended_images, [RUNNER, CHILD, GRANDCHILD]);
    assert_eq!(run.cleanup.failure, None);
    assert_eq!(run.elapsed, LIMIT);
    let world = fake.world();
    assert_eq!(world.terminations, 1);
    assert_eq!(
        world.starts,
        [(folder().join(RUNNER), arguments(), folder(), true)]
    );
}

// The stop check says stop at 500 ms: the run ends then, stopped, with the same whole tree ended
// and confirmed empty. This process's job lets no child leave it, so the start was asked inside it
// (the tree's job nested in it).
#[test]
fn s1_a_stopped_run_ends_its_tree_and_confirms_it_empty() {
    let fake = Fake::new().change(|world| world.may_leave = false);
    let stop = || fake.world().now >= Duration::from_millis(500);

    let run = run(&fake, &stop, ProcessTreeStdio::Collected, 64);

    assert_eq!(run.end, ProcessTreeEnd::Stopped);
    assert!(!run.left_own_job);
    assert!(run.cleanup.confirmed, "{run:?}");
    assert_eq!(run.cleanup.ended_images, [RUNNER, CHILD, GRANDCHILD]);
    assert_eq!(run.elapsed, Duration::from_millis(500));
    let world = fake.world();
    assert_eq!(world.terminations, 1);
    assert!(!world.starts[0].3, "started inside this process's job");
}

// Standard output gives 100 bytes past a limit of 16: the first 16 are kept, the output says it
// was cut and counts all 100, read to its end; standard error under the limit is kept whole. The
// process exits by itself at 300 ms with code 3 and leaves nothing, so nothing is terminated.
#[test]
fn s1_output_past_its_limit_is_cut_and_says_so() {
    let fake = Fake::new().change(|world| {
        world.exit = Some((Duration::from_millis(300), 3));
        world.descendants.clear();
        world.output = (0..100u8).collect();
        world.error_output = b"warning\n".to_vec();
    });

    let run = run(&fake, &never, ProcessTreeStdio::Collected, 16);

    assert_eq!(run.end, ProcessTreeEnd::Exited { exit_code: 3 });
    assert_eq!(
        run.output,
        Some(ProcessTreeOutput {
            bytes: (0..16u8).collect(),
            truncated: true,
            total: 100,
            read_to_end: true,
        })
    );
    assert_eq!(
        run.error_output,
        ProcessTreeOutput {
            bytes: b"warning\n".to_vec(),
            truncated: false,
            total: 8,
            read_to_end: true,
        }
    );
    assert!(run.cleanup.confirmed, "{run:?}");
    assert!(run.cleanup.ended_images.is_empty());
    assert_eq!(run.elapsed, Duration::from_millis(300));
    assert_eq!(fake.world().terminations, 0);
}

// A start the system fails says its step and the system's error and ends nothing; one whose
// created process could not be confirmed ended is not confirmed. A program or a directory that is
// not absolute, or an argument holding a NUL character, is refused before any start.
#[test]
fn s1_a_start_that_fails_or_is_refused_starts_nothing_and_says_why() {
    let create_failed = ProcessTreeStartFailure::System {
        step: ProcessTreeStartStep::Create,
        os_error: 2,
    };
    let fake = Fake::new().change(|world| {
        world.start_error = Some(ProcessTreeStartError {
            failure: create_failed,
            process_left: false,
        });
    });
    let create_run = run(&fake, &never, ProcessTreeStdio::Collected, 64);
    assert_eq!(create_run.end, ProcessTreeEnd::StartFailed(create_failed));
    assert_eq!(create_run.process_id, None);
    assert!(create_run.cleanup.confirmed, "{create_run:?}");
    assert!(create_run.cleanup.ended_images.is_empty());
    assert_eq!(create_run.output, Some(ProcessTreeOutput::default()));
    assert_eq!(create_run.error_output, ProcessTreeOutput::default());
    assert_eq!(fake.world().starts.len(), 1);
    assert_eq!(fake.world().terminations, 0);

    let assign_failed = ProcessTreeStartFailure::System {
        step: ProcessTreeStartStep::Assign,
        os_error: 5,
    };
    let left = Fake::new().change(|world| {
        world.start_error = Some(ProcessTreeStartError {
            failure: assign_failed,
            process_left: true,
        });
    });
    let assign_run = run(&left, &never, ProcessTreeStdio::Collected, 64);
    assert_eq!(assign_run.end, ProcessTreeEnd::StartFailed(assign_failed));
    assert!(!assign_run.cleanup.confirmed, "{assign_run:?}");
    assert_eq!(assign_run.cleanup.remaining, None);

    let refused = Fake::new();
    let program = folder().join(RUNNER);
    let directory = folder();
    let arguments = arguments();
    let with_nul = vec!["one\0two".to_owned()];
    for (program, directory, arguments, failure) in [
        (
            Path::new(RUNNER),
            directory.as_path(),
            &arguments,
            ProcessTreeStartFailure::ProgramNotAbsolute,
        ),
        (
            program.as_path(),
            Path::new("process-tree"),
            &arguments,
            ProcessTreeStartFailure::DirectoryNotAbsolute,
        ),
        (
            program.as_path(),
            directory.as_path(),
            &with_nul,
            ProcessTreeStartFailure::NulCharacter,
        ),
    ] {
        let run = run_process_tree(
            &refused,
            ProcessTreeRequest {
                program,
                arguments,
                directory,
                environment: &[],
                time_limit: LIMIT,
                stop: &never,
                output_limit: 64,
                stdio: ProcessTreeStdio::Collected,
            },
        );
        assert_eq!(run.end, ProcessTreeEnd::StartFailed(failure));
        assert!(run.cleanup.confirmed, "{run:?}");
    }
    assert!(refused.world().starts.is_empty());
}

// A termination that ends nothing: past the deadline the tree is named and terminated, the count
// still finds its three processes once the confirmation bound has passed, and the run says the
// tree is not confirmed empty.
#[test]
fn s1_a_tree_still_running_after_its_termination_is_not_confirmed() {
    let fake = Fake::new().change(|world| world.termination_ends = false);

    let run = run(&fake, &never, ProcessTreeStdio::Collected, 64);

    assert_eq!(run.end, ProcessTreeEnd::DeadlineReached);
    assert!(!run.cleanup.confirmed, "{run:?}");
    assert_eq!(run.cleanup.remaining, Some(3));
    assert_eq!(run.cleanup.ended_images, [RUNNER, CHILD, GRANDCHILD]);
    assert_eq!(run.cleanup.failure, None);
    assert_eq!(run.elapsed, LIMIT + PROCESS_TREE_CONFIRM_BOUND);
    assert_eq!(fake.world().terminations, 1);
}

// The started process exits by itself with code 0 and leaves its child and grandchild in the job:
// the run is an exit, and the two it left are ended, named by their image file names alone, and
// confirmed gone.
#[test]
fn s1_an_exit_ends_what_it_left_and_names_each_by_its_image_file_name() {
    let fake = Fake::new().change(|world| world.exit = Some((Duration::from_millis(100), 0)));

    let run = run(&fake, &never, ProcessTreeStdio::Collected, 64);

    assert_eq!(run.end, ProcessTreeEnd::Exited { exit_code: 0 });
    assert_eq!(run.cleanup.ended_images, [CHILD, GRANDCHILD]);
    assert!(run.cleanup.confirmed, "{run:?}");
    assert_eq!(run.elapsed, Duration::from_millis(100));
    assert_eq!(fake.world().terminations, 1);
}

/// One read or write of a channel and when on the fake's clock it returned.
#[derive(Debug, PartialEq, Eq)]
enum Turn {
    Wrote(ProcessTreeChannelWrite, Duration),
    Read(ProcessTreeChannelRead, Duration),
}

/// A caller's channel that runs its script at its first turn and only counts the later ones.
struct Caller<F> {
    script: Option<F>,
    turns: u32,
}

fn caller<F: FnOnce(&mut ProcessTreeChannelIo<'_>)>(script: F) -> Caller<F> {
    Caller {
        script: Some(script),
        turns: 0,
    }
}

impl<F: FnOnce(&mut ProcessTreeChannelIo<'_>)> ProcessTreeChannel for Caller<F> {
    fn serve(&mut self, io: &mut ProcessTreeChannelIo<'_>) {
        self.turns += 1;
        if let Some(script) = self.script.take() {
            script(io);
        }
    }
}

fn read_bytes(bytes: &[u8]) -> ProcessTreeChannelRead {
    ProcessTreeChannelRead::Bytes(bytes.to_vec())
}

// Two rounds of a request and its answer on the channel, then the stream's end when the process
// exits at 1 s: each write is taken and each answer read at once, the end read at 1 s; the process
// received both requests as written; the run is its exit, standard output collected by nobody but
// the caller, standard error kept.
#[test]
fn s1_a_channel_carries_two_requests_and_their_answers() {
    let fake = Fake::new().change(|world| {
        world.exit = Some((Duration::from_secs(1), 0));
        world.descendants.clear();
        world.error_output = b"note\n".to_vec();
    });
    let turns = RefCell::new(Vec::new());
    let mut channel = caller(|io: &mut ProcessTreeChannelIo<'_>| {
        let at = || fake.world().now;
        let within = Duration::from_millis(500);
        let mut log = turns.borrow_mut();
        log.push(Turn::Wrote(io.write(b"one\n", within), at()));
        log.push(Turn::Read(io.read(within), at()));
        log.push(Turn::Wrote(io.write(b"two\n", within), at()));
        log.push(Turn::Read(io.read(within), at()));
        log.push(Turn::Read(io.read(Duration::from_secs(5)), at()));
    });

    let run = run(&fake, &never, ProcessTreeStdio::Channel(&mut channel), 64);

    assert_eq!(
        *turns.borrow(),
        [
            Turn::Wrote(ProcessTreeChannelWrite::Written, Duration::ZERO),
            Turn::Read(read_bytes(b"ok one\n"), Duration::ZERO),
            Turn::Wrote(ProcessTreeChannelWrite::Written, Duration::ZERO),
            Turn::Read(read_bytes(b"ok two\n"), Duration::ZERO),
            Turn::Read(ProcessTreeChannelRead::Ended, Duration::from_secs(1)),
        ]
    );
    assert_eq!(fake.world().received, b"one\ntwo\n");
    assert_eq!(channel.turns, 1);
    assert_eq!(run.end, ProcessTreeEnd::Exited { exit_code: 0 });
    assert_eq!(run.output, None);
    assert_eq!(
        run.error_output,
        ProcessTreeOutput {
            bytes: b"note\n".to_vec(),
            truncated: false,
            total: 5,
            read_to_end: true,
        }
    );
    assert!(run.cleanup.confirmed, "{run:?}");
    assert_eq!(run.elapsed, Duration::from_secs(1));
}

// A process that writes nothing: a read bounded at 300 ms returns then, at its own deadline; a
// read bounded at 10 s returns at the run's deadline (2 s); the run ends there and its whole tree
// is ended and confirmed empty, as a collected run's.
#[test]
fn s1_a_channel_read_returns_at_its_deadline_when_nothing_comes() {
    let fake = Fake::new();
    let turns = RefCell::new(Vec::new());
    let mut channel = caller(|io: &mut ProcessTreeChannelIo<'_>| {
        let mut log = turns.borrow_mut();
        log.push(Turn::Read(
            io.read(Duration::from_millis(300)),
            fake.world().now,
        ));
        log.push(Turn::Read(
            io.read(Duration::from_secs(10)),
            fake.world().now,
        ));
    });

    let run = run(&fake, &never, ProcessTreeStdio::Channel(&mut channel), 64);

    assert_eq!(
        *turns.borrow(),
        [
            Turn::Read(
                ProcessTreeChannelRead::DeadlineReached,
                Duration::from_millis(300)
            ),
            Turn::Read(ProcessTreeChannelRead::DeadlineReached, LIMIT),
        ]
    );
    assert_eq!(run.end, ProcessTreeEnd::DeadlineReached);
    assert!(run.cleanup.confirmed, "{run:?}");
    assert_eq!(run.cleanup.ended_images, [RUNNER, CHILD, GRANDCHILD]);
    assert_eq!(run.elapsed, LIMIT);
}

// The stop check says stop at 700 ms while a read bounded at 10 s waits on a process that writes
// nothing: the read returns stopped then, the run ends stopped and its tree is ended and confirmed
// empty.
#[test]
fn s1_a_channel_read_stopped_midway_returns_at_once() {
    let fake = Fake::new();
    let stop = || fake.world().now >= Duration::from_millis(700);
    let turns = RefCell::new(Vec::new());
    let mut channel = caller(|io: &mut ProcessTreeChannelIo<'_>| {
        turns.borrow_mut().push(Turn::Read(
            io.read(Duration::from_secs(10)),
            fake.world().now,
        ));
    });

    let run = run(&fake, &stop, ProcessTreeStdio::Channel(&mut channel), 64);

    assert_eq!(
        *turns.borrow(),
        [Turn::Read(
            ProcessTreeChannelRead::Stopped,
            Duration::from_millis(700)
        )]
    );
    assert_eq!(run.end, ProcessTreeEnd::Stopped);
    assert!(run.cleanup.confirmed, "{run:?}");
    assert_eq!(run.cleanup.ended_images, [RUNNER, CHILD, GRANDCHILD]);
    assert_eq!(run.elapsed, Duration::from_millis(700));
}

// A process that never reads its standard input: a write bounded at 400 ms returns then, at its
// deadline, its bytes still unread; the run goes on to its own deadline and ends the tree.
#[test]
fn s1_a_channel_write_the_process_never_reads_returns_at_its_deadline() {
    let fake = Fake::new().change(|world| world.reads_input = false);
    let turns = RefCell::new(Vec::new());
    let mut channel = caller(|io: &mut ProcessTreeChannelIo<'_>| {
        turns.borrow_mut().push(Turn::Wrote(
            io.write(b"hello\n", Duration::from_millis(400)),
            fake.world().now,
        ));
    });

    let run = run(&fake, &never, ProcessTreeStdio::Channel(&mut channel), 64);

    assert_eq!(
        *turns.borrow(),
        [Turn::Wrote(
            ProcessTreeChannelWrite::DeadlineReached,
            Duration::from_millis(400)
        )]
    );
    let world = fake.world();
    assert_eq!(world.unread, b"hello\n");
    assert!(world.received.is_empty());
    assert_eq!(run.end, ProcessTreeEnd::DeadlineReached);
    assert!(run.cleanup.confirmed, "{run:?}");
    assert_eq!(run.elapsed, LIMIT);
}

// A process that writes one line and exits at 500 ms: the caller reads the line, then the stream's
// end at the exit, and the run is that exit.
#[test]
fn s1_a_channel_read_after_the_exit_finds_the_streams_end() {
    let fake = Fake::new().change(|world| {
        world.exit = Some((Duration::from_millis(500), 0));
        world.descendants.clear();
        world.output = b"bye\n".to_vec();
    });
    let turns = RefCell::new(Vec::new());
    let mut channel = caller(|io: &mut ProcessTreeChannelIo<'_>| {
        let mut log = turns.borrow_mut();
        log.push(Turn::Read(
            io.read(Duration::from_secs(5)),
            fake.world().now,
        ));
        log.push(Turn::Read(
            io.read(Duration::from_secs(5)),
            fake.world().now,
        ));
    });

    let run = run(&fake, &never, ProcessTreeStdio::Channel(&mut channel), 64);

    assert_eq!(
        *turns.borrow(),
        [
            Turn::Read(read_bytes(b"bye\n"), Duration::ZERO),
            Turn::Read(ProcessTreeChannelRead::Ended, Duration::from_millis(500)),
        ]
    );
    assert_eq!(run.end, ProcessTreeEnd::Exited { exit_code: 0 });
    assert!(run.cleanup.confirmed, "{run:?}");
    assert_eq!(run.elapsed, Duration::from_millis(500));
}

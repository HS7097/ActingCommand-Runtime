// SPDX-License-Identifier: AGPL-3.0-only

// External runners R2 (`contracts/linear-steps.md`, "External steps"; `contracts/runtime-config.md`,
// "External runners", *One copy, one application*; `contracts/runtime-interface.md`, "The external
// runners"): what a runner's attachment decides while the Runtime runs. The owner's direction of
// 12-27: an external program is only ever attached to a configured application, the device of an
// application it is not attached to is never given to it, and one copy of it never serves two.
//
// The configurations have the production's shape: two applications, A on an emulator and B on a phone
// by its entry (`device_kind`), and a registration written before the attachment was, with none of
// its three members. On the bench of `external_runners`, the direct runs are of its package, whose
// second step is external and names the kind `ONE`; here the fake device shows that step's page once
// the first step tapped, so a run whose runner is there comes to the start of the program. That start
// is the host's own, whole, but for the last call: the processes it starts the program among are the
// test's (`NoProcesses`), which note the program and its working directory and start nothing. The
// host's clock is the machine's or a manual one; no test reads a clock or sleeps.

use super::super::super::gate_403::status_fence;
use super::*;
use actingcommand_device::{
    DeviceResourceQuiescence, ProcessTreeChannelPipes, ProcessTreeStart, ProcessTreeStartError,
    ProcessTreeStartFailure, ProcessTreeStartStep, ProcessTreeSystem, StartedProcessTree,
};
use actingcommand_execution_kernel::ExecutionKernelCode;
use actingcommand_runtime_config::DEVICE_KIND;

/// The identifier of A's copy where B's has the kind's own name.
const ON_A: &str = "neutral_one_on_a";
/// The code of a run whose external step came to the start of its program, which these tests' own
/// processes refuse.
const SPAWN_FAILED: &str = ExecutionKernelCode::ExternalRunSpawnFailed.as_str();

/// What the programs of external steps are started among here: each start is noted, the program and
/// its working directory, and fails at the assignment to its job, the process it made ended or, with
/// `left`, not confirmed ended. Nothing is started.
#[derive(Default)]
struct NoProcesses {
    left: AtomicBool,
    starts: Mutex<Vec<(PathBuf, PathBuf)>>,
}

impl NoProcesses {
    /// Each start so far: the program and the last component of its working directory.
    fn started(&self) -> Vec<(PathBuf, String)> {
        self.starts
            .lock()
            .expect("the starts")
            .iter()
            .map(|(program, directory)| {
                assert!(directory.is_dir(), "its working directory is made");
                let name = directory.file_name().expect("the directory's name");
                (program.clone(), name.to_string_lossy().into_owned())
            })
            .collect()
    }
}

impl ProcessTreeSystem for NoProcesses {
    fn may_leave_own_job(&self) -> bool {
        true
    }

    fn start(
        &self,
        start: &ProcessTreeStart<'_>,
    ) -> Result<StartedProcessTree, ProcessTreeStartError> {
        self.starts
            .lock()
            .expect("the starts")
            .push((start.program.to_path_buf(), start.directory.to_path_buf()));
        Err(ProcessTreeStartError {
            failure: ProcessTreeStartFailure::System {
                step: ProcessTreeStartStep::Assign,
                os_error: 5,
            },
            process_left: self.left.load(Ordering::Acquire),
        })
    }

    fn channel(
        &self,
        _input: Box<dyn std::io::Write + Send>,
        _output: Box<dyn std::io::Read + Send>,
    ) -> Box<dyn ProcessTreeChannelPipes> {
        unreachable!("nothing starts here")
    }

    fn now(&self) -> Duration {
        Duration::ZERO
    }

    fn pause(&self, _duration: Duration) {}
}

/// The file of A and B with the section `section`, or without it, B a phone by its entry.
fn file(ids: [InstanceId; 3], section: Option<&Value>) -> RuntimeConfigManifest {
    let mut file = manifest_of(ids, section);
    file.parameters.push(ConfigParameter {
        key: instance_key(&id_text(ids[1]), DEVICE_KIND),
        value: FactScalar::String("handset".to_owned()),
        source: ConfigParameterSource::Explicit,
        settable: false,
    });
    file
}

/// A start of `root` running the file of A and B with the section `section`, on `clock` or the
/// machine's, its external steps' programs started among the processes it answers with.
fn start_attached(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    section: Option<&Value>,
    clock: Option<Arc<ManualRuntimeClock>>,
) -> (RunnersBench, Arc<NoProcesses>) {
    let settings = file_settings(config(root), root.path(), ids, false);
    let settings = match clock {
        Some(clock) => settings.with_runtime_clock(clock),
        None => settings,
    };
    let bench = start_file(
        root,
        provider(ids, states, false),
        settings,
        file(ids, section),
    );
    let processes = Arc::new(NoProcesses::default());
    bench
        .host
        .give_process_tree_for_test(processes.clone())
        .expect("the processes of the steps");
    (bench, processes)
}

/// `state` shows the package's page `home` until its next input and its page `list` from then on,
/// so the next run of the package comes to its external step.
fn turns_to_list(state: &FakeState) {
    stays_at_home(state);
    let sent = state.input_count.load(Ordering::Acquire);
    *state.pixel_script.lock().expect("fake pixel script") =
        Some(Arc::new(move |_: usize, inputs: usize| {
            if inputs > sent {
                vec![(0_usize, [255_u8, 255, 255])]
            } else {
                Vec::<(usize, [u8; 3])>::new()
            }
        }));
}

/// `runner` named by packages as `kind`.
fn of_kind(mut runner: Value, kind: &str) -> Value {
    runner["kind"] = json!(kind);
    runner
}

/// `runner` attached to `alias` instead, its folder and program as they were.
fn moved_to(mut runner: Value, alias: &str) -> Value {
    runner["instance"] = json!(alias);
    runner
}

/// The program of the copy in the folder `folder` of `programs`.
fn program_of(programs: &TempDir, folder: &str) -> PathBuf {
    programs.path().join(folder).join(COPY_PROGRAM)
}

/// A direct run of `package` on `alias`, to its end, and its request.
fn run_on(host: &RuntimeHost, alias: &str, package: &str) -> (RuntimeReceipt, RequestId) {
    let run = run_request(alias, package.to_owned());
    let receipt = host
        .process_request_for_test(&run, ConnectionId::new(5190).expect("connection"))
        .expect("the run");
    (receipt, run.request_id())
}

/// What `state`'s device was asked: its opens, captures, inputs and the reads of what is in front.
fn asked_of(state: &FakeState) -> [usize; 4] {
    [
        state.open_count.load(Ordering::Acquire),
        state.capture_count.load(Ordering::Acquire),
        state.input_count.load(Ordering::Acquire),
        state.foreground_reads.load(Ordering::Acquire),
    ]
}

/// The apply of the file with the section `section`, in which the runners `changed` differ.
#[track_caller]
fn applied(bench: &RunnersBench, ids: [InstanceId; 3], section: &Value, changed: &[&str]) {
    bench.reader.answer(file(ids, Some(section)), changed);
    let (receipt, _, _) = apply(&bench.host, CHANGED, None);
    assert_changed(&receipt, changed, false);
}

/// Whether a fence is a cause of the refusal `refused`.
fn by_a_fence(refused: &Outcome) -> bool {
    refused
        .causes()
        .iter()
        .any(|link| link.outcome().is(HostCode::InstanceResourcesFenced))
}

/// A direct run of `package` on `alias`, whose application has no runner of the kind the package
/// names: it ends `external_runner_unknown`, its device (`state`) neither opened, captured, sent
/// anything nor asked what is in front, nothing of it lent and no program started.
#[track_caller]
fn assert_no_runner_for(
    (bench, processes): &(RunnersBench, Arc<NoProcesses>),
    alias: &str,
    state: &FakeState,
    package: &str,
    label: &str,
) {
    let (asked, started) = (asked_of(state), processes.started());
    let (ran, _) = run_on(&bench.host, alias, package);
    assert_eq!(ran.state(), RuntimeReceiptState::Failed, "{label}: {ran:?}");
    assert_eq!(
        ran.outcome().code().as_str(),
        RUNNER_UNKNOWN,
        "{label}: {ran:?}"
    );
    assert_eq!(asked_of(state), asked, "{label}: its device is not reached");
    assert_eq!(processes.started(), started, "{label}: nothing is started");
    assert!(
        !bench
            .host
            .instance_lent_for_test(alias)
            .expect("the lent mark"),
        "{label}: nothing is lent"
    );
}

// (1) The runner of the kind a package names serves the application it is attached to and no other.
// With the registration of before, attached to nothing, neither A nor B has one: a direct run on each
// ends `external_runner_unknown` with its device untouched, nothing lent and nothing started. That
// entry attached to A by an applied file: A's run starts its program and B's ends as before. The same
// copy given to B, no run using it: B's run starts it and A's ends without one.
#[test]
fn r2_1_a_runner_serves_the_application_it_is_attached_to_and_no_other() {
    let root = TempDir::new().expect("tempdir");
    let programs = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    turns_to_list(&states[0]);
    turns_to_list(&states[1]);
    let package = external_package(&root);
    let of_before = json!({ONE: runner(&programs, "one.bin", "lent")});
    let on_a = copy(&programs, "one", A, "lent");
    let on_b = moved_to(on_a.clone(), B);
    let running = start_attached(&root, ids, &states, Some(&of_before), None);
    let (bench, processes) = &running;
    for (alias, state) in [(A, &states[0]), (B, &states[1])] {
        assert_no_runner_for(&running, alias, state, &package, "attached to nothing");
    }

    let its_start = (program_of(&programs, "one"), ONE.to_owned());
    for (section, serves, other, state) in [
        (json!({ONE: on_a}), A, B, &states[1]),
        (json!({ONE: on_b}), B, A, &states[0]),
    ] {
        applied(bench, ids, &section, &[ONE]);
        assert_no_runner_for(&running, other, state, &package, serves);
        let before = processes.started().len();
        let (ran, _) = run_on(&bench.host, serves, &package);
        assert_eq!(
            ran.outcome().code().as_str(),
            SPAWN_FAILED,
            "{serves}: {ran:?}"
        );
        assert_eq!(
            processes.started().split_off(before),
            std::slice::from_ref(&its_start),
            "{serves}"
        );
    }
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    running.0.host.close().expect("close the host");
}

// (2) A run the policy dispatched meets the same question: with the registration of before, and with
// a copy attached to another application, it ends `external_runner_unknown`, its device untouched and
// nothing started.
#[test]
fn r2_2_a_run_the_policy_dispatched_has_no_runner_of_another_application() {
    for attached in [false, true] {
        let root = TempDir::new().expect("tempdir");
        let programs = TempDir::new().expect("tempdir");
        let id = instance_id();
        let state = Arc::new(FakeState::default());
        turns_to_list(&state);
        let package = external_package(&root);
        let one = if attached {
            copy(&programs, "one", B, "lent")
        } else {
            runner(&programs, "one.bin", "lent")
        };
        let bench = start_file(
            &root,
            FakeProvider::one(POLICY_INSTANCE_ALIAS, id, Arc::clone(&state)),
            config(&root).with_config_selection(selection(IN_USE)),
            policy_file(id, &json!({ONE: one})),
        );
        let host = &bench.host;
        let processes = Arc::new(NoProcesses::default());
        host.give_process_tree_for_test(processes.clone())
            .expect("the processes of the steps");
        let request = ContainedTaskRequest::new(package).expect("task request");
        let context = admit_ladder_run(host, &request);
        let asked = asked_of(&state);
        let ended = host
            .run_scheduled_contained_task(&context, &request)
            .map(|receipt| receipt.state())
            .map_err(|error| error.code());
        let code = ended.expect_err("the run ends before it begins");
        assert_eq!(code, RUNNER_UNKNOWN, "{attached}");
        assert_eq!(asked_of(&state), asked, "{attached}: no device is reached");
        assert!(processes.started().is_empty(), "{attached}");
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

// (3) A and B each have a copy of one kind, in two folders, A's a program that reaches the device
// through the Runtime, which a phone is not served, and B's one that takes the device itself. A run on
// each starts its own copy's program, in a working directory of that copy's own.
#[test]
fn r2_3_two_applications_each_run_their_own_copy_in_a_working_directory_of_its_own() {
    let root = TempDir::new().expect("tempdir");
    let programs = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    turns_to_list(&states[0]);
    turns_to_list(&states[1]);
    let package = external_package(&root);
    let section = json!({
        ON_A: of_kind(copy(&programs, "one-on-a", A, "proxy"), ONE),
        ONE: copy(&programs, "one-on-b", B, "lent"),
    });
    let (bench, processes) = start_attached(&root, ids, &states, Some(&section), None);
    for alias in [A, B] {
        let (ran, _) = run_on(&bench.host, alias, &package);
        assert_eq!(
            ran.outcome().code().as_str(),
            SPAWN_FAILED,
            "{alias}: {ran:?}"
        );
    }
    assert_eq!(
        processes.started(),
        [
            (program_of(&programs, "one-on-a"), ON_A.to_owned()),
            (program_of(&programs, "one-on-b"), ONE.to_owned()),
        ]
    );
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (4) A and B each have a copy of one kind. While a run of one of them is held at its device's open,
// the other's copy is given another folder: the change is made. Its own copy given another folder, and
// removed, are each Denied `external_runner_in_use` naming that application and that entry alone. Let
// go on, the run starts the program it had all along. Once with B running, once with A.
#[test]
fn r2_4_a_run_holds_back_the_change_of_its_own_applications_copy_alone() {
    for (running, alias, own, other, theirs) in
        [(1_usize, B, ONE, A, ON_A), (0_usize, A, ON_A, B, ONE)]
    {
        let root = TempDir::new().expect("tempdir");
        let programs = TempDir::new().expect("tempdir");
        let ids = [instance_id(), instance_id(), instance_id()];
        let states = [(); 3].map(|()| Arc::new(FakeState::default()));
        turns_to_list(&states[running]);
        let package = external_package(&root);
        let copy_of = |folder: &str, of: &str| of_kind(copy(&programs, folder, of, "lent"), ONE);
        let mine = copy_of("mine", alias);
        let mine_again = copy_of("mine-again", alias);
        let others = copy_of("others", other);
        let others_again = copy_of("others-again", other);
        let in_use = json!({own: mine, theirs: others});
        let (bench, processes) = start_attached(&root, ids, &states, Some(&in_use), None);
        let host = &bench.host;
        let (opening, release) = hold_next_open(&states[running]);
        let run = run_request(alias, package);
        let ran = thread::scope(|scope| {
            let let_go = release;
            let held = scope.spawn(|| {
                host.process_request_for_test(&run, ConnectionId::new(5191).expect("connection"))
                    .expect("the run")
            });
            opening
                .recv_timeout(GATE_WAIT)
                .expect("the run is opening its device");
            applied(
                &bench,
                ids,
                &json!({own: mine, theirs: others_again}),
                &[theirs],
            );
            for (label, section) in [
                (
                    "its own copy in another folder",
                    json!({own: mine_again, theirs: others_again}),
                ),
                ("its own copy removed", json!({theirs: others_again})),
            ] {
                bench.reader.answer(file(ids, Some(&section)), &[own]);
                let refused = assert_refused_in_use_of(&bench, alias, own, label);
                assert!(!by_a_fence(&refused), "{label}: {refused:?}");
            }
            let_go.send(()).expect("let the open go on");
            held.join().expect("the run's thread")
        });
        assert_eq!(
            ran.outcome().code().as_str(),
            SPAWN_FAILED,
            "{alias}: {ran:?}"
        );
        assert_eq!(
            processes.started(),
            [(program_of(&programs, "mine"), own.to_owned())],
            "{alias}"
        );
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

// (5) The process tree of a step's program could not be confirmed empty, once for a program lent the
// phone B, once for one the Runtime served on the emulator A: the run ends, its application is fenced
// (`external_run_tree_unconfirmed`), and its copy stays in use although no run is registered. The copy
// given to the other application, given another folder and removed are each Denied
// `external_runner_in_use` naming the application and the copy, caused by the fence, while another
// runner attached to the same application, which ran nothing, is removed meanwhile. The application's
// self-check passes and lifts the fence: each of the three is made.
#[test]
fn r2_5_a_copy_whose_processes_may_still_run_stays_until_the_fence_is_lifted() {
    for (access, running, alias, other) in [("lent", 1_usize, B, A), ("proxy", 0_usize, A, B)] {
        let root = TempDir::new().expect("tempdir");
        let programs = TempDir::new().expect("tempdir");
        let ids = [instance_id(), instance_id(), instance_id()];
        let states = [(); 3].map(|()| Arc::new(FakeState::default()));
        turns_to_list(&states[running]);
        let package = external_package(&root);
        let one = copy(&programs, "one", alias, access);
        let two = copy(&programs, "two", alias, "lent");
        let in_use = json!({ONE: one, TWO: two});
        let (bench, processes) = start_attached(&root, ids, &states, Some(&in_use), None);
        let host = &bench.host;
        processes.left.store(true, Ordering::Release);
        let (ran, _) = run_on(host, alias, &package);
        assert_eq!(
            ran.state(),
            RuntimeReceiptState::Failed,
            "{access}: {ran:?}"
        );
        assert_eq!(processes.started().len(), 1, "{access}: {ran:?}");
        let fence = status_fence(host, alias).expect("the application is fenced");
        assert_eq!(
            fence.cause.as_str(),
            HostCode::ExternalRunTreeUnconfirmed.as_str(),
            "{access}"
        );

        applied(&bench, ids, &json!({ONE: one}), &[TWO]);
        let changes = [
            (
                "given to the other application",
                json!({ONE: moved_to(one.clone(), other)}),
            ),
            (
                "given another folder",
                json!({ONE: copy(&programs, "one-again", alias, access)}),
            ),
            ("removed", json!({})),
        ];
        for (label, section) in &changes {
            bench.reader.answer(file(ids, Some(section)), &[ONE]);
            let refused = assert_refused_in_use_of(&bench, alias, ONE, label);
            assert!(by_a_fence(&refused), "{access}, {label}: {refused:?}");
        }

        // The fake's opens report a passed native open, so the self-check passes (gate_403).
        states[running].observed_open.store(true, Ordering::Release);
        let (checked, _, _) = ask(
            host,
            RuntimeOperation::SelfCheckInstance {
                instance_alias: alias.to_owned(),
                accept_name: None,
            },
        );
        assert_eq!(
            checked.state(),
            RuntimeReceiptState::Completed,
            "{access}: {checked:?}"
        );
        assert!(
            status_fence(host, alias).is_none(),
            "{access}: its self-check lifts the fence"
        );
        for (_, section) in &changes {
            applied(&bench, ids, section, &[ONE]);
        }
        assert!(runners_in_effect(host).is_empty(), "{access}");
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

// (6) On the policy fixture's instance, with no runner registered, WAITS fails twice for want of the
// kind ONE and waits a minute, and PAUSED once, which its own rule pauses. A copy of that kind attached
// to another application releases nothing and names no task: WAITS waits on and nothing is dispatched.
// A copy attached to the instance itself, under an identifier of its own, releases WAITS, none of its
// failures counted any more, and names PAUSED over the kind; the next evaluation dispatches WAITS.
#[test]
fn r2_6_a_copy_attached_to_an_application_releases_that_applications_tasks_alone() {
    let root = TempDir::new().expect("tempdir");
    let programs = TempDir::new().expect("tempdir");
    let id = instance_id();
    let (bench, clock) = start_policy(&root, id, &json!({}), IN_USE, at(1, 7, 0));
    let host = &bench.host;
    host.activate_policy_catalog(&runner_tasks(&[(PAUSED, true), (WAITS, false)]))
        .expect("activate the catalog");
    let now = fail_runs(
        host,
        &clock,
        at(1, 7, 0),
        vec![
            (PAUSED, unregistered(ONE)),
            (WAITS, unregistered(ONE)),
            (WAITS, unregistered(ONE)),
        ],
    );
    let waits = Some((2, 0, now + FIRST_WAIT_MS, false));
    assert_eq!(pair(host, WAITS), waits);

    let elsewhere = copy(&programs, "elsewhere", B, "lent");
    let section = json!({ONE: elsewhere});
    bench.reader.answer(policy_file(id, &section), &[ONE]);
    let change = applied_asking(host);
    assert!(change.paused_tasks.is_empty(), "{change:?}");
    assert_eq!(pair(host, WAITS), waits, "another application's copy");
    let held = evaluate_at(host, &clock, now + 1_000);
    assert!(dispatched(&held).is_empty(), "{held:#?}");

    let here = of_kind(copy(&programs, "here", POLICY_INSTANCE_ALIAS, "lent"), ONE);
    let section = json!({ONE: elsewhere, ON_A: here});
    bench.reader.answer(policy_file(id, &section), &[ON_A]);
    let change = applied_asking(host);
    assert_eq!(
        change.paused_tasks,
        [RunnerPausedTask {
            instance_alias: POLICY_INSTANCE_ALIAS.to_owned(),
            task_id: PAUSED.to_owned(),
            external_runner: ONE.to_owned(),
        }]
    );
    assert_eq!(pair(host, WAITS), Some((0, 0, 0, false)), "released");
    let free = evaluate_at(host, &clock, now + 2_000);
    assert_eq!(dispatched(&free), [WAITS], "{free:#?}");
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (7) Whether the file names no runner or holds the registration of before, a run whose package names
// none ends a success with the same records in the same order, and one that needs a runner ends
// `external_runner_unknown`. On a manual clock.
#[test]
fn r2_7_a_registration_attached_to_nothing_changes_no_run_that_needs_none() {
    let programs = TempDir::new().expect("tempdir");
    let of_before = json!({ONE: runner(&programs, "one.bin", "lent")});
    let records = [None, Some(&of_before)].map(|section| {
        let root = TempDir::new().expect("tempdir");
        let ids = [instance_id(), instance_id(), instance_id()];
        let states = [(); 3].map(|()| Arc::new(FakeState::default()));
        turns_to_list(&states[1]);
        let needs_none = direct_run_package(&root, &states[0]);
        let needs_one = external_package(&root);
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let running = start_attached(&root, ids, &states, section, Some(clock));
        let host = &running.0.host;
        let (ran, request_id) = run_on(host, A, &needs_none);
        assert_eq!(
            ran.state(),
            RuntimeReceiptState::Completed,
            "{section:?}: {ran:?}"
        );
        let records = of_request(host, request_id)
            .iter()
            .map(PersistedEvent::event_type)
            .collect::<Vec<_>>();
        assert_no_runner_for(&running, B, &states[1], &needs_one, "no runner of B's");
        assert!(host.fatal_error().expect("runtime health").is_none());
        running.0.host.close().expect("close the host");
        records
    });
    assert!(!records[0].is_empty());
    assert_eq!(records[0], records[1]);
}

// (8) Fix round 1: the process tree of a step's program could not be confirmed empty and its
// application is fenced, once lent on the phone B, once served on the emulator A. A direct run of the
// package there, which no fence holds back, starts no program a second time: it ends
// `instance_resources_fenced`, caused by the first run's `external_run_tree_unconfirmed`, its step and
// its kind named, the device neither opened, captured, sent anything nor asked what is in front, and a
// device that was lent stays marked so. The application's self-check lifts the fence, and the next
// run starts the program.
#[test]
fn r2_8_a_fenced_application_does_not_start_its_copy_again_until_the_fence_is_lifted() {
    for (access, running, alias) in [("lent", 1_usize, B), ("proxy", 0_usize, A)] {
        let root = TempDir::new().expect("tempdir");
        let programs = TempDir::new().expect("tempdir");
        let ids = [instance_id(), instance_id(), instance_id()];
        let states = [(); 3].map(|()| Arc::new(FakeState::default()));
        let state = &states[running];
        turns_to_list(state);
        let package = external_package(&root);
        let in_use = json!({ONE: copy(&programs, "one", alias, access)});
        let (bench, processes) = start_attached(&root, ids, &states, Some(&in_use), None);
        let host = &bench.host;
        processes.left.store(true, Ordering::Release);
        let (ran, _) = run_on(host, alias, &package);
        assert!(status_fence(host, alias).is_some(), "{access}: {ran:?}");
        assert_eq!(processes.started().len(), 1, "{access}: {ran:?}");

        let asked = asked_of(state);
        let (again, _) = run_on(host, alias, &package);
        assert_eq!(
            again.state(),
            RuntimeReceiptState::Failed,
            "{access}: {again:?}"
        );
        assert_eq!(
            again.outcome().code().as_str(),
            HostCode::InstanceResourcesFenced.as_str(),
            "{access}: {again:?}"
        );
        let behind = again
            .outcome()
            .causes()
            .iter()
            .map(|link| link.outcome())
            .find(|cause| cause.is(HostCode::ExternalRunTreeUnconfirmed))
            .expect("the tree that was not confirmed empty");
        assert_eq!(behind.value("external_runner"), Some(&json!(ONE)));
        assert_eq!(behind.value("pack_operation_id"), Some(&json!("run")));
        assert_eq!(
            asked_of(state),
            asked,
            "{access}: its device is not reached"
        );
        assert_eq!(processes.started().len(), 1, "{access}: nothing is started");
        assert!(status_fence(host, alias).is_some(), "{access}");
        assert_eq!(
            host.instance_lent_for_test(alias).expect("the lent mark"),
            access == "lent",
            "{access}: a lent device stays marked so"
        );

        // The fake's opens report a passed native open, so the self-check passes (gate_403).
        state.observed_open.store(true, Ordering::Release);
        let (checked, _, _) = ask(
            host,
            RuntimeOperation::SelfCheckInstance {
                instance_alias: alias.to_owned(),
                accept_name: None,
            },
        );
        assert_eq!(
            checked.state(),
            RuntimeReceiptState::Completed,
            "{access}: {checked:?}"
        );
        assert!(status_fence(host, alias).is_none(), "{access}");
        processes.left.store(false, Ordering::Release);
        turns_to_list(state);
        let (after, _) = run_on(host, alias, &package);
        assert_eq!(
            after.outcome().code().as_str(),
            SPAWN_FAILED,
            "{access}: {after:?}"
        );
        assert_eq!(processes.started().len(), 2, "{access}: started once more");
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

// (9) Since 0.12.196 (the review of the removed foreground gate): what is in front is read once right
// before a step's program starts, and that program is handed the device only with the application of
// its instance there. It is no input's check, so the tap of the step before it is sent all the same.
// Its own application in front: the run comes to the start of the program. Another one ends the run
// `application_not_foreground`; none, or a query that fails, `application_foreground_unknown`; a query
// whose child is not confirmed gone, `instance_resources_fenced`, the application fenced over it. None
// of those starts a program or lends the device.
#[test]
fn r2_9_a_program_starts_only_with_its_own_application_in_front() {
    /// What the one read before the program meets: the package in front, or the query's error; and
    /// the code the run ends with.
    struct Case {
        name: &'static str,
        front: Option<&'static str>,
        error: Option<DeviceError>,
        code: &'static str,
    }
    let unknown = HostCode::ApplicationForegroundUnknown.as_str();
    let fenced = HostCode::InstanceResourcesFenced.as_str();
    let cases = [
        Case {
            name: "its own",
            front: Some("neutral.application"),
            error: None,
            code: SPAWN_FAILED,
        },
        Case {
            name: "another",
            front: Some("neutral.other"),
            error: None,
            code: HostCode::ApplicationNotForeground.as_str(),
        },
        Case {
            name: "none",
            front: None,
            error: None,
            code: unknown,
        },
        Case {
            name: "no answer",
            front: None,
            error: Some(DeviceError::fatal("synthetic foreground query failed")),
            code: unknown,
        },
        Case {
            name: "not confirmed gone",
            front: None,
            error: Some(
                DeviceError::fatal("synthetic foreground query left its child unconfirmed")
                    .with_resource_summary(DeviceResourceQuiescence::Unconfirmed, 1),
            ),
            code: fenced,
        },
    ];
    for Case {
        name,
        front,
        error,
        code,
    } in cases
    {
        let root = TempDir::new().expect("tempdir");
        let programs = TempDir::new().expect("tempdir");
        let ids = [instance_id(), instance_id(), instance_id()];
        let states = [(); 3].map(|()| Arc::new(FakeState::default()));
        let state = &states[0];
        turns_to_list(state);
        let package = external_package(&root);
        let in_use = json!({ONE: copy(&programs, "one", A, "lent")});
        let (bench, processes) = start_attached(&root, ids, &states, Some(&in_use), None);
        let host = &bench.host;
        *state.foreground_script.lock().expect("foreground script") =
            Some(Arc::new(move |_: usize, _: usize| front.map(str::to_owned)));
        *state
            .foreground_error_once
            .lock()
            .expect("one-shot foreground error") = error;
        let read_before = state.foreground_reads.load(Ordering::Acquire);

        let (ran, _) = run_on(host, A, &package);

        assert_eq!(ran.state(), RuntimeReceiptState::Failed, "{name}: {ran:?}");
        assert_eq!(ran.outcome().code().as_str(), code, "{name}: {ran:?}");
        assert_eq!(
            state.foreground_reads.load(Ordering::Acquire),
            read_before + 1,
            "{name}: one read, before the program"
        );
        let taps = state
            .input_actions
            .lock()
            .expect("input actions")
            .iter()
            .filter(|action| matches!(action, InputAction::Tap { .. }))
            .count();
        assert_eq!(taps, 1, "{name}: the tap of the step before was sent");
        assert_eq!(
            processes.started().len(),
            usize::from(code == SPAWN_FAILED),
            "{name}"
        );
        assert!(
            !host.instance_lent_for_test(A).expect("the lent mark"),
            "{name}: nothing stays lent"
        );
        assert_eq!(
            status_fence(host, A).map(|fence| fence.cause.as_str().to_owned()),
            (code == fenced).then(|| unknown.to_owned()),
            "{name}"
        );
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

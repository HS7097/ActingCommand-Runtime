// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.196 (the coordinator's ruling of 12-27; contracts/runtime-interface.md, "A change of an
// entry"): the entry of a bound handset changed, on the bench of `gate_513_b1_1b::edit`. The file is of
// the shape production has: A and B are two applications of one phone, handsets bound to one device
// (an Android one by one made-up serial, an iOS one by one made-up key) in one device group, each with
// its own application and startup package, and C is an emulator's. One fake handset answers the device
// state of an Android A and B, and the fake link watch reports nothing by itself. Every device's opens
// pass their self-check, so A and B are prepared at the start as handsets are. Fix round 1: a run that is
// held while an entry changes runs on a Runtime clock its own waits alone move, and is held where it
// measures no time on the process's clock ([`hold_next_run`]), so how long the changes take ends no run.
// Nothing reaches a device.

use super::super::super::gate_398_rd1b::{bound, resolved_handset};
use super::super::super::gate_398_rd2::{fact, instance_facts};
use super::super::super::gate_479_f3a::bound_ios;
use super::super::super::gate_479_ios_entry::home_package;
use super::*;
use actingcommand_contract::DeviceSystem;
use actingcommand_runtime_config::DEVICE_KIND;

/// The phone's device group, an Android phone's made-up serial (distinct from the other test modules')
/// and the applications of A and B.
const GROUP: &str = "b1_4.phone";
const SERIAL: &str = "TESTSERIAL0518";
const APPLICATION_A: &str = "neutral.member.a";
const APPLICATION_B: &str = "neutral.member.b";

/// The phone A and B are on: its device system, its state as an Android one's checks read it, and the
/// watches of its link.
struct Phone {
    system: DeviceSystem,
    handset: Arc<FakeHandset>,
    watches: Arc<FakeLinkWatches>,
}

impl Phone {
    fn of(system: DeviceSystem) -> Self {
        Self {
            system,
            handset: Arc::default(),
            watches: Arc::default(),
        }
    }

    /// The private binding of the member `alias`, each member's to this one phone.
    fn binding(&self, alias: &str) -> HandsetEndpoint {
        match self.system {
            DeviceSystem::Android => bound(alias, SERIAL),
            DeviceSystem::Ios => bound_ios(),
        }
    }

    /// The members the link watch's machine and the device-state machine have: this build watches and
    /// samples no iOS phone.
    fn watched(&self) -> BTreeSet<String> {
        match self.system {
            DeviceSystem::Android => BTreeSet::from([A.to_owned(), B.to_owned()]),
            DeviceSystem::Ios => BTreeSet::new(),
        }
    }

    /// What the facts `device.system` and `device.bound` say of each member: a start records them of an
    /// iOS handset alone.
    fn system_facts(&self) -> [Option<ContractFactValue>; 2] {
        match self.system {
            DeviceSystem::Android => [None, None],
            DeviceSystem::Ios => [
                Some(ContractFactValue::String("ios".to_owned())),
                Some(ContractFactValue::Boolean(true)),
            ],
        }
    }
}

/// The devices of A, B and C, each one's opens passing their self-check, A and B with their own
/// applications.
fn phone_states() -> [Arc<FakeState>; 3] {
    [Some(APPLICATION_A), Some(APPLICATION_B), None].map(|application| {
        let state = Arc::new(FakeState::default());
        state.observed_open.store(true, Ordering::Release);
        *state.application_id.lock().expect("fake application id") = application.map(str::to_owned);
        state
    })
}

/// The provider of A, B and C, A and B the phone's two handsets.
fn phone_provider(
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    phone: &Phone,
) -> FakeProvider {
    let mut provider = provider(ids, states, true).with_link_watch(Arc::clone(&phone.watches));
    for (alias, id) in [(A, ids[0]), (B, ids[1])] {
        provider = provider
            .with_resolved_for(alias, resolved_handset(alias, id, phone.binding(alias)))
            .with_handset(alias, Arc::clone(&phone.handset));
    }
    provider
}

/// The manifest of A, B and C, A and B handsets by their entries, with the rows of A `edit` gives
/// (none: the file in use). An iOS handset's row of its device system, which the host reads only to tell
/// one kind of device from another (`swap`), is left out.
fn phone_manifest(root: &Path, ids: [InstanceId; 3], edit: Option<&Edit>) -> RuntimeConfigManifest {
    let rows = edit.map_or_else(Vec::new, |edit| (edit.rows)(root));
    let mut file = manifest_over(manifest(&ids), ids, rows);
    file.parameters
        .extend(ids[..2].iter().map(|id| ConfigParameter {
            key: instance_key(&id_text(*id), DEVICE_KIND),
            value: FactScalar::String("handset".to_owned()),
            source: ConfigParameterSource::Explicit,
            settable: false,
        }));
    file
}

/// `config` with the settings a start of the file in use takes or, with `edit`, of the file that
/// changes A's entry so.
fn phone_file(
    config: RuntimeHostConfig,
    root: &Path,
    ids: [InstanceId; 3],
    edit: Option<&Edit>,
) -> RuntimeHostConfig {
    let config = file_settings(config, root, ids, false);
    let config = match edit {
        Some(edit) => (edit.settings)(config.with_config_selection(selection(CHANGED)), root),
        None => config,
    };
    let startup = |alias: &str| {
        let changed = edit.is_some_and(|edit| edit.members == [STARTUP_PACKAGE]);
        let path = if changed && alias == A {
            startup_of_a(root)
        } else {
            root.join(format!("hot3-startup-{alias}.zip"))
        };
        ContainedTaskRequest::new(text(&path)).expect("a startup package")
    };
    let device = ids[0].min(ids[1]);
    config
        .with_config_manifest(phone_manifest(root, ids, edit))
        .with_instance_order(Vec::from([A, B, C].map(str::to_owned)))
        .with_policy_inputs(policy(&[A, B, C]))
        .with_startup_packages(BTreeMap::from(
            [A, B].map(|alias| (alias.to_owned(), startup(alias))),
        ))
        .with_device_keys(BTreeMap::from([
            (ids[0], device),
            (ids[1], device),
            (ids[2], ids[2]),
        ]))
        .with_device_group_names(BTreeMap::from(
            [A, B].map(|alias| (alias.to_owned(), GROUP.to_owned())),
        ))
}

/// What the daemon's reader hands the host for the file that changes A's entry as `edit` says, the
/// members that differ named `members`.
fn phone_change(
    root: &TempDir,
    ids: [InstanceId; 3],
    edit: Edit,
    members: &[&'static str],
) -> ReadFile {
    let root = root.path().to_path_buf();
    let members = members.to_vec();
    Box::new(move || AppliedConfiguration {
        candidate: ReassembledCandidate {
            config_sha256: CHANGED.to_owned(),
            kind: InstanceChangeKind::Change,
            instance: Some((A.to_owned(), ids[0])),
            changed_members: members.iter().map(|member| (*member).to_owned()).collect(),
            manifest: phone_manifest(&root, ids, Some(&edit)),
            discovery_bound: BTreeSet::new(),
            added_binding: None,
        },
        host: phone_file(
            RuntimeHostConfig::new(root.as_path(), SALT),
            &root,
            ids,
            Some(&edit),
        ),
        added: None,
        application_id: edit.application_id.map(str::to_owned),
    })
}

/// A start of `root` running the file in use on `phone`, on `clock` when given.
fn start_phone(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    phone: &Phone,
    clock: Option<Arc<ManualRuntimeClock>>,
) -> EditBench {
    let settings = phone_file(config(root), root.path(), ids, None);
    let settings = match clock {
        Some(clock) => settings.with_runtime_clock(clock),
        None => settings,
    };
    start_on(phone_provider(ids, states, phone), ids[0], settings)
}

/// A Runtime clock the runs' own waits alone move.
fn still_clock() -> Arc<ManualRuntimeClock> {
    Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0))
}

/// The change `edit` of A applied on `bench` (`root`): completed, answered as `edit` says.
fn assert_phone_applied(bench: &EditBench, root: &TempDir, ids: [InstanceId; 3], edit: &Edit) {
    bench
        .reader
        .answer_with(phone_change(root, ids, *edit, edit.members));
    let (receipt, outcome, _) = apply(&bench.host, CHANGED, None);
    assert!(outcome.is_none(), "{:?}: {outcome:?}", edit.members);
    assert_changed(&receipt, ids, edit, false);
}

/// The two packages a handset takes on a quiet instance.
fn packages() -> [Edit; 2] {
    // The recognition package last: the file's subsystem row of it is there from then on.
    [startup_changed(), recognition_changed()]
}

/// The package of a direct run of the member whose device is `state`: an Android one's presses once; an
/// iOS one's, whose presses the fake device does not take, finds its page on the first frame.
fn run_package(system: DeviceSystem, root: &TempDir, state: &FakeState) -> String {
    match system {
        DeviceSystem::Android => direct_run_package(root, state),
        DeviceSystem::Ios => {
            state.physical_task_geometry.store(true, Ordering::Release);
            text(&home_package(root.path()))
        }
    }
}

/// The next run of the member whose device is `state` tells the receiver that it is held and goes on
/// once the sender sent, or is gone: an Android one in its press, as it opens its input; an iOS one on
/// its key, as its switch reads what is in front (its own application). Each run holds the phone then
/// and reads the process's clock anew afterwards, where a capture is timed on it from before to after.
fn hold_next_run(
    system: DeviceSystem,
    state: &FakeState,
) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (entered, held) = mpsc::channel();
    let (release, released) = mpsc::channel();
    match system {
        DeviceSystem::Android => {
            *state.open_hold.lock().expect("fake open hold") = Some((entered, released));
        }
        DeviceSystem::Ios => {
            let application = state
                .application_id
                .lock()
                .expect("fake application id")
                .clone();
            let hold = Mutex::new(Some((entered, released)));
            *state.foreground_script.lock().expect("foreground script") =
                Some(Arc::new(move |_: usize, _: usize| {
                    let next = hold.lock().expect("the hold").take();
                    if let Some((entered, released)) = next {
                        let _ = entered.send(());
                        let _ = released.recv();
                    }
                    application.clone()
                }));
        }
    }
    (held, release)
}

/// `during` done while a direct run of `package` on the member `alias` of a phone of `system`, its
/// device `state`, is held ([`hold_next_run`]); then the run goes on. Its receipt.
fn while_running(
    host: &RuntimeHost,
    (system, alias, state): (DeviceSystem, &str, &FakeState),
    package: &str,
    connection: u64,
    during: impl FnOnce(),
) -> RuntimeReceipt {
    let (held, release) = hold_next_run(system, state);
    // The scope owns the sender: a `during` that fails lets the run go before its thread is joined.
    thread::scope(move |scope| {
        let running = scope.spawn(move || run(host, alias, package, connection));
        held.recv_timeout(GATE_WAIT)
            .expect("the run is held on the phone");
        during();
        release.send(()).expect("let the run go on");
        running.join().expect("the run's thread")
    })
}

/// The receipt of a direct run of `package` on `alias`.
fn run(host: &RuntimeHost, alias: &str, package: &str, connection: u64) -> RuntimeReceipt {
    let run_ids = IdentifierIssuer::new().expect("identifier issuer");
    let request = runtime_request(
        &run_ids,
        RuntimeOperation::run_contained_task(
            alias,
            run_ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.to_owned()).expect("task request"),
        ),
    );
    host.process_request_for_test(&request, ConnectionId::new(connection).expect("connection"))
        .expect("the run's receipt")
}

/// The run ended a success.
fn assert_ran(receipt: &RuntimeReceipt) {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(
        matches!(
            receipt.result(),
            Some(RuntimeResult::ContainedTaskCompleted {
                task_result: TaskOutcome::Success,
                ..
            })
        ),
        "{receipt:?}"
    );
}

/// (1) and (5) on a phone of `system`.
fn assert_a_restart_leaves_what_the_apply_left(system: DeviceSystem) {
    let packages = packages().map(|edit| (edit, true));
    let edits = in_place()
        .into_iter()
        .map(|edit| (edit, false))
        .chain(packages);
    for (edit, paused) in edits {
        let label = edit.members;
        let root = TempDir::new().expect("tempdir");
        let ids = [instance_id(), instance_id(), instance_id()];
        let states = phone_states();
        let phone = Phone::of(system);
        let bench = start_phone(&root, ids, &states, &phone, None);
        let host = &bench.host;
        if paused {
            pause_released(host, A, 5500);
        }
        let watched = phone.watched();
        let watches = usize::from(!watched.is_empty());
        let sampler = || {
            host.device_state_sampler_for_test()
                .expect("the device-state sampler")
        };
        let before = summary(host);
        assert_eq!(before.link_handsets, watched, "{label:?}");
        let (sampled_by, opened) = (sampler(), sessions(&states));
        assert_eq!(sampled_by.is_some(), !watched.is_empty(), "{label:?}");

        assert_phone_applied(&bench, &root, ids, &edit);
        assert_eq!(bench.reader.adopted(), [CHANGED], "{label:?}");
        let applied = summary(host);
        assert_ne!(applied, before, "{label:?}: the change is taken");
        assert_eq!(applied.instance_pauses, before.instance_pauses, "{label:?}");
        assert_eq!(applied.global_pause, None, "{label:?}");
        assert_eq!(
            (phone.watches.opened(), phone.watches.stopped()),
            (watches, 0),
            "{label:?}: the link watch runs on"
        );
        assert_eq!(applied.link_handsets, watched, "{label:?}");
        assert_eq!(applied.state_handsets, watched, "{label:?}");
        assert_eq!(sampler(), sampled_by, "{label:?}");
        assert_eq!(sessions(&states), opened, "{label:?}: no session moved");
        for id in &ids[..2] {
            let facts = instance_facts(host, *id);
            assert_eq!(
                ["device.system", "device.bound"].map(|key| fact(&facts, key)),
                phone.system_facts(),
                "{label:?}"
            );
        }
        for id in &ids[1..] {
            assert_eq!(
                applied.instance_table[id], before.instance_table[id],
                "{label:?}"
            );
        }
        assert!(
            host.fatal_error().expect("runtime health").is_none(),
            "{label:?}"
        );
        bench.host.close().expect("close the host");

        let restarted = RuntimeHost::start(
            phone_file(config(&root), root.path(), ids, Some(&edit)),
            Arc::new(phone_provider(ids, &states, &Phone::of(system))),
        )
        .expect("the restart of the changed file");
        let again = summary(&restarted);
        assert!(restarted.fatal_error().expect("runtime health").is_none());
        restarted.close().expect("close the restarted host");
        assert_eq!(compared(again), compared(applied), "{label:?}");
    }
}

/// (2) and (6) on a phone of `system`.
fn assert_the_other_member_runs_on(system: DeviceSystem) {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = phone_states();
    let package = run_package(system, &root, &states[1]);
    let phone = Phone::of(system);
    let bench = start_phone(&root, ids, &states, &phone, Some(still_clock()));
    let host = &bench.host;
    pause_released(host, A, 5510);
    let ran = while_running(host, (system, B, &states[1]), &package, 5511, || {
        for edit in [in_place().remove(1)].into_iter().chain(packages()) {
            assert_phone_applied(&bench, &root, ids, &edit);
            let after = summary(host);
            assert!(!after.instance_pauses.contains_key(B), "{after:?}");
            assert_eq!(after.global_pause, None);
            let (holder, _) = host
                .instance_claims_for_test(B)
                .expect("the phone's claims");
            assert!(holder.is_some(), "{:?}: the phone is B's", edit.members);
        }
    });
    assert_ran(&ran);
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

/// (4) and (7) on a phone of `system`: a change of A's application, and one that differs in `members`,
/// its application among them, take the restart, the second naming `restart`; and so does any change of
/// an A bound to no device, `unbound`.
fn assert_only_a_restart_takes(
    system: DeviceSystem,
    members: &[&'static str],
    restart: &[&str],
    unbound: HandsetEndpoint,
) {
    let member = |name: &str| format!("instances[{A}].{name}");
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = phone_states();
    let bench = start_phone(&root, ids, &states, &Phone::of(system), None);
    pause_released(&bench.host, A, 5530);
    bench.reader.answer_with(phone_change(
        &root,
        ids,
        application_changed(),
        &[APPLICATION_ID_MEMBER],
    ));
    assert_answer_takes_the_restart(&bench, &[member(APPLICATION_ID_MEMBER)]);
    bench
        .reader
        .answer_with(phone_change(&root, ids, application_changed(), members));
    let named = restart
        .iter()
        .map(|name| member(name))
        .collect::<Vec<String>>();
    assert_answer_takes_the_restart(&bench, &named);
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");

    let root = TempDir::new().expect("tempdir");
    let unbound = resolved_handset(A, ids[0], unbound);
    let bench = start_on(
        provider(ids, &states, false).with_resolved_for(A, unbound),
        ids[0],
        file_settings(config(&root), root.path(), ids, false),
    );
    assert_takes_the_restart(
        &bench,
        &ChangedFile::of(&root, ids, &in_place().remove(1)),
        &[member(STUCK_RECOVERY), member(STUCK_RECOVERY_COOLDOWN_SECS)],
    );
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (1) Each member of `in_place`, taken in place (A unpaused), and the startup package and
// the first recognition package of the file (A paused by a person first), changed in the entry of A, a
// member of the phone: the apply answers A's change, the file adopted, no pause set or lifted. The
// Runtime runs on: the link watch opened at the start is the one that runs, both machines have A and B,
// the device-state sampler is the start's, no session of any instance was opened or closed, and the
// records of B and C are as they were. The host closed and the same root started with the changed file
// leaves the summary the apply left. Goes red when a handset's entry takes the restart, or when a
// change of it reaches its link, its session or another member.
#[test]
fn hot3_h1_a_restart_of_a_file_that_changed_a_handsets_entry_leaves_the_summary_the_apply_left() {
    assert_a_restart_leaves_what_the_apply_left(DeviceSystem::Android);
}

// (2) A paused by a person, then B's direct run held in its press on the phone both are on: A's
// stuck-recovery pair, its startup package and its recognition package are changed one after the other,
// each answered at once, the phone B's all the while and B never paused; B's run then ends a success.
// Goes red when A's quiet is asked of the phone and not of A, and when a change ends or pauses what
// another member of the phone runs.
#[test]
fn hot3_h2_the_phones_other_member_runs_on_while_an_entry_changes() {
    assert_the_other_member_runs_on(DeviceSystem::Android);
}

// (3) A's two packages while A is not quiet: with A unpaused and nothing running; with A paused and its
// own direct run, which reads no pause, held in its press (fix round 1: the run alone is in the way
// then); and with A paused and a contained run of A registered: each is refused `instance_not_quiet`
// naming A, nothing changed, and A's run ends a success. With A quiet both are changed, though B, on the
// same phone, has a contained run in flight, a policy run registered and a person's request waiting,
// which stay. Goes red when a package is changed under a run of A, and when work of B refuses it.
#[test]
fn hot3_h3_a_handsets_package_waits_for_its_own_quiet_and_not_for_the_other_members() {
    let system = DeviceSystem::Android;
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = phone_states();
    let package = run_package(system, &root, &states[0]);
    let phone = Phone::of(system);
    let bench = start_phone(&root, ids, &states, &phone, Some(still_clock()));
    let host = &bench.host;
    let refused = |label: &str| {
        for edit in packages() {
            bench
                .reader
                .answer_with(phone_change(&root, ids, edit, edit.members));
            assert_answer_refused(
                &bench,
                InstanceChangeProblem::InstanceNotQuiet,
                &format!("{:?} {label}", edit.members),
            );
        }
    };
    refused("with A unpaused");
    pause_released(host, A, 5520);
    let ran = while_running(host, (system, A, &states[0]), &package, 5521, || {
        refused("during the run of a paused A");
    });
    assert_ran(&ran);
    host.hold_contained_run_for_test(ids[0], true)
        .expect("a contained run of A");
    refused("with a run of A in flight");
    host.hold_contained_run_for_test(ids[0], false)
        .expect("no contained run of A");

    host.hold_contained_run_for_test(ids[1], true)
        .expect("a contained run of B");
    host.hold_policy_run_for_test(ids[1], true)
        .expect("a policy run of B");
    host.queue_bare_claim_for_test(ids[1], Some(ClaimKind::SelfCheck))
        .expect("a person's request for B waits");
    for edit in packages() {
        assert_phone_applied(&bench, &root, ids, &edit);
    }
    let (_, waiting) = host
        .instance_claims_for_test(B)
        .expect("the phone's claims");
    assert_eq!(waiting, [ClaimKind::SelfCheck], "B's request stays");
    host.queue_bare_claim_for_test(ids[1], None)
        .expect("the queue emptied");
    host.hold_policy_run_for_test(ids[1], false)
        .expect("no policy run of B");
    host.hold_contained_run_for_test(ids[1], false)
        .expect("no contained run of B");
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (4) What of a handset's entry only a restart takes is `unsupported_change` naming A and those members,
// in a dry run and in an apply alike, nothing changed: A's application alone, with A quiet, and its
// application and its `device` beside a member taken in place and (since hot slice 4) a backend, which
// is not named. Any member of a handset the private
// binding file binds no device to is refused so too. Goes red when a handset's application is taken as an
// emulator's is, and when an entry whose device the Runtime does not hold is changed.
#[test]
fn hot3_h4_a_handsets_application_and_device_and_an_unbound_one_take_the_restart() {
    assert_only_a_restart_takes(
        DeviceSystem::Android,
        &[
            APPLICATION_ID_MEMBER,
            "device",
            STUCK_RECOVERY,
            TOUCH_BACKEND,
        ],
        &[APPLICATION_ID_MEMBER, "device"],
        HandsetEndpoint::Unbound,
    );
}

// (5) Fix round 1: as (1), A and B two applications of one iOS phone, bound by its key. No link watch
// and no device-state sampler runs before or after, and the facts `device.system` and `device.bound` the
// start recorded of A and B say what they said. Goes red when an iOS handset's entry takes the restart,
// or when a change of it reaches its session or what the start recorded of its system.
#[test]
fn hot3_h5_a_restart_after_an_ios_handsets_entry_changed_leaves_the_summary_the_apply_left() {
    assert_a_restart_leaves_what_the_apply_left(DeviceSystem::Ios);
}

// (6) Fix round 1: as (2), on an iOS phone: B's direct run is held on its key, as its switch reads what
// is in front, while A's stuck-recovery pair and its two packages change; it then ends a success.
#[test]
fn hot3_h6_the_ios_phones_other_member_runs_on_while_an_entry_changes() {
    assert_the_other_member_runs_on(DeviceSystem::Ios);
}

// (7) Fix round 1: as (4), on an iOS phone, whose entries name no backend: the application alone, and
// beside a member taken in place the application and the `device`; and any member of an iOS handset the
// private binding file binds no phone to.
#[test]
fn hot3_h7_an_ios_handsets_application_and_device_and_an_unbound_one_take_the_restart() {
    assert_only_a_restart_takes(
        DeviceSystem::Ios,
        &[APPLICATION_ID_MEMBER, "device", STUCK_RECOVERY],
        &[APPLICATION_ID_MEMBER, "device"],
        HandsetEndpoint::Ios(None),
    );
}

/// The backends of A in the file in use, and those the changed file gives it.
const PHONE_OLD: [&str; 2] = ["maatouch", "scrcpy"];
const PHONE_NEW: [&str; 2] = ["adb_shell_input", "adb"];

/// The file that gives A's entry the backends [`PHONE_NEW`], and the one that gives it back its own.
fn phone_backends_changed() -> Edit {
    Edit {
        rows: |_| backend_rows(PHONE_NEW),
        ..backends_changed()
    }
}

fn phone_backends_back() -> Edit {
    Edit {
        rows: |_| backend_rows(PHONE_OLD),
        ..backends_changed()
    }
}

/// A start of `root` on an Android phone whose file in use gives A the backends [`PHONE_OLD`], the
/// device registered with them.
fn start_phone_backends(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
) -> EditBench {
    register_backends(&states[0], PHONE_OLD);
    let in_use = phone_manifest(root.path(), ids, Some(&phone_backends_back()));
    start_on(
        phone_provider(ids, states, &Phone::of(DeviceSystem::Android)),
        ids[0],
        phone_file(config(root), root.path(), ids, None)
            .with_config_manifest(in_use)
            .with_runtime_clock(still_clock()),
    )
}

// (8) Hot slice 4: A paused, B's direct run held in its press on the phone both are on: A's two backends
// are changed at once, no session of either opened or closed for it and B's registration as it was; B's
// run then ends a success, and A, resumed, opens the new backends once and passes. Goes red when a
// handset's backends take the restart, and when their change waits for, ends or touches the other member.
#[test]
fn hot4_h1_a_handsets_backends_change_while_the_phones_other_member_runs() {
    let system = DeviceSystem::Android;
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = phone_states();
    let package = run_package(system, &root, &states[1]);
    let bench = start_phone_backends(&root, ids, &states);
    let host = &bench.host;
    pause_released(host, A, 5540);
    let before = sessions(&states);
    let ran = while_running(host, (system, B, &states[1]), &package, 5541, || {
        assert_phone_applied(&bench, &root, ids, &phone_backends_changed());
        let (holder, _) = host
            .instance_claims_for_test(B)
            .expect("the phone's claims");
        assert!(holder.is_some(), "the phone is B's");
        assert!(!summary(host).instance_pauses.contains_key(B));
    });
    assert_ran(&ran);
    assert_eq!(registered_backends(&states[0]), PHONE_NEW);
    assert_eq!(sessions(&states)[0], before[0], "nothing of A was opened");
    assert!(states[1].switches.lock().expect("fake switches").is_empty());

    let check = resumed_check(host, 5542);
    assert!(
        check.capture.ok && check.touch.ok && check.failure_code.is_none(),
        "{check:?}"
    );
    assert_eq!(
        sessions(&states)[0],
        before[0].map(|count| count + 1),
        "a member's session is opened on its turn and closed after it"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (9) Hot slice 4: A's new touch backend does not open: the change completes, and A's resume, which lifts
// the pause, answers `input_backend_open_failed`, the new backends still registered. The file changed
// back the same way, A's resume passes. Goes red when the change opens the backends itself, when a
// backend that does not open lets the resume's self-check pass, or when the change back is refused.
#[test]
fn hot4_h2_a_handsets_backend_that_does_not_open_is_said_at_the_resume_and_changed_back() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = phone_states();
    let bench = start_phone_backends(&root, ids, &states);
    let host = &bench.host;
    states[0]
        .failing_touch
        .lock()
        .expect("fake failing touch")
        .insert(PHONE_NEW[0].to_owned());
    for (edit, backends, failure, connection) in [
        (
            phone_backends_changed(),
            PHONE_NEW,
            Some("input_backend_open_failed"),
            5550,
        ),
        (phone_backends_back(), PHONE_OLD, None, 5552),
    ] {
        pause_released(host, A, connection);
        assert_phone_applied(&bench, &root, ids, &edit);
        let check = resumed_check(host, connection + 1);
        assert_eq!(check.failure_code.as_deref(), failure, "{check:?}");
        assert_eq!(registered_backends(&states[0]), backends);
        assert!(!summary(host).instance_pauses.contains_key(A));
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (10) Hot slice 4 fix round 1: a device step of B, such as a capture, holds the phone's admission guard
// as A's backends are changed. One that goes on for longer than the change waits refuses it
// `instance_not_quiet`, nothing changed; one that ends meanwhile, as a capture does, lets it through,
// asked once. Goes red when the change gives up at its first try, and when it waits without an end.
#[test]
fn hot4_h3_a_change_waits_a_moment_for_the_other_members_device_step() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = phone_states();
    let bench = start_phone_backends(&root, ids, &states);
    let host = &bench.host;
    pause_released(host, A, 5560);
    let phone = host
        .instance_admission_for_test(B)
        .expect("the phone's admission guard");
    let (begun, holds) = mpsc::channel();
    let (end, ended) = mpsc::channel::<()>();
    thread::scope(|scope| {
        scope.spawn(move || {
            let _step = phone.lock().expect("the phone's admission guard");
            begun.send(()).expect("the test waits for the step");
            let _ = ended.recv_timeout(GATE_WAIT);
        });
        holds
            .recv_timeout(GATE_WAIT)
            .expect("B's step holds the phone");
        let edit = phone_backends_changed();
        bench
            .reader
            .answer_with(phone_change(&root, ids, edit, edit.members));
        assert_answer_refused(
            &bench,
            InstanceChangeProblem::InstanceNotQuiet,
            "a step that does not end",
        );
        assert_eq!(registered_backends(&states[0]), PHONE_OLD);

        host.run_when_pause_request_meets_a_taken_guard_for_test(Box::new(move || {
            end.send(()).expect("B's step ends");
        }))
        .expect("the hook of a guard found taken");
        assert_phone_applied(&bench, &root, ids, &edit);
    });
    assert_eq!(registered_backends(&states[0]), PHONE_NEW);
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (11) Hot slice 4 fix round 2: A's two backends changed under its pause. A capture of A that fails then
// counts toward no ladder, though its new capture backend opened for it: the touch backend has not. A's
// own direct run, which reads no pause and makes no preparation, opens both and ends a success; the next
// capture that fails counts as any instance's. Goes red when only a preparation that passes says that the
// new backends opened, and when one backend of the two is enough.
#[test]
fn hot4_h4_a_run_that_opens_the_new_backends_is_their_first_open() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = phone_states();
    let package = run_package(DeviceSystem::Android, &root, &states[0]);
    let bench = start_phone_backends(&root, ids, &states);
    let host = &bench.host;
    pause_released(host, A, 5570);
    assert_phone_applied(&bench, &root, ids, &phone_backends_changed());
    observation_fails(host, &states[0]);
    assert_eq!(counted(host), (0, 0), "the touch backend has not opened");
    assert_ran(&run(host, A, &package, 5571));
    observation_fails(host, &states[0]);
    assert_eq!(counted(host), (1, 0), "the run opened both");
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

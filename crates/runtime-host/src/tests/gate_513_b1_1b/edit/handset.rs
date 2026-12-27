// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.195 (the coordinator's ruling of 12-27; contracts/runtime-interface.md, "A change of an
// entry"): the entry of a bound handset changed, on the bench of `gate_513_b1_1b::edit`. The file is of
// the shape production has: A and B are two applications of one phone, Android handsets bound to one
// device (one made-up serial) in one device group, each with its own application and startup package,
// and C is an emulator's. One fake handset answers the device state of A and B, and the fake link
// watch reports nothing by itself. Every device's opens pass their self-check, so A and B are
// prepared at the start as handsets are. Nothing reaches a device.

use super::super::super::gate_398_rd1b::{bound, resolved_handset};
use super::*;
use actingcommand_runtime_config::DEVICE_KIND;

/// The phone's device group, its made-up serial (distinct from the other test modules') and the
/// applications of A and B.
const GROUP: &str = "b1_4.phone";
const SERIAL: &str = "TESTSERIAL0518";
const APPLICATION_A: &str = "neutral.member.a";
const APPLICATION_B: &str = "neutral.member.b";

/// The phone A and B are on: its state as its checks read it, and the watches of its link.
#[derive(Default)]
struct Phone {
    handset: Arc<FakeHandset>,
    watches: Arc<FakeLinkWatches>,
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
            .with_resolved_for(alias, resolved_handset(alias, id, bound(alias, SERIAL)))
            .with_handset(alias, Arc::clone(&phone.handset));
    }
    provider
}

/// The manifest of A, B and C, A and B handsets by their entries, with the rows of A `edit` gives
/// (none: the file in use).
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

/// A start of `root` running the file in use on `phone`.
fn start_phone(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    phone: &Phone,
) -> EditBench {
    start_on(
        phone_provider(ids, states, phone),
        ids[0],
        phone_file(config(root), root.path(), ids, None),
    )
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

/// How often the devices were opened and closed.
fn sessions(states: &[Arc<FakeState>; 3]) -> Vec<[usize; 3]> {
    states
        .iter()
        .map(|state| {
            [
                state.open_count.load(Ordering::Acquire),
                state.capture_open_count.load(Ordering::Acquire),
                state.capture_close_count.load(Ordering::Acquire),
            ]
        })
        .collect()
}

/// `summary` as a change and a restart after it are compared: without its pauses' revisions, and
/// without each instance's availability, which the link, the device state and the self-check decide by
/// what they see (a handset paused after its start was checked, one paused before it is not).
fn compared(summary: InstanceStateSummary) -> InstanceStateSummary {
    let mut summary = summary.without_pause_revisions();
    summary
        .seeded_facts
        .retain(|(_, key), _| key != POLICY_INSTANCE_AVAILABLE_KEY);
    summary
}

/// The next capture of `state`'s device tells the receiver that it began and waits for the sender.
fn hold_next_capture(state: &FakeState) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (entered, capturing) = mpsc::channel();
    let (release, released) = mpsc::channel();
    *state.capture_hook.lock().expect("capture hook") = Some(Box::new(move || {
        let _ = entered.send(());
        let _ = released.recv_timeout(GATE_WAIT);
    }));
    (capturing, release)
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
        let phone = Phone::default();
        let bench = start_phone(&root, ids, &states, &phone);
        let host = &bench.host;
        if paused {
            pause_released(host, A, 5500);
        }
        let members = BTreeSet::from([A.to_owned(), B.to_owned()]);
        let sampler = || {
            host.device_state_sampler_for_test()
                .expect("the device-state sampler")
        };
        let before = summary(host);
        assert_eq!(before.link_handsets, members, "{label:?}");
        let (sampled_by, opened) = (sampler(), sessions(&states));
        assert!(sampled_by.is_some(), "{label:?}");

        assert_phone_applied(&bench, &root, ids, &edit);
        assert_eq!(bench.reader.adopted(), [CHANGED], "{label:?}");
        let applied = summary(host);
        assert_ne!(applied, before, "{label:?}: the change is taken");
        assert_eq!(applied.instance_pauses, before.instance_pauses, "{label:?}");
        assert_eq!(applied.global_pause, None, "{label:?}");
        assert_eq!(
            (phone.watches.opened(), phone.watches.stopped()),
            (1, 0),
            "{label:?}: the link watch runs on"
        );
        assert_eq!(applied.link_handsets, members, "{label:?}");
        assert_eq!(applied.state_handsets, members, "{label:?}");
        assert_eq!(sampler(), sampled_by, "{label:?}");
        assert_eq!(sessions(&states), opened, "{label:?}: no session moved");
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

        let phone = Phone::default();
        let restarted = RuntimeHost::start(
            phone_file(config(&root), root.path(), ids, Some(&edit)),
            Arc::new(phone_provider(ids, &states, &phone)),
        )
        .expect("the restart of the changed file");
        let again = summary(&restarted);
        assert!(restarted.fatal_error().expect("runtime health").is_none());
        restarted.close().expect("close the restarted host");
        assert_eq!(compared(again), compared(applied), "{label:?}");
    }
}

// (2) A paused by a person, then B's direct run held at a capture of the phone both are on: A's
// stuck-recovery pair, its startup package and its recognition package are changed one after the other,
// each answered at once, the phone B's all the while and B never paused; B's run then ends a success.
// Goes red when A's quiet is asked of the phone and not of A, and when a change ends or pauses what
// another member of the phone runs.
#[test]
fn hot3_h2_the_phones_other_member_runs_on_while_an_entry_changes() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = phone_states();
    let package = direct_run_package(&root, &states[1]);
    let bench = start_phone(&root, ids, &states, &Phone::default());
    let host = &bench.host;
    pause_released(host, A, 5510);
    let (capturing, release) = hold_next_capture(&states[1]);
    let ran = thread::scope(|scope| {
        let running = scope.spawn(|| run(host, B, &package, 5511));
        capturing
            .recv_timeout(GATE_WAIT)
            .expect("B's run captures the phone");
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
        release.send(()).expect("let B's capture go on");
        running.join().expect("B's run thread")
    });
    assert_ran(&ran);
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (3) A's two packages while A works: during A's own direct run, and, A paused, with a contained run of
// A in flight, each is refused `instance_not_quiet` naming A, nothing changed. With A quiet both are
// changed, though B, on the same phone, has a contained run in flight, a policy run registered and a
// person's request waiting, which stay. Goes red when a package is changed under a run of A, and when
// work of B refuses it.
#[test]
fn hot3_h3_a_handsets_package_waits_for_its_own_quiet_and_not_for_the_other_members() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = phone_states();
    let package = direct_run_package(&root, &states[0]);
    let bench = start_phone(&root, ids, &states, &Phone::default());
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
    let (capturing, release) = hold_next_capture(&states[0]);
    let ran = thread::scope(|scope| {
        let running = scope.spawn(|| run(host, A, &package, 5520));
        capturing
            .recv_timeout(GATE_WAIT)
            .expect("A's run captures the phone");
        refused("during A's run");
        release.send(()).expect("let A's capture go on");
        running.join().expect("A's run thread")
    });
    assert_ran(&ran);
    pause_released(host, A, 5521);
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
// in a dry run and in an apply alike, nothing changed: A's application alone, with A quiet, and beside a
// member taken in place its application, its `device` and a backend. Any member of a handset the private
// binding file binds no device to is refused so too. Goes red when a handset's application is taken as an
// emulator's is, and when an entry whose device the Runtime does not hold is changed.
#[test]
fn hot3_h4_a_handsets_application_device_and_backend_and_an_unbound_one_take_the_restart() {
    let member = |name: &str| format!("instances[{A}].{name}");
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = phone_states();
    let bench = start_phone(&root, ids, &states, &Phone::default());
    pause_released(&bench.host, A, 5530);
    bench.reader.answer_with(phone_change(
        &root,
        ids,
        application_changed(),
        &[APPLICATION_ID_MEMBER],
    ));
    assert_answer_takes_the_restart(&bench, &[member(APPLICATION_ID_MEMBER)]);
    bench.reader.answer_with(phone_change(
        &root,
        ids,
        application_changed(),
        &[
            APPLICATION_ID_MEMBER,
            "device",
            STUCK_RECOVERY,
            "touch_backend",
        ],
    ));
    assert_answer_takes_the_restart(
        &bench,
        &[
            member(APPLICATION_ID_MEMBER),
            member("device"),
            member("touch_backend"),
        ],
    );
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");

    let root = TempDir::new().expect("tempdir");
    let unbound = resolved_handset(A, ids[0], HandsetEndpoint::Unbound);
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

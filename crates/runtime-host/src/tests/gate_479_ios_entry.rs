// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 IOS-ENTRY (0.12.119; the coordinator's work order rd-1123/brief-479-ios-entry.md and
// its rulings; contracts/device-group.md, "A group of one is today", "An iOS handset alone";
// contracts/device-binding.md, "An iOS handset", "The preparation", "A portrait frame at the
// entry"). Seen on a phone with 0.12.118: one iOS handset, its entry naming a group of one, the
// application not running and the home screen in front; every run took a portrait first frame and
// ended `display_map_unresolved` with no step, and nothing ever started the application.
//
// Most tests run on the host's fake provider, the instance resolved as a bound iOS handset whose
// entry names a group of one (the member → device key map actingd builds for it: its own id). The
// fake answers the foreground read the switch makes (`gate_479_g3` and
// `gate_479_ios_run::ios_run_h9` pin that read as `acib front`), counted. The run's package and the
// startup package are one neutral package, `gate_mapp2b`'s: from any screen its one step restarts
// the application, to `home`, which is the fake device's first pixel (red); a run on its home
// sends no command, a run the host starts itself begins with its restart. The last test scripts
// `acib` behind the registry's own registration (`gate_479_f3a`'s), its answers in the shape
// `acib` prints them (`apps/acib/src/answer.rs`). No identifier of a phone exists anywhere here.
//
// - h1: the application in front: one read, and the run's records are those of a host on which the
//   switch is switched off (`switch_off_for_test`), record by record with ids and times normalised.
// - h2: behind: the startup package runs on the run's key (its restart the only command), the run
//   renews its lease, then runs on its home; nothing of a group of several (no cooldown, no member
//   in front).
// - h3: behind with no startup package: `application_switch_failed` at `startup_package`
//   (`startup_package_missing`), nothing started, no frame taken, the switch cooldown running.
// - h4, h5: a startup run ending on the game's update dialog or on a page for a person fails the
//   switch with that code, as a member's does, and the instance's fact names it.
// - h6: a portrait first frame on an iOS handset ends the run `contained_task_page_unknown`, the
//   frame gate's refusal whole as its cause.
// - h7: an emulator's portrait first frame, and an iOS handset's frame of another ratio, end as
//   before (`display_map_unresolved`).
// - h8: the switch takes an iOS handset alone, and no emulator or Android handset alone.
// - h9: an `acib hid-probe` refused at the start's preparation records why
//   (`input_backend_open_failed` caused by `input_ios_failed` with `acib`'s word), and nothing of
//   `acib`'s error text, its errors or the salt.
// - h10, h11: the switch's startup run, an application entry, starts the application (its
//   restart) before it takes any frame, and its arrival wait goes on across the upright frames the
//   phone shows first (the fake turns its frames for a number of captures after an application
//   command): two of them, then the home, and the switch succeeds; a whole window of them, and
//   the switch fails with the wait's own `page_confirmation_failed`, never the frame gate's code.

use super::gate_369_s6c::{head, send};
use super::gate_373_nav6::{GameRoot, script};
use super::gate_398_rd1b::{bound, resolved_handset};
use super::gate_479_f3a::{
    Child, SALT, STDERR_MARKER, ScriptedAcib, answer, bound_ios, host_of, ios_registration, picture,
};
use super::instance_workers::phases;
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::codes::{DeviceSelfCheckFailure, SharedCode};
use actingcommand_contract::{
    RecoveryTriggerStage, RequestId, RuntimeLifecyclePhase, RuntimePayload,
};
use serde_json::{Value, json};

/// LADDER-FRONT: shared with `gate_ladder_front` (`pub(super)`), as [`comparable`] is.
pub(super) const ALIAS: &str = "neutral.iphone";
/// The application the fake assigns the instance.
const APP: &str = "neutral.application";
/// The group of one the handset's entry names.
const GROUP: &str = "device.phone";
const PACKAGE_ID: &str = "neutral.test.home";
/// The fake device's first pixel before anything else: the package's `home`.
const HOME: [u8; 3] = [255, 0, 0];
/// The first pixel of the shared interrupt page `notice`, `gate_373_nav6`'s.
const WHITE: [u8; 3] = [255, 255, 255];
const UPDATE_REQUIRED: &str = "contained_task_application_update_required";
const PERSON_REQUIRED: &str = "contained_task_person_required";
const MAP_UNRESOLVED: &str = "display_map_unresolved";

// Workflow #479 IOS-BLACK: the instance alone, its fixture and its checks are shared with
// `gate_479_ios_black` (`pub(super)`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Device {
    /// A bound iOS handset, its entry naming a group of one.
    Ios,
    /// An emulator alone on its device.
    Emulator,
}

/// The neutral package in `directory`: from any screen its one step restarts the instance's
/// application, to `home`, which its recognition pack knows by pixel 0. SWITCH-ALERT: shared with
/// `gate_switch_alert` (`pub(super)`).
pub(super) fn home_package(directory: &Path) -> PathBuf {
    let space = json!({"width": 16, "height": 9});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": PACKAGE_ID,
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": space.clone(),
        "entry_task_id": "task",
        "capture_interval_ms": 10,
        "step_timeout_ms": 600,
        "timeout_ms": 8000,
        "max_steps": 2
    });
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": space.clone(),
        "entry_page": "any",
        "target_page": "home",
        "operations": [
            {"id": "start", "from": "any", "to": "home", "application": {"action": "restart"}}
        ]
    });
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [{"type": "color", "id": "page/home",
                     "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": HOME}]
    });
    let pages = json!({"schema_version": "0.3", "pages": [
        {"id": "neutral/home", "required": ["page/home"], "optional": [], "forbidden": []}
    ]});
    let files: [(&str, Value); 6] = [
        ("control.json", control),
        (
            "resources/manifest.json",
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json", task),
        ("resources/recognition/neutral.test.pack.json", pack),
        ("resources/recognition/neutral.test.pages.json", pages),
        (
            "resources/navigation/neutral.test.navigation.json",
            json!({"navigation": []}),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, value) in files {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&serde_json::to_vec(&value).expect("package JSON"))
            .expect("zip content");
    }
    let path = directory.join("home.zip");
    fs::write(&path, zip.finish().expect("finish zip").into_inner()).expect("write the package");
    path
}

/// The shared interrupt page `notice` (a white first pixel), handled by no handler, ending the run
/// with `result`. SWITCH-ALERT: shared with `gate_switch_alert` (`pub(super)`).
pub(super) fn ending_entry(result: &str) -> Value {
    json!({
        "page": "notice",
        "handlers": [],
        "then": "end_run",
        "max_per_run": 1,
        "result": result
    })
}

/// One instance alone on its device, on the host's fake provider.
pub(super) struct Lone {
    pub(super) host: RuntimeHost,
    pub(super) state: Arc<FakeState>,
    package: PathBuf,
    _root: TempDir,
}

impl Lone {
    /// `device` alone on its device; with `startup`, the neutral package is its startup package;
    /// with `interrupt`, the game root holds `gate_373_nav6`'s feature package and that one shared
    /// interrupt entry.
    pub(super) fn start(device: Device, startup: bool, interrupt: Option<Value>) -> Self {
        let root = TempDir::new().expect("tempdir");
        let package = home_package(root.path());
        let packs = interrupt.map(|entry| {
            let mut game = GameRoot::new(root.path());
            game.features().bundle().pages().interrupts(json!([entry]));
            game
        });
        let state = Arc::new(FakeState::default());
        state.observed_open.store(true, Ordering::Release);
        state.physical_task_geometry.store(true, Ordering::Release);
        let instance = instance_id();
        let mut provider = FakeProvider::one(ALIAS, instance, Arc::clone(&state));
        let mut host_config =
            config(&root).with_standard_packs_root(packs.as_ref().map(|game| game.root.clone()));
        if device == Device::Ios {
            provider =
                provider.with_resolved_for(ALIAS, resolved_handset(ALIAS, instance, bound_ios()));
            host_config = host_config
                .with_device_keys(BTreeMap::from([(instance, instance)]))
                .with_device_group_names(BTreeMap::from([(ALIAS.to_owned(), GROUP.to_owned())]));
        }
        if startup {
            let request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
                .expect("the startup package's request");
            host_config =
                host_config.with_startup_packages(BTreeMap::from([(ALIAS.to_owned(), request)]));
        }
        let host = RuntimeHost::start(host_config, Arc::new(provider)).expect("runtime host");
        Self {
            host,
            state,
            package,
            _root: root,
        }
    }

    /// The fake's foreground answers `front` from now on (`None`: nothing of the instance's in
    /// front); each read is counted.
    pub(super) fn front(&self, front: Option<&'static str>) -> Arc<AtomicUsize> {
        let reads = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&reads);
        *self
            .state
            .foreground_script
            .lock()
            .expect("foreground script") = Some(Arc::new(move |_: usize, _: usize| {
            counted.fetch_add(1, Ordering::AcqRel);
            front.map(str::to_owned)
        }));
        reads
    }

    /// The device's frames and displays from now on are `width` x `height`.
    fn extent(&self, width: u32, height: u32) {
        *self
            .state
            .physical_task_extent
            .lock()
            .expect("fake physical task extent") = Some((width, height));
    }

    /// A person's run of the neutral package on `connection`.
    pub(super) fn run(&self, connection: u64) -> RuntimeReceipt {
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        send(
            &self.host,
            RuntimeOperation::run_contained_task(
                ALIAS,
                ids.mint_holder_id().expect("holder"),
                ContainedTaskRequest::new(self.package.to_string_lossy().into_owned())
                    .expect("the run's request"),
            ),
            connection,
        )
    }

    pub(super) fn events(&self) -> Vec<PersistedEvent> {
        self.host
            .query_persisted_events_for_test(EventQuery::default())
            .expect("ledger events")
    }

    /// The records linked to the run `run_id`, in order.
    fn run_records(&self, run_id: RunId) -> Vec<PersistedEvent> {
        self.host
            .query_persisted_events_for_test(EventQuery {
                run_id: Some(run_id),
                ..EventQuery::default()
            })
            .expect("the run's records")
    }

    /// The types of the records linked to the request `request_id`, in order.
    fn request_types(&self, request_id: RequestId) -> Vec<EventType> {
        self.host
            .query_persisted_events_for_test(EventQuery {
                request_id: Some(request_id),
                ..EventQuery::default()
            })
            .expect("the request's records")
            .iter()
            .map(PersistedEvent::event_type)
            .collect()
    }

    /// Every application command that reached the device.
    pub(super) fn actions(&self) -> Vec<ApplicationLifecycleAction> {
        self.state
            .application_actions
            .lock()
            .expect("fake application actions")
            .clone()
    }

    pub(super) fn cooldowns(&self) -> usize {
        self.host
            .switch_cooldown_entries_for_test()
            .expect("the switch cooldowns")
    }

    pub(super) fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close runtime host");
    }
}

/// The run of `receipt`, which reached its home.
#[track_caller]
pub(super) fn completed_run(receipt: &RuntimeReceipt) -> RunId {
    match receipt.result() {
        Some(RuntimeResult::ContainedTaskCompleted {
            run_id,
            task_result: TaskOutcome::Success,
            ..
        }) => *run_id,
        _ => panic!("a run that reached its home: {receipt:?}"),
    }
}

/// The sequence of the first record among `events` that schedules a startup package, if any.
pub(super) fn startup_scheduled(events: &[PersistedEvent]) -> Option<u64> {
    phases(events).into_iter().find_map(|(event, phase)| {
        matches!(phase, RuntimeLifecyclePhase::StartupPackageScheduled { .. })
            .then_some(event.sequence())
    })
}

/// `receipt` is the run's failed switch at `startup_package`, its step's code `failure_code`.
#[track_caller]
pub(super) fn assert_switch_failed(receipt: &RuntimeReceipt, failure_code: &str) {
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    let outcome = receipt.outcome();
    assert_eq!(
        outcome.code().as_str(),
        HostCode::ApplicationSwitchFailed.as_str(),
        "{outcome:?}"
    );
    assert_eq!(outcome.value("alias"), Some(&json!(ALIAS)), "{outcome:?}");
    assert_eq!(
        outcome.value("application_switch_step"),
        Some(&json!("startup_package")),
        "{outcome:?}"
    );
    assert_eq!(
        outcome.value("failure_code"),
        Some(&json!(failure_code)),
        "{outcome:?}"
    );
    assert_eq!(
        outcome.value("application_id"),
        Some(&json!(APP)),
        "{outcome:?}"
    );
}

/// The cause of `outcome` linked `caused_by` whose code is `code`.
fn caused_by<'a>(
    outcome: &'a actingcommand_contract::outcome::Outcome,
    code: &str,
) -> Option<&'a actingcommand_contract::outcome::Outcome> {
    outcome
        .causes()
        .iter()
        .find(|link| {
            link.relation().as_str() == "caused_by" && link.outcome().code().as_str() == code
        })
        .map(|link| link.outcome())
}

/// Whether a member named `key` holds a time, a duration or a place in the ledger, which two hosts
/// hold apart however alike their runs are (`gate_mapp2b`'s list, every duration in milliseconds
/// with it: these hosts run on the wall clock).
fn time_or_place(key: &str) -> bool {
    key.ends_with("_ms")
        || key.ends_with("_us")
        || key.ends_with("_at")
        || matches!(
            key,
            "task_timing"
                | "returned_bytes"
                | "successful_returned_bytes"
                | "local_day"
                | "sequence"
                | "record_index"
                | "input_ledger_position"
                | "input_fact_revisions"
                | "seed"
        )
}

/// `run` (lowercase hexadecimal digits) as [`without_identities`] writes it: a run of 32 or more
/// is an identity and is replaced.
fn push_hex_run(text: &mut String, run: &mut String) {
    if run.len() >= 32 {
        text.push_str("<hex>");
    } else {
        text.push_str(run);
    }
    run.clear();
}

/// `text` with each run of 32 or more lowercase hexadecimal digits (a minted id, a digest)
/// replaced.
fn without_identities(text: &str) -> String {
    let mut written = String::with_capacity(text.len());
    let mut run = String::new();
    for character in text.chars() {
        if matches!(character, '0'..='9' | 'a'..='f') {
            run.push(character);
        } else {
            push_hex_run(&mut written, &mut run);
            written.push(character);
        }
    }
    push_hex_run(&mut written, &mut run);
    written
}

/// `value` with its ids and times normalised.
fn normalised(value: &mut Value) {
    match value {
        Value::Object(members) => {
            for (key, member) in members.iter_mut() {
                if time_or_place(key) {
                    *member = json!("<normalised>");
                } else {
                    normalised(member);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(normalised),
        Value::String(text) => *text = without_identities(text),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// Each record's type, severity and whole payload, normalised.
pub(super) fn comparable(events: &[PersistedEvent]) -> Vec<(EventType, EventSeverity, Value)> {
    events
        .iter()
        .map(|event| {
            let mut payload =
                serde_json::to_value(event.payload()).expect("a record's payload encodes");
            normalised(&mut payload);
            (event.event_type(), event.severity(), payload)
        })
        .collect()
}

/// The work order's "already in front, nothing more" and the coordinator's ruling that the gate
/// pins it: with its application in front, a run of an iOS handset alone reads the front once and
/// does nothing more (no startup package, no command, no cooldown, no member in front). Its records
/// are those of the same run on a second host, started alike, on which the switch is switched off
/// (no read at all): the run's records equal record by record (type, severity, whole payload, ids
/// and times normalised), and the request's records of the same types in the same order.
#[test]
fn ios_entry_h1_in_front_one_read_and_the_records_of_a_run_without_the_switch() {
    let mut runs = Vec::new();
    for off in [false, true] {
        let lone = Lone::start(Device::Ios, true, None);
        lone.host
            .switch_off_for_test(off)
            .expect("the test-only switch");
        let reads = lone.front(Some(APP));
        let receipt = lone.run(4990);
        let run_id = completed_run(&receipt);
        assert_eq!(
            reads.load(Ordering::Acquire),
            usize::from(!off),
            "off {off}: the switch's one read, none with the switch off"
        );
        assert!(
            lone.actions().is_empty(),
            "off {off}: nothing started, and the run on its home sends no command"
        );
        assert_eq!(
            startup_scheduled(&lone.events()),
            None,
            "off {off}: no startup package is scheduled"
        );
        assert_eq!(lone.cooldowns(), 0, "off {off}: no switch cooldown");
        assert_eq!(
            lone.host.device_front_for_test(ALIAS).expect("the front"),
            None,
            "off {off}: no member in front is noted"
        );
        runs.push((
            comparable(&lone.run_records(run_id)),
            lone.request_types(receipt.request_id()),
        ));
        lone.close();
    }
    let [(with, with_types), (without, without_types)] = runs.as_slice() else {
        panic!("two runs");
    };
    assert!(!with.is_empty(), "the run has records");
    assert_eq!(with.len(), without.len(), "{with:#?} {without:#?}");
    let differing: Vec<_> = with
        .iter()
        .zip(without)
        .enumerate()
        .filter(|(_, (on, off))| on != off)
        .collect();
    assert!(
        differing.is_empty(),
        "the run's records are the same on both hosts; these differ: {differing:#?}"
    );
    assert_eq!(with_types, without_types, "the request's records");
}

/// The work order's result 1, on a group of one: the application not in front (no package of it
/// reported), the switch's one read; the handset's startup package runs on the run's key (its
/// restart the only command the device gets), the run renews its lease after it and before its own
/// first record, and the run then finds its home on its first frame. Nothing of a group of several:
/// no cooldown, no member in front.
#[test]
fn ios_entry_h2_a_handset_behind_is_started_by_its_startup_package_before_its_run() {
    let lone = Lone::start(Device::Ios, true, None);
    let reads = lone.front(None);
    let mark = head(&lone.host);
    let receipt = lone.run(4991);
    let run_id = completed_run(&receipt);
    let events = lone
        .events()
        .into_iter()
        .filter(|event| event.sequence() > mark)
        .collect::<Vec<_>>();
    assert_eq!(reads.load(Ordering::Acquire), 1, "the switch's one read");
    assert_eq!(
        lone.actions(),
        [ApplicationLifecycleAction::Restart],
        "the startup run's restart only: the run, on its home, sends no command"
    );
    let scheduled = startup_scheduled(&events).expect("the startup package is scheduled");
    let first_of_run = events
        .iter()
        .find(|event| event.links().run_id() == Some(&run_id))
        .map(PersistedEvent::sequence)
        .expect("the run's records");
    assert!(
        scheduled < first_of_run,
        "the startup run before the run: {scheduled} {first_of_run}"
    );
    assert!(
        events.iter().any(|event| {
            event.event_type() == EventType::LeaseRenewed
                && event.sequence() > scheduled
                && event.sequence() < first_of_run
        }),
        "the run renewed its lease after the startup run, before its own records"
    );
    assert_eq!(lone.cooldowns(), 0, "no switch cooldown");
    assert_eq!(
        lone.host.device_front_for_test(ALIAS).expect("the front"),
        None,
        "no member in front is noted"
    );
    lone.close();
}

/// G3's refusal for a handset alone: behind, with no startup package, the switch fails at
/// `startup_package` with `startup_package_missing` after its one read; nothing is started, the
/// run takes no frame, and the handset's switch cooldown runs.
#[test]
fn ios_entry_h3_a_handset_behind_without_a_startup_package_fails_its_switch_and_cools_down() {
    let lone = Lone::start(Device::Ios, false, None);
    let reads = lone.front(None);
    let receipt = lone.run(4992);
    assert_switch_failed(&receipt, HostCode::StartupPackageMissing.as_str());
    assert_eq!(reads.load(Ordering::Acquire), 1, "the switch's one read");
    assert!(lone.actions().is_empty(), "nothing started");
    let request_id = receipt.request_id();
    assert!(
        !lone.events().iter().any(|event| {
            event.links().request_id() == Some(&request_id)
                && event.event_type() == EventType::CaptureRequested
        }),
        "the run took no frame"
    );
    assert_eq!(lone.cooldowns(), 1, "the handset's switch cooldown");
    assert!(
        lone.host
            .switch_cooldown_remaining_ms_for_test(ALIAS)
            .expect("the cooldown")
            .is_some(),
        "it runs"
    );
    lone.close();
}

/// A startup run that meets the shared interrupt page whose entry declares `result`, run by the
/// switch of an iOS handset alone that is behind: the switch fails at `startup_package` with
/// `code`, after the startup run's restart, and the handset's switch cooldown runs.
fn startup_run_ending_with(result: &str, code: &str) -> Lone {
    let lone = Lone::start(Device::Ios, true, Some(ending_entry(result)));
    script(&lone.state, |_, _| vec![(0, WHITE)]);
    lone.front(None);
    let receipt = lone.run(4993);
    assert_switch_failed(&receipt, code);
    assert_eq!(
        lone.actions(),
        [ApplicationLifecycleAction::Restart],
        "the startup run's restart only"
    );
    assert_eq!(lone.cooldowns(), 1, "the handset's switch cooldown");
    lone
}

/// The coordinator's ruling (G3's handling, not written anew): the startup run of a handset alone
/// that meets the game's update dialog ends the switch with
/// `contained_task_application_update_required`, and the instance's
/// `health.application.update_required` is true.
#[test]
fn ios_entry_h4_a_startup_run_on_the_update_dialog_fails_the_switch_as_a_members_does() {
    let lone = startup_run_ending_with("application_update_required", UPDATE_REQUIRED);
    assert_eq!(
        lone.host
            .application_update_for_test(ALIAS)
            .expect("the instance fact")
            .map(|(update_required, _)| update_required),
        Some(true),
        "the instance waits for its update"
    );
    lone.close();
}

/// The coordinator's ruling (G3's handling, not written anew): the startup run of a handset alone
/// that meets a page for a person ends the switch with `contained_task_person_required`, and the
/// instance waits for a person on that page.
#[test]
fn ios_entry_h5_a_startup_run_on_a_page_for_a_person_fails_the_switch_as_a_members_does() {
    let lone = startup_run_ending_with("person_required", PERSON_REQUIRED);
    let (wait, _) = lone
        .host
        .person_required_for_test(ALIAS)
        .expect("the instance fact");
    assert_eq!(
        wait.map(|wait| wait.page_id),
        Some("notice".to_owned()),
        "the instance waits for a person"
    );
    lone.close();
}

/// The `display_map_unresolved` refusal of `receipt`'s outcome, or of its cause, with its values:
/// `display_problem` `problem` at `display_map_build`, the frame `frame` and the package's base.
#[track_caller]
fn assert_map_refusal(
    refusal: &actingcommand_contract::outcome::Outcome,
    problem: &str,
    (width, height): (u32, u32),
) {
    assert_eq!(refusal.code().as_str(), MAP_UNRESOLVED, "{refusal:?}");
    assert_eq!(
        refusal.value("display_problem"),
        Some(&json!(problem)),
        "{refusal:?}"
    );
    assert_eq!(
        refusal.value("stage"),
        Some(&json!("display_map_build")),
        "{refusal:?}"
    );
    assert_eq!(refusal.value("frame_width"), Some(&json!(width)));
    assert_eq!(refusal.value("frame_height"), Some(&json!(height)));
    assert_eq!(refusal.value("base_width"), Some(&json!(16)));
    assert_eq!(refusal.value("base_height"), Some(&json!(9)));
}

/// The work order's result 2 as the coordinator ruled it: on an iOS handset in front, a run whose
/// first frame is portrait (9 x 16) for its landscape package ends `contained_task_page_unknown`,
/// the frame gate's refusal kept whole as its cause (`display_map_unresolved`, `orientation_mismatch`
/// at `display_map_build`, the frame's and the base's sizes); its terminal says the same; nothing
/// is pressed or started.
#[test]
fn ios_entry_h6_a_portrait_first_frame_on_an_ios_handset_ends_as_a_page_unknown() {
    let lone = Lone::start(Device::Ios, false, None);
    lone.front(Some(APP));
    lone.extent(9, 16);
    let receipt = lone.run(4996);
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    let outcome = receipt.outcome();
    assert_eq!(
        outcome.code().as_str(),
        SharedCode::ContainedTaskPageUnknown.as_str(),
        "{outcome:?}"
    );
    let refusal = caused_by(outcome, MAP_UNRESOLVED)
        .unwrap_or_else(|| panic!("the frame gate's refusal as its cause: {outcome:?}"));
    assert_map_refusal(refusal, "orientation_mismatch", (9, 16));
    let terminal = lone
        .events()
        .iter()
        .find_map(|event| match event.payload() {
            EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                TaskSemanticFact::TerminalCommitted {
                    outcome: Some(outcome),
                    ..
                } => Some(outcome.clone()),
                _ => None,
            },
            _ => None,
        })
        .expect("the run's failed terminal");
    assert_eq!(
        terminal.code().as_str(),
        SharedCode::ContainedTaskPageUnknown.as_str(),
        "{terminal:?}"
    );
    let refusal = caused_by(&terminal, MAP_UNRESOLVED)
        .unwrap_or_else(|| panic!("the terminal's cause: {terminal:?}"));
    assert_map_refusal(refusal, "orientation_mismatch", (9, 16));
    assert!(lone.actions().is_empty(), "nothing started");
    assert_eq!(
        lone.state.input_count.load(Ordering::Acquire),
        0,
        "nothing pressed"
    );
    lone.close();
}

/// The work order's result 4 for result 2: an emulator's portrait first frame, and an iOS
/// handset's first frame of another ratio (32 x 9, `layout_undeclared`), end the run as before:
/// `display_map_unresolved` with its values, no `contained_task_page_unknown` anywhere.
#[test]
fn ios_entry_h7_any_other_instance_or_refusal_ends_its_run_as_before() {
    for (device, (width, height), problem) in [
        (Device::Emulator, (9, 16), "orientation_mismatch"),
        (Device::Ios, (32, 9), "layout_undeclared"),
    ] {
        let lone = Lone::start(device, false, None);
        lone.front(Some(APP));
        lone.extent(width, height);
        let receipt = lone.run(4997);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Failed,
            "{device:?}: {receipt:?}"
        );
        assert_map_refusal(receipt.outcome(), problem, (width, height));
        assert!(
            caused_by(
                receipt.outcome(),
                SharedCode::ContainedTaskPageUnknown.as_str()
            )
            .is_none(),
            "{device:?}"
        );
        lone.close();
    }
}

/// The work order's result 4 for result 1: of the instances alone on their device, the switch
/// before a run takes only an iOS handset; an emulator and an Android handset never meet it.
/// SWITCH-LONE (0.12.146): none of the three declares a startup package here; an emulator or an
/// Android handset alone that declares one takes the switch too (`gate_mapp2b`'s
/// `switch_lone_*`).
#[test]
fn ios_entry_h8_the_switch_takes_an_ios_handset_alone_and_no_other_instance_alone() {
    let root = TempDir::new().expect("tempdir");
    let emulator = "neutral.emulator";
    let android = "neutral.android";
    let (iphone_id, emulator_id, android_id) = (instance_id(), instance_id(), instance_id());
    let entries = [
        (ALIAS, iphone_id),
        (emulator, emulator_id),
        (android, android_id),
    ]
    .into_iter()
    .map(|(alias, id)| (alias.to_owned(), id, Arc::new(FakeState::default())))
    .collect::<Vec<_>>();
    let provider = FakeProvider::from_entries(entries)
        .with_resolved_for(ALIAS, resolved_handset(ALIAS, iphone_id, bound_ios()))
        .with_resolved_for(
            android,
            resolved_handset(android, android_id, bound(android, "TESTSERIAL0479")),
        );
    let host = RuntimeHost::start(config(&root), Arc::new(provider)).expect("runtime host");
    for (alias, switches) in [(ALIAS, true), (emulator, false), (android, false)] {
        assert_eq!(
            host.switches_before_run_for_test(alias)
                .expect("the predicate"),
            switches,
            "{alias}"
        );
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close runtime host");
}

/// The work order's result 3: the start's preparation of a bound iOS handset whose `acib
/// hid-probe` is refused (`tunnel_failed`, as `acib` prints a refused command) writes the open's
/// failure as its own `runtime.failed` record, `input_backend_open_failed` caused by
/// `input_ios_failed` with `ios_input_problem` `ios_tunnel_failed` and `acib_problem`
/// `tunnel_failed`, beside its `instance_preparation_finished`, whose outcome stays the bare code.
/// No record holds `acib`'s error text, its standard error or the salt.
#[test]
fn ios_entry_h9_a_refused_input_probe_records_why_and_nothing_of_acibs_text() {
    const REFUSED: &[u8] =
        b"{\"command\":\"hid_probe\",\"device\":3,\"problem\":\"tunnel_failed\",\"error\":\"TLS error\"}\n";
    let root = TempDir::new().expect("tempdir");
    let acib = ScriptedAcib::scripted(
        vec![Child::answering(REFUSED.to_vec(), false)],
        Vec::new(),
        Some(Child::answering(
            answer(&picture([10, 20, 30, 40, 50, 60])),
            true,
        )),
    );
    let instance = instance_id();
    let host = host_of(
        &root,
        vec![ios_registration(ALIAS, instance, Arc::clone(&acib))],
    );
    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events");
    let finished = phases(&events)
        .into_iter()
        .find_map(|(event, phase)| match phase {
            RuntimeLifecyclePhase::InstancePreparationFinished {
                stage: RecoveryTriggerStage::StartupPreparation,
                outcome,
                ..
            } if event.links().instance_id() == Some(&instance) => Some(outcome),
            _ => None,
        })
        .expect("the start's preparation");
    let finished = finished.expect("a failed preparation");
    let open_failed = DeviceSelfCheckFailure::InputBackendOpenFailed.code();
    assert_eq!(finished.code().as_str(), open_failed.as_str());
    assert!(finished.causes().is_empty(), "the bare code: {finished:?}");
    let failure = events
        .iter()
        .find_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record))
                if record.outcome().code().as_str() == open_failed.as_str()
                    && event.links().instance_id() == Some(&instance) =>
            {
                Some(record.outcome().clone())
            }
            _ => None,
        })
        .expect("the open's failure is recorded");
    let cause = caused_by(&failure, HostCode::InputIosFailed.as_str())
        .unwrap_or_else(|| panic!("input_ios_failed: {failure:?}"));
    assert_eq!(
        cause.value("ios_input_problem"),
        Some(&json!("ios_tunnel_failed")),
        "{cause:?}"
    );
    assert_eq!(
        cause.value("acib_problem"),
        Some(&json!("tunnel_failed")),
        "{cause:?}"
    );
    for event in &events {
        let payload = serde_json::to_string(event.payload()).expect("a record's payload encodes");
        for secret in ["TLS error", STDERR_MARKER, SALT] {
            assert!(
                !payload.contains(secret),
                "no record holds {secret}: {payload}"
            );
        }
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// Workflow #437 GROUP-PROBE (0.12.136; the coordinator's rulings of 12-05): the start's
/// preparation of a bound iOS handset whose `acib hid-probe` built its tunnel, named no problem and
/// got no answer to the display service's stream status (`stream_status` `no_answer`, status 1)
/// writes the open's failure as h9's does, `input_backend_open_failed` caused by `input_ios_failed`
/// with the cause it had before, `ios_input_problem` `ios_touch_service_failed` and no
/// `acib_problem`, and beside it that part and `acib`'s word for it, `acib_probe_part`
/// `stream_status:no_answer`. Workflow #479 IOS-INPUT (the coordinator's ruling 3 of 12-05): such a
/// probe is asked three times, each ask answering the same, and the open's failure is the last's.
#[test]
fn ios_entry_h12_an_input_probe_with_an_unanswered_part_records_that_part_and_its_word() {
    const UNANSWERED: &[u8] = b"{\"command\":\"hid_probe\",\"device\":3,\"wait_ms\":4000,\"media_support\":{\"outcome\":\"answered\"},\"stream_status\":{\"outcome\":\"no_answer\"},\"hid_surfaces\":{\"outcome\":\"answered\",\"surfaces\":[],\"touchscreen\":true}}\n";
    let root = TempDir::new().expect("tempdir");
    let acib = ScriptedAcib::scripted(
        vec![Child::answering(UNANSWERED.to_vec(), false); 3],
        Vec::new(),
        Some(Child::answering(
            answer(&picture([10, 20, 30, 40, 50, 60])),
            true,
        )),
    );
    let instance = instance_id();
    let host = host_of(
        &root,
        vec![ios_registration(ALIAS, instance, Arc::clone(&acib))],
    );
    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events");
    let open_failed = DeviceSelfCheckFailure::InputBackendOpenFailed.code();
    let failure = events
        .iter()
        .find_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record))
                if record.outcome().code().as_str() == open_failed.as_str()
                    && event.links().instance_id() == Some(&instance) =>
            {
                Some(record.outcome().clone())
            }
            _ => None,
        })
        .expect("the open's failure is recorded");
    let cause = caused_by(&failure, HostCode::InputIosFailed.as_str())
        .unwrap_or_else(|| panic!("input_ios_failed: {failure:?}"));
    assert_eq!(
        (
            cause.value("ios_input_problem"),
            cause.value("acib_problem"),
            cause.value("acib_probe_part"),
        ),
        (
            Some(&json!("ios_touch_service_failed")),
            None,
            Some(&json!("stream_status:no_answer")),
        ),
        "{cause:?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// Whether `outcome` is `code` or names it among its causes, at any depth.
pub(super) fn names_code(outcome: &actingcommand_contract::outcome::Outcome, code: &str) -> bool {
    outcome.code().as_str() == code
        || outcome
            .causes()
            .iter()
            .any(|link| names_code(link.outcome(), code))
}

/// The coordinator's ruling of 12-02 (R24, `contracts/application-lifecycle.md`, "In a run the
/// host starts itself"; `contracts/display-adapter.md` section 8): the switch's startup run, whose
/// package is an application entry, starts the application (its restart, the device's one
/// application command) before it takes any frame, and its arrival wait goes on across the frames
/// of the other orientation the phone shows first (two, upright 9 x 16) to the application's own
/// home: the switch succeeds and the run then runs on its home.
#[test]
fn ios_entry_h10_a_startup_run_waits_across_upright_frames_after_its_start() {
    let lone = Lone::start(Device::Ios, true, None);
    lone.state.turn_after_application(2);
    let reads = lone.front(None);
    let receipt = lone.run(4998);
    completed_run(&receipt);
    assert_eq!(reads.load(Ordering::Acquire), 1, "the switch's one read");
    assert_eq!(
        lone.actions(),
        [ApplicationLifecycleAction::Restart],
        "one application effect, the startup run's restart, before its first frame"
    );
    assert!(
        startup_scheduled(&lone.events()).is_some(),
        "the startup package ran"
    );
    assert_eq!(lone.cooldowns(), 0, "the switch did not fail");
    lone.close();
}

/// The same with every frame after the start upright: the startup run's arrival wait spends its
/// window and ends with its own code (`page_confirmation_failed`), never the frame gate's; the
/// switch fails at `startup_package` with that code, the cause's chain naming no
/// `display_map_unresolved`, and the handset's switch cooldown runs.
#[test]
fn ios_entry_h11_a_window_of_upright_frames_fails_the_switch_with_the_waits_own_code() {
    const PAGE_NOT_CONFIRMED: &str = "page_confirmation_failed";
    let lone = Lone::start(Device::Ios, true, None);
    lone.state.turn_after_application(1_000_000);
    lone.front(None);
    let receipt = lone.run(4999);
    assert_switch_failed(&receipt, PAGE_NOT_CONFIRMED);
    let cause = caused_by(receipt.outcome(), PAGE_NOT_CONFIRMED)
        .unwrap_or_else(|| panic!("the startup run's failure as the cause: {receipt:?}"));
    assert!(
        !names_code(cause, MAP_UNRESOLVED),
        "no cause of the frame gate's: {cause:?}"
    );
    assert_eq!(
        lone.actions(),
        [ApplicationLifecycleAction::Restart],
        "the startup run's restart only"
    );
    assert_eq!(lone.cooldowns(), 1, "the handset's switch cooldown");
    lone.close();
}

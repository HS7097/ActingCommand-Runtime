// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522, since 0.12.205 (`contracts/display-adapter.md` section 15, "A first frame that
//! gives no factor"): a run the policy dispatched whose first frame gives its calibrated instance
//! no factor ends as one that met a page no package knows, and is recovered as one: the ladder's
//! return-home package measures on its own first frame, and where that gives no factor either, the
//! startup package does after the application's restart. Nothing is pressed before a factor is
//! known.
//!
//! The device, the game root and the frames are #522 C3's (`gate_522_c3`): a 128x72 base on frames
//! of 280x112, the two marks drawn only from the frame a test names on. The scheduled run is the
//! ladder fixture's of `instance_workers`: its package leaves `home` for `terminal` by one press
//! and has `home` checked first; the return-home package bound to it is `gate_392_da2a`'s, the same
//! press with no check; the instance's startup package is `gate_522_unmet`'s, which restarts the
//! application and awaits `home`. The Runtime clock is manual: the kernel's waits alone move it.
//! The climb that fails runs on a game root that also declares what a run on its way home does by
//! itself on a screen no page is recognised on (`gate_unknown_screen_s2`'s member and text reader).

use super::gate_373_nav6::operation;
use super::gate_392_da2a::{self as da2a, HOME, TERMINAL};
use super::gate_392_da2b_b::{failed_terminals, manifest};
use super::gate_398_rd1b::{bound, resolved_handset};
use super::gate_522_c3::{self as c3, FRAME, Picture};
use super::gate_522_unmet::{self as unmet, restarting};
use super::gate_unknown_screen_s2 as unknown_screen;
use super::instance_workers::{
    admit_ladder_run, all_events, ladder_finished, ladder_setup_with_packages, rung_outcomes,
    wait_for_ladder_end,
};
use super::*;
use crate::codes::HostCode;
use crate::display_calibration::KEY;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    PolicyFailureRecord, RecoveryLadderOutcome, RecoveryRung, RecoveryRungOutcome, RuntimePayload,
};
use serde_json::{Value, json};

const BASE: (u32, u32) = (128, 72);
/// [`FRAME`] held upright.
const TURNED: (u32, u32) = (FRAME.1, FRAME.0);
const MAP_UNRESOLVED: &str = "display_map_unresolved";
const PAGE_UNKNOWN: &str = "contained_task_page_unknown";
/// The handset's neutral fake serial, distinct from the other test modules'.
const SERIAL: &str = "TESTSERIAL0524";

/// Each finished rung with its result and the code of its outcome.
type Rungs = Vec<(RecoveryRung, RecoveryRungOutcome, Option<String>)>;

/// The scheduled package: from the entry set `{home}`, which the host checks first, to `terminal`.
fn checked() -> Vec<u8> {
    let space = json!({"width": BASE.0, "height": BASE.1});
    let light = |page: &str, expected: [u8; 3]| {
        json!({
            "type": "color", "id": format!("page/{page}"), "expected": expected,
            "region": {"x": 0, "y": 0, "width": 1, "height": 1}
        })
    };
    let page = |page: &str| {
        json!({
            "id": format!("neutral/{page}"), "required": [format!("page/{page}")],
            "optional": [], "forbidden": []
        })
    };
    let files = [
        (
            "control.json",
            json!({
                "schema_version": "Lab-1y.control.v2", "package_id": "neutral.test.checked",
                "execution_mode": "navigable_route", "game": "neutral", "server": "test",
                "resolution": space, "entry_task_id": "task", "capture_interval_ms": 10,
                "step_timeout_ms": 2000, "timeout_ms": 8000, "max_steps": 2
            }),
        ),
        (
            "resources/manifest.json",
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        (
            "resources/operations/task/task.json",
            json!({
                "schema_version": "0.9", "task_id": "task", "game": "neutral",
                "server_scope": ["test"], "coordinate_space": space,
                "entry_page": ["home"], "target_page": "terminal",
                "operations": [operation("go", "home", "terminal")]
            }),
        ),
        (
            "resources/recognition/neutral.test.pack.json",
            json!({
                "schema_version": "0.3", "game": "neutral", "server": "test",
                "coordinate_space": space, "defaults": {"color_max_distance": 0.0},
                "targets": [light("home", HOME), light("terminal", TERMINAL)]
            }),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            json!({"schema_version": "0.3", "pages": [page("home"), page("terminal")]}),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, value) in files {
        zip.start_file(path, options).expect("package entry");
        zip.write_all(&serde_json::to_vec(&value).expect("package JSON"))
            .expect("package content");
    }
    zip.finish().expect("finish package").into_inner()
}

/// C3's game root that declares `unknown_screen` too, its feature package with the target that
/// reads the whole screen (`locate` is of task schema 0.9, whose control is v2): a run on its way
/// home that is handed a frame no page is recognised on reads it and presses the declared places.
fn declaring_the_unknown_screen(temp: &TempDir) -> PathBuf {
    let packages = c3::root(temp);
    let directory = unmet::task_directory(&packages);
    let mut whole = unmet::text("unknown/text", json!({"mode": "full_frame"}));
    whole["locate"] = json!({
        "normalize": "identity_v1", "blocks": "detect", "line_merge": {"gap_factor": 1}
    });
    let mut task = unmet::read_task(&directory);
    task["schema_version"] = json!("0.9");
    task["ocr_targets"] = json!([whole]);
    c3::write_json(&directory.join("task.json"), task);
    let game = packages.join("neutral");
    let control_path = game.join(c3::FEATURES).join("control.json");
    let control = fs::read(&control_path).expect("the feature package's control");
    let mut control: Value = serde_json::from_slice(&control).expect("control JSON");
    control["schema_version"] = json!("Lab-1y.control.v2");
    c3::write_json(&control_path, control);
    c3::write_json(
        &game.join("interrupts.json"),
        json!({
            "schema_version": "actingcommand.interrupts.v1", "game": "neutral",
            "interrupts": [], "unknown_screen": unknown_screen::member()
        }),
    );
    packages
}

/// The admitted scheduled run on a calibrated instance no run has measured.
struct Scheduled {
    _root: TempDir,
    host: RuntimeHost,
    state: Arc<FakeState>,
    /// What reads the text of a screen no page is recognised on.
    reader: Arc<unknown_screen::Reader>,
    context: Box<PolicyRunContext>,
    request: ContainedTaskRequest,
}

impl Scheduled {
    /// [`Self::on_root`] of C3's game root.
    fn new(size: (u32, u32), hidden: usize, startup_ms: u64) -> Self {
        Self::on_root(c3::root, size, hidden, startup_ms)
    }

    /// On the game root `packages` writes, frames of `size` that show `home`, from the scheduled
    /// run's first on the first `hidden` without the marks; the startup package awaits `home` for
    /// `startup_ms`, a frame each 200.
    fn on_root(
        packages: impl FnOnce(&TempDir) -> PathBuf,
        size: (u32, u32),
        hidden: usize,
        startup_ms: u64,
    ) -> Self {
        let root = TempDir::new().expect("tempdir");
        let (config, request) = ladder_setup_with_packages(
            root.path(),
            &checked(),
            &da2a::package_paced(BASE, (10, 2_000, 8_000)),
        );
        let startup = root.path().join("startup.zip");
        fs::write(&startup, restarting(BASE, (200, startup_ms))).expect("the startup package");
        let startup = ContainedTaskRequest::new(startup.to_string_lossy().into_owned())
            .expect("the startup package's request");
        let state = Arc::new(FakeState::default());
        state.physical_task_geometry.store(true, Ordering::Release);
        *state.physical_task_extent.lock().expect("extent") = Some(size);
        let reader = Arc::new(unknown_screen::Reader::default());
        let registered = instance_id();
        let rule = json!({"scale": {"by": "calibrated"}, "anchor_area": "screen"});
        let host = RuntimeHost::start(
            config
                .with_startup_packages(BTreeMap::from([(
                    POLICY_INSTANCE_ALIAS.to_owned(),
                    startup,
                )]))
                .with_runtime_clock(Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0)))
                .with_standard_packs_root(Some(packages(&root)))
                .with_config_manifest(manifest(registered, Some(rule))),
            Arc::new(
                FakeProvider::one(POLICY_INSTANCE_ALIAS, registered, Arc::clone(&state))
                    .with_vision_provider(reader.clone()),
            ),
        )
        .expect("the calibrated instance's host");
        let context = admit_ladder_run(&host, &request);
        let before = state.capture_count.load(Ordering::Acquire);
        *state.pixel_script.lock().expect("script") =
            Some(Arc::new(move |capture: usize, inputs: usize| {
                let picture = if capture.saturating_sub(before) <= hidden {
                    Picture::WithoutMarks
                } else {
                    Picture::Good
                };
                c3::pixels(size.0 as usize, size.1 as usize, picture, inputs == 0)
            }));
        Self {
            _root: root,
            host,
            state,
            reader,
            context,
            request,
        }
    }

    /// Runs the scheduled task, which its first frame ends: a failure at its entry, no page known,
    /// by the refusal of `problem` at `stage`, which its check's end and its terminal name as the
    /// cause (its execution record holds the code alone), and no failure of its rule.
    fn fail_at_entry(&self, problem: &str, stage: &str) {
        let error = self
            .host
            .run_scheduled_contained_task(&self.context, &self.request)
            .expect_err("the scheduled run fails");
        assert!(!error.is_fatal(), "{}", error.code());
        assert_eq!(error.code(), PAGE_UNKNOWN);

        assert_check_closed(&self.entry_facts(), problem, stage);
        let terminals = failed_terminals(&self.host);
        let terminal = terminals
            .first()
            .expect("the scheduled run's failed terminal");
        assert_caused(terminal, problem, stage);

        let failure = self.settled();
        assert_eq!(failure.outcome.code().as_str(), PAGE_UNKNOWN, "{failure:?}");
        assert!(
            crate::policy_control::entry_blocked(&failure),
            "a condition of its instance: {failure:?}"
        );
        assert_eq!(crate::policy_control::pause_cause(&failure), None);
        assert_eq!(
            (failure.consecutive_same_error, failure.escalation_streak),
            (0, 0),
            "nothing counts against its rule: {failure:?}"
        );
    }

    /// The scheduled run's facts of its entry, in order.
    fn entry_facts(&self) -> Vec<TaskSemanticFact> {
        entry_facts(
            &self.host,
            EventQuery {
                run_id: Some(self.context.run_id()),
                ..EventQuery::default()
            },
        )
    }

    /// The failure its settlement recorded.
    fn settled(&self) -> PolicyFailureRecord {
        all_events(&self.host)
            .iter()
            .find_map(|event| match event.payload() {
                EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload))
                    if payload.decision_id() == self.context.decision_id() =>
                {
                    match payload.policy_result() {
                        PolicyExecutionOutcome::Failed { failure } => Some(failure.clone()),
                        _ => None,
                    }
                }
                _ => None,
            })
            .expect("the run's failed execution record")
    }

    /// The ladder's end, once it released its key, and its rungs.
    fn climbed(&self) -> (RecoveryLadderOutcome, Rungs) {
        wait_for_ladder_end(&self.host, POLICY_INSTANCE_ALIAS);
        let events = all_events(&self.host);
        let (_, ended, _) = ladder_finished(&events).expect("the ladder's end");
        (ended, rung_outcomes(&events))
    }

    /// What a person is told of a climb that did not recover the instance.
    fn told(&self) -> Vec<Outcome> {
        all_events(&self.host)
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Runtime(RuntimePayload::Failed(record)) => Some(record.outcome()),
                _ => None,
            })
            .filter(|outcome| outcome.is(HostCode::InstanceEntryBlockedRecoveryFailed))
            .cloned()
            .collect()
    }

    /// The sequences of the stored factor's publications.
    fn measured(&self) -> Vec<u64> {
        all_events(&self.host)
            .iter()
            .filter(|event| match event.payload() {
                EventPayload::Fact(actingcommand_contract::FactPayload::Published(payload)) => {
                    payload.records().any(|record| record.key == KEY)
                }
                _ => false,
            })
            .map(PersistedEvent::sequence)
            .collect()
    }

    /// The sequence of the first record of any input.
    fn first_input(&self) -> Option<u64> {
        all_events(&self.host)
            .iter()
            .find(|event| matches!(event.payload(), EventPayload::Input(_)))
            .map(PersistedEvent::sequence)
    }

    fn application_commands(&self) -> Vec<ApplicationLifecycleAction> {
        self.state
            .application_actions
            .lock()
            .expect("fake application actions")
            .clone()
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close the host");
    }
}

/// The facts of an entry check among the records `query` selects, in order.
fn entry_facts(host: &RuntimeHost, query: EventQuery) -> Vec<TaskSemanticFact> {
    host.query_persisted_events_for_test(query)
        .expect("the run's records")
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Task(TaskPayload::Semantic(payload)) => Some(payload.fact()),
            _ => None,
        })
        .filter(|fact| {
            matches!(
                fact,
                TaskSemanticFact::EntryRecognition { .. }
                    | TaskSemanticFact::EntryRecoveryDecision { .. }
                    | TaskSemanticFact::EntryTargetDisposition { .. }
            )
        })
        .cloned()
        .collect()
}

/// `facts` are those of one check that matched no page, closed with the failure
/// [`assert_caused`] tells.
#[track_caller]
fn assert_check_closed(facts: &[TaskSemanticFact], problem: &str, stage: &str) {
    let [
        TaskSemanticFact::EntryRecognition { matched: false, .. },
        TaskSemanticFact::EntryRecoveryDecision { required: true },
        TaskSemanticFact::EntryTargetDisposition {
            disposition: TaskEntryTargetDisposition::FailClosed,
            outcome: Some(closed),
        },
    ] = facts
    else {
        panic!("one check that matched no page, closed: {facts:#?}");
    };
    assert_caused(closed, problem, stage);
}

/// `outcome` is, or its cause names, the display map's refusal.
fn refusal(outcome: &Outcome) -> Option<&Outcome> {
    std::iter::once(outcome)
        .chain(outcome.causes().iter().map(|link| link.outcome()))
        .find(|outcome| outcome.code().as_str() == MAP_UNRESOLVED)
}

/// `outcome` is no page known, caused by the display map's refusal of `problem` at `stage`.
#[track_caller]
fn assert_caused(outcome: &Outcome, problem: &str, stage: &str) {
    assert_eq!(outcome.code().as_str(), PAGE_UNKNOWN, "{outcome:?}");
    assert_refused(
        refusal(outcome).unwrap_or_else(|| panic!("the refusal as its cause: {outcome:?}")),
        problem,
        stage,
    );
}

#[track_caller]
fn assert_refused(refused: &Outcome, problem: &str, stage: &str) {
    let word = |key: &str| refused.value(key).and_then(Value::as_str);
    assert_eq!(word("display_problem"), Some(problem), "{refused:?}");
    assert_eq!(word("stage"), Some(stage), "{refused:?}");
}

/// The marks are hidden on the scheduled run's first frame alone. The ladder's return-home package
/// finds them on its own first frame: it stores the factor, then presses, and the ladder ends
/// recovered at that rung with no application command.
#[test]
fn self_recover_the_return_home_package_measures_what_the_run_could_not() {
    let run = Scheduled::new(FRAME, 1, 400);
    run.fail_at_entry("calibration_unmatched", "display_calibration");
    let (ended, rungs) = run.climbed();
    assert_eq!(ended, RecoveryLadderOutcome::Recovered);
    assert_eq!(
        rungs,
        [(
            RecoveryRung::ReturnHome,
            RecoveryRungOutcome::Recovered,
            None
        )]
    );
    let measured = run.measured();
    let [stored] = measured.as_slice() else {
        panic!("one factor is stored: {measured:?}");
    };
    let pressed = run.first_input().expect("the return-home package's press");
    assert!(
        *stored < pressed,
        "measured at {stored}, pressed at {pressed}"
    );
    assert!(run.application_commands().is_empty());
    run.close();
}

/// The marks are hidden until the application was restarted and one frame more. The return-home
/// package's run ends on its first frame with the refusal's own code, so the climb goes on at once;
/// the startup package's wait passes over its first frame, measures the second and the ladder ends
/// recovered. Nothing was pressed at all.
#[test]
fn self_recover_the_startup_package_measures_after_the_restart_where_the_way_home_could_not() {
    let run = Scheduled::new(FRAME, 3, 5_000);
    run.fail_at_entry("calibration_unmatched", "display_calibration");
    let (ended, rungs) = run.climbed();
    assert_eq!(ended, RecoveryLadderOutcome::Recovered);
    assert_eq!(
        rungs,
        [
            (
                RecoveryRung::ReturnHome,
                RecoveryRungOutcome::Failed,
                Some(MAP_UNRESOLVED.to_owned())
            ),
            (
                RecoveryRung::ApplicationRestart,
                RecoveryRungOutcome::Recovered,
                None
            ),
        ]
    );
    assert_eq!(run.measured().len(), 1, "one factor is stored");
    assert_eq!(run.first_input(), None, "nothing is pressed");
    assert_eq!(
        run.application_commands().last(),
        Some(&ApplicationLifecycleAction::Restart)
    );
    run.close();
}

/// No frame ever gives a factor: the marks stay hidden, or the screen stays upright. Each rung is
/// tried once and the ladder ends exhausted. Every run on the way says why: the scheduled run as
/// the cause of its page unknown, the return-home package's run by the refusal itself, and the
/// startup package's, whose wait spent its time on such frames, as the cause of the wait's own
/// code, which its rung names. So does the one warning that tells a person the instance is not
/// recovered: its `failure_code` is the page unknown, its cause the scheduled run's whole. Nothing
/// is pressed and no factor is stored, though the game root has both rungs' runs press the places
/// it declares on a screen no page is recognised on: no frame without a factor is handed to that,
/// so no screen's text is read either.
#[test]
fn self_recover_an_exhausted_climb_says_why_at_every_run_and_presses_nothing() {
    for (size, problem, stage) in [
        (FRAME, "calibration_unmatched", "display_calibration"),
        (TURNED, "orientation_mismatch", "display_map_build"),
    ] {
        let run = Scheduled::on_root(declaring_the_unknown_screen, size, usize::MAX, 400);
        run.fail_at_entry(problem, stage);
        let (ended, rungs) = run.climbed();
        assert_eq!(ended, RecoveryLadderOutcome::Exhausted, "{problem}");
        let terminals = failed_terminals(&run.host);
        let [scheduled, home, restart] = terminals.as_slice() else {
            panic!("{problem}: three failed runs, {terminals:#?}");
        };
        assert_caused(scheduled, problem, stage);
        assert_eq!(home.code().as_str(), MAP_UNRESOLVED, "{home:?}");
        assert_refused(home, problem, stage);
        assert_ne!(restart.code().as_str(), MAP_UNRESOLVED, "{restart:?}");
        assert_refused(
            refusal(restart).unwrap_or_else(|| panic!("the wait's cause: {restart:?}")),
            problem,
            stage,
        );
        assert_eq!(
            rungs
                .iter()
                .filter(|(_, result, _)| *result == RecoveryRungOutcome::Failed)
                .map(|(rung, _, code)| (*rung, code.as_deref()))
                .collect::<Vec<_>>(),
            [
                (RecoveryRung::ReturnHome, Some(MAP_UNRESOLVED)),
                (
                    RecoveryRung::ApplicationRestart,
                    Some(restart.code().as_str())
                ),
            ],
            "{problem}"
        );
        let told = run.told();
        let [told] = told.as_slice() else {
            panic!("{problem}: a person is told once, {told:#?}");
        };
        assert_eq!(
            told.value("failure_code"),
            Some(&json!(PAGE_UNKNOWN)),
            "{told:?}"
        );
        assert_eq!(refusal(told), refusal(scheduled), "{problem}: {told:?}");
        assert!(run.measured().is_empty(), "{problem}: no factor is stored");
        assert_eq!(run.first_input(), None, "{problem}: nothing is pressed");
        assert_eq!(run.reader.reads(), 0, "{problem}: no screen's text is read");
        run.close();
    }
}

/// The marks are there from the first frame: the scheduled run measures, checks its entry once as
/// any run does and completes. It is no failure, no ladder follows and no application command, and
/// its factor is stored once.
#[test]
fn self_recover_a_run_whose_first_frame_gives_a_factor_runs_as_before() {
    let run = Scheduled::new(FRAME, 0, 400);
    let receipt = run
        .host
        .run_scheduled_contained_task(&run.context, &run.request)
        .expect("the scheduled run");
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    run.host
        .complete_scheduled_policy_run(&run.context, &receipt)
        .expect("the scheduled run settles");
    let facts = run.entry_facts();
    assert!(
        matches!(
            facts.as_slice(),
            [
                TaskSemanticFact::EntryRecognition { matched: true, .. },
                TaskSemanticFact::EntryRecoveryDecision { required: false },
                TaskSemanticFact::EntryTargetDisposition {
                    disposition: TaskEntryTargetDisposition::Started,
                    ..
                },
                ..
            ]
        ),
        "{facts:#?}"
    );
    assert!(failed_terminals(&run.host).is_empty());
    let events = all_events(&run.host);
    assert!(ladder_finished(&events).is_none() && rung_outcomes(&events).is_empty());
    assert_eq!(run.measured().len(), 1, "one factor is stored");
    assert!(run.application_commands().is_empty());
    run.close();
}

/// `contracts/device-binding.md`, "A portrait frame at the entry", since 0.12.205 on every handset:
/// an Android handset with no rule for its display, its first frame upright for a package that is
/// not and has `home` checked first, ends its run as no page known, caused by the frame gate's
/// refusal, with nothing pressed; the check is recorded as one that matched no page and closed
/// with that failure. `gate_479_ios_entry`'s h6 and h7 have an iOS handset's and an emulator's.
#[test]
fn self_recover_an_upright_first_frame_on_an_android_handset_is_no_page_known() {
    let temp = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    state.observed_open.store(true, Ordering::Release);
    state.physical_task_geometry.store(true, Ordering::Release);
    *state.physical_task_extent.lock().expect("extent") = Some((9, 16));
    let registered = instance_id();
    let provider = FakeProvider::one(da2a::ALIAS, registered, Arc::clone(&state))
        .with_resolved_for(
            da2a::ALIAS,
            resolved_handset(da2a::ALIAS, registered, bound(da2a::ALIAS, SERIAL)),
        );
    let host = RuntimeHost::start(config(&temp), Arc::new(provider)).expect("the handset's host");
    let run = da2a::run(&host, &temp, "upright", &checked());
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Failed,
        "{:?}",
        run.receipt
    );
    assert_caused(
        run.receipt.outcome(),
        "orientation_mismatch",
        "display_map_build",
    );
    assert_check_closed(
        &entry_facts(&host, EventQuery::default()),
        "orientation_mismatch",
        "display_map_build",
    );
    assert_eq!(state.input_count.load(Ordering::Acquire), 0);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

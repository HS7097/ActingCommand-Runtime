// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 FREE-TOUCH (contracts/application-lifecycle.md, "The foreground gate"), the host's
// half, through the host's own request entry on a fake device. An Android handset's touch binds no
// window any more, so the gate reads the window that holds the focus of the default display
// (display 0) once the resumed activity passed, for every input it checks:
// - f1: an Android handset whose application is resumed and whose window holds that focus (under
//   another Android user: only the package is compared): a tap and the back key are sent, the
//   focus read once for each.
// - f2: the application still resumed, another package's window (a dialog's) holding that focus: a
//   tap is denied `application_not_foreground`, its detail naming the display, the focus read and
//   `expected=` the instance's application; nothing sent, no intent, one `command.rejected` and
//   one `runtime.failed` record; the back key is denied the same way; the lease is kept.
// - f3: a system window's word, no focus and no block of the default display are each denied
//   `application_not_foreground`, a focus read that fails `application_foreground_unknown`; nothing
//   sent.
// - f4: an emulator instance reads no focus, however its focus would read (a dialog's window): its
//   tap and its back key are sent, the very actions its backend takes, the focus never asked.
// - f5: with no focus scripted, the fake device answers the resumed application's window holding
//   the focus of the default display, so a handset's tap passes as before (every other handset test
//   leans on it).
// - f6 (fix round 1): a store update package's own run on the handset (STORE-FG-2's package and
//   T9's scene: the listing with the store resumed), its store step's tap expecting the store: with
//   the store's window holding the focus the tap is sent, the focus read once for it, and the run
//   completes; with the game's window holding it the tap is denied `application_not_foreground`,
//   its detail naming the display, the focus read and `expected=` the store; nothing sent, no
//   intent, the run ending on the refusal, not fatally, and a person's lease granted after it.
// - f7 (fix round 1): a third package resumed is denied `application_not_foreground` by the
//   resumed activity, before the focus is read: the focus is never asked.
// The packages are made up, the serial is a neutral fake; nothing sleeps (f6's run waits on the
// system clock as STORE-FG-2's T9 does).

use super::gate_369_s6c::send;
use super::gate_398_rd1b::{bound, resolved_handset};
use super::gate_store_fg2::{ListingText, STORE, allowing, manifest, pixels, store_package};
use super::*;
use actingcommand_contract::{DisplayFocusView, RuntimePayload, WindowFocusKind};
use serde_json::json;

const ALIAS: &str = "neutral.handset.free";
const SERIAL: &str = "TESTSERIAL5159";
/// The instance's assigned application (the handset registration's and the fake's).
const GAME: &str = "neutral.application";
/// A package whose window holds the focus over the resumed application: a dialog's.
const DIALOG: &str = "com.example.dialog";
/// A third package, neither the instance's application nor the dialog's, resumed in front (f7).
const THIRD: &str = "com.example.third";
const NOT_FOREGROUND: &str = "application_not_foreground";
const FOREGROUND_UNKNOWN: &str = "application_foreground_unknown";

/// What one window focus query of the fake device answers.
type FocusAnswer = DeviceResult<Vec<DisplayFocusView>>;

fn application(display_id: u32, package: &str, user: u32) -> DisplayFocusView {
    DisplayFocusView {
        display_id,
        focus: WindowFocusKind::Application,
        package: Some(package.to_owned()),
        window: None,
        user: Some(user),
    }
}

fn system_window(display_id: u32, word: &str) -> DisplayFocusView {
    DisplayFocusView {
        display_id,
        focus: WindowFocusKind::SystemWindow,
        package: None,
        window: Some(word.to_owned()),
        user: Some(0),
    }
}

fn no_focus(display_id: u32) -> DisplayFocusView {
    DisplayFocusView {
        display_id,
        focus: WindowFocusKind::NoFocus,
        package: None,
        window: None,
        user: None,
    }
}

fn back() -> InputAction {
    InputAction::Key {
        key: "back".to_owned(),
    }
}

/// A started host and its one instance's fake device.
struct Fixture {
    _root: TempDir,
    host: RuntimeHost,
    state: Arc<FakeState>,
}

/// A host whose one instance `ALIAS` is an Android handset bound to `SERIAL` (`handset` true) or an
/// emulator, the device reporting the instance's application resumed and `focus` as the window
/// focus (`None`: none scripted).
fn fixture(handset: bool, focus: Option<FocusAnswer>) -> Fixture {
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let id = instance_id();
    let provider = FakeProvider::one(ALIAS, id, Arc::clone(&state));
    let provider = if handset {
        provider.with_resolved_for(ALIAS, resolved_handset(ALIAS, id, bound(ALIAS, SERIAL)))
    } else {
        provider
    };
    let host = RuntimeHost::start(config(&root), Arc::new(provider)).expect("runtime host");
    *state.window_focus.lock().expect("window focus") = focus;
    Fixture {
        _root: root,
        host,
        state,
    }
}

/// A person's lease on `ALIAS`, on `connection`.
fn lease(host: &RuntimeHost, connection: u64) -> LeaseToken {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let granted = send(
        host,
        RuntimeOperation::acquire_lease(ALIAS, ids.mint_holder_id().expect("holder")),
        connection,
    );
    let Some(RuntimeResult::LeaseGranted { token }) = granted.result() else {
        panic!("a lease on {ALIAS}: {granted:?}");
    };
    token.clone()
}

/// `action` under `token` on `connection`, with no frame and no named package.
fn input(
    host: &RuntimeHost,
    token: &LeaseToken,
    action: InputAction,
    connection: u64,
) -> RuntimeReceipt {
    send(
        host,
        RuntimeOperation::Input {
            token: token.clone(),
            action,
            frame: None,
            named_application_id: None,
        },
        connection,
    )
}

impl Fixture {
    /// Every action the device's input backend took, in order.
    fn actions(&self) -> Vec<InputAction> {
        self.state
            .input_actions
            .lock()
            .expect("fake input actions lock")
            .clone()
    }

    /// How many window focus queries of the instance were asked.
    fn focus_reads(&self) -> usize {
        self.state.window_focus_reads.load(Ordering::Acquire)
    }

    /// What reached the device and the ledger so far: the actions taken and the input intents.
    fn reached(&self) -> (Vec<InputAction>, usize) {
        (self.actions(), intents(&self.host))
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close host");
    }
}

fn events(host: &RuntimeHost) -> Vec<PersistedEvent> {
    host.query_persisted_events_for_test(EventQuery::default())
        .expect("the ledger")
}

/// How many input intents the ledger holds.
fn intents(host: &RuntimeHost) -> usize {
    events(host)
        .iter()
        .filter(|event| event.event_type() == EventType::InputIntent)
        .count()
}

fn rejected(host: &RuntimeHost) -> usize {
    events(host)
        .iter()
        .filter(|event| event.event_type() == EventType::CommandRejected)
        .count()
}

/// The native texts of every `runtime.failed` record of `code`, one string per record.
fn refusal_texts(host: &RuntimeHost, code: &str) -> Vec<String> {
    events(host)
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(failed))
                if failed.outcome().code().as_str() == code =>
            {
                Some(outcome_raw_texts(failed.outcome()).join(" | "))
            }
            _ => None,
        })
        .collect()
}

/// `receipt` is denied with `code`, not fatal.
#[track_caller]
fn assert_denied(receipt: &RuntimeReceipt, code: &str) {
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert_eq!(receipt.outcome().code().as_str(), code, "{receipt:?}");
    assert!(
        !receipt.error_projection().expect("the refusal").fatal,
        "{receipt:?}"
    );
}

#[track_caller]
fn assert_completed(receipt: &RuntimeReceipt) {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
}

#[test]
fn free_touch_f1_the_applications_window_in_focus_takes_a_tap_and_a_key() {
    let run = fixture(
        true,
        Some(Ok(vec![
            application(0, GAME, 10),
            system_window(2, "NotificationShade"),
        ])),
    );
    let token = lease(&run.host, 5181);
    let reads = run.focus_reads();
    let taken = run.actions().len();

    assert_completed(&input(
        &run.host,
        &token,
        InputAction::Tap { x: 4, y: 3 },
        5181,
    ));
    assert_eq!(run.focus_reads(), reads + 1, "the tap read the focus once");
    assert_completed(&input(&run.host, &token, back(), 5181));
    assert_eq!(run.focus_reads(), reads + 2, "the key read the focus once");
    let actions = run.actions();
    assert_eq!(actions.len(), taken + 2, "{actions:?}");
    assert!(
        matches!(actions[taken], InputAction::Tap { .. }),
        "{actions:?}"
    );
    assert_eq!(actions[taken + 1], back());
    run.close();
}

#[test]
fn free_touch_f2_another_packages_window_in_focus_is_denied_and_nothing_is_sent() {
    let run = fixture(true, Some(Ok(vec![application(0, DIALOG, 0)])));
    let token = lease(&run.host, 5182);
    let reached = run.reached();
    let rejected_before = rejected(&run.host);

    let receipt = input(&run.host, &token, InputAction::Tap { x: 4, y: 3 }, 5182);
    assert_denied(&receipt, NOT_FOREGROUND);
    let texts = refusal_texts(&run.host, NOT_FOREGROUND);
    let [text] = texts.as_slice() else {
        panic!("one runtime.failed record: {texts:?}");
    };
    for part in [
        "display=0".to_owned(),
        format!("focus={DIALOG}"),
        format!("expected={GAME}"),
    ] {
        assert!(text.contains(&part), "{part} in {text}");
    }
    assert_eq!(
        rejected(&run.host),
        rejected_before + 1,
        "one command.rejected"
    );
    assert_eq!(run.reached(), reached, "nothing sent, no intent");

    let key = input(&run.host, &token, back(), 5182);
    assert_denied(&key, NOT_FOREGROUND);
    assert_eq!(refusal_texts(&run.host, NOT_FOREGROUND).len(), 2);
    assert_eq!(run.reached(), reached, "the key sent nothing either");

    let release = send(&run.host, RuntimeOperation::ReleaseLease { token }, 5182);
    assert_completed(&release);
    run.close();
}

#[test]
fn free_touch_f3_a_system_window_no_focus_or_a_failed_read_is_denied() {
    let run = fixture(true, None);
    let token = lease(&run.host, 5183);
    let reached = run.reached();
    let cases: [(&str, FocusAnswer, &str); 4] = [
        (
            "a system window",
            Ok(vec![system_window(0, "NotificationShade")]),
            NOT_FOREGROUND,
        ),
        ("no focus", Ok(vec![no_focus(0)]), NOT_FOREGROUND),
        (
            "no block of the default display",
            Ok(vec![application(2, GAME, 0)]),
            NOT_FOREGROUND,
        ),
        (
            "a failed read",
            Err(DeviceError::fatal(
                "synthetic window focus query: dumpsys exited with status 1",
            )),
            FOREGROUND_UNKNOWN,
        ),
    ];
    for (case, focus, code) in cases {
        *run.state.window_focus.lock().expect("window focus") = Some(focus);
        let before = refusal_texts(&run.host, code).len();
        let receipt = input(&run.host, &token, InputAction::Tap { x: 4, y: 3 }, 5183);
        assert_denied(&receipt, code);
        let texts = refusal_texts(&run.host, code);
        assert_eq!(texts.len(), before + 1, "{case}: one refusal each");
        assert!(
            texts[before].contains(&format!("expected={GAME}")),
            "{case}: {}",
            texts[before]
        );
    }
    assert_eq!(run.reached(), reached, "nothing sent, no intent");
    run.close();
}

#[test]
fn free_touch_f4_an_emulator_reads_no_focus_and_sends_as_before() {
    let run = fixture(false, Some(Ok(vec![application(0, DIALOG, 0)])));
    let token = lease(&run.host, 5184);
    let reads = run.focus_reads();
    let taken = run.actions().len();

    assert_completed(&input(
        &run.host,
        &token,
        InputAction::Tap { x: 4, y: 3 },
        5184,
    ));
    assert_completed(&input(&run.host, &token, back(), 5184));
    assert_eq!(run.focus_reads(), reads, "the focus is never asked");
    assert_eq!(
        run.actions()[taken..],
        [InputAction::Tap { x: 4, y: 3 }, back()]
    );
    run.close();
}

#[test]
fn free_touch_f5_with_no_focus_scripted_the_resumed_applications_window_holds_it() {
    let run = fixture(true, None);
    let token = lease(&run.host, 5185);
    let reads = run.focus_reads();
    assert_completed(&input(
        &run.host,
        &token,
        InputAction::Tap { x: 4, y: 3 },
        5185,
    ));
    assert_eq!(run.focus_reads(), reads + 1);
    run.close();
}

// ---- A store step's tap (f6), on STORE-FG-2's store update package.

/// The store run's scene, STORE-FG-2's T9 (`gate_store_fg2`): by the run's effects so far (inputs
/// and application commands), the screens the device shows, one per capture, the last repeating,
/// and the package resumed: the listing with the store resumed; after the store tap the store
/// updating, then done; after the game's restart the game's home with the game resumed.
const STORE_SCENE: [(&[&str], &str); 3] = [
    (&["listing"], STORE),
    (&["updating", "done"], STORE),
    (&["home"], GAME),
];

/// Scripts `state`'s device by [`STORE_SCENE`], its effects counted from now on.
fn store_scene(state: &Arc<FakeState>) {
    let before =
        state.input_count.load(Ordering::Acquire) + state.application_count.load(Ordering::Acquire);
    let device = Arc::downgrade(state);
    let shown = std::sync::Mutex::new((usize::MAX, 0_usize));
    *state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(move |_capture: usize, inputs: usize| {
            let applications = device
                .upgrade()
                .map_or(0, |state| state.application_count.load(Ordering::Acquire));
            let effects = (inputs + applications).saturating_sub(before);
            let (screens, _) = STORE_SCENE[effects.min(STORE_SCENE.len() - 1)];
            let mut shown = shown.lock().expect("shown screens");
            if shown.0 != effects {
                *shown = (effects, 0);
            }
            let screen = screens[shown.1.min(screens.len() - 1)];
            shown.1 += 1;
            pixels(screen)
        }));
    *state.foreground_script.lock().expect("foreground script") =
        Some(Arc::new(move |inputs: usize, applications: usize| {
            let effects = (inputs + applications).saturating_sub(before);
            Some(STORE_SCENE[effects.min(STORE_SCENE.len() - 1)].1.to_owned())
        }));
}

/// A host whose one instance `ALIAS` is an Android handset bound to `SERIAL` that reads the store
/// listing's text (STORE-FG-2's `ListingText`), with [`STORE`] allowed and the device-state sampler
/// quiet (an hour), `focus` its window focus, its device scripted by [`store_scene`]; and the path
/// of STORE-FG-2's store update package, written beside it.
fn store_fixture(focus: FocusAnswer) -> (Fixture, PathBuf) {
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    state.observed_open.store(true, Ordering::Release);
    state.physical_task_geometry.store(true, Ordering::Release);
    let id = instance_id();
    let provider = FakeProvider::one(ALIAS, id, Arc::clone(&state))
        .with_resolved_for(ALIAS, resolved_handset(ALIAS, id, bound(ALIAS, SERIAL)))
        .with_vision_provider(Arc::new(ListingText));
    let mut file = allowing(&[STORE]);
    file["device_state"] = json!({"sample_interval_ms": 3_600_000, "fact_ttl_ms": 3_600_000});
    let host = RuntimeHost::start(
        config(&root).with_config_manifest(manifest(&file)),
        Arc::new(provider),
    )
    .expect("runtime host");
    *state.window_focus.lock().expect("window focus") = Some(focus);
    store_scene(&state);
    let package = root.path().join("store-update.zip");
    fs::write(&package, store_package()).expect("write the store package");
    (
        Fixture {
            _root: root,
            host,
            state,
        },
        package,
    )
}

/// The store update package at `package` run on `ALIAS`, on `connection`.
fn run_store(host: &RuntimeHost, package: &Path, connection: u64) -> RuntimeReceipt {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    send(
        host,
        RuntimeOperation::run_contained_task(
            ALIAS,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.display().to_string()).expect("task request"),
        ),
        connection,
    )
}

#[test]
fn free_touch_f6_a_store_steps_tap_needs_the_stores_window_in_focus() {
    // The store's window holds the focus: the store tap is sent, the focus read once for it.
    let (run, package) = store_fixture(Ok(vec![application(0, STORE, 0)]));
    let reads = run.focus_reads();
    let taken = run.actions().len();
    let receipt = run_store(&run.host, &package, 5186);
    assert!(
        matches!(receipt.result(), Some(RuntimeResult::ContainedTaskCompleted {
            task_result: TaskOutcome::Success, final_page: Some(page), ..
        }) if page == "neutral/home"),
        "the store run completes on home: {receipt:?}"
    );
    let actions = run.actions();
    assert!(
        matches!(&actions[taken..], [InputAction::Tap { .. }]),
        "the store tap alone: {actions:?}"
    );
    assert_eq!(
        run.focus_reads(),
        reads + 1,
        "the store tap read the focus once"
    );
    run.close();

    // The game's window holds the focus over the store resumed: the store tap is denied at the
    // focus, its detail naming `expected=` the store; nothing sent, no intent.
    let (run, package) = store_fixture(Ok(vec![application(0, GAME, 0)]));
    let reads = run.focus_reads();
    let reached = run.reached();
    let receipt = run_store(&run.host, &package, 5186);
    assert_ne!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(
        !receipt.error_projection().expect("the run's failure").fatal,
        "{receipt:?}"
    );
    assert_eq!(
        receipt.outcome().code().as_str(),
        NOT_FOREGROUND,
        "{receipt:?}"
    );
    let texts = refusal_texts(&run.host, NOT_FOREGROUND);
    let [text] = texts.as_slice() else {
        panic!("one runtime.failed record: {texts:?}");
    };
    for part in [
        "display=0".to_owned(),
        format!("focus={GAME}"),
        format!("expected={STORE}"),
    ] {
        assert!(text.contains(&part), "{part} in {text}");
    }
    assert_eq!(run.focus_reads(), reads + 1, "the focus read once");
    assert_eq!(run.reached(), reached, "nothing sent, no intent");
    // The refusal took nothing from the instance: the run gave its lease back as it ended.
    let _granted = lease(&run.host, 5186);
    run.close();
}

#[test]
fn free_touch_f7_a_third_package_resumed_is_denied_before_the_focus_is_read() {
    let run = fixture(true, Some(Ok(vec![application(0, GAME, 0)])));
    let token = lease(&run.host, 5187);
    *run.state
        .foreground_script
        .lock()
        .expect("foreground script") = Some(Arc::new(|_inputs: usize, _applications: usize| {
        Some(THIRD.to_owned())
    }));
    let reads = run.focus_reads();
    let reached = run.reached();

    let receipt = input(&run.host, &token, InputAction::Tap { x: 4, y: 3 }, 5187);
    assert_denied(&receipt, NOT_FOREGROUND);
    let texts = refusal_texts(&run.host, NOT_FOREGROUND);
    let [text] = texts.as_slice() else {
        panic!("one runtime.failed record: {texts:?}");
    };
    assert!(text.contains(&format!("foreground={THIRD}")), "{text}");
    assert!(
        !text.contains("display="),
        "the resumed activity's refusal, not the focus's: {text}"
    );
    assert_eq!(run.focus_reads(), reads, "the focus is never read");
    assert_eq!(run.reached(), reached, "nothing sent, no intent");
    run.close();
}

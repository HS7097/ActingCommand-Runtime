// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 NAMED-TAP (`runtime-client` 31, `actingd-config` 56, `ledger` 18;
// contracts/application-lifecycle.md, "The foreground gate"), the host's half, through the host's
// own request entry on a fake device: a client `Input`'s plain tap that names the package of the
// window it is for.
// - t1: with the list at its default (empty), the named tap is denied
//   `application_named_tap_not_allowed` (values `alias`, `application_id`) before the foreground is
//   read: neither the resumed activity nor the window focus asked, nothing sent, no intent, one
//   `command.rejected`; the lease is kept.
// - t2: listed, the instance's application resumed and the named package's window holding the
//   focus of the default display (display 0; another display's focus is passed over), the tap is
//   sent, and its intent records the package and the window's Android user. An ordinary tap after
//   it (Workflow #515 FREE-TOUCH: once the instance's application's window holds that focus again)
//   names none and its intent records none; the input backend took both as plain taps alone, no
//   package handed to it (Workflow #515 FREE-TOUCH).
// - t3: the named package's own activity resumed (an activity's dialog) and its window holding the
//   focus: sent.
// - t4: the instance's application holding the focus (the dialog gone), a system window's word, no
//   focus and no block of the default display are each denied `application_not_foreground`, a
//   focus read that fails `application_foreground_unknown` (fix round 1: one code, one cause), each
//   detail `expected=` the named package; nothing sent.
// - t5: a third package resumed, the named package's window holding the focus: denied
//   `application_not_foreground` at (c), the focus not read; nothing sent.
// - t6: an emulator instance and an iOS handset are denied
//   `application_named_tap_not_android_handset` before anything is read (no foreground, no focus,
//   no `acib` child).
// - t7: a long tap and a swipe that name a package are refused by the request's validation
//   (`invalid_input_named_action`); nothing sent.
// - t8 (fix round 1): the focus read of (d) whose adb child is left unconfirmed fences the instance
//   (one `instance_resources_fenced` record caused by `application_foreground_unknown`, the status
//   naming the fence), the tap is denied with the fence, its `runtime.failed` is
//   `application_foreground_unknown` naming `expected=` the named package; nothing sent. The
//   unconfirmed read is built as `gate_387_d1cg` builds the gate's foreground query's.
// The packages are made up, the serial is a neutral fake; nothing sleeps.

use super::gate_369_s6c::send;
use super::gate_398_rd1b::{bound, resolved_handset};
use super::gate_403::{assert_fence, fence_records, status_fence};
use super::gate_479_f3a::{ScriptedAcib, host_of, ios_registration, prepared};
use super::*;
use actingcommand_contract::codes::RuntimeContractCode;
use actingcommand_contract::{
    DisplayFocusView, InputIntentPayload, InputNamedApplication, RuntimeConfigManifest,
    RuntimePayload, WindowFocusKind,
};
use actingcommand_device::DeviceResourceQuiescence;
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use serde_json::json;

const ALIAS: &str = "neutral.handset";
const IOS_ALIAS: &str = "neutral.iphone";
const SERIAL: &str = "TESTSERIAL5157";
/// The instance's assigned application (the handset registration's and the fake's).
const GAME: &str = "neutral.application";
/// The package a tap names: a dialog's.
const DIALOG: &str = "com.example.dialog";
/// A third package.
const OTHER: &str = "com.example.other";
const NOT_ALLOWED: &str = "application_named_tap_not_allowed";
const NOT_HANDSET: &str = "application_named_tap_not_android_handset";
const NOT_FOREGROUND: &str = "application_not_foreground";
const FOREGROUND_UNKNOWN: &str = "application_foreground_unknown";
const FENCED: &str = "instance_resources_fenced";
/// The Android user of the dialog's window, as the device reports it.
const FOCUS_USER: u32 = 10;

/// What one window focus query of the fake device answers.
type FocusAnswer = DeviceResult<Vec<DisplayFocusView>>;

/// The configuration manifest of a start whose `named_tap` list is `listed`, as actingd
/// assembles it.
fn manifest(listed: &[&str]) -> RuntimeConfigManifest {
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &[],
        &defaults,
        &json!({"named_tap": {"allowed_application_ids": listed}}),
        &|_| None,
    )
    .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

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

/// The dialog's window in front of the default display, the notification shade in front of
/// display 2.
fn dialog_in_focus() -> Vec<DisplayFocusView> {
    vec![
        application(0, DIALOG, FOCUS_USER),
        system_window(2, "NotificationShade"),
    ]
}

/// A started host and its one instance's fake device, whose resumed activity is scripted and its
/// reads counted.
struct Fixture {
    _root: TempDir,
    host: RuntimeHost,
    instance: InstanceId,
    state: Arc<FakeState>,
    resumed_reads: Arc<AtomicUsize>,
}

/// A host whose one instance `ALIAS` is an Android handset bound to `SERIAL` (`handset` true) or an
/// emulator, its `named_tap` list `listed` (`None`: no configuration manifest, the default), the
/// device reporting `resumed` as the resumed activity and `focus` as the window focus.
fn fixture(
    handset: bool,
    listed: Option<&[&str]>,
    resumed: &'static str,
    focus: Vec<DisplayFocusView>,
) -> Fixture {
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let id = instance_id();
    let config = match listed {
        Some(listed) => config(&root).with_config_manifest(manifest(listed)),
        None => config(&root),
    };
    let provider = FakeProvider::one(ALIAS, id, Arc::clone(&state));
    let provider = if handset {
        provider.with_resolved_for(ALIAS, resolved_handset(ALIAS, id, bound(ALIAS, SERIAL)))
    } else {
        provider
    };
    let host = RuntimeHost::start(config, Arc::new(provider)).expect("runtime host");
    let resumed_reads = Arc::new(AtomicUsize::new(0));
    let reads = Arc::clone(&resumed_reads);
    *state.foreground_script.lock().expect("foreground script") =
        Some(Arc::new(move |_inputs: usize, _applications: usize| {
            reads.fetch_add(1, Ordering::AcqRel);
            Some(resumed.to_owned())
        }));
    *state.window_focus.lock().expect("window focus") = Some(Ok(focus));
    Fixture {
        _root: root,
        host,
        instance: id,
        state,
        resumed_reads,
    }
}

/// A person's lease on `alias`, on `connection`.
fn lease(host: &RuntimeHost, alias: &str, connection: u64) -> LeaseToken {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let granted = send(
        host,
        RuntimeOperation::acquire_lease(alias, ids.mint_holder_id().expect("holder")),
        connection,
    );
    let Some(RuntimeResult::LeaseGranted { token }) = granted.result() else {
        panic!("a lease on {alias}: {granted:?}");
    };
    token.clone()
}

/// A plain tap under `token` on `connection`, naming `named` when given.
fn tap(
    host: &RuntimeHost,
    token: &LeaseToken,
    named: Option<&str>,
    connection: u64,
) -> RuntimeReceipt {
    send(
        host,
        RuntimeOperation::Input {
            token: token.clone(),
            action: InputAction::Tap { x: 4, y: 3 },
            frame: None,
            named_application_id: named.map(str::to_owned),
        },
        connection,
    )
}

impl Fixture {
    fn sent(&self) -> usize {
        self.state.input_count.load(Ordering::Acquire)
    }

    /// Workflow #515 FREE-TOUCH: every action the device's input backend took, in order: the
    /// backend is handed the action alone (no package reaches it any more).
    fn actions(&self) -> Vec<InputAction> {
        self.state
            .input_actions
            .lock()
            .expect("fake input actions lock")
            .clone()
    }

    /// What reached the device and the ledger so far: the inputs sent and the input intents.
    fn reached(&self) -> (usize, usize) {
        (self.sent(), intents(&self.host).len())
    }

    /// How many times the resumed activity and the window focus were read.
    fn reads(&self) -> (usize, usize) {
        (
            self.resumed_reads.load(Ordering::Acquire),
            self.state.window_focus_reads.load(Ordering::Acquire),
        )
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

/// Every input intent, in order.
fn intents(host: &RuntimeHost) -> Vec<InputIntentPayload> {
    events(host)
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Input(InputPayload::Intent(intent)) => Some(intent.clone()),
            _ => None,
        })
        .collect()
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

#[test]
fn named_tap_t1_an_unlisted_package_is_denied_before_the_foreground_is_read() {
    let run = fixture(true, None, GAME, dialog_in_focus());
    let token = lease(&run.host, ALIAS, 5161);
    let reads = run.reads();
    let reached = run.reached();
    let rejected_before = rejected(&run.host);

    let receipt = tap(&run.host, &token, Some(DIALOG), 5161);
    assert_denied(&receipt, NOT_ALLOWED);
    assert_eq!(outcome_str(receipt.outcome(), "alias"), Some(ALIAS));
    assert_eq!(
        outcome_str(receipt.outcome(), "application_id"),
        Some(DIALOG)
    );
    assert_eq!(
        run.reads(),
        reads,
        "neither the foreground nor the focus read"
    );
    assert_eq!(run.reached(), reached, "nothing sent, no intent");
    assert_eq!(
        rejected(&run.host),
        rejected_before + 1,
        "one command.rejected"
    );
    assert_eq!(refusal_texts(&run.host, NOT_ALLOWED).len(), 1);

    let release = send(&run.host, RuntimeOperation::ReleaseLease { token }, 5161);
    assert_eq!(
        release.state(),
        RuntimeReceiptState::Completed,
        "the lease was kept: {release:?}"
    );
    run.close();
}

#[test]
fn named_tap_t2_the_named_window_in_focus_takes_the_tap_and_its_intent_names_it() {
    let run = fixture(true, Some(&[DIALOG]), GAME, dialog_in_focus());
    let token = lease(&run.host, ALIAS, 5162);
    let (sent, written) = run.reached();
    let taken = run.actions().len();

    let receipt = tap(&run.host, &token, Some(DIALOG), 5162);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(run.sent(), sent + 1);

    // Workflow #515 FREE-TOUCH: an ordinary tap expects the instance's application, whose window
    // must hold the focus of the default display: the dialog gone.
    *run.state.window_focus.lock().expect("window focus") = Some(Ok(vec![
        application(0, GAME, 0),
        system_window(2, "NotificationShade"),
    ]));
    let ordinary = tap(&run.host, &token, None, 5162);
    assert_eq!(
        ordinary.state(),
        RuntimeReceiptState::Completed,
        "{ordinary:?}"
    );
    assert_eq!(run.sent(), sent + 2);
    // Workflow #515 FREE-TOUCH: the backend took the two plain taps and nothing else.
    let actions = run.actions();
    assert_eq!(actions.len(), taken + 2, "{actions:?}");
    assert!(
        actions[taken..]
            .iter()
            .all(|action| matches!(action, InputAction::Tap { .. })),
        "{actions:?}"
    );

    let intents = intents(&run.host);
    let [named, plain] = &intents[written..] else {
        panic!("two intents: {intents:?}");
    };
    assert_eq!(
        named
            .provenance()
            .and_then(|provenance| provenance.named_application.clone()),
        Some(InputNamedApplication {
            application_id: DIALOG.to_owned(),
            focus_user: Some(FOCUS_USER),
        })
    );
    let plain_provenance = plain.provenance().expect("the plain tap's provenance");
    assert_eq!(plain_provenance.named_application, None);
    let plain_bytes = serde_json::to_string(plain).expect("the plain intent's bytes");
    assert!(!plain_bytes.contains("named_application"), "{plain_bytes}");
    run.close();
}

#[test]
fn named_tap_t3_the_named_packages_own_activity_resumed_takes_the_tap() {
    let run = fixture(
        true,
        Some(&[DIALOG]),
        DIALOG,
        vec![application(0, DIALOG, 0)],
    );
    let token = lease(&run.host, ALIAS, 5163);
    let (sent, _) = run.reached();

    let receipt = tap(&run.host, &token, Some(DIALOG), 5163);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(run.sent(), sent + 1);
    run.close();
}

#[test]
fn named_tap_t4_a_focus_that_is_not_the_named_window_is_denied_naming_what_was_expected() {
    let run = fixture(true, Some(&[DIALOG]), GAME, dialog_in_focus());
    let token = lease(&run.host, ALIAS, 5164);
    let reached = run.reached();
    let cases: [(&str, FocusAnswer, &str); 5] = [
        (
            "the dialog gone",
            Ok(vec![
                application(0, GAME, 0),
                system_window(2, "NotificationShade"),
            ]),
            NOT_FOREGROUND,
        ),
        (
            "a system window",
            Ok(vec![system_window(0, "NotificationShade")]),
            NOT_FOREGROUND,
        ),
        ("no focus", Ok(vec![no_focus(0)]), NOT_FOREGROUND),
        (
            "no block of the default display",
            Ok(vec![application(2, DIALOG, FOCUS_USER)]),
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
        let receipt = tap(&run.host, &token, Some(DIALOG), 5164);
        assert_denied(&receipt, code);
        let texts = refusal_texts(&run.host, code);
        assert_eq!(texts.len(), before + 1, "{case}: one refusal each");
        assert!(
            texts[before].contains(&format!("expected={DIALOG}")),
            "{case}: {}",
            texts[before]
        );
    }
    assert_eq!(run.reached(), reached, "nothing sent, no intent");
    run.close();
}

#[test]
fn named_tap_t5_a_third_package_resumed_is_denied_before_the_focus_is_read() {
    let run = fixture(true, Some(&[DIALOG]), OTHER, dialog_in_focus());
    let token = lease(&run.host, ALIAS, 5165);
    let (_, focus_reads) = run.reads();
    let reached = run.reached();

    let receipt = tap(&run.host, &token, Some(DIALOG), 5165);
    assert_denied(&receipt, NOT_FOREGROUND);
    let texts = refusal_texts(&run.host, NOT_FOREGROUND);
    let [text] = texts.as_slice() else {
        panic!("one refusal: {texts:?}");
    };
    assert!(
        text.contains(&format!("foreground={OTHER}"))
            && text.contains(&format!("expected={DIALOG}")),
        "{text}"
    );
    assert_eq!(run.reads().1, focus_reads, "the focus is not read");
    assert_eq!(run.reached(), reached, "nothing sent, no intent");
    run.close();
}

#[test]
fn named_tap_t6_an_emulator_and_an_ios_handset_are_denied_before_anything_is_read() {
    let run = fixture(false, Some(&[DIALOG]), GAME, dialog_in_focus());
    let token = lease(&run.host, ALIAS, 5166);
    let reads = run.reads();
    let reached = run.reached();
    let rejected_before = rejected(&run.host);
    let receipt = tap(&run.host, &token, Some(DIALOG), 5166);
    assert_denied(&receipt, NOT_HANDSET);
    assert_eq!(outcome_str(receipt.outcome(), "alias"), Some(ALIAS));
    assert_eq!(
        outcome_str(receipt.outcome(), "application_id"),
        Some(DIALOG)
    );
    assert_eq!(run.reads(), reads, "nothing read");
    assert_eq!(run.reached(), reached, "nothing sent, no intent");
    assert_eq!(rejected(&run.host), rejected_before + 1);
    run.close();

    let root = TempDir::new().expect("tempdir");
    let acib = ScriptedAcib::with(prepared());
    let host = host_of(
        &root,
        vec![ios_registration(
            IOS_ALIAS,
            instance_id(),
            Arc::clone(&acib),
        )],
    );
    let token = lease(&host, IOS_ALIAS, 5167);
    let launched = acib.launches();
    let receipt = tap(&host, &token, Some(DIALOG), 5167);
    assert_denied(&receipt, NOT_HANDSET);
    assert_eq!(acib.launches(), launched, "no acib child starts");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

#[test]
fn named_tap_t7_a_long_tap_or_a_swipe_that_names_a_package_is_refused_by_its_validation() {
    let run = fixture(true, Some(&[DIALOG]), GAME, dialog_in_focus());
    let mut client = TestClient::connect(&run.host);
    let (_, token) = client.acquire(ALIAS);
    let reached = run.reached();
    for action in [
        InputAction::LongTap {
            x: 4,
            y: 3,
            duration_ms: 500,
        },
        InputAction::Swipe {
            x1: 1,
            y1: 1,
            x2: 8,
            y2: 4,
            duration_ms: 100,
        },
    ] {
        let valid = client.request(RuntimeOperation::Input {
            token: token.clone(),
            action: InputAction::Tap { x: 4, y: 3 },
            frame: None,
            named_application_id: Some(DIALOG.to_owned()),
        });
        let mut wire = serde_json::to_value(&valid).expect("the request's wire shape");
        wire["operation"]["action"] = serde_json::to_value(&action).expect("the action");
        let refused: RuntimeRequest = serde_json::from_value(wire).expect("the wire shape decodes");
        let receipt = client.send(&refused);
        assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
        assert_eq!(
            receipt.outcome().code().as_str(),
            RuntimeContractCode::InvalidInputNamedAction.as_str(),
            "{action:?}"
        );
    }
    assert_eq!(run.reached(), reached, "nothing sent, no intent");
    drop(client);
    run.close();
}

#[test]
fn named_tap_t8_an_unconfirmed_focus_read_fences_the_instance_and_sends_nothing() {
    let run = fixture(true, Some(&[DIALOG]), GAME, dialog_in_focus());
    let token = lease(&run.host, ALIAS, 5168);
    let reached = run.reached();
    assert_eq!(status_fence(&run.host, ALIAS), None, "no fence before");
    let unconfirmed = DeviceError::fatal("synthetic window focus query left its child unconfirmed")
        .with_resource_summary(DeviceResourceQuiescence::Unconfirmed, 1);
    *run.state.window_focus.lock().expect("window focus") = Some(Err(unconfirmed));

    let receipt = tap(&run.host, &token, Some(DIALOG), 5168);
    assert_denied(&receipt, FENCED);

    let ledger = events(&run.host);
    let fences = fence_records(&ledger);
    let [(record, outcome)] = fences.as_slice() else {
        panic!("one fence record: {fences:#?}");
    };
    assert_eq!(record.links().instance_id(), Some(&run.instance));
    assert_fence(outcome, run.instance, FOREGROUND_UNKNOWN);
    let fence = status_fence(&run.host, ALIAS).expect("the instance is fenced");
    assert_eq!(fence.cause.as_str(), FOREGROUND_UNKNOWN, "{fence:?}");

    let texts = refusal_texts(&run.host, FOREGROUND_UNKNOWN);
    let [text] = texts.as_slice() else {
        panic!("one refusal: {texts:?}");
    };
    assert!(
        text.contains("focus_failed=") && text.contains(&format!("expected={DIALOG}")),
        "{text}"
    );
    assert!(
        refusal_texts(&run.host, NOT_FOREGROUND).is_empty(),
        "one code for the failed read"
    );
    assert_eq!(run.reached(), reached, "nothing sent, no intent");
    run.close();
}

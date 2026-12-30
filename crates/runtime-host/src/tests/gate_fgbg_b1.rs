// SPDX-License-Identifier: AGPL-3.0-only

//! FGBG-1 (`runtime-client` [18, 25]; `contracts/emulator-control.md`, "Where the emulator host
//! runs", "The kept read and the console", "What a move waits for"): the move of the emulator host
//! program that `emulator_host.next_start` asks for is shown to a `Status` that asks it
//! (`with_pending_move`), and nothing acts on it.
//!
//! - t1, t2: on `hostdesk_host` (one application emulator-controlled from its start, its
//!   emulator's instance number 0, `start_emulator` named, the Runtime's manual clock), a `lab`
//!   connection's `Status` that asks: no `pending_move` while the setting is met, the host program
//!   does not run or the read cannot tell; while it runs on another desktop, the application
//!   listed with what holds it, read from the pauses, the key and `start_emulator` as they are now.
//! - t3 to t5: on a provider whose one application is bound by no discovery, the host program on
//!   another desktop than the setting's: a `Status` that does not ask gets no `pending_move` on any
//!   connection, in revision 24's shape; one that asks gets it on every connection, the console's
//!   from the kept read with no read made for it; a poll of the emulator watch reads once and keeps
//!   what it read.

use super::gate_369_s6c::{GATE_WAIT, instance_scope, send};
use super::gate_511_hostdesk1::{bound, status_asked, status_of, status_with_pending_move_of};
use super::gate_511_hostdesk2::{
    answer, configure, hostdesk_host, manifest, on, read, script, side,
};
use super::gate_idle1p::x_state;
use super::instance_workers::wait_until;
use super::*;
use actingcommand_contract::{
    ChannelVia, EmulatorHostHeldBy, EmulatorHostMismatch, EmulatorHostMovePhase,
    EmulatorHostPendingMove, EmulatorHostPlace, EmulatorHostPlacement, EmulatorHostRunning,
    EmulatorHostSide, EmulatorHostStatus, EmulatorHostTarget, EmulatorHostUnreadable,
    RuntimeChannel, SchedulingPauseMode, SchedulingPauseReason, SchedulingPauseScope,
};
use actingcommand_runtime_config::emulator_host::NEXT_START;
use actingcommand_runtime_config::{START_EMULATOR, instance_key};
use actingcommand_scheduler::ClaimKind;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The application `hostdesk_host` registers.
const A: &str = "hostdesk.instance.a";
/// The application of t3 to t5, bound by no discovery.
const PLAIN: &str = "fgbg.instance.plain";
const DEFAULT: &str = "Default";
const BACKGROUND: &str = "background";
/// `emulator_control.watch_interval_ms`'s default.
const WATCH_INTERVAL_MS: u64 = 60_000;

/// `emulator_host` as a reader of `runtime-client` 18 to 24 decodes it: revision 18's members,
/// which revision 24 still has, unknown members refused as that structure refuses them.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EmulatorHostAsRevision24 {
    observed_at_unix_ms: u64,
    placement: EmulatorHostPlacement,
    next_start: EmulatorHostTarget,
    background_desktop: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mismatch: Option<EmulatorHostMismatch>,
}

/// The `emulator_host` of one `Status` that asks `pending_move` on `client`, a `lab` connection.
fn lab_emulator_host(client: &mut TestClient) -> EmulatorHostStatus {
    status_with_pending_move_of(client, EventActor::Lab, EventSource::Lab)
        .emulator_host()
        .cloned()
        .expect("the lab answer carries emulator_host")
}

/// What holds `A` in the `pending_move` of one `Status` that asks it on `client`.
fn held_by(client: &mut TestClient) -> EmulatorHostHeldBy {
    let shown = lab_emulator_host(client);
    let Some(EmulatorHostPendingMove { running, .. }) = shown.pending_move.clone() else {
        panic!("a pending move: {shown:?}");
    };
    let [EmulatorHostRunning { alias, held_by }] = &running[..] else {
        panic!("one running application: {running:?}");
    };
    assert_eq!(alias, A);
    *held_by
}

/// `instance.<instance id>.start_emulator` of `instance`.
fn start_key(instance: InstanceId) -> String {
    let Value::String(id) = serde_json::to_value(instance).expect("instance id encodes") else {
        panic!("an instance id is a string");
    };
    instance_key(&id, START_EMULATOR)
}

/// One pause of `scope` in `pause_mode`, as a client asks for it.
fn pause(
    host: &RuntimeHost,
    scope: SchedulingPauseScope,
    pause_mode: SchedulingPauseMode,
    connection: u64,
) -> RuntimeReceipt {
    send(
        host,
        RuntimeOperation::PauseScheduling {
            scope,
            pause_reason: SchedulingPauseReason::new("fgbg_b1_hold").expect("pause reason"),
            drain_timeout_ms: 1_000,
            pause_mode,
            expires_at_unix_ms: None,
        },
        connection,
    )
}

/// A connection on the `lab` channel that came `via` the UI.
fn bound_via_ui(host: &RuntimeHost) -> TestClient {
    let mut client = TestClient::connect(host);
    let bind = client.request(RuntimeOperation::BindChannel {
        channel: RuntimeChannel::Lab,
        via: Some(ChannelVia::Ui),
        initiator: None,
    });
    let bound = client.send(&bind);
    assert_eq!(bound.state(), RuntimeReceiptState::Completed, "{bound:?}");
    client
}

/// A started host of `PLAIN`, bound by no discovery, on `clock`, whose provider answers `reads`
/// in order and counts them in `count`.
fn plain_host(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
    reads: &FakeEmulatorHostScript,
    count: &Arc<AtomicUsize>,
) -> RuntimeHost {
    RuntimeHost::start(
        config(root).with_runtime_clock(clock.clone()),
        Arc::new(
            FakeProvider::one(PLAIN, instance_id(), Arc::new(FakeState::default()))
                .with_emulator_host_script(Arc::clone(reads), Arc::clone(count)),
        ),
    )
    .expect("runtime host")
}

/// The host program on `background` beside one emulator window there of a number no application
/// is bound to; the setting (the defaults file's) is `foreground`.
fn elsewhere() -> EmulatorHostPlacement {
    read(on(BACKGROUND), vec![side(BACKGROUND, &[3])], false)
}

/// The move `elsewhere` asks for: to `foreground`, no application's emulator, one window
/// unmanaged.
fn elsewhere_move() -> EmulatorHostPendingMove {
    EmulatorHostPendingMove {
        to: EmulatorHostTarget::Foreground,
        running: Vec::new(),
        unmanaged: 1,
        phase: EmulatorHostMovePhase::Waiting,
    }
}

/// An answer's `emulator_host` that did not ask `pending_move`, encoded: revision 18's members
/// alone, decoded by revision 24's shape and encoded again unchanged.
fn assert_revision_24_shape(shown: &EmulatorHostStatus) {
    let encoded = serde_json::to_value(shown).expect("emulator_host encodes");
    assert!(encoded.get("pending_move").is_none(), "{encoded}");
    let as_24: EmulatorHostAsRevision24 =
        serde_json::from_value(encoded.clone()).expect("revision 24's shape decodes it");
    assert_eq!(
        serde_json::to_value(&as_24).expect("revision 24's shape encodes"),
        encoded
    );
}

// t1: a `Status` that asks shows no move while the setting is met (the host program and its
// emulator on `Default`, `foreground`), while the read cannot tell (`host_without_window`, the
// setting `background`), and while the host program does not run (its next start places it).
#[test]
fn fgbg_b1_t1_asked_a_met_setting_or_a_read_that_cannot_tell_carries_no_pending_move() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = script(vec![read(on(DEFAULT), vec![side(DEFAULT, &[0])], false)]);
    let count = Arc::new(AtomicUsize::new(0));
    let host = hostdesk_host(&root, a, &a_state, &clock, &reads, &count, |config| {
        config.with_config_manifest(manifest(a))
    });
    let mut lab = bound(&host, RuntimeChannel::Lab);

    let met = lab_emulator_host(&mut lab);
    assert_eq!(met.next_start, EmulatorHostTarget::Foreground);
    assert_eq!(met.mismatch, None);
    assert_eq!(met.pending_move, None);

    let set = configure(&host, NEXT_START, json!("background"), 7_101);
    assert_eq!(set.state(), RuntimeReceiptState::Completed, "{set:?}");
    answer(
        &reads,
        vec![read(
            EmulatorHostPlace::Unreadable {
                cause: EmulatorHostUnreadable::HostWithoutWindow,
                desktop: None,
                os_error: None,
            },
            Vec::new(),
            false,
        )],
    );
    let unread = lab_emulator_host(&mut lab);
    assert_eq!(unread.next_start, EmulatorHostTarget::Background);
    assert_eq!(unread.mismatch, None);
    assert_eq!(unread.pending_move, None);

    answer(
        &reads,
        vec![read(EmulatorHostPlace::NotRunning, Vec::new(), false)],
    );
    let not_running = lab_emulator_host(&mut lab);
    assert_eq!(not_running.mismatch, None);
    assert_eq!(not_running.pending_move, None);
    drop(lab);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// t2: the setting `background`, the host program on `Default` beside the windows of numbers 0
// (the application's) and 4 and one without a number: the move to `background` a `Status` asks
// lists the application, two windows unmanaged, `waiting`. What holds it is read now, each time:
// nothing (`none`), a client's lease (`operator`), a self-check's claim (`run`), `start_emulator`
// off (`not_autostarted`), its own `quiet_or_lift` pause (`tool`), the global pause beside it
// (`person`).
#[test]
fn fgbg_b1_t2_asked_each_running_application_is_listed_with_what_holds_it() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = script(vec![read(
        on(DEFAULT),
        vec![EmulatorHostSide {
            desktop: DEFAULT.to_owned(),
            instance_indices: vec![0, 4],
            unnumbered: 1,
        }],
        false,
    )]);
    let count = Arc::new(AtomicUsize::new(0));
    let host = hostdesk_host(&root, a, &a_state, &clock, &reads, &count, |config| {
        config.with_config_manifest(manifest(a))
    });
    let set = configure(&host, NEXT_START, json!("background"), 7_201);
    assert_eq!(set.state(), RuntimeReceiptState::Completed, "{set:?}");
    wait_until("nothing holds or waits for A's key", || {
        host.instance_claims_for_test(A).expect("claims") == (None, Vec::new())
    });
    let mut lab = bound(&host, RuntimeChannel::Lab);

    let shown = lab_emulator_host(&mut lab);
    assert_eq!(
        shown.mismatch,
        Some(EmulatorHostMismatch::HostOnOtherDesktop)
    );
    assert_eq!(
        shown.pending_move,
        Some(EmulatorHostPendingMove {
            to: EmulatorHostTarget::Background,
            running: vec![EmulatorHostRunning {
                alias: A.to_owned(),
                held_by: EmulatorHostHeldBy::Free,
            }],
            unmanaged: 2,
            phase: EmulatorHostMovePhase::Waiting,
        })
    );
    let encoded = serde_json::to_value(&shown).expect("emulator_host encodes");
    assert_eq!(
        encoded["pending_move"],
        json!({
            "to": "background",
            "running": [{"alias": A, "held_by": "none"}],
            "unmanaged": 2,
            "phase": "waiting",
        }),
        "{encoded}"
    );

    let holder = IdentifierIssuer::new()
        .expect("issuer")
        .mint_holder_id()
        .expect("holder");
    let leased = send(&host, RuntimeOperation::acquire_lease(A, holder), 7_202);
    let Some(RuntimeResult::LeaseGranted { token }) = leased.result() else {
        panic!("a client's lease of A: {leased:?}");
    };
    let token = token.clone();
    assert_eq!(held_by(&mut lab), EmulatorHostHeldBy::Operator);
    let released = send(&host, RuntimeOperation::ReleaseLease { token }, 7_202);
    assert_eq!(
        released.state(),
        RuntimeReceiptState::Completed,
        "{released:?}"
    );

    // A self-check, which the scheduler classes with the operator's claims, ends by itself.
    let check = host
        .request_host_claim_for_test(A, ClaimKind::SelfCheck)
        .expect("a self-check's claim");
    let token = check
        .wait_for_grant(GATE_WAIT)
        .expect("the grant slot")
        .expect("the claim is granted");
    assert_eq!(held_by(&mut lab), EmulatorHostHeldBy::Run);
    host.release_host_claim_for_test(&check, &token)
        .expect("the claim's lease end");
    wait_until("nothing holds or waits for A's key again", || {
        host.instance_claims_for_test(A).expect("claims") == (None, Vec::new())
    });

    let off = configure(&host, &start_key(a), json!(false), 7_203);
    assert_eq!(off.state(), RuntimeReceiptState::Completed, "{off:?}");
    assert_eq!(held_by(&mut lab), EmulatorHostHeldBy::NotAutostarted);

    let hold = pause(
        &host,
        instance_scope(A),
        SchedulingPauseMode::QuietOrLift,
        7_204,
    );
    assert_eq!(hold.state(), RuntimeReceiptState::Completed, "{hold:?}");
    assert_eq!(held_by(&mut lab), EmulatorHostHeldBy::Tool);

    let global = pause(
        &host,
        SchedulingPauseScope::Global,
        SchedulingPauseMode::Stand,
        7_205,
    );
    assert_eq!(global.state(), RuntimeReceiptState::Completed, "{global:?}");
    assert_eq!(held_by(&mut lab), EmulatorHostHeldBy::Person);
    drop(lab);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// t3: with the host program on another desktop than the setting's, a `Status` that does not ask
// gets no `pending_move` on any connection: a `lab` one (a read made for it) and, from the read it
// kept, a `ui` one and a `lab` one that came `via` the UI (no read made for them, the kept read's
// time). Each `emulator_host` has revision 18's members alone and revision 24's shape decodes and
// encodes it unchanged.
#[test]
fn fgbg_b1_t3_not_asked_no_connection_gets_pending_move_and_revision_24_decodes_it() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = script(vec![elsewhere()]);
    let count = Arc::new(AtomicUsize::new(0));
    let host = plain_host(&root, &clock, &reads, &count);
    let mut ui = bound(&host, RuntimeChannel::Ui);
    let mut via = bound_via_ui(&host);
    let mut lab = bound(&host, RuntimeChannel::Lab);

    let first = status_of(&mut ui, EventActor::Cli, EventSource::Cli);
    assert_eq!(first.emulator_host(), None, "no read kept yet");
    assert_eq!(count.load(Ordering::Acquire), 0, "no read for the console");

    let status = status_of(&mut lab, EventActor::Lab, EventSource::Lab);
    let made = status
        .emulator_host()
        .expect("the lab answer carries emulator_host");
    assert_eq!(count.load(Ordering::Acquire), 1, "one read for the lab");
    assert_eq!(made.observed_at_unix_ms, 1_000);
    assert_eq!(
        made.mismatch,
        Some(EmulatorHostMismatch::HostOnOtherDesktop)
    );
    assert_eq!(made.pending_move, None);
    assert_revision_24_shape(made);

    clock.advance(5_000);
    for (client, actor, source) in [
        (&mut ui, EventActor::Cli, EventSource::Cli),
        (&mut via, EventActor::Lab, EventSource::Lab),
    ] {
        let status = status_of(client, actor, source);
        let shown = status
            .emulator_host()
            .expect("the console is answered the kept read");
        assert_eq!(shown.observed_at_unix_ms, 1_000, "the kept read's time");
        assert_eq!(shown.placement, elsewhere());
        assert_eq!(
            shown.mismatch,
            Some(EmulatorHostMismatch::HostOnOtherDesktop)
        );
        assert_eq!(shown.pending_move, None);
        assert_revision_24_shape(shown);
    }
    assert_eq!(
        count.load(Ordering::Acquire),
        1,
        "no read made for the console"
    );
    drop((ui, via, lab));
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// t4: the same, asked: a `lab` connection's `Status` gets the move from a read made for it; 5 s
// later a `ui` one and a `lab` one that came `via` the UI get it from that kept read (its time),
// no read made for them.
#[test]
fn fgbg_b1_t4_asked_every_connection_gets_pending_move_the_console_from_the_kept_read() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = script(vec![elsewhere()]);
    let count = Arc::new(AtomicUsize::new(0));
    let host = plain_host(&root, &clock, &reads, &count);
    let mut ui = bound(&host, RuntimeChannel::Ui);
    let mut via = bound_via_ui(&host);
    let mut lab = bound(&host, RuntimeChannel::Lab);

    let made = lab_emulator_host(&mut lab);
    assert_eq!(count.load(Ordering::Acquire), 1, "one read for the lab");
    assert_eq!(made.pending_move, Some(elsewhere_move()));

    clock.advance(5_000);
    for (client, actor, source) in [
        (&mut ui, EventActor::Cli, EventSource::Cli),
        (&mut via, EventActor::Lab, EventSource::Lab),
    ] {
        let status = status_with_pending_move_of(client, actor, source);
        let shown = status
            .emulator_host()
            .expect("the console is answered the kept read");
        assert_eq!(shown.observed_at_unix_ms, 1_000, "the kept read's time");
        assert_eq!(shown.pending_move, Some(elsewhere_move()));
        // Asking for deadlines neither enables nor suppresses the pending move.
        for with_move in [false, true] {
            let status = status_asked(
                client,
                actor,
                source,
                RuntimeOperation::status_with_pause_expiry(with_move),
            );
            let shown = status.emulator_host().expect("the same kept read");
            assert_eq!(shown.observed_at_unix_ms, 1_000);
            assert_eq!(shown.pending_move, with_move.then(elsewhere_move));
        }
    }
    assert_eq!(
        count.load(Ordering::Acquire),
        1,
        "no read made for the console"
    );
    drop((ui, via, lab));
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// t5: the emulator watch's first poll (no instance of its own to read) reads where the host
// program runs once and keeps it with the Runtime clock's time; a `ui` connection is then answered
// that read, in revision 24's shape, and nothing more is read.
#[test]
fn fgbg_b1_t5_a_watch_poll_reads_once_and_keeps_the_read_the_console_is_answered() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = script(vec![elsewhere()]);
    let count = Arc::new(AtomicUsize::new(0));
    let host = plain_host(&root, &clock, &reads, &count);
    let mut ui = bound(&host, RuntimeChannel::Ui);

    host.start_emulator_watch().expect("the watch starts");
    clock.advance(WATCH_INTERVAL_MS);
    host.await_emulator_watch_polls_for_test(1, GATE_WAIT)
        .expect("the first poll");
    assert_eq!(count.load(Ordering::Acquire), 1, "one read per poll");

    let status = status_of(&mut ui, EventActor::Cli, EventSource::Cli);
    let shown = status
        .emulator_host()
        .expect("the console is answered the poll's read");
    assert_eq!(shown.observed_at_unix_ms, 1_000 + WATCH_INTERVAL_MS);
    assert_eq!(shown.placement, elsewhere());
    assert_revision_24_shape(shown);
    assert_eq!(
        count.load(Ordering::Acquire),
        1,
        "no read made for the console"
    );
    drop(ui);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

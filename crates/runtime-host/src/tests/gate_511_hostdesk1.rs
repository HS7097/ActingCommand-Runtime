// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #511 HOSTDESK-1 (0.12.114; contracts/emulator-control.md, "Where the emulator host
// runs"; `runtime-client` 18): `Status` carries `emulator_host`, one read of where the emulator
// host program runs, made for the answer, only where the provider has an emulator host to read and
// never on a connection bound to `ui`. Behind a provider without one (the fake's default, as every
// provider but the registry with an emulator bound by discovery) every status is answered as before
// this slice, on every channel; a provider with one is read once per answer on `lab` and `cli` and
// never on `ui`, whose answer stays the one before this slice. HOSTDESK-2 (the same release)
// changed the member's shape in place: the read beside the setting and its mismatch. FGBG-1
// (`runtime-client` [18, 25]): a `ui` connection is still never read for, but is answered the
// Runtime's kept read in revision 18's shape once one was made; a `Status` that does not ask
// `pending_move` gets none, on any channel.

use super::*;
use actingcommand_contract::{
    EmulatorHostMismatch, EmulatorHostPlace, EmulatorHostPlacement, EmulatorHostStatus,
    EmulatorHostTarget, RuntimeChannel, RuntimeControlPlaneStatus,
};

const ALIAS: &str = "node.a";

/// Every member a status could carry before this slice.
const MEMBERS_BEFORE: [&str; 5] = [
    "owner_epoch",
    "instances",
    "source",
    "scheduling_pause",
    "agent_wake",
];

// A connection bound to `channel` by its `BindChannel`.
pub(super) fn bound(host: &RuntimeHost, channel: RuntimeChannel) -> TestClient {
    let mut client = TestClient::connect(host);
    let bind = client.request(RuntimeOperation::BindChannel {
        channel,
        via: None,
        initiator: None,
    });
    let bound = client.send(&bind);
    assert_eq!(bound.state(), RuntimeReceiptState::Completed, "{channel:?}");
    client
}

// One `Status` on `client`'s connection, its envelope `(actor, source)`.
pub(super) fn status_of(
    client: &mut TestClient,
    actor: EventActor,
    source: EventSource,
) -> RuntimeControlPlaneStatus {
    status_asked(client, actor, source, RuntimeOperation::status())
}

// FGBG-1: one `Status` on `client`'s connection that asks `pending_move` too.
pub(super) fn status_with_pending_move_of(
    client: &mut TestClient,
    actor: EventActor,
    source: EventSource,
) -> RuntimeControlPlaneStatus {
    status_asked(
        client,
        actor,
        source,
        RuntimeOperation::status_with_pending_move(),
    )
}

// The answer of `operation`, a `Status`, on `client`'s connection, its envelope `(actor, source)`.
pub(super) fn status_asked(
    client: &mut TestClient,
    actor: EventActor,
    source: EventSource,
    operation: RuntimeOperation,
) -> RuntimeControlPlaneStatus {
    let request = RuntimeRequest::new(
        client.ids.mint_request_id().expect("request id"),
        client.ids.mint_correlation_id().expect("correlation id"),
        None,
        actor,
        source,
        1,
        operation,
    )
    .expect("runtime request");
    let receipt = client.send(&request);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    let Some(RuntimeResult::Status { status }) = receipt.result() else {
        panic!("a status: {receipt:?}");
    };
    status.clone()
}

// The status as a status before this slice: no member but the ones it could carry then, and no
// `emulator_host`.
fn assert_as_before(status: &RuntimeControlPlaneStatus, channel: RuntimeChannel) {
    assert_eq!(status.emulator_host(), None, "{channel:?}");
    let encoded = serde_json::to_value(status).expect("a status encodes");
    let members = encoded.as_object().expect("a status is an object");
    assert!(
        members
            .keys()
            .all(|member| MEMBERS_BEFORE.contains(&member.as_str())),
        "{channel:?}: {encoded}"
    );
}

#[test]
fn hostdesk1_a_backend_without_an_emulator_host_answers_status_as_before_on_every_channel() {
    let root = TempDir::new().expect("tempdir");
    let host = host_with_state(&root, ALIAS, Arc::new(FakeState::default()));
    for (channel, actor, source) in [
        (RuntimeChannel::Lab, EventActor::Lab, EventSource::Lab),
        (RuntimeChannel::Cli, EventActor::Cli, EventSource::Cli),
        (RuntimeChannel::Mcp, EventActor::Cli, EventSource::Cli),
        (RuntimeChannel::Ui, EventActor::Cli, EventSource::Cli),
    ] {
        let mut client = bound(&host, channel);
        let status = status_of(&mut client, actor, source);
        assert_as_before(&status, channel);
        assert_eq!(status.instances().len(), 1, "{channel:?}");
    }
    host.close().expect("close host");
}

// FGBG-1 renamed and adapted it: the `ui` connection's first answer, before any read was kept, is
// as before and reads nothing; its last answer carries the read the `cli` answer kept, in revision
// 18's shape, and still reads nothing.
#[test]
fn hostdesk1_a_lab_connection_reads_where_the_host_runs_and_a_ui_one_reads_nothing() {
    let root = TempDir::new().expect("tempdir");
    let placement = EmulatorHostPlacement {
        host: EmulatorHostPlace::OnDesktop {
            desktop: "background".to_owned(),
        },
        emulators: Vec::new(),
        service_duplicated: false,
        runtime_desktop: Some("Default".to_owned()),
    };
    let reads = Arc::new(AtomicUsize::new(0));
    let host = RuntimeHost::start(
        config(&root),
        Arc::new(
            FakeProvider::one(ALIAS, instance_id(), Arc::new(FakeState::default()))
                .with_emulator_host(placement.clone(), Arc::clone(&reads)),
        ),
    )
    .expect("runtime host");

    let mut ui = bound(&host, RuntimeChannel::Ui);
    let status = status_of(&mut ui, EventActor::Cli, EventSource::Cli);
    assert_as_before(&status, RuntimeChannel::Ui);
    assert_eq!(
        reads.load(Ordering::Acquire),
        0,
        "a ui answer reads nothing"
    );

    let mut lab = bound(&host, RuntimeChannel::Lab);
    let status = status_of(&mut lab, EventActor::Lab, EventSource::Lab);
    let Some(EmulatorHostStatus {
        observed_at_unix_ms,
        placement: read,
        next_start,
        background_desktop,
        mismatch,
        pending_move,
    }) = status.emulator_host().cloned()
    else {
        panic!("the lab answer carries emulator_host: {status:?}");
    };
    assert_eq!(read, placement);
    assert!(observed_at_unix_ms > 0, "{observed_at_unix_ms}");
    // HOSTDESK-2: the defaults file's setting, which the host program on another desktop does
    // not meet.
    assert_eq!(next_start, EmulatorHostTarget::Foreground);
    assert!(!background_desktop.is_empty());
    assert_eq!(mismatch, Some(EmulatorHostMismatch::HostOnOtherDesktop));
    // FGBG-1: not asked, so none, though the setting is not met.
    assert_eq!(pending_move, None);
    assert_eq!(reads.load(Ordering::Acquire), 1, "one read for the answer");
    let encoded = serde_json::to_value(&status).expect("a status encodes");
    assert_eq!(
        encoded["emulator_host"]["placement"],
        serde_json::json!({
            "host": {"kind": "on_desktop", "desktop": "background"},
            "emulators": [],
            "service_duplicated": false,
            "runtime_desktop": "Default",
        }),
        "{encoded}"
    );
    assert_eq!(
        encoded["emulator_host"]["mismatch"],
        serde_json::json!("host_on_other_desktop"),
        "{encoded}"
    );

    let mut cli = bound(&host, RuntimeChannel::Cli);
    let status = status_of(&mut cli, EventActor::Cli, EventSource::Cli);
    assert_eq!(
        status.emulator_host().map(|read| &read.placement),
        Some(&placement)
    );
    assert_eq!(reads.load(Ordering::Acquire), 2, "one read per answer");
    let kept_at = status
        .emulator_host()
        .map(|read| read.observed_at_unix_ms)
        .expect("the cli answer carries emulator_host");

    // FGBG-1: the read the cli answer kept, in revision 18's shape.
    let status = status_of(&mut ui, EventActor::Cli, EventSource::Cli);
    let kept = status
        .emulator_host()
        .expect("the ui answer carries the kept read");
    assert_eq!(kept.placement, placement);
    assert_eq!(kept.observed_at_unix_ms, kept_at);
    assert_eq!(
        kept.mismatch,
        Some(EmulatorHostMismatch::HostOnOtherDesktop)
    );
    assert_eq!(kept.pending_move, None, "not asked");
    assert_eq!(
        reads.load(Ordering::Acquire),
        2,
        "a ui answer reads nothing"
    );
    drop((ui, lab, cli));
    host.close().expect("close host");
}

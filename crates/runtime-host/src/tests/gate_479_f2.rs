// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 F-2 (register §1.482; contracts/device-binding.md, "An iOS handset"; the
// coordinator's rulings 6 and 7 in work order rd-1118/brief-479-f2-ios-handset-config-binding.md):
// an iOS handset is an instance the Runtime knows. Bound, its `runtime.instance_bound` carries the
// private file's key as its fingerprint, as it is, in the record of an Android handset's shape. The
// key is a neutral fake, and no identifier of a phone exists anywhere here.
//
// Workflow #479 IOS-RUN (0.12.116; brief rd-1123/brief-479-ios-input.md): an iOS handset has an
// input, a run's capture, a self-check and a foreground gate now, so it is no longer inert: it is
// prepared at the start, available to policy after its self-check, and its tap, swipe, pause,
// resume and self-check are an ordinary instance's. The tests of this row that pinned its inertness
// (never available, every input refused, not attempted by a start, a self-check refused, a quiet
// pause and a resume that reconnects nothing) left it, their retirements in ci/retired-gates.toml;
// `gate_479_ios_run` pins what replaces them, the refusals that stay (a key, a text, a drill) among
// them. The binding's record stays as F-2 pinned it, and the two helpers other gates share.

use super::gate_369_s6c::send;
use super::gate_398_rd1b::resolved_handset;
use super::*;
use actingcommand_contract::{
    DeviceBoundVia, FactPayload, FencedWrite, FencedWritePurpose, InstanceDeviceKind,
    RuntimeInstanceBindingPayload, RuntimePayload, Sha256Fingerprint, issue_fenced_write,
};

/// The key the private file holds for the phone, made under the installation's own secret.
const KEY: &str = "sha256:4790f2000000000000000000000000000000000000000000000000000000f2a1";
const BOUND_AT_UNIX_MS: u64 = 1_700_000_000_479;

/// An iOS handset bound by [`KEY`].
fn bound_ios() -> HandsetEndpoint {
    HandsetEndpoint::Ios(Some(KeyedHandsetBinding::new(
        Sha256Fingerprint::stored(KEY).expect("a key of the fingerprint's form"),
        BOUND_AT_UNIX_MS,
        DeviceBoundVia::Cli,
    )))
}

/// A business step of a lease on `instance_id`, as the host admits an input with (Workflow #479
/// IOS-APP: and an application command, in `gate_479_ios_app`).
#[cfg(test)]
pub(super) fn business_step(instance_id: InstanceId) -> Arc<FencedWrite> {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    Arc::new(issue_fenced_write(
        LeaseToken::new(
            *ids.mint_owner_epoch().expect("owner epoch").transport(),
            *ids.mint_lease_id().expect("lease").transport(),
            instance_id,
            *ids.mint_holder_id().expect("holder").transport(),
            100,
        )
        .expect("a lease token"),
        1,
        std::num::NonZeroU64::new(1).expect("step"),
        FencedWritePurpose::Business,
    ))
}

/// Every `runtime.instance_bound` of `instance_alias` in `events`.
fn bindings_of<'a>(
    events: &'a [PersistedEvent],
    instance_alias: &str,
) -> Vec<&'a RuntimeInstanceBindingPayload> {
    events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::InstanceBound(binding))
                if binding.instance_alias() == instance_alias =>
            {
                Some(binding)
            }
            _ => None,
        })
        .collect()
}

/// Ruling 6: a bound iOS handset's `runtime.instance_bound` names no ADB host or port and records
/// its device with the stored key as its fingerprint, as it is (no fingerprint is made of it), the
/// time and the channel; its device member has exactly the members of an Android handset's.
#[test]
fn f2_a_bound_ios_handsets_binding_records_its_stored_key_as_its_fingerprint() {
    let root = TempDir::new().expect("tempdir");
    let instance_id = instance_id();
    let host = RuntimeHost::start(
        config(&root),
        Arc::new(
            FakeProvider::one(
                POLICY_INSTANCE_ALIAS,
                instance_id,
                Arc::new(FakeState::default()),
            )
            .with_resolved_for(
                POLICY_INSTANCE_ALIAS,
                resolved_handset(POLICY_INSTANCE_ALIAS, instance_id, bound_ios()),
            ),
        ),
    )
    .expect("runtime host");
    let read = send(&host, RuntimeOperation::status_with_handset_bindings(), 479);
    let Some(RuntimeResult::Status { status }) = read.result() else {
        panic!("status with handset bindings");
    };
    let [row] = status.handset_bindings().expect("asked for bindings") else {
        panic!("one iOS handset");
    };
    assert_eq!(row.instance_id, instance_id);
    assert_eq!(row.instance_alias, POLICY_INSTANCE_ALIAS);
    assert_eq!(row.system, actingcommand_contract::DeviceSystem::Ios);
    assert_eq!(row.device_key.as_deref(), Some(KEY));
    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events");
    host.close().expect("close host");

    let [binding] = bindings_of(&events, POLICY_INSTANCE_ALIAS)[..] else {
        panic!("one instance binding");
    };
    assert_eq!((binding.adb_host(), binding.adb_port()), (None, None));
    assert!(binding.serial_configured());
    let device = binding.device().expect("the handset's device");
    assert_eq!(device.kind(), InstanceDeviceKind::Handset);
    assert_eq!(
        device.fingerprint().map(Sha256Fingerprint::as_str),
        Some(KEY)
    );
    assert_eq!(device.bound_at_unix_ms(), Some(BOUND_AT_UNIX_MS));
    assert_eq!(device.bound_via(), Some(DeviceBoundVia::Cli));
    // Ruling 7, by construction: the record's device carries these members and no other.
    let members = serde_json::to_value(device)
        .expect("the device's JSON")
        .as_object()
        .expect("an object")
        .keys()
        .cloned()
        .collect::<BTreeSet<_>>();
    assert_eq!(
        members,
        BTreeSet::from([
            "kind".to_owned(),
            "fingerprint".to_owned(),
            "bound_at_unix_ms".to_owned(),
            "bound_via".to_owned(),
        ])
    );
}

/// Every `session.instance.available` publication of `instance_alias` in `events`, in ledger
/// order: its value (`None` when not a boolean) and its source snapshot.
pub(super) fn availabilities(
    events: &[PersistedEvent],
    instance_alias: &str,
) -> Vec<(Option<bool>, String)> {
    events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Fact(FactPayload::Published(payload)) => Some(payload.record()),
            _ => None,
        })
        .filter(|record| {
            record.key == crate::fact_store::POLICY_INSTANCE_AVAILABLE_KEY
                && record.scope
                    == FactScope::Instance {
                        instance_id: instance_alias.to_owned(),
                    }
        })
        .map(|record| {
            let value = match &record.content {
                FactContent::Inline {
                    value: ContractFactValue::Boolean(value),
                } => Some(*value),
                _ => None,
            };
            (value, record.source_snapshot_id.clone())
        })
        .collect()
}

// SPDX-License-Identifier: AGPL-3.0-only

// FACT-PREFIX (`runtime-client` 27; contracts/runtime-fact-store.md, "Read operation";
// contracts/install-cli.md, "Formal stop, start and the hold"): the installer reads the Runtime's
// configuration facts by the keys it reads (`runtime::CONFIG_FACT_PREFIXES`) when the root's live
// Runtime manifest declares `runtime-client` 27 or later, and whole otherwise. On the fake host of
// `fixture.rs`, its fake Runtime and its fake clock, the Runtime's whole store passes one frame
// (`FakeRuntime::whole_over_frame`): a whole read is refused `runtime_fact_snapshot_too_large_for_frame`
// as the Runtime refuses it, a read by prefixes answers.
// - `fact_prefix_i1_a_stop_reads_by_prefixes_past_the_frame_and_keeps_its_s0_instructions`: the
//   live build declares [18, 27]: `stop --hold` reads by prefixes, every read of the operation so,
//   pauses, closes and records the instruction in effect in its S0, as before the store grew.
// - `fact_prefix_i2_a_stop_against_a_runtime_below_27_reads_whole_and_is_refused_as_before`: the
//   live build declares [18, 26]: the read is whole, refused past the frame, and the stop is
//   refused `runtime_stop_failed` before anything is paused, the Runtime still running.
// - `fact_prefix_i3_the_prefixes_answer_what_the_whole_read_answers`: `config_seen` of the records
//   the prefixes keep is `config_seen` of every record, and a record of another key is passed over.
// Every id is neutral; no game is named.

use super::fixture::{BuildSpec, C1, FakeHost, code, live_root, run, word};
use super::runtime::{CONFIG_FACT_PREFIXES, config_seen};
use actingcommand_contract::{
    FactScalar, FactValue, IdentifierIssuer, OriginModule, RuntimeFactRecord, RuntimeFactScope,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The instruction in effect the S0 of a stop records.
const INSTRUCTION: (&str, &str) = ("scheduling.example_key", "1");

fn text<'a>(answer: &'a super::Answer, key: &str) -> Option<&'a str> {
    answer.outcome.value(key).and_then(Value::as_str)
}

/// A root whose live build declares `runtime-client` [18, `max`] in both its manifests, adopted.
fn adopted(base: &Path, max: u64, host: &FakeHost) -> PathBuf {
    let mut build = BuildSpec::new(C1);
    build.runtime.speaks["runtime-client"] = json!([18, max]);
    build.tools.speaks["runtime-client"] = json!([18, max]);
    let root = live_root(base, "fact-prefix", &build);
    let adopt = run(host, &["adopt", "--root", word(&root)]);
    assert_eq!(code(&adopt), "install_command_done", "{adopt:?}");
    root
}

/// Boots the fake Runtime of `host` with one instance registered, the instruction in effect and
/// a store whose whole image passes one frame.
fn boot(host: &FakeHost) {
    host.runtime.boot(&["node.a"]);
    *host.runtime.instructions.borrow_mut() =
        vec![(INSTRUCTION.0.to_owned(), INSTRUCTION.1.to_owned())];
    host.runtime.whole_over_frame.set(true);
}

fn journal_of(root: &Path, operation_id: &str) -> Value {
    serde_json::from_slice(
        &fs::read(
            root.join("install")
                .join("operations")
                .join(format!("{operation_id}.json")),
        )
        .expect("the journal"),
    )
    .expect("journal JSON")
}

#[test]
fn fact_prefix_i1_a_stop_reads_by_prefixes_past_the_frame_and_keeps_its_s0_instructions() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = adopted(temp.path(), 27, &host);
    boot(&host);

    let stopped = run(
        &host,
        &["stop", "--root", word(&root), "--hold", "deploy-fp1"],
    );
    assert_eq!(code(&stopped), "install_command_done", "{stopped:?}");
    assert_eq!(text(&stopped, "operation"), Some("install_stop"));
    let reads = host.runtime.config_reads.borrow().clone();
    assert!(
        !reads.is_empty() && reads.iter().all(|by_prefixes| *by_prefixes),
        "every configuration read by prefixes: {reads:?}"
    );
    assert_eq!(
        *host.runtime.calls.borrow(),
        ["pause node.a deploy-fp1", "shutdown"],
        "the hold and the close"
    );
    assert!(!host.runtime.running.get(), "the Runtime closed");
    let operation_id = text(&stopped, "install_operation_id")
        .unwrap_or_else(|| panic!("an operation id: {stopped:?}"));
    let journal = journal_of(&root, operation_id);
    assert_eq!(
        journal["s0"]["instructions"],
        json!([{"config_key": INSTRUCTION.0, "value_json": INSTRUCTION.1}]),
        "{journal}"
    );
}

#[test]
fn fact_prefix_i2_a_stop_against_a_runtime_below_27_reads_whole_and_is_refused_as_before() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = adopted(temp.path(), 26, &host);
    boot(&host);

    let refused = run(
        &host,
        &["stop", "--root", word(&root), "--hold", "deploy-fp2"],
    );
    assert_eq!(code(&refused), "install_command_refused", "{refused:?}");
    assert_eq!(text(&refused, "operation"), Some("install_stop"));
    assert_eq!(
        text(&refused, "install_refusal"),
        Some("runtime_stop_failed"),
        "{refused:?}"
    );
    assert_eq!(
        *host.runtime.config_reads.borrow(),
        [false],
        "one whole read"
    );
    assert!(
        host.runtime.calls.borrow().is_empty(),
        "nothing paused, nothing closed"
    );
    assert!(host.runtime.running.get(), "the Runtime still runs");
}

fn record(scope: RuntimeFactScope, key: &str, value: FactValue) -> RuntimeFactRecord {
    RuntimeFactRecord {
        scope,
        key: key.to_owned(),
        value,
        observed_at_unix_ms: 1,
        source: OriginModule::Policy,
        ttl_ms: None,
    }
}

fn rows(pairs: &[(&str, &str)]) -> FactValue {
    FactValue::RecordList(vec![
        pairs
            .iter()
            .map(|(member, text)| ((*member).to_owned(), FactScalar::String((*text).to_owned())))
            .collect::<BTreeMap<_, _>>(),
    ])
}

#[test]
fn fact_prefix_i3_the_prefixes_answer_what_the_whole_read_answers() {
    let instance = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport();
    let every = vec![
        record(
            RuntimeFactScope::Runtime,
            "config.parameters.scheduling",
            rows(&[("key", INSTRUCTION.0), ("source", "instruction")]),
        ),
        record(
            RuntimeFactScope::Runtime,
            "config.selection",
            rows(&[("config_sha256", "sha256:0")]),
        ),
        record(
            RuntimeFactScope::Runtime,
            "config.start",
            rows(&[("owner_epoch", "epoch-0")]),
        ),
        record(
            RuntimeFactScope::Runtime,
            "config.subsystems",
            rows(&[("subsystem", "scheduling")]),
        ),
        record(
            RuntimeFactScope::Runtime,
            "host.config_overrides",
            rows(&[("config_key", INSTRUCTION.0), ("value_json", INSTRUCTION.1)]),
        ),
        record(
            RuntimeFactScope::Runtime,
            "host.scheduling_pause",
            rows(&[("scope", "instance"), ("instance_alias", "node.a")]),
        ),
        record(
            RuntimeFactScope::Runtime,
            "host.agent_wake",
            rows(&[("wake_id", "w1")]),
        ),
        record(
            RuntimeFactScope::Instance {
                instance_id: instance,
            },
            "device.link",
            FactValue::String("online".to_owned()),
        ),
        record(
            RuntimeFactScope::Instance {
                instance_id: instance,
            },
            "backend.selfcheck.input.status",
            FactValue::String("passed".to_owned()),
        ),
    ];
    let kept = every
        .iter()
        .filter(|record| {
            CONFIG_FACT_PREFIXES
                .iter()
                .any(|prefix| record.key.starts_with(prefix))
        })
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(
        kept.iter()
            .map(|record| record.key.as_str())
            .collect::<Vec<_>>(),
        [
            "config.parameters.scheduling",
            "config.selection",
            "config.start",
            "host.config_overrides",
            "host.scheduling_pause",
            "device.link",
        ],
        "the keys `config_seen` reads, and no other"
    );
    let whole = config_seen(&every).expect("the whole read's configuration");
    assert_eq!(
        config_seen(&kept).expect("the kept records' configuration"),
        whole
    );
    assert_eq!(
        whole.instructions,
        [(INSTRUCTION.0.to_owned(), INSTRUCTION.1.to_owned())]
    );
    assert_eq!(whole.links.len(), 1, "the instance's link");
    assert!(whole.paused.is_some_and(|paused| paused.contains("node.a")));
}

// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.205 (`contracts/agent-wake.md`, "What went wrong, by kind"): the kinds of what went wrong
// and of the Runtime's own start, over a real ledger with a fake clock, a fixed local zone and a fake
// transport. Each kind wakes once for one matter, with its word and its code, however often the matter
// is recorded, and again for the next; with no section, and with one that names none of them, nothing
// is recorded, written or sent. A wake a guard holds takes no other matter of its burst with it, and a
// matter of a device is one wake for its applications. The records go through the append path the
// Runtime's own writers use, in the shapes they commit; the start, the disk gate and the instances
// without an emulator are the Runtime's own. No worker thread runs: each test runs the worker's
// iteration itself, so nothing here sleeps or reads a wall clock. The names are made up.

use super::gate_513_hot2::{MIB, Volumes, pair};
use super::gate_agt_2::{delivering, rows, section, step};
use super::instance_workers::all_events;
use super::*;
use crate::agent_wake::rows::WakeRow;
use crate::codes::{ApplicationSwitchStep, HostCode, IdleCode, PersonRequiredCode, RealtimeCode};
use crate::failure_identity::identifier_text;
use crate::host::WakeRecordForTest;
use actingcommand_agent_forward::{AgentForward, FakeForward, fake_registry_text};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{CodeStr, Outcome, Record};
use actingcommand_contract::{
    AgentDeliveryState, AgentWakeStatus, OWNER_JOURNAL_SCHEMA, OwnerResourceDisposition,
    RuntimeConfigManifest,
};
use actingcommand_execution_kernel::StandbyProblem;
use actingcommand_ledger::owner_journal::RuntimeOwnerRecord;
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use serde_json::{Value, json};

const NOW: u64 = 1_793_000_000_000;
const MINUTE_MS: u64 = 60_000;
const CHANNEL: &str = "总览";
const A: &str = POLICY_INSTANCE_ALIAS;
const B: &str = POLICY_INSTANCE_ALIAS_B;
/// Two builds of the Runtime.
const BUILD: &str = "1111111111111111111111111111111111111111";
const NEXT_BUILD: &str = "2222222222222222222222222222222222222222";
/// The code an entry is refused with when no emulator has its number.
const NO_EMULATOR: &str = "instance_discovery_no_match";
/// The code of a failed run a rule lists.
const RUN_CODE: &str = "capture_backend_operation_failed";

// A rule of `kind` for the instances `instances`, with no cool-down.
fn rule(id: &str, kind: &str, instances: Value) -> Value {
    json!({
        "id": id, "on": {"kinds": [kind]}, "instances": instances, "to": CHANNEL,
        "cooldown_ms": 0, "daily_cap": 24,
    })
}

// `rule` with a cool-down and a day cap of its own.
fn guarded(mut rule: Value, cooldown_ms: u64, daily_cap: u64) -> Value {
    rule["cooldown_ms"] = json!(cooldown_ms);
    rule["daily_cap"] = json!(daily_cap);
    rule
}

// The configuration with the section, if any, and the recovery ladder off, so that no ladder of the
// host's own starts beside the records the tests commit.
fn manifest(agent_wake: Option<Value>) -> RuntimeConfigManifest {
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut file = json!({"recovery_ladder": {"enabled": false}});
    if let Some(agent_wake) = agent_wake {
        file["agent_wake"] = agent_wake;
    }
    let mut parameters = render_parameters(&mechanism_rows(), &[], &defaults, &file, &|_| None)
        .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// One state root with the instances A and B, started again and again.
struct Bed {
    root: TempDir,
    clock: Arc<ManualRuntimeClock>,
    ids: [InstanceId; 2],
}

impl Bed {
    fn new() -> Self {
        let root = TempDir::new().expect("tempdir");
        let folder = root.path().join("agent-forward");
        fs::create_dir_all(&folder).expect("the registry's folder");
        fs::write(folder.join("channels.json"), fake_registry_text(&[CHANNEL]))
            .expect("the registry");
        Self {
            root,
            clock: Arc::new(ManualRuntimeClock::new(NOW, 0)),
            ids: [instance_id(), instance_id()],
        }
    }

    /// The configuration of a start of the build `build` with the section `agent_wake`.
    fn config(
        &self,
        agent_wake: Option<Value>,
        forward: Arc<dyn AgentForward>,
        build: Option<&str>,
    ) -> RuntimeHostConfig {
        let config = config(&self.root)
            .with_runtime_clock(self.clock.clone())
            .with_policy_inputs(PolicyInputSnapshot::new(
                pending_policy_facts(),
                pending_policy_resources(),
            ))
            .with_capacity_thresholds(pair(4, 8))
            .with_performance_ticks_held_for_test()
            .with_config_manifest(manifest(agent_wake))
            .with_agent_forward_for_test(forward);
        match build {
            Some(build) => config.with_runtime_commit(build),
            None => config,
        }
    }

    /// `config` with A and B on one device.
    fn on_one_device(&self, config: RuntimeHostConfig) -> RuntimeHostConfig {
        let [a, b] = self.ids;
        let device = a.min(b);
        config
            .with_device_keys(BTreeMap::from([(a, device), (b, device)]))
            .with_device_group_names(BTreeMap::from([
                (A.to_owned(), "device.one".to_owned()),
                (B.to_owned(), "device.one".to_owned()),
            ]))
    }

    fn provider(&self) -> FakeProvider {
        FakeProvider::from_entries(
            [(A, self.ids[0]), (B, self.ids[1])]
                .map(|(alias, id)| (alias.to_owned(), id, Arc::new(FakeState::default()))),
        )
    }

    /// A start of the build `build` with the section `agent_wake`, its local zone UTC.
    fn start(
        &self,
        agent_wake: Option<Value>,
        forward: Arc<dyn AgentForward>,
        build: Option<&str>,
    ) -> RuntimeHost {
        let config = self.config(agent_wake, forward, build);
        self.started(config, self.provider())
    }

    fn started(&self, config: RuntimeHostConfig, provider: FakeProvider) -> RuntimeHost {
        let host = RuntimeHost::start(config, Arc::new(provider)).expect("runtime host");
        host.agent_wake_set_local_offset_for_test(0)
            .expect("the local zone");
        host
    }

    /// The owner journal as a Runtime that died leaves it: its last record is active.
    fn leave_an_owner_that_died(&self) {
        let record = RuntimeOwnerRecord {
            schema_version: OWNER_JOURNAL_SCHEMA.to_owned(),
            revision: 1,
            owner_epoch: *IdentifierIssuer::new()
                .expect("identifier issuer")
                .mint_owner_epoch()
                .expect("owner epoch")
                .transport(),
            pid: 4_242,
            started_at_unix_ms: NOW - MINUTE_MS,
            active: true,
            active_instances: Vec::new(),
            closed_at_unix_ms: None,
            resource_disposition: Some(OwnerResourceDisposition::None),
            closed_by: None,
        };
        let mut line = serde_json::to_vec(&record).expect("owner record JSON");
        line.push(b'\n');
        fs::write(self.root.path().join("owner.lock"), line).expect("write the owner journal");
    }

    fn body(&self, row: &WakeRow) -> Value {
        let file = row.body_file.as_deref().expect("the body's name");
        let text =
            fs::read_to_string(self.root.path().join("agent-wakes").join(file)).expect("the body");
        serde_json::from_str(&text).expect("the body is JSON")
    }
}

fn append(host: &RuntimeHost, record: WakeRecordForTest) -> PersistedEvent {
    host.agent_wake_append_for_test(A, record)
        .expect("the record is committed")
}

fn status(host: &RuntimeHost) -> Option<AgentWakeStatus> {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let receipt = host
        .process_request_for_test(
            &runtime_request(&ids, RuntimeOperation::status()),
            ConnectionId::new(1).expect("connection"),
        )
        .expect("a receipt");
    let Some(RuntimeResult::Status { status }) = receipt.result() else {
        panic!("a status: {receipt:?}");
    };
    status.agent_wake().cloned()
}

// The Runtime's facts of the wakes: the rows and the build it noted.
fn wake_facts(host: &RuntimeHost) -> Vec<(String, ContractFactValue)> {
    host.runtime_fact_snapshot()
        .expect("the Runtime's facts")
        .records
        .into_iter()
        .filter(|record| record.key.starts_with("host.agent_wake"))
        .map(|record| (record.key, record.value))
        .collect()
}

fn row_code(row: &WakeRow) -> Option<&str> {
    row.code.as_ref().map(CodeStr::as_str)
}

// ---- The records, each with the values its writer gives it.

fn standby_set_aside(attempts: u32) -> Outcome {
    Outcome::new(IdleCode::StandbySetAside)
        .alias(A)
        .package_id("neutral.standby")
        .standby_problem(StandbyProblem::RunFailed)
        .attempts(attempts)
        .next_eligible_unix_ms(NOW + 10 * MINUTE_MS)
}

fn rest_here_set_aside(attempts: u32) -> Outcome {
    Outcome::new(IdleCode::RestHereSetAside)
        .alias(A)
        .attempts(attempts)
        .remaining_count(2_u32)
        .next_eligible_unix_ms(NOW + 10 * MINUTE_MS)
}

fn unresumed() -> Outcome {
    Outcome::new(RealtimeCode::HandOverUnresumed)
        .alias(A)
        .due_at_unix_ms(NOW + 20 * MINUTE_MS)
}

fn handed_over_at_deadline() -> Outcome {
    Outcome::new(RealtimeCode::HandOverAtDeadline)
        .pause_reason("neutral.hold")
        .due_at_unix_ms(NOW)
}

fn named(code: HostCode, instance_id: InstanceId) -> Outcome {
    Outcome::new(code).instance_id(identifier_text(&instance_id))
}

// What waits for a person once it lasted its limit.
fn lasted(outcome: Outcome) -> Outcome {
    outcome.elapsed_ms(40 * MINUTE_MS).limit_ms(30 * MINUTE_MS)
}

fn unavailable(instance_id: InstanceId) -> Outcome {
    lasted(named(
        HostCode::InstanceUnavailableAwaitingPerson,
        instance_id,
    ))
    .attempts(4_u32)
}

fn of_a_task(code: HostCode, instance_id: InstanceId) -> Outcome {
    lasted(named(code, instance_id))
        .task_id("neutral.task")
        .decision_id("decision-neutral")
        .observed_at_unix_ms(NOW)
}

fn gate_closed() -> Outcome {
    Outcome::new(HostCode::CapacityGateClosed).limit_bytes(4 * MIB)
}

/// One matter: the record that begins it, what is recorded while it lasts, and the records after which
/// the next one of its kind has begun.
struct Matter {
    kind: &'static str,
    word: &'static str,
    code: &'static str,
    of_instance: bool,
    begins: WakeRecordForTest,
    lasts: Vec<WakeRecordForTest>,
    anew: Vec<WakeRecordForTest>,
}

/// A matter that is recorded once, so that its next record is the next matter.
fn recorded_once(
    (kind, word): (&'static str, &'static str),
    code: &'static str,
    of_instance: bool,
    record: WakeRecordForTest,
) -> Matter {
    Matter {
        kind,
        word,
        code,
        of_instance,
        begins: record.clone(),
        lasts: Vec::new(),
        anew: vec![record],
    }
}

fn matters(instance_id: InstanceId) -> Vec<Matter> {
    use WakeRecordForTest::{FailedOfNoInstance, Observed, RunSucceeded, RuntimeFailed, StopAsked};
    let waits = ("awaiting_person", "等人处理");
    let not_back = || Observed(Outcome::new(IdleCode::RestHereNotBack).alias(A));
    vec![
        Matter {
            kind: "standby_set_aside",
            word: "待机搁置",
            code: IdleCode::StandbySetAside.as_str(),
            of_instance: true,
            begins: Observed(standby_set_aside(1)),
            lasts: vec![
                Observed(standby_set_aside(2)),
                Observed(standby_set_aside(3)),
            ],
            anew: vec![Observed(standby_set_aside(1))],
        },
        // A run that succeeded had the member in front. The row after it begins with a screen found
        // dark, which has no record here: its first record is the second failure.
        Matter {
            kind: "rest_here_failed",
            word: "设备未挪",
            code: IdleCode::RestHereSetAside.as_str(),
            of_instance: true,
            begins: Observed(rest_here_set_aside(1)),
            lasts: vec![
                Observed(rest_here_set_aside(2)),
                Observed(rest_here_set_aside(3)),
            ],
            anew: vec![RunSucceeded, Observed(rest_here_set_aside(2))],
        },
        Matter {
            kind: "application_not_back",
            word: "应用未回",
            code: IdleCode::RestHereNotBack.as_str(),
            of_instance: true,
            begins: not_back(),
            lasts: vec![not_back(), not_back()],
            anew: vec![StopAsked, not_back()],
        },
        // Handed over by a request, then another takeover's deadline; one whose battle ran is none.
        Matter {
            kind: "takeover_unresumed",
            word: "代打未续",
            code: RealtimeCode::HandOverUnresumed.as_str(),
            of_instance: true,
            begins: Observed(unresumed()),
            lasts: vec![Observed(handed_over_at_deadline())],
            anew: vec![Observed(handed_over_at_deadline().caused_by(unresumed()))],
        },
        recorded_once(
            ("switch_failing", "切换失败"),
            HostCode::InstanceSwitchFailingAwaitingPerson.as_str(),
            true,
            RuntimeFailed(
                lasted(named(
                    HostCode::InstanceSwitchFailingAwaitingPerson,
                    instance_id,
                ))
                .count(3_u32)
                .application_switch_step(ApplicationSwitchStep::StartupPackage)
                .failure_code(SharedCode::CaptureBackendOperationFailed),
            ),
        ),
        recorded_once(
            waits,
            HostCode::InstanceUnavailableAwaitingPerson.as_str(),
            true,
            RuntimeFailed(unavailable(instance_id)),
        ),
        recorded_once(
            waits,
            HostCode::InstanceEntryBlockedAwaitingPerson.as_str(),
            true,
            RuntimeFailed(of_a_task(
                HostCode::InstanceEntryBlockedAwaitingPerson,
                instance_id,
            )),
        ),
        recorded_once(
            waits,
            HostCode::InstanceEntryTaskFailingAwaitingPerson.as_str(),
            true,
            RuntimeFailed(
                of_a_task(
                    HostCode::InstanceEntryTaskFailingAwaitingPerson,
                    instance_id,
                )
                .count(3_u32),
            ),
        ),
        recorded_once(
            waits,
            HostCode::PolicyEvaluationAwaitingPerson.as_str(),
            false,
            FailedOfNoInstance(
                Outcome::new(HostCode::PolicyEvaluationAwaitingPerson)
                    .count(3_u32)
                    .limit_count(3_u32)
                    .retry_after_ms(MINUTE_MS),
            ),
        ),
        recorded_once(
            ("disk_gate_closed", "磁盘停派"),
            HostCode::CapacityGateClosed.as_str(),
            false,
            FailedOfNoInstance(gate_closed()),
        ),
        // Another emulator found under the instance's number while the Runtime runs.
        recorded_once(
            ("emulator_withheld", "缺模拟器"),
            HostCode::EmulatorNameMismatch.as_str(),
            true,
            RuntimeFailed(
                Outcome::new(HostCode::EmulatorNameMismatch)
                    .alias(A)
                    .instance_index(7_u16)
                    .instance_name("neutral emulator")
                    .instances([Record::new()
                        .instance_index(7_u16)
                        .instance_name("another emulator")]),
            ),
        ),
    ]
}

#[test]
fn each_matter_wakes_once_with_its_word_and_code_and_the_next_one_again() {
    let bed = Bed::new();
    let matters = matters(bed.ids[0]);
    let kinds = matters
        .iter()
        .map(|matter| matter.kind)
        .collect::<BTreeSet<_>>();
    // Every rule covers another instance only where the matter is the Runtime's own.
    let rules = kinds
        .into_iter()
        .map(|kind| {
            let instances = if kind == "disk_gate_closed" {
                json!([B])
            } else {
                json!([A])
            };
            rule(kind, kind, instances)
        })
        .collect::<Vec<_>>();
    let forward = delivering(2 * matters.len());
    let host = bed.start(Some(section(json!(rules))), forward.clone(), None);
    for matter in matters {
        let case = (matter.kind, matter.code);
        let before = rows(&host).len();
        let begun = append(&host, matter.begins);
        step(&host);
        let kept = rows(&host);
        assert_eq!(kept.len(), before + 1, "{case:?}");
        let row = &kept[before];
        let alias = matter.of_instance.then_some(A);
        assert_eq!(row.kind, matter.kind, "{case:?}");
        assert_eq!(row.rule.as_deref(), Some(matter.kind), "{case:?}");
        assert_eq!(row_code(row), Some(matter.code), "{case:?}");
        assert_eq!(row.instance_alias.as_deref(), alias, "{case:?}");
        assert_eq!(row.state, AgentDeliveryState::Delivered, "{case:?}");
        let sends = forward.sends();
        let text = &sends[before].message.text;
        let begins = match alias {
            Some(alias) => format!("ActingCommand to {CHANNEL}\n{} {alias} 正文 ", matter.word),
            None => format!("ActingCommand to {CHANNEL}\n{} 正文 ", matter.word),
        };
        assert!(text.starts_with(&begins), "{case:?}: {text}");
        let body = bed.body(row);
        assert_eq!(body["kind"], json!(matter.kind), "{case:?}");
        assert_eq!(body["trigger"]["code"], json!(matter.code), "{case:?}");
        assert_eq!(
            body["trigger"]["event_id"],
            json!(identifier_text(begun.event_id())),
            "{case:?}"
        );
        assert_eq!(
            body["next_reads"],
            match alias {
                Some(alias) => json!([{"tool": "ac_events", "args": {
                    "instance": alias, "after_sequence": begun.sequence() - 1, "limit": 32,
                }}]),
                None => json!([{"tool": "ac_events", "args": {
                    "after_sequence": begun.sequence() - 1, "limit": 32,
                }}]),
            },
            "{case:?}"
        );
        // While it lasts nothing more is sent, and nothing was held back either.
        for record in matter.lasts {
            bed.clock.advance(10 * MINUTE_MS);
            append(&host, record);
            step(&host);
            assert_eq!(rows(&host).len(), before + 1, "{case:?}");
        }
        // The next matter of the kind wakes again.
        bed.clock.advance(MINUTE_MS);
        for record in matter.anew {
            append(&host, record);
        }
        step(&host);
        let kept = rows(&host);
        assert_eq!(kept.len(), before + 2, "{case:?}");
        assert_eq!(row_code(&kept[before + 1]), Some(matter.code), "{case:?}");
        bed.clock.advance(1_000);
    }
    let status = status(&host).expect("the member");
    assert_eq!(status.suppressed_today, 0);
    assert_eq!(status.failed_today, 0);
    assert!(host.fatal_error().expect("health").is_none());
}

#[test]
fn nothing_is_recorded_written_or_sent_until_a_rule_names_a_kind() {
    // No section, which is how a Runtime comes; and one whose rule names a kind of before.
    let fence = json!([rule("fence", "instance_fenced", json!("*"))]);
    for agent_wake in [None, Some(section(fence))] {
        let configured = agent_wake.is_some();
        let bed = Bed::new();
        bed.leave_an_owner_that_died();
        let forward = delivering(1);
        // A start after a crash, and the next one with another build.
        let host = bed.start(agent_wake.clone(), forward.clone(), Some(BUILD));
        step(&host);
        host.close().expect("close");
        let host = bed.start(agent_wake, forward.clone(), Some(NEXT_BUILD));
        step(&host);
        for matter in matters(bed.ids[0]) {
            let records = [matter.begins].into_iter().chain(matter.lasts);
            for record in records.chain(matter.anew) {
                append(&host, record);
            }
            step(&host);
            bed.clock.advance(1_000);
        }
        assert!(forward.sends().is_empty(), "configured: {configured}");
        assert_eq!(wake_facts(&host), Vec::new(), "configured: {configured}");
        // The ledger of both starts has no word of a wake either: none sent, held back or failed.
        let said = all_events(&host)
            .iter()
            .filter_map(|event| event.payload().outcome())
            .filter(|outcome| outcome.code().as_str().starts_with("agent_"))
            .count();
        assert_eq!(said, 0, "configured: {configured}");
        assert!(
            !bed.root.path().join("agent-wakes").exists(),
            "configured: {configured}"
        );
        let status = status(&host);
        assert_eq!(status.is_some(), configured);
        if let Some(status) = status {
            assert_eq!(status.suppressed_today, 0, "none was a candidate of a rule");
            assert_eq!(status.last_wake_at_unix_ms, None);
        }
        assert!(host.fatal_error().expect("health").is_none());
    }
}

// The one wake of a start: its word, and what its body says of the start's own record.
#[track_caller]
fn assert_start_wake(bed: &Bed, forward: &FakeForward, row: &WakeRow, code: HostCode, event: &str) {
    assert_eq!(row.kind, "runtime_started");
    assert_eq!(row_code(row), Some(code.as_str()));
    assert_eq!(row.instance_alias, None);
    let sends = forward.sends();
    let text = &sends.last().expect("a message").message.text;
    let begins = format!("ActingCommand to {CHANNEL}\n重新启动 正文 ");
    assert!(text.starts_with(&begins), "{text}");
    let body = bed.body(row);
    assert_eq!(body["trigger"]["code"], json!(code.as_str()));
    assert_eq!(body["trigger"]["event_type"], json!(event));
}

#[test]
fn a_start_wakes_after_a_crash_and_with_another_build_and_not_otherwise() {
    let noted = |build: &str| {
        (
            "host.agent_wake_build".to_owned(),
            ContractFactValue::String(build.to_owned()),
        )
    };
    // The rule covers one instance: the Runtime's start is no instance's, and is its all the same.
    let rules = json!([rule("up", "runtime_started", json!([B]))]);
    let bed = Bed::new();
    bed.leave_an_owner_that_died();
    let forward = delivering(2);
    let host = bed.start(Some(section(rules.clone())), forward.clone(), Some(BUILD));
    step(&host);
    step(&host);
    let kept = rows(&host);
    assert_eq!(kept.len(), 1, "one start, one wake");
    let crashed = HostCode::RuntimeStartedAfterCrash;
    assert_start_wake(&bed, &forward, &kept[0], crashed, "runtime.takeover");
    assert!(wake_facts(&host).contains(&noted(BUILD)));
    host.close().expect("close");

    // Closed and started again as it was: nothing. Then with another build: one wake; and that build
    // again: nothing more.
    for (build, wakes) in [(BUILD, 1), (NEXT_BUILD, 2), (NEXT_BUILD, 2)] {
        bed.clock.advance(MINUTE_MS);
        let host = bed.start(Some(section(rules.clone())), forward.clone(), Some(build));
        step(&host);
        let kept = rows(&host);
        assert_eq!(kept.len(), wakes, "{build}");
        if wakes == 2 {
            let updated = HostCode::RuntimeStartedAfterUpdate;
            assert_start_wake(&bed, &forward, &kept[1], updated, "runtime.started");
        }
        assert!(wake_facts(&host).contains(&noted(build)));
        host.close().expect("close");
    }

    // The first start that looks has no build to compare with: it notes its own and wakes no one; one
    // that does not know its build says nothing and leaves what was noted.
    let bed = Bed::new();
    let forward = delivering(1);
    for build in [Some(BUILD), None] {
        let host = bed.start(Some(section(rules.clone())), forward.clone(), build);
        step(&host);
        assert_eq!(rows(&host), Vec::new(), "{build:?}");
        assert_eq!(wake_facts(&host), [noted(BUILD)], "{build:?}");
        host.close().expect("close");
        bed.clock.advance(MINUTE_MS);
    }
    assert!(forward.sends().is_empty());
}

#[test]
fn the_disk_gate_wakes_as_it_closes_and_not_while_it_stays_closed() {
    let bed = Bed::new();
    let rules = json!([rule("disk", "disk_gate_closed", json!("*"))]);
    let host = bed.start(Some(section(rules)), delivering(2), None);
    let free = Arc::new(AtomicU64::new(16 * MIB));
    host.replace_capacity_sampler_for_test(Box::new(Volumes(Arc::clone(&free))))
        .expect("the volumes' free space");
    // The gate closes below 4 MiB: open, closed, closed still, open again, closed again.
    for (free_mib, wakes) in [(16, 0), (1, 1), (2, 1), (16, 1), (1, 2)] {
        free.store(free_mib * MIB, Ordering::Release);
        bed.clock.advance(MINUTE_MS);
        let now = bed.clock.sample().expect("the clock").unix_ms;
        host.sample_performance_for_test(now)
            .expect("the performance tick");
        step(&host);
        assert_eq!(rows(&host).len(), wakes, "{free_mib} MiB free");
    }
}

#[test]
fn a_page_for_a_person_wakes_once_for_as_long_as_the_instance_waits() {
    let bed = Bed::new();
    let rules = json!([rule("person", "awaiting_person", json!([A]))]);
    let host = bed.start(Some(section(rules)), delivering(2), None);
    let wait = |page: &str, source: &str| {
        bed.clock.advance(1_000);
        host.record_person_required_for_test(A, page, source)
            .expect("the instance's wait");
    };
    let ended_on_the_page = || {
        WakeRecordForTest::RunFailed(Outcome::new(PersonRequiredCode::RunEnded).page_id("notice"))
    };
    wait("notice", "person_required:test:first");
    append(&host, ended_on_the_page());
    step(&host);
    let kept = rows(&host);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].kind, "awaiting_person");
    assert_eq!(
        row_code(&kept[0]),
        Some(PersonRequiredCode::RunEnded.as_str())
    );
    // Another run meets the page while the instance still waits.
    append(&host, ended_on_the_page());
    step(&host);
    assert_eq!(rows(&host).len(), 1);
    // A person dealt with it, and the instance waits again.
    wait("", "person_required:test:dealt_with");
    wait("notice", "person_required:test:again");
    append(&host, ended_on_the_page());
    step(&host);
    assert_eq!(rows(&host).len(), 2);
}

#[test]
fn a_held_wake_takes_no_other_matter_of_its_burst_with_it() {
    let failed =
        || WakeRecordForTest::RunFailed(Outcome::new(SharedCode::CaptureBackendOperationFailed));
    let set_aside = || WakeRecordForTest::Observed(standby_set_aside(1));
    let suppressed = |host: &RuntimeHost| status(host).expect("the member").suppressed_today;
    // What holds the second wake of a rule: its cool-down, or its day cap.
    for (cooldown_ms, daily_cap) in [(30 * MINUTE_MS, 24), (0, 1)] {
        let case = (cooldown_ms, daily_cap);
        let mut runs = guarded(
            rule("runs", "run_failed", json!([A])),
            cooldown_ms,
            daily_cap,
        );
        runs["on"]["codes"] = json!([RUN_CODE]);
        let idle = guarded(
            rule("idle", "standby_set_aside", json!([A])),
            cooldown_ms,
            daily_cap,
        );
        let bed = Bed::new();
        let forward = delivering(2);
        let host = bed.start(Some(section(json!([runs, idle]))), forward.clone(), None);
        append(&host, failed());
        step(&host);
        assert_eq!(rows(&host).len(), 1, "{case:?}");
        assert_eq!(suppressed(&host), 0, "{case:?}");
        // The standby package's run fails with the same code and the package is set aside: one burst,
        // whose stronger wake is held. The weaker one, which has no second record, goes out.
        bed.clock.advance(MINUTE_MS);
        let held = append(&host, failed());
        let begun = append(&host, set_aside());
        step(&host);
        let kept = rows(&host);
        assert_eq!(kept.len(), 2, "{case:?}");
        assert_eq!(kept[1].kind, "standby_set_aside", "{case:?}");
        let body = bed.body(&kept[1]);
        assert_eq!(
            body["trigger"]["event_id"],
            json!(identifier_text(begun.event_id())),
            "{case:?}"
        );
        assert_eq!(
            body["related"],
            json!([{
                "kind": "run_failed",
                "event_id": identifier_text(held.event_id()),
                "code": RUN_CODE,
            }]),
            "{case:?}"
        );
        assert_eq!(suppressed(&host), 1, "{case:?}");
        // Both held: nothing goes out, and both are counted.
        bed.clock.advance(MINUTE_MS);
        append(&host, failed());
        append(&host, set_aside());
        step(&host);
        assert_eq!(rows(&host).len(), 2, "{case:?}");
        assert_eq!(forward.sends().len(), 2, "{case:?}");
        assert_eq!(suppressed(&host), 3, "{case:?}");
        assert!(host.fatal_error().expect("health").is_none());
    }
}

#[test]
fn a_start_held_back_takes_no_closed_disk_gate_with_it() {
    let rules = json!([
        guarded(
            rule("up", "runtime_started", json!("*")),
            30 * MINUTE_MS,
            24
        ),
        guarded(
            rule("disk", "disk_gate_closed", json!("*")),
            30 * MINUTE_MS,
            24
        ),
    ]);
    let bed = Bed::new();
    let forward = delivering(2);
    // The first start notes its build; the next one, another build, wakes.
    for (build, wakes) in [(BUILD, 0), (NEXT_BUILD, 1)] {
        let host = bed.start(Some(section(rules.clone())), forward.clone(), Some(build));
        step(&host);
        assert_eq!(rows(&host).len(), wakes, "{build}");
        host.close().expect("close");
        bed.clock.advance(MINUTE_MS);
    }
    // Within its cool-down the build before is back, and the disk gate closes before the worker's first
    // iteration: both are the Runtime's own and one burst.
    let host = bed.start(Some(section(rules)), forward.clone(), Some(BUILD));
    let free = Arc::new(AtomicU64::new(16 * MIB));
    host.replace_capacity_sampler_for_test(Box::new(Volumes(Arc::clone(&free))))
        .expect("the volumes' free space");
    free.store(MIB, Ordering::Release);
    bed.clock.advance(MINUTE_MS);
    let now = bed.clock.sample().expect("the clock").unix_ms;
    host.sample_performance_for_test(now)
        .expect("the performance tick");
    step(&host);
    let kept = rows(&host);
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[1].kind, "disk_gate_closed");
    assert_eq!(forward.sends().len(), 2);
    let body = bed.body(&kept[1]);
    let related = body["related"].as_array().expect("the related ones");
    assert_eq!(related.len(), 1, "{related:?}");
    assert_eq!(related[0]["kind"], json!("runtime_started"));
    assert_eq!(
        related[0]["code"],
        json!(HostCode::RuntimeStartedAfterUpdate.as_str())
    );
    assert_eq!(status(&host).expect("the member").suppressed_today, 1);
}

#[test]
fn a_device_unavailable_to_several_applications_is_one_wake() {
    let rules = json!([rule("person", "awaiting_person", json!("*"))]);
    let device = HostCode::InstanceUnavailableAwaitingPerson;
    let entry = HostCode::InstanceEntryBlockedAwaitingPerson;
    // Whether A and B are one device, what waits for a person under each of them, and how many wakes
    // that makes: a device is one matter, an application's blocked entry is its own.
    for (one_device, code, wakes) in [(true, device, 1), (false, device, 2), (true, entry, 2)] {
        let case = (one_device, code);
        let bed = Bed::new();
        let forward = delivering(2);
        let config = bed.config(Some(section(rules.clone())), forward.clone(), None);
        let config = if one_device {
            bed.on_one_device(config)
        } else {
            config
        };
        let host = bed.started(config, bed.provider());
        let [first, second] = [(A, bed.ids[0]), (B, bed.ids[1])].map(|(alias, id)| {
            let outcome = if code == device {
                unavailable(id)
            } else {
                of_a_task(code, id)
            };
            let recorded = host
                .agent_wake_append_for_test(alias, WakeRecordForTest::RuntimeFailed(outcome))
                .expect("the record is committed");
            identifier_text(recorded.event_id())
        });
        // An iteration sends one message to a channel at most.
        step(&host);
        step(&host);
        let kept = rows(&host);
        assert_eq!(kept.len(), wakes, "{case:?}");
        assert_eq!(forward.sends().len(), wakes, "{case:?}");
        for row in &kept {
            assert_eq!(row.kind, "awaiting_person", "{case:?}");
            assert_eq!(row_code(row), Some(code.as_str()), "{case:?}");
            let related = if wakes == 1 {
                assert_eq!(row.instance_alias.as_deref(), Some(A), "{case:?}");
                assert_eq!(row.trigger_event_id.as_ref(), Some(&first), "{case:?}");
                json!([{"kind": "awaiting_person", "event_id": second, "code": code.as_str()}])
            } else {
                json!([])
            };
            assert_eq!(bed.body(row)["related"], related, "{case:?}");
        }
    }
}

#[test]
fn an_emulator_withheld_from_several_applications_is_one_wake() {
    let every = json!([rule("gone", "emulator_withheld", json!("*"))]);
    let apart = json!([
        rule("gone-a", "emulator_withheld", json!([A])),
        rule("gone-b", "emulator_withheld", json!([B])),
    ]);
    // Whether A and B are one device, the rules, and how many wakes the start makes: one emulator is
    // one matter, unless no rule covers both of its applications.
    for (one_device, rules, wakes) in [(true, &every, 1), (false, &every, 2), (true, &apart, 2)] {
        let case = (one_device, rules.to_string());
        let bed = Bed::new();
        let [a, b] = bed.ids;
        let forward = delivering(2);
        let config = bed.config(Some(section(rules.clone())), forward.clone(), None);
        let config = if one_device {
            bed.on_one_device(config)
        } else {
            config
        };
        let without_emulator = |alias: &str, id: InstanceId| {
            ResolvedExecutionInstance::new(id, "127.0.0.1:0").with_unresolved_endpoint(
                Outcome::relayed(NO_EMULATOR)
                    .alias(alias)
                    .instance_index(7_u16),
            )
        };
        let provider = bed
            .provider()
            .with_device_endpoints()
            .with_resolved_for(A, without_emulator(A, a))
            .with_resolved_for(B, without_emulator(B, b));
        let host = bed.started(config, provider);
        // An iteration sends one message to a channel at most.
        step(&host);
        step(&host);
        let kept = rows(&host);
        assert_eq!(kept.len(), wakes, "{case:?}");
        assert_eq!(forward.sends().len(), wakes, "{case:?}");
        let related = kept
            .iter()
            .map(|row| {
                assert_eq!(row.kind, "emulator_withheld", "{case:?}");
                assert_eq!(row_code(row), Some(NO_EMULATOR), "{case:?}");
                let body = bed.body(row);
                body["related"].as_array().map_or(0, Vec::len)
            })
            .sum::<usize>();
        assert_eq!(wakes + related, 2, "each record is in one body: {case:?}");
        assert!(host.fatal_error().expect("health").is_none());
    }
}

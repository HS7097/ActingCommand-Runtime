// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 rest here (since 0.12.205; `contracts/lab-two-entries.md` §9.3, "The standby
//! package"): the core rows `standby here set` and `standby here clear`, and what `standby` shows of a
//! shared device, on the runtime client's scripted Runtime (loopback, a temporary state root). Behind
//! its answers are real settings (`EffectiveConfig`, rendered from a made-up file of three
//! applications on one device and one alone on its own): the facts are rendered from them, and a
//! change is compared with their version and applied or refused by their own check, as the Runtime
//! does. No device, no clock, no sleep; every name is made up.
//!
//! - l1: nobody is named by default, and `standby` says so; `set` names one application by one
//!   request, at the version the settings were read at, and changes no other setting; `standby` then
//!   shows it for every application of the device, and nothing for the one alone on its own.
//! - l2: with another application named, by an instruction or by the configuration file, `set` moves
//!   the name in one request: the old one `false`, the new one `true`.
//! - l3: a move that fails on its way (the settings changed since they were read, the version given is
//!   not theirs, the request never reached the Runtime, its answer was lost) fails the row, is asked
//!   for once, and leaves exactly one application named: never both, never none.
//! - l4: `clear`, of any application of the device, names none, one the configuration file names
//!   included; asked again it changes nothing and brings nobody back.
//! - l5: an application alone on its device is refused and no change is sent; a name the Runtime
//!   refuses names nobody.

use crate::core_ops::{self, Caller, Place};
use crate::events::CursorBinding;
use crate::front::{self, Connection};
use crate::packs::StandardPackSources;
use crate::standby::{self, Listed};
use crate::table::operation_table;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    CONFIG_INSTANCE_PARAMETERS_FACT_PREFIX, ConfigParameter, ConfigSettingChange, IdentifierIssuer,
    InstanceId, OriginModule, OwnerEpoch, RUNTIME_FACT_SCHEMA_VERSION, RuntimeConfigManifest,
    RuntimeControlPlaneStatus, RuntimeErrorCode, RuntimeErrorProjection, RuntimeFactSnapshot,
    RuntimeInstanceStatus, RuntimeOperation, RuntimeReceipt, RuntimeReceiptState, RuntimeRequest,
    RuntimeResult, TerminalEvent,
};
use actingcommand_runtime_client::RuntimeClient;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedConnectionRecord, ScriptedResponder,
    ScriptedRuntime,
};
use actingcommand_runtime_config::device_state::IN_USE_GATE;
use actingcommand_runtime_config::idle::REST_DEVICE_HERE;
use actingcommand_runtime_config::{
    CheckContext, DefaultsFile, DeviceBounds, EffectiveConfig, InstructionStamp, instance_key,
    mechanism_rows, render_parameters,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

/// Three applications of one device.
const A: &str = "neutral.a";
const B: &str = "neutral.b";
const C: &str = "neutral.c";
/// One alone on its device.
const LONE: &str = "neutral.lone";
const ALIASES: [&str; 4] = [A, B, C, LONE];
const SET: &str = "standby here set";
const CLEAR: &str = "standby here clear";

fn context() -> CheckContext {
    CheckContext::new(
        5_000,
        DeviceBounds {
            application_stop_ms: 60_000,
            emulator_stop_ms: 200_000,
            emulator_start_ms: 190_000,
        },
    )
}

fn stamp() -> InstructionStamp {
    InstructionStamp {
        set_unix_ms: 1,
        set_in_owner_epoch: "epoch".to_owned(),
        request_id: "request".to_owned(),
        channel: None,
    }
}

/// A registry id as the configuration keys name it.
fn id_text(id: InstanceId) -> String {
    json!(id)
        .as_str()
        .expect("an instance id is a string")
        .to_owned()
}

/// What becomes of a change the Runtime is asked for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fate {
    /// Taken or refused, and answered.
    Answered,
    /// The connection ends before the Runtime took it.
    NeverTaken,
    /// The Runtime took it, and the connection ends before the answer.
    AnswerLost,
}

/// The applications and the settings in effect, which the scripted answers read and change.
#[derive(Clone)]
struct Machine {
    ids: [InstanceId; 4],
    settings: Arc<Mutex<EffectiveConfig>>,
}

impl Machine {
    /// The settings of a configuration file that rests the shared device on `in_file` (none: on
    /// nobody, the default).
    fn new(in_file: Option<&str>) -> Self {
        let ids = ALIASES.map(|_| {
            *IdentifierIssuer::new()
                .expect("identifier issuer")
                .mint_instance_id()
                .expect("an instance id")
                .transport()
        });
        let entries = ALIASES
            .iter()
            .zip(ids)
            .map(|(alias, id)| {
                let mut entry = json!({
                    "instance_id": id_text(id),
                    "alias": alias,
                    "idle": {"action": "return_home"},
                });
                if *alias != LONE {
                    entry["device_group"] = json!("device.one");
                    entry["recovery_ladder_profile"] = json!("without_emulator_restart");
                }
                if in_file == Some(*alias) {
                    entry["idle"]["rest_device_here"] = json!(true);
                }
                entry
            })
            .collect::<Vec<_>>();
        let defaults = DefaultsFile::shipped()
            .expect("the shipped defaults file parses")
            .1;
        let parameters = render_parameters(
            &mechanism_rows(),
            &ids.map(id_text),
            &defaults,
            &json!({"instances": entries}),
            &|_| None,
        )
        .expect("every key resolves");
        let settings = EffectiveConfig::from_manifest(&RuntimeConfigManifest {
            subsystems: Vec::new(),
            parameters,
        })
        .expect("every key is in the key table");
        settings.check(&context()).expect("the file passes");
        Self {
            ids,
            settings: Arc::new(Mutex::new(settings)),
        }
    }

    /// The key `idle.rest_device_here` of `alias`.
    fn key(&self, alias: &str) -> String {
        let at = ALIASES
            .iter()
            .position(|known| *known == alias)
            .expect("an application of the machine");
        instance_key(&id_text(self.ids[at]), REST_DEVICE_HERE)
    }

    /// The change of `alias`'s key to `value`, or its return to the file's value.
    fn change(&self, alias: &str, value: Option<bool>) -> ConfigSettingChange {
        ConfigSettingChange {
            key: self.key(alias),
            value: value.map(Value::from),
        }
    }

    /// `changes` taken by the settings, whoever asks.
    fn set(&self, changes: &[ConfigSettingChange]) {
        let mut settings = self.settings.lock().expect("the settings");
        let applied = settings
            .apply(changes, &stamp(), &context())
            .expect("the settings take the change");
        *settings = applied.config;
    }

    /// The applications named in effect, as the Runtime reads them.
    fn named(&self) -> Vec<&'static str> {
        let settings = self.settings.lock().expect("the settings");
        ALIASES
            .into_iter()
            .zip(self.ids)
            .filter(|(_, id)| {
                settings
                    .rest_device_here(&id_text(*id))
                    .expect("the key reads")
                    .is_some()
            })
            .map(|(alias, _)| alias)
            .collect()
    }

    fn version(&self) -> u64 {
        self.settings.lock().expect("the settings").version()
    }

    /// Every setting in effect but the key under test.
    fn other_settings(&self) -> Vec<ConfigParameter> {
        let mut parameters = self
            .settings
            .lock()
            .expect("the settings")
            .manifest()
            .parameters;
        parameters.retain(|parameter| !parameter.key.ends_with(REST_DEVICE_HERE));
        parameters
    }

    /// The answer to a status read.
    fn status(&self, epoch: OwnerEpoch) -> ScriptedResponder {
        let ids = self.ids;
        Box::new(move |request: &RuntimeRequest| {
            assert!(
                matches!(request.operation(), RuntimeOperation::Status { .. }),
                "a status read: {:?}",
                request.operation()
            );
            let instances = ALIASES
                .iter()
                .zip(ids)
                .map(|(alias, id)| {
                    RuntimeInstanceStatus::new(*alias, id, false, 0, false, false, false)
                        .expect("an instance's status")
                })
                .collect();
            let status =
                RuntimeControlPlaneStatus::new(epoch, instances).expect("the scripted status");
            ScriptedAnswer::completed(request, RuntimeResult::Status { status })
        })
    }

    /// The answer to a read of the Runtime's facts, at the settings' version; right after it
    /// somebody else makes the changes `meanwhile`.
    fn facts(&self, meanwhile: Vec<ConfigSettingChange>) -> ScriptedResponder {
        let machine = self.clone();
        Box::new(move |request: &RuntimeRequest| {
            let RuntimeOperation::RuntimeFactSnapshot { key_prefixes } = request.operation() else {
                panic!("a read of the Runtime's facts: {:?}", request.operation());
            };
            let (manifest, version) = {
                let settings = machine.settings.lock().expect("the settings");
                (settings.manifest(), settings.version())
            };
            let mut records = manifest.parameter_fact_records(1, OriginModule::Runtime);
            records.retain(|record| {
                record
                    .key
                    .starts_with(CONFIG_INSTANCE_PARAMETERS_FACT_PREFIX)
            });
            if !meanwhile.is_empty() {
                machine.set(&meanwhile);
            }
            ScriptedAnswer::completed(
                request,
                RuntimeResult::RuntimeFactSnapshot {
                    snapshot: RuntimeFactSnapshot {
                        schema_version: RUNTIME_FACT_SCHEMA_VERSION.to_owned(),
                        ledger_position: 9,
                        taken_at_unix_ms: 1,
                        snapshot_id: 9,
                        part: 1,
                        parts: 1,
                        records,
                    },
                    config_version: Some(version),
                    records_total: key_prefixes.as_ref().map(|_| 4),
                },
            )
        })
    }

    /// The answer to a `ConfigureSettings`, as the Runtime gives it: compared with the settings'
    /// version, then every change taken or none.
    fn configure(&self, fate: Fate) -> ScriptedResponder {
        let machine = self.clone();
        Box::new(move |request: &RuntimeRequest| {
            let RuntimeOperation::ConfigureSettings {
                changes,
                expected_version,
            } = request.operation()
            else {
                panic!("a ConfigureSettings: {:?}", request.operation());
            };
            if fate == Fate::NeverTaken {
                return ScriptedAnswer::Close;
            }
            let denied = |outcome: Outcome| {
                ScriptedAnswer::failed(
                    request,
                    RuntimeReceiptState::Denied,
                    RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
                        .with_receipt_values(outcome),
                )
            };
            let mut settings = machine.settings.lock().expect("the settings");
            let current = settings.version();
            if expected_version.is_some_and(|expected| expected != current) {
                return denied(
                    Outcome::relayed("fact_observation_version_conflict").current_version(current),
                );
            }
            let applied = match settings.apply(changes, &stamp(), &context()) {
                Ok(applied) => applied,
                Err(failure) => return denied(failure.outcome()),
            };
            *settings = applied.config;
            if fate == Fate::AnswerLost {
                return ScriptedAnswer::Close;
            }
            // A receipt of settings configured names the event that recorded them.
            let terminal = TerminalEvent {
                sequence: 10,
                event_id: *IdentifierIssuer::new()
                    .expect("identifier issuer")
                    .mint_event_id()
                    .expect("an event id")
                    .transport(),
            };
            ScriptedAnswer::Receipt(Box::new(
                RuntimeReceipt::success(
                    request,
                    RuntimeReceiptState::Completed,
                    Some(terminal),
                    RuntimeResult::SettingsConfigured {
                        settings: applied.settings,
                        config_version: Some(settings.version()),
                    },
                )
                .expect("a receipt of settings configured"),
            ))
        })
    }

    /// The connection of a row that only reads the settings.
    fn reading(&self, epoch: OwnerEpoch) -> ScriptedConnection {
        ScriptedConnection::new()
            .request(self.status(epoch))
            .request(self.facts(Vec::new()))
    }

    /// The connection of a row that reads the settings and changes them.
    fn changing(&self, epoch: OwnerEpoch, fate: Fate) -> ScriptedConnection {
        self.reading(epoch).request(self.configure(fate))
    }
}

/// The exit code and the line of the row `name`, on a connection of its own.
fn row(state: &Path, name: &str, params: Value) -> (u8, Value) {
    let table = operation_table().expect("the operation table");
    let operation = table
        .operation(name)
        .unwrap_or_else(|| panic!("the table has the row {name}"));
    let Value::Object(params) = params else {
        panic!("parameters are an object");
    };
    let place = || Place {
        state_root: Ok(state.to_path_buf()),
        root: None,
    };
    let exit = core_ops::answer(
        operation,
        &params,
        &Caller {
            place: &place,
            unlocated: "no state root",
            connection: Connection::per_call(),
            budget: None,
            cursor: CursorBinding::fresh(),
        },
    );
    (exit.code, exit.line.expect("the row's line"))
}

/// What `standby` shows of each application's device (`None`: nothing), on a connection of its own.
fn shown(state: &Path, selector: Option<&str>) -> Vec<(String, Option<Value>)> {
    let client = RuntimeClient::connect(front::client_config(state))
        .expect("connect to the scripted Runtime");
    let read = standby::read(&client, selector).expect("the settings read");
    let sources = StandardPackSources {
        root: None,
        bindings: BTreeMap::new(),
    };
    let answer = standby::answer(&read, &sources, |_, _| Listed::default(), false);
    answer["instances"]
        .as_array()
        .expect("the applications")
        .iter()
        .map(|row| {
            (
                row["instance_alias"].as_str().expect("an alias").to_owned(),
                row.get("device_rests_on").cloned(),
            )
        })
        .collect()
}

/// What `standby` shows with `named` the application the shared device rests on.
fn device(named: Option<&str>) -> Vec<(String, Option<Value>)> {
    [A, B, C]
        .map(|alias| (alias.to_owned(), Some(json!(named))))
        .into_iter()
        .chain([(LONE.to_owned(), None)])
        .collect()
}

/// Every `ConfigureSettings` a connection received, with the version it is compared with.
fn sent(record: &ScriptedConnectionRecord) -> Vec<(Vec<ConfigSettingChange>, Option<u64>)> {
    record
        .requests
        .iter()
        .filter_map(|request| match request.operation() {
            RuntimeOperation::ConfigureSettings {
                changes,
                expected_version,
            } => Some((changes.clone(), *expected_version)),
            _ => None,
        })
        .collect()
}

#[test]
fn rest_here_l1_set_names_one_application_and_standby_shows_it() {
    let machine = Machine::new(None);
    let state = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(state.path(), |epoch| {
        vec![
            machine.reading(epoch),
            machine.changing(epoch, Fate::Answered),
            machine.reading(epoch),
            machine.reading(epoch),
        ]
    });
    assert!(machine.named().is_empty(), "nobody is named by default");
    assert_eq!(shown(state.path(), None), device(None));
    let (version, others) = (machine.version(), machine.other_settings());

    let (code, line) = row(state.path(), SET, json!({"instance": B}));
    assert_eq!(code, 0, "{line}");
    assert_eq!(
        line["outcome"]["code"], "request_configure_settings_completed",
        "{line}"
    );
    assert_eq!(line["instance_alias"], B, "{line}");
    assert_eq!(line["device_rests_on"], B, "{line}");
    assert_eq!(line["idle_action"], "return_home", "{line}");
    assert_eq!(
        line["changes"],
        json!([{"instance_alias": B, "key": machine.key(B), "from": null, "to": true}]),
        "{line}"
    );
    assert_eq!(line["config_version"], machine.version(), "{line}");

    assert_eq!(machine.named(), [B]);
    assert_eq!(
        machine.other_settings(),
        others,
        "no other setting moves with the name"
    );
    assert_eq!(shown(state.path(), None), device(Some(B)));
    assert_eq!(
        shown(state.path(), Some(C)),
        [(C.to_owned(), Some(json!(B)))],
        "read of one application, the named one is still said"
    );

    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the four");
    assert_eq!(
        sent(&record.connections[1]),
        [(vec![machine.change(B, Some(true))], Some(version))]
    );
}

#[test]
fn rest_here_l2_a_move_gives_up_the_old_one_and_names_the_new_one_in_one_request() {
    for in_file in [None, Some(B)] {
        let machine = Machine::new(in_file);
        if in_file.is_none() {
            machine.set(&[machine.change(B, Some(true))]);
        }
        assert_eq!(machine.named(), [B], "{in_file:?}");
        let version = machine.version();
        let state = TempDir::new().expect("tempdir");
        let runtime = ScriptedRuntime::start(state.path(), |epoch| {
            vec![machine.changing(epoch, Fate::Answered)]
        });
        let (code, line) = row(state.path(), SET, json!({"instance": A}));
        let record = runtime.finish();
        assert!(
            record.unscripted.is_empty(),
            "{in_file:?}: a connection beyond the one"
        );

        assert_eq!(code, 0, "{in_file:?}: {line}");
        assert_eq!(
            sent(&record.connections[0]),
            [(
                vec![
                    machine.change(B, Some(false)),
                    machine.change(A, Some(true))
                ],
                Some(version)
            )],
            "{in_file:?}: both in one request"
        );
        assert_eq!(machine.named(), [A], "{in_file:?}");
        assert_eq!(line["device_rests_on"], A, "{in_file:?}: {line}");
        assert_eq!(
            line["changes"],
            json!([
                {"instance_alias": B, "key": machine.key(B), "from": true, "to": false},
                {"instance_alias": A, "key": machine.key(A), "from": null, "to": true}
            ]),
            "{in_file:?}: {line}"
        );
    }
}

#[test]
fn rest_here_l3_a_move_that_fails_on_its_way_leaves_exactly_one_named() {
    // What happens, whether somebody else moves the name to C after the read, the version given,
    // what becomes of the request, and who is named afterwards.
    let cases = [
        ("moved meanwhile", true, None, Fate::Answered, C),
        ("another version given", false, Some(1), Fate::Answered, B),
        (
            "never reached the Runtime",
            false,
            None,
            Fate::NeverTaken,
            B,
        ),
        ("answer lost", false, None, Fate::AnswerLost, A),
    ];
    for (case, moved, given, fate, left) in cases {
        let machine = Machine::new(None);
        machine.set(&[machine.change(B, Some(true))]);
        let read_at = machine.version();
        let meanwhile = if moved {
            vec![
                machine.change(B, Some(false)),
                machine.change(C, Some(true)),
            ]
        } else {
            Vec::new()
        };
        let state = TempDir::new().expect("tempdir");
        let runtime = ScriptedRuntime::start(state.path(), |epoch| {
            vec![
                ScriptedConnection::new()
                    .request(machine.status(epoch))
                    .request(machine.facts(meanwhile))
                    .request(machine.configure(fate)),
                machine.reading(epoch),
            ]
        });
        let mut params = json!({"instance": A});
        if let Some(given) = given {
            params["expected_version"] = json!(given);
        }
        let (code, line) = row(state.path(), SET, params);
        let after = shown(state.path(), None);
        let record = runtime.finish();
        assert!(
            record.unscripted.is_empty(),
            "{case}: a connection beyond the two"
        );

        assert_ne!(code, 0, "{case}: {line}");
        assert_eq!(line.get("changes"), None, "{case}: {line}");
        if fate == Fate::Answered {
            assert_eq!(
                line["outcome"]["code"], "fact_observation_version_conflict",
                "{case}: {line}"
            );
            assert_eq!(line["receipt"]["state"], "denied", "{case}: {line}");
        }
        assert_eq!(
            sent(&record.connections[0]),
            [(
                vec![
                    machine.change(B, Some(false)),
                    machine.change(A, Some(true))
                ],
                given.or(Some(read_at))
            )],
            "{case}: asked for once, both in one request"
        );
        assert_eq!(machine.named(), [left], "{case}");
        assert_eq!(after, device(Some(left)), "{case}");
    }
}

#[test]
fn rest_here_l4_clear_names_none_whichever_was_named() {
    let machine = Machine::new(Some(B));
    assert_eq!(machine.named(), [B], "the file names it");
    let version = machine.version();
    let state = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(state.path(), |epoch| {
        vec![
            machine.changing(epoch, Fate::Answered),
            machine.reading(epoch),
            machine.changing(epoch, Fate::Answered),
            machine.changing(epoch, Fate::Answered),
        ]
    });

    let (code, line) = row(state.path(), CLEAR, json!({"instance": A}));
    assert_eq!(code, 0, "{line}");
    assert!(machine.named().is_empty(), "{:?}", machine.named());
    assert_eq!(line["instance_alias"], A, "{line}");
    assert_eq!(line.get("device_rests_on"), Some(&Value::Null), "{line}");
    assert_eq!(
        line["changes"],
        json!([{"instance_alias": B, "key": machine.key(B), "from": true, "to": false}]),
        "the one that lost it is said: {line}"
    );
    assert_eq!(shown(state.path(), None), device(None));

    // Nobody is named now. Asked of an application whose key has no value: nothing changes.
    let cleared = machine.version();
    let (code, line) = row(state.path(), CLEAR, json!({"instance": A}));
    assert_eq!(code, 0, "{line}");
    assert_eq!(machine.version(), cleared, "{line}");
    // Asked of the one the file names: it is not brought back.
    let (code, line) = row(state.path(), CLEAR, json!({"instance": B}));
    assert_eq!(code, 0, "{line}");
    assert!(machine.named().is_empty(), "{:?}", machine.named());

    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the four");
    assert_eq!(
        sent(&record.connections[0]),
        [(vec![machine.change(B, Some(false))], Some(version))]
    );
    assert_eq!(
        sent(&record.connections[2]),
        [(vec![machine.change(A, None)], Some(cleared))]
    );
    assert_eq!(
        sent(&record.connections[3]),
        [(vec![machine.change(B, Some(false))], Some(cleared))]
    );
}

#[test]
fn rest_here_l5_a_name_that_is_refused_names_nobody() {
    let machine = Machine::new(None);
    machine.set(&[ConfigSettingChange {
        key: IN_USE_GATE.to_owned(),
        value: Some(json!(true)),
    }]);
    let version = machine.version();
    let state = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(state.path(), |epoch| {
        vec![
            machine.reading(epoch),
            machine.changing(epoch, Fate::Answered),
        ]
    });
    let (lone_code, lone) = row(state.path(), SET, json!({"instance": LONE}));
    let (code, line) = row(state.path(), SET, json!({"instance": A}));
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the two");

    assert_ne!(lone_code, 0, "{lone}");
    assert_eq!(lone["outcome"]["code"], "actingctl_usage_invalid", "{lone}");
    assert_eq!(
        lone["outcome"]["values"],
        json!({"argument": "<instance>", "argument_problem": "unusable"}),
        "{lone}"
    );
    assert!(
        sent(&record.connections[0]).is_empty(),
        "no change is sent for it"
    );

    // The Runtime rests a shared device on nobody beside `device_state.in_use_gate`.
    assert_ne!(code, 0, "{line}");
    assert_eq!(line["outcome"]["code"], "config_value_invalid", "{line}");
    assert_eq!(
        line["outcome"]["values"]["config_key"],
        machine.key(A),
        "{line}"
    );
    assert_eq!(line["receipt"]["state"], "denied", "{line}");
    assert_eq!(sent(&record.connections[1]).len(), 1);
    assert!(machine.named().is_empty(), "{:?}", machine.named());
    assert_eq!(machine.version(), version, "nothing changed");
}

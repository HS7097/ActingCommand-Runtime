// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #526 standby (since 0.12.193; contracts/lab-two-entries.md section 9.3, "The standby
// package"): the core rows `standby`, `standby set` and `standby clear`, served by the CLI module's
// code (`lab_ops::core_ops`) with this program's package reader on the runtime client's scripted
// Runtime (loopback, a temporary state root), from a made-up install root whose configuration binds
// two of three applications to a neutral game root on the disk. Every request frame is written down.
// No device, no clock read, no sleep; every name is made up.
// - l1: `standby` lists only the packages the root registers for the application's server and that
//   qualify, with the title and the time each gives, and counts the registered ones that do not; with
//   `--all` those too, each with its word; a package that only walks and is not registered is in
//   neither. An application the configuration binds to nothing says so; one on a handset under `auto`
//   never rests.
// - l2: `standby set` sends one `ConfigureSettings` with every key it takes, `idle.action` only over
//   the three actions that never rest an application, at the version the settings were read at or at
//   the one given, and answers each key's change; a refused package fails the row with the Runtime's
//   reason and its receipt.
// - l3: `standby clear` sends the package's key alone, without a value; a package the configuration
//   file names is in effect again, and the answer says so.
// - l4, the command line's half: each row's words are read into the parameters its table row declares,
//   and its tool has the row's name; since 0.12.205 those of `standby here set` and `standby here
//   clear` too, whose behaviour is lab-ops's gate (`gate_526_standby_here`).
// - l6 (since 0.12.200): `standby packages` lists the same game root as l1 lists it for an application
//   bound to it, each package that may not be one with its word, with no Runtime, no install root and
//   no state root asked for, and names what it does not judge; a root that registers none answers
//   empty lists for each of its servers; a path that holds no game root, and a root with a file that
//   does not read, are refused.
// That the list and the Runtime judge alike (l5) is the runtime host's gate.

use super::gate_463_s17::{instance, status};
use super::*;
use crate::cli_module::{self, words};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigParameterSource, ConfigSettingChange, ConfiguredSetting, FactScalar, FactValue,
    IdentifierIssuer, OriginModule, RUNTIME_FACT_SCHEMA_VERSION, RuntimeErrorCode,
    RuntimeErrorProjection, RuntimeFactRecord, RuntimeFactScope, RuntimeFactSnapshot,
    RuntimeInstanceStatus, RuntimeOperation, RuntimeReceipt, RuntimeReceiptState, RuntimeRequest,
    RuntimeResult, TerminalEvent, config_instance_parameters_fact_key,
};
use actingcommand_lab_ops::core_ops::{self, Caller, Place};
use actingcommand_lab_ops::events::CursorBinding;
use actingcommand_lab_ops::front::{Connection, Front};
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_resource_tooling::StandbyProblem;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedConnectionRecord, ScriptedRuntime,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const A: &str = "neutral.a";
/// An application the configuration binds to no game.
const B: &str = "neutral.b";
const C: &str = "neutral.c";
/// Registered: one that qualifies, one that does something, one that ends where nothing leads home.
const STANDBY: &str = "neutral.test.standby";
const SPENDING: &str = "neutral.test.spending";
const STRAY: &str = "neutral.test.stray";
/// One that walks as `STANDBY` does, which the root registers as nothing.
const WALKING: &str = "neutral.test.walking";
const HOME: &str = "neutral.test.return_home";
/// The members of an application's configuration the rows read and write.
const PACKAGE_MEMBER: &str = "idle.standby_package";
const ACTION_MEMBER: &str = "idle.action";
/// The version the settings are read at.
const VERSION: u64 = 7;

/// Writes the package `package_id`, whose one step goes from `from` to `to`, below the game root
/// `game`; `doing`: that step is its designated operation.
fn write_package(game: &Path, package_id: &str, from: &str, to: &str, doing: bool) {
    let colours = [
        ("home", [0, 0, 255]),
        ("rest", [255, 0, 0]),
        ("lost", [255, 255, 0]),
    ];
    let named = [from, to];
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": package_id,
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": 16, "height": 9},
        "entry_task_id": "task",
        "capture_interval_ms": 10,
        "step_timeout_ms": 600,
        "timeout_ms": 8000,
        "max_steps": 2
    });
    let mut task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "locale": "en-US",
        "goal": "standby fixture",
        "coordinate_space": {"width": 16, "height": 9},
        "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
        "color_probes": colours
            .iter()
            .filter(|(page, _)| named.contains(page))
            .map(|(page, colour)| json!({
                "id": format!("{page}_colour"),
                "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
                "expected": colour
            }))
            .collect::<Vec<_>>(),
        "page_rules": named
            .iter()
            .map(|page| ((*page).to_owned(), json!({"required": [format!("{page}_colour")]})))
            .collect::<serde_json::Map<_, _>>(),
        "entry_page": from,
        "target_page": to,
        "operations": [{
            "id": "go",
            "from": from,
            "to": to,
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true,
            "retryable": false
        }]
    });
    if doing {
        task["scheduling_outcome"] = json!({
            "designated_operation": "go",
            "mappings": [
                {"outcome_key": "done", "effect": "designated_effect_completed",
                 "terminal_pages": [to]},
                {"outcome_key": "there_already", "effect": "no_designated_effect",
                 "terminal_pages": [to]}
            ]
        });
    }
    let package = game.join(package_id);
    write_json_file(&package.join("control.json"), &control);
    write_json_file(
        &package.join("resources/operations/resources.json"),
        &json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
    );
    write_json_file(&package.join("resources/operations/task/task.json"), &task);
}

fn write_json_file(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().expect("a file's folder")).expect("the folder");
    fs::write(path, serde_json::to_vec_pretty(value).expect("JSON")).expect("the file");
}

/// The install root: its configuration, which binds A and C to the neutral game, and that game's root.
fn write_install(root: &Path) {
    let game = root.join("packages").join("neutral");
    for (package_id, from, to, doing) in [
        (HOME, "rest", "home", false),
        (STANDBY, "home", "rest", false),
        (SPENDING, "home", "rest", true),
        (STRAY, "home", "lost", false),
        (WALKING, "home", "rest", false),
    ] {
        write_package(&game, package_id, from, to, doing);
    }
    let maintained = |package_id: &str, purpose: &str| json!({"package_id": package_id, "server": "test", "uses": [purpose]});
    let packs = [HOME, STANDBY, SPENDING, STRAY, WALKING]
        .iter()
        .map(|package_id| {
            json!({
                "package_id": package_id,
                "server": "test",
                "entry_task_id": "task",
                "path": format!("packs/{package_id}"),
                "file_count": 3,
                "byte_count": 64
            })
        })
        .collect::<Vec<_>>();
    write_json_file(
        &game.join("bundle.json"),
        &json!({
            "schema_version": "actingcommand.bundle.v4",
            "game": "neutral",
            "packs": packs,
            "maintenance": [
                maintained(HOME, "return_home"),
                maintained(STANDBY, "standby"),
                maintained(SPENDING, "standby"),
                maintained(STRAY, "standby")
            ]
        }),
    );
    write_json_file(
        &game.join("pack-catalog.json"),
        &json!({
            "schema_version": "actingcommand.pack-catalog.v1",
            "game": "neutral",
            "packs": [{"package_id": STANDBY, "title": {"en": "Rest"},
                       "summary": {"en": "A fixture package."}, "consumes": [], "produces": []}]
        }),
    );
    let bound =
        |alias: &str| json!({"instance_id": alias, "game_id": "neutral", "server_id": "test"});
    let instances = [A, B, C]
        .iter()
        .map(|alias| json!({"alias": alias, "instance_id": format!("id-{alias}")}))
        .collect::<Vec<_>>();
    write_json_file(
        &root.join("actingd.config.json"),
        &json!({
            "instances": instances,
            "standard_packs": {"root": "packages"},
            "policy": {"facts": {"instances": [bound(A), bound(C)]}}
        }),
    );
}

/// The install root and the state root the rows are served from.
struct Lab {
    _temp: TempDir,
    root: PathBuf,
    state: PathBuf,
    _state_root: RuntimeStateEnvGuard,
}

impl Lab {
    fn new() -> Self {
        // The reader this program's `main` hands over; the first one stays.
        actingcommand_lab_ops::standby::set_package_reader(cli_module::standby_packages);
        let temp = TempDir::new().expect("tempdir");
        let root = temp.path().join("install");
        write_install(&root);
        let state = temp.path().join("state");
        fs::create_dir_all(&state).expect("the state root");
        let guard = use_runtime_state_root(&state);
        Self {
            _temp: temp,
            root,
            state,
            _state_root: guard,
        }
    }

    /// The exit code and the line of the command line `line`.
    fn answered(&self, line: &[&str]) -> (u8, Value) {
        let table = cli_module::table().expect("the operation table");
        let line = line
            .iter()
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>();
        let call = words::parse(table, &line)
            .unwrap_or_else(|outcome| panic!("{line:?} is read: {outcome:?}"));
        let place = || Place {
            state_root: Ok(self.state.clone()),
            root: Some(self.root.clone()),
        };
        let exit = core_ops::answer(
            table.operation(&call.name).expect("the call's row"),
            &call.params,
            &Caller {
                place: &place,
                unlocated: "no state root",
                connection: Connection::Connect(Front::Actinglab(Initiator::LabCli)),
                budget: None,
                cursor: CursorBinding::fresh(),
            },
        );
        (exit.code, exit.line.expect("the row's line"))
    }
}

/// The registry id of `registered`, as its configuration keys name it.
fn id_text(registered: &RuntimeInstanceStatus) -> String {
    match json!(registered.instance_id()) {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// The configuration key of `member` of `registered`.
fn key(registered: &RuntimeInstanceStatus, member: &str) -> String {
    format!("instance.{}.{member}", id_text(registered))
}

/// The configuration fact of `registered`: its `idle.action`, and its standby package and the kind of
/// its device where given.
fn settings(
    registered: &RuntimeInstanceStatus,
    action: &str,
    package: Option<&str>,
    kind: Option<&str>,
) -> RuntimeFactRecord {
    let rows = [
        (ACTION_MEMBER, Some(action)),
        (PACKAGE_MEMBER, package),
        ("device_kind", kind),
    ]
    .into_iter()
    .filter_map(|(member, value)| {
        let source = ConfigParameterSource::Explicit.as_str().to_owned();
        Some(BTreeMap::from([
            (
                "key".to_owned(),
                FactScalar::String(key(registered, member)),
            ),
            ("value".to_owned(), FactScalar::String(value?.to_owned())),
            ("source".to_owned(), FactScalar::String(source)),
            ("settable".to_owned(), FactScalar::Boolean(true)),
        ]))
    })
    .collect();
    RuntimeFactRecord {
        scope: RuntimeFactScope::Runtime,
        key: config_instance_parameters_fact_key(&id_text(registered)),
        value: FactValue::RecordList(rows),
        observed_at_unix_ms: 1,
        source: OriginModule::Runtime,
        ttl_ms: None,
    }
}

/// The answer to a read of the Runtime's facts: `records` at [`VERSION`].
fn facts(
    records: Vec<RuntimeFactRecord>,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let RuntimeOperation::RuntimeFactSnapshot { key_prefixes } = request.operation() else {
            panic!("a read of the Runtime's facts: {:?}", request.operation());
        };
        let records_total = key_prefixes.as_ref().map(|_| 3);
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
                config_version: Some(VERSION),
                records_total,
            },
        )
    }
}

/// The Runtime's answer to a `ConfigureSettings` it takes: each key at its new value; a cleared one at
/// `from_file`, else without one, as the Runtime spells it.
fn configured(
    from_file: Option<&'static str>,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let RuntimeOperation::ConfigureSettings { changes, .. } = request.operation() else {
            panic!("a ConfigureSettings: {:?}", request.operation());
        };
        let settings = changes
            .iter()
            .map(|change| {
                let (text, source) = match (&change.value, from_file) {
                    (Some(Value::String(text)), _) => {
                        (text.as_str(), ConfigParameterSource::Instruction)
                    }
                    (Some(other), _) => panic!("a text: {other}"),
                    (None, Some(file)) => (file, ConfigParameterSource::Explicit),
                    (None, None) => ("null", ConfigParameterSource::Default),
                };
                ConfiguredSetting {
                    key: change.key.clone(),
                    value: FactScalar::String(text.to_owned()),
                    source,
                }
            })
            .collect();
        // A receipt of settings configured names the event that recorded them.
        let terminal = TerminalEvent {
            sequence: VERSION + 1,
            event_id: *IdentifierIssuer::new()
                .expect("identifier issuer")
                .mint_event_id()
                .expect("event id")
                .transport(),
        };
        ScriptedAnswer::Receipt(Box::new(
            RuntimeReceipt::success(
                request,
                RuntimeReceiptState::Completed,
                Some(terminal),
                RuntimeResult::SettingsConfigured {
                    settings,
                    config_version: Some(VERSION + 1),
                },
            )
            .expect("a receipt of settings configured"),
        ))
    }
}

/// The Runtime's refusal of a package that does something.
fn refused(request: &RuntimeRequest) -> ScriptedAnswer {
    ScriptedAnswer::failed(
        request,
        RuntimeReceiptState::Denied,
        RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false).with_receipt_values(
            Outcome::relayed("config_value_invalid")
                .config_key(PACKAGE_MEMBER)
                .standby_problem(StandbyProblem::DesignatedOperation),
        ),
    )
}

/// The changes and the version of the one `ConfigureSettings` a connection received after its
/// handshake, one status read and one read of the facts.
fn sent(record: &ScriptedConnectionRecord) -> (Vec<ConfigSettingChange>, Option<u64>) {
    let [_, _, status, facts, configure] = &record.requests[..] else {
        panic!("a handshake and three requests: {:?}", record.requests);
    };
    assert!(matches!(
        status.operation(),
        RuntimeOperation::Status { .. }
    ));
    assert!(matches!(
        facts.operation(),
        RuntimeOperation::RuntimeFactSnapshot { .. }
    ));
    match configure.operation() {
        RuntimeOperation::ConfigureSettings {
            changes,
            expected_version,
        } => (changes.clone(), *expected_version),
        other => panic!("a ConfigureSettings: {other:?}"),
    }
}

fn change(key: String, value: Option<&str>) -> ConfigSettingChange {
    ConfigSettingChange {
        key,
        value: value.map(Value::from),
    }
}

#[test]
fn sb_l1_standby_lists_the_registered_packages_that_qualify_and_counts_the_others() {
    let _guard = env_lock();
    let lab = Lab::new();
    let registered = [A, B, C].map(|alias| instance(alias, None));
    let of_all = {
        let [a, b, c] = &registered;
        vec![
            settings(a, "return_home", Some(STANDBY), None),
            settings(b, "close_app", None, None),
            settings(c, "auto", None, Some("handset")),
        ]
    };
    let runtime = ScriptedRuntime::start(&lab.state, |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status(epoch, registered.to_vec()))
                .request(facts(of_all.clone())),
            ScriptedConnection::new()
                .request(status(epoch, registered.to_vec()))
                .request(facts(vec![of_all[0].clone()])),
        ]
    });
    let (code, every) = lab.answered(&["standby"]);
    let (one_code, one) = lab.answered(&["standby", A, "--all"]);
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the two");

    assert_eq!(code, 0, "{every}");
    assert_eq!(
        every["outcome"]["code"], "request_runtime_fact_snapshot_completed",
        "{every}"
    );
    assert_eq!(every["config_version"], VERSION, "{every}");
    assert_eq!(every.get("warnings"), None, "{every}");
    let fit = json!([{"package_id": STANDBY, "title": {"en": "Rest"}, "timeout_ms": 8000}]);
    let [a, b, c] = &registered;
    let bound = json!({
        "instance_alias": A, "instance_id": id_text(a), "standby_package": STANDBY,
        "idle_action": "return_home", "rests": true, "game_id": "neutral", "server_id": "test",
        "packages": fit.clone(), "unfit_total": 2
    });
    assert_eq!(
        every["instances"],
        json!([
            bound.clone(),
            {"instance_alias": B, "instance_id": id_text(b), "standby_package": null,
             "idle_action": "close_app", "rests": false, "packages_problem": "game_unknown",
             "packages": [], "unfit_total": 0},
            {"instance_alias": C, "instance_id": id_text(c), "standby_package": null,
             "idle_action": "auto", "rests": false, "game_id": "neutral", "server_id": "test",
             "packages": fit, "unfit_total": 2}
        ]),
        "{every}"
    );

    assert_eq!(one_code, 0, "{one}");
    let mut with_unfit = bound;
    with_unfit["unfit"] = json!([
        {"package_id": SPENDING, "timeout_ms": 8000, "standby_problem": "designated_operation"},
        {"package_id": STRAY, "timeout_ms": 8000, "standby_problem": "end_page_unlisted",
         "page_id": "lost"}
    ]);
    assert_eq!(one["instances"], json!([with_unfit]), "{one}");
    for line in [&every, &one] {
        assert!(
            !line.to_string().contains(WALKING),
            "not registered: {line}"
        );
    }
}

#[test]
fn sb_l2_standby_set_sends_every_key_in_one_request_at_its_version() {
    let _guard = env_lock();
    let lab = Lab::new();
    let a = instance(A, None);
    // Each action with what `standby set` makes of it.
    let actions = [
        ("none", "return_home"),
        ("close_app", "return_home"),
        ("stop_emulator", "return_home"),
        ("auto", "auto"),
        ("return_home", "return_home"),
    ];
    let runtime = ScriptedRuntime::start(&lab.state, |epoch| {
        let read = |action: &str| {
            ScriptedConnection::new()
                .request(status(epoch, vec![a.clone()]))
                .request(facts(vec![settings(&a, action, None, None)]))
        };
        let mut script = actions
            .iter()
            .map(|(action, _)| read(action).request(configured(None)))
            .collect::<Vec<_>>();
        script.push(read("auto").request(configured(None)));
        script.push(read("none").request(refused));
        script
    });
    let set = ["standby", "set", A, "--package", STANDBY];
    let answers = actions.map(|_| lab.answered(&set));
    let (given_code, given) = lab.answered(&[&set[..], &["--expected-version", "5"][..]].concat());
    let (refused_code, not_set) = lab.answered(&set);
    let record = runtime.finish();
    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the seven"
    );

    let named = key(&a, PACKAGE_MEMBER);
    let action_key = key(&a, ACTION_MEMBER);
    for (((before, after), (code, line)), connection) in
        actions.into_iter().zip(&answers).zip(&record.connections)
    {
        let mut changes = vec![change(named.clone(), Some(STANDBY))];
        let mut told = vec![json!({"key": named, "from": null, "to": STANDBY})];
        if before != after {
            changes.push(change(action_key.clone(), Some(after)));
            told.push(json!({"key": action_key, "from": before, "to": after}));
        }
        assert_eq!(sent(connection), (changes, Some(VERSION)), "{before}");
        assert_eq!(*code, 0, "{before}: {line}");
        assert_eq!(
            line["outcome"]["code"], "request_configure_settings_completed",
            "{before}: {line}"
        );
        assert_eq!(line["changes"], json!(told), "{before}: {line}");
        assert_eq!(line["standby_package"], STANDBY, "{before}: {line}");
        assert_eq!(line["idle_action"], after, "{before}: {line}");
        assert_eq!(line["rests"], true, "{before}: {line}");
        assert_eq!(line["config_version"], VERSION + 1, "{before}: {line}");
    }
    assert_eq!(given_code, 0, "{given}");
    assert_eq!(
        sent(&record.connections[5]).1,
        Some(5),
        "the version the caller gives"
    );
    sent(&record.connections[6]);
    assert_eq!(refused_code, 1, "{not_set}");
    assert_eq!(
        not_set["outcome"]["code"], "config_value_invalid",
        "the Runtime's refusal: {not_set}"
    );
    assert_eq!(
        not_set["outcome"]["values"]["standby_problem"], "designated_operation",
        "with its reason: {not_set}"
    );
    assert_eq!(not_set["receipt"]["state"], "denied", "{not_set}");
}

#[test]
fn sb_l3_standby_clear_sends_the_packages_key_alone() {
    const OTHER: &str = "neutral.test.other";
    let _guard = env_lock();
    let lab = Lab::new();
    let a = instance(A, None);
    let runtime = ScriptedRuntime::start(&lab.state, |epoch| {
        [None, Some(OTHER)]
            .map(|from_file| {
                ScriptedConnection::new()
                    .request(status(epoch, vec![a.clone()]))
                    .request(facts(vec![settings(&a, "close_app", Some(STANDBY), None)]))
                    .request(configured(from_file))
            })
            .into()
    });
    let answers = [(); 2].map(|()| lab.answered(&["standby", "clear", A]));
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the two");

    let named = key(&a, PACKAGE_MEMBER);
    for ((in_effect, (code, line)), connection) in [Value::Null, json!(OTHER)]
        .into_iter()
        .zip(&answers)
        .zip(&record.connections)
    {
        assert_eq!(
            sent(connection),
            (vec![change(named.clone(), None)], Some(VERSION))
        );
        assert_eq!(*code, 0, "{line}");
        assert_eq!(line["standby_package"], in_effect, "{line}");
        assert_eq!(line["idle_action"], "close_app", "as it was: {line}");
        assert_eq!(
            line["changes"],
            json!([{"key": named, "from": STANDBY, "to": in_effect}]),
            "{line}"
        );
    }
}

#[test]
fn sb_l4_the_command_line_reads_the_parameters_the_table_declares() {
    let table = cli_module::table().expect("the operation table");
    let read = |line: &[&str]| {
        let line = line
            .iter()
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>();
        words::parse(table, &line)
    };
    let rows: [(&str, &str, &[&str], Value); 6] = [
        (
            "standby",
            "ac_standby",
            &["standby", A, "--all"],
            json!({"instance": A, "all": true}),
        ),
        (
            "standby set",
            "ac_standby_set",
            &[
                "standby",
                "set",
                A,
                "--package",
                STANDBY,
                "--expected-version",
                "7",
            ],
            json!({"instance": A, "package": STANDBY, "expected_version": 7}),
        ),
        (
            "standby clear",
            "ac_standby_clear",
            &["standby", "clear", A, "--expected-version", "7"],
            json!({"instance": A, "expected_version": 7}),
        ),
        // Since 0.12.205.
        (
            "standby here set",
            "ac_standby_here_set",
            &["standby", "here", "set", A, "--expected-version", "7"],
            json!({"instance": A, "expected_version": 7}),
        ),
        (
            "standby here clear",
            "ac_standby_here_clear",
            &["standby", "here", "clear", A, "--expected-version", "7"],
            json!({"instance": A, "expected_version": 7}),
        ),
        (
            "standby packages",
            "ac_standby_packages",
            &["standby", "packages", "--root", "packages/neutral"],
            json!({"root": "packages/neutral"}),
        ),
    ];
    for (name, tool, line, params) in rows {
        let row = table.operation(name).expect("the row");
        assert!(words::offered(row) && core_ops::serves(row), "{name}");
        assert_eq!(row.mcp_tool(), tool);
        let call = read(line).unwrap_or_else(|outcome| panic!("{line:?}: {outcome:?}"));
        assert_eq!(call.name, name);
        assert_eq!(
            row.params
                .iter()
                .map(|param| param.name.as_str())
                .collect::<Vec<_>>(),
            params
                .as_object()
                .expect("the parameters")
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            "{name}: every parameter of the row, in its order"
        );
        assert_eq!(Value::Object(call.params), params, "{line:?}");
    }
    assert!(
        read(&["standby", "set", A]).is_err(),
        "a set names its package"
    );
}

#[test]
fn sb_l6_standby_packages_lists_a_game_root_without_a_runtime() {
    let _guard = env_lock();
    // The reader this program's `main` hands over; the first one stays.
    actingcommand_lab_ops::standby::set_package_reader(cli_module::standby_packages);
    let temp = TempDir::new().expect("tempdir");
    write_install(temp.path());
    let roots = temp.path().join("packages");
    let table = cli_module::table().expect("the operation table");
    let listed = |root: &Path| {
        let root = root.to_str().expect("a UTF-8 path");
        let line = ["standby", "packages", "--root", root].map(str::to_owned);
        let call = words::parse(table, &line)
            .unwrap_or_else(|outcome| panic!("{line:?} is read: {outcome:?}"));
        let unasked = || -> Place { panic!("the row asks for no install root and no state root") };
        let exit = core_ops::answer(
            table.operation(&call.name).expect("the call's row"),
            &call.params,
            &Caller {
                place: &unasked,
                unlocated: "no state root",
                connection: Connection::Connect(Front::Actinglab(Initiator::LabCli)),
                budget: None,
                cursor: CursorBinding::fresh(),
            },
        );
        (exit.code, exit.line.expect("the row's line"))
    };

    let (code, line) = listed(&roots.join("neutral"));
    assert_eq!(code, 0, "{line}");
    assert_eq!(line["outcome"]["code"], "lab_operation_completed", "{line}");
    assert_eq!(
        line["servers"],
        json!([{
            "game_id": "neutral",
            "server_id": "test",
            "packages": [{"package_id": STANDBY, "title": {"en": "Rest"}, "timeout_ms": 8000}],
            "unfit_total": 2,
            "unfit": [
                {"package_id": SPENDING, "timeout_ms": 8000,
                 "standby_problem": "designated_operation"},
                {"package_id": STRAY, "timeout_ms": 8000, "standby_problem": "end_page_unlisted",
                 "page_id": "lost"}
            ]
        }]),
        "{line}"
    );
    assert_eq!(
        line["not_judged"],
        json!(["application_game", "models_installed"]),
        "{line}"
    );
    assert_eq!(line.get("warnings"), None, "{line}");

    // A root of two servers that registers none; its packages are not read.
    let bare = roots.join("bare");
    let pack = |package_id: &str, server: &str| {
        json!({
            "package_id": package_id,
            "server": server,
            "entry_task_id": "task",
            "path": format!("packs/{package_id}"),
            "file_count": 1,
            "byte_count": 1
        })
    };
    write_json_file(
        &bare.join("bundle.json"),
        &json!({
            "schema_version": "actingcommand.bundle.v4",
            "game": "bare",
            "packs": [pack("neutral.bare.south", "south"), pack("neutral.bare.north", "north")]
        }),
    );
    let (code, line) = listed(&bare);
    assert_eq!(code, 0, "{line}");
    let none = |server: &str| {
        json!({"game_id": "bare", "server_id": server, "packages": [], "unfit_total": 0,
               "unfit": []})
    };
    assert_eq!(
        line["servers"],
        json!([none("north"), none("south")]),
        "{line}"
    );
    assert_eq!(line.get("warnings"), None, "{line}");

    // The folder of the game roots is none itself.
    let (code, line) = listed(&roots);
    assert_eq!(code, 1, "{line}");
    assert_eq!(line["outcome"]["code"], "actingctl_usage_invalid", "{line}");
    assert_eq!(
        line["outcome"]["values"],
        json!({"argument": "--root", "argument_problem": "unusable"}),
        "{line}"
    );
    // A root whose rules do not read.
    write_json_file(&bare.join("schedule.json"), &json!({}));
    let (code, line) = listed(&bare);
    assert_eq!(code, 1, "{line}");
    assert_eq!(
        line["outcome"]["code"], "standard_pack_root_invalid",
        "{line}"
    );
    assert!(
        line["outcome"]["values"]["path"]
            .as_str()
            .is_some_and(|path| path.ends_with("schedule.json")),
        "{line}"
    );
    assert_eq!(line.get("servers"), None, "{line}");
}

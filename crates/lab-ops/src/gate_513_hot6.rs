// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 hot slice 6 (since 0.12.200; contracts/device-binding.md, "Choosing a device"): `devices
// bind` and `devices unbind` against the state root ask the Runtime that runs there to take the binding
// they wrote. adb's listing is scripted (two phones on USB, made-up serials), the Runtime is the runtime
// client's scripted one (loopback, a temporary state root) or a scripted answer. No device, no adb, no
// clock read here.
// - hot6_l1: the answer by what came of asking: no Runtime there, the line of before exactly; taken in
//   use, `restart_required` false and `applied` true; left to the next start, `applied` false and
//   `not_applied` why; either way the file is the `new` one (`binding_file`). The file holds the change when
//   the Runtime is asked, once a change; an unbind that finds no binding, and a bind against a candidate, ask
//   nothing.
// - hot6_l2: refused while somebody has the phone, or because a start would refuse the file too, the file is
//   as it was before, byte for byte (`restored`), one that was not there binding nothing, and the refusal is
//   the answer, exit 1; a file another hand changed meanwhile is left as it is (`changed_elsewhere`). No
//   answer: the client's failure, exit 1, and the file keeps the change (`new`).
// - hot6_l3: what is asked of a Runtime: its selection of the configuration read first, then the apply of
//   that file, no dry run; its answer, its kinds of refusal and a failed one told apart: somebody has the
//   phone, a fence among that refusal's causes, a file a start would refuse, any other. A file that is
//   not the one in use, an older Runtime, one whose install root is not known: no apply is sent. No Runtime
//   there: nothing.
// - hot6_l4: a bind of one application of a phone's device group binds the others of the group to that phone
//   with it, in one write, and names them (`changed_aliases`); one bound there already keeps its row; an
//   application of no group is bound alone.
// - hot6_l5: l2 and l3 together, the Runtime's refusal on the wire to the file on disk: somebody has the
//   phone, or a start would refuse the file: the old file and exit 1; a fence of the phone before: the new
//   file, left to the next start, the fence why.
// - hot6_l6: the Lab's row `devices unbind` of one of the two applications of one phone, no Runtime there and
//   one running, which nobody connects to: refused (`device_bindings_invalid` `group_member_unbound`, both
//   named), exit 1, the file byte for byte as it was, and none written where there was none; the one
//   application of a phone unbound as before.
// - hot6_l7: the same where the configuration does not decode, and where there is no install root: the aliases
//   the file binds to one device are refused, one alone on its device is unbound, with a warning for the
//   configuration that is there and does not decode.

use crate::binding_apply::{self, APPLY_REVISION, Asked};
use crate::cli_line::Exit;
use crate::codes::ActingctlCode;
use crate::core_ops::{self, Caller, Place};
use crate::devices::{self, AdbRun};
use crate::events::CursorBinding;
use crate::front::{Connection, Front};
use crate::initiator::Initiator;
use crate::runtime_facts::FACT_PREFIX_REVISION;
use crate::table;
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::outcome::{Outcome, OutcomeEnvelope};
use actingcommand_contract::{
    ConfigSelection, DEVICE_BINDING_MEMBER, DeviceBinding, DeviceBindings, IdentifierIssuer,
    InstanceChange, InstanceChangeKind, OriginModule, RUNTIME_FACT_SCHEMA_VERSION,
    RuntimeErrorCode, RuntimeErrorProjection, RuntimeFactSnapshot, RuntimeOperation,
    RuntimeOperationKind as Kind, RuntimeReceiptState, RuntimeRequest, RuntimeResult,
    parse_device_bindings,
};
use actingcommand_runtime_client::ClientCode;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedRuntime,
};
use serde_json::{Map, Value, json};
use std::cell::Cell;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The handset of the selected configuration, and in l4, l6 and l7 another one of its device group and one
/// of none.
const PHONE: &str = "neutral.hot6-a";
const BESIDE: &str = "neutral.hot6-b";
const ALONE: &str = "neutral.hot6-c";
/// The two devices adb lists, on USB with the transport ids 7 and 8.
const SERIAL: &str = "TESTSERIAL5136";
const SERIAL_OTHER: &str = "TESTSERIAL5137";
const LISTING: &str = "List of devices attached\n\
    TESTSERIAL5136         device usb:1-1 product:neutral model:Neutral_Phone device:neutral transport_id:7\n\
    TESTSERIAL5137         device usb:1-2 product:neutral model:Neutral_Phone device:neutral transport_id:8\n\n";
const BIND: [&str; 4] = ["devices", "bind", PHONE, "usb:7"];
const UNBIND: [&str; 3] = ["devices", "unbind", PHONE];
/// The handshake of every connection.
const HANDSHAKE: [Kind; 2] = [Kind::Health, Kind::BindChannel];
/// The Runtime's code for the fence of an instance.
const FENCED: &str = "instance_resources_fenced";
/// The transient Windows writer claim, never a binding or a recovery record.
const WRITER_CLAIM: &str = "device-bindings.lock";

/// An install root with its selected configuration and its Runtime's manifest, and a state root.
struct Installed {
    /// Kept so that the folders live as long as the test.
    _temp: TempDir,
    root: PathBuf,
    state: PathBuf,
}

/// The Android handset `alias` as a bind reads its entry.
fn handset(alias: &str) -> Value {
    json!({"alias": alias, "device": {"kind": "handset"}})
}

/// [`handset`], one of the applications of the one phone that has several.
fn member(alias: &str) -> Value {
    let mut entry = handset(alias);
    entry["device_group"] = json!("neutral.phone");
    entry
}

/// An install root whose Runtime declares `runtime-client` up to `revision`.
fn installed(revision: u64) -> Installed {
    installed_with(revision, vec![handset(PHONE)])
}

/// [`installed`] with two applications of one phone, and one of a phone of its own.
fn shared() -> Installed {
    installed_with(
        APPLY_REVISION,
        vec![member(PHONE), member(BESIDE), handset(ALONE)],
    )
}

/// [`installed`], its selected configuration of the entries `instances`.
fn installed_with(revision: u64, instances: Vec<Value>) -> Installed {
    let temp = TempDir::new().expect("tempdir");
    let (root, state) = (temp.path().join("root"), temp.path().join("state"));
    fs::create_dir_all(root.join("runtime")).expect("the runtime folder");
    fs::create_dir_all(&state).expect("the state root");
    let manifest = json!({"interfaces": {
        "schema_version": "actingcommand.component-interfaces.v1",
        "speaks": {"runtime-client": [18, revision]},
    }});
    fs::write(
        root.join("runtime").join("BUILD-MANIFEST.json"),
        manifest.to_string(),
    )
    .expect("the manifest");
    let configuration = json!({
        "schema_version": "actingcommand.actingd.config.v1",
        "state_root": state,
        "secret_fingerprint_salt": "neutral-secret-0513-hot6",
        "instances": instances,
    });
    fs::write(root.join("actingd.config.json"), configuration.to_string())
        .expect("the selected configuration");
    Installed {
        _temp: temp,
        root,
        state,
    }
}

impl Installed {
    fn configuration(&self) -> PathBuf {
        self.root.join("actingd.config.json")
    }

    /// The configuration file's hash, as the Runtime records and the request names it.
    fn config_sha256(&self) -> String {
        let bytes = fs::read(self.configuration()).expect("the configuration");
        actingcommand_runtime_config::sha256_text(&bytes)
    }

    fn private_entries(&self) -> Vec<fs::DirEntry> {
        let folder = devices::private_folder(&self.state);
        match fs::symlink_metadata(&folder) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
            Err(error) => panic!("inspect the private folder: {error}"),
            Ok(metadata) => assert!(metadata.is_dir(), "the private folder"),
        }
        fs::read_dir(folder)
            .expect("list the private folder")
            .map(|entry| {
                let entry = entry.expect("a folder entry");
                assert!(
                    entry.file_type().expect("entry type").is_file(),
                    "{entry:?}"
                );
                entry
            })
            .collect()
    }

    /// After the command returns, only the live file may be left. Checking an
    /// absence must not acquire a guard or create the folder.
    fn private_file(&self) -> Option<PathBuf> {
        let mut files = self.private_entries();
        assert!(files.len() <= 1, "{files:?}");
        assert!(files.iter().all(|entry| entry.file_name() != WRITER_CLAIM));
        let live = devices::live_sha256(&self.state).expect("check the live file");
        assert_eq!(files.len(), usize::from(live.is_some()), "{files:?}");
        files.pop().map(|entry| entry.path())
    }

    /// Only inside the Runtime callback: the replacement is already readable,
    /// but the writer must still exclude a second change on this state root.
    fn while_asked(&self) -> (PathBuf, DeviceBindings) {
        let files = self.private_entries();
        #[cfg(windows)]
        {
            assert_eq!(files.len(), 2, "{files:?}");
            let claim = files
                .iter()
                .find(|entry| entry.file_name() == WRITER_CLAIM)
                .expect("the Windows writer claim");
            assert_eq!(claim.metadata().expect("claim metadata").len(), 0);
            let denied = fs::File::open(claim.path()).expect_err("the claim is held exclusively");
            // Opening the existing claim for read is distinct from trying to
            // create it. A delete-on-close file can also report pending deletion.
            const ACCESS_DENIED: i32 = 5;
            const SHARING_VIOLATION: i32 = 32;
            const DELETE_PENDING: i32 = 303;
            assert!(
                matches!(
                    denied.raw_os_error(),
                    Some(ACCESS_DENIED | SHARING_VIOLATION | DELETE_PENDING)
                ),
                "unexpected error opening claim: {denied}"
            );
        }
        #[cfg(not(windows))]
        assert_eq!(files.len(), 1, "{files:?}");

        let Err(blocked) = devices::binding_writer(&self.state) else {
            panic!("a second writer entered the callback");
        };
        assert!(
            blocked.is(ActingctlCode::DeviceBindingsWriteFailed),
            "{blocked}"
        );
        let [cause] = blocked.causes() else {
            panic!("one lock failure: {blocked}");
        };
        let cause = cause.outcome();
        assert!(cause.is(ContractCode::ForeignOsError), "{blocked}");
        assert_eq!(cause.value("io_op"), Some(&json!("lock")));
        #[cfg(windows)]
        {
            let claim = fs::canonicalize(devices::private_folder(&self.state))
                .expect("the writer's directory")
                .join(WRITER_CLAIM);
            assert_eq!(cause.value("path"), Some(&json!(text(&claim))));
            assert!(
                cause
                    .value("os_error")
                    .and_then(Value::as_i64)
                    .is_some_and(|n| n != 0),
                "{blocked}"
            );
        }
        // The binding writer names its actual destination even on refusal. Use
        // only the matching entry of this folder, never an arbitrary JSON file.
        let target = blocked
            .value("path")
            .and_then(Value::as_str)
            .expect("binding target");
        let file = files
            .iter()
            .map(fs::DirEntry::path)
            .find(|path| path == Path::new(target))
            .expect("the live binding file");
        assert_ne!(file.file_name().expect("live name"), WRITER_CLAIM);
        let bytes = fs::read(&file).expect("read while the guard is held");
        let bindings = parse_device_bindings(&bytes).expect("the file's own rules");
        (file, bindings)
    }

    fn private_bytes(&self) -> Option<Vec<u8>> {
        self.private_file()
            .map(|path| fs::read(path).expect("read the private file"))
    }

    /// The row of `alias` in the private binding file, if it has one.
    fn row(&self, alias: &str) -> Option<DeviceBinding> {
        parse_device_bindings(&self.private_bytes()?)
            .expect("the file's own rules")
            .get(alias)
            .cloned()
    }

    /// Whether the private binding file binds the handset.
    fn binds(&self) -> bool {
        self.row(PHONE).is_some()
    }

    /// The serials the private binding file binds the three handsets of l4 to.
    fn serials(&self) -> [Option<String>; 3] {
        [PHONE, BESIDE, ALONE].map(|alias| {
            self.row(alias)
                .and_then(|row| row.serial().map(str::to_owned))
        })
    }

    /// The command line `head` against `place`, whose Runtime, asked, answers as `ask` says.
    fn run_at(&self, place: [&str; 2], head: &[&str], ask: &dyn Fn() -> Asked) -> Exit {
        let root = text(&self.root);
        let mut words = head.to_vec();
        words.extend(place);
        words.extend(["--root", root.as_str()]);
        let argv = words.iter().map(OsString::from).collect::<Vec<_>>();
        let listing = |_: &Path, _: u16| AdbRun::Printed(LISTING.to_owned());
        let nothing = |_: &str| -> Option<OsString> { None };
        devices::dispatch_live_in(&argv, &listing, &nothing, &|_: Option<&Path>| ask())
            .expect("devices answers")
    }

    /// [`Self::run_at`] the state root.
    fn run(&self, head: &[&str], ask: &dyn Fn() -> Asked) -> Exit {
        let state = text(&self.state);
        self.run_at(["--state-root", state.as_str()], head, ask)
    }

    /// The Lab's row `devices unbind` of `alias`, as a front answers it whose place is this root.
    fn unbind_row(&self, alias: &str) -> Exit {
        let table = table::operation_table().expect("the operation table");
        let row = table
            .operation("devices unbind")
            .expect("the row devices unbind");
        let place = || Place {
            state_root: Ok(self.state.clone()),
            root: Some(self.root.clone()),
        };
        let caller = Caller {
            place: &place,
            unlocated: "the test's place locates its state root",
            connection: Connection::Connect(Front::Actinglab(Initiator::LabCli)),
            budget: None,
            cursor: CursorBinding::fresh(),
        };
        let params = Map::from_iter([("instance".to_owned(), json!(alias))]);
        core_ops::answer(row, &params, &caller)
    }

    /// What came of asking the Runtime of the state root.
    fn asked(&self) -> Asked {
        self.asked_of(Some(&self.root))
    }

    fn asked_of(&self, root: Option<&Path>) -> Asked {
        let connection = Connection::Connect(Front::Actinglab(Initiator::LabCli));
        binding_apply::ask(root, &self.state, connection)
    }
}

fn text(path: &Path) -> String {
    path.to_str()
        .expect("the temporary folder is UTF-8")
        .to_owned()
}

/// The success line of `exit`: its members but `outcome`.
#[track_caller]
fn answered(exit: &Exit) -> Value {
    assert_eq!(exit.code, 0, "{exit:?}");
    let mut line = exit.line.clone().expect("the line encodes");
    let outcome = line
        .as_object_mut()
        .and_then(|members| members.remove("outcome"))
        .expect("the outcome");
    assert_eq!(outcome["code"], "device_binding_changed");
    line
}

/// The success line of `exit` for a change left to the next start: its members but `outcome` and
/// `not_applied`, and the code of the latter.
#[track_caller]
fn left(exit: &Exit) -> (Value, String) {
    let mut line = answered(exit);
    let why = line
        .as_object_mut()
        .and_then(|members| members.remove("not_applied"))
        .expect("why it was not applied");
    let code = why["code"].as_str().expect("the reason's code").to_owned();
    (line, code)
}

/// The refusal or failure `exit` answers with exit code 1: its code and the file there is now, which are
/// all it says.
#[track_caller]
fn failed_with(exit: &Exit) -> [String; 2] {
    assert_eq!(exit.code, 1, "{exit:?}");
    let line = exit.line.clone().expect("the line encodes");
    let members = line.as_object().expect("an object");
    assert_eq!(members.len(), 2, "{line}");
    assert!(exit.developer.is_some(), "the developer line says what now");
    [&line["outcome"]["code"], &line["binding_file"]]
        .map(|text| text.as_str().expect("a word").to_owned())
}

/// `exit` refuses to unbind one of the two applications of the one phone: it names both, which with the
/// problem is all it says, and its developer line says what to do first.
#[track_caller]
fn refused_together(exit: &Exit) {
    assert_eq!(exit.code, 1, "{exit:?}");
    let line = exit.line.clone().expect("the line encodes");
    assert_eq!(line.as_object().map(Map::len), Some(1), "{line}");
    assert_eq!(line["outcome"]["code"], "device_bindings_invalid");
    let values = &line["outcome"]["values"];
    assert_eq!(values["device_binding_problem"], "group_member_unbound");
    assert_eq!(values["aliases"], json!([PHONE, BESIDE]));
    let text = exit
        .developer
        .as_ref()
        .and_then(|developer| developer.text.as_deref());
    assert!(
        text.is_some_and(|text| text.contains("instance remove")),
        "{text:?}"
    );
}

/// The Runtime's `instance_change_refused` for `problem`.
fn refusal(problem: &str) -> Outcome {
    refusal_by(problem, &[])
}

/// [`refusal`] for `problem`, its causes the errors of the codes `causes`, each the cause of the one
/// before it.
fn refusal_by(problem: &str, causes: &[&str]) -> Outcome {
    let causes = causes.iter().rev().fold(json!([]), |behind, code| {
        json!([{
            "code": code,
            "category": "error",
            "relation": "caused_by",
            "values": {},
            "causes": behind,
        }])
    });
    serde_json::from_value::<OutcomeEnvelope>(json!({
        "schema_version": "actingcommand.outcome.v1",
        "code": "instance_change_refused",
        "category": "error",
        "values": {"instance_change_problem": problem, "alias": PHONE},
        "causes": causes,
    }))
    .expect("a received outcome")
    .into_outcome()
}

#[test]
fn hot6_l1_the_answer_says_whether_the_runtime_took_the_binding() {
    let bound = |further: Value| {
        let mut line = json!({"alias": PHONE, "handle": "usb:7", "model": "Neutral_Phone"});
        for (member, value) in further.as_object().expect("members") {
            line[member] = value.clone();
        }
        line
    };
    let at = installed(APPLY_REVISION);
    let asked = Cell::new(0);
    let once_bound = |answer: Asked| {
        let (at, asked) = (&at, &asked);
        move || {
            let (_, bindings) = at.while_asked();
            assert_eq!(
                bindings.get(PHONE).and_then(DeviceBinding::serial),
                Some(SERIAL),
                "the file holds the binding first"
            );
            asked.set(asked.get() + 1);
            answer.clone()
        }
    };
    let exit = at.run(&BIND, &once_bound(Asked::NoRuntime));
    assert_eq!(answered(&exit), bound(json!({"restart_required": true})));
    assert!(at.binds());
    let exit = at.run(&BIND, &once_bound(Asked::InEffect));
    assert_eq!(
        answered(&exit),
        bound(json!({"restart_required": false, "applied": true, "binding_file": "new"}))
    );
    assert!(at.binds());
    let why = Outcome::new(ActingctlCode::ConfigGenerationMismatch).path(at.configuration());
    let exit = at.run(&BIND, &once_bound(Asked::AtNextStart(why)));
    let (line, why) = left(&exit);
    assert_eq!(why, "config_generation_mismatch");
    assert_eq!(
        line,
        bound(json!({"restart_required": true, "applied": false, "binding_file": "new"}))
    );
    assert_eq!(asked.get(), 3, "asked once each");
    assert!(at.binds());

    let exit = at.run(&UNBIND, &|| {
        let (_, bindings) = at.while_asked();
        assert!(
            bindings.iter().next().is_none(),
            "the file holds no binding first"
        );
        Asked::InEffect
    });
    assert_eq!(
        answered(&exit),
        json!({
            "alias": PHONE,
            "unbound": true,
            "restart_required": false,
            "applied": true,
            "binding_file": "new",
        })
    );
    assert!(!at.binds());
    let empty = at.private_bytes().expect("the unbound file");
    let never = || -> Asked { panic!("nothing is asked") };
    let exit = at.run(&UNBIND, &never);
    assert_eq!(
        answered(&exit),
        json!({"alias": PHONE, "unbound": false, "restart_required": false})
    );
    assert_eq!(at.private_bytes(), Some(empty));
    let candidate = text(&at.configuration());
    let exit = at.run_at(["--config", candidate.as_str()], &BIND, &never);
    assert_eq!(
        answered(&exit),
        bound(json!({"restart_required": true, "config": candidate}))
    );
    assert!(at.binds());
}

#[test]
fn hot6_l2_a_phone_somebody_has_puts_the_file_back_and_no_answer_keeps_it() {
    let in_use = || Asked::InUse(refusal("instance_not_quiet"));
    let no_start = || Asked::NoStartTakes(refusal("candidate_invalid"));
    let restored = ["instance_change_refused", "restored"];

    for refused in [&in_use as &dyn Fn() -> Asked, &no_start] {
        // The file was not there: put back, it binds nothing.
        let at = installed(APPLY_REVISION);
        let exit = at.run(&BIND, refused);
        assert_eq!(failed_with(&exit), restored);
        assert!(!at.binds());

        answered(&at.run(&BIND, &|| Asked::InEffect));
        let before = at.private_bytes().expect("the file binds the phone");
        for head in [&UNBIND[..], &BIND[..]] {
            let exit = at.run(head, refused);
            assert_eq!(failed_with(&exit), restored, "{head:?}");
            assert_eq!(at.private_bytes().as_ref(), Some(&before), "{head:?}");
        }

        // Another hand changes the file while the Runtime is asked: it is that hand's.
        let mut others = before;
        others.push(b'\n');
        let exit = at.run(&UNBIND, &|| {
            // Even during the live call a cooperating writer cannot enter. A manual edit
            // of the child file is still possible and must never be undone as ours.
            let (file, bindings) = at.while_asked();
            assert!(
                bindings.iter().next().is_none(),
                "the unbind precedes the manual edit"
            );
            fs::write(file, &others).expect("another hand's file");
            refused()
        });
        assert_eq!(
            failed_with(&exit),
            ["instance_change_refused", "changed_elsewhere"]
        );
        assert_eq!(at.private_bytes().as_ref(), Some(&others));
        drop(devices::binding_writer(&at.state).expect("the writer was released"));

        let lost = || Asked::Unknown(Outcome::new(ClientCode::RuntimeConnectFailed));
        let exit = at.run(&UNBIND, &lost);
        assert_eq!(failed_with(&exit), ["runtime_connect_failed", "new"]);
        assert!(!at.binds(), "the file keeps the change");
    }
}

/// The Runtime's answer to the read of its selection, the whole one or by its key as the request says: the
/// file whose hash is `config_sha256`.
fn selects(
    config_sha256: String,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let RuntimeOperation::RuntimeFactSnapshot { key_prefixes } = request.operation() else {
            panic!("a read of the facts: {:?}", request.operation());
        };
        let records_total = key_prefixes.is_some().then_some(1);
        let selection = ConfigSelection {
            config_generation: None,
            config_sha256,
            defaults_sha256: actingcommand_runtime_config::shipped_defaults_sha256(),
        };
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
                    records: vec![selection.to_fact_record(1, OriginModule::Runtime)],
                },
                config_version: Some(4),
                records_total,
            },
        )
    }
}

/// The apply of the file whose hash is `config_sha256`, no candidate and no dry run, answered by
/// `answer`.
fn applies(
    config_sha256: String,
    answer: impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        assert_eq!(
            *request.operation(),
            RuntimeOperation::ApplyInstanceChange {
                config_sha256,
                part: None,
                dry_run: false,
                with_paused_tasks: false,
                with_device: false,
                expected_binding: None,
                expected_group_binding: None,
            }
        );
        answer(request)
    }
}

/// The handset's change in its binding, applied.
fn bound_anew(
    config_sha256: String,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let instance_id = *IdentifierIssuer::new()
            .expect("identifier issuer")
            .mint_instance_id()
            .expect("instance id")
            .transport();
        ScriptedAnswer::completed(
            request,
            RuntimeResult::InstanceChangeApplied {
                change: InstanceChange {
                    dry_run: false,
                    config_sha256,
                    kind: InstanceChangeKind::Change,
                    instance_alias: Some(PHONE.to_owned()),
                    instance_id: Some(instance_id),
                    changed_members: vec![DEVICE_BINDING_MEMBER.to_owned()],
                    paused_tasks: Vec::new(),
                    device: None,
                },
            },
        )
    }
}

/// The Runtime's `refusal` of the change, in `state`.
fn refuses(
    state: RuntimeReceiptState,
    refusal: Outcome,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        ScriptedAnswer::failed(
            request,
            state,
            RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
                .with_receipt_values(refusal),
        )
    }
}

/// What `asking` came to with the Runtime of `at` scripted as `connection`, and the kinds of the
/// requests its one connection received after the handshake.
fn with_runtime<T>(
    at: &Installed,
    connection: ScriptedConnection,
    asking: impl FnOnce() -> T,
) -> (T, Vec<Kind>) {
    let runtime = ScriptedRuntime::start(&at.state, move |_| vec![connection]);
    let asked = asking();
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    let [connection] = &record.connections[..] else {
        panic!("one connection, not {}", record.connections.len());
    };
    let kinds = connection
        .requests
        .iter()
        .map(|request| request.operation().kind())
        .collect::<Vec<_>>();
    assert_eq!(kinds[..2], HANDSHAKE);
    (asked, kinds[2..].to_vec())
}

#[test]
fn hot6_l3_the_runtime_is_asked_to_take_the_file_it_uses_and_no_other() {
    let both = [Kind::RuntimeFactSnapshot, Kind::ApplyInstanceChange];
    // The first Runtime that serves the request, whose facts are read whole, and one read by keys.
    for revision in [APPLY_REVISION, FACT_PREFIX_REVISION] {
        let at = installed(revision);
        let in_use = at.config_sha256();
        let taken = ScriptedConnection::new()
            .request(selects(in_use.clone()))
            .request(applies(in_use.clone(), bound_anew(in_use)));
        let (asked, sent) = with_runtime(&at, taken, || at.asked());
        assert!(matches!(asked, Asked::InEffect), "{revision}: {asked:?}");
        assert_eq!(sent, both, "{revision}");
    }

    let at = installed(FACT_PREFIX_REVISION);
    let in_use = at.config_sha256();
    let scripted = || ScriptedConnection::new().request(selects(in_use.clone()));

    let refused = |refusal: Outcome| {
        let connection = scripted().request(applies(
            in_use.clone(),
            refuses(RuntimeReceiptState::Denied, refusal),
        ));
        let (asked, sent) = with_runtime(&at, connection, || at.asked());
        assert_eq!(sent, both, "{asked:?}");
        asked
    };
    // Somebody has the phone: no fence is among the causes, whatever else is.
    let unfenced: [&[&str]; 2] = [&[], &["lease_busy"]];
    for causes in unfenced {
        let asked = refused(refusal_by("instance_not_quiet", causes));
        assert!(
            matches!(&asked, Asked::InUse(why) if why.code().as_str() == "instance_change_refused"),
            "{causes:?}: {asked:?}"
        );
    }
    // A fence, the refusal's cause or one below it, is why the next start takes the file.
    let fenced: [&[&str]; 2] = [&[FENCED], &["backend_operation_failed", FENCED]];
    for causes in fenced {
        let asked = refused(refusal_by("instance_not_quiet", causes));
        assert!(
            matches!(&asked, Asked::AtNextStart(why) if why.code().as_str() == FENCED),
            "{causes:?}: {asked:?}"
        );
    }
    let asked = refused(refusal_by(
        "candidate_invalid",
        &["device_group_config_invalid"],
    ));
    assert!(
        matches!(&asked, Asked::NoStartTakes(why)
            if why.code().as_str() == "instance_change_refused" && why.causes().len() == 1),
        "{asked:?}"
    );
    let asked = refused(refusal("unsupported_change"));
    assert!(
        matches!(&asked, Asked::AtNextStart(why)
            if why.code().as_str() == "instance_change_refused"),
        "{asked:?}"
    );
    let failing = scripted().request(applies(
        in_use.clone(),
        refuses(RuntimeReceiptState::Failed, refusal("instance_not_quiet")),
    ));
    let (asked, _) = with_runtime(&at, failing, || at.asked());
    assert!(matches!(asked, Asked::Unknown(_)), "{asked:?}");

    // The configuration file is not the one the Runtime uses: nothing of it is taken in use.
    let other = ScriptedConnection::new().request(selects(format!("sha256:{}", "5a".repeat(32))));
    let (asked, sent) = with_runtime(&at, other, || at.asked());
    assert!(
        matches!(&asked, Asked::AtNextStart(why)
            if why.is(ActingctlCode::ConfigGenerationMismatch)),
        "{asked:?}"
    );
    assert_eq!(sent, [Kind::RuntimeFactSnapshot]);

    // A Runtime that does not serve the request, and one whose install root is not known.
    let older = installed(APPLY_REVISION - 1);
    let unserved = |at: &Installed, root: Option<&Path>| {
        let (asked, sent) = with_runtime(at, ScriptedConnection::new(), || at.asked_of(root));
        assert!(
            matches!(&asked, Asked::AtNextStart(why)
                if why.is(ClientCode::RuntimeOperationUnsupported)),
            "{asked:?}"
        );
        assert!(sent.is_empty(), "{sent:?}");
    };
    unserved(&older, Some(&older.root));
    unserved(&at, None);

    // No Runtime was ever there, and one that is gone.
    let nobody = installed(APPLY_REVISION);
    assert!(matches!(nobody.asked(), Asked::NoRuntime));
    assert!(matches!(at.asked(), Asked::NoRuntime));
}

#[test]
fn hot6_l4_a_bind_of_one_application_moves_its_phones_whole_group() {
    let at = shared();
    let on = |serials: [Option<&str>; 3]| serials.map(|serial| serial.map(str::to_owned));
    let line = |alias: &str, handle: &str, further: Value| {
        let mut line = json!({"alias": alias, "handle": handle, "model": "Neutral_Phone"});
        for (member, value) in further.as_object().expect("members") {
            line[member] = value.clone();
        }
        line
    };

    // The group first bound by one of them, then moved to the other phone by the other: two rows of the file
    // in use differ, which the Runtime leaves to its next start.
    for (alias, handle, beside, serial) in [
        (PHONE, "usb:7", BESIDE, SERIAL),
        (BESIDE, "usb:8", PHONE, SERIAL_OTHER),
    ] {
        let exit = at.run(&["devices", "bind", alias, handle], &|| {
            let (_, bindings) = at.while_asked();
            assert_eq!(bindings.iter().count(), 2);
            let actual = [PHONE, BESIDE, ALONE]
                .map(|name| bindings.get(name).and_then(DeviceBinding::serial));
            assert_eq!(actual, [Some(serial), Some(serial), None]);
            Asked::AtNextStart(refusal("unsupported_change"))
        });
        assert_eq!(at.serials(), on([Some(serial), Some(serial), None]));
        let (said, why) = left(&exit);
        assert_eq!(why, "instance_change_refused");
        let further = json!({
            "changed_aliases": [alias, beside],
            "restart_required": true,
            "applied": false,
            "binding_file": "new",
        });
        assert_eq!(said, line(alias, handle, further));
    }

    // Bound to the phone they have again: its own row alone is new, which a Runtime takes at once.
    let beside = at.row(BESIDE).expect("the other's row");
    let exit = at.run(&["devices", "bind", PHONE, "usb:8"], &|| Asked::InEffect);
    let taken = json!({"restart_required": false, "applied": true, "binding_file": "new"});
    assert_eq!(answered(&exit), line(PHONE, "usb:8", taken.clone()));
    assert_eq!(at.row(BESIDE), Some(beside));

    // An application of no group, on a phone of its own.
    let exit = at.run(&["devices", "bind", ALONE, "usb:7"], &|| Asked::InEffect);
    assert_eq!(answered(&exit), line(ALONE, "usb:7", taken));
    let other = Some(SERIAL_OTHER);
    assert_eq!(at.serials(), on([other, other, Some(SERIAL)]));
}

#[test]
fn hot6_l5_a_fence_of_the_phone_before_leaves_the_new_file_and_no_other_refusal_does() {
    let at = installed(APPLY_REVISION);
    answered(&at.run(&BIND, &|| Asked::InEffect));
    let before = at.private_bytes().expect("the file binds the phone");
    let in_use = at.config_sha256();
    let unbind_refused = |refusal: Outcome| {
        let connection = ScriptedConnection::new()
            .request(selects(in_use.clone()))
            .request(applies(
                in_use.clone(),
                refuses(RuntimeReceiptState::Denied, refusal),
            ));
        let (exit, sent) = with_runtime(&at, connection, || at.run(&UNBIND, &|| at.asked()));
        assert_eq!(sent, [Kind::RuntimeFactSnapshot, Kind::ApplyInstanceChange]);
        exit
    };

    for (refusal, cause) in [
        (refusal("instance_not_quiet"), None),
        (
            refusal_by("candidate_invalid", &["device_group_config_invalid"]),
            Some("device_group_config_invalid"),
        ),
    ] {
        let exit = unbind_refused(refusal);
        assert_eq!(
            failed_with(&exit),
            ["instance_change_refused", "restored"],
            "{cause:?}"
        );
        let line = exit.line.expect("the line encodes");
        assert_eq!(line["outcome"]["causes"][0]["code"].as_str(), cause);
        assert_eq!(at.private_bytes().as_ref(), Some(&before), "{cause:?}");
    }

    let exit = unbind_refused(refusal_by("instance_not_quiet", &[FENCED]));
    let (line, why) = left(&exit);
    assert_eq!(why, FENCED);
    assert_eq!(
        line,
        json!({
            "alias": PHONE,
            "unbound": true,
            "restart_required": true,
            "applied": false,
            "binding_file": "new",
        })
    );
    assert!(!at.binds(), "the next start reads the new file");
}

#[test]
fn hot6_l6_an_unbind_of_one_of_a_phones_applications_writes_nothing_and_asks_nobody() {
    // A file that binds neither of the two: the configuration alone says that one phone has both.
    let at = shared();
    refused_together(&at.unbind_row(PHONE));
    assert_eq!(at.private_file(), None);

    for (alias, handle) in [(PHONE, "usb:7"), (ALONE, "usb:8")] {
        answered(&at.run(&["devices", "bind", alias, handle], &|| Asked::NoRuntime));
    }
    let before = at.private_bytes().expect("the file binds the three");
    let refused = |case: &str| {
        for alias in [PHONE, BESIDE] {
            refused_together(&at.unbind_row(alias));
            assert_eq!(
                at.private_bytes().as_ref(),
                Some(&before),
                "{case}: {alias}"
            );
        }
    };
    refused("no Runtime");
    let runtime = ScriptedRuntime::start(&at.state, |_| Vec::new());
    refused("a Runtime");
    let record = runtime.finish();
    assert!(
        record.connections.is_empty() && record.unscripted.is_empty(),
        "nobody is asked: {record:?}"
    );

    // The one application of a phone is unbound as before; the Runtime is gone.
    assert_eq!(
        answered(&at.unbind_row(ALONE)),
        json!({"alias": ALONE, "unbound": true, "restart_required": true})
    );
    let kept = Some(SERIAL.to_owned());
    assert_eq!(at.serials(), [kept.clone(), kept, None]);
}

#[test]
fn hot6_l7_where_no_configuration_reads_the_file_says_which_applications_one_phone_has() {
    let at = shared();
    for (alias, handle) in [(PHONE, "usb:7"), (ALONE, "usb:8")] {
        answered(&at.run(&["devices", "bind", alias, handle], &|| Asked::NoRuntime));
    }
    let before = at.private_bytes().expect("the file binds the three");
    let unbound = json!({"alias": ALONE, "unbound": true, "restart_required": true});

    // The configuration there is does not decode: said beside an unbind that goes on.
    fs::write(at.configuration(), "neutral").expect("a configuration that does not decode");
    let never = || -> Asked { panic!("nothing is asked") };
    refused_together(&at.run(&UNBIND, &never));
    assert_eq!(at.private_bytes().as_ref(), Some(&before));
    let mut line = answered(&at.run(&["devices", "unbind", ALONE], &|| Asked::NoRuntime));
    let warnings = line
        .as_object_mut()
        .and_then(|members| members.remove("warnings"))
        .expect("why the configuration was not read");
    assert_eq!(warnings.as_array().map(Vec::len), Some(1), "{warnings}");
    assert_eq!(warnings[0]["outcome"]["code"], "config_decode_failed");
    assert_eq!(line, unbound);

    // No install root, so no configuration there: nothing to say of it.
    let file = at.private_file().expect("the private file");
    fs::write(file, &before).expect("the file as it was");
    let state = text(&at.state);
    let rootless = |alias: &str| {
        let argv = ["devices", "unbind", alias, "--state-root", state.as_str()].map(OsString::from);
        let listing = |_: &Path, _: u16| AdbRun::Printed(LISTING.to_owned());
        let nothing = |_: &str| -> Option<OsString> { None };
        devices::dispatch_in(&argv, &listing, &nothing).expect("devices answers")
    };
    refused_together(&rootless(BESIDE));
    assert_eq!(at.private_bytes().as_ref(), Some(&before));
    assert_eq!(answered(&rootless(ALONE)), unbound);
}

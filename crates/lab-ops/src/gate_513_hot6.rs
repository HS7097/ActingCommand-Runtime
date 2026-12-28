// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 hot slice 6 (since 0.12.200; contracts/device-binding.md, "Choosing a device"): `devices
// bind` and `devices unbind` against the state root ask the Runtime that runs there to take the binding
// they wrote. adb's listing is scripted (one phone on USB, a made-up serial), the Runtime is the runtime
// client's scripted one (loopback, a temporary state root) or a scripted answer. No device, no adb, no
// clock read here.
// - hot6_l1: the answer by what came of asking: no Runtime there, the line of before exactly; taken in
//   use, `restart_required` false and `applied` true; left to the next start, `applied` false and
//   `not_applied` why. The file holds the change when the Runtime is asked, once a change; an unbind that
//   finds no binding, and a bind against a candidate, ask nothing.
// - hot6_l2: refused while somebody has the phone, the file is as it was before, byte for byte, one that was
//   not there binding nothing, and the refusal is the answer, exit 1; a file another hand changed meanwhile
//   is left as it is. No answer: the client's failure, exit 1, and the file keeps the change.
// - hot6_l3: what is asked of a Runtime: its selection of the configuration read first, then the apply of
//   that file, no dry run; its answer, its two kinds of refusal and a failed one told apart. A file that is
//   not the one in use, an older Runtime, one whose install root is not known: no apply is sent. No Runtime
//   there: nothing.

use crate::binding_apply::{self, APPLY_REVISION, Asked};
use crate::cli_line::Exit;
use crate::codes::ActingctlCode;
use crate::devices::{self, AdbRun};
use crate::front::{Connection, Front};
use crate::initiator::Initiator;
use crate::runtime_facts::FACT_PREFIX_REVISION;
use actingcommand_contract::outcome::{Outcome, OutcomeEnvelope};
use actingcommand_contract::{
    ConfigSelection, DEVICE_BINDING_MEMBER, IdentifierIssuer, InstanceChange, InstanceChangeKind,
    OriginModule, RUNTIME_FACT_SCHEMA_VERSION, RuntimeErrorCode, RuntimeErrorProjection,
    RuntimeFactSnapshot, RuntimeOperation, RuntimeOperationKind as Kind, RuntimeReceiptState,
    RuntimeRequest, RuntimeResult, parse_device_bindings,
};
use actingcommand_runtime_client::ClientCode;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedRuntime,
};
use serde_json::{Value, json};
use std::cell::Cell;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The handset of the selected configuration.
const PHONE: &str = "neutral.hot6-a";
/// adb's listing: one device on USB, transport id 7.
const LISTING: &str = "List of devices attached\n\
    TESTSERIAL5136         device usb:1-1 product:neutral model:Neutral_Phone device:neutral transport_id:7\n\n";
const BIND: [&str; 4] = ["devices", "bind", PHONE, "usb:7"];
const UNBIND: [&str; 3] = ["devices", "unbind", PHONE];
/// The handshake of every connection.
const HANDSHAKE: [Kind; 2] = [Kind::Health, Kind::BindChannel];

/// An install root with its selected configuration and its Runtime's manifest, and a state root.
struct Installed {
    /// Kept so that the folders live as long as the test.
    _temp: TempDir,
    root: PathBuf,
    state: PathBuf,
}

/// An install root whose Runtime declares `runtime-client` up to `revision`.
fn installed(revision: u64) -> Installed {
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
        "instances": [{"alias": PHONE, "device": {"kind": "handset"}}],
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

    /// The private binding file: the one file of the state root's private folder, if there is one.
    fn private_file(&self) -> Option<PathBuf> {
        let folder = self.state.join("private");
        if !folder.exists() {
            return None;
        }
        let mut files = fs::read_dir(&folder)
            .expect("list the private folder")
            .map(|entry| entry.expect("a folder entry").path())
            .collect::<Vec<_>>();
        assert!(files.len() <= 1, "{files:?}");
        files.pop()
    }

    fn private_bytes(&self) -> Option<Vec<u8>> {
        self.private_file()
            .map(|path| fs::read(path).expect("read the private file"))
    }

    /// Whether the private binding file binds the handset.
    fn binds(&self) -> bool {
        self.private_bytes().is_some_and(|bytes| {
            parse_device_bindings(&bytes)
                .expect("the file's own rules")
                .get(PHONE)
                .is_some()
        })
    }

    /// The command line `head` against `place`, whose Runtime, asked, answers as `ask` says.
    fn run_at(&self, place: [&str; 2], head: &[&str], ask: &dyn Fn() -> Asked) -> Exit {
        let root = text(&self.root);
        let mut words = head.to_vec();
        words.extend(place);
        if head[1] == devices::BIND {
            words.extend(["--root", root.as_str()]);
        }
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

/// The code of the refusal or failure `exit` answers, alone, with exit code 1.
#[track_caller]
fn failed_with(exit: &Exit) -> String {
    assert_eq!(exit.code, 1, "{exit:?}");
    let line = exit.line.clone().expect("the line encodes");
    let members = line.as_object().expect("an object");
    assert_eq!(members.len(), 1, "{line}");
    assert!(exit.developer.is_some(), "the developer line says what now");
    line["outcome"]["code"]
        .as_str()
        .expect("the outcome's code")
        .to_owned()
}

/// The Runtime's `instance_change_refused` for `problem`.
fn refusal(problem: &str) -> Outcome {
    serde_json::from_value::<OutcomeEnvelope>(json!({
        "schema_version": "actingcommand.outcome.v1",
        "code": "instance_change_refused",
        "category": "error",
        "values": {"instance_change_problem": problem, "alias": PHONE},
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
            assert!(at.binds(), "the file holds the binding first");
            asked.set(asked.get() + 1);
            answer.clone()
        }
    };
    let exit = at.run(&BIND, &once_bound(Asked::NoRuntime));
    assert_eq!(answered(&exit), bound(json!({"restart_required": true})));
    let exit = at.run(&BIND, &once_bound(Asked::InEffect));
    assert_eq!(
        answered(&exit),
        bound(json!({"restart_required": false, "applied": true}))
    );
    let why = Outcome::new(ActingctlCode::ConfigGenerationMismatch);
    let exit = at.run(&BIND, &once_bound(Asked::AtNextStart(why)));
    let mut line = answered(&exit);
    let not_applied = line
        .as_object_mut()
        .and_then(|members| members.remove("not_applied"))
        .expect("why it was not applied");
    assert_eq!(not_applied["code"], "config_generation_mismatch");
    assert_eq!(
        line,
        bound(json!({"restart_required": true, "applied": false}))
    );
    assert_eq!(asked.get(), 3, "asked once each");

    let exit = at.run(&UNBIND, &|| {
        assert!(!at.binds(), "the file holds no binding first");
        Asked::InEffect
    });
    assert_eq!(
        answered(&exit),
        json!({"alias": PHONE, "unbound": true, "restart_required": false, "applied": true})
    );
    let never = || -> Asked { panic!("nothing is asked") };
    let exit = at.run(&UNBIND, &never);
    assert_eq!(
        answered(&exit),
        json!({"alias": PHONE, "unbound": false, "restart_required": false})
    );
    let candidate = text(&at.configuration());
    let exit = at.run_at(["--config", candidate.as_str()], &BIND, &never);
    assert_eq!(
        answered(&exit),
        bound(json!({"restart_required": true, "config": candidate}))
    );
}

#[test]
fn hot6_l2_a_phone_somebody_has_puts_the_file_back_and_no_answer_keeps_it() {
    let in_use = || Asked::InUse(refusal("instance_not_quiet"));

    // The file was not there: put back, it binds nothing.
    let at = installed(APPLY_REVISION);
    let exit = at.run(&BIND, &in_use);
    assert_eq!(failed_with(&exit), "instance_change_refused");
    assert!(!at.binds());

    answered(&at.run(&BIND, &|| Asked::InEffect));
    let before = at.private_bytes().expect("the file binds the phone");
    for head in [&UNBIND[..], &BIND[..]] {
        let exit = at.run(head, &in_use);
        assert_eq!(failed_with(&exit), "instance_change_refused", "{head:?}");
        assert_eq!(at.private_bytes().as_ref(), Some(&before), "{head:?}");
    }

    // Another hand changes the file while the Runtime is asked: it is that hand's.
    let mut others = before;
    others.push(b'\n');
    let exit = at.run(&UNBIND, &|| {
        let file = at.private_file().expect("the private file");
        fs::write(file, &others).expect("another hand's file");
        in_use()
    });
    assert_eq!(failed_with(&exit), "instance_change_refused");
    assert_eq!(at.private_bytes().as_ref(), Some(&others));

    let lost = || Asked::Unknown(Outcome::new(ClientCode::RuntimeConnectFailed));
    let exit = at.run(&UNBIND, &lost);
    assert_eq!(failed_with(&exit), "runtime_connect_failed");
    assert!(!at.binds(), "the file keeps the change");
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
                },
            },
        )
    }
}

/// The Runtime's refusal of the change for `problem`, in `state`.
fn refuses(
    state: RuntimeReceiptState,
    problem: &'static str,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        ScriptedAnswer::failed(
            request,
            state,
            RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
                .with_receipt_values(refusal(problem)),
        )
    }
}

/// What `asking` came to with the Runtime of `at` scripted as `connection`, and the kinds of the
/// requests its one connection received after the handshake.
fn with_runtime(
    at: &Installed,
    connection: ScriptedConnection,
    asking: impl FnOnce() -> Asked,
) -> (Asked, Vec<Kind>) {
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

    let refused = |problem| {
        let connection = scripted().request(applies(
            in_use.clone(),
            refuses(RuntimeReceiptState::Denied, problem),
        ));
        let (asked, sent) = with_runtime(&at, connection, || at.asked());
        assert_eq!(sent, both, "{problem}");
        asked
    };
    let asked = refused("instance_not_quiet");
    assert!(
        matches!(&asked, Asked::InUse(why) if why.code().as_str() == "instance_change_refused"),
        "{asked:?}"
    );
    for problem in ["unsupported_change", "candidate_invalid"] {
        let asked = refused(problem);
        assert!(
            matches!(&asked, Asked::AtNextStart(why)
                if why.code().as_str() == "instance_change_refused"),
            "{problem}: {asked:?}"
        );
    }
    let failing = scripted().request(applies(
        in_use.clone(),
        refuses(RuntimeReceiptState::Failed, "instance_not_quiet"),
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

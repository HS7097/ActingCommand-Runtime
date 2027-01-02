// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513, an application moved between an emulator and a handset while the Runtime runs (since
// 0.12.201; contracts/install-cli.md, "Between an emulator and a handset without a restart"), the Lab's
// half: the rescue module's `instance device` on fake roots with two emulator applications, one of them
// naming a display layout and an execution section, and a phone adb lists. The fake Runtime declares the
// revision that answers devices and answers as `FakeChange` says; `FakeChange::Moved` takes the change as
// the real one does: an apply only of an application something holds, and only once the private binding
// file goes with the entry. The helpers are `gate_513_b1_3b`'s.
// - `swap_t1_there_and_back_holds_the_application_and_gives_both_files_again`: held before a file is
//   moved and left held, no restart, the binding file first on the way there and last on the way back;
//   what the answer says; both files byte for byte after there and back;
// - `swap_t2_a_runtime_that_does_not_take_it_restarts_as_before`: refused by the dry run, not known to it
//   or not answered: files, journals, requests and answer are those of a Runtime that is not asked, but
//   for the dry run itself; --hot-only instead refuses before a hold;
// - `swap_t3_every_stop_goes_on_and_goes_back`: after each step, and between the two renames of the
//   binding file: no handset is ever left without its row, `op resume` ends the change with the pause
//   kept, `undo` puts both files back and hands the pause back, and offline recovery never advances;
// - `swap_t4_a_refused_apply_puts_both_files_back_and_ends_its_own_pause_alone`: and says the way on; an
//   application another change left waiting stays held, the moved one too when it was held before;
// - `swap_t5_an_apply_refused_unsupported_restarts_with_the_same_files`: --hot-only stops after
//   putting the files back and handing back only its own pause;
// - `swap_t6_an_apply_without_an_answer_is_settled_by_op_resume_or_undo`: in use, sent again after the
//   pause was lifted, refused, with no Runtime, and undone;
// - `swap_t7_another_hands_file_that_has_the_change_keeps_the_pause`: one that has not lets it go;
// - `swap_t8_what_is_refused_before_a_file_is_moved_leaves_everything_as_it_was`;
// - `swap_t9_config_restore_and_another_phone_restart_as_before`;
// - `swap_t10_a_pause_lost_with_the_change_fails_the_checks`;
// - `swap_t11_another_partys_pause_is_neither_taken_nor_ended`.
// Workflow #518: the same stops, refusals and recovery paths for a private-only handset
// binding, including a named group changed in one operation. Its unchanged configuration
// is never proof of an apply.
// - `swap_t12_a_binding_whose_runtime_is_gone_is_settled_by_the_next_or_taken_back` (since 0.12.205):
//   such a change once the Runtime it asked is gone;
// - `swap_t13_a_binding_another_runtime_was_started_on_since_stays` (since 0.12.205): and once another
//   ran on its file and is gone too; an undo that stopped half way before that; and a recorded success
//   whose own Runtime uses other settings by now, which a restart lets end.
// The machine is the fake host of `fixture.rs`: no device, no emulator, no sleep; every serial is made up.

use super::fixture::{
    FakeChange, FakeHost, MOVED_MEMBERS, OnceHook, OwnerRun, change_refused, refused, sha256_hex,
    write_json, write_owners,
};
use super::gate_437_ag2::binding_file;
use super::gate_513_b1_3b::{
    ID_A, ID_B, OTHER, PERSON, TARGET, config_of, file_hash, journal_of, journals, link_of,
    new_journals, request_words, rescue_line, running, step_kinds, step_named, step_names, step_of,
    top_code, top_value, unfinished,
};
use super::host::RunningImage;
use super::runtime::{BindingDelivery, BindingSession};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    CorrelationId, DeviceSystem, HandsetBindingExpectation, HandsetBindingFile,
    HandsetBindingTarget, HandsetGroupBindingExpectation, HandsetGroupSource, IdentifierIssuer,
    InstanceDeviceChange, InstanceDeviceKind, InstanceDeviceView, InstanceId, OwnerEpoch,
    RequestId, RuntimeHandsetBinding, TerminalEvent, handset_registry_sha256,
};
use actingcommand_lab_ops::devices::{
    self as phones, AcibCall, AcibRun, AdbRun, Against, AliasRow, AndroidBinding, BindingSnapshot,
    BindingWriter, ListRequest, PreparedBinding, handset_in, row_of,
};
use actingcommand_runtime_client::HandsetBindingTerminal;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use tempfile::TempDir;

const CONFIG: &str = "actingd.config.json";
const GAME: &str = "neutral-game";
const SERVER: &str = "neutral-server";
const APPLICATION: &str = "neutral.application";
const GROUP: &str = "device.phone";
const GROUP_CALLS: [&str; 5] = [
    "group stage",
    "group dry run",
    "group prepare",
    "submit",
    "terminal",
];
const LISTING: &str = "List of devices attached\n\
    NEUTRALSERIAL0201      device usb:1-1 model:Neutral_Phone transport_id:7\n\n";
const OTHER_LISTING: &str = "List of devices attached\n\
    NEUTRALSERIAL0202      device usb:1-2 model:Neutral_Phone transport_id:8\n\n";
const NO_DEVICE: &str = "List of devices attached\n\n";
/// The pause of a changed device, and a takeover's hold with its deadline.
const HELD: &str = "instance.device_changed";
const TAKEOVER: &str = "lab-takeover-1900000000000";
const DUE: u64 = 1_900_000_000_000;
/// The `runtime-client` range of a Runtime that answers devices, and of one before it, which is not
/// asked.
const ASKED: [u64; 2] = [12, 46];
const NOT_ASKED: [u64; 2] = [12, 45];
/// The steps of either move: the pause, the two stages, then these.
const FIRST_SWAP: usize = 4;
const SECOND_SWAP: usize = 5;
/// The members of the entry that say how its screen is read.
const SCREEN: [&str; 2] = ["display_layout", "execution"];

/// Which way the application is moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    ToPhone,
    Back,
}

/// A root of [`running`] in the module's encoding whose applications name [`APPLICATION`], [`TARGET`]'s
/// entry also [`SCREEN`], its game root declaring that application, and whose adb lists one phone. A
/// second take of the writer lock by one command would wait a second and fail.
fn phone_root(base: &Path, name: &str, host: &FakeHost, client: [u64; 2]) -> PathBuf {
    let root = running(base, name, host, client);
    let packs = base.join(format!("{name}-packs"));
    let mut config = config_of(&root);
    config["standard_packs"] = json!({"root": packs});
    config["install"] = json!({"lock_wait_ms": 1000});
    for entry in config["instances"].as_array_mut().expect("the entries") {
        entry["application_id"] = json!(APPLICATION);
    }
    config["instances"][0]["display_layout"] = json!({"neutral": "layout"});
    config["instances"][0]["execution"] = json!({"neutral": "execution"});
    let mut bytes = serde_json::to_vec_pretty(&config).expect("JSON");
    bytes.push(b'\n');
    fs::write(root.join(CONFIG), bytes).expect("the configuration");
    let game_root = packs.join(GAME);
    fs::create_dir_all(&game_root).expect("the game root");
    write_json(
        &game_root.join("bundle.json"),
        &json!({
            "schema_version": "actingcommand.bundle.v4",
            "game": GAME,
            "packs": [{
                "package_id": "neutral.pack",
                "server": SERVER,
                "entry_task_id": "neutral.entry",
                "path": "packs/neutral.pack",
                "file_count": 1,
                "byte_count": 2,
            }],
        }),
    );
    write_json(
        &game_root.join("applications.json"),
        &json!({
            "schema_version": "actingcommand.applications.v1",
            "game": GAME,
            "servers": {SERVER: {"application_id": APPLICATION}},
        }),
    );
    *host.adb_listing.borrow_mut() = Some(LISTING.to_owned());
    *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
    root
}

/// The bytes of the two files: the configuration's and the binding file's, none while it is not there.
fn files(root: &Path) -> (Vec<u8>, Option<Vec<u8>>) {
    (
        fs::read(root.join(CONFIG)).expect("the configuration"),
        binding_file(root).map(|file| fs::read(file).expect("the binding file")),
    )
}

/// Whether the configuration has a handset [`TARGET`], and whether the binding file has a row of it.
fn on_phone(root: &Path) -> (bool, bool) {
    let handset = handset_in(&root.join(CONFIG), TARGET).expect("the entries");
    let row = binding_file(root).map_or(AliasRow::Absent, |file| {
        row_of(&file, TARGET).expect("the rows")
    });
    (handset, row != AliasRow::Absent)
}

/// The key `devices` lists the phone of `listing` by under the installation's own secret.
fn phone_key(root: &Path, listing: &str) -> String {
    let against = Against::Candidate(root.join(CONFIG));
    let request = ListRequest {
        against: &against,
        root: Some(root),
        key_salt: None,
        unlocated: None,
    };
    let listed = actingcommand_lab_ops::devices::list_with_acib(
        &request,
        None,
        &|_: &Path, _: u16| AdbRun::Printed(listing.to_owned()),
        &|_: &Path, _: &AcibCall| {
            AcibRun::NotStarted(std::io::Error::from(std::io::ErrorKind::NotFound))
        },
    )
    .expect("the listing");
    listed["devices"][0]["device_key"]
        .as_str()
        .expect("the phone's key")
        .to_owned()
}

/// `instance device` of [`TARGET`] to the phone of `listing` with the touch backend `touch`.
fn phone_params(root: &Path, listing: &str, touch: &str) -> Value {
    json!({
        "alias": TARGET,
        "handset": "android",
        "device_key": phone_key(root, listing),
        "touch_backend": touch,
        "capture_backend": "adb",
    })
}

/// `instance device` of [`TARGET`]: to the listed phone, or back by its restore form.
fn change(host: &FakeHost, root: &Path, way: Way) -> (Value, u8) {
    change_with(host, root, way, false)
}

fn change_with(host: &FakeHost, root: &Path, way: Way, hot_only: bool) -> (Value, u8) {
    let mut params = match way {
        Way::ToPhone => phone_params(root, LISTING, "adb_shell_input"),
        Way::Back => json!({"alias": TARGET, "restore": true}),
    };
    if hot_only {
        params["hot_only"] = json!(true);
    }
    rescue_line(host, root, "instance device", params)
}

/// The command of [`change`] again, as an answer names it: no device key is kept.
fn again(way: Way) -> Value {
    match way {
        Way::ToPhone => json!(["instance", "device", TARGET]),
        Way::Back => json!(["instance", "device", TARGET, "--restore"]),
    }
}

fn again_hot_only(way: Way) -> Value {
    match way {
        Way::ToPhone => json!(["instance", "device", TARGET, "--hot-only"]),
        Way::Back => json!(["instance", "device", TARGET, "--restore", "--hot-only"]),
    }
}

/// The next requests of the Runtime answered so, the dry run first.
fn answers<const N: usize>(host: &FakeHost, answers: [FakeChange; N]) {
    *host.runtime.changes.borrow_mut() = answers.into_iter().collect();
}

/// [`change`] taken by the Runtime, without a restart.
fn moved(host: &FakeHost, root: &Path, way: Way) -> Value {
    answers(host, [FakeChange::Moved(TARGET), FakeChange::Moved(TARGET)]);
    let (line, exit) = change(host, root, way);
    assert_eq!(exit, 0, "{way:?}: {line}");
    assert_eq!(top_code(&line), "install_command_done", "{way:?}: {line}");
    line
}

/// The pause of `alias` ended by a person.
fn resumed_by_hand(host: &FakeHost, alias: &str) {
    for instance in host.runtime.instances.borrow_mut().iter_mut() {
        if instance.alias == alias {
            instance.pause = None;
        }
    }
}

/// A host and its root on which [`TARGET`] was moved to the phone and back, and for [`Way::Back`] to the
/// phone again, so that the binding file is there; nothing held.
fn ready(base: &Path, name: &str, way: Way) -> (FakeHost, PathBuf) {
    let host = FakeHost::new(&base.join(format!("work-{name}")));
    let root = phone_root(base, name, &host, ASKED);
    let ways: &[Way] = match way {
        Way::ToPhone => &[Way::ToPhone, Way::Back],
        Way::Back => &[Way::ToPhone, Way::Back, Way::ToPhone],
    };
    for before in ways {
        moved(&host, &root, *before);
        resumed_by_hand(&host, TARGET);
    }
    (host, root)
}

/// The connection of the fake Runtime for `instance binding`. Its in-use registration, the
/// disk image and the visibility of its terminal are independent, including on a later resume.
struct Binding {
    root: PathBuf,
    state: PathBuf,
    current: RefCell<BindingSnapshot>,
    staged: RefCell<Option<HandsetBindingExpectation>>,
    group: RefCell<Option<HandsetGroupBindingExpectation>>,
    confirmed: RefCell<Vec<InstanceId>>,
    ids: Cell<Option<(OwnerEpoch, RequestId, CorrelationId)>>,
    answer: Cell<FakeChange>,
    event: Cell<Option<TerminalEvent>>,
    visible: Cell<bool>,
    /// The ledger cannot be read for the terminal.
    unreadable: Cell<bool>,
    calls: RefCell<Vec<&'static str>>,
    asked: usize,
}

fn guarded(base: &Path, name: &str, bound: bool) -> (FakeHost, Rc<Binding>) {
    guarded_on(base, name, bound, 51)
}

fn guarded_on(base: &Path, name: &str, bound: bool, revision: u64) -> (FakeHost, Rc<Binding>) {
    let host = FakeHost::new(&base.join(format!("work-{name}")));
    let root = phone_root(base, name, &host, [18, revision]);
    if bound {
        moved(&host, &root, Way::ToPhone);
    } else {
        let mut config = config_of(&root);
        config["instances"][0] = json!({
            "alias": TARGET, "instance_id": ID_A, "application_id": APPLICATION,
            "device": {"kind": "handset", "transport": "usb"},
            "touch_backend": "adb_shell_input", "capture_backend": "adb",
        });
        write_json(&root.join(CONFIG), &config);
        *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
    }
    host.runtime.pause_as(OTHER, PERSON);
    let state = actingcommand_lab_ops::locate::configured_state_root(&root.join(CONFIG))
        .expect("the configured root");
    let current = BindingSnapshot {
        owner_epoch: an_epoch(),
        config_sha256: file_hash(&root),
        selection_sha256: sha256_hex(b"the same selection"),
        selection_observed_at_unix_ms: 9_007_199_254_740_993,
        config_version: 5,
        overrides_observed_at_unix_ms: Some(9_007_199_254_740_991),
        registry: vec![RuntimeHandsetBinding {
            instance_id: serde_json::from_value(json!(ID_A)).expect("instance"),
            instance_alias: TARGET.to_owned(),
            system: DeviceSystem::Android,
            device_group: None,
            device_key: bound.then(|| phone_key(&root, LISTING)),
        }],
        file: binding_version(&state),
        matched: true,
    };
    let phone = Rc::new(Binding {
        root,
        state,
        current: RefCell::new(current),
        staged: RefCell::new(None),
        group: RefCell::new(None),
        confirmed: RefCell::new(Vec::new()),
        ids: Cell::new(None),
        answer: Cell::new(FakeChange::Moved(TARGET)),
        event: Cell::new(None),
        visible: Cell::new(true),
        unreadable: Cell::new(false),
        calls: RefCell::new(Vec::new()),
        asked: request_words(&host).len(),
    });
    let connection = Rc::clone(&phone);
    *host.runtime.binding_session.borrow_mut() = Some(Box::new(move |root, state| {
        use actingcommand_lab_ops::diagnose::same_directory;
        assert!(same_directory(root, &connection.root));
        assert!(same_directory(state, &connection.state));
        Ok(Box::new(Rc::clone(&connection)))
    }));
    (host, phone)
}

// Keep the synthetic private rows in the opposite order to the aliases. The existing
// Android staging helper puts TARGET last; both rows have the same phone and timestamp.
fn pair_rows(path: &Path) {
    let mut document: Value =
        serde_json::from_slice(&fs::read(path).expect("fake rows")).expect("JSON");
    let first = document["bindings"]
        .as_array()
        .expect("bindings")
        .last()
        .expect("target")
        .clone();
    assert_eq!(first["alias"], TARGET);
    let mut second = first.clone();
    second["alias"] = json!(OTHER);
    document["bindings"] = json!([second, first]);
    write_json(path, &document);
}

/// In a pair the smallest id belongs to the second alias. The command's anchor is
/// therefore neither the first confirmed member nor a substitute for the other one.
fn grouped(base: &Path, name: &str, pair: bool, revision: u64) -> (FakeHost, Rc<Binding>) {
    let (host, phone) = guarded_on(base, name, true, revision);
    let root = &phone.root;
    let mut config = config_of(root);
    let first = &mut config["instances"][0];
    first["device_group"] = json!(GROUP);
    first["idle"] = json!({"action": "none"});
    let mut current = phone.current.borrow_mut();
    current.registry[0].device_group = Some(GROUP.to_owned());
    if pair {
        first["instance_id"] = json!(ID_B);
        let mut second = first.clone();
        second["instance_id"] = json!(ID_A);
        second["alias"] = json!(OTHER);
        second["application_id"] = json!("neutral.other");
        config["instances"][1] = second;
        let mut ids = host.runtime.instance_ids.borrow_mut();
        ids.insert(TARGET.to_owned(), ID_B.to_owned());
        ids.insert(OTHER.to_owned(), ID_A.to_owned());
        let mut other = current.registry[0].clone();
        other.instance_alias = OTHER.to_owned();
        current.registry[0].instance_id = serde_json::from_value(json!(ID_B)).expect("first id");
        current.registry.push(other);
        pair_rows(&binding_file(root).expect("the phone's file"));
    }
    write_json(&root.join(CONFIG), &config);
    current.file = binding_version(&phone.state);
    current.config_sha256 = file_hash(root);
    *host.runtime.selection.borrow_mut() = Some(current.config_sha256.clone());
    drop(current);
    (host, phone)
}

/// The epoch of one more owner.
fn an_epoch() -> OwnerEpoch {
    *IdentifierIssuer::new()
        .expect("issuer")
        .mint_owner_epoch()
        .expect("owner")
        .transport()
}

fn binding_version(state: &Path) -> HandsetBindingFile {
    match phones::live_sha256(state).expect("binding version") {
        Some(sha256) => HandsetBindingFile::Present { sha256 },
        None => HandsetBindingFile::Absent,
    }
}

impl Binding {
    // The ticket itself is checked by the devices gates. Here it must arrive intact.
    fn ticket(&self) -> String {
        let selection = self.current.borrow().selection_observed_at_unix_ms;
        format!("b1:{selection:064x}:{}", "b".repeat(64))
    }

    fn ask(&self, host: &FakeHost, unbind: bool) -> (Value, u8) {
        let mut params = json!({"alias": TARGET, "expect": self.ticket()});
        if unbind {
            params["unbind"] = json!(true);
        } else {
            params["device_key"] = json!(phone_key(&self.root, OTHER_LISTING));
        }
        rescue_line(host, &self.root, "instance binding", params)
    }

    fn group_ticket(&self) -> String {
        let selection = self.current.borrow().selection_observed_at_unix_ms;
        format!("g1:{selection:064x}:{}", "c".repeat(64))
    }

    fn group_params(&self) -> Value {
        let current = self.current.borrow();
        json!({
            "device_group": GROUP,
            "member": current.registry.iter().map(|row| row.instance_id).collect::<Vec<_>>(),
            "expect": self.group_ticket(),
            "device_key": phone_key(&self.root, OTHER_LISTING),
        })
    }

    fn ask_group(&self, host: &FakeHost) -> (Value, u8) {
        rescue_line(
            host,
            &self.root,
            "instance group-binding",
            self.group_params(),
        )
    }

    fn prepare_ids(&self, owner: OwnerEpoch) -> (RequestId, CorrelationId) {
        let issuer = IdentifierIssuer::new().expect("issuer");
        let request = *issuer.mint_request_id().expect("request").transport();
        let correlation = *issuer
            .mint_correlation_id()
            .expect("correlation")
            .transport();
        self.ids.set(Some((owner, request, correlation)));
        (request, correlation)
    }

    fn stage_phone(
        &self,
        alias: &str,
        device_key: &str,
        ms: u64,
    ) -> Result<phones::StagedBindings, Outcome> {
        phones::stage_android_binding(
            &AndroidBinding {
                config: &self.root.join(CONFIG),
                install_root: &self.root,
                alias,
                device_key,
                salt: None,
                acib: &|_, _| AcibRun::NotStarted(std::io::ErrorKind::NotFound.into()),
                adb: &|_, _| AdbRun::Printed(OTHER_LISTING.to_owned()),
            },
            ms,
        )
    }

    /// Another owner, started on both files as they are now: the registration they give, and every
    /// stamp its own.
    fn starts_again(&self, host: &FakeHost) {
        host.runtime.running.set(true);
        let rows = binding_file(&self.root).map_or(Value::Null, |file| {
            serde_json::from_slice(&fs::read(file).expect("the binding file")).expect("its JSON")
        });
        let mut current = self.current.borrow_mut();
        current.owner_epoch = an_epoch();
        current.selection_sha256 = sha256_hex(b"another selection");
        current.selection_observed_at_unix_ms = 1;
        current.config_version = 0;
        current.overrides_observed_at_unix_ms = None;
        current.file = binding_version(&self.state);
        for member in &mut current.registry {
            member.device_key = rows["bindings"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|row| row["alias"] == member.instance_alias.as_str())
                .map(|row| {
                    let serial = row["serial"].as_str().expect("an Android row");
                    let listing = [LISTING, OTHER_LISTING]
                        .into_iter()
                        .find(|listing| listing.contains(serial))
                        .expect("a phone of this test");
                    phone_key(&self.root, listing)
                });
        }
    }

    fn check_calls(&self, host: &FakeHost, calls: &[&str]) {
        assert_eq!(self.calls.take(), calls);
        assert!(since(host, self.asked).is_empty(), "no legacy request");
        assert_eq!(host.runtime.pause_of(OTHER).as_deref(), Some(PERSON));
        assert_eq!(restarts(host), 0);
    }

    fn check_group(&self, host: &FakeHost, calls: &[&str]) {
        self.check_calls(host, calls);
        assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(HELD));
        assert!(host.runtime.global_pause.borrow().is_none());
    }
}

impl BindingSession for Rc<Binding> {
    fn group_snapshot(&self) -> Result<BindingSnapshot, Outcome> {
        self.snapshot()
    }

    fn group_stage(
        &self,
        writer: &BindingWriter,
        ask: &phones::GroupBinding<'_>,
        ms: u64,
    ) -> Result<phones::PreparedGroupBinding, Outcome> {
        self.calls.borrow_mut().push("group stage");
        writer.check()?;
        let before = self.group_snapshot()?;
        assert_eq!(ask.device_group, GROUP);
        assert_eq!(ask.ticket, self.group_ticket());
        self.confirmed.borrow_mut().extend_from_slice(ask.members);
        // Supply the authoritative group even for an incomplete confirmation: the
        // installer must compare it with the user's ordered member list independently.
        let staged = self.stage_phone(TARGET, ask.device_key, ms)?;
        let part = staged.part.as_ref().expect("group replacement");
        if before.registry.len() == 2 {
            pair_rows(part);
        }
        let expected = HandsetGroupBindingExpectation {
            owner_epoch: before.owner_epoch,
            selection_observed_at_unix_ms: before.selection_observed_at_unix_ms,
            config_version: before.config_version,
            overrides_observed_at_unix_ms: before.overrides_observed_at_unix_ms,
            registry_sha256: handset_registry_sha256(&before.registry),
            source: HandsetGroupSource {
                device_group: GROUP.to_owned(),
                members: before.registry,
            },
            target: HandsetBindingTarget::Bind {
                device_key: ask.device_key.to_owned(),
            },
            previous_file: before.file,
            candidate_sha256: sha256_hex(&fs::read(part).expect("staged group")),
            stage_ms: Some(ms),
        };
        *self.group.borrow_mut() = Some(expected.clone());
        Ok(phones::PreparedGroupBinding {
            staged,
            expected,
            config_sha256: before.config_sha256,
        })
    }

    fn group_dry_run(
        &self,
        config_sha256: &str,
        expected: HandsetGroupBindingExpectation,
    ) -> Result<(), Outcome> {
        self.calls.borrow_mut().push("group dry run");
        assert_eq!(config_sha256, file_hash(&self.root));
        assert_eq!(Some(&expected), self.group.borrow().as_ref());
        assert!(expected.is_well_formed(true));
        assert!(expected.matches_registry(&self.current.borrow().registry));
        assert_eq!(expected.previous_file, binding_version(&self.state));
        if self.answer.get() == FakeChange::Fenced(OTHER) {
            return Err(change_refused("instance_not_quiet"));
        }
        Ok(())
    }

    fn group_prepare(
        &mut self,
        config_sha256: &str,
        expected: HandsetGroupBindingExpectation,
    ) -> Result<(RequestId, CorrelationId), Outcome> {
        self.calls.borrow_mut().push("group prepare");
        assert_eq!(config_sha256, file_hash(&self.root));
        let mut original = self.group.borrow().clone().expect("group preflight");
        original.stage_ms = None;
        assert_eq!(expected, original);
        Ok(self.prepare_ids(expected.owner_epoch))
    }

    fn snapshot(&self) -> Result<BindingSnapshot, Outcome> {
        let mut status = self.current.borrow().clone();
        let file = binding_version(&self.state);
        status.matched = file == status.file;
        status.file = file;
        Ok(status)
    }

    fn stage(
        &self,
        writer: &BindingWriter,
        alias: &str,
        ticket: &str,
        target: &HandsetBindingTarget,
        ms: u64,
    ) -> Result<PreparedBinding, Outcome> {
        self.calls.borrow_mut().push("stage");
        assert_eq!(alias, TARGET);
        assert_eq!(ticket, self.ticket());
        writer.check()?;
        let before = self.snapshot()?;
        let config = self.root.join(CONFIG);
        let staged = match target {
            HandsetBindingTarget::Bind { device_key } => self.stage_phone(alias, device_key, ms)?,
            HandsetBindingTarget::Unbind => phones::stage_unbinding(&config, alias, ms)?,
        };
        let expected = staged.part.as_ref().map(|part| HandsetBindingExpectation {
            owner_epoch: before.owner_epoch,
            selection_observed_at_unix_ms: before.selection_observed_at_unix_ms,
            config_version: before.config_version,
            overrides_observed_at_unix_ms: before.overrides_observed_at_unix_ms,
            registry_sha256: handset_registry_sha256(&before.registry),
            source: before.registry[0].clone(),
            target: target.clone(),
            previous_file: before.file,
            candidate_sha256: sha256_hex(&fs::read(part).expect("staged bytes")),
            stage_ms: Some(ms),
        });
        *self.staged.borrow_mut() = expected.clone();
        if self.answer.get() == FakeChange::Late {
            // Another settings change after ticket validation, before the installer's recheck.
            self.current.borrow_mut().overrides_observed_at_unix_ms = None;
        }
        Ok(PreparedBinding {
            staged,
            expected,
            config_sha256: before.config_sha256,
        })
    }

    fn dry_run(
        &self,
        config_sha256: &str,
        expected: HandsetBindingExpectation,
    ) -> Result<(), Outcome> {
        self.calls.borrow_mut().push("dry run");
        assert_eq!(config_sha256, file_hash(&self.root));
        assert_eq!(Some(&expected), self.staged.borrow().as_ref());
        assert!(expected.is_well_formed(true));
        assert_eq!(expected.previous_file, binding_version(&self.state));
        if self.answer.get() == FakeChange::Fenced(TARGET) {
            return Err(change_refused("instance_not_quiet"));
        }
        Ok(())
    }

    fn prepare(
        &mut self,
        config_sha256: &str,
        expected: HandsetBindingExpectation,
    ) -> Result<(RequestId, CorrelationId), Outcome> {
        self.calls.borrow_mut().push("prepare");
        assert_eq!(config_sha256, file_hash(&self.root));
        let mut original = self.staged.borrow().clone().expect("preflight");
        original.stage_ms = None;
        assert_eq!(expected, original);
        Ok(self.prepare_ids(expected.owner_epoch))
    }

    fn submit(&mut self) -> Result<BindingDelivery, Outcome> {
        self.calls.borrow_mut().push("submit");
        let (input, step, sha256, target, members) = if let Some(group) = self.group.take() {
            assert!(self.staged.borrow().is_none());
            (
                "instance_group_binding",
                "apply_group_binding",
                group.candidate_sha256,
                group.target,
                group.source.members,
            )
        } else {
            let expected = self.staged.take().expect("only one delivery");
            (
                "instance_binding",
                "apply_binding",
                expected.candidate_sha256,
                expected.target,
                vec![expected.source],
            )
        };
        let (_, request, correlation) = self.ids.get().expect("prepared ids");
        let journal = journals(&self.root)
            .into_iter()
            .map(|(_, value)| value)
            .find(|value| value["inputs"][input]["request_id"] == json!(request))
            .expect("both ids persisted before delivery");
        assert_eq!(
            journal["inputs"][input]["correlation_id"],
            json!(correlation)
        );
        assert_eq!(step_of(&journal, "swap_file")["state"], "done");
        assert_eq!(step_of(&journal, step)["state"], "started");
        assert!(phones::binding_writer(&self.state.join(".")).is_err());
        let file = binding_version(&self.state);
        assert_eq!(file, HandsetBindingFile::Present { sha256 });
        let terminal = TerminalEvent {
            sequence: 12,
            event_id: *IdentifierIssuer::new()
                .expect("issuer")
                .mint_event_id()
                .expect("event")
                .transport(),
        };
        self.event.set(Some(terminal));
        let answer = self.answer.get();
        if matches!(
            answer,
            FakeChange::Moved(_) | FakeChange::Lost { applied: true }
        ) {
            let mut current = self.current.borrow_mut();
            for member in members {
                let row = current
                    .registry
                    .iter_mut()
                    .find(|row| row.instance_id == member.instance_id)
                    .expect("registered member");
                row.device_key = target.device_key().map(str::to_owned);
            }
            current.selection_observed_at_unix_ms += 1;
            current.file = file;
        }
        let rejected = match answer {
            FakeChange::Moved(_) => None,
            FakeChange::Refused(problem) => Some(change_refused(problem)),
            FakeChange::Lost { .. } => {
                self.visible.set(false);
                return Err(refused());
            }
            other => panic!("unexpected binding delivery: {other:?}"),
        };
        Ok(BindingDelivery { terminal, rejected })
    }

    fn terminal(
        &self,
        owner: OwnerEpoch,
        request: RequestId,
        correlation: CorrelationId,
        instance: InstanceId,
    ) -> Result<Option<HandsetBindingTerminal>, Outcome> {
        self.calls.borrow_mut().push("terminal");
        // The ids the request was sent with, asked of the owner that answers now.
        let (_, sent, linked) = self.ids.get().expect("prepared ids");
        assert_eq!((request, correlation), (sent, linked));
        assert_eq!(owner, self.current.borrow().owner_epoch);
        assert_eq!(json!(instance), ID_A);
        if self.unreadable.get() {
            return Err(refused());
        }
        if !self.visible.get() {
            return Ok(None);
        }
        let TerminalEvent { sequence, event_id } = self.event.get().expect("sent");
        Ok(Some(match self.answer.get() {
            FakeChange::Moved(_) | FakeChange::Lost { applied: true } => {
                HandsetBindingTerminal::Applied { sequence, event_id }
            }
            FakeChange::Refused(_) | FakeChange::Lost { applied: false } => {
                HandsetBindingTerminal::Rejected {
                    sequence,
                    event_id,
                    cause: change_refused("instance_not_quiet"),
                }
            }
            other => panic!("unexpected terminal: {other:?}"),
        }))
    }
}

/// How often the Runtime was stopped.
fn restarts(host: &FakeHost) -> usize {
    request_words(host)
        .iter()
        .filter(|call| *call == "shutdown")
        .count()
}

/// The requests asked since the first `asked` ones, their hashes left out.
fn since(host: &FakeHost, asked: usize) -> Vec<String> {
    request_words(host).split_off(asked)
}

/// The operations on the configuration written since `before`, in order.
fn replaces(root: &Path, before: &[(String, Value)]) -> Vec<(String, Value)> {
    let mut written = new_journals(root, before);
    written.retain(|(_, journal)| journal["kind"] == "config_replace");
    written
}

/// The one operation on the configuration written since `before`.
fn the_operation(root: &Path, before: &[(String, Value)]) -> (String, Value) {
    let written = replaces(root, before);
    assert_eq!(written.len(), 1, "{written:?}");
    written.into_iter().next().expect("the operation")
}

/// The file each swap of a journal puts in place, in order.
fn swapped(journal: &Value) -> Vec<&'static str> {
    journal["steps"]
        .as_array()
        .expect("the steps")
        .iter()
        .filter(|step| step["kind"] == "swap_file")
        .map(|step| {
            if step["intent"]["dst"] == CONFIG {
                "configuration"
            } else {
                "bindings"
            }
        })
        .collect()
}

/// The emulator and the phone, as the Runtime names them.
fn devices() -> InstanceDeviceChange {
    let emulator = InstanceDeviceView {
        kind: InstanceDeviceKind::Emulator,
        system: None,
        instance_index: Some(0),
        instance_name: Some("neutral-one".to_owned()),
        running: Some(true),
    };
    let phone = InstanceDeviceView {
        kind: InstanceDeviceKind::Handset,
        system: Some(DeviceSystem::Android),
        instance_index: None,
        instance_name: None,
        running: None,
    };
    InstanceDeviceChange::between(emulator, phone)
}

/// The steps of the path without a restart, as its journal has them.
const HOT: [(&str, &str); 6] = [
    ("pause", "done"),
    ("stage_file", "done"),
    ("stage_file", "done"),
    ("swap_file", "done"),
    ("swap_file", "done"),
    ("apply_change", "done"),
];

// Goes red when the Runtime is restarted, when a file is moved before the application is held or in the
// other order, when the pause is ended by the command or a release-hold of every waiting application is
// named, when the answer leaves out a device, the path taken or a member left as it is, and when there and
// back does not give both files again.
#[test]
fn swap_t1_there_and_back_holds_the_application_and_gives_both_files_again() {
    let temp = TempDir::new().expect("tempdir");
    // A named group of one still needs the group operation. For two, neither the
    // registration order nor the terminal's one anchor can replace the ordered identities.
    for pair in [false, true] {
        let (host, phone) = grouped(temp.path(), &format!("group-swap-{pair}"), pair, 52);
        let root = &phone.root;
        let before = journals(root);
        let old = files(root);
        let previous = phone.current.borrow().clone();
        let params = phone.group_params();
        let members = if pair {
            json!([{"instance_alias": TARGET, "instance_id": ID_B},
                   {"instance_alias": OTHER, "instance_id": ID_A}])
        } else {
            json!([{"instance_alias": TARGET, "instance_id": ID_A}])
        };
        let (line, exit) = rescue_line(&host, root, "instance group-binding", params.clone());
        assert_eq!(exit, 0, "{line}");
        assert_eq!(json!(phone.confirmed.take()), params["member"]);
        assert_eq!(line["device_group"], GROUP);
        assert_eq!(line["members"], members);
        assert_eq!(line["changed"], true);
        assert_eq!(line["applied"], true);
        assert_eq!(line["restart_required"], false);
        let (id, journal) = the_operation(root, &before);
        assert_eq!(
            step_kinds(&journal),
            [("swap_file", "done"), ("apply_group_binding", "done")]
        );
        let intent = &journal["inputs"]["instance_group_binding"];
        assert_eq!(intent["device_group"], GROUP);
        assert_eq!(intent["members"], members);
        assert_eq!(intent["instance_id"], ID_A);
        assert_eq!(line["operation_id"], id);
        assert_eq!(line["request_id"], intent["request_id"]);
        assert_eq!(line["correlation_id"], intent["correlation_id"]);
        assert_eq!(files(root).0, old.0);
        let swap = &step_of(&journal, "swap_file")["intent"];
        let backup = swap["old"].as_str().expect("full group backup");
        assert_eq!(
            fs::read(backup).expect("backup"),
            old.1.expect("previous bindings")
        );
        let installed = files(root).1.expect("new bindings");
        assert_eq!(intent["candidate_sha256"], sha256_hex(&installed));
        let document: Value = serde_json::from_slice(&installed).expect("group file");
        let rows = document["bindings"].as_array().expect("bindings");
        assert_eq!(rows.len(), previous.registry.len());
        for (row, member) in rows.iter().zip(previous.registry.iter().rev()) {
            assert_eq!(row["alias"], member.instance_alias);
            assert_eq!(row["serial"], "NEUTRALSERIAL0202");
        }
        let public = format!("{line}{journal}");
        for private in [
            "NEUTRALSERIAL",
            "expected_group_binding",
            "device_key",
            previous.registry[0].device_key.as_deref().expect("old key"),
            params["device_key"].as_str().expect("new key"),
            params["expect"].as_str().expect("group ticket"),
        ] {
            assert!(!public.contains(private), "private group data");
        }
        assert!(!unfinished(root));
        phone.check_group(&host, &GROUP_CALLS);
    }

    // The same installation, but only the private file moves. First bind and replacement
    // differ in the evidence required of the old file. Neither action takes a pause.
    for bound in [false, true] {
        let (host, phone) = guarded(temp.path(), &format!("binding-{bound}"), bound);
        let root = &phone.root;
        let old_key = phone_key(root, LISTING);
        let new_key = phone_key(root, OTHER_LISTING);
        for (unbind, changed) in [(false, true), (false, false), (true, true)] {
            let old = files(root);
            let before = journals(root);
            let ticket = phone.ticket();
            let previous = phone.current.borrow().clone();
            let (line, exit) = phone.ask(&host, unbind);
            assert_eq!(exit, 0, "{line}");
            assert_eq!(top_code(&line), "install_command_done", "{line}");
            assert_eq!(line["alias"], TARGET);
            assert_eq!(line["changed"], changed);
            assert_eq!(line["applied"], changed);
            assert_eq!(line["restart_required"], false);
            assert_eq!(files(root).0, old.0);
            assert_eq!(on_phone(root), (true, !unbind));
            assert_eq!(
                host.runtime.pause_of(TARGET).as_deref(),
                bound.then_some(HELD)
            );
            assert!(!unfinished(root));
            if !changed {
                assert_eq!(files(root), old);
                assert_eq!(journals(root), before);
                assert!(line.get("operation_id").is_none());
                phone.check_calls(&host, &["stage"]);
                continue;
            }
            let (id, journal) = the_operation(root, &before);
            assert_eq!(
                step_kinds(&journal),
                [("swap_file", "done"), ("apply_binding", "done")]
            );
            assert_eq!(swapped(&journal), ["bindings"]);
            let swap = &step_of(&journal, "swap_file")["intent"];
            if let Some(bytes) = old.1 {
                let backup = swap["old"].as_str().expect("old binding file");
                assert_eq!(fs::read(backup).expect("kept copy"), bytes);
            } else {
                assert!(swap["old"].is_null());
            }
            let intent = &journal["inputs"]["instance_binding"];
            assert_eq!(line["operation_id"], id);
            assert_eq!(line["request_id"], intent["request_id"]);
            assert_eq!(line["correlation_id"], intent["correlation_id"]);
            assert_eq!(intent["instance_id"], ID_A);
            assert_eq!(intent["owner_epoch"], json!(previous.owner_epoch));
            assert_eq!(intent["previous_file"], json!(previous.file));
            assert_eq!(
                intent["selection_observed_at_unix_ms"],
                previous.selection_observed_at_unix_ms
            );
            assert_eq!(intent["config_sha256"], file_hash(root));
            let public = format!("{line}{journal}");
            for private in [
                "NEUTRALSERIAL",
                &ticket,
                &old_key,
                &new_key,
                "device_key",
                "expected_binding",
            ] {
                assert!(
                    !public.contains(private),
                    "private data in answer or journal"
                );
            }
            let installed = files(root);
            let (line, exit) = rescue_line(&host, root, "undo", json!({"op": id}));
            assert_eq!(exit, 1, "{line}");
            assert_eq!(top_value(&line, "install_refusal"), "change_applied");
            assert_eq!(files(root), installed);
            phone.check_calls(
                &host,
                &["stage", "dry run", "prepare", "submit", "terminal"],
            );
        }
    }

    let host = FakeHost::new(&temp.path().join("work"));
    let root = phone_root(temp.path(), "there-and-back", &host, ASKED);
    let (first_config, no_bindings) = files(&root);
    assert_eq!(no_bindings, None);
    // The other application waits for a person after a change of its own device.
    host.runtime.pause_as(OTHER, HELD);
    *host.runtime.device.borrow_mut() = Some(devices());
    let before = journals(&root);

    let line = moved(&host, &root, Way::ToPhone);
    assert_eq!(
        step_names(&line),
        ["check_config", "dry_run", "pause", "apply"],
        "{line}"
    );
    assert_eq!(
        request_words(&host),
        [
            "dry run".to_owned(),
            format!("pause {TARGET} {HELD}"),
            "apply".to_owned(),
        ]
    );
    assert_eq!(host.runtime.devices_asked.get(), 1);
    assert_eq!(on_phone(&root), (true, true));
    assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(HELD));
    assert_eq!(host.runtime.pause_of(OTHER).as_deref(), Some(HELD));
    assert!(host.runtime.global_pause.borrow().is_none());
    let (id, journal) = the_operation(&root, &before);
    assert_eq!(step_kinds(&journal), HOT, "{journal}");
    assert_eq!(
        swapped(&journal),
        ["bindings", "configuration"],
        "{journal}"
    );
    assert!(!unfinished(&root));

    // What the answer says: the path, both devices, the pause that stays and the one way it ends, the way
    // back, and what of the entry nobody touched.
    assert_eq!(line["runtime_restarted"], json!(false), "{line}");
    assert_eq!(line["runtime_running"], json!(true), "{line}");
    assert_eq!(line["changed"]["to"], "handset", "{line}");
    assert_eq!(
        line["hold"],
        json!({"reason": HELD, "kept": true}),
        "{line}"
    );
    assert_eq!(
        line["next"],
        json!({"resume": [["resume", TARGET]]}),
        "{line}"
    );
    let device = &line["device"];
    assert_eq!(device["alias"], TARGET, "{line}");
    assert_eq!(device["from"], json!(devices().from), "{line}");
    assert_eq!(device["to"], json!(devices().to), "{line}");
    assert!(device.get("same_name").is_none(), "{line}");
    assert!(
        device["note"]
            .as_str()
            .is_some_and(|note| note.contains("leaves it running")),
        "{line}"
    );
    assert_eq!(
        device["change_back"],
        json!(["instance", "device", TARGET, "--restore"]),
        "{line}"
    );
    assert_eq!(line["kept_members"]["members"], json!(SCREEN), "{line}");
    assert!(line["kept_members"]["note"].is_string(), "{line}");
    let backup = line["backup"].as_str().expect("the kept file's path");
    assert_eq!(fs::read(backup).expect("the kept file"), first_config);

    // Taking it back is the change back, not an undo under the Runtime that runs on it.
    let (refused, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "change_applied",
        "{refused}"
    );
    assert_eq!(
        refused["next"],
        json!({"instance_device": ["instance", "device", TARGET, "--restore"]}),
        "{refused}"
    );
    // Nor is its pause a hold a release-hold ends: it would end the other application's too.
    let (refused, exit) = rescue_line(&host, &root, "release-hold", json!({"reason": HELD}));
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "hold_not_owned",
        "{refused}"
    );

    // Back before anybody resumed it: the pause that is there stays, and none is set.
    let before = journals(&root);
    let asked = request_words(&host).len();
    *host.runtime.device.borrow_mut() =
        Some(InstanceDeviceChange::between(devices().to, devices().from));
    let line = moved(&host, &root, Way::Back);
    assert_eq!(line["device"]["from"], json!(devices().to), "{line}");
    assert_eq!(line["device"]["to"], json!(devices().from), "{line}");
    assert!(line["device"].get("same_name").is_none(), "{line}");
    assert_eq!(since(&host, asked), ["dry run", "apply"]);
    assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(HELD));
    assert_eq!(
        line["hold"],
        json!({"reason": HELD, "kept": true}),
        "{line}"
    );
    assert_eq!(
        line["next"],
        json!({"resume": [["resume", TARGET]]}),
        "{line}"
    );
    assert_eq!(
        line["device"]["change_back"],
        json!(["instance", "device", TARGET]),
        "{line}"
    );
    let (_, journal) = the_operation(&root, &before);
    assert_eq!(
        swapped(&journal),
        ["configuration", "bindings"],
        "{journal}"
    );
    assert_eq!(on_phone(&root), (false, false));
    let (config, bindings) = files(&root);
    assert_eq!(config, first_config);
    assert!(bindings.is_some());

    // There and back once more, forbidding a restart: both files byte for byte.
    for way in [Way::ToPhone, Way::Back] {
        answers(
            &host,
            [FakeChange::Moved(TARGET), FakeChange::Moved(TARGET)],
        );
        let (line, exit) = change_with(&host, &root, way, true);
        assert_eq!(exit, 0, "{line}");
        assert_moved(&host, &root, way, &line, "hot-only");
        assert_eq!(line["runtime_restarted"], json!(false), "{line}");
        if way == Way::ToPhone {
            assert_ne!(files(&root), (config.clone(), bindings.clone()));
            assert_eq!(line["device"]["change_back"], again_hot_only(Way::Back));
        } else {
            assert_eq!(line["device"]["change_back"], again_hot_only(Way::ToPhone));
        }
    }
    assert_eq!(files(&root), (config, bindings));
    assert_eq!(restarts(&host), 0);
    assert_eq!(host.runtime.pause_of(OTHER).as_deref(), Some(HELD));
}

/// `text` without what differs from one run to the next: the name of the temporary folder, and every
/// SHA-256 (the files name that folder, and a binding row the time it was written).
fn settled(text: &str, temp: &TempDir) -> String {
    let name = temp
        .path()
        .file_name()
        .expect("the folder's name")
        .to_string_lossy()
        .into_owned();
    let mut settled = String::new();
    let mut hex = String::new();
    for character in text.replace(&name, "<temp>").chars().chain(['\n']) {
        if character.is_ascii_hexdigit() {
            hex.push(character);
            continue;
        }
        settled.push_str(if hex.len() == 64 {
            "<sha256>"
        } else {
            hex.as_str()
        });
        hex.clear();
        settled.push(character);
    }
    settled
}

/// What a run of [`restarted`] left: each answer without its step `dry_run`, each journal, the
/// configuration, the binding rows without their time, and the requests but the dry runs.
type Left = (Vec<String>, Vec<String>, String, Vec<Value>, Vec<String>);

/// [`TARGET`] moved to the phone and back on a root whose Runtime declares `client`, each dry run answered
/// `answer`; how many were asked, and what was left.
fn restarted(client: [u64; 2], answer: FakeChange) -> (usize, Left) {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = phone_root(temp.path(), "as-before", &host, client);
    let before = journals(&root);
    let mut answered = Vec::new();
    for way in [Way::ToPhone, Way::Back] {
        answers(&host, [answer]);
        let (mut line, exit) = change(&host, &root, way);
        assert_eq!(exit, 0, "{answer:?} {way:?}: {line}");
        assert_eq!(line["runtime_restarted"], json!(true), "{answer:?}: {line}");
        assert_eq!(
            line["kept_members"]["members"],
            json!(SCREEN),
            "{answer:?}: {line}"
        );
        assert!(line.get("device").is_none(), "{answer:?}: {line}");
        assert_eq!(
            host.runtime.pause_of(TARGET).as_deref(),
            Some(HELD),
            "{answer:?} {way:?}"
        );
        if client == ASKED {
            step_named(&line, "dry_run");
        }
        line["steps"]
            .as_array_mut()
            .expect("the steps")
            .retain(|step| step["step"] != "dry_run");
        answered.push(settled(&line.to_string(), &temp));
        resumed_by_hand(&host, TARGET);
    }
    let words = request_words(&host);
    assert!(!words.iter().any(|call| call == "apply"), "{words:?}");
    assert_eq!(restarts(&host), 2, "{words:?}");
    let written = new_journals(&root, &before);
    for (_, journal) in &written {
        let record = &journal["inputs"]["instance_device"];
        assert!(record.get("from").is_none(), "{journal}");
        assert!(record.get("kept_members").is_none(), "{journal}");
    }
    let (config, bindings) = files(&root);
    let document: Value =
        serde_json::from_slice(&bindings.expect("the binding file")).expect("its JSON");
    let mut rows = document["bindings"].as_array().cloned().expect("the rows");
    for row in &mut rows {
        row["bound_at_unix_ms"] = Value::Null;
    }
    let asked = words.iter().filter(|call| *call == "dry run").count();
    (
        asked,
        (
            answered,
            written
                .iter()
                .map(|(id, journal)| settled(&format!("{id} {journal}"), &temp))
                .collect(),
            settled(&String::from_utf8(config).expect("UTF-8"), &temp),
            rows,
            words.into_iter().filter(|call| call != "dry run").collect(),
        ),
    )
}

// Goes red when a Runtime that cannot take the change is asked anything else, held, closed or started
// otherwise, or leaves another file, journal or answer than before the dry run was asked.
#[test]
fn swap_t2_a_runtime_that_does_not_take_it_restarts_as_before() {
    let refuses_hot_only = |client, answer| {
        let temp = TempDir::new().expect("tempdir");
        let host = FakeHost::new(&temp.path().join("work"));
        let root = phone_root(temp.path(), "hot-only", &host, client);
        let old = files(&root);
        let before = journals(&root);
        answers(&host, [answer]);
        let (line, exit) = change_with(&host, &root, Way::ToPhone, true);
        assert_ne!(exit, 0, "{answer:?}: {line}");
        if client == ASKED {
            assert_eq!(request_words(&host), ["dry run"]);
            let dry = step_named(&line, "dry_run");
            let code = match answer {
                FakeChange::Moved(_) => "runtime_result_unexpected",
                FakeChange::Unsupported => "runtime_operation_unsupported",
                FakeChange::Lost { .. } => "shutdown_wait_timeout",
                _ => "instance_change_refused",
            };
            assert_eq!(dry["outcome"]["code"], code, "{line}");
            assert!(link_of(&line["outcome"], code).is_some(), "{line}");
            if let FakeChange::RefusedNaming(_, keys) = answer {
                assert_eq!(dry["result"]["restart_keys"], json!(keys));
            }
        } else {
            assert!(request_words(&host).is_empty());
            assert_eq!(top_value(&line, "install_refusal"), "interface_edge");
        }
        assert!(line.get("next").is_none(), "{line}");
        assert_eq!(files(&root), old);
        assert_eq!(journals(&root), before);
        assert_eq!(host.runtime.pause_of(TARGET), None);
        assert!(host.runtime.global_pause.borrow().is_none());
    };
    refuses_hot_only(NOT_ASKED, FakeChange::Refused("unsupported_change"));
    let (asked, before) = restarted(NOT_ASKED, FakeChange::Refused("unsupported_change"));
    assert_eq!(asked, 0);
    for answer in [
        FakeChange::RefusedNaming("unsupported_change", &["instances[neutral.a].device"]),
        FakeChange::Refused("subsystems_changed"),
        FakeChange::Refused("candidate_invalid"),
        FakeChange::Unsupported,
        FakeChange::Lost { applied: false },
        FakeChange::Moved(OTHER),
    ] {
        refuses_hot_only(ASKED, answer);
        let (asked, left) = restarted(ASKED, answer);
        assert_eq!(asked, 2, "{answer:?}");
        assert_eq!(left, before, "{answer:?}");
    }
}

/// Where an operation is stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// Once this step is done.
    After(usize),
    /// Between the two renames of the binding file's swap.
    BetweenBindings,
}

/// The state of the step `n` of the journal `id` written back to `started`, as a process that died right
/// after the step's last rename leaves it.
fn unrecord(root: &Path, id: &str, n: usize) {
    let path = root
        .join("install")
        .join("operations")
        .join(format!("{id}.json"));
    let mut journal = journal_of(root, id);
    assert_eq!(journal["steps"][n - 1]["state"], "done", "{journal}");
    journal["steps"][n - 1]["state"] = json!("started");
    write_json(&path, &journal);
}

/// The change of `way` on `root` is made: both files name the device it was to go to, and the application
/// is held, the Runtime never restarted, nothing unfinished.
fn assert_moved(host: &FakeHost, root: &Path, way: Way, line: &Value, label: &str) {
    let there = way == Way::ToPhone;
    assert_eq!(on_phone(root), (there, there), "{label}: {line}");
    assert_eq!(
        host.runtime.pause_of(TARGET).as_deref(),
        Some(HELD),
        "{label}: {line}"
    );
    assert_eq!(line["hold"]["kept"], json!(true), "{label}: {line}");
    assert_eq!(
        line["next"]["resume"],
        json!([["resume", TARGET]]),
        "{label}: {line}"
    );
    assert_eq!(restarts(host), 0, "{label}");
    assert!(!unfinished(root), "{label}");
}

// Goes red when a stop leaves a handset the binding file does not bind or the application not held, when
// `op resume` cannot go on from it or ends the pause, and when `undo` leaves a file of the change or the
// application held.
#[test]
fn swap_t3_every_stop_goes_on_and_goes_back() {
    let temp = TempDir::new().expect("tempdir");
    for command in ["op resume", "undo"] {
        let (host, phone) = grouped(temp.path(), &format!("group-stop-{command}"), true, 52);
        let root = &phone.root;
        let before = journals(root);
        let old = files(root);
        host.crash_after.set(Some(1));
        let (line, exit) = phone.ask_group(&host);
        assert_ne!(exit, 0, "{line}");
        let (id, journal) = the_operation(root, &before);
        assert_eq!(step_of(&journal, "apply_group_binding")["state"], "planned");
        assert_ne!(files(root).1, old.1);
        assert!(unfinished(root));
        let (line, exit) = rescue_line(&host, root, command, json!({"op": id}));
        if command == "undo" {
            assert_eq!(exit, 0, "{line}");
        } else {
            assert_eq!(exit, 1, "{line}");
            assert_eq!(top_value(&line, "install_refusal"), "binding_not_submitted");
        }
        assert_eq!(files(root), old);
        assert!(!unfinished(root));
        phone.check_group(&host, &GROUP_CALLS[..3]);
    }

    // Before the send boundary the original connection is gone. Even a completed swap
    // permits only a return. Stop once more on the way back, including after the result.
    for (after_swap, command) in [(false, "op resume"), (true, "op resume"), (true, "undo")] {
        let name = format!("binding-stop-{after_swap}-{command}");
        let (host, phone) = guarded(temp.path(), &name, true);
        let root = &phone.root;
        let old = files(root);
        let before = journals(root);
        if after_swap {
            host.crash_after.set(Some(1));
        } else {
            host.crash_between_renames.set(Some(1));
        }
        let (line, exit) = phone.ask(&host, false);
        assert_ne!(exit, 0, "{line}");
        assert_eq!(top_code(&line), "install_operation_interrupted");
        let (id, journal) = the_operation(root, &before);
        assert_eq!(line["next"], json!({"resume": ["op", "resume", id]}));
        assert_eq!(step_of(&journal, "apply_binding")["state"], "planned");
        assert_eq!(files(root).0, old.0);
        assert_eq!(files(root).1 != old.1, after_swap);
        assert!(unfinished(root));
        if after_swap {
            if command == "undo" {
                host.crash_after_undone.set(Some(1));
            } else {
                host.crash_before_retire.set(true);
            }
            let (line, exit) = rescue_line(&host, root, command, json!({"op": id}));
            assert_ne!(exit, 0, "{line}");
            assert_eq!(top_code(&line), "install_operation_interrupted");
            assert_eq!(files(root), old);
            assert!(unfinished(root));
        }
        let (line, exit) = rescue_line(&host, root, "op resume", json!({"op": id}));
        if command == "undo" {
            assert_eq!(exit, 0, "{line}");
        } else {
            assert_eq!(exit, 1, "{line}");
            assert_eq!(top_value(&line, "install_refusal"), "binding_not_submitted");
        }
        assert_eq!(files(root), old);
        assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(HELD));
        assert!(!unfinished(root));
        phone.check_calls(&host, &["stage", "dry run", "prepare"]);
    }

    let stops = [
        Stop::After(1),
        Stop::After(2),
        Stop::After(3),
        Stop::After(FIRST_SWAP),
        Stop::After(SECOND_SWAP),
        Stop::BetweenBindings,
    ];
    for way in [Way::ToPhone, Way::Back] {
        for (at, stop) in stops.into_iter().enumerate() {
            for (undo, offline) in [(false, false), (true, false), (false, true)] {
                let label = format!("{way:?} {stop:?}, undo {undo}, offline {offline}");
                let name = format!("stop-{}-{at}-{undo}-{offline}", way == Way::Back);
                let (host, root) = ready(temp.path(), &name, way);
                let old = files(&root);
                let before = journals(&root);
                match stop {
                    Stop::After(step) => host.crash_after.set(Some(step)),
                    Stop::BetweenBindings => {
                        host.crash_between_renames.set(Some(match way {
                            Way::ToPhone => FIRST_SWAP,
                            Way::Back => SECOND_SWAP,
                        }));
                    }
                }
                answers(
                    &host,
                    [FakeChange::Moved(TARGET), FakeChange::Moved(TARGET)],
                );
                let (line, exit) = change(&host, &root, way);
                assert_ne!(exit, 0, "{label}: {line}");
                assert_eq!(
                    top_code(&line),
                    "install_operation_interrupted",
                    "{label}: {line}"
                );
                assert_eq!(line["runtime_restarted"], json!(false), "{label}: {line}");
                let (id, _) = the_operation(&root, &before);
                assert_eq!(
                    line["next"],
                    json!({"resume": ["op", "resume", id]}),
                    "{label}: {line}"
                );
                let (handset, row) = on_phone(&root);
                assert!(row || !handset, "{label}: a handset without its row");
                assert_eq!(
                    host.runtime.pause_of(TARGET).as_deref(),
                    Some(HELD),
                    "{label}"
                );
                assert!(unfinished(&root), "{label}");

                if offline {
                    host.runtime.running.set(false);
                    let asked = request_words(&host).len();
                    let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
                    assert_eq!(exit, 1, "{label}: {line}");
                    assert_eq!(
                        top_value(&line, "install_refusal"),
                        "runtime_not_running",
                        "{label}: {line}"
                    );
                    assert_eq!(
                        line["next"],
                        json!({"up": ["up"], "instance_device": again(way)}),
                        "{label}: {line}"
                    );
                    assert_eq!(files(&root), old, "{label}");
                    assert!(since(&host, asked).is_empty(), "{label}");
                    assert!(!unfinished(&root), "{label}");
                } else if undo {
                    let (undone, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
                    assert_eq!(exit, 0, "{label}: {undone}");
                    assert_eq!(files(&root), old, "{label}");
                    assert_eq!(host.runtime.pause_of(TARGET), None, "{label}");
                    assert_eq!(restarts(&host), 0, "{label}");
                    assert!(!unfinished(&root), "{label}");
                } else {
                    let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
                    assert_eq!(exit, 0, "{label}: {resumed}");
                    assert_moved(&host, &root, way, &resumed, &label);
                }
            }
        }
    }

    // The pause the operation recorded is not proof of quiet on resume. Before the first
    // swap and between the two, a takeover or lease keeps both files exactly where they are.
    for way in [Way::ToPhone, Way::Back] {
        for stop in [1, FIRST_SWAP] {
            let (host, root) = ready(temp.path(), &format!("hold-{way:?}-{stop}"), way);
            let before = journals(&root);
            let old = files(&root);
            host.crash_after.set(Some(stop));
            answers(
                &host,
                [FakeChange::Moved(TARGET), FakeChange::Moved(TARGET)],
            );
            let (line, exit) = change(&host, &root, way);
            assert_ne!(exit, 0, "{line}");
            let (id, _) = the_operation(&root, &before);
            let at_stop = files(&root);
            let asked = request_words(&host).len();
            resumed_by_hand(&host, TARGET);
            host.runtime.pause_until(TARGET, TAKEOVER, DUE);
            let resume = || rescue_line(&host, &root, "op resume", json!({"op": id}));
            let (line, exit) = resume();
            assert_ne!(exit, 0, "{line}");
            assert_eq!(line["waiting_for"]["hold_reason"], TAKEOVER, "{line}");
            assert_eq!(line["waiting_for"]["due_at_unix_ms"], json!(DUE), "{line}");
            assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(TAKEOVER));
            assert_eq!(files(&root), at_stop);
            resumed_by_hand(&host, TARGET);
            host.runtime
                .leased_until
                .borrow_mut()
                .insert(TARGET.to_owned(), DUE);
            let (line, exit) = resume();
            assert_ne!(exit, 0, "{line}");
            assert!(since(&host, asked).is_empty());
            assert_eq!(files(&root), at_stop);
            host.runtime.leased_until.borrow_mut().clear();

            // Only after holding it again is the current instruction checked, over the
            // complete candidate, before either remaining live file can be moved.
            let key = format!("instance.{ID_A}.touch_backend");
            *host.runtime.instructions.borrow_mut() =
                vec![(key.clone(), "\"neutral-touch\"".to_owned())];
            host.programs
                .instruction_drops
                .borrow_mut()
                .insert(key, "config_override_superseded".to_owned());
            let (line, exit) = resume();
            assert_ne!(exit, 0, "{line}");
            assert_eq!(
                link_of(&line["outcome"], "install_command_refused")
                    .expect("the instruction refusal")["values"]["install_refusal"],
                "instance_instruction_conflict",
                "{line}"
            );
            assert_eq!(since(&host, asked), [format!("pause {TARGET} {HELD}")]);
            assert_eq!(files(&root), at_stop);
            assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(HELD));
            assert!(unfinished(&root));
            host.runtime.instructions.borrow_mut().clear();
            host.programs.instruction_drops.borrow_mut().clear();
            if stop == 1 {
                // A routine startup claim waits behind the restored pause. Status only
                // supplies a count; the Runtime takes the swap and keeps the pause.
                host.runtime
                    .queued_until
                    .borrow_mut()
                    .insert(TARGET.to_owned(), DUE);
                let (line, exit) = resume();
                assert_eq!(exit, 0, "{line}");
                assert_eq!(
                    since(&host, asked),
                    [format!("pause {TARGET} {HELD}"), "apply".to_owned()]
                );
                assert_moved(&host, &root, way, &line, "held again before the first swap");
            } else {
                let (line, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
                assert_eq!(exit, 0, "{line}");
                assert_eq!(files(&root), old);
                assert_eq!(host.runtime.pause_of(TARGET), None);
                assert!(!unfinished(&root));
            }
        }
    }

    // A lost pause receipt can precede every swap, come between them or come just before
    // apply. None permits a second pause, an apply or a hand-back by reason alone.
    for (case, stop, way) in [
        ("initial", None, Way::ToPhone),
        ("between", Some(FIRST_SWAP), Way::Back),
        ("before-apply", Some(SECOND_SWAP), Way::ToPhone),
    ] {
        let (host, root) = ready(temp.path(), case, way);
        let old = files(&root);
        let before = journals(&root);
        let mut asked = request_words(&host).len();
        answers(
            &host,
            [FakeChange::Moved(TARGET), FakeChange::Moved(TARGET)],
        );
        host.crash_after.set(stop);
        host.runtime.lose_pause_answer.set(stop.is_none());
        let (line, exit) = change_with(&host, &root, way, true);
        assert_ne!(exit, 0, "{case}: {line}");
        let (id, _) = the_operation(&root, &before);
        let resume = || rescue_line(&host, &root, "op resume", json!({"op": id}));
        let at_stop = files(&root);
        let line = if stop.is_some() {
            resumed_by_hand(&host, TARGET);
            host.runtime.lose_pause_answer.set(true);
            asked = request_words(&host).len();
            let (line, exit) = resume();
            assert_ne!(exit, 0, "{case}: {line}");
            line
        } else {
            assert_eq!(at_stop, old);
            asked += 1; // the dry run
            line
        };
        assert_eq!(since(&host, asked), [format!("pause {TARGET} {HELD}")]);
        let interrupted = |line: &Value| {
            assert_eq!(
                top_code(line),
                "install_operation_interrupted",
                "{case}: {line}"
            );
            assert_eq!(top_value(line, "install_operation_id"), &json!(id));
            assert!(
                link_of(&line["outcome"], "shutdown_wait_timeout").is_some(),
                "{case}: {line}"
            );
            assert!(unfinished(&root));
            assert_eq!(files(&root), at_stop);
        };
        interrupted(&line);
        let journal = journal_of(&root, &id);
        assert_eq!(step_of(&journal, "apply_change")["state"], "planned");
        let asked = request_words(&host).len();
        // The same reason, a different revision, then no pause at all.
        host.runtime.pause_as(TARGET, HELD);
        for action in ["op resume", "undo"] {
            let (line, exit) = rescue_line(&host, &root, action, json!({"op": id}));
            assert_ne!(exit, 0, "{case}: {line}");
            interrupted(&line);
            assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(HELD));
        }
        resumed_by_hand(&host, TARGET);
        interrupted(&resume().0);
        host.runtime.running.set(false);
        let (line, exit) = resume();
        assert_eq!(exit, 1, "{case}: {line}");
        assert_eq!(files(&root), old);
        assert!(!unfinished(&root));
        assert!(since(&host, asked).is_empty());
    }

    // A reply to the one replacement pause permits the next step: apply after a
    // confirmed drain, exact return of the first swap after an explicit refusal.
    for refused in [false, true] {
        let (host, root) = ready(temp.path(), &format!("repause-{refused}"), Way::ToPhone);
        let old = files(&root);
        let before = journals(&root);
        host.crash_after.set(Some(FIRST_SWAP));
        answers(
            &host,
            [FakeChange::Moved(TARGET), FakeChange::Moved(TARGET)],
        );
        let (line, exit) = change_with(&host, &root, Way::ToPhone, true);
        assert_ne!(exit, 0, "{line}");
        let (id, _) = the_operation(&root, &before);
        resumed_by_hand(&host, TARGET);
        if refused {
            host.runtime
                .refuse_pause
                .borrow_mut()
                .push(TARGET.to_owned());
        }
        let asked = request_words(&host).len();
        let resume = || rescue_line(&host, &root, "op resume", json!({"op": id}));
        let (line, exit) = resume();
        if refused {
            assert_ne!(exit, 0, "{line}");
            let (line, exit) = resume();
            assert_eq!(exit, 1, "{line}");
            assert_eq!(top_value(&line, "install_refusal"), "runtime_stop_failed");
            assert_eq!(files(&root), old);
            assert_eq!(
                since(&host, asked),
                [format!("pause {TARGET} {HELD} refused")]
            );
        } else {
            assert_eq!(exit, 0, "{line}");
            assert_moved(&host, &root, Way::ToPhone, &line, "replacement receipt");
            assert_eq!(
                since(&host, asked),
                [format!("pause {TARGET} {HELD}"), "apply".to_owned()]
            );
        }
        assert!(!unfinished(&root));
    }

    // The first binding file of a root, in place and its swap not recorded so.
    let host = FakeHost::new(&temp.path().join("work-first"));
    let root = phone_root(temp.path(), "first", &host, ASKED);
    let before = journals(&root);
    host.crash_after.set(Some(FIRST_SWAP));
    answers(
        &host,
        [FakeChange::Moved(TARGET), FakeChange::Moved(TARGET)],
    );
    let (line, exit) = change(&host, &root, Way::ToPhone);
    assert_ne!(exit, 0, "{line}");
    assert_eq!(on_phone(&root), (false, true));
    let (id, _) = the_operation(&root, &before);
    unrecord(&root, &id, FIRST_SWAP);
    let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
    assert_eq!(exit, 0, "{resumed}");
    assert_moved(&host, &root, Way::ToPhone, &resumed, "the first file");
}

// Goes red when a refused apply restarts the Runtime, leaves a file of the change or the application held,
// ends the pause of another application that waits for a person or one that was there before, puts the
// binding file back first where a handset would be left without its row, or names no way on.
#[test]
fn swap_t4_a_refused_apply_puts_both_files_back_and_ends_its_own_pause_alone() {
    let temp = TempDir::new().expect("tempdir");
    let (host, phone) = grouped(temp.path(), "group-refused", true, 52);
    let root = &phone.root;
    let old = files(root);
    let before = journals(root);
    phone.answer.set(FakeChange::Refused("instance_not_quiet"));
    let (line, exit) = phone.ask_group(&host);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "config_refused_by_target"
    );
    assert!(link_of(&line["outcome"], "instance_change_refused").is_some());
    let (_, journal) = the_operation(root, &before);
    assert_eq!(step_of(&journal, "swap_file")["state"], "undone");
    assert_eq!(files(root), old);
    assert!(!unfinished(root));
    phone.check_group(&host, &GROUP_CALLS);

    for bound in [false, true] {
        let (host, phone) = guarded(temp.path(), &format!("binding-refused-{bound}"), bound);
        let root = &phone.root;
        let old = files(root);
        let before = journals(root);
        phone.answer.set(FakeChange::Refused("instance_not_quiet"));
        let (line, exit) = phone.ask(&host, false);
        assert_eq!(exit, 1, "{line}");
        assert_eq!(
            top_value(&line, "install_refusal"),
            "config_refused_by_target"
        );
        assert!(link_of(&line["outcome"], "instance_change_refused").is_some());
        let (_, journal) = the_operation(root, &before);
        assert_eq!(step_of(&journal, "swap_file")["state"], "undone");
        assert_eq!(line["applied"], false);
        assert_eq!(files(root), old);
        assert!(!unfinished(root));
        assert_eq!(
            host.runtime.pause_of(TARGET).as_deref(),
            bound.then_some(HELD)
        );
        phone.check_calls(
            &host,
            &["stage", "dry run", "prepare", "submit", "terminal"],
        );
    }

    for way in [Way::ToPhone, Way::Back] {
        let back = way == Way::Back;
        let command = again(way);
        for (case, answer, next) in [
            ("not-found", FakeChange::Refused("discovery_failed"), None),
            (
                "not-quiet",
                FakeChange::Refused("instance_not_quiet"),
                Some(json!({"instance_device": command})),
            ),
            (
                "taken-over",
                FakeChange::HeldBy(TARGET, TAKEOVER),
                Some(json!({
                    "handback": ["handback", TARGET, "--takeover", TAKEOVER],
                    "instance_device": command,
                })),
            ),
            (
                "fenced",
                FakeChange::Fenced(TARGET),
                Some(json!({
                    "selfcheck": ["emu", "selfcheck", TARGET],
                    "instance_device": command,
                })),
            ),
        ] {
            let label = format!("{way:?} {case}");
            let (host, root) = ready(temp.path(), &format!("refused-{case}-{back}"), way);
            host.runtime.pause_as(OTHER, HELD);
            if case == "not-quiet" {
                // The same count as t3, here a person's request. Only the apply can tell.
                host.runtime
                    .queued_beside
                    .borrow_mut()
                    .push((TARGET.to_owned(), 0, DUE));
            }
            let old = files(&root);
            let before = journals(&root);
            let asked = request_words(&host).len();
            answers(&host, [FakeChange::Moved(TARGET), answer]);

            let (line, exit) = change(&host, &root, way);
            assert_eq!(exit, 1, "{label}: {line}");
            assert_eq!(
                top_value(&line, "install_refusal"),
                "config_refused_by_target",
                "{label}: {line}"
            );
            let cause = link_of(&line["outcome"], "instance_change_refused")
                .unwrap_or_else(|| panic!("{label}: {line}"));
            if case == "not-quiet" {
                assert_eq!(
                    cause["values"]["instance_change_problem"], "instance_not_quiet",
                    "{label}: {line}"
                );
            }
            assert_eq!(line["runtime_restarted"], json!(false), "{label}: {line}");
            assert_eq!(line["hold"]["kept"], json!(false), "{label}: {line}");
            assert_eq!(line.get("next"), next.as_ref(), "{label}: {line}");
            let out = &line["way_out"];
            if case == "fenced" {
                assert_eq!(out["steps"], json!([["restart"], command]), "{line}");
                assert!(out["note"].is_string(), "{line}");
            } else {
                assert!(out.is_null(), "{label}: {line}");
            }
            assert_eq!(files(&root), old, "{label}");
            assert_eq!(
                since(&host, asked),
                [
                    "dry run".to_owned(),
                    format!("pause {TARGET} {HELD}"),
                    "apply".to_owned(),
                    format!("resume {TARGET}"),
                ],
                "{label}"
            );
            assert_eq!(
                host.runtime.pause_of(OTHER).as_deref(),
                Some(HELD),
                "{label}: the other application waits on"
            );
            let (_, journal) = the_operation(&root, &before);
            let undone = step_kinds(&journal)
                .into_iter()
                .filter(|step| *step == ("swap_file", "undone"))
                .count();
            assert_eq!(undone, 2, "{label}: {journal}");
            assert!(!unfinished(&root), "{label}");
        }

        // Stopped once the first of the two is put back: a row no handset has, whichever way it was. `op
        // resume` puts the other back too and ends the pause.
        let label = format!("{way:?} stopped");
        let (host, root) = ready(temp.path(), &format!("half-{back}"), way);
        let old = files(&root);
        let before = journals(&root);
        host.crash_after_undone.set(Some(SECOND_SWAP));
        answers(
            &host,
            [
                FakeChange::Moved(TARGET),
                FakeChange::Refused("discovery_failed"),
            ],
        );
        let (line, exit) = change(&host, &root, way);
        assert_ne!(exit, 0, "{label}: {line}");
        assert_eq!(on_phone(&root), (false, true), "{label}");
        assert_eq!(
            host.runtime.pause_of(TARGET).as_deref(),
            Some(HELD),
            "{label}"
        );
        let (id, _) = the_operation(&root, &before);
        let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
        assert_eq!(exit, 1, "{label}: {resumed}");
        assert_eq!(files(&root), old, "{label}");
        assert_eq!(host.runtime.pause_of(TARGET), None, "{label}");
        assert!(!unfinished(&root), "{label}");
        assert_eq!(restarts(&host), 0, "{label}");
    }

    // Back before anybody resumed the change there: refused, the pause of that change is still there.
    let (host, root) = ready(temp.path(), "held-before", Way::ToPhone);
    moved(&host, &root, Way::ToPhone);
    let old = files(&root);
    let asked = request_words(&host).len();
    answers(
        &host,
        [
            FakeChange::Moved(TARGET),
            FakeChange::Refused("discovery_failed"),
        ],
    );
    let (line, exit) = change(&host, &root, Way::Back);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(files(&root), old);
    assert_eq!(since(&host, asked), ["dry run", "apply"]);
    assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(HELD));
    assert_eq!(line["hold"]["kept"], json!(true), "{line}");
    assert_eq!(line["hold"]["release"]["left"], json!([TARGET]), "{line}");
    assert_eq!(
        line["next"]["resume"],
        json!([["resume", TARGET]]),
        "{line}"
    );
}

// Goes red when an apply the Runtime takes only with a restart ends the command, or the restart follows
// with a file of the refused apply left, its hold left or another pair of files.
#[test]
fn swap_t5_an_apply_refused_unsupported_restarts_with_the_same_files() {
    let temp = TempDir::new().expect("tempdir");
    for way in [Way::ToPhone, Way::Back] {
        let (host, root) = ready(
            temp.path(),
            &format!("unsupported-{}", way == Way::Back),
            way,
        );
        let unsupported = [
            FakeChange::Moved(TARGET),
            FakeChange::Refused("unsupported_change"),
        ];
        let before = journals(&root);
        let old = files(&root);
        if way == Way::Back {
            host.runtime.pause_as(TARGET, PERSON);
        }
        answers(&host, unsupported);
        let (line, exit) = change_with(&host, &root, way, true);
        assert_eq!(exit, 1, "{way:?}: {line}");
        let (id, journal) = the_operation(&root, &before);
        assert_eq!(top_value(&line, "install_operation_id"), &json!(id));
        assert_eq!(
            top_value(&line, "install_refusal"),
            "config_refused_by_target"
        );
        let evidence = &step_of(&journal, "apply_change")["evidence"];
        assert_eq!(evidence["put_back"], json!(true));
        assert_eq!(
            evidence["refused"]["values"]["instance_change_problem"],
            "unsupported_change"
        );
        assert_eq!(line["runtime_restarted"], json!(false));
        assert_eq!(line["next"]["instance_device"], again_hot_only(way));
        assert_eq!(files(&root), old);
        assert_eq!(
            host.runtime.pause_of(TARGET).as_deref(),
            (way == Way::Back).then_some(PERSON)
        );
        assert_eq!(restarts(&host), 0);
        assert!(!unfinished(&root));
        resumed_by_hand(&host, TARGET);

        let before = journals(&root);
        answers(&host, unsupported);
        let (line, exit) = change(&host, &root, way);
        assert_eq!(exit, 0, "{way:?}: {line}");
        assert_eq!(
            step_names(&line),
            [
                "check_config",
                "dry_run",
                "pause",
                "apply",
                "swap",
                "pause_changed",
                "alive",
                "release"
            ],
            "{way:?}: {line}"
        );
        assert!(
            step_named(&line, "apply")["result"].get("next").is_none(),
            "{way:?}: {line}"
        );
        assert_eq!(line["runtime_restarted"], json!(true), "{way:?}: {line}");
        assert_eq!(restarts(&host), 1, "{way:?}");
        let there = way == Way::ToPhone;
        assert_eq!(on_phone(&root), (there, there), "{way:?}");
        assert_eq!(
            host.runtime.pause_of(TARGET).as_deref(),
            Some(HELD),
            "{way:?}"
        );
        assert_eq!(host.runtime.pause_of(OTHER), None, "{way:?}");
        // Two operations, the refused one's files back, the restart's in its own order.
        let written = replaces(&root, &before);
        assert_eq!(written.len(), 2, "{way:?}: {written:?}");
        assert_eq!(
            step_of(&written[0].1, "apply_change")["evidence"]["put_back"],
            json!(true),
            "{way:?}"
        );
        let mut order = swapped(&written[0].1);
        order.reverse();
        assert_eq!(swapped(&written[1].1), order, "{way:?}");
        assert!(!unfinished(&root), "{way:?}");
    }
}

/// [`change`] whose apply got no answer: its operation.
fn unanswered(host: &FakeHost, root: &Path, way: Way) -> String {
    let before = journals(root);
    answers(
        host,
        [
            FakeChange::Moved(TARGET),
            FakeChange::Lost { applied: false },
        ],
    );
    let (line, exit) = change(host, root, way);
    assert_ne!(exit, 0, "{way:?}: {line}");
    assert_eq!(
        top_code(&line),
        "install_operation_interrupted",
        "{way:?}: {line}"
    );
    assert_eq!(
        host.runtime.pause_of(TARGET).as_deref(),
        Some(HELD),
        "{way:?}"
    );
    the_operation(root, &before).0
}

// Goes red when an answer that never came is taken for one, when the apply is sent again of an application
// nothing holds, when the pause is ended with the files of the change in place, and when no way on is
// named.
#[test]
fn swap_t6_an_apply_without_an_answer_is_settled_by_op_resume_or_undo() {
    let temp = TempDir::new().expect("tempdir");
    for applied in [true, false] {
        let (host, phone) = grouped(temp.path(), &format!("group-lost-{applied}"), true, 52);
        let root = &phone.root;
        let old = files(root);
        let original = phone.current.borrow().registry[0].device_key.clone();
        let before = journals(root);
        phone.answer.set(FakeChange::Lost { applied });
        let (line, exit) = phone.ask_group(&host);
        assert_ne!(exit, 0, "{line}");
        assert_eq!(top_code(&line), "install_operation_interrupted");
        let (id, journal) = the_operation(root, &before);
        let first = &step_of(&journal, "apply_group_binding")["evidence"]["first_error"];
        assert_eq!(first["code"], "shutdown_wait_timeout");
        let installed = files(root);
        assert_eq!(installed.0, old.0);
        assert_ne!(installed.1, old.1);
        phone.check_group(&host, &GROUP_CALLS[..4]);

        let pending = |command| {
            let (answer, exit) = rescue_line(&host, root, command, json!({"op": id}));
            assert_ne!(exit, 0, "{answer}");
            assert_eq!(top_code(&answer), "install_operation_interrupted");
            assert!(link_of(&answer["outcome"], "shutdown_wait_timeout").is_some());
            for field in [
                "operation_id",
                "request_id",
                "correlation_id",
                "device_group",
                "members",
            ] {
                assert_eq!(answer[field], line[field]);
            }
            assert_eq!(answer["next"], json!({"resume": ["op", "resume", id]}));
            assert!(unfinished(root));
            assert_eq!(files(root), installed);
        };
        pending("undo");
        pending("op resume");
        phone.check_group(&host, &["terminal"]);
        phone.visible.set(true);
        // The anchor (OTHER) agrees with the terminal. Its sibling does not.
        // Neither completion nor restoration is justified by the anchor alone.
        let complete = phone.current.borrow().clone();
        phone.current.borrow_mut().registry[0].device_key = if applied {
            original
        } else {
            Some(phone_key(root, OTHER_LISTING))
        };
        pending("op resume");
        phone.check_group(&host, &["terminal"]);
        *phone.current.borrow_mut() = complete;
        let (answer, exit) = rescue_line(&host, root, "op resume", json!({"op": id}));
        if applied {
            assert_eq!(exit, 0, "{answer}");
            assert_eq!(files(root), installed);
        } else {
            assert_eq!(exit, 1, "{answer}");
            assert_eq!(
                top_value(&answer, "install_refusal"),
                "config_refused_by_target"
            );
            assert!(link_of(&answer["outcome"], "instance_change_refused").is_some());
            assert_eq!(files(root), old);
        }
        assert_eq!(answer["applied"], applied);
        assert_eq!(answer["members"], line["members"]);
        let log = journal_of(root, &id);
        let proof = &step_of(&log, "apply_group_binding")["evidence"];
        assert_eq!(&proof["first_error"], first);
        assert_eq!(proof["ledger"]["terminal"], json!(phone.event.get()));
        assert!(!unfinished(root));
        phone.check_group(&host, &["terminal"]);
    }

    // While its own owner answers a changed registration alone is not a receipt. Conversely, a
    // matching terminal cannot attest to a selection still carrying the old observation.
    for applied in [false, true] {
        let (host, phone) = guarded(temp.path(), &format!("binding-lost-{applied}"), true);
        let root = &phone.root;
        let old = files(root);
        let before = journals(root);
        phone.answer.set(FakeChange::Lost { applied });
        let (line, exit) = phone.ask(&host, false);
        assert_ne!(exit, 0, "{line}");
        assert_eq!(top_code(&line), "install_operation_interrupted");
        assert!(link_of(&line["outcome"], "shutdown_wait_timeout").is_some());
        let (id, journal) = the_operation(root, &before);
        let first = &step_of(&journal, "apply_binding")["evidence"]["first_error"];
        assert_eq!(first["code"], "shutdown_wait_timeout");
        assert_eq!(line["operation_id"], id);
        for field in ["request_id", "correlation_id"] {
            assert_eq!(line[field], journal["inputs"]["instance_binding"][field]);
        }
        assert_eq!(line["next"], json!({"resume": ["op", "resume", id]}));
        let installed = files(root);
        assert_eq!(installed.0, old.0);
        assert_ne!(installed.1, old.1);
        phone.check_calls(&host, &["stage", "dry run", "prepare", "submit"]);
        let pending = |command| {
            let (answer, exit) = rescue_line(&host, root, command, json!({"op": id}));
            assert_ne!(exit, 0, "{answer}");
            assert_eq!(top_code(&answer), "install_operation_interrupted");
            assert!(link_of(&answer["outcome"], "shutdown_wait_timeout").is_some());
            for field in ["operation_id", "request_id", "correlation_id"] {
                assert_eq!(answer[field], line[field]);
            }
            assert_eq!(answer["next"], line["next"]);
            let log = journal_of(root, &id);
            assert_eq!(
                &step_of(&log, "apply_binding")["evidence"]["first_error"],
                first
            );
            assert!(unfinished(root));
            assert_eq!(files(root), installed);
        };
        pending("undo");
        pending("op resume");
        phone.check_calls(&host, &["terminal"]);
        phone.visible.set(true);
        let current = phone.current.borrow().clone();
        if !applied {
            // Another owner on the old registration beside the new file: the two disagree, and no
            // file is moved under it (`swap_t12` is the one they agree for).
            phone.current.borrow_mut().owner_epoch = an_epoch();
            pending("op resume");
            *phone.current.borrow_mut() = current.clone();
            phone.check_calls(&host, &["terminal"]);
        }
        if applied {
            phone.current.borrow_mut().selection_observed_at_unix_ms -= 1;
            pending("op resume");
            *phone.current.borrow_mut() = current.clone();
            // The correct file and a fresh selection do not stand in for the actual key.
            phone.current.borrow_mut().registry[0].device_key = None;
            pending("op resume");
            *phone.current.borrow_mut() = current;
            phone.check_calls(&host, &["terminal", "terminal"]);
        }
        let (answer, exit) = rescue_line(&host, root, "op resume", json!({"op": id}));
        if applied {
            assert_eq!(exit, 0, "{answer}");
            assert_eq!(files(root), installed);
        } else {
            assert_eq!(exit, 1, "{answer}");
            assert_eq!(
                top_value(&answer, "install_refusal"),
                "config_refused_by_target"
            );
            assert!(link_of(&answer["outcome"], "instance_change_refused").is_some());
            assert_eq!(files(root), old);
        }
        assert_eq!(answer["applied"], applied);
        let log = journal_of(root, &id);
        let proof = &step_of(&log, "apply_binding")["evidence"];
        assert_eq!(&proof["first_error"], first);
        assert_eq!(proof["ledger"]["terminal"], json!(phone.event.get()));
        assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(HELD));
        assert!(!unfinished(root));
        phone.check_calls(&host, &["terminal"]);
    }

    // Even a delivered success and an adopted file need the very same ledger event.
    let (host, phone) = guarded(temp.path(), "binding-mismatch", true);
    let root = &phone.root;
    let before = journals(root);
    phone.visible.set(false);
    let (line, exit) = phone.ask(&host, false);
    assert_ne!(exit, 0, "{line}");
    let (id, _) = the_operation(root, &before);
    let receipt = phone.event.get().expect("delivered event");
    phone.visible.set(true);
    phone.event.set(Some(TerminalEvent {
        sequence: receipt.sequence + 1,
        ..receipt
    }));
    let (line, exit) = rescue_line(&host, root, "op resume", json!({"op": id}));
    assert_ne!(exit, 0, "{line}");
    assert!(unfinished(root));
    phone.event.set(Some(receipt));
    let (line, exit) = rescue_line(&host, root, "op resume", json!({"op": id}));
    assert_eq!(exit, 0, "{line}");
    assert!(!unfinished(root));
    phone.check_calls(
        &host,
        &[
            "stage", "dry run", "prepare", "submit", "terminal", "terminal", "terminal",
        ],
    );

    for way in [Way::ToPhone, Way::Back] {
        let back = way == Way::Back;

        // No second command after an unanswered apply. Even a later offline return keeps the switch.
        let (host, root) = ready(temp.path(), &format!("hot-only-{back}"), way);
        let before = journals(&root);
        let old = files(&root);
        let selection = file_hash(&root);
        answers(
            &host,
            [
                FakeChange::Moved(TARGET),
                FakeChange::Lost { applied: false },
            ],
        );
        let (line, exit) = change_with(&host, &root, way, true);
        assert_ne!(exit, 0, "{line}");
        let (id, journal) = the_operation(&root, &before);
        assert_eq!(
            journal["inputs"]["instance_device"]["hot_only"],
            json!(true)
        );
        assert_eq!(line["next"], json!({"resume": ["op", "resume", id]}));
        assert!(unfinished(&root));
        let asked = request_words(&host).len();
        // An old selection on a fully capable Runtime is not a receipt either. Neither
        // a still-held nor a lifted pause permits another request.
        let installed = files(&root);
        for lifted in [false, true] {
            if lifted {
                resumed_by_hand(&host, TARGET);
            }
            let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
            assert_ne!(exit, 0, "{line}");
            assert_eq!(top_value(&line, "install_operation_id"), &json!(id));
            assert!(
                link_of(&line["outcome"], "shutdown_wait_timeout").is_some(),
                "{line}"
            );
            assert_eq!(files(&root), installed);
            assert!(since(&host, asked).is_empty());
        }
        host.runtime.pause_as(TARGET, HELD);
        *host.runtime.selection.borrow_mut() = None;
        let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
        assert_ne!(exit, 0, "{line}");
        assert!(unfinished(&root));
        assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(HELD));
        // Even the exact old selection cannot authorize a downgraded apply on resume.
        *host.runtime.selection.borrow_mut() = Some(selection);
        let path = root.join("runtime").join("BUILD-MANIFEST.json");
        let mut manifest: Value =
            serde_json::from_slice(&fs::read(&path).expect("manifest")).expect("JSON");
        manifest["interfaces"]["speaks"]["runtime-client"] = json!(NOT_ASKED);
        write_json(&path, &manifest);
        let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
        assert_ne!(exit, 0, "{line}");
        assert!(unfinished(&root));
        assert!(since(&host, asked).is_empty());
        host.runtime.running.set(false);
        let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
        assert_eq!(exit, 1, "{line}");
        assert_eq!(
            line["next"],
            json!({"instance_device": again_hot_only(way)})
        );
        assert_eq!(files(&root), old);
        assert!(since(&host, asked).is_empty());
        assert_eq!(restarts(&host), 0);

        // A delayed hot-only apply can still settle after the client has seen the old
        // selection. A later resume verifies it, preserving the original failure.
        let (host, root) = ready(temp.path(), &format!("late-hot-{back}"), way);
        let before = journals(&root);
        answers(&host, [FakeChange::Moved(TARGET), FakeChange::Late]);
        let (line, exit) = change_with(&host, &root, way, true);
        assert_ne!(exit, 0, "{line}");
        let (id, _) = the_operation(&root, &before);
        let asked = request_words(&host).len();
        let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
        assert_ne!(exit, 0, "{line}");
        assert!(unfinished(&root));
        assert!(since(&host, asked).is_empty());
        host.runtime.settle();
        if back {
            host.runtime.pause_as(TARGET, HELD);
        }
        let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
        assert_eq!(exit, 0, "{line}");
        if back {
            assert_eq!(line["device"]["pause_reason"], HELD);
            assert!(line.get("hold").is_none(), "{line}");
            assert!(line["next"].get("resume").is_none(), "{line}");
        } else {
            assert_moved(&host, &root, way, &line, "late hot-only apply");
        }
        assert_eq!(
            line["post_check"]["unconfirmed"]["code"],
            "shutdown_wait_timeout"
        );
        assert!(since(&host, asked).is_empty());

        // The Runtime runs on the new files: checked, nothing sent.
        let (host, root) = ready(temp.path(), &format!("in-use-{back}"), way);
        let id = unanswered(&host, &root, way);
        *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
        let asked = request_words(&host).len();
        let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
        assert_eq!(exit, 0, "{way:?}: {line}");
        assert!(since(&host, asked).is_empty(), "{way:?}");
        assert_moved(&host, &root, way, &line, "in use");
        assert!(line["device"].get("to").is_none(), "{way:?}: {line}");
        assert_eq!(line["kept_members"]["members"], json!(SCREEN), "{line}");

        // It runs on the old ones, and somebody ended the pause: held again before the apply is sent.
        let (host, root) = ready(temp.path(), &format!("again-{back}"), way);
        let id = unanswered(&host, &root, way);
        resumed_by_hand(&host, TARGET);
        answers(&host, [FakeChange::Moved(TARGET)]);
        let asked = request_words(&host).len();
        let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
        assert_eq!(exit, 0, "{way:?}: {line}");
        assert_eq!(
            since(&host, asked),
            [format!("pause {TARGET} {HELD}"), "apply".to_owned()],
            "{way:?}"
        );
        assert_moved(&host, &root, way, &line, "sent again");

        // Refused now, for what only a restart takes: both files back, the command named, no restart.
        let (host, root) = ready(temp.path(), &format!("refused-late-{back}"), way);
        let old = files(&root);
        let id = unanswered(&host, &root, way);
        answers(&host, [FakeChange::Refused("unsupported_change")]);
        let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
        assert_eq!(exit, 1, "{way:?}: {line}");
        assert_eq!(files(&root), old, "{way:?}");
        assert_eq!(host.runtime.pause_of(TARGET), None, "{way:?}");
        assert_eq!(
            line["next"],
            json!({"instance_device": again(way)}),
            "{way:?}: {line}"
        );
        assert_eq!(restarts(&host), 0, "{way:?}");

        // A missing selection or a third version identifies neither side. Neither send nor undo.
        let (host, root) = ready(temp.path(), &format!("unsettled-{back}"), way);
        let id = unanswered(&host, &root, way);
        let new = files(&root);
        let asked = request_words(&host).len();
        for selection in [None, Some(format!("sha256:{}", "a".repeat(64)))] {
            *host.runtime.selection.borrow_mut() = selection;
            let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
            assert_ne!(exit, 0, "{way:?}: {line}");
            assert_eq!(
                top_code(&line),
                "install_operation_interrupted",
                "{way:?}: {line}"
            );
            assert!(since(&host, asked).is_empty(), "{way:?}");
            assert_eq!(files(&root), new, "{way:?}");
            assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(HELD));
            assert!(unfinished(&root));
        }

        // The original request finishes just before the replay is refused. Its selection wins.
        let (host, root) = ready(temp.path(), &format!("late-{back}"), way);
        let before = journals(&root);
        answers(
            &host,
            [
                FakeChange::Moved(TARGET),
                FakeChange::Late,
                FakeChange::Refused("unsupported_change"),
            ],
        );
        let (line, exit) = change(&host, &root, way);
        assert_ne!(exit, 0, "{way:?}: {line}");
        let (id, _) = the_operation(&root, &before);
        let new = files(&root);
        let asked = request_words(&host).len();
        let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
        assert_eq!(exit, 0, "{way:?}: {line}");
        assert_eq!(since(&host, asked), ["apply"]);
        assert_eq!(files(&root), new, "{way:?}");
        assert!(
            line["post_check"]["resumed"][0]["refused"].is_object(),
            "{line}"
        );
        assert_moved(&host, &root, way, &line, "late apply");

        // No Runtime runs. A person may have ended the pause: put both files back, never assert a hold.
        let (host, root) = ready(temp.path(), &format!("gone-{back}"), way);
        let old = files(&root);
        let id = unanswered(&host, &root, way);
        resumed_by_hand(&host, TARGET);
        host.runtime.running.set(false);
        let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
        assert_eq!(exit, 1, "{way:?}: {line}");
        assert_eq!(
            top_value(&line, "install_refusal"),
            "runtime_not_running",
            "{line}"
        );
        assert_eq!(
            line["next"],
            json!({"up": ["up"], "instance_device": again(way)}),
            "{line}"
        );
        assert!(line.get("hold").is_none(), "{way:?}: {line}");
        assert!(line["device"]["note"].is_string(), "{way:?}: {line}");
        assert_eq!(files(&root), old, "{way:?}");
        assert!(!unfinished(&root), "{way:?}");
        host.runtime.restart_restored();
        assert_eq!(host.runtime.pause_of(TARGET), None, "{way:?}");

        // Stopped in the middle of the put-back. If a Runtime now proves the first request
        // took effect, recover the selected pair; otherwise finish the return. No second apply.
        for selected in [true, false] {
            let (host, root) = ready(temp.path(), &format!("settle-{back}-{selected}"), way);
            let old = files(&root);
            let id = unanswered(&host, &root, way);
            let new = files(&root);
            let hash = file_hash(&root);
            let asked = request_words(&host).len();
            host.runtime.running.set(false);
            host.crash_after_undone.set(Some(SECOND_SWAP));
            let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
            assert_ne!(exit, 0, "{way:?}: {line}");
            assert!(unfinished(&root));
            assert_eq!(on_phone(&root), (false, true));
            host.runtime.running.set(true);
            if selected {
                *host.runtime.selection.borrow_mut() = Some(hash);
            }
            let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
            assert_eq!(exit, u8::from(!selected), "{way:?}: {line}");
            assert_eq!(files(&root), if selected { new } else { old });
            assert!(since(&host, asked).is_empty(), "{way:?}");
            assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(HELD));
            assert!(!unfinished(&root));
        }

        // Undone: not while a Runtime runs that was sent it, then both files, the pause waiting on.
        let (host, root) = ready(temp.path(), &format!("undone-{back}"), way);
        let old = files(&root);
        let id = unanswered(&host, &root, way);
        let new = files(&root);
        let (line, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
        assert_eq!(exit, 1, "{way:?}: {line}");
        assert_eq!(
            top_value(&line, "install_refusal"),
            "change_applied",
            "{way:?}: {line}"
        );
        assert_eq!(
            line["next"],
            json!({"resume": ["op", "resume", id]}),
            "{way:?}: {line}"
        );
        assert_eq!(files(&root), new, "{way:?}");
        host.runtime.running.set(false);
        let (line, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
        assert_eq!(exit, 0, "{way:?}: {line}");
        assert_eq!(files(&root), old, "{way:?}");
        assert_eq!(line["hold"]["kept"], json!(true), "{way:?}: {line}");
        assert_eq!(
            line["next"],
            json!({"resume": [["resume", TARGET]]}),
            "{way:?}: {line}"
        );
        assert!(!unfinished(&root), "{way:?}");
    }
}

// Goes red when the pause is ended while the configuration in place may name the new device, which the next
// start would run the application on, and when it is kept though both files name the one before.
#[test]
fn swap_t7_another_hands_file_that_has_the_change_keeps_the_pause() {
    let temp = TempDir::new().expect("tempdir");
    // A different private file invalidates even an otherwise proven group rejection.
    let (host, phone) = grouped(temp.path(), "group-theirs", true, 52);
    let root = &phone.root;
    let before = journals(root);
    phone.answer.set(FakeChange::Lost { applied: false });
    let (line, exit) = phone.ask_group(&host);
    assert_ne!(exit, 0, "{line}");
    let (id, _) = the_operation(root, &before);
    let mut bytes = files(root).1.expect("installed group");
    bytes.push(b'\n');
    fs::write(binding_file(root).expect("binding file"), &bytes).expect("external edit");
    phone.visible.set(true);
    let (line, exit) = rescue_line(&host, root, "op resume", json!({"op": id}));
    assert_ne!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_operation_interrupted");
    assert_eq!(files(root).1, Some(bytes));
    assert!(unfinished(root));
    phone.check_group(&host, &GROUP_CALLS);

    // A rejection is not permission to overwrite somebody else's file, even a second
    // rendering of the same rows. Nor can undo step around that check.
    let (host, phone) = guarded(temp.path(), "binding-theirs", true);
    let root = &phone.root;
    let before = journals(root);
    phone.answer.set(FakeChange::Lost { applied: false });
    let (line, exit) = phone.ask(&host, false);
    assert_ne!(exit, 0, "{line}");
    let (id, _) = the_operation(root, &before);
    let mut bytes = files(root).1.expect("new private file");
    bytes.push(b'\n');
    fs::write(binding_file(root).expect("live file"), &bytes).expect("other writer");
    let theirs = files(root);
    phone.visible.set(true);
    for command in ["op resume", "undo"] {
        let (line, exit) = rescue_line(&host, root, command, json!({"op": id}));
        assert_ne!(exit, 0, "{line}");
        assert_eq!(top_code(&line), "install_operation_interrupted");
        assert!(unfinished(root));
        assert_eq!(files(root), theirs);
        assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(HELD));
    }
    phone.check_calls(
        &host,
        &["stage", "dry run", "prepare", "submit", "terminal"],
    );

    for way in [Way::ToPhone, Way::Back] {
        for has_the_change in [true, false] {
            let label = format!("{way:?}, has the change {has_the_change}");
            let name = format!("theirs-{}-{has_the_change}", way == Way::Back);
            let (host, root) = ready(temp.path(), &name, way);
            let old = files(&root);
            // The configuration written over once both files are in, from the version that has the change or
            // from the one that has not.
            {
                let watched = root.clone();
                let before = old.0.clone();
                *host.on_step.borrow_mut() = Some(Box::new(move |n| {
                    if n != SECOND_SWAP {
                        return;
                    }
                    let path = watched.join(CONFIG);
                    let mut bytes = if has_the_change {
                        fs::read(&path).expect("the configuration")
                    } else {
                        before.clone()
                    };
                    bytes.push(b'\n');
                    fs::write(path, bytes).expect("another hand's write");
                }));
            }
            answers(
                &host,
                [
                    FakeChange::Moved(TARGET),
                    FakeChange::Refused("instance_not_quiet"),
                ],
            );
            let (line, exit) = change(&host, &root, way);
            host.on_step.replace(None);
            assert_eq!(exit, 1, "{label}: {line}");
            assert_eq!(
                top_value(&line, "install_refusal"),
                "config_refused_by_target",
                "{label}: {line}"
            );
            let there = (way == Way::ToPhone) == has_the_change;
            assert_eq!(on_phone(&root), (there, there), "{label}: the two agree");
            assert_eq!(line["pair"]["in_configuration"], there, "{label}: {line}");
            assert_eq!(
                line["hold"]["kept"],
                json!(has_the_change),
                "{label}: {line}"
            );
            if has_the_change {
                assert_eq!(
                    host.runtime.pause_of(TARGET).as_deref(),
                    Some(HELD),
                    "{label}"
                );
                assert_eq!(line["device"]["alias"], TARGET, "{label}: {line}");
                assert!(line["device"]["note"].is_string(), "{label}: {line}");
                assert!(line.get("next").is_none(), "{label}: {line}");
            } else {
                assert_eq!(host.runtime.pause_of(TARGET), None, "{label}");
                assert_eq!(files(&root).1, old.1, "{label}");
                assert_eq!(
                    line["next"],
                    json!({"instance_device": again(way)}),
                    "{label}: {line}"
                );
            }
            assert!(!unfinished(&root), "{label}");
            assert_eq!(restarts(&host), 0, "{label}");
        }
    }
}

// Goes red when anything is held, swapped, journalled or restarted for a phone adb does not list, a
// `start_emulator` instruction, a takeover or a file another hand changed meanwhile, and when an
// instruction the new entry supersedes, or a run that does not end, leaves the application held.
#[test]
fn swap_t8_what_is_refused_before_a_file_is_moved_leaves_everything_as_it_was() {
    let temp = TempDir::new().expect("tempdir");
    for (case, members, reason, count) in [
        ("old", json!([ID_B, ID_A]), "interface_edge", 0),
        ("single", json!([ID_B, ID_A]), "unusable", 0),
        ("duplicate", json!([ID_B, ID_B]), "repeated", 0),
        ("missing", json!([ID_B]), "binding_source_invalid", 1),
        ("order", json!([ID_A, ID_B]), "binding_source_invalid", 1),
        (
            "extra",
            json!([ID_B, ID_A, "instance_0000000000000000000000000000000c"]),
            "binding_source_invalid",
            1,
        ),
        ("busy", json!([ID_B, ID_A]), "config_refused_by_target", 2),
    ] {
        let revision = if case == "old" { 51 } else { 52 };
        let (host, phone) = grouped(temp.path(), &format!("group-{case}"), true, revision);
        let root = &phone.root;
        let before = journals(root);
        let old = files(root);
        let mut params = phone.group_params();
        params["member"] = members.clone();
        if case == "single" {
            params["expect"] = json!(phone.ticket());
        } else if case == "busy" {
            phone.answer.set(FakeChange::Fenced(OTHER));
        }
        let (line, exit) = rescue_line(&host, root, "instance group-binding", params);
        assert_ne!(exit, 0, "{case}: {line}");
        if matches!(case, "duplicate" | "single") {
            let flag = if case == "duplicate" {
                "--member"
            } else {
                "--expect"
            };
            assert_eq!(top_code(&line), "actingctl_usage_invalid");
            assert_eq!(top_value(&line, "argument"), flag);
            assert_eq!(top_value(&line, "argument_problem"), reason);
        } else {
            assert_eq!(
                top_value(&line, "install_refusal"),
                reason,
                "{case}: {line}"
            );
        }
        assert_eq!(files(root), old);
        assert_eq!(journals(root), before);
        assert!(!unfinished(root));
        if count > 0 {
            assert_eq!(json!(phone.confirmed.take()), members);
        }
        phone.check_group(&host, &GROUP_CALLS[..count]);
    }

    for (case, why, calls) in [
        ("old", "interface_edge", &[][..]),
        ("group", "binding_source_invalid", &["stage"][..]),
        ("stale", "binding_ticket_changed", &["stage"][..]),
        (
            "busy",
            "config_refused_by_target",
            &["stage", "dry run"][..],
        ),
    ] {
        let (host, phone) = guarded(temp.path(), &format!("binding-{case}"), true);
        let root = &phone.root;
        match case {
            "old" => {
                let path = root.join("runtime").join("BUILD-MANIFEST.json");
                let mut manifest: Value =
                    serde_json::from_slice(&fs::read(&path).expect("manifest")).expect("JSON");
                manifest["interfaces"]["speaks"]["runtime-client"] = json!([18, 50]);
                write_json(&path, &manifest);
            }
            "group" => {
                phone.current.borrow_mut().registry[0].device_group = Some("shared".to_owned())
            }
            "stale" => phone.answer.set(FakeChange::Late),
            "busy" => phone.answer.set(FakeChange::Fenced(TARGET)),
            _ => unreachable!(),
        }
        let old = files(root);
        let before = journals(root);
        let (line, exit) = phone.ask(&host, false);
        assert_eq!(exit, 1, "{case}: {line}");
        assert_eq!(top_value(&line, "install_refusal"), why, "{case}: {line}");
        if case == "busy" {
            assert!(link_of(&line["outcome"], "instance_change_refused").is_some());
        }
        assert_eq!(files(root), old);
        assert_eq!(journals(root), before);
        assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(HELD));
        phone.check_calls(&host, calls);
    }

    let root_of = |name: &str| {
        let (host, root) = ready(temp.path(), name, Way::ToPhone);
        let state = (files(&root), journals(&root), request_words(&host).len());
        (host, root, state)
    };

    // The phone is not there any more; and the Runtime was told to start the emulator.
    let (host, root, (old, before, asked)) = root_of("no-phone");
    let key = phone_key(&root, LISTING);
    *host.adb_listing.borrow_mut() = Some(NO_DEVICE.to_owned());
    let (line, exit) = rescue_line(
        &host,
        &root,
        "instance device",
        json!({
            "alias": TARGET,
            "handset": "android",
            "device_key": key,
            "touch_backend": "adb_shell_input",
            "capture_backend": "adb",
        }),
    );
    assert_ne!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "device_key_unknown", "{line}");
    *host.adb_listing.borrow_mut() = Some(LISTING.to_owned());
    let told = format!("instance.{ID_A}.start_emulator");
    *host.runtime.instructions.borrow_mut() = vec![(told.clone(), "true".to_owned())];
    let (line, exit) = change(&host, &root, Way::ToPhone);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "instance_instruction_conflict",
        "{line}"
    );
    assert_eq!(top_value(&line, "config_key"), &json!(told), "{line}");
    assert!(since(&host, asked).is_empty());
    assert_eq!(files(&root), old);
    assert!(new_journals(&root, &before).is_empty());

    // Taken over: whose hold it is and until when, the hand-back and the command again.
    let (host, root, (old, before, asked)) = root_of("taken-over");
    host.runtime.pause_until(TARGET, TAKEOVER, DUE);
    answers(&host, [FakeChange::Moved(TARGET)]);
    let (line, exit) = change(&host, &root, Way::ToPhone);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(line["runtime_restarted"], json!(false), "{line}");
    assert_eq!(line["waiting_for"]["aliases"], json!([TARGET]), "{line}");
    assert_eq!(line["waiting_for"]["hold_reason"], TAKEOVER, "{line}");
    assert_eq!(line["waiting_for"]["due_at_unix_ms"], json!(DUE), "{line}");
    assert_eq!(
        line["next"],
        json!({
            "handback": ["handback", TARGET, "--takeover", TAKEOVER],
            "instance_device": again(Way::ToPhone),
        }),
        "{line}"
    );
    assert_eq!(since(&host, asked), ["dry run"]);
    assert_eq!(files(&root), old);
    assert!(new_journals(&root, &before).is_empty());
    assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(TAKEOVER));

    // Either file changed by another hand while check-config judged the candidate.
    for (name, refusal) in [
        ("base", "config_base_changed"),
        ("bindings", "bindings_changed"),
    ] {
        let (host, root, (_, before, asked)) = root_of(name);
        let path = if name == "base" {
            root.join(CONFIG)
        } else {
            binding_file(&root).expect("the binding file")
        };
        let hook: OnceHook = {
            let path = path.clone();
            Box::new(move || {
                let mut bytes = fs::read(&path).expect("the file");
                bytes.push(b'\n');
                fs::write(&path, bytes).expect("another hand's write");
            })
        };
        *host.programs.on_check_config.borrow_mut() = Some(hook);
        answers(&host, [FakeChange::Moved(TARGET)]);
        let (line, exit) = change(&host, &root, Way::ToPhone);
        assert_eq!(exit, 1, "{name}: {line}");
        assert_eq!(
            top_value(&line, "install_refusal"),
            refusal,
            "{name}: {line}"
        );
        assert_eq!(since(&host, asked), ["dry run"], "{name}");
        assert_eq!(on_phone(&root), (false, false), "{name}");
        assert!(new_journals(&root, &before).is_empty(), "{name}");
        assert_eq!(host.runtime.pause_of(TARGET), None, "{name}");
    }

    // A prebound phone needs no binding swap. Its file must still be the one that chose it,
    // before the first swap and before replay or verification, even with the new selection.
    for case in ["unchanged", "before", "after", "selected", "legacy"] {
        let (host, root) = ready(temp.path(), &format!("bound-{case}"), Way::Back);
        let path = binding_file(&root).expect("the binding file");
        let bound = fs::read_to_string(&path).expect("the first phone's binding");
        moved(&host, &root, Way::Back);
        resumed_by_hand(&host, TARGET);
        fs::write(&path, &bound).expect("prebind the first phone");
        let before = journals(&root);
        let key = phone_key(&root, LISTING);
        host.crash_after
            .set(Some(if case == "before" { 1 } else { 3 }));
        answers(
            &host,
            [FakeChange::Moved(TARGET), FakeChange::Moved(TARGET)],
        );
        let (line, exit) = change(&host, &root, Way::ToPhone);
        assert_ne!(exit, 0, "{case}: {line}");
        let (id, mut journal) = the_operation(&root, &before);
        assert_eq!(swapped(&journal), ["configuration"]);
        assert!(!journal.to_string().contains(&key));
        assert!(!journal.to_string().contains("NEUTRALSERIAL0201"));
        assert_eq!(
            fs::read_to_string(&path).expect("the original binding"),
            bound
        );
        if case == "legacy" {
            let record = journal["inputs"]["instance_device"]
                .as_object_mut()
                .expect("the move");
            assert!(record.remove("unchanged_bindings_sha256").is_some());
            write_json(
                &root
                    .join("install")
                    .join("operations")
                    .join(format!("{id}.json")),
                &journal,
            );
        } else if case != "unchanged" {
            let replaced = bound.replace("NEUTRALSERIAL0201", "NEUTRALSERIAL0202");
            assert_ne!(replaced, bound);
            fs::write(&path, replaced).expect("bind the second phone");
        }
        if case == "selected" {
            *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
        }
        let stopped = files(&root);
        let asked = request_words(&host).len();
        let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
        assert_eq!(files(&root), stopped, "{case}");
        assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(HELD));
        if case == "unchanged" {
            assert_eq!(exit, 0, "{case}: {line}");
            assert_eq!(since(&host, asked), ["apply"]);
            assert_moved(&host, &root, Way::ToPhone, &line, case);
        } else {
            assert_ne!(exit, 0, "{case}: {line}");
            assert_eq!(
                link_of(&line["outcome"], "install_command_refused").expect("the version refusal")
                    ["values"]["install_refusal"],
                "bindings_changed",
                "{case}: {line}"
            );
            assert!(since(&host, asked).is_empty());
            assert!(unfinished(&root));
        }
    }

    // A move between emulators leaves a missing file missing. Null is evidence of absence,
    // not a legacy operation with no evidence.
    let host = FakeHost::new(&temp.path().join("absent-work"));
    let root = phone_root(temp.path(), "absent", &host, ASKED);
    let before = journals(&root);
    assert!(binding_file(&root).is_none());
    answers(
        &host,
        [FakeChange::Moved(TARGET), FakeChange::Moved(TARGET)],
    );
    let (line, exit) = rescue_line(
        &host,
        &root,
        "instance device",
        json!({
            "alias": TARGET, "mumu_index": 2, "touch_backend": "neutral-touch",
            "capture_backend": "neutral-capture",
        }),
    );
    assert_eq!(exit, 0, "{line}");
    let (_, journal) = the_operation(&root, &before);
    assert_eq!(
        journal["inputs"]["instance_device"].get("unchanged_bindings_sha256"),
        Some(&Value::Null)
    );
    assert_eq!(swapped(&journal), ["configuration"]);
    assert!(binding_file(&root).is_none());

    // In the hold, before a file is moved: an instruction the entry supersedes, as on the restart path; and
    // a run that goes on past the hold's time.
    let (host, root, (old, _, asked)) = root_of("superseded");
    let told = format!("instance.{ID_A}.touch_backend");
    *host.runtime.instructions.borrow_mut() = vec![(told.clone(), "\"neutral-touch\"".to_owned())];
    host.programs
        .instruction_drops
        .borrow_mut()
        .insert(told, "config_override_superseded".to_owned());
    answers(&host, [FakeChange::Moved(TARGET)]);
    let (line, exit) = change(&host, &root, Way::ToPhone);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "instance_instruction_conflict",
        "{line}"
    );
    assert_eq!(
        since(&host, asked),
        [
            "dry run".to_owned(),
            format!("pause {TARGET} {HELD}"),
            format!("resume {TARGET}"),
        ]
    );
    assert_eq!(files(&root), old);
    assert_eq!(host.runtime.pause_of(TARGET), None);
    assert!(!unfinished(&root));

    // A new backend instruction between the lost answer and the replay needs the same check.
    // Refusing the replay cannot resolve the original request.
    let (host, root, _) = root_of("new-instruction");
    let id = unanswered(&host, &root, Way::ToPhone);
    let new = files(&root);
    let asked = request_words(&host).len();
    let key = format!("instance.{ID_A}.touch_backend");
    *host.runtime.instructions.borrow_mut() = vec![(key.clone(), "\"neutral-touch\"".to_owned())];
    host.programs
        .instruction_drops
        .borrow_mut()
        .insert(key, "config_override_superseded".to_owned());
    let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
    assert_ne!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_operation_interrupted", "{line}");
    assert_eq!(
        link_of(&line["outcome"], "install_command_refused").expect("the instruction refusal")["values"]
            ["install_refusal"],
        "instance_instruction_conflict",
        "{line}"
    );
    assert_eq!(
        line["next"]["resume"],
        json!(["op", "resume", id]),
        "{line}"
    );
    assert!(since(&host, asked).is_empty());
    assert_eq!(files(&root), new);
    assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(HELD));
    assert!(unfinished(&root));

    let (host, root, (old, _, asked)) = root_of("runs-on");
    host.runtime
        .incomplete_pause
        .borrow_mut()
        .insert(TARGET.to_owned(), 1);
    answers(&host, [FakeChange::Moved(TARGET)]);
    let (line, exit) = change(&host, &root, Way::ToPhone);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "runtime_stop_failed",
        "{line}"
    );
    assert_eq!(
        since(&host, asked),
        [
            "dry run".to_owned(),
            format!("pause {TARGET} {HELD} incomplete"),
        ]
    );
    assert_eq!(files(&root), old);
    assert_eq!(host.runtime.pause_of(TARGET), None);
    assert!(!unfinished(&root));
}

// Goes red when `config restore` of a file that changes the device is applied without a restart, its hold
// then ended with the application on another device, and when an application moved from one phone to
// another is judged by the phone it leaves.
#[test]
fn swap_t9_config_restore_and_another_phone_restart_as_before() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work-restore"));
    let root = phone_root(temp.path(), "restore", &host, ASKED);
    let line = moved(&host, &root, Way::ToPhone);
    resumed_by_hand(&host, TARGET);
    let asked = request_words(&host).len();
    answers(&host, [FakeChange::Moved(TARGET)]);
    let (line, exit) = rescue_line(
        &host,
        &root,
        "config restore",
        json!({"backup": line["backup"]}),
    );
    assert_eq!(exit, 0, "{line}");
    assert_eq!(
        step_named(&line, "dry_run")["result"]["changed_members"],
        json!(MOVED_MEMBERS),
        "{line}"
    );
    let words = since(&host, asked);
    assert!(!words.iter().any(|call| call == "apply"), "{words:?}");
    assert_eq!(restarts(&host), 1, "{words:?}");

    let (host, root) = ready(temp.path(), "phones", Way::Back);
    let asked = request_words(&host).len();
    *host.adb_listing.borrow_mut() = Some(OTHER_LISTING.to_owned());
    let mut params = phone_params(&root, OTHER_LISTING, "maatouch");
    let old = files(&root);
    let before = journals(&root);
    params["hot_only"] = json!(true);
    let (line, exit) = rescue_line(&host, &root, "instance device", params.clone());
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top_value(&line, "config_key"), "device_binding");
    assert!(since(&host, asked).is_empty());
    assert_eq!(files(&root), old);
    assert_eq!(journals(&root), before);
    params["hot_only"] = json!(false);
    let (line, exit) = rescue_line(&host, &root, "instance device", params);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["runtime_restarted"], json!(true), "{line}");
    let words = since(&host, asked);
    assert!(!words.iter().any(|call| call == "dry run"), "{words:?}");
    assert_eq!(restarts(&host), 1, "{words:?}");
    assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(HELD));
}

// Goes red when a change whose application nothing holds any more is said to be done.
#[test]
fn swap_t10_a_pause_lost_with_the_change_fails_the_checks() {
    let temp = TempDir::new().expect("tempdir");
    let (host, root) = ready(temp.path(), "lost", Way::ToPhone);
    let id = unanswered(&host, &root, Way::ToPhone);
    *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
    resumed_by_hand(&host, TARGET);

    let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "post_check_failed",
        "{line}"
    );
    assert_eq!(line["failed_checks"], json!(["pauses"]), "{line}");
    assert!(line.get("hold").is_none(), "{line}");
    assert_eq!(
        line["next"],
        json!({"pause_changed": ["pause", TARGET, "--reason", HELD]}),
        "{line}"
    );
    assert!(line["device"]["note"].is_string(), "{line}");
    assert_eq!(on_phone(&root), (true, true));
    assert!(!unfinished(&root));

    // A takeover between attempts may not be borrowed, nor counted as a lasting pause once
    // the original request is seen to have taken effect.
    for way in [Way::ToPhone, Way::Back] {
        let (host, root) = ready(temp.path(), &format!("deadline-{way:?}"), way);
        let id = unanswered(&host, &root, way);
        let new = files(&root);
        let asked = request_words(&host).len();
        host.runtime.pause_until(TARGET, TAKEOVER, DUE);
        let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
        assert_ne!(exit, 0, "{way:?}: {line}");
        assert_eq!(top_code(&line), "install_operation_interrupted", "{line}");
        assert_eq!(line["waiting_for"]["hold_reason"], TAKEOVER, "{line}");
        assert_eq!(line["waiting_for"]["due_at_unix_ms"], json!(DUE), "{line}");
        assert_eq!(
            line["next"]["resume"],
            json!(["op", "resume", id]),
            "{line}"
        );
        assert!(unfinished(&root));
        *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
        let (line, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
        assert_eq!(exit, 1, "{way:?}: {line}");
        assert_eq!(line["failed_checks"], json!(["pauses"]), "{line}");
        assert_eq!(line["device"]["pause_reason"], TAKEOVER, "{line}");
        assert_eq!(line["device"]["due_at_unix_ms"], json!(DUE), "{line}");
        assert!(line.get("hold").is_none(), "{line}");
        assert!(since(&host, asked).is_empty());
        assert_eq!(files(&root), new);
        assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(TAKEOVER));
        assert!(!unfinished(&root));
    }
}

// Goes red when the application's pause another party set is replaced, ended or said to be the command's.
#[test]
fn swap_t11_another_partys_pause_is_neither_taken_nor_ended() {
    let temp = TempDir::new().expect("tempdir");
    // The status after a successful pause may show a new pause with exactly the same reason.
    // Only the receipt's revision is ours.
    let (host, root) = ready(temp.path(), "replaced", Way::Back);
    let old = files(&root);
    let asked = request_words(&host).len();
    host.runtime.replace_pause.set(true);
    answers(
        &host,
        [
            FakeChange::Moved(TARGET),
            FakeChange::Refused("unsupported_change"),
        ],
    );
    let (line, exit) = change_with(&host, &root, Way::Back, true);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top_value(&line, "install_refusal"), "hold_not_owned");
    assert_eq!(
        since(&host, asked),
        ["dry run".to_owned(), format!("pause {TARGET} {HELD}")]
    );
    assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(HELD));
    assert_eq!(files(&root), old);
    assert!(line.get("hold").is_none());

    let (host, root) = ready(temp.path(), "theirs", Way::ToPhone);
    host.runtime.pause_as(TARGET, PERSON);
    let old = files(&root);
    let asked = request_words(&host).len();
    answers(
        &host,
        [
            FakeChange::Moved(TARGET),
            FakeChange::Refused("discovery_failed"),
        ],
    );
    let (line, exit) = change(&host, &root, Way::ToPhone);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(files(&root), old);
    assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(PERSON));

    let line = moved(&host, &root, Way::ToPhone);
    assert_eq!(
        since(&host, asked),
        ["dry run", "apply", "dry run", "apply"]
    );
    assert_eq!(on_phone(&root), (true, true));
    assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(PERSON));
    assert!(line.get("hold").is_none(), "{line}");
    assert!(line.get("next").is_none(), "{line}");
    assert_eq!(line["device"]["pause_reason"], PERSON, "{line}");
    assert!(line["device"]["note"].is_string(), "{line}");
}

/// The bytes of the configuration and of the binding file ([`files`]).
type Files = (Vec<u8>, Option<Vec<u8>>);
/// The host, the connection, both files before the operation, and its id.
type StoppedBinding = (FakeHost, Rc<Binding>, Files, String);

/// A change of a handset's private binding stopped at `stop` and left there, its session's calls
/// forgotten. Each `kind` is one way the file changes, each `stop` one place of the operation.
fn stopped_binding(base: &Path, kind: &str, stop: &str, case: &str) -> StoppedBinding {
    let name = format!("gone-{kind}-{stop}-{case}").replace(' ', "-");
    let (host, phone) = match kind {
        "group" => grouped(base, &name, true, 52),
        _ => guarded(base, &name, kind != "first bind"),
    };
    let before = journals(&phone.root);
    let old = files(&phone.root);
    match stop {
        "before the swap" => host.crash_between_renames.set(Some(1)),
        "before the send" => host.crash_after.set(Some(1)),
        "unanswered" => phone.answer.set(FakeChange::Lost { applied: false }),
        "applied unanswered" => phone.answer.set(FakeChange::Lost { applied: true }),
        "answered" => phone.visible.set(false),
        other => panic!("{other}"),
    }
    let (line, exit) = if kind == "group" {
        phone.ask_group(&host)
    } else {
        phone.ask(&host, kind == "unbind")
    };
    assert_ne!(exit, 0, "{name}: {line}");
    let (id, _) = the_operation(&phone.root, &before);
    assert!(unfinished(&phone.root), "{name}");
    assert_eq!(files(&phone.root).1 != old.1, stop != "before the swap");
    phone.calls.take();
    (host, phone, old, id)
}

/// Another hand's write of the binding file of `root`: the same rows, other bytes. Both files after it.
fn their_write(root: &Path) -> Files {
    let file = binding_file(root).expect("the binding file");
    let mut bytes = fs::read(&file).expect("its bytes");
    bytes.push(b'\n');
    fs::write(&file, bytes).expect("another hand's write");
    files(root)
}

// Goes red when an operation whose Runtime is gone cannot be settled, which keeps every start, release
// and placement waiting for it: under another owner, whether or not the ledger holds the request or can be
// read, by what that owner uses and the file together and never by one of them; with no Runtime, a recorded
// success by its file left in place, an undo of it refused, and anything else by the file from before, the
// request taken or not. When another change's file keeps the operation unfinished for good, or is moved by
// it. And when the watchdog's reading of these very journals passes any state but the two it names.
#[test]
fn swap_t12_a_binding_whose_runtime_is_gone_is_settled_by_the_next_or_taken_back() {
    use crate::watchdog::install_state::{awaits_only_its_answer, owes_only_its_end};
    const KINDS: [&str; 4] = ["first bind", "bind", "unbind", "group"];
    const STOPS: [&str; 5] = [
        "before the swap",
        "before the send",
        "unanswered",
        "applied unanswered",
        "answered",
    ];
    let temp = TempDir::new().expect("tempdir");
    let resume = |host: &FakeHost, root: &Path, id: &str| {
        rescue_line(host, root, "op resume", json!({"op": id}))
    };

    // No Runtime runs. A recorded success stays with its file; of any other the file from before goes
    // back, byte for byte, and nothing is said to have taken effect.
    for kind in KINDS {
        for stop in STOPS {
            for command in ["op resume", "undo"] {
                let label = format!("{kind}, {stop}, {command}");
                let (host, phone, old, id) = stopped_binding(temp.path(), kind, stop, command);
                let root = &phone.root;
                let installed = files(root);
                assert_eq!(
                    awaits_only_its_answer(root, &id),
                    stop.ends_with("unanswered"),
                    "{label}"
                );
                assert_eq!(owes_only_its_end(root, &id), stop == "answered", "{label}");
                host.runtime.running.set(false);
                let (line, exit) = rescue_line(&host, root, command, json!({"op": id}));
                if stop == "answered" {
                    let (line, exit) = if command == "undo" {
                        assert_ne!(exit, 0, "{label}: {line}");
                        assert!(line.to_string().contains("change_applied"), "{line}");
                        assert_eq!(line["next"], json!({"resume": ["op", "resume", id]}));
                        assert!(unfinished(root), "{label}");
                        assert_eq!(files(root), installed, "{label}");
                        resume(&host, root, &id)
                    } else {
                        (line, exit)
                    };
                    assert_eq!(exit, 0, "{label}: {line}");
                    assert_eq!(line["applied"], true, "{label}: {line}");
                    assert_eq!(line["settled_by"], "answered", "{label}: {line}");
                    assert_eq!(files(root), installed, "{label}");
                    assert!(!unfinished(root), "{label}");
                    let journal = journal_of(root, &id);
                    assert_eq!(step_of(&journal, "swap_file")["state"], "done", "{label}");
                    phone.check_calls(&host, &[]);
                    continue;
                }
                if command == "undo" {
                    assert_eq!(exit, 0, "{label}: {line}");
                    assert_eq!(top_code(&line), "install_command_done", "{label}: {line}");
                } else {
                    assert_eq!(exit, 1, "{label}: {line}");
                    assert_eq!(
                        top_value(&line, "install_refusal"),
                        if stop.starts_with("before") {
                            "binding_not_submitted"
                        } else {
                            "runtime_not_running"
                        },
                        "{label}: {line}"
                    );
                }
                assert_eq!(line["applied"], false, "{label}: {line}");
                assert_eq!(line["settled_by"], "returned", "{label}: {line}");
                assert!(line["note"].is_string(), "{label}: {line}");
                assert!(line.get("next").is_none(), "{label}: {line}");
                assert_eq!(files(root), old, "{label}");
                assert!(!unfinished(root), "{label}");
                let journal = journal_of(root, &id);
                assert_eq!(step_of(&journal, "swap_file")["state"], "undone");
                // No Runtime was asked anything, and no pause touched.
                phone.check_calls(&host, &[]);
            }
        }
    }

    // Another owner started on the candidate: it uses what the file says, so the change is in effect,
    // whether the ledger holds the original request, holds its refusal or nothing of it.
    for kind in KINDS {
        for (case, applied, visible) in [
            ("found", true, true),
            ("refused", false, true),
            ("not found", false, false),
        ] {
            let label = format!("{kind}, {case}");
            let (host, phone, _, id) = stopped_binding(temp.path(), kind, "unanswered", case);
            let root = &phone.root;
            let installed = files(root);
            phone.answer.set(FakeChange::Lost { applied });
            phone.visible.set(visible);
            phone.starts_again(&host);

            // An undo would take away the file this owner runs on.
            let (line, exit) = rescue_line(&host, root, "undo", json!({"op": id}));
            assert_ne!(exit, 0, "{label}: {line}");
            assert_eq!(top_code(&line), "install_operation_interrupted");
            assert!(line.to_string().contains("change_applied"), "{line}");
            assert_eq!(line["next"], json!({"resume": ["op", "resume", id]}));
            assert!(unfinished(root), "{label}");

            let (line, exit) = resume(&host, root, &id);
            assert_eq!(exit, 0, "{label}: {line}");
            assert_eq!(line["applied"], true, "{label}: {line}");
            assert_eq!(line["settled_by"], "in_use", "{label}: {line}");
            assert_eq!(files(root), installed, "{label}");
            assert!(!unfinished(root), "{label}");
            let journal = journal_of(root, &id);
            let proof = if kind == "group" {
                &step_of(&journal, "apply_group_binding")["evidence"]
            } else {
                &step_of(&journal, "apply_binding")["evidence"]
            };
            assert_eq!(proof["settled_by"], "in_use", "{label}");
            assert_eq!(proof["ledger"].is_null(), !visible, "{label}: {journal}");
            if visible {
                assert_eq!(proof["ledger"]["terminal"], json!(phone.event.get()));
                assert_eq!(proof["ledger"]["rejected"].is_null(), applied, "{label}");
            }
            let asked: &[&str] = if visible {
                &["terminal"]
            } else {
                &["terminal", "terminal"]
            };
            phone.check_calls(&host, asked);
        }
    }

    // That owner's ledger cannot be read: said in the answer and the record, and no reason to leave the
    // operation unfinished.
    let (host, phone, _, id) = stopped_binding(temp.path(), "bind", "unanswered", "unreadable");
    let root = &phone.root;
    phone.unreadable.set(true);
    phone.starts_again(&host);
    let (line, exit) = resume(&host, root, &id);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["settled_by"], "in_use", "{line}");
    assert_eq!(line["lookup_failed"]["code"], "shutdown_wait_timeout");
    let journal = journal_of(root, &id);
    let proof = &step_of(&journal, "apply_binding")["evidence"];
    assert_eq!(proof["lookup_failed"], line["lookup_failed"], "{journal}");
    assert!(proof["ledger"].is_null(), "{journal}");
    assert!(!unfinished(root));
    phone.check_calls(&host, &["terminal"]);

    // Stopped before the send, its swap not recorded or recorded, and another owner started on what
    // the file says then. Nothing was sent, so nothing is looked up.
    for (stop, applied) in [("before the swap", false), ("before the send", true)] {
        let (host, phone, old, id) = stopped_binding(temp.path(), "bind", stop, "later");
        let root = &phone.root;
        phone.starts_again(&host);
        let (line, exit) = resume(&host, root, &id);
        assert_eq!(exit, u8::from(!applied), "{stop}: {line}");
        if !applied {
            assert_eq!(top_value(&line, "install_refusal"), "binding_not_submitted");
            assert_eq!(files(root), old);
        }
        assert_eq!(line["applied"], applied, "{stop}: {line}");
        assert_eq!(line["settled_by"], "in_use", "{stop}: {line}");
        assert!(!unfinished(root), "{stop}");
        phone.check_calls(&host, &[]);
    }

    // One side alone settles nothing: this owner still on the file from before, the candidate in
    // place; or started on the candidate, another hand's file in place since. Nothing is moved. Once
    // that owner is gone too, the candidate goes back and the other hand's file stays.
    for theirs in [false, true] {
        let case = if theirs { "theirs" } else { "apart" };
        let (host, phone, old, id) = stopped_binding(temp.path(), "bind", "unanswered", case);
        let root = &phone.root;
        if theirs {
            phone.starts_again(&host);
            their_write(root);
        } else {
            phone.current.borrow_mut().owner_epoch = an_epoch();
        }
        let there = files(root);
        for command in ["op resume", "undo"] {
            let (line, exit) = rescue_line(&host, root, command, json!({"op": id}));
            assert_ne!(exit, 0, "{case}: {line}");
            assert_eq!(top_code(&line), "install_operation_interrupted");
            assert_eq!(files(root), there, "{case}");
            assert!(unfinished(root), "{case}");
        }
        host.runtime.running.set(false);
        let (line, exit) = resume(&host, root, &id);
        assert_eq!(exit, 1, "{case}: {line}");
        assert_eq!(
            line["settled_by"],
            if theirs { "superseded" } else { "returned" },
            "{case}: {line}"
        );
        assert!(!unfinished(root), "{case}");
        assert_eq!(files(root), if theirs { there } else { old }, "{case}");
    }

    // Another change made directly meanwhile, which whoever answers uses: this one ends as overtaken,
    // whatever it was answered and whichever command asks, and that change stays. So it does with no
    // Runtime, and where somebody put the file from before back after a recorded success.
    for (case, stop, owner, command) in [
        ("sent, a later owner", "unanswered", "later", "op resume"),
        ("answered, a later owner", "answered", "later", "undo"),
        ("answered, its own owner", "answered", "own", "op resume"),
        ("unsent, its own owner", "before the send", "own", "undo"),
        ("sent, none", "unanswered", "none", "undo"),
        ("answered, none", "answered", "none", "op resume"),
        ("answered, put back", "answered", "put back", "op resume"),
    ] {
        let name = case.replace(',', "");
        let (host, phone, old, id) = stopped_binding(temp.path(), "bind", stop, &name);
        let root = &phone.root;
        let there = if owner == "put back" {
            let file = binding_file(root).expect("the binding file");
            fs::write(file, old.1.as_ref().expect("its bytes before")).expect("put back by hand");
            files(root)
        } else {
            their_write(root)
        };
        phone.visible.set(true);
        match owner {
            "later" => phone.starts_again(&host),
            "own" => phone.current.borrow_mut().file = binding_version(&phone.state),
            _ => host.runtime.running.set(false),
        }
        let (line, exit) = rescue_line(&host, root, command, json!({"op": id}));
        assert_eq!(exit, 1, "{case}: {line}");
        assert_eq!(
            top_value(&line, "install_refusal"),
            "bindings_changed",
            "{case}: {line}"
        );
        assert_eq!(line["settled_by"], "superseded", "{case}: {line}");
        // That change may hold this one's row as well: neither yes nor no is said of it.
        for member in ["applied", "changed"] {
            assert_eq!(line.get(member), Some(&Value::Null), "{case}: {line}");
        }
        assert!(line["note"].is_string(), "{case}: {line}");
        assert!(line.get("next").is_none(), "{case}: {line}");
        assert_eq!(files(root), there, "{case}");
        assert!(!unfinished(root), "{case}");
    }

    // Ended so and not yet retired: nothing of it is left to compare.
    let (host, phone, _, id) = stopped_binding(temp.path(), "bind", "answered", "retire overtaken");
    let root = &phone.root;
    let there = their_write(root);
    host.runtime.running.set(false);
    host.crash_before_retire.set(true);
    let (line, exit) = resume(&host, root, &id);
    assert_ne!(exit, 0, "{line}");
    assert!(unfinished(root));
    let (line, exit) = resume(&host, root, &id);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(line["settled_by"], "superseded", "{line}");
    assert_eq!(files(root), there);
    assert!(!unfinished(root));

    // The stopped rule first: an actingd under the root keeps the file from being moved.
    let (host, phone, old, id) = stopped_binding(temp.path(), "bind", "unanswered", "running");
    let root = &phone.root;
    let installed = files(root);
    host.runtime.running.set(false);
    host.processes.borrow_mut().push(RunningImage {
        pid: 7_777,
        path: format!("{}\\runtime\\actingcommand-actingd.exe", root.display()),
        mcp_serve: false,
        parent_pid: None,
    });
    let (line, exit) = resume(&host, root, &id);
    assert_ne!(exit, 0, "{line}");
    assert!(line.to_string().contains("runtime_running"), "{line}");
    assert_eq!(files(root), installed);
    assert!(awaits_only_its_answer(root, &id));
    host.processes.borrow_mut().clear();

    // Stopped in the middle of the return: no start is made beside it any more, and it is ended by
    // the next run, with no Runtime or under one started by hand on the file it put back.
    host.crash_after_undone.set(Some(1));
    let (line, exit) = resume(&host, root, &id);
    assert_ne!(exit, 0, "{line}");
    assert!(unfinished(root));
    assert_eq!(files(root), old);
    assert!(!awaits_only_its_answer(root, &id));
    phone.visible.set(false);
    phone.starts_again(&host);
    let (line, exit) = resume(&host, root, &id);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top_value(&line, "install_refusal"), "post_check_failed");
    assert_eq!(line["settled_by"], "in_use", "{line}");
    assert!(line["note"].is_string(), "{line}");
    assert_eq!(files(root), old);
    assert!(!unfinished(root));

    // Ended and not yet retired when its Runtime went away: its recorded end stands while the files
    // are still what it ended with.
    for (case, later) in [("retire later", true), ("retire stopped", false)] {
        let (host, phone) = guarded(temp.path(), &case.replace(' ', "-"), true);
        let root = &phone.root;
        let before = journals(root);
        host.crash_before_retire.set(true);
        let (line, exit) = phone.ask(&host, false);
        assert_ne!(exit, 0, "{case}: {line}");
        let (id, _) = the_operation(root, &before);
        let installed = files(root);
        assert!(unfinished(root), "{case}");
        assert!(!awaits_only_its_answer(root, &id), "{case}");
        assert!(!owes_only_its_end(root, &id), "{case}");
        host.runtime.running.set(false);
        if later {
            phone.starts_again(&host);
        }
        let (line, exit) = resume(&host, root, &id);
        assert_eq!(exit, 0, "{case}: {line}");
        assert_eq!(line["applied"], true, "{case}: {line}");
        assert!(line.get("settled_by").is_none(), "{case}: {line}");
        assert_eq!(files(root), installed, "{case}");
        assert!(!unfinished(root), "{case}");
    }
}

// Goes red when, with no Runtime running, a change another Runtime was started on since, and was ready,
// goes back to the file from before: that one may have used it for days. When an owner of the state root
// that was no such Runtime, the asked one itself, an offline command's, ended half way or not, or a start
// that failed before it was ready, keeps a change nobody answered or has its undo refused, or an owner
// journal that does not read goes unsaid. When an undo that stopped half way before such a start keeps the
// operation unfinished for good. And when `op resume` of a recorded success that its own Runtime's changed
// settings keep from ending names no way out, or the restart it names does not let it end.
#[test]
fn swap_t13_a_binding_another_runtime_was_started_on_since_stays() {
    use OwnerRun::{Cut, Died, Failed, Offline, Stopped};
    const LATER: &str = "epoch-later";
    let temp = TempDir::new().expect("tempdir");
    let resume = |host: &FakeHost, root: &Path, id: &str| {
        rescue_line(host, root, "op resume", json!({"op": id}))
    };
    let asked = |phone: &Binding| {
        let epoch = json!(phone.current.borrow().owner_epoch);
        epoch.as_str().expect("the asked owner's epoch").to_owned()
    };

    // Sent or not, taken or not: what counts is that it ran on the file, whether it stopped or died.
    for kind in ["first bind", "bind", "unbind", "group"] {
        for stop in ["before the send", "unanswered", "applied unanswered"] {
            for run in [Stopped, Died] {
                let label = format!("{kind}, {stop}, {run:?}");
                let (host, phone, _, id) =
                    stopped_binding(temp.path(), kind, stop, &format!("{run:?}"));
                let root = &phone.root;
                let installed = files(root);
                write_owners(root, &[(asked(&phone).as_str(), Died), (LATER, run)]);
                host.runtime.running.set(false);

                let (line, exit) = rescue_line(&host, root, "undo", json!({"op": id}));
                assert_ne!(exit, 0, "{label}: {line}");
                assert!(line.to_string().contains("change_applied"), "{line}");
                assert!(unfinished(root), "{label}");

                let (line, exit) = resume(&host, root, &id);
                assert_eq!(exit, 0, "{label}: {line}");
                assert_eq!(line["applied"], true, "{label}: {line}");
                assert_eq!(line["changed"], true, "{label}: {line}");
                assert_eq!(line["settled_by"], "later_start", "{label}: {line}");
                assert!(line["note"].is_string(), "{label}: {line}");
                assert_eq!(files(root), installed, "{label}");
                assert!(!unfinished(root), "{label}");
                let journal = journal_of(root, &id);
                assert_eq!(step_of(&journal, "swap_file")["state"], "done", "{label}");
                phone.check_calls(&host, &[]);
            }
        }
    }

    // No Runtime was ready on it, or a journal that cannot say: the file from before goes back.
    for (case, since, command) in [
        ("asked alone", None, "op resume"),
        ("offline", Some(Offline), "op resume"),
        ("offline cut", Some(Cut), "op resume"),
        ("offline cut, undo", Some(Cut), "undo"),
        ("failed start", Some(Failed), "op resume"),
        ("failed start, undo", Some(Failed), "undo"),
        ("unread", None, "op resume"),
    ] {
        let name = case.replace(',', "");
        let (host, phone, old, id) = stopped_binding(temp.path(), "bind", "unanswered", &name);
        let root = &phone.root;
        let owner = asked(&phone);
        let mut owners = vec![(owner.as_str(), Died)];
        owners.extend(since.map(|run| (LATER, run)));
        write_owners(root, &owners);
        if case == "unread" {
            fs::write(phone.state.join("owner.lock"), "{}\n").expect("the journal");
        }
        host.runtime.running.set(false);
        let (line, exit) = rescue_line(&host, root, command, json!({"op": id}));
        assert_eq!(exit, u8::from(command != "undo"), "{case}: {line}");
        assert_eq!(line["applied"], false, "{case}: {line}");
        assert_eq!(line["settled_by"], "returned", "{case}: {line}");
        assert_eq!(files(root), old, "{case}");
        assert!(!unfinished(root), "{case}");
        let journal = journal_of(root, &id);
        for said in [&line, &step_of(&journal, "apply_binding")["evidence"]] {
            assert_eq!(
                said["lookup_failed"]["code"] == "watchdog_journal_unrecognised",
                case == "unread",
                "{case}: {said}"
            );
        }
    }

    // An undo that stopped before it moved a file, and a Runtime started by hand on the file still there:
    // `op resume`, while that one answers or once it is gone, ends the change as in effect.
    for answers in [true, false] {
        let case = if answers {
            "undo then answering"
        } else {
            "undo then gone"
        };
        let (host, phone, _, id) = stopped_binding(temp.path(), "bind", "unanswered", case);
        let root = &phone.root;
        let installed = files(root);
        let live = binding_file(root).expect("the binding file");
        let ms = id
            .strip_prefix("op-")
            .expect("the operation's milliseconds");
        let copy = super::files::with_suffix(&live, &format!(".prev-{ms}"));
        let aside = root.join("aside");
        fs::rename(&copy, &aside).expect("the copy from before, away");
        host.runtime.running.set(false);
        let (line, exit) = rescue_line(&host, root, "undo", json!({"op": id}));
        assert_ne!(exit, 0, "{case}: {line}");
        assert!(journal_of(root, &id)["undo"].is_object(), "{case}");
        assert_eq!(files(root), installed, "{case}");
        fs::rename(&aside, &copy).expect("the copy from before, back");
        if answers {
            phone.starts_again(&host);
        } else {
            write_owners(root, &[(asked(&phone).as_str(), Died), (LATER, Stopped)]);
        }
        let (line, exit) = resume(&host, root, &id);
        assert_eq!(exit, 0, "{case}: {line}");
        assert_eq!(line["applied"], true, "{case}: {line}");
        assert_eq!(
            line["settled_by"],
            if answers { "in_use" } else { "later_start" },
            "{case}: {line}"
        );
        assert_eq!(files(root), installed, "{case}");
        assert!(journal_of(root, &id)["undo"].is_null(), "{case}");
        assert!(!unfinished(root), "{case}");
    }

    // Its own owner answers and its success is recorded, but the settings are others by now: the answer
    // names the restart before the resume, and not while the answer is still owed.
    for recorded in [false, true] {
        let stop = if recorded { "answered" } else { "unanswered" };
        let (host, phone, _, id) = stopped_binding(temp.path(), "bind", stop, "settings");
        let root = &phone.root;
        let installed = files(root);
        phone.visible.set(recorded);
        phone.current.borrow_mut().overrides_observed_at_unix_ms = None;
        let (line, exit) = resume(&host, root, &id);
        assert_ne!(exit, 0, "{stop}: {line}");
        assert_eq!(line["next"], json!({"resume": ["op", "resume", id]}));
        assert!(unfinished(root), "{stop}");
        if !recorded {
            assert!(line.get("way_out").is_none(), "{line}");
            continue;
        }
        assert_eq!(
            line["way_out"]["steps"],
            json!([["restart"], ["op", "resume", id]]),
            "{line}"
        );
        assert!(line["way_out"]["note"].is_string(), "{line}");
        phone.starts_again(&host);
        let (line, exit) = resume(&host, root, &id);
        assert_eq!(exit, 0, "{line}");
        assert_eq!(line["settled_by"], "in_use", "{line}");
        assert_eq!(files(root), installed);
        assert!(!unfinished(root));
    }
}

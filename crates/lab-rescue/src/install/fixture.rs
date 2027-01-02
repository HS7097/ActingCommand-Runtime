// SPDX-License-Identifier: AGPL-3.0-only

// Test-only: the neutral builds, release folders and roots of the INST-1 gates, and the fake host
// they run `actingctl install` on. Every name is neutral; no file is a real program.

use super::host::{Host, Installer, Listener, NotFinished, NotRan, Ran, RunningImage};
use super::instance_hot::{Member, Owner, Pause, Reply, View};
use super::manifest::{Speaks, parse_declaration};
use super::runtime::{
    BindingSession, ChangeFailed, Closed, ConfigSeen, Drained, ExternalRunsSeen, InstanceSeen,
    PauseFailed, PauseReceipt, PauseSeen, PlanSeen, ResumeFailed, Resumed, RunsOf, RuntimeLink,
    RuntimeSeen,
};
use super::{Answer, Face, execute_as};
use crate::codes::ActingctlCode;
use crate::watchdog::decide::LiveOwner;
use crate::watchdog::start::{StartedProcess, StartedState, Target};
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{
    InstanceChange, InstanceChangeKind, InstanceDeviceChange, RunnerPausedTask,
    SchedulingPauseReason, SchedulingResumeSelfCheck,
};
use actingcommand_lab_ops::devices::{AcibCall, AcibRun, AdbRun, AliasRow, handset_in, row_of};
use actingcommand_lab_ops::initiator;
use actingcommand_runtime_client::{ClientCode, HandsetBindingTerminal, InstallInstanceWrite};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, UNIX_EPOCH};

pub(super) const C1: &str = "1111111111111111111111111111111111111111";
pub(super) const C2: &str = "2222222222222222222222222222222222222222";
pub(super) const REPOSITORY: &str = "neutral/runtime";
pub(super) const TAG: &str = "v0.0.1-test";

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// The interfaces both manifests of a neutral build declare: `actingd-config` up to revision 18
/// (INST-2, v0.12.19), whose check-config takes `--install-root` (revision 17, INST-1b-F fix
/// round 1).
pub(super) fn speaks() -> Value {
    json!({
        "actingd-config": [5, 18],
        "install-selection": [1, 1],
        "install-control": [0, 1],
        "ledger": [3, 4],
        "runtime-client": [2, 2],
        "package": [3, 5],
        "runtime-outcomes": [1, 1]
    })
}

/// One half of a neutral build: its manifest members and its files.
#[derive(Clone)]
pub(super) struct HalfSpec {
    pub(super) layout_key: &'static str,
    pub(super) layout: String,
    pub(super) repository: String,
    pub(super) commit: String,
    pub(super) speaks: Value,
    /// The listed files.
    pub(super) files: Vec<(String, Vec<u8>)>,
    /// Files the zip or folder carries that the manifest does not list.
    pub(super) unlisted: Vec<(String, Vec<u8>)>,
    /// Listed files written with other bytes than the manifest's.
    pub(super) altered: Vec<String>,
}

impl HalfSpec {
    pub(super) fn runtime(commit: &str) -> Self {
        Self {
            layout_key: "runtime_payload_layout",
            layout: "distribution-v1".to_owned(),
            repository: REPOSITORY.to_owned(),
            commit: commit.to_owned(),
            speaks: speaks(),
            files: vec![
                (
                    "actingcommand-actingd.exe".to_owned(),
                    format!("neutral daemon {commit}").into_bytes(),
                ),
                (
                    "actingctl.exe".to_owned(),
                    format!("neutral control {commit}").into_bytes(),
                ),
                (
                    "actingd.defaults.json".to_owned(),
                    br#"{"ledger_observer":{"open_timeout_ms":600000}}"#.to_vec(),
                ),
            ],
            unlisted: Vec::new(),
            altered: Vec::new(),
        }
    }

    pub(super) fn tools(commit: &str) -> Self {
        Self {
            layout_key: "tools_payload_layout",
            layout: "platform-tools-v3".to_owned(),
            repository: REPOSITORY.to_owned(),
            commit: commit.to_owned(),
            speaks: speaks(),
            files: vec![
                (
                    "actingledger.exe".to_owned(),
                    format!("neutral ledger {commit}").into_bytes(),
                ),
                ("actingwatch.exe".to_owned(), b"neutral launcher".to_vec()),
                (
                    "platform-tools/adb.exe".to_owned(),
                    b"neutral bridge".to_vec(),
                ),
            ],
            unlisted: Vec::new(),
            altered: Vec::new(),
        }
    }

    pub(super) fn manifest(&self) -> Value {
        let files = self
            .files
            .iter()
            .map(|(path, bytes)| {
                json!({"path": path, "size_bytes": bytes.len(), "sha256": sha256_hex(bytes)})
            })
            .collect::<Vec<_>>();
        let mut manifest = json!({
            "repository": self.repository,
            "commit_sha": self.commit,
            "tree_sha": self.commit,
            "files": files,
            "interfaces": {
                "schema_version": "actingcommand.component-interfaces.v1",
                "speaks": self.speaks,
            },
        });
        manifest[self.layout_key] = Value::String(self.layout.clone());
        manifest
    }

    /// Every entry as written: the manifest, the listed files (altered ones changed) and the
    /// unlisted ones.
    pub(super) fn entries(&self) -> Vec<(String, Vec<u8>)> {
        let mut entries = vec![(
            "BUILD-MANIFEST.json".to_owned(),
            serde_json::to_vec_pretty(&self.manifest()).expect("a manifest"),
        )];
        for (path, bytes) in &self.files {
            let mut bytes = bytes.clone();
            if self.altered.contains(path) {
                bytes.extend_from_slice(b" altered");
            }
            entries.push((path.clone(), bytes));
        }
        entries.extend(self.unlisted.iter().cloned());
        entries
    }

    pub(super) fn write_dir(&self, dir: &Path) {
        for (path, bytes) in self.entries() {
            let target = path
                .split('/')
                .fold(dir.to_path_buf(), |path, part| path.join(part));
            fs::create_dir_all(target.parent().expect("a parent")).expect("create a folder");
            fs::write(&target, bytes).expect("write a file");
        }
    }

    pub(super) fn write_zip(&self, path: &Path) {
        let mut writer = zip::ZipWriter::new(File::create(path).expect("create a zip"));
        for (name, bytes) in self.entries() {
            writer
                .start_file(name, zip::write::FileOptions::default())
                .expect("start a zip entry");
            writer.write_all(&bytes).expect("write a zip entry");
        }
        writer.finish().expect("finish a zip");
    }
}

/// A neutral build: its commit and both halves.
#[derive(Clone)]
pub(super) struct BuildSpec {
    pub(super) commit: String,
    pub(super) runtime: HalfSpec,
    pub(super) tools: HalfSpec,
}

impl BuildSpec {
    pub(super) fn new(commit: &str) -> Self {
        Self {
            commit: commit.to_owned(),
            runtime: HalfSpec::runtime(commit),
            tools: HalfSpec::tools(commit),
        }
    }

    /// Writes `runtime\` and `tools\` below `base`.
    pub(super) fn write_build(&self, base: &Path) {
        self.runtime.write_dir(&base.join("runtime"));
        self.tools.write_dir(&base.join("tools"));
    }

    pub(super) fn runtime_zip_name(&self) -> String {
        format!("actingcommand-runtime-{}.zip", self.commit)
    }

    pub(super) fn tools_zip_name(&self) -> String {
        format!("actingcommand-tools-{}.zip", self.commit)
    }

    /// A release folder: both zips and `SHA256SUMS`.
    pub(super) fn write_release(&self, dir: &Path) {
        fs::create_dir_all(dir).expect("create the release folder");
        self.runtime.write_zip(&dir.join(self.runtime_zip_name()));
        self.tools.write_zip(&dir.join(self.tools_zip_name()));
        let sums = [self.runtime_zip_name(), self.tools_zip_name()]
            .iter()
            .map(|name| {
                let bytes = fs::read(dir.join(name)).expect("read a zip");
                format!("{}  {name}\n", sha256_hex(&bytes))
            })
            .collect::<String>();
        fs::write(dir.join("SHA256SUMS"), sums).expect("write SHA256SUMS");
    }

    /// The release-facts document of a release folder as it is now: its files' digests.
    pub(super) fn facts(&self, dir: &Path) -> Value {
        let assets = [
            self.runtime_zip_name(),
            self.tools_zip_name(),
            "SHA256SUMS".to_owned(),
        ]
        .iter()
        .map(|name| {
            let bytes = fs::read(dir.join(name)).expect("read a release file");
            json!({"name": name, "size": bytes.len(), "digest": format!("sha256:{}", sha256_hex(&bytes))})
        })
        .collect::<Vec<_>>();
        json!({
            "repository": REPOSITORY,
            "tag": TAG,
            "commit": self.commit,
            "prerelease": true,
            "assets": assets,
        })
    }
}

/// Writes a facts document to `path`.
pub(super) fn write_json(path: &Path, value: &Value) {
    fs::write(path, serde_json::to_vec_pretty(value).expect("JSON")).expect("write JSON");
}

/// A single-location root whose live build is `build`: `runtime\`, `tools\` and a configuration
/// naming a state root outside the root.
pub(super) fn live_root(base: &Path, name: &str, build: &BuildSpec) -> PathBuf {
    let root = base.join(name);
    build.write_build(&root);
    let state = base.join(format!("{name}-state"));
    fs::create_dir_all(&state).expect("create the state root");
    write_json(
        &root.join("actingd.config.json"),
        &json!({
            "schema_version": "actingcommand.actingd.config.v1",
            "state_root": state,
            "bind_host": "127.0.0.1",
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": []
        }),
    );
    root
}

/// How an owner of [`write_owners`] went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OwnerRun {
    /// A Runtime that was ready, used a device and stopped in order.
    Stopped,
    /// A Runtime that was ready and whose process died: its journal ends open.
    Died,
    /// A start that took the state root, used a device and failed before it was ready.
    Failed,
    /// An offline command's: opened and closed, nothing between.
    Offline,
    /// An offline command's whose process was ended: opened, and nothing after.
    Cut,
}

/// The owner journal of `root`'s state root: `owners`, each its epoch and how it went, one after the
/// other, as the Runtime's owner guard writes them (`contracts/owner-journal.md`). And the log of each
/// that was a start, with actingd's ready line where it was ready.
pub(super) fn write_owners(root: &Path, owners: &[(&str, OwnerRun)]) {
    let bytes = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let config: Value = serde_json::from_slice(&bytes).expect("the configuration's JSON");
    let state_root = config["state_root"].as_str().expect("the state root");
    let logs = root.join("watchdog");
    fs::create_dir_all(&logs).expect("the log folder");
    let mut lines: Vec<Value> = Vec::new();
    let mut opened_at = 1_800_000_000_000_u64;
    for (pid, (epoch, run)) in (7_000_u32..).zip(owners) {
        if !matches!(run, OwnerRun::Offline | OwnerRun::Cut) {
            let mut text = "actingd vendor_output stdout=file stderr=file sink=open\n".to_owned();
            text.push_str(&start_lines(&[]));
            if *run != OwnerRun::Failed {
                let ready = json!({"schema_version": "actingcommand.outcome.v1",
                    "code": "runtime_ready", "category": "success", "values": {"pid": pid}});
                text.push_str(&format!("OUTCOME actingd: {ready}\n"));
            }
            let log = logs.join(format!("actingd-{opened_at}.log"));
            fs::write(&log, text).expect("a start's log");
            let written_at = UNIX_EPOCH + Duration::from_millis(opened_at + 30_000);
            File::options()
                .write(true)
                .open(&log)
                .and_then(|log| log.set_modified(written_at))
                .expect("when the log was written");
        }
        let mut add = |closed_at: Option<u64>, disposition: &str| {
            let revision = lines.len() + 1;
            lines.push(json!({
                "schema_version": "actingcommand.runtime-owner.v2",
                "revision": revision,
                "owner_epoch": epoch,
                "pid": pid,
                "started_at_unix_ms": opened_at,
                "active": closed_at.is_none(),
                "active_instances": [],
                "closed_at_unix_ms": closed_at,
                "resource_disposition": disposition,
            }));
        };
        add(None, "none");
        if !matches!(run, OwnerRun::Offline | OwnerRun::Cut) {
            add(None, "in_use");
        }
        if matches!(run, OwnerRun::Stopped | OwnerRun::Failed) {
            add(None, "confirmed_closed");
        }
        if !matches!(run, OwnerRun::Died | OwnerRun::Cut) {
            add(Some(opened_at + 60_000), "none");
        }
        opened_at += 3_600_000;
    }
    let journal = lines
        .iter()
        .map(|line| format!("{line}\n"))
        .collect::<String>();
    fs::write(Path::new(state_root).join("owner.lock"), journal).expect("the owner journal");
}

/// Every file below `dir` with its bytes, by its path relative to `dir` (`/` separators).
pub(super) fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut pending = vec![(dir.to_path_buf(), String::new())];
    while let Some((directory, prefix)) = pending.pop() {
        for entry in fs::read_dir(&directory).expect("list a folder") {
            let entry = entry.expect("a folder entry");
            let name = entry.file_name().to_string_lossy().into_owned();
            let relative = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            if entry.file_type().expect("an entry type").is_dir() {
                pending.push((entry.path(), relative));
            } else {
                files.insert(relative, fs::read(entry.path()).expect("read a file"));
            }
        }
    }
    files
}

/// A host on a fixed clock that moves 1 ms per call, its work folder in the test's temporary
/// folder; it stops an operation after the step `crash_after` names, between the two renames of
/// the swap step `crash_between_renames` names, or before `current.json` is retired when
/// `crash_before_retire` is set, each once, and calls `on_step` after each step first. Its
/// processes are `processes`; its programs answer as `programs` says; its start logs lie in the
/// root itself.
pub(super) struct FakeHost {
    clock: Rc<Cell<u64>>,
    work: PathBuf,
    /// Workflow #421 INST-2: the root's fake Runtime, the available memory and the detached
    /// command lines.
    pub(super) runtime: FakeRuntime,
    pub(super) memory_mb: Cell<u64>,
    /// INST-2 fix round 1: the available memory of the next reads, one per read (then
    /// `memory_mb`), and the running Runtime's working set.
    pub(super) memory_reads: RefCell<VecDeque<u64>>,
    pub(super) working_set_mb: Cell<Option<u64>>,
    /// The reads a starting Runtime reports at each progress sample (none when empty).
    pub(super) read_bytes: Cell<Option<u64>>,
    pub(super) detached: RefCell<Vec<Vec<String>>>,
    pub(super) crash_after: Cell<Option<usize>>,
    pub(super) crash_between_renames: Cell<Option<usize>>,
    pub(super) crash_before_retire: Cell<bool>,
    /// Workflow #463 S3-18 fix round 1: stops an `install undo` after it records the step it
    /// names undone, once (none by default). Workflow #513 B1-H2 fix round 1: or a refused apply
    /// after it records the swap it names put back.
    pub(super) crash_after_undone: Cell<Option<usize>>,
    pub(super) stopped: RefCell<Vec<(String, usize)>>,
    pub(super) processes: RefCell<Vec<RunningImage>>,
    /// LAB-DECOUPLE fix 1: a process that starts while an operation runs (none by default).
    pub(super) visitor: RefCell<Option<Visitor>>,
    /// Workflow #434 LAB-3 fix 1: the process id the host answers as its own (none by default).
    pub(super) own_pid: Cell<Option<u32>>,
    /// Workflow #444 NOTICES-2: the `package` range the installer declares instead of
    /// [`speaks`]'s (none by default: [`speaks`]'s).
    pub(super) installer_package: Cell<Option<[u64; 2]>>,
    pub(super) programs: Programs,
    #[allow(clippy::type_complexity)]
    pub(super) on_step: RefCell<Option<Box<dyn Fn(usize)>>>,
    /// Every program run and every step, in order.
    pub(super) log: RefCell<Vec<String>>,
    /// Workflow #479 INST-H: the line every `acib` run answers (none: it does not start), and the
    /// arguments of each run, in order.
    pub(super) acib_line: RefCell<Option<Value>>,
    pub(super) acib_calls: RefCell<Vec<Vec<String>>>,
    /// Workflow #479 INST-H fix round 1: the variables each `acib` run was given, by name and value,
    /// and those it was given without, in order.
    pub(super) acib_environments: RefCell<AcibEnvironments>,
    /// Workflow #479 INST-HA: what every `adb devices -l` prints (none: the header alone, no
    /// device).
    pub(super) adb_listing: RefCell<Option<String>>,
    /// Since 0.12.195: which process listens on which port (none by default), the ports asked for, in
    /// order, and whether that read fails (never by default).
    pub(super) listeners: RefCell<BTreeMap<u16, u32>>,
    pub(super) ports_asked: RefCell<Vec<u16>>,
    pub(super) listeners_unread: Cell<bool>,
    /// Since 0.12.195: each run of the adb: its words, the port of its server, and what it prints and
    /// ends with (`ok` and 0 by default).
    pub(super) adb_runs: RefCell<Vec<(String, u16)>>,
    pub(super) adb_answer: RefCell<(i32, String)>,
    /// Workflow #513 B1-2 fix round 1: taken once just before an operation's `current.json` is
    /// retired (none by default).
    pub(super) on_retire: RefCell<Option<OnceHook>>,
    /// #503 INST-DISK: the bytes free that every read of the state disk answers (`None`: the read
    /// fails), 1 TiB by default, above any soft line; and the path of each read, in order.
    pub(super) disk_free: Cell<Option<u64>>,
    pub(super) disk_reads: RefCell<Vec<PathBuf>>,
    /// #503 INST-KEEP: while set, every process probe fails as the real one does when its query
    /// does not answer (`process_probe_failed`); shared, so that a test's step hook can set it
    /// (unset by default).
    pub(super) probe_fails: Rc<Cell<bool>>,
}

/// LAB-DECOUPLE fix 1: a process that runs from the moment the fake Runtime's `calls` or the host's
/// `log` hold an entry that begins with `after`, for `lasts_ms` on the fake clock from the first probe
/// that finds it, or, without `lasts_ms`, to the end of the test.
pub(super) struct Visitor {
    pub(super) after: String,
    pub(super) image: RunningImage,
    pub(super) lasts_ms: Option<u64>,
    pub(super) found_at: Option<u64>,
}

/// Workflow #479 INST-H fix round 1: per `acib` run, its variables and the variables removed.
pub(super) type AcibEnvironments = Vec<(Vec<(String, String)>, Vec<String>)>;

/// Since 0.12.205: what `actingd vision <word>` exits with and prints, by its word.
pub(super) type VisionAnswers = Rc<RefCell<BTreeMap<String, (i32, Value)>>>;

/// How the fake programs answer.
pub(super) struct Programs {
    /// The builds (`live`, or a commit) whose check-config refuses the configuration.
    pub(super) refuse_check_config: RefCell<Vec<String>>,
    /// The builds whose check-config refuses `--install-root` as a build before
    /// `actingd-config` revision 17 does: `check_config_usage_invalid`, no value, no report.
    pub(super) refuse_install_root: RefCell<Vec<String>>,
    /// Workflow #453 S6 fix 1: the notes every check-config that passes gives with its
    /// `check_config_passed`, as wire links (`code`, `category`, `relation` `note`, `values`), as
    /// the real one joins a problem of a game root or of its composition (none by default).
    pub(super) check_config_notes: RefCell<Vec<Value>>,
    /// Workflow #453 S6 fix 2: the `causes_total` of every check-config that passes, as the
    /// outcome's envelope sets it when it cut links (none by default).
    pub(super) check_config_causes_total: Cell<Option<u64>>,
    /// Workflow #453 S6 fix 2: members of the `report` of every check-config that passes, each
    /// replacing the default's member of its name (`standard_packs`, `standard_pack_schedule`;
    /// none by default).
    pub(super) check_config_report: RefCell<BTreeMap<&'static str, Value>>,
    /// Workflow #429 RB-1: by build (`live`, or a commit), an object whose members replace the
    /// members of their names in the `report` of that build's check-config when it passes, after
    /// `check_config_report`'s (none by default).
    pub(super) check_config_report_of: RefCell<BTreeMap<String, Value>>,
    /// Workflow #515 CATALOG-PREFLIGHT fix round 1: by the file name of the configuration
    /// `--config` names (`actingd.config.json`: a root's live file), an object whose members
    /// replace the members of their names in the `report` of a check-config of that file when it
    /// passes, after `check_config_report_of`'s (none by default).
    pub(super) check_config_report_for: RefCell<BTreeMap<String, Value>>,
    /// Workflow #479 INST-H fix round 1: by instruction key, the code a check-config given
    /// `--instructions <file>` answers for that key's row when the file holds one, as the real one
    /// answers an instruction a start would not restore (none by default); and each file it was
    /// given, by path with its content.
    pub(super) instruction_drops: RefCell<BTreeMap<String, String>>,
    pub(super) instruction_files: RefCell<Vec<(String, Value)>>,
    /// Workflow #515 CONFIG-PREFLIGHT: when set, the outcome every check-config given
    /// `--instructions <file>` refuses with (exit 1, no report), as the real one refuses a
    /// configuration in effect over the instructions that a start could not record; the file is
    /// noted in `instruction_files` as above (none by default).
    pub(super) instructions_refusal: RefCell<Option<Value>>,
    /// The ledger head the head read and `events` read.
    pub(super) ledger_head: Cell<u64>,
    /// A build whose reader refuses a read that reaches this sequence (every read also reads
    /// the head row, as the real range read does).
    pub(super) unreadable: RefCell<Option<(String, u64)>>,
    /// The exit code of `ledger-maintenance verify`.
    pub(super) verify_exit: Cell<i32>,
    /// The programs that are still running at their deadline, by the word that names what they
    /// do (`check-config`, `ledger-maintenance`, `export`, `events`): `pid` 4242, left running.
    pub(super) stall: RefCell<Vec<&'static str>>,
    /// Every program run, by that word, with the deadline it was given.
    pub(super) deadlines: RefCell<Vec<(String, u64)>>,
    /// Workflow #453 S10: the exit code of `actingd discover` and the line it prints (`null`, no
    /// report, until a test sets one).
    pub(super) discover: RefCell<(i32, Value)>,
    /// Workflow #453 S10 fix 1: every program run to be ended at its deadline
    /// (`run_program_ending`) that never exits (a word of `stall`) and was ended there, by that
    /// word, with its deadline.
    pub(super) ended: RefCell<Vec<(String, u64)>>,
    /// Workflow #453 S7: the exit code and the line of `actingd vision <word>`, by its word
    /// (`manifest`, `check`; none set: `null`, no report). Since 0.12.205: shared, so that a test's step
    /// hook can change what the next one answers.
    pub(super) vision: VisionAnswers,
    /// Workflow #453 S7: the exit code and the line of the Tools' `standard-pack check --root
    /// <game root>`, by the game root as the command line names it (none set: a panic).
    pub(super) standard_pack_checks: RefCell<BTreeMap<String, (i32, Value)>>,
    /// Workflow #453 S7 fix 1: how long each program run to be ended at its deadline
    /// (`run_program_ending`) that exits takes on the fake clock (none by default); one that never
    /// exits takes its deadline.
    pub(super) run_ms: Cell<u64>,
    /// Workflow #453 S12: the exit code of `actingd claim-state-root` and the line it prints
    /// (`null`, no report, until a test sets one).
    pub(super) claim: RefCell<(i32, Value)>,
    /// #285 S2: the exit code of `actingd unlock-owner` and the line it prints (`null`, no report,
    /// until a test sets one).
    pub(super) unlock: RefCell<(i32, Value)>,
    /// Workflow #453 S12: the exit code and the line every check-config prints instead of the
    /// default's, when a test sets one (none by default).
    pub(super) check_config_line: RefCell<Option<(i32, Value)>>,
    /// Workflow #513 B1-2 fix round 1: taken once when a check-config runs, before it answers
    /// (none by default).
    pub(super) on_check_config: RefCell<Option<OnceHook>>,
}

/// The process id of a fake program left running at its deadline.
pub(super) const STALLED_PID: u32 = 4242;

impl FakeHost {
    pub(super) fn new(work: &Path) -> Self {
        fs::create_dir_all(work).expect("create the work folder");
        let clock = Rc::new(Cell::new(1_800_000_000_000));
        Self {
            runtime: FakeRuntime::new(Rc::clone(&clock)),
            memory_mb: Cell::new(64_000),
            memory_reads: RefCell::new(VecDeque::new()),
            working_set_mb: Cell::new(None),
            read_bytes: Cell::new(None),
            detached: RefCell::new(Vec::new()),
            clock,
            work: work.to_path_buf(),
            crash_after: Cell::new(None),
            crash_between_renames: Cell::new(None),
            crash_before_retire: Cell::new(false),
            crash_after_undone: Cell::new(None),
            stopped: RefCell::new(Vec::new()),
            processes: RefCell::new(Vec::new()),
            visitor: RefCell::new(None),
            own_pid: Cell::new(None),
            installer_package: Cell::new(None),
            programs: Programs {
                refuse_check_config: RefCell::new(Vec::new()),
                refuse_install_root: RefCell::new(Vec::new()),
                check_config_notes: RefCell::new(Vec::new()),
                check_config_causes_total: Cell::new(None),
                check_config_report: RefCell::new(BTreeMap::new()),
                check_config_report_of: RefCell::new(BTreeMap::new()),
                check_config_report_for: RefCell::new(BTreeMap::new()),
                instruction_drops: RefCell::new(BTreeMap::new()),
                instruction_files: RefCell::new(Vec::new()),
                instructions_refusal: RefCell::new(None),
                ledger_head: Cell::new(100),
                unreadable: RefCell::new(None),
                verify_exit: Cell::new(0),
                stall: RefCell::new(Vec::new()),
                deadlines: RefCell::new(Vec::new()),
                discover: RefCell::new((0, Value::Null)),
                ended: RefCell::new(Vec::new()),
                vision: Rc::new(RefCell::new(BTreeMap::new())),
                standard_pack_checks: RefCell::new(BTreeMap::new()),
                run_ms: Cell::new(0),
                claim: RefCell::new((0, Value::Null)),
                unlock: RefCell::new((0, Value::Null)),
                check_config_line: RefCell::new(None),
                on_check_config: RefCell::new(None),
            },
            on_step: RefCell::new(None),
            log: RefCell::new(Vec::new()),
            acib_line: RefCell::new(None),
            acib_calls: RefCell::new(Vec::new()),
            acib_environments: RefCell::new(Vec::new()),
            adb_listing: RefCell::new(None),
            listeners: RefCell::new(BTreeMap::new()),
            ports_asked: RefCell::new(Vec::new()),
            listeners_unread: Cell::new(false),
            adb_runs: RefCell::new(Vec::new()),
            adb_answer: RefCell::new((0, "ok\r\n".to_owned())),
            on_retire: RefCell::new(None),
            disk_free: Cell::new(Some(1_u64 << 40)),
            disk_reads: RefCell::new(Vec::new()),
            probe_fails: Rc::new(Cell::new(false)),
        }
    }

    /// #503 INST-KEEP fix round 1: sets the clock to `ms`, as a wall clock set back or forward
    /// does; it moves 1 ms per call from there.
    pub(super) fn set_clock(&self, ms: u64) {
        self.clock.set(ms);
    }
}

/// The failure of a crash at a test hook: the operation stops there as if the process died.
fn crash() -> Outcome {
    Outcome::from_io_error(
        &std::io::Error::from(std::io::ErrorKind::Interrupted),
        actingcommand_contract::outcome::IoOp::Write,
    )
}

/// The value after `flag` among `words`, as a number.
fn number_after(words: &[String], flag: &str) -> Option<u64> {
    words
        .iter()
        .position(|word| word == flag)
        .and_then(|index| words.get(index + 1))
        .and_then(|value| value.parse::<u64>().ok())
}

/// The build a program belongs to: the commit after `builds`, else `live`.
fn build_of(program: &Path) -> String {
    let parts = program
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    parts
        .iter()
        .position(|part| part == "builds")
        .and_then(|index| parts.get(index + 1).cloned())
        .unwrap_or_else(|| "live".to_owned())
}

fn ran(exit_code: i32, stdout: Value) -> Ran {
    Ran {
        exit_code: Some(exit_code),
        stdout: serde_json::to_vec(&stdout).expect("JSON"),
        stderr: if exit_code == 0 {
            Vec::new()
        } else {
            b"refused by the neutral program".to_vec()
        },
    }
}

impl Host for FakeHost {
    fn now_unix_ms(&self) -> u64 {
        let now = self.clock.get();
        self.clock.set(now + 1);
        now
    }

    fn installer(&self) -> Installer {
        Installer {
            commit: Some(C2.to_owned()),
            path: "neutral-installer".to_owned(),
        }
    }

    fn installer_speaks(&self) -> Option<Speaks> {
        let mut declared = speaks();
        if let Some(range) = self.installer_package.get() {
            declared["package"] = json!(range);
        }
        parse_declaration(&json!({
            "schema_version": "actingcommand.component-interfaces.v1",
            "speaks": declared,
        }))
    }

    fn work_dir(&self) -> PathBuf {
        self.work.clone()
    }

    fn processes_under(&self, root: &Path) -> Result<Vec<RunningImage>, Outcome> {
        if self.probe_fails.get() {
            return Err(Outcome::new(ActingctlCode::ProcessProbeFailed));
        }
        let mut images = self.processes.borrow().clone();
        // Workflow #421 INST-2: a running fake Runtime is an actingd under the root.
        if self.runtime.running.get() {
            images.push(RunningImage {
                pid: self.runtime.owner.borrow().pid,
                path: format!(
                    "{}\\runtime\\actingcommand-actingd.exe",
                    super::files::plain(root)
                ),
                mcp_serve: false,
                parent_pid: None,
            });
        }
        // LAB-DECOUPLE fix 1: the process that started meanwhile, until its time is over.
        if let Some(visitor) = self.visitor.borrow_mut().as_mut() {
            let after = visitor.after.as_str();
            let calls = self.runtime.calls.borrow();
            let log = self.log.borrow();
            if calls
                .iter()
                .chain(log.iter())
                .any(|entry| entry.starts_with(after))
            {
                let now = self.clock.get();
                let found_at = *visitor.found_at.get_or_insert(now);
                if visitor.lasts_ms.is_none_or(|lasts| now < found_at + lasts) {
                    images.push(visitor.image.clone());
                }
            }
        }
        Ok(images)
    }

    fn own_pid(&self) -> Option<u32> {
        self.own_pid.get()
    }

    fn run_program(
        &self,
        program: &Path,
        arguments: &[OsString],
        timeout_ms: u64,
    ) -> Result<Ran, NotRan> {
        let build = build_of(program);
        let name = program
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let words = arguments
            .iter()
            .map(|word| word.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        self.log
            .borrow_mut()
            .push(format!("{build} {name} {}", words.join(" ")));
        // What the program does: actingd's first word, actingledger's after `--state-root <s>`.
        let doing = words
            .get(if name == "actingledger.exe" { 2 } else { 0 })
            .cloned()
            .unwrap_or_default();
        self.programs
            .deadlines
            .borrow_mut()
            .push((doing.clone(), timeout_ms));
        // Workflow #513 B1-2 fix round 1: the test's action while a check-config runs.
        let hook = if name == "actingcommand-actingd.exe" && doing == "check-config" {
            self.programs.on_check_config.borrow_mut().take()
        } else {
            None
        };
        if let Some(hook) = hook {
            hook();
        }
        if self
            .programs
            .stall
            .borrow()
            .iter()
            .any(|stalled| *stalled == doing)
        {
            return Err(NotRan::StillRunning { pid: STALLED_PID });
        }
        let head = self.programs.ledger_head.get();
        Ok(match (name.as_str(), words.first().map(String::as_str)) {
            // Workflow #453 S12: the line the test set for every check-config.
            ("actingcommand-actingd.exe", Some("check-config"))
                if self.programs.check_config_line.borrow().is_some() =>
            {
                let (exit_code, line) = self
                    .programs
                    .check_config_line
                    .borrow()
                    .clone()
                    .unwrap_or((0, Value::Null));
                ran(exit_code, line)
            }
            // Workflow #453 S12: the line the test set.
            ("actingcommand-actingd.exe", Some("claim-state-root")) => {
                let (exit_code, line) = self.programs.claim.borrow().clone();
                ran(exit_code, line)
            }
            // #285 S2: the line the test set.
            ("actingcommand-actingd.exe", Some("unlock-owner")) => {
                let (exit_code, line) = self.programs.unlock.borrow().clone();
                ran(exit_code, line)
            }
            ("actingcommand-actingd.exe", Some("check-config"))
                if words.iter().any(|word| word == "--install-root")
                    && self.programs.refuse_install_root.borrow().contains(&build) =>
            {
                ran(
                    1,
                    json!({
                        "schema_version": "actingcommand.actingd.check-config.v2",
                        "outcome": {"schema_version": "actingcommand.outcome.v1",
                            "code": "check_config_usage_invalid", "category": "error",
                            "values": {}},
                    }),
                )
            }
            // Workflow #515 CONFIG-PREFLIGHT fix round 1: a `--config` that names no file is
            // refused as the real one refuses it where it reads the configuration, before it reads
            // anything else (`config_unavailable`, stage `config_load`).
            ("actingcommand-actingd.exe", Some("check-config"))
                if words
                    .iter()
                    .position(|word| word == "--config")
                    .and_then(|at| words.get(at + 1))
                    .is_some_and(|file| fs::metadata(file).is_err()) =>
            {
                ran(
                    1,
                    json!({
                        "schema_version": "actingcommand.actingd.check-config.v2",
                        "outcome": {"schema_version": "actingcommand.outcome.v1",
                            "code": "config_unavailable", "category": "error",
                            "values": {"stage": "config_load"}},
                    }),
                )
            }
            // Workflow #515 CONFIG-PREFLIGHT: the refusal the test set for a check-config given
            // `--instructions <file>`, the file noted as read.
            ("actingcommand-actingd.exe", Some("check-config"))
                if words.iter().any(|word| word == "--instructions")
                    && self.programs.instructions_refusal.borrow().is_some() =>
            {
                if let Some(at) = words.iter().position(|word| word == "--instructions") {
                    let file = words.get(at + 1).cloned().unwrap_or_default();
                    let read = fs::read(&file)
                        .ok()
                        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                        .unwrap_or(Value::Null);
                    self.programs
                        .instruction_files
                        .borrow_mut()
                        .push((file, read));
                }
                let outcome = self
                    .programs
                    .instructions_refusal
                    .borrow()
                    .clone()
                    .unwrap_or(Value::Null);
                ran(
                    1,
                    json!({
                        "schema_version": "actingcommand.actingd.check-config.v2",
                        "outcome": outcome,
                    }),
                )
            }
            ("actingcommand-actingd.exe", Some("check-config")) => {
                if self.programs.refuse_check_config.borrow().contains(&build) {
                    ran(
                        1,
                        json!({
                            "schema_version": "actingcommand.actingd.check-config.v2",
                            "outcome": {"schema_version": "actingcommand.outcome.v1",
                                "code": "config_decode_failed", "category": "error", "values": {}},
                        }),
                    )
                } else {
                    let mut outcome = json!({"schema_version": "actingcommand.outcome.v1",
                        "code": "check_config_passed", "category": "success", "values": {}});
                    let notes = self.programs.check_config_notes.borrow().clone();
                    if !notes.is_empty() {
                        outcome["causes"] = Value::Array(notes);
                    }
                    if let Some(total) = self.programs.check_config_causes_total.get() {
                        outcome["causes_total"] = json!(total);
                    }
                    // Workflow #515 CONFIG-PREFLIGHT: a manifest of no row, as a configuration
                    // without instances renders, so that the rollback gate counts none.
                    let mut report = json!({"policy_plan": {"plan": null, "approvals": null},
                        "standard_packs": {"games": []},
                        "config_manifest": {"subsystems": [], "parameters": []}});
                    for (name, member) in self.programs.check_config_report.borrow().iter() {
                        report[*name] = member.clone();
                    }
                    if let Some(Value::Object(members)) =
                        self.programs.check_config_report_of.borrow().get(&build)
                    {
                        for (name, member) in members {
                            report[name.as_str()] = member.clone();
                        }
                    }
                    // Workflow #515 CATALOG-PREFLIGHT fix round 1: the members the test set for
                    // the file `--config` names.
                    let config_name = words
                        .iter()
                        .position(|word| word == "--config")
                        .and_then(|at| words.get(at + 1))
                        .and_then(|file| Path::new(file).file_name())
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if let Some(Value::Object(members)) = self
                        .programs
                        .check_config_report_for
                        .borrow()
                        .get(&config_name)
                    {
                        for (name, member) in members {
                            report[name.as_str()] = member.clone();
                        }
                    }
                    // Workflow #479 INST-H fix round 1: `--instructions <file>`: the rows the file
                    // holds whose key the test drops, by their keys in the report member and,
                    // with the code why, as note links.
                    if let Some(at) = words.iter().position(|word| word == "--instructions") {
                        let file = words.get(at + 1).cloned().unwrap_or_default();
                        let read = fs::read(&file)
                            .ok()
                            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                            .unwrap_or(Value::Null);
                        let drops = self.programs.instruction_drops.borrow();
                        let rows = read["rows"].as_array().cloned().unwrap_or_default();
                        let dropped = rows
                            .iter()
                            .filter_map(|row| {
                                let key = row["config_key"]["value"].as_str()?;
                                drops.get(key).map(|code| (json!(key), json!(code)))
                            })
                            .collect::<Vec<_>>();
                        let links = dropped
                            .iter()
                            .map(|(key, code)| {
                                json!({"code": code, "category": "warning",
                                    "relation": "note",
                                    "values": {"config_key": key}})
                            })
                            .collect::<Vec<_>>();
                        let not_restored = dropped
                            .iter()
                            .map(|(key, _)| json!({"config_key": key}))
                            .collect::<Vec<_>>();
                        if !links.is_empty() {
                            let mut causes =
                                outcome["causes"].as_array().cloned().unwrap_or_default();
                            causes.extend(links);
                            outcome["causes"] = Value::Array(causes);
                        }
                        report["instructions"] =
                            json!({"rows": rows.len(), "not_restored": not_restored});
                        self.programs
                            .instruction_files
                            .borrow_mut()
                            .push((file, read));
                    }
                    ran(
                        0,
                        json!({
                            "schema_version": "actingcommand.actingd.check-config.v2",
                            "outcome": outcome,
                            "report": report,
                        }),
                    )
                }
            }
            ("actingcommand-actingd.exe", Some("ledger-maintenance")) => {
                ran(self.programs.verify_exit.get(), json!({}))
            }
            // Workflow #453 S10: the line the test set.
            ("actingcommand-actingd.exe", Some("discover")) => {
                let (exit_code, line) = self.programs.discover.borrow().clone();
                ran(exit_code, line)
            }
            // Workflow #453 S7: the line the test set for the word after `vision`.
            ("actingcommand-actingd.exe", Some("vision")) => {
                let word = words.get(1).cloned().unwrap_or_default();
                let (exit_code, line) = self
                    .programs
                    .vision
                    .borrow()
                    .get(&word)
                    .cloned()
                    .unwrap_or((0, Value::Null));
                ran(exit_code, line)
            }
            // Workflow #453 S7: the Tools' `standard-pack check` of a game root, the line the
            // test set for that root.
            ("actinglab.exe", Some("--json"))
                if words.get(1).map(String::as_str) == Some("standard-pack") =>
            {
                let game_root = words.last().cloned().unwrap_or_default();
                let (exit_code, line) = self
                    .programs
                    .standard_pack_checks
                    .borrow()
                    .get(&game_root)
                    .cloned()
                    .unwrap_or_else(|| panic!("no standard-pack check set for {game_root}"));
                ran(exit_code, line)
            }
            // The bounded head read (S0): no row but the head's.
            ("actingledger.exe", _)
                if doing == "export"
                    && words.get(3).map(String::as_str) == Some("--performance")
                    && number_after(&words, "--through") == Some(0) =>
            {
                ran(
                    0,
                    json!({"command": "performance", "data": {"after_sequence": 0,
                        "through_sequence": 0, "limit": 1, "snapshot_latest_sequence": head,
                        "rows": [], "next_after_sequence": null}}),
                )
            }
            // A range page, as the real one reads: the rows after `--after` through `--through`
            // (else one more than the limit, up to the head), then the head row.
            ("actingledger.exe", _) if doing == "events" => {
                let after = number_after(&words, "--after").expect("an --after page");
                let limit = number_after(&words, "--limit").expect("a --limit page");
                let through = number_after(&words, "--through");
                let bound =
                    through.map_or(head.min(after + limit + 1), |through| through.min(head));
                let refused =
                    self.programs
                        .unreadable
                        .borrow()
                        .as_ref()
                        .is_some_and(|(reader, sequence)| {
                            *reader == build
                                && ((after < *sequence && *sequence <= bound) || *sequence == head)
                        });
                if refused {
                    ran(1, json!({}))
                } else {
                    let next = (bound > after + limit).then_some(after + limit);
                    ran(
                        0,
                        json!({"command": "events", "data": {"after_sequence": after,
                            "through_sequence": through.unwrap_or(head), "limit": limit,
                            "events": [], "artifact_evictions": [],
                            "next_after_sequence": next}}),
                    )
                }
            }
            _ => panic!("an unexpected program: {} {words:?}", program.display()),
        })
    }

    /// Workflow #453 S10 fix 1: a program whose word is in `stall` never exits; it is ended at its
    /// deadline, kept in `ended`, and left among no processes (unlike [`Self::run_program`]'s, which
    /// is left running with `STALLED_PID`). Any other program answers as `run_program` does.
    /// Workflow #453 S7 fix 1: the fake clock moves by `run_ms` for a program that exits, by the
    /// deadline for one that never does. Fix 2: a program that would take longer than its
    /// deadline (`run_ms` past it) is ended there too, as one that never exits.
    fn run_program_ending(
        &self,
        program: &Path,
        arguments: &[OsString],
        timeout_ms: u64,
    ) -> Result<Ran, NotFinished> {
        let doing = arguments
            .first()
            .map(|word| word.to_string_lossy().into_owned())
            .unwrap_or_default();
        let stalled = self
            .programs
            .stall
            .borrow()
            .iter()
            .any(|word| *word == doing);
        if !stalled && self.programs.run_ms.get() <= timeout_ms {
            self.clock
                .set(self.clock.get() + self.programs.run_ms.get());
            return self.run_program(program, arguments, timeout_ms).map_err(
                |not_ran| match not_ran {
                    NotRan::Failed(cause) => NotFinished::Failed(cause),
                    NotRan::StillRunning { .. } => panic!("only a stalled program runs on"),
                },
            );
        }
        let name = program
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let words = arguments
            .iter()
            .map(|word| word.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        self.log
            .borrow_mut()
            .push(format!("{} {name} {}", build_of(program), words.join(" ")));
        self.programs
            .deadlines
            .borrow_mut()
            .push((doing.clone(), timeout_ms));
        // It runs on to its deadline; there it is ended and reaped.
        self.clock.set(self.clock.get() + timeout_ms);
        self.programs.ended.borrow_mut().push((doing, timeout_ms));
        Err(NotFinished::Ended)
    }

    fn log_dirs(&self, root: &Path) -> Vec<PathBuf> {
        vec![root.to_path_buf(), root.join("watchdog")]
    }

    fn after_step(&self, operation_id: &str, step: usize) -> Result<(), Outcome> {
        self.log.borrow_mut().push(format!("step {step}"));
        if let Some(on_step) = self.on_step.borrow().as_ref() {
            on_step(step);
        }
        if self.crash_after.get() == Some(step) {
            self.crash_after.set(None);
            self.stopped
                .borrow_mut()
                .push((operation_id.to_owned(), step));
            return Err(crash());
        }
        Ok(())
    }

    fn between_renames(&self, operation_id: &str, step: usize) -> Result<(), Outcome> {
        if self.crash_between_renames.get() == Some(step) {
            self.crash_between_renames.set(None);
            self.stopped
                .borrow_mut()
                .push((operation_id.to_owned(), step));
            return Err(crash());
        }
        Ok(())
    }

    fn before_retire(&self, operation_id: &str) -> Result<(), Outcome> {
        // Workflow #513 B1-2 fix round 1: the test's action before the retire.
        let hook = self.on_retire.borrow_mut().take();
        if let Some(hook) = hook {
            hook();
        }
        if self.crash_before_retire.replace(false) {
            self.stopped.borrow_mut().push((operation_id.to_owned(), 0));
            return Err(crash());
        }
        Ok(())
    }

    fn after_undone(&self, operation_id: &str, step: usize) -> Result<(), Outcome> {
        if self.crash_after_undone.get() == Some(step) {
            self.crash_after_undone.set(None);
            self.stopped
                .borrow_mut()
                .push((operation_id.to_owned(), step));
            return Err(crash());
        }
        Ok(())
    }

    fn runtime(&self) -> &dyn RuntimeLink {
        &self.runtime
    }

    /// A poll moves the fake clock; nothing sleeps.
    fn pause_ms(&self, ms: u64) {
        self.clock.set(self.clock.get() + ms);
    }

    fn available_memory_mb(&self) -> Result<u64, Outcome> {
        Ok(self
            .memory_reads
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| self.memory_mb.get()))
    }

    fn runtime_read_bytes(&self, _root: &Path) -> Option<u64> {
        self.read_bytes.get()
    }

    fn runtime_working_set_mb(&self, _root: &Path) -> Option<u64> {
        self.working_set_mb.get()
    }

    /// #503 INST-DISK: [`FakeHost::disk_free`], the path kept in `disk_reads`; a read that fails is
    /// the OS's "path not found" there.
    fn state_disk_free(&self, path: &Path) -> Result<u64, Outcome> {
        self.disk_reads.borrow_mut().push(path.to_path_buf());
        self.disk_free.get().ok_or_else(|| {
            Outcome::from_io_error(
                &std::io::Error::from_raw_os_error(3),
                actingcommand_contract::outcome::IoOp::Metadata,
            )
            .path(path)
        })
    }

    fn detach(&self, arguments: &[String], _directory: &Path, _log: &Path) -> Result<u32, Outcome> {
        self.detached.borrow_mut().push(arguments.to_vec());
        Ok(9_999)
    }

    /// Workflow #434 LAB-3: the watchdog of the fake Runtime: `status` decides `watchdog_alive`
    /// while it runs, `watchdog_never_started` otherwise; `install` and `uninstall` succeed.
    /// Every question is listed in the host's log (`watchdog <word>`). Since 0.12.205 the status
    /// that leaves the scheduled task out is the word `alive`, its decisions the same.
    fn watchdog(&self, asked: crate::watchdog::Asked, _root: &Path) -> crate::watchdog::Answered {
        let decided = || {
            if self.runtime.running.get() {
                let owner = self.runtime.owner.borrow().clone();
                Outcome::new(ActingctlCode::WatchdogAlive)
                    .owner_epoch(owner.epoch)
                    .pid(owner.pid)
            } else {
                Outcome::new(ActingctlCode::WatchdogNeverStarted)
            }
        };
        let (word, outcome) = match asked {
            crate::watchdog::Asked::Status => ("status", decided()),
            crate::watchdog::Asked::Alive => ("alive", decided()),
            // Workflow #453 S4: with the task's name, which the code requires (the real one names
            // the task it registered).
            crate::watchdog::Asked::Install => (
                "install",
                Outcome::new(ActingctlCode::WatchdogInstalled).name("neutral-watchdog-task"),
            ),
            crate::watchdog::Asked::Uninstall => (
                "uninstall",
                Outcome::new(ActingctlCode::WatchdogUninstalled),
            ),
        };
        self.log.borrow_mut().push(format!("watchdog {word}"));
        crate::watchdog::Answered {
            line: Some(json!({
                "schema_version": "actingcommand.watchdog.report.v2",
                "outcome": outcome.envelope(actingcommand_contract::outcome::Detail::Full),
                "attention": [],
            })),
            outcome,
            developer_before: Vec::new(),
        }
    }

    /// The detached start's environment first, as `initiator=<word>` for the initiator's variable
    /// and (Workflow #434 LAB-6S0) `marker=<value>` for the marker, any other variable as
    /// `<variable>=<value>`, then the words.
    fn detach_rescue(
        &self,
        arguments: &[String],
        environment: &[(&str, &str)],
        _directory: &Path,
        _log: &Path,
    ) -> Result<u32, Outcome> {
        let mut line = environment
            .iter()
            .map(|&(variable, value)| match variable {
                initiator::ENVIRONMENT_VARIABLE => format!("initiator={value}"),
                initiator::DETACHED_RUN_VARIABLE => format!("marker={value}"),
                other => format!("{other}={value}"),
            })
            .collect::<Vec<_>>();
        line.extend(arguments.iter().cloned());
        self.detached.borrow_mut().push(line);
        Ok(9_999)
    }

    /// Workflow #479 INST-H: `acib` answers the line the test set, or does not start.
    fn run_acib(&self, _program: &Path, call: &AcibCall) -> AcibRun {
        self.acib_calls.borrow_mut().push(call.arguments.clone());
        self.acib_environments.borrow_mut().push((
            call.environment
                .iter()
                .map(|(name, value)| ((*name).to_owned(), value.clone()))
                .collect(),
            call.removed.clone(),
        ));
        match self.acib_line.borrow().as_ref() {
            Some(line) => AcibRun::Answered(serde_json::to_vec(line).expect("JSON")),
            None => AcibRun::NotStarted(std::io::Error::from(std::io::ErrorKind::NotFound)),
        }
    }

    /// Workflow #479 INST-H: adb lists no device; Workflow #479 INST-HA: or what the test set.
    fn run_adb(&self, _program: &Path, server_port: u16) -> AdbRun {
        self.adb_runs
            .borrow_mut()
            .push(("devices -l".to_owned(), server_port));
        AdbRun::Printed(
            self.adb_listing
                .borrow()
                .clone()
                .unwrap_or_else(|| "List of devices attached\n".to_owned()),
        )
    }

    fn run_adb_program(
        &self,
        _program: &Path,
        arguments: &[OsString],
        server_port: u16,
        _timeout_ms: u64,
    ) -> Result<Ran, NotRan> {
        let words = arguments
            .iter()
            .map(|word| word.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        self.adb_runs.borrow_mut().push((words, server_port));
        let (exit_code, printed) = self.adb_answer.borrow().clone();
        Ok(Ran {
            exit_code: Some(exit_code),
            stdout: printed.into_bytes(),
            stderr: Vec::new(),
        })
    }

    /// The process a test says listens there, with the image of `processes` it has, if any.
    fn listening_process(&self, port: u16) -> Result<Option<Listener>, Outcome> {
        self.ports_asked.borrow_mut().push(port);
        if self.listeners_unread.get() {
            return Err(Outcome::new(ActingctlCode::ProcessProbeFailed));
        }
        Ok(self.listeners.borrow().get(&port).map(|&pid| Listener {
            pid,
            program: self
                .processes
                .borrow()
                .iter()
                .find(|image| image.pid == pid)
                .map(|image| image.path.clone()),
        }))
    }
}

/// Workflow #421 INST-2: how one fake start behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FakeStart {
    /// Answers this many milliseconds after its spawn, on the fake clock.
    Ready { after_ms: u64 },
    /// Exits before it answers, with this exit code.
    Exits { code: i32 },
    /// Exits before it answers, refused by the code spelled so, as actingd ends a start: its log
    /// ends with that terminal outcome, whose category (the catalog's) gives the exit code.
    Refused { spelling: &'static str },
    /// Neither answers nor exits: left running at its deadline.
    Hangs,
}

/// Workflow #454: what a test runs at a `StartReport` read of the fake Runtime, given its build.
pub(super) type ReportHook = Box<dyn Fn(&str)>;

/// The fake Runtime's owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FakeOwner {
    pub(super) pid: u32,
    pub(super) epoch: String,
    pub(super) started_at_unix_ms: u64,
}

/// Workflow #421 INST-2: the root's fake Runtime. It is stopped until a test boots it; its
/// pauses persist across a close and a start, as the Runtime's own persisted pauses do. A spawn
/// reads which build it starts from the fixed entry's bytes (`neutral daemon <commit>`), writes
/// its start log with an open line, and answers as the next of `starts` says (by default ready
/// after 2 s). Every pause, resume, close and spawn is listed in `calls`.
pub(super) struct FakeRuntime {
    pub(super) binding_session: RefCell<Option<BindingFactory>>,
    clock: Rc<Cell<u64>>,
    pub(super) running: Cell<bool>,
    /// The build the running Runtime is (`live` for the Runtime a test booted).
    pub(super) build: RefCell<String>,
    pub(super) owner: RefCell<FakeOwner>,
    epochs: Cell<u64>,
    pub(super) instances: RefCell<Vec<InstanceSeen>>,
    pub(super) global_pause: RefCell<Option<PauseSeen>>,
    pub(super) instructions: RefCell<Vec<(String, String)>>,
    pub(super) sources: RefCell<BTreeMap<String, String>>,
    pub(super) plan: RefCell<PlanSeen>,
    pub(super) drains: RefCell<BTreeMap<String, Drained>>,
    pub(super) starts: RefCell<VecDeque<FakeStart>>,
    /// By build: members that replace the default `StartReport` answer's.
    pub(super) report_patch: RefCell<BTreeMap<String, Value>>,
    /// The builds that do not know `StartReport`.
    pub(super) unsupported: RefCell<Vec<String>>,
    /// The close does not complete (its wait passes; nothing is killed).
    pub(super) refuse_shutdown: Cell<bool>,
    /// Workflow #503 SD-1: the refusals the next `request-shutdown`s meet, one per request, in
    /// order, as the Runtime's receipts carry them (a settling answer, another refusal); none by
    /// default, so every request is accepted.
    pub(super) shutdown_refusals: RefCell<VecDeque<Outcome>>,
    /// Workflow #503 SD-1 fix round 1: the wait each `request-shutdown` was given for the stop
    /// after it, in order.
    pub(super) shutdown_waits: RefCell<Vec<u64>>,
    /// INST-2 fix round 1: by alias, the fake time until which the instance has a queued
    /// request (its status shows one, and its pause is refused); every batch of pauses asked
    /// at once; the next pauses that fail as the Runtime refusing them (by alias).
    pub(super) queued_until: RefCell<BTreeMap<String, u64>>,
    pub(super) batches: RefCell<Vec<Vec<String>>>,
    pub(super) refuse_pause: RefCell<Vec<String>>,
    /// Lose the next successful pause's reply, or replace the pause before the next status.
    pub(super) lose_pause_answer: Cell<bool>,
    pub(super) replace_pause: Cell<bool>,
    /// #480 PG-2c fix round 2 (item 2): the aliases whose next pause the Runtime answers Completed
    /// before the instance is quiet (`scheduling_pause_standing`, `paused`, `lease`), as it answers
    /// a person's pause: the instance is paused with the reason and stays paused, and the module's
    /// client takes it as `quiet_hold` does (`scheduling_hold_not_quiet`).
    pub(super) unquiet_pause: RefCell<Vec<String>>,
    /// HOLD-WAIT: by alias, the runs still in flight on the instance at the end of a tool's hold's
    /// time (none by default): every pause of that instance fails as the Runtime fails such a hold
    /// (`scheduling_pause_drain_incomplete`, `count` these runs), the Runtime having lifted it, so
    /// the instance shows no pause after it; the runs go on, which nothing here models. Fix round 1
    /// (X1): such a pause answers when the Runtime does, at the end of the drain it asked for and
    /// the grace (`SCHEDULING_PAUSE_CHECKPOINT_GRACE_MS`), the fake clock moved on by both.
    pub(super) incomplete_pause: RefCell<BTreeMap<String, u32>>,
    /// HOLD-WAIT fix round 1 (X1): every instance pause asked, in order: its alias, the fake time it
    /// was asked at and the drain it asked for.
    pub(super) pause_drains: RefCell<Vec<(String, u64, u64)>>,
    /// The Runtime goes away right after it answered readiness (its process died).
    pub(super) dies_after_ready: Cell<bool>,
    /// The `StartReport` read fails (not as an older build's: the connection failed).
    pub(super) report_fails: Cell<bool>,
    pub(super) calls: RefCell<Vec<String>>,
    /// The spawn under way: when, how it behaves and its build.
    pending: RefCell<Option<(u64, FakeStart, String)>>,
    revisions: Cell<u64>,
    /// Workflow #434 LAB-3: the catalog the latest evaluation ran under, and the ones the next
    /// reads answer, one per read (a new composition the workbench activates).
    pub(super) catalog: RefCell<Option<String>>,
    pub(super) catalogs: RefCell<VecDeque<String>>,
    /// Workflow #421 INST-5: the aliases the next start that comes ready registers, unpaused (the
    /// instances a configuration it starts with gained); none by default.
    pub(super) registers_at_start: RefCell<Vec<String>>,
    /// Workflow #454: the aliases the next start that comes ready no longer registers (the
    /// instances a configuration it starts with lost), with their pauses; none by default.
    pub(super) drops_at_start: RefCell<Vec<String>>,
    /// Workflow #454: called with the build of the running Runtime at every `StartReport` read,
    /// before it answers (none by default).
    pub(super) on_report: RefCell<Option<ReportHook>>,
    /// Workflow #454 (register §1.348): by build, the members of the `config.start` fact its
    /// configuration facts carry, over `{owner_epoch: <the running owner's>}`; a build not listed
    /// records none (a build before 0.12.59).
    pub(super) start_fact: RefCell<BTreeMap<String, Value>>,
    /// Workflow #421 INST-5b: every status read of the running Runtime: how many calls `calls`
    /// listed then, and the reason of the global pause it showed.
    pub(super) status_reads: RefCell<Vec<(usize, Option<String>)>>,
    /// Workflow #453 S3: the pauses the next start that comes ready holds, after it registered the
    /// instances it gained, each `(alias, reason)` (a Runtime with Workflow #453 S2 holds an entry
    /// that declares `start_paused` with `instance.added`); none by default.
    pub(super) pauses_at_start: RefCell<Vec<(String, String)>>,
    /// PAUSE-EXPIRY fix round 1: the deadline, by alias, of a pause of `pauses_at_start` that has
    /// one (another tool's or an agent's hold that ends by itself); none by default.
    pub(super) deadlines_at_start: RefCell<BTreeMap<String, u64>>,
    /// DECOUPLE B-1: whether an instance pause whose deadline the fake clock has reached is gone, as
    /// the real Runtime lifts it while it runs and does not restore it at a start (unset by default:
    /// a deadline is then only shown, whatever the clock).
    pub(super) lifts_at_deadline: Cell<bool>,
    /// DECOUPLE B-1: the aliases whose pause its owner lifts right after the next start came ready,
    /// before anyone reads the status (an agent's hand-back, a person's resume); none by default.
    pub(super) lifted_when_ready: RefCell<Vec<String>>,
    /// Workflow #453 S3: the aliases whose next resume the Runtime answers by holding the instance
    /// again with `instance.added` at the next revision, as a Runtime with Workflow #453 S2 answers
    /// for an entry its start left unapplied; none by default.
    pub(super) holds_at_release: RefCell<Vec<String>>,
    /// Workflow #513 hot slice 4: by alias, the self-check the next resume of the instance answers;
    /// none by default.
    pub(super) selfchecks_at_release: RefCell<BTreeMap<String, SchedulingResumeSelfCheck>>,
    /// Workflow #513 B1-2: the root whose files `ApplyInstanceChange` reads (none by default: every
    /// one is refused `unsupported_change`, as by a Runtime that applies no change), how the next
    /// ones are answered, one per request in order (none left: [`FakeChange::Judged`] with nothing
    /// skipped), and the `config_sha256` of the `config.selection` the configuration facts carry
    /// (none by default: no such fact).
    pub(super) change_root: RefCell<Option<PathBuf>>,
    pub(super) changes: RefCell<VecDeque<FakeChange>>,
    pub(super) selection: RefCell<Option<String>>,
    pub(super) hot_selected_at: Cell<u64>,
    pub(super) hot_overrides_at: Cell<Option<u64>>,
    pub(super) hot_connection_failure: Cell<Option<super::journal::StepKind>>,
    /// What the ledger holds of a hot-only apply whose reply was lost (none by default).
    pub(super) hot_terminal: RefCell<Option<HandsetBindingTerminal>>,
    /// That ledger cannot be read for it (unset by default).
    pub(super) hot_terminal_fails: Cell<bool>,
    /// Workflow #513 B1-H2: the `device.link` facts the fact snapshot shows, the state by instance
    /// id (none by default), and whether an apply that registers its instance records its link
    /// `unwatched` (a handset whose watch could not start; unset by default).
    pub(super) links: RefCell<BTreeMap<String, String>>,
    pub(super) unwatches_added: Cell<bool>,
    /// Workflow #513 B1-3b: the instance id of each alias, which a removal's answer names (none by
    /// default: the answer names no id), and the aliases whose pause row the fact snapshot's held
    /// pauses keep though no registered instance shows it (a removal that left its row; none by
    /// default).
    pub(super) instance_ids: RefCell<BTreeMap<String, String>>,
    pub(super) kept_pause_rows: RefCell<Vec<String>>,
    /// C3 (the coordinator's ruling of 12-08 on the Lab's gaps): by alias, how long (fake ms) a run
    /// holds the instance's lease from the first resume asked of it (a run that took the instance
    /// between a placement's checks and its release; none by default), and by alias the fake time
    /// until which a lease is held. While one is, the status shows `lease_active`, and a resume is
    /// refused `lease_queue_expired` once the Runtime's wait of its reconnect's turn passed
    /// (`CONNECTION_PREPARATION_CLAIM_WAIT_MS` on the fake clock), as the Runtime refuses it.
    pub(super) leased_at_resume: RefCell<BTreeMap<String, u64>>,
    pub(super) leased_until: RefCell<BTreeMap<String, u64>>,
    /// PLACE-OWN-PAUSE: by alias, how long (fake ms) a run holds the instance's lease from right
    /// after the next status read (a person's request that read shows queued, granted then; none by
    /// default).
    pub(super) leased_after_read: RefCell<BTreeMap<String, u64>>,
    /// PLACE-OWN-PAUSE fix round 1: the persons' requests that wait in an instance's queue beside
    /// what `instances` shows there, each its alias and the fake times from which and until which it
    /// waits (none by default): the status counts each while it waits.
    pub(super) queued_beside: RefCell<Vec<(String, u64, u64)>>,
    /// C3 fix round 1 (the review's S1, the shape of 12-08): by alias, how long (fake ms) from the
    /// first resume asked of it the device the instance shares is held by another instance's run
    /// (none by default), and by alias the fake time until which it is. Every resume of it is
    /// refused `lease_queue_expired` once the Runtime's wait of its reconnect's turn passed, as for
    /// a lease. INSTALL-BUSY (the coordinator's HR4 of 12-14): while the device is held the
    /// instance's status shows the lease, as the real Runtime's does (it reads the active lease by
    /// the device's key, so every member of a device group shows it); a status read before the
    /// first resume shows none (the run took the device between that read and the resume).
    pub(super) device_held_at_resume: RefCell<BTreeMap<String, u64>>,
    pub(super) device_held_until: RefCell<BTreeMap<String, u64>>,
    /// C3 fix round 1 (the review's S3): the Runtime goes away (its process died) right after it
    /// refused this many resumes in all (none by default).
    pub(super) gone_after_refused: Cell<Option<usize>>,
    /// INSTALL-BUSY: the aliases whose next resume a running Runtime refuses otherwise than for a
    /// busy device (Denied `scheduling_pause_revision_mismatch`: another hand changed the pause
    /// between the release's status read and its resume; none by default), and those whose next
    /// resume gets no receipt back (the connection lost before it; the Runtime runs on), each once.
    pub(super) refuse_resume: RefCell<Vec<String>>,
    pub(super) unanswered_resume: RefCell<Vec<String>>,
    /// FACT-PREFIX: the store's whole image passes one frame (unset by default): a configuration
    /// read the installer sends whole is refused `runtime_fact_snapshot_too_large_for_frame`, as
    /// the Runtime refuses it; one it sends by prefixes (the root's Runtime manifest declares
    /// `runtime-client` 27 or later) answers. Every configuration read, in order: whether it was
    /// sent by prefixes.
    pub(super) whole_over_frame: Cell<bool>,
    pub(super) config_reads: RefCell<Vec<bool>>,
    /// External runners E2: what a read of the runners' newest runs answers (none by default: no
    /// run found in a window read whole), and every such read, in order: the runners asked about.
    pub(super) external_runs: RefCell<Option<Result<ExternalRunsSeen, Outcome>>>,
    pub(super) external_runs_asked: RefCell<Vec<BTreeMap<String, RunsOf>>>,
    /// Workflow #513 B1-4 fix round 1: the instruction keys the next [`FakeChange::Changed`] applied no
    /// longer holds (the file drops or supersedes them; none by default). Fix round 2: and the
    /// instructions others set as it is applied, before the checks after it read them.
    pub(super) drops_at_apply: RefCell<Vec<String>>,
    pub(super) sets_at_apply: RefCell<Vec<(String, String)>>,
    /// External runners E3: the configuration the Runtime uses, whole (none by default: a change is
    /// judged of the instances alone, as before). With one, the file a change names is compared with
    /// it as the Runtime compares them ([`FakeRuntime::runners_changed`]), and the configuration
    /// facts carry its section `external_runners`; and the aliases of the runs that use a runner
    /// (none by default), while there are any no runner is removed or replaced.
    pub(super) in_use: RefCell<Option<Value>>,
    pub(super) runner_users: RefCell<Vec<String>>,
    /// External runners E4: the tasks a pause still holds, which the Runtime names to an apply that
    /// asks for them alone (none by default).
    pub(super) paused_tasks: RefCell<Vec<RunnerPausedTask>>,
    /// Since 0.12.200: the device change the Runtime names to an apply that asks for it alone (none by
    /// default), and how many applies asked.
    pub(super) device: RefCell<Option<InstanceDeviceChange>>,
    pub(super) devices_asked: Cell<usize>,
    /// External runners E3: the change a [`FakeChange::Late`] is still making: the file as the
    /// Runtime read it, and its hash.
    late: RefCell<Option<(Value, String)>>,
    /// Workflow #513 hot slice 5: what judges the file of a [`FakeChange::Judged`] before it takes
    /// effect (none by default).
    pub(super) change_judge: RefCell<Option<ChangeJudge>>,
    /// Since 0.12.200: the refusals every start's discovery gives, each of one entry alone (none by
    /// default), which it writes to its log as actingd does ([`start_lines`]).
    pub(super) unresolved_at_start: RefCell<Vec<Outcome>>,
    /// Since 0.12.200: the log a close names as the closed start's: the last start's; of the Runtime
    /// a test booted, the one [`FakeRuntime::booted_with`] wrote, else a name with no file.
    start_log: RefCell<PathBuf>,
}

/// Since 0.12.200: the daemon lines of a start as actingd writes them: the `refusals` its discovery
/// gave while it started, then, the start over, its open's line.
fn start_lines(refusals: &[Outcome]) -> String {
    let open = json!({"schema_version": "actingcommand.outcome.v1", "code": "ledger_opened",
        "category": "info", "values": {"sql_read_ms": 0, "verify_ms": 0, "material_ms": 0,
        "restore_ms": 0, "meta_ms": 10, "tail_ms": 20, "index_ms": 1_000, "import_ms": 0,
        "timeout_ms": 600_000}});
    let mut lines = String::new();
    for refusal in refusals {
        let refusal =
            serde_json::to_string(&refusal.envelope(Detail::Full)).expect("a refusal's envelope");
        lines.push_str(&format!("OUTCOME actingd: {refusal}\n"));
    }
    lines.push_str(&format!("OUTCOME actingd: {open}\n"));
    lines
}

/// FACT-PREFIX: the Runtime's refusal of a whole fact read past one frame, as the module's client
/// receives it (the denied receipt's outcome).
fn too_large_for_frame() -> Outcome {
    serde_json::from_value::<actingcommand_contract::outcome::OutcomeEnvelope>(json!({
        "schema_version": "actingcommand.outcome.v1",
        "code": "runtime_fact_snapshot_too_large_for_frame",
        "category": "error",
        "values": {},
    }))
    .expect("a received outcome")
    .into_outcome()
}

/// Workflow #513 B1-2: what an apply judged as the Runtime judges it leaves undone, for the checks
/// after it. Workflow #513 B1-3b: of a removal, `Registration` leaves the instance registered (and
/// held), `Hold` takes it out but leaves its pause row in the held pauses' fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Skip {
    Nothing,
    /// The instance is not registered.
    Registration,
    /// The instance is registered and not held.
    Hold,
    /// `config.selection` keeps the file before.
    Selection,
}

/// Since 0.12.201: the members a [`FakeChange::Moved`] names.
pub(super) const MOVED_MEMBERS: [&str; 4] = [
    "capture_backend",
    "device",
    "instance_index",
    "touch_backend",
];

/// Workflow #513 B1-2: how the fake Runtime answers one `ApplyInstanceChange`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FakeChange {
    /// As the Runtime judges it: the file the request names (a dry run's part, else the root's
    /// configuration file) must hold the request's hash (else Denied `config_changed`); its last
    /// entry of `instances` is the instance added (one registered already: `unsupported_change`).
    /// An apply registers it, holds it with `instance.added` and records the file as
    /// `config.selection`, but what the [`Skip`] names.
    Judged(Skip),
    /// Denied `instance_change_refused` with this `instance_change_problem`.
    Refused(&'static str),
    /// Workflow #513 B1-4: Denied so with these `keys` too.
    RefusedNaming(&'static str, &'static [&'static str]),
    /// Workflow #513 B1-4: the file the request names (which must hold the request's hash, else
    /// Denied `config_changed`) is a change of this instance's entry in these members; an apply
    /// records the file as `config.selection`, the instructions of `drops_at_apply` gone and those
    /// of `sets_at_apply` set.
    Changed(&'static str, &'static [&'static str]),
    /// Since 0.12.201: the file the request names (which must hold the request's hash, else Denied
    /// `config_changed`) changes which device drives this instance ([`MOVED_MEMBERS`]). An apply is
    /// Denied `instance_not_quiet` while nothing holds the instance, and `unsupported_change` while the
    /// private binding file does not go with the entry: a handset without its row, or a row left of one
    /// that is no handset any more; else it records the file as `config.selection`.
    Moved(&'static str),
    /// Workflow #513 B1-4 fix round 1: Denied `instance_not_quiet` naming this instance and, as its
    /// `hold_reason`, this hold of the realtime takeover in the way.
    HeldBy(&'static str, &'static str),
    /// Workflow #513 hot slice 4 fix round 1: Denied `instance_not_quiet` naming this instance, caused by
    /// its resource fence.
    Fenced(&'static str),
    /// Workflow #513 B1-4 fix round 1: answered as a change of this kind other than of an entry:
    /// `external_runners` of no instance, any other of the first instance registered.
    Answered(InstanceChangeKind),
    /// The apply takes effect as judged, then the answer is Denied with this problem (a Runtime that
    /// came up on the new file answers an apply of no change so).
    AppliedThenRefused(&'static str),
    /// No answer settles the request (the connection fails after it was sent); with `applied` the
    /// apply took effect first.
    Lost { applied: bool },
    /// External runners E3: no answer settles the request, and the Runtime, which read the file, is
    /// still making the change: it shows the configuration from before, and the change takes effect
    /// before it judges the next request, or when the test says so ([`FakeRuntime::settle`]).
    Late,
    /// Fix round 1: a Runtime that does not know the request (the client's
    /// `runtime_operation_unsupported`: the connection dropped before the receipt, the same owner
    /// answering again).
    Unsupported,
    /// Fix round 1: Denied with this problem, and the Runtime is gone right after it (it stopped).
    RefusedThenGone(&'static str),
    /// Fix round 1: another hand rewrites the root's configuration file (one more line end), then
    /// the answer is Denied with this problem.
    ReplacedThenRefused(&'static str),
}

/// Fix round 1: a test's action, taken once where the fake calls it.
pub(super) type OnceHook = Box<dyn Fn()>;
pub(super) type BindingFactory =
    Box<dyn Fn(&Path, &Path) -> Result<Box<dyn BindingSession>, Outcome>>;

/// Workflow #513 hot slice 5: how a test judges, as the Runtime does, the file an
/// `ApplyInstanceChange` names, given its document and whether it is a dry run: the alias it removes,
/// none when its last entry is the instance added, or the values of the refusal.
pub(super) type ChangeJudge = Box<dyn Fn(&Value, bool) -> Result<Option<String>, Value>>;

/// Workflow #513 B1-2: the Runtime's refusal of a change, `instance_change_refused` with `problem`,
/// as the module's client receives it.
pub(super) fn change_refused(problem: &str) -> Outcome {
    change_refused_naming(problem, &[])
}

/// Workflow #513 B1-4: [`change_refused`] naming `keys`, when there are any.
fn change_refused_naming(problem: &str, keys: &[&str]) -> Outcome {
    let mut values = json!({"instance_change_problem": problem});
    if !keys.is_empty() {
        values["keys"] = json!(keys);
    }
    change_refused_with(values)
}

/// Workflow #513 B1-4 fix round 1: `instance_change_refused` with `values`.
fn change_refused_with(values: Value) -> Outcome {
    serde_json::from_value::<actingcommand_contract::outcome::OutcomeEnvelope>(json!({
        "schema_version": "actingcommand.outcome.v1",
        "code": "instance_change_refused",
        "category": "error",
        "values": values,
    }))
    .expect("a received outcome")
    .into_outcome()
}

/// External runners E3: the Runtime's refusal of a change that removes or replaces a runner runs of
/// the instances `aliases` use.
fn runner_in_use(aliases: &[String]) -> Outcome {
    serde_json::from_value::<actingcommand_contract::outcome::OutcomeEnvelope>(json!({
        "schema_version": "actingcommand.outcome.v1",
        "code": "instance_change_refused",
        "category": "error",
        "values": {"instance_change_problem": "external_runner_in_use", "aliases": aliases},
    }))
    .expect("a received outcome")
    .into_outcome()
}

impl FakeRuntime {
    fn new(clock: Rc<Cell<u64>>) -> Self {
        Self {
            clock,
            running: Cell::new(false),
            build: RefCell::new("live".to_owned()),
            owner: RefCell::new(FakeOwner {
                pid: 7_000,
                epoch: "epoch-0".to_owned(),
                started_at_unix_ms: 1_700_000_000_000,
            }),
            epochs: Cell::new(0),
            binding_session: RefCell::new(None),
            instances: RefCell::new(Vec::new()),
            global_pause: RefCell::new(None),
            instructions: RefCell::new(Vec::new()),
            sources: RefCell::new(BTreeMap::new()),
            plan: RefCell::new(PlanSeen::default()),
            drains: RefCell::new(BTreeMap::new()),
            starts: RefCell::new(VecDeque::new()),
            report_patch: RefCell::new(BTreeMap::new()),
            unsupported: RefCell::new(Vec::new()),
            refuse_shutdown: Cell::new(false),
            shutdown_refusals: RefCell::new(VecDeque::new()),
            shutdown_waits: RefCell::new(Vec::new()),
            queued_until: RefCell::new(BTreeMap::new()),
            batches: RefCell::new(Vec::new()),
            refuse_pause: RefCell::new(Vec::new()),
            lose_pause_answer: Cell::new(false),
            replace_pause: Cell::new(false),
            unquiet_pause: RefCell::new(Vec::new()),
            incomplete_pause: RefCell::new(BTreeMap::new()),
            pause_drains: RefCell::new(Vec::new()),
            dies_after_ready: Cell::new(false),
            report_fails: Cell::new(false),
            calls: RefCell::new(Vec::new()),
            pending: RefCell::new(None),
            revisions: Cell::new(0),
            catalog: RefCell::new(None),
            catalogs: RefCell::new(VecDeque::new()),
            registers_at_start: RefCell::new(Vec::new()),
            drops_at_start: RefCell::new(Vec::new()),
            on_report: RefCell::new(None),
            start_fact: RefCell::new(BTreeMap::new()),
            status_reads: RefCell::new(Vec::new()),
            pauses_at_start: RefCell::new(Vec::new()),
            deadlines_at_start: RefCell::new(BTreeMap::new()),
            lifts_at_deadline: Cell::new(false),
            lifted_when_ready: RefCell::new(Vec::new()),
            holds_at_release: RefCell::new(Vec::new()),
            selfchecks_at_release: RefCell::new(BTreeMap::new()),
            change_root: RefCell::new(None),
            changes: RefCell::new(VecDeque::new()),
            selection: RefCell::new(None),
            hot_selected_at: Cell::new(1),
            hot_overrides_at: Cell::new(None),
            hot_connection_failure: Cell::new(None),
            hot_terminal: RefCell::new(None),
            hot_terminal_fails: Cell::new(false),
            links: RefCell::new(BTreeMap::new()),
            unwatches_added: Cell::new(false),
            instance_ids: RefCell::new(BTreeMap::new()),
            kept_pause_rows: RefCell::new(Vec::new()),
            leased_at_resume: RefCell::new(BTreeMap::new()),
            leased_until: RefCell::new(BTreeMap::new()),
            leased_after_read: RefCell::new(BTreeMap::new()),
            queued_beside: RefCell::new(Vec::new()),
            device_held_at_resume: RefCell::new(BTreeMap::new()),
            device_held_until: RefCell::new(BTreeMap::new()),
            gone_after_refused: Cell::new(None),
            refuse_resume: RefCell::new(Vec::new()),
            unanswered_resume: RefCell::new(Vec::new()),
            whole_over_frame: Cell::new(false),
            config_reads: RefCell::new(Vec::new()),
            external_runs: RefCell::new(None),
            external_runs_asked: RefCell::new(Vec::new()),
            drops_at_apply: RefCell::new(Vec::new()),
            sets_at_apply: RefCell::new(Vec::new()),
            in_use: RefCell::new(None),
            runner_users: RefCell::new(Vec::new()),
            paused_tasks: RefCell::new(Vec::new()),
            device: RefCell::new(None),
            devices_asked: Cell::new(0),
            late: RefCell::new(None),
            change_judge: RefCell::new(None),
            unresolved_at_start: RefCell::new(Vec::new()),
            start_log: RefCell::new(PathBuf::from("neutral.log")),
        }
    }

    /// Since 0.12.200: the log `log` of the start of the Runtime a test booted, whose discovery gave
    /// `refusals`; the next close names it.
    pub(super) fn booted_with(&self, log: &Path, refusals: &[Outcome]) {
        fs::write(log, start_lines(refusals)).expect("write the booted start's log");
        *self.start_log.borrow_mut() = log.to_path_buf();
    }

    /// External runners E3: the change a [`FakeChange::Late`] was making takes effect, if there is
    /// one: the file it read is the configuration in use.
    pub(super) fn settle(&self) {
        let late = self.late.borrow_mut().take();
        if let Some((file, config_sha256)) = late {
            *self.in_use.borrow_mut() = Some(file);
            *self.selection.borrow_mut() = Some(config_sha256);
        }
    }

    /// The Runtime a test boots: running as the root's live build, with `aliases` registered
    /// and unpaused.
    pub(super) fn boot(&self, aliases: &[&str]) {
        self.running.set(true);
        self.next_owner(1_700_000_000_000);
        *self.instances.borrow_mut() = aliases
            .iter()
            .map(|alias| InstanceSeen {
                alias: (*alias).to_owned(),
                pause: None,
                lease_active: false,
                queued_requests: 0,
                device_withheld: false,
                game: None,
            })
            .collect();
    }

    fn next_owner(&self, started_at_unix_ms: u64) {
        let epoch = self.epochs.get() + 1;
        self.epochs.set(epoch);
        *self.owner.borrow_mut() = FakeOwner {
            pid: 7_000 + u32::try_from(epoch).unwrap_or(0),
            epoch: format!("epoch-{epoch}"),
            started_at_unix_ms,
        };
    }

    /// Sets the pause of `alias` (another party's, say).
    pub(super) fn pause_as(&self, alias: &str, reason: &str) {
        self.pause_with(alias, reason, None);
    }

    /// PAUSE-EXPIRY fix round 1: sets the pause of `alias` with the deadline `expires_at_unix_ms`
    /// (another tool's or an agent's hold that ends by itself), as a Runtime of `runtime-client` 28
    /// shows it on the module's connection.
    pub(super) fn pause_until(&self, alias: &str, reason: &str, expires_at_unix_ms: u64) {
        self.pause_with(alias, reason, Some(expires_at_unix_ms));
    }

    fn pause_with(&self, alias: &str, reason: &str, expires_at_unix_ms: Option<u64>) {
        let revision = self.revisions.get() + 1;
        self.revisions.set(revision);
        if let Some(instance) = self
            .instances
            .borrow_mut()
            .iter_mut()
            .find(|instance| instance.alias == alias)
        {
            instance.pause = Some(PauseSeen {
                reason: SchedulingPauseReason::new(reason).expect("a pause reason"),
                revision,
                expires_at_unix_ms,
                released: true,
            });
        }
    }

    /// Workflow #434 LAB-3 fix 2: sets the global pause (another party's).
    pub(super) fn pause_global_as(&self, reason: &str) {
        let revision = self.revisions.get() + 1;
        self.revisions.set(revision);
        *self.global_pause.borrow_mut() = Some(PauseSeen {
            reason: SchedulingPauseReason::new(reason).expect("a pause reason"),
            revision,
            expires_at_unix_ms: None,
            released: false,
        });
    }

    /// Workflow #434 LAB-3 fix 2: registers `alias`, unpaused (an instance the configuration
    /// gained).
    pub(super) fn register(&self, alias: &str) {
        self.instances.borrow_mut().push(InstanceSeen {
            alias: alias.to_owned(),
            pause: None,
            lease_active: false,
            queued_requests: 0,
            device_withheld: false,
            game: None,
        });
    }

    /// Workflow #434 LAB-3 fix 2: the Runtime started by another hand (the watchdog, a reboot)
    /// after an installer's start was left running: a new owner epoch, the build of the start under
    /// way (if any), and every persisted pause restored as the real Runtime's restore does for a
    /// start that is not installer-held (`crates/runtime-host/src/host/scheduling_pause.rs`,
    /// `restore_scheduling_pauses`): its reason kept, its revision 1.
    pub(super) fn restart_restored(&self) {
        if let Some((_, _, build)) = self.pending.borrow_mut().take() {
            *self.build.borrow_mut() = build;
        }
        self.running.set(true);
        self.next_owner(self.clock.get());
        for instance in self.instances.borrow_mut().iter_mut() {
            if let Some(pause) = instance.pause.as_mut() {
                pause.revision = 1;
            }
        }
        if let Some(pause) = self.global_pause.borrow_mut().as_mut() {
            pause.revision = 1;
        }
    }

    /// The Runtime started by another hand on the configuration of `root` as it is now
    /// ([`Self::restart_restored`]): it uses that file, registers the entries it names under their
    /// ids and no other, and holds one it did not know whose entry starts paused.
    pub(super) fn starts_on(&self, root: &Path) {
        let bytes = fs::read(root.join("actingd.config.json")).expect("the configuration");
        let config: Value = serde_json::from_slice(&bytes).expect("the configuration's JSON");
        let entries = config["instances"].as_array().cloned().unwrap_or_default();
        self.restart_restored();
        self.instances.borrow_mut().retain(|instance| {
            entries
                .iter()
                .any(|entry| entry["alias"] == instance.alias.as_str())
        });
        for entry in &entries {
            let alias = entry["alias"].as_str().expect("an entry's alias");
            let id = entry["instance_id"].as_str().expect("an entry's id");
            let known = self
                .instances
                .borrow()
                .iter()
                .any(|instance| instance.alias == alias);
            if !known {
                self.register(alias);
                if entry["start_paused"] == true {
                    self.pause_as(alias, actingcommand_contract::INSTANCE_ADDED_PAUSE_REASON);
                }
            }
            self.instance_ids
                .borrow_mut()
                .insert(alias.to_owned(), id.to_owned());
        }
        *self.selection.borrow_mut() = Some(format!("sha256:{}", sha256_hex(&bytes)));
    }

    /// Workflow #513 B1-3b: `alias` removed by an `ApplyInstanceChange` of the file whose hash is
    /// `config_sha256`, as the Runtime judges it: a dry run changes nothing; an apply takes the
    /// instance out (its pause with it) and records the file as `config.selection`, but what `skip`
    /// names ([`Skip`]). The answer names the instance's id when `instance_ids` holds it.
    fn removal(
        &self,
        alias: &str,
        config_sha256: &str,
        dry_run: bool,
        skip: Skip,
    ) -> InstanceChange {
        if !dry_run {
            if skip != Skip::Registration {
                self.instances
                    .borrow_mut()
                    .retain(|instance| instance.alias != alias);
                if skip == Skip::Hold {
                    self.kept_pause_rows.borrow_mut().push(alias.to_owned());
                }
            }
            if skip != Skip::Selection {
                *self.selection.borrow_mut() = Some(config_sha256.to_owned());
            }
        }
        InstanceChange {
            dry_run,
            config_sha256: config_sha256.to_owned(),
            kind: InstanceChangeKind::Remove,
            instance_alias: Some(alias.to_owned()),
            instance_id: self
                .instance_ids
                .borrow()
                .get(alias)
                .and_then(|id| serde_json::from_value(json!(id)).ok()),
            changed_members: Vec::new(),
            paused_tasks: Vec::new(),
            device: None,
        }
    }

    /// External runners E3: the change `file` (its hash `config_sha256`) makes of the configuration
    /// in use, `in_use`, as the Runtime judges it: only the section `external_runners` may differ
    /// (`not_single_instance` otherwise). An apply of no change is `unsupported_change`, and one that
    /// removes or replaces a runner (its `label` and `describe` no part of what is replaced) while a
    /// run uses one `external_runner_in_use` with those runs' instances; any other takes the file in
    /// use and records it as `config.selection`, but for what `skip` names ([`Skip::Registration`]:
    /// the file's section).
    fn runners_changed(
        &self,
        in_use: &Value,
        file: Value,
        config_sha256: &str,
        dry_run: bool,
        skip: Skip,
    ) -> Result<InstanceChange, ChangeFailed> {
        const SECTION: &str = "external_runners";
        let rest = |document: &Value| {
            let mut document = document.clone();
            if let Some(members) = document.as_object_mut() {
                members.shift_remove(SECTION);
            }
            document
        };
        let entries = |document: &Value| {
            document
                .get(SECTION)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default()
        };
        if rest(in_use) != rest(&file) {
            return Err(ChangeFailed::Refused(change_refused("not_single_instance")));
        }
        let unchanged = *in_use == file;
        let (was, is) = (entries(in_use), entries(&file));
        let mut changed_members = was
            .keys()
            .chain(is.keys())
            .filter(|id| was.get(*id) != is.get(*id))
            .map(|id| format!("{SECTION}.{id}"))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        if changed_members.is_empty() && !unchanged {
            changed_members.push(SECTION.to_owned());
        }
        if !dry_run {
            if unchanged {
                return Err(ChangeFailed::Refused(change_refused("unsupported_change")));
            }
            let users = self.runner_users.borrow().clone();
            let as_run = |entry: &Value| {
                let mut entry = entry.clone();
                if let Some(members) = entry.as_object_mut() {
                    members.shift_remove("label");
                    members.shift_remove("describe");
                }
                entry
            };
            let gone = was
                .iter()
                .any(|(id, entry)| is.get(id).map(as_run) != Some(as_run(entry)));
            if gone && !users.is_empty() {
                return Err(ChangeFailed::Refused(runner_in_use(&users)));
            }
            if skip != Skip::Registration {
                *self.in_use.borrow_mut() = Some(file);
            }
            if skip != Skip::Selection {
                *self.selection.borrow_mut() = Some(config_sha256.to_owned());
            }
        }
        Ok(InstanceChange {
            dry_run,
            config_sha256: config_sha256.to_owned(),
            kind: if unchanged {
                InstanceChangeKind::Unchanged
            } else {
                InstanceChangeKind::ExternalRunners
            },
            instance_alias: None,
            instance_id: None,
            changed_members,
            paused_tasks: Vec::new(),
            device: None,
        })
    }

    /// The pause reason of `alias`, if paused.
    pub(super) fn pause_of(&self, alias: &str) -> Option<String> {
        self.instances
            .borrow()
            .iter()
            .find(|instance| instance.alias == alias)
            .and_then(|instance| instance.pause.as_ref())
            .map(|pause| pause.reason.as_str().to_owned())
    }

    /// PAUSE-EXPIRY fix round 2: the deadline of the pause of `alias`, if it is paused with one.
    pub(super) fn deadline_of(&self, alias: &str) -> Option<u64> {
        self.instances
            .borrow()
            .iter()
            .find(|instance| instance.alias == alias)
            .and_then(|instance| instance.pause.as_ref())
            .and_then(|pause| pause.expires_at_unix_ms)
    }

    /// DECOUPLE B-1: with `lifts_at_deadline`, every instance pause whose deadline the fake clock has
    /// reached is gone.
    fn lift_due(&self) {
        if !self.lifts_at_deadline.get() {
            return;
        }
        let now = self.clock.get();
        for instance in self.instances.borrow_mut().iter_mut() {
            let due = instance
                .pause
                .as_ref()
                .and_then(|pause| pause.expires_at_unix_ms)
                .is_some_and(|deadline| deadline <= now);
            if due {
                instance.pause = None;
            }
        }
    }

    /// Whether `alias` has a queued request now, on the fake clock.
    fn queued(&self, alias: &str) -> bool {
        self.queued_until
            .borrow()
            .get(alias)
            .is_some_and(|until| self.clock.get() < *until)
    }

    /// C3: whether a run holds the lease of `alias` now, on the fake clock.
    fn leased(&self, alias: &str) -> bool {
        self.leased_until
            .borrow()
            .get(alias)
            .is_some_and(|until| self.clock.get() < *until)
    }

    /// C3 fix round 1: whether another instance's run holds the device `alias` shares now, on the
    /// fake clock (its own status shows nothing of it).
    fn device_held(&self, alias: &str) -> bool {
        self.device_held_until
            .borrow()
            .get(alias)
            .is_some_and(|until| self.clock.get() < *until)
    }

    /// The `StartReport` answer of the running Runtime: every registered instance bound, the
    /// tagged state loaded, an open well within its deadline, nothing dropped or dispatched,
    /// with the members of its build's patch.
    fn report(&self) -> Value {
        let owner = self.owner.borrow().clone();
        let mut report = json!({
            "owner_epoch": owner.epoch,
            "started_at_unix_ms": owner.started_at_unix_ms,
            "ready_at_unix_ms": owner.started_at_unix_ms,
            "open": {
                "phases": {"sql_read_ms": 0, "verify_ms": 0, "material_ms": 0, "restore_ms": 0,
                    "meta_ms": 10, "tail_ms": 20, "index_ms": 1_000, "import_ms": 0},
                "sum_ms": 1_030,
                "deadline_ms": 600_000,
                "slow": false,
            },
            "tagged_state": "load",
            "recovery_ms": 5,
            "pauses_restored": 0,
            "instructions_restored": self.instructions.borrow().len(),
            "instances_bound": self
                .instances
                .borrow()
                .iter()
                .map(|instance| instance.alias.clone())
                .collect::<Vec<_>>(),
        });
        if let Some(Value::Object(patch)) = self.report_patch.borrow().get(&*self.build.borrow()) {
            for (member, value) in patch {
                report[member] = value.clone();
            }
        }
        report
    }
}

/// A fake started process: it exits at once, or runs.
struct FakeStarted(FakeStart);

impl StartedProcess for FakeStarted {
    fn state(&mut self) -> Result<StartedState, Outcome> {
        Ok(match self.0 {
            FakeStart::Exits { code } => StartedState::Exited(Some(code)),
            FakeStart::Refused { spelling } => StartedState::Exited(Some(i32::from(
                Outcome::relayed(spelling).category().exit_code(),
            ))),
            FakeStart::Ready { .. } | FakeStart::Hangs => StartedState::Running,
        })
    }
}

/// The fake Runtime refusing: the code the real client's failure would carry.
pub(super) fn refused() -> Outcome {
    Outcome::new(ActingctlCode::ShutdownWaitTimeout)
        .pid(7_000_u32)
        .timeout_ms(std::time::Duration::from_millis(60_000))
}

/// HOLD-WAIT: the Runtime's failure of a tool's hold whose drain still had `in_flight` runs at the
/// end of its caller's time, as the module's client receives it (the failed receipt's outcome).
fn drain_incomplete(in_flight: u32) -> Outcome {
    serde_json::from_value::<actingcommand_contract::outcome::OutcomeEnvelope>(json!({
        "schema_version": "actingcommand.outcome.v1",
        "code": "scheduling_pause_drain_incomplete",
        "category": "error",
        "values": {"count": in_flight},
    }))
    .expect("a received outcome")
    .into_outcome()
}

/// INSTALL-BUSY: the Runtime's refusal of a resume whose expected pause is no longer the one it
/// shows, as the module's client receives it (the denied receipt's outcome).
fn revision_mismatch() -> Outcome {
    serde_json::from_value::<actingcommand_contract::outcome::OutcomeEnvelope>(json!({
        "schema_version": "actingcommand.outcome.v1",
        "code": "scheduling_pause_revision_mismatch",
        "category": "error",
        "values": {},
    }))
    .expect("a received outcome")
    .into_outcome()
}

/// C3: the Runtime's refusal of a resume whose reconnect did not get the instance's lease within
/// its wait, as the module's client receives it.
fn lease_queue_expired() -> Outcome {
    Outcome::new(actingcommand_contract::codes::SharedCode::LeaseQueueExpired).timeout_ms(
        std::time::Duration::from_millis(
            actingcommand_contract::CONNECTION_PREPARATION_CLAIM_WAIT_MS,
        ),
    )
}

/// #480 PG-2c fix round 2 (item 2): the failure the module's own client takes from a pause of
/// `alias` that a Runtime answered Completed before the instance was quiet, as it answers a
/// person's pause (the result of a paused instance and `scheduling_pause_standing`, `paused`,
/// `lease`, under the success code): what `quiet_hold` makes of that answer.
fn answered_unquiet(alias: &str) -> Outcome {
    let answer = actingcommand_runtime_client::SchedulingPauseAnswer {
        result: actingcommand_contract::RuntimeResult::SchedulingPaused {
            scope: actingcommand_contract::SchedulingPauseScope::Instance {
                instance_alias: alias.to_owned(),
            },
            revision: 1,
            drained: Some(actingcommand_contract::SchedulingDrainSummary {
                finished: 0,
                cancelled: 0,
            }),
        },
        outcome: Outcome::relayed("request_pause_scheduling_completed").caused_by(
            Outcome::relayed("scheduling_pause_standing")
                .pause_stage(actingcommand_contract::InstancePauseStage::Paused)
                .in_the_way([actingcommand_contract::PauseObstacle::Lease]),
        ),
    };
    super::runtime::quiet_hold(answer).expect_err("a pause answered before it was quiet")
}

impl RuntimeLink for FakeRuntime {
    fn hot_view(&self, root: &Path, state_root: &Path) -> Result<View, Outcome> {
        let seen = self.status(state_root)?.ok_or_else(|| {
            super::refusal(
                crate::codes::InstallLocation::ConfigReplace,
                crate::codes::InstallRefusal::RuntimeNotRunning,
            )
        })?;
        let config = self.config(state_root, root)?;
        let pause = |pause: PauseSeen| Pause {
            reason: pause.reason,
            revision: pause.revision,
            deadline: pause.expires_at_unix_ms,
            released: pause.released,
        };
        let mut instances = BTreeMap::new();
        for row in seen.instances {
            let id = self
                .instance_ids
                .borrow()
                .get(&row.alias)
                .cloned()
                .ok_or_else(refused)?;
            instances.insert(
                row.alias,
                Member {
                    id,
                    pause: row.pause.map(pause),
                },
            );
        }
        Ok(View {
            owner: Owner {
                epoch: seen.owner_epoch,
                pid: seen.pid,
                started: seen.started_at_unix_ms,
            },
            instances,
            global: seen.global_pause.map(pause),
            pause_rows: config.paused,
            selection: config.selection.ok_or_else(refused)?,
            selected_at: self.hot_selected_at.get(),
            version: 1,
            overrides_at: self.hot_overrides_at.get(),
            instructions: config.instruction_rows,
        })
    }

    fn hot_write(
        &self,
        state_root: &Path,
        owner: &Owner,
        write: InstallInstanceWrite<'_>,
        record: &mut dyn FnMut(
            actingcommand_contract::RequestId,
            actingcommand_contract::CorrelationId,
        ) -> Result<(), Outcome>,
    ) -> Result<Reply, Outcome> {
        if self.owner.borrow().epoch != owner.epoch {
            return Err(refused());
        }
        if matches!(
            (self.hot_connection_failure.get(), write),
            (
                Some(super::journal::StepKind::GuardInstance),
                InstallInstanceWrite::Pause { .. }
            ) | (
                Some(super::journal::StepKind::ApplyChange),
                InstallInstanceWrite::Apply { .. }
            )
        ) {
            self.hot_connection_failure.set(None);
            return Err(refused());
        }
        let ids = actingcommand_contract::IdentifierIssuer::new().expect("issuer");
        let request = *ids.mint_request_id().expect("request").transport();
        let correlation = *ids.mint_correlation_id().expect("correlation").transport();
        record(request, correlation)?;
        let terminal = actingcommand_contract::TerminalEvent {
            sequence: 1,
            event_id: *ids.mint_event_id().expect("event").transport(),
        };
        let denied = |cause: Outcome, terminal| {
            Ok(Reply::Denied {
                terminal,
                cause: cause.envelope(Detail::Full),
            })
        };
        match write {
            InstallInstanceWrite::Pause { alias, drain_ms } => {
                let reason = super::instance_remove::pause_reason()?;
                match self.pause_receipt(state_root, alias, &reason, drain_ms) {
                    Ok(answer) => Ok(Reply::Paused {
                        revision: answer.revision,
                    }),
                    Err(PauseFailed::Failed(cause)) => denied(cause, None),
                    Err(error) => Err(error.into_outcome()),
                }
            }
            InstallInstanceWrite::Apply { config_sha256 } => {
                match self.apply_instance_change(state_root, config_sha256, None, false) {
                    Ok(change) => {
                        self.hot_selected_at.set(self.hot_selected_at.get() + 1);
                        let dropped = self.drops_at_apply.take();
                        let set = self.sets_at_apply.take();
                        if !dropped.is_empty() || !set.is_empty() {
                            let mut rows = self.instructions.borrow_mut();
                            rows.retain(|(key, _)| !dropped.contains(key));
                            rows.extend(set);
                            self.hot_overrides_at
                                .set(Some(self.hot_overrides_at.get().unwrap_or(0) + 1));
                        }
                        if change.kind == InstanceChangeKind::Add {
                            let id = json!(change.instance_id);
                            self.instance_ids.borrow_mut().insert(
                                change.instance_alias.clone().expect("added"),
                                id.as_str().expect("id").to_owned(),
                            );
                        }
                        Ok(Reply::Applied {
                            terminal,
                            change: Box::new(change),
                        })
                    }
                    Err(ChangeFailed::Refused(cause)) => denied(cause, Some(terminal)),
                    Err(ChangeFailed::Unsupported(cause) | ChangeFailed::Unknown(cause)) => {
                        Err(cause)
                    }
                }
            }
            InstallInstanceWrite::Return { alias, revision } => {
                match self.resume(state_root, alias, &owner.epoch, revision) {
                    Ok(Resumed::Lifted(selfcheck)) => Ok(Reply::Returned {
                        revision: revision + 1,
                        selfcheck,
                    }),
                    Ok(Resumed::HeldAgain { .. }) => Err(refused()),
                    Err(ResumeFailed::Refused(cause)) => denied(cause, None),
                    Err(ResumeFailed::Unanswered(cause)) => Err(cause),
                }
            }
        }
    }

    fn hot_terminal(
        &self,
        _state_root: &Path,
        _request: actingcommand_contract::RequestId,
        _correlation: actingcommand_contract::CorrelationId,
    ) -> Result<Option<HandsetBindingTerminal>, Outcome> {
        if !self.running.get() || self.hot_terminal_fails.get() {
            return Err(refused());
        }
        Ok(self.hot_terminal.borrow().clone())
    }

    fn binding_session(
        &self,
        root: &Path,
        state_root: &Path,
    ) -> Result<Box<dyn BindingSession>, Outcome> {
        let factory = self.binding_session.borrow();
        factory
            .as_ref()
            .expect("a scripted handset binding session")(root, state_root)
    }

    fn external_runs(
        &self,
        _state_root: &Path,
        runners: &BTreeMap<String, RunsOf>,
        since_unix_ms: u64,
    ) -> Result<ExternalRunsSeen, Outcome> {
        if !self.running.get() {
            return Err(refused());
        }
        self.external_runs_asked.borrow_mut().push(runners.clone());
        self.external_runs.borrow().clone().unwrap_or_else(|| {
            Ok(ExternalRunsSeen {
                since_unix_ms,
                complete: true,
                ..ExternalRunsSeen::default()
            })
        })
    }

    fn status(&self, _state_root: &Path) -> Result<Option<RuntimeSeen>, Outcome> {
        if !self.running.get() {
            return Ok(None);
        }
        self.lift_due();
        let owner = self.owner.borrow().clone();
        let mut instances = self.instances.borrow().clone();
        for instance in &mut instances {
            if self.queued(&instance.alias) {
                instance.queued_requests = 1;
            }
            // PLACE-OWN-PAUSE fix round 1: each person's request that waits now.
            for (alias, from, until) in self.queued_beside.borrow().iter() {
                if *alias == instance.alias && (*from..*until).contains(&self.clock.get()) {
                    instance.queued_requests += 1;
                }
            }
            // INSTALL-BUSY (HR4): a device another instance's run holds shows its lease too.
            if self.leased(&instance.alias) || self.device_held(&instance.alias) {
                instance.lease_active = true;
            }
        }
        // PLACE-OWN-PAUSE: what this read showed queued is granted right after it.
        for (alias, lease_ms) in self.leased_after_read.take() {
            self.leased_until
                .borrow_mut()
                .insert(alias, self.clock.get() + lease_ms);
        }
        let global = self
            .global_pause
            .borrow()
            .as_ref()
            .map(|pause| pause.reason.as_str().to_owned());
        self.status_reads
            .borrow_mut()
            .push((self.calls.borrow().len(), global));
        Ok(Some(RuntimeSeen {
            owner_epoch: owner.epoch,
            pid: owner.pid,
            started_at_unix_ms: owner.started_at_unix_ms,
            global_pause: self.global_pause.borrow().clone(),
            instances,
        }))
    }

    fn config(&self, _state_root: &Path, root: &Path) -> Result<ConfigSeen, Outcome> {
        if !self.running.get() {
            return Err(refused());
        }
        // FACT-PREFIX: the read the module sends to the Runtime of `root`, as the system link
        // chooses it.
        let by_prefixes = actingcommand_lab_ops::runtime_facts::by_prefixes(Some(root));
        self.config_reads.borrow_mut().push(by_prefixes);
        if self.whole_over_frame.get() && !by_prefixes {
            return Err(too_large_for_frame());
        }
        let start = self
            .start_fact
            .borrow()
            .get(&*self.build.borrow())
            .map(|members| {
                let mut row = json!({"owner_epoch": self.owner.borrow().epoch.clone()});
                if let Value::Object(members) = members {
                    for (member, value) in members {
                        row[member] = value.clone();
                    }
                }
                row
            });
        // Workflow #479 INST-H fix round 1: each instruction's row, its key and its value as fact
        // scalars (the fake check-config reads the key alone).
        let instruction_rows = self
            .instructions
            .borrow()
            .iter()
            .map(|(key, value)| {
                json!({
                    "config_key": {"type": "string", "value": key},
                    "value_json": {"type": "string", "value": value},
                })
            })
            .collect();
        // Workflow #513 B1-3b: the held pauses' rows, each paused instance's and each one kept.
        let mut paused = self
            .instances
            .borrow()
            .iter()
            .filter(|instance| instance.pause.is_some())
            .map(|instance| instance.alias.clone())
            .collect::<BTreeSet<_>>();
        paused.extend(self.kept_pause_rows.borrow().iter().cloned());
        Ok(ConfigSeen {
            instructions: self.instructions.borrow().clone(),
            sources: self.sources.borrow().clone(),
            start,
            instruction_rows,
            selection: self.selection.borrow().clone(),
            links: self.links.borrow().clone(),
            paused: Some(paused),
            external_runners: self
                .in_use
                .borrow()
                .as_ref()
                .and_then(|config| config.get("external_runners").cloned()),
        })
    }

    fn plan(&self, _state_root: &Path) -> Result<PlanSeen, Outcome> {
        if !self.running.get() {
            return Err(refused());
        }
        Ok(self.plan.borrow().clone())
    }

    fn pause_receipt(
        &self,
        _state_root: &Path,
        alias: &str,
        reason: &SchedulingPauseReason,
        drain_timeout_ms: u64,
    ) -> Result<PauseReceipt, PauseFailed> {
        self.pause_drains
            .borrow_mut()
            .push((alias.to_owned(), self.clock.get(), drain_timeout_ms));
        if !self.running.get() {
            return Err(PauseFailed::Failed(refused()));
        }
        // A queued request fails the pause at once, as the Runtime's `TransferNotSafe` does.
        if self.queued(alias) {
            self.calls
                .borrow_mut()
                .push(format!("pause {alias} {reason} refused"));
            return Err(PauseFailed::Failed(refused()));
        }
        let mut refuse = self.refuse_pause.borrow_mut();
        if let Some(index) = refuse.iter().position(|known| known == alias) {
            refuse.remove(index);
            self.calls
                .borrow_mut()
                .push(format!("pause {alias} {reason} refused"));
            return Err(PauseFailed::Failed(refused()));
        }
        drop(refuse);
        // HOLD-WAIT: runs still in flight at the end of the hold's time: the pause fails and the
        // Runtime lifts it, so nothing is paused.
        let in_flight = self.incomplete_pause.borrow().get(alias).copied();
        if let Some(in_flight) = in_flight {
            self.calls
                .borrow_mut()
                .push(format!("pause {alias} {reason} incomplete"));
            // Fix round 1 (X1): the Runtime answers at the end of the drain and the grace.
            self.clock.set(
                self.clock.get()
                    + drain_timeout_ms
                    + actingcommand_contract::SCHEDULING_PAUSE_CHECKPOINT_GRACE_MS,
            );
            return Err(PauseFailed::Failed(drain_incomplete(in_flight)));
        }
        // #480 PG-2c fix round 2 (item 2): answered before the instance was quiet; it stands.
        let mut unquiet = self.unquiet_pause.borrow_mut();
        if let Some(index) = unquiet.iter().position(|known| known == alias) {
            unquiet.remove(index);
            drop(unquiet);
            self.calls
                .borrow_mut()
                .push(format!("pause {alias} {reason} not quiet"));
            self.pause_as(alias, reason.as_str());
            return Err(PauseFailed::Stands(answered_unquiet(alias)));
        }
        drop(unquiet);
        self.calls
            .borrow_mut()
            .push(format!("pause {alias} {reason}"));
        self.pause_as(alias, reason.as_str());
        let receipt = PauseReceipt {
            owner_epoch: self.owner.borrow().epoch.clone(),
            revision: self.revisions.get(),
            drained: self.drains.borrow().get(alias).copied().unwrap_or_default(),
        };
        if self.replace_pause.replace(false) {
            self.pause_as(alias, reason.as_str());
        }
        if self.lose_pause_answer.replace(false) {
            return Err(PauseFailed::Unanswered(refused()));
        }
        Ok(receipt)
    }

    fn pause_many(
        &self,
        state_root: &Path,
        aliases: &[String],
        reason: &SchedulingPauseReason,
        drain_timeout_ms: u64,
    ) -> Vec<(String, Result<Drained, PauseFailed>)> {
        self.batches.borrow_mut().push(aliases.to_vec());
        // HOLD-WAIT fix round 1 (X1): the pauses asked at once run side by side, as the machine's
        // Runtime runs them: each is asked at the batch's start, and the batch answers when the
        // last of them did (the fake clock at the latest end, not at the sum of them).
        let start = self.clock.get();
        let mut end = start;
        let mut answers = Vec::new();
        for alias in aliases {
            self.clock.set(start);
            let answer = self.pause(state_root, alias, reason, drain_timeout_ms);
            end = end.max(self.clock.get());
            answers.push((alias.clone(), answer));
        }
        self.clock.set(end);
        answers
    }

    fn resume(
        &self,
        _state_root: &Path,
        alias: &str,
        owner_epoch: &str,
        revision: u64,
    ) -> Result<Resumed, ResumeFailed> {
        // INSTALL-BUSY: no Runtime answers a stopped one, nor a resume whose receipt was lost.
        if !self.running.get() {
            return Err(ResumeFailed::Unanswered(refused()));
        }
        let mut unanswered = self.unanswered_resume.borrow_mut();
        if let Some(index) = unanswered.iter().position(|known| known == alias) {
            unanswered.remove(index);
            self.calls
                .borrow_mut()
                .push(format!("resume {alias} unanswered"));
            return Err(ResumeFailed::Unanswered(refused()));
        }
        drop(unanswered);
        if self.owner.borrow().epoch != owner_epoch {
            return Err(ResumeFailed::Refused(refused()));
        }
        // INSTALL-BUSY: another refusal of an answering Runtime.
        let mut refuse = self.refuse_resume.borrow_mut();
        if let Some(index) = refuse.iter().position(|known| known == alias) {
            refuse.remove(index);
            self.calls
                .borrow_mut()
                .push(format!("resume {alias} mismatched"));
            return Err(ResumeFailed::Refused(revision_mismatch()));
        }
        drop(refuse);
        // C3: a run takes the instance's lease at the first resume asked of it; while a lease is
        // held the reconnect's turn does not come within the Runtime's wait.
        if let Some(lease_ms) = self.leased_at_resume.borrow_mut().remove(alias) {
            self.leased_until
                .borrow_mut()
                .insert(alias.to_owned(), self.clock.get() + lease_ms);
        }
        // C3 fix round 1: likewise another instance's run on the device the instance shares
        // (INSTALL-BUSY, HR4: which its status shows from then on, as the lease of the device).
        if let Some(held_ms) = self.device_held_at_resume.borrow_mut().remove(alias) {
            self.device_held_until
                .borrow_mut()
                .insert(alias.to_owned(), self.clock.get() + held_ms);
        }
        if self.leased(alias) || self.device_held(alias) {
            self.clock.set(
                self.clock.get() + actingcommand_contract::CONNECTION_PREPARATION_CLAIM_WAIT_MS,
            );
            self.calls
                .borrow_mut()
                .push(format!("resume {alias} refused"));
            // C3 fix round 1: the Runtime that goes away after so many refusals.
            let refusals = self
                .calls
                .borrow()
                .iter()
                .filter(|call| call.starts_with("resume ") && call.ends_with(" refused"))
                .count();
            if self.gone_after_refused.get() == Some(refusals) {
                self.running.set(false);
            }
            return Err(ResumeFailed::Refused(lease_queue_expired()));
        }
        self.calls.borrow_mut().push(format!("resume {alias}"));
        let mut instances = self.instances.borrow_mut();
        let instance = instances
            .iter_mut()
            .find(|instance| instance.alias == alias)
            .ok_or_else(|| ResumeFailed::Refused(refused()))?;
        if instance.pause.as_ref().map(|pause| pause.revision) != Some(revision) {
            return Err(ResumeFailed::Refused(refused()));
        }
        // Workflow #453 S3: the release of an entry the start left unapplied: the old pause lifted
        // and `instance.added` set at the next revision, which the answer carries.
        let mut held = self.holds_at_release.borrow_mut();
        if let Some(index) = held.iter().position(|known| known == alias) {
            held.remove(index);
            let revision = self.revisions.get() + 1;
            self.revisions.set(revision);
            instance.pause = Some(PauseSeen {
                reason: SchedulingPauseReason::new(
                    actingcommand_contract::INSTANCE_ADDED_PAUSE_REASON,
                )
                .expect("a pause reason"),
                revision,
                expires_at_unix_ms: None,
                released: true,
            });
            return Ok(Resumed::HeldAgain { revision });
        }
        instance.pause = None;
        Ok(Resumed::Lifted(
            self.selfchecks_at_release.borrow_mut().remove(alias),
        ))
    }

    /// Workflow #421 INST-5b: a global pause already in effect refuses, as the Runtime's
    /// `scheduling_already_paused` does.
    fn pause_global(
        &self,
        _state_root: &Path,
        reason: &SchedulingPauseReason,
        _drain_timeout_ms: u64,
    ) -> Result<u64, Outcome> {
        if !self.running.get() || self.global_pause.borrow().is_some() {
            return Err(refused());
        }
        self.calls
            .borrow_mut()
            .push(format!("global pause {reason}"));
        self.pause_global_as(reason.as_str());
        Ok(self.revisions.get())
    }

    fn resume_global(
        &self,
        _state_root: &Path,
        owner_epoch: &str,
        revision: u64,
    ) -> Result<(), ResumeFailed> {
        if !self.running.get() {
            return Err(ResumeFailed::Unanswered(refused()));
        }
        if self.owner.borrow().epoch != owner_epoch {
            return Err(ResumeFailed::Refused(refused()));
        }
        self.calls.borrow_mut().push("global resume".to_owned());
        let mut global = self.global_pause.borrow_mut();
        if global.as_ref().map(|pause| pause.revision) != Some(revision) {
            return Err(ResumeFailed::Refused(refused()));
        }
        *global = None;
        Ok(())
    }

    fn shutdown(&self, _root: &Path, _state_root: &Path, wait_ms: u64) -> Result<Closed, Outcome> {
        self.calls.borrow_mut().push("shutdown".to_owned());
        self.shutdown_waits.borrow_mut().push(wait_ms);
        let refusal = self.shutdown_refusals.borrow_mut().pop_front();
        if let Some(refusal) = refusal {
            return Err(refusal);
        }
        if self.refuse_shutdown.get() {
            return Err(refused());
        }
        self.running.set(false);
        Ok(Closed {
            wait: json!({"state": "completed"}),
            terminal: Some((
                "runtime_stopped".to_owned(),
                self.start_log.borrow().to_string_lossy().into_owned(),
            )),
            stopped: true,
        })
    }

    fn start_report(&self, _state_root: &Path) -> Result<Option<Value>, Outcome> {
        if !self.running.get() || self.report_fails.get() {
            return Err(refused());
        }
        if let Some(on_report) = self.on_report.borrow().as_ref() {
            let build = self.build.borrow().clone();
            on_report(build.as_str());
        }
        if self.unsupported.borrow().contains(&*self.build.borrow()) {
            return Ok(None);
        }
        Ok(Some(self.report()))
    }

    fn spawn(&self, target: &Target<'_>, log: &Path) -> Result<Box<dyn StartedProcess>, Outcome> {
        let entry = fs::read_to_string(target.entry()).unwrap_or_default();
        let build = entry
            .strip_prefix("neutral daemon ")
            .unwrap_or("live")
            .to_owned();
        let behaviour = self
            .starts
            .borrow_mut()
            .pop_front()
            .unwrap_or(FakeStart::Ready { after_ms: 2_000 });
        self.calls.borrow_mut().push(format!("spawn {build}"));
        let mut lines = start_lines(&self.unresolved_at_start.borrow());
        if let FakeStart::Refused { spelling } = behaviour {
            let refusal = serde_json::to_string(&Outcome::relayed(spelling).envelope(Detail::Full))
                .expect("the refusal's envelope");
            lines.push_str(&format!("OUTCOME actingd: {refusal}\n"));
        }
        fs::write(log, lines).expect("write the start log");
        *self.start_log.borrow_mut() = log.to_path_buf();
        *self.pending.borrow_mut() = Some((self.clock.get(), behaviour, build));
        Ok(Box::new(FakeStarted(behaviour)))
    }

    fn answering_owner(&self, _state_root: &Path) -> Option<LiveOwner> {
        let pending = self.pending.borrow().clone();
        if let Some((at, FakeStart::Ready { after_ms }, build)) = pending
            && self.clock.get() >= at + after_ms
        {
            self.pending.borrow_mut().take();
            self.running.set(true);
            *self.build.borrow_mut() = build;
            self.next_owner(at);
            let gained = std::mem::take(&mut *self.registers_at_start.borrow_mut());
            for alias in gained {
                self.register(&alias);
            }
            let held = std::mem::take(&mut *self.pauses_at_start.borrow_mut());
            for (alias, reason) in held {
                let deadline = self.deadlines_at_start.borrow_mut().remove(&alias);
                match deadline {
                    Some(deadline) => self.pause_until(&alias, &reason, deadline),
                    None => self.pause_as(&alias, &reason),
                }
            }
            let lifted = std::mem::take(&mut *self.lifted_when_ready.borrow_mut());
            for instance in self.instances.borrow_mut().iter_mut() {
                if lifted.contains(&instance.alias) {
                    instance.pause = None;
                }
            }
            let lost = std::mem::take(&mut *self.drops_at_start.borrow_mut());
            self.instances
                .borrow_mut()
                .retain(|instance| !lost.contains(&instance.alias));
        }
        if !self.running.get() {
            return None;
        }
        let owner = self.owner.borrow().clone();
        // Ready once, then gone (a Runtime that died after its readiness).
        if self.dies_after_ready.replace(false) {
            self.running.set(false);
        }
        Some(LiveOwner {
            pid: owner.pid,
            owner_epoch: owner.epoch,
            started_at_unix_ms: owner.started_at_unix_ms,
        })
    }

    fn catalog_hash(&self, _state_root: &Path) -> Result<Option<String>, Outcome> {
        if !self.running.get() {
            return Err(refused());
        }
        self.calls.borrow_mut().push("catalog".to_owned());
        if let Some(next) = self.catalogs.borrow_mut().pop_front() {
            *self.catalog.borrow_mut() = Some(next);
        }
        Ok(self.catalog.borrow().clone())
    }

    /// External runners E4: an apply, answered as any other with the tasks of `paused_tasks` too.
    fn apply_runner_change(
        &self,
        state_root: &Path,
        config_sha256: &str,
    ) -> Result<InstanceChange, ChangeFailed> {
        let mut change = self.apply_instance_change(state_root, config_sha256, None, false)?;
        change.paused_tasks = self.paused_tasks.borrow().clone();
        Ok(change)
    }

    /// Since 0.12.200: an apply, answered as any other with `device` too; asked for is counted, answered
    /// or not.
    fn apply_instance_change_with_device(
        &self,
        state_root: &Path,
        config_sha256: &str,
    ) -> Result<InstanceChange, ChangeFailed> {
        self.devices_asked.set(self.devices_asked.get() + 1);
        let mut change = self.apply_instance_change(state_root, config_sha256, None, false)?;
        change.device = self.device.borrow().clone().map(Box::new);
        Ok(change)
    }

    /// Workflow #513 B1-2: listed in `calls` as `dry run <hash>` or `apply <hash>`, answered as
    /// the next of `changes` says.
    fn apply_instance_change(
        &self,
        _state_root: &Path,
        config_sha256: &str,
        part: Option<&str>,
        dry_run: bool,
    ) -> Result<InstanceChange, ChangeFailed> {
        if !self.running.get() {
            return Err(ChangeFailed::Unknown(refused()));
        }
        let word = if dry_run { "dry run" } else { "apply" };
        self.calls
            .borrow_mut()
            .push(format!("{word} {config_sha256}"));
        // One change at a time: the one still being made first.
        self.settle();
        let root = self.change_root.borrow().clone();
        let next = self.changes.borrow_mut().pop_front();
        let answer = match (next, &root) {
            (Some(answer), _) => answer,
            (None, Some(_)) => FakeChange::Judged(Skip::Nothing),
            (None, None) => FakeChange::Refused("unsupported_change"),
        };
        let judged = |skip: Skip| -> Result<InstanceChange, ChangeFailed> {
            let Some(root) = root.as_ref() else {
                return Err(ChangeFailed::Refused(change_refused("unsupported_change")));
            };
            let bytes = fs::read(root.join(part.unwrap_or("actingd.config.json")))
                .expect("the file the request names");
            if format!("sha256:{}", sha256_hex(&bytes)) != config_sha256 {
                return Err(ChangeFailed::Refused(change_refused("config_changed")));
            }
            let config: Value = serde_json::from_slice(&bytes).expect("the configuration's JSON");
            // External runners E3: against the configuration in use, when the test gave one.
            let in_use = self.in_use.borrow().clone();
            if let Some(in_use) = in_use {
                return self.runners_changed(&in_use, config, config_sha256, dry_run, skip);
            }
            // Workflow #513 hot slice 5: by the test's own judge, when it gave one.
            let verdict = self
                .change_judge
                .borrow()
                .as_ref()
                .map(|judge| judge(&config, dry_run));
            match verdict {
                Some(Err(values)) => {
                    return Err(ChangeFailed::of(true, change_refused_with(values), dry_run));
                }
                Some(Ok(Some(gone))) => {
                    return Ok(self.removal(&gone, config_sha256, dry_run, skip));
                }
                Some(Ok(None)) | None => {}
            }
            let entry = config["instances"]
                .as_array()
                .and_then(|entries| entries.last())
                .cloned()
                .unwrap_or(Value::Null);
            let alias = entry["alias"].as_str().unwrap_or_default().to_owned();
            if self
                .instances
                .borrow()
                .iter()
                .any(|instance| instance.alias == alias)
            {
                // Workflow #513 B1-3b: the one registered instance the file has no entry of is the
                // instance removed; none, or more than one, is no change it applies.
                let named = config["instances"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|entry| entry["alias"].as_str())
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                let gone = self
                    .instances
                    .borrow()
                    .iter()
                    .map(|instance| instance.alias.clone())
                    .filter(|registered| !named.contains(registered))
                    .collect::<Vec<_>>();
                let [gone] = gone.as_slice() else {
                    return Err(ChangeFailed::Refused(change_refused("unsupported_change")));
                };
                return Ok(self.removal(gone, config_sha256, dry_run, skip));
            }
            if !dry_run {
                if skip != Skip::Registration {
                    self.register(&alias);
                    // Workflow #513 B1-H2: a handset whose watch could not start.
                    if self.unwatches_added.get()
                        && let Some(id) = entry["instance_id"].as_str()
                    {
                        self.links.borrow_mut().insert(
                            id.to_owned(),
                            actingcommand_contract::DeviceLinkState::Unwatched
                                .as_str()
                                .to_owned(),
                        );
                    }
                }
                if skip != Skip::Hold {
                    self.pause_as(&alias, actingcommand_contract::INSTANCE_ADDED_PAUSE_REASON);
                }
                if skip != Skip::Selection {
                    *self.selection.borrow_mut() = Some(config_sha256.to_owned());
                }
            }
            Ok(InstanceChange {
                dry_run,
                config_sha256: config_sha256.to_owned(),
                kind: InstanceChangeKind::Add,
                instance_alias: Some(alias),
                instance_id: serde_json::from_value(entry["instance_id"].clone()).ok(),
                changed_members: Vec::new(),
                paused_tasks: Vec::new(),
                device: None,
            })
        };
        // Fix round 1 (ruling 38): each failure taken as the module's own link takes it.
        let denied = |problem: &str| ChangeFailed::of(true, change_refused(problem), dry_run);
        match answer {
            FakeChange::Judged(skip) => judged(skip),
            FakeChange::Refused(problem) => Err(denied(problem)),
            FakeChange::RefusedNaming(problem, keys) => Err(ChangeFailed::of(
                true,
                change_refused_naming(problem, keys),
                dry_run,
            )),
            FakeChange::Changed(alias, members) => {
                let root = root.as_ref().expect("the root the Runtime reads");
                let bytes = fs::read(root.join(part.unwrap_or("actingd.config.json")))
                    .expect("the file the request names");
                if format!("sha256:{}", sha256_hex(&bytes)) != config_sha256 {
                    return Err(denied("config_changed"));
                }
                if !dry_run {
                    *self.selection.borrow_mut() = Some(config_sha256.to_owned());
                    let dropped = std::mem::take(&mut *self.drops_at_apply.borrow_mut());
                    let set = std::mem::take(&mut *self.sets_at_apply.borrow_mut());
                    let mut instructions = self.instructions.borrow_mut();
                    instructions.retain(|(key, _)| !dropped.contains(key));
                    instructions.extend(set);
                    instructions.sort();
                }
                Ok(InstanceChange {
                    dry_run,
                    config_sha256: config_sha256.to_owned(),
                    kind: InstanceChangeKind::Change,
                    instance_alias: Some(alias.to_owned()),
                    instance_id: self
                        .instance_ids
                        .borrow()
                        .get(alias)
                        .and_then(|id| serde_json::from_value(json!(id)).ok()),
                    changed_members: members.iter().map(|member| (*member).to_owned()).collect(),
                    paused_tasks: Vec::new(),
                    device: None,
                })
            }
            FakeChange::Moved(alias) => {
                let root = root.as_ref().expect("the root the Runtime reads");
                let file = root.join(part.unwrap_or("actingd.config.json"));
                let bytes = fs::read(&file).expect("the file the request names");
                if format!("sha256:{}", sha256_hex(&bytes)) != config_sha256 {
                    return Err(denied("config_changed"));
                }
                if !dry_run {
                    if self.pause_of(alias).is_none() {
                        let values = json!({"instance_change_problem": "instance_not_quiet",
                            "alias": alias});
                        return Err(ChangeFailed::of(true, change_refused_with(values), dry_run));
                    }
                    let handset = handset_in(&file, alias).expect("the file's entries");
                    let row = super::gate_437_ag2::binding_file(root)
                        .map_or(AliasRow::Absent, |file| {
                            row_of(&file, alias).expect("the binding file's rows")
                        });
                    if handset != (row != AliasRow::Absent) {
                        return Err(denied("unsupported_change"));
                    }
                    *self.selection.borrow_mut() = Some(config_sha256.to_owned());
                }
                Ok(InstanceChange {
                    dry_run,
                    config_sha256: config_sha256.to_owned(),
                    kind: InstanceChangeKind::Change,
                    instance_alias: Some(alias.to_owned()),
                    instance_id: self
                        .instance_ids
                        .borrow()
                        .get(alias)
                        .and_then(|id| serde_json::from_value(json!(id)).ok()),
                    changed_members: MOVED_MEMBERS.map(str::to_owned).to_vec(),
                    paused_tasks: Vec::new(),
                    device: None,
                })
            }
            FakeChange::HeldBy(alias, hold) => Err(ChangeFailed::of(
                true,
                change_refused_with(json!({
                    "instance_change_problem": "instance_not_quiet",
                    "alias": alias,
                    "hold_reason": hold,
                })),
                dry_run,
            )),
            FakeChange::Fenced(alias) => Err(ChangeFailed::of(
                true,
                change_refused_with(json!({
                    "instance_change_problem": "instance_not_quiet",
                    "alias": alias,
                }))
                .caused_by(Outcome::relayed("instance_resources_fenced")),
                dry_run,
            )),
            FakeChange::Answered(kind) => {
                let runners = kind == InstanceChangeKind::ExternalRunners;
                let alias = self
                    .instances
                    .borrow()
                    .first()
                    .filter(|_| !runners)
                    .map(|instance| instance.alias.clone());
                let instance_id = alias
                    .as_ref()
                    .and_then(|alias| self.instance_ids.borrow().get(alias).cloned())
                    .and_then(|id| serde_json::from_value(json!(id)).ok());
                Ok(InstanceChange {
                    dry_run,
                    config_sha256: config_sha256.to_owned(),
                    kind,
                    instance_alias: alias,
                    instance_id,
                    changed_members: if runners {
                        vec!["external_runners.neutral-runner".to_owned()]
                    } else {
                        Vec::new()
                    },
                    paused_tasks: Vec::new(),
                    device: None,
                })
            }
            FakeChange::AppliedThenRefused(problem) => {
                judged(Skip::Nothing)?;
                Err(denied(problem))
            }
            FakeChange::Lost { applied } => {
                if applied {
                    judged(Skip::Nothing)?;
                }
                Err(ChangeFailed::of(false, refused(), dry_run))
            }
            FakeChange::Late => {
                let root = root.as_ref().expect("a root whose file the Runtime reads");
                let bytes = fs::read(root.join("actingd.config.json")).expect("the configuration");
                let file = serde_json::from_slice(&bytes).expect("the configuration's JSON");
                *self.late.borrow_mut() = Some((file, config_sha256.to_owned()));
                Err(ChangeFailed::of(false, refused(), dry_run))
            }
            FakeChange::Unsupported => Err(ChangeFailed::of(
                false,
                Outcome::new(ClientCode::RuntimeOperationUnsupported),
                dry_run,
            )),
            FakeChange::RefusedThenGone(problem) => {
                self.running.set(false);
                Err(denied(problem))
            }
            FakeChange::ReplacedThenRefused(problem) => {
                if let Some(root) = root.as_ref() {
                    let config = root.join("actingd.config.json");
                    let mut bytes = fs::read(&config).expect("the configuration");
                    bytes.extend_from_slice(b"\n");
                    fs::write(config, bytes).expect("rewrite the configuration");
                }
                Err(denied(problem))
            }
        }
    }
}

/// Runs the installer's command `<words>` on `host` with the face of an operation whose journal
/// records no initiator, as `actingctl install` ran it until Workflow #434 LAB-7 deleted it.
pub(super) fn run(host: &dyn Host, words: &[&str]) -> Answer {
    execute_as(words, host, Face::Install)
}

/// A path as a command-line word.
pub(super) fn word(path: &Path) -> &str {
    path.to_str().expect("a UTF-8 path")
}

/// The answer's outcome code.
pub(super) fn code(answer: &Answer) -> &str {
    answer.outcome.code().as_str()
}

/// Workflow #463 S3-2: the reference the placements of the gates before it name.
pub(super) const AUTHORIZATION: &str = "neutral-authorization-reference";

/// Workflow #463 S3-2: the parameters `params` of a `place` of the bundle `zip` on `root` that the
/// gates before it give, with the authorization a placement that changes something names:
/// [`AUTHORIZATION`] and, when the plan `place` computes for that bundle and root lists packages
/// that enter scheduling, those as `enables`, so that such a placement goes on as it did. A plan
/// that refuses, or that answers no `enters` (the zip's side unread), adds no `enables`: the
/// placement refuses in that same plan. The plan is the module's own (`place::plan`): it reads
/// files only, asks the fake Runtime nothing and reads no clock.
pub(super) fn authorized(host: &dyn Host, root: &Path, zip: &Path, mut params: Value) -> Value {
    params["authorization"] = json!(AUTHORIZATION);
    let enters = super::state::Paths::resolve(root)
        .ok()
        .and_then(|paths| {
            let loaded = super::plan::load(&paths, super::place::PLACE).ok()?;
            super::place::plan(host, &paths, &loaded, zip, None).ok()
        })
        .and_then(|placement| placement.scheduling.enters)
        .unwrap_or_default();
    if !enters.is_empty() {
        params["enables"] = json!(enters);
    }
    params
}

/// Workflow #453 S5b: writes below the state root `state_root` the composition record of the
/// Runtime's composed generation `catalog_hash` (`sha256:` and 64 hex digits) with the rules
/// digest `rules_digest`, where the Runtime's catalog store keeps it
/// (`policy\catalogs\generations\<hex>\standard-packs.json`, the schema the workbench writes; fix
/// round 1: by the contract crate's constants of that layout, which the runtime host's catalog
/// store and the row read by).
pub(super) fn write_composed_generation(state_root: &Path, catalog_hash: &str, rules_digest: &str) {
    let hex = catalog_hash
        .strip_prefix("sha256:")
        .expect("a catalog hash");
    let directory = actingcommand_contract::CATALOG_STORE_PATH
        .iter()
        .fold(state_root.to_path_buf(), |path, part| path.join(part))
        .join(actingcommand_contract::CATALOG_GENERATIONS_DIRECTORY)
        .join(hex);
    fs::create_dir_all(&directory).expect("the generation directory");
    write_json(
        &directory.join(actingcommand_contract::STANDARD_PACK_COMPOSITION_RECORD_FILE),
        &json!({
            "schema_version": actingcommand_contract::STANDARD_PACK_COMPOSITION_RECORD_SCHEMA,
            "rules_digest": rules_digest,
            "games": {},
            "procedures": [],
            "pools": [],
        }),
    );
}

/// Workflow #453 S5b: every check-config that passes previews the composition with the rules
/// digest `rules_digest` (its report's member `standard_pack_schedule`, no problem).
pub(super) fn preview_rules_digest(host: &FakeHost, rules_digest: &str) {
    host.programs.check_config_report.borrow_mut().insert(
        "standard_pack_schedule",
        json!({"composer_mode": true, "problems": [], "rules_digest": rules_digest}),
    );
}

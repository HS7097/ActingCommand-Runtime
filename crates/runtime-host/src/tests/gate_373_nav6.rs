// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #373 NAV-6 (model M-373 v1.1 §3.3, §3.6, §4.3, §6, §7, §8.3, §8.4, §9; test rows
//! N6-1 to N6-13 and N6-15; N6-14 is the kernel's, `contained_task/text_locate_tests.rs`): the
//! standard-pack root reader and the shared interrupt pages of a run.
//!
//! A synthetic `neutral` game. The fake device's first pixel is scripted: red is the run's page
//! `away`, blue (with the second pixel green) its page `home`. The overlays are shared
//! interrupt pages: `notice` turns the first pixel white, `alert` the third pixel white and
//! `banner` the second pixel white (both with the first pixel black). No page of the run's own
//! package matches an overlay. The game root's packages are source package directories.
//!
//! Workflow #411 B43 (test rows B43-1 and B43-2): an interrupt page whose `limit_cause` is
//! `environment` ends a run at its limit with its own code, which is rerun only.

use super::*;
use crate::codes::HostCode;
use crate::failure_identity::{
    FailureIdentity, IdentityLayer, failure_accumulates, navigation_failure_code,
};
use actingcommand_contract::outcome::{Category, CauseRelation, CodeStr, LadderClass, Outcome};
use actingcommand_contract::{
    RuntimeLifecyclePhase, RuntimePayload, TaskEntryRecoveryRole, TaskInterruptThen,
};
use serde_json::{Value, json};

const ALIAS: &str = "neutral.instance";
pub(super) const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WHITE: [u8; 3] = [255, 255, 255];
pub(super) const BLACK: [u8; 3] = [0, 0, 0];

const FEATURES: &str = "neutral.test.features";
pub(super) const CLOSE_NOTICE: &str = "neutral.test.close_notice";
const CLOSE_ALERT: &str = "neutral.test.close_alert";
const CLOSE_BANNER: &str = "neutral.test.close_banner";
const CLEANUP: &str = "neutral.test.cleanup";

/// An overlay over the first pixel `under` shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Overlay {
    Notice,
    Alert,
    Banner,
}

impl Overlay {
    fn pixels(self) -> Vec<(usize, [u8; 3])> {
        match self {
            Self::Notice => vec![(0, WHITE)],
            Self::Alert => vec![(0, BLACK), (2, WHITE)],
            Self::Banner => vec![(0, BLACK), (1, WHITE)],
        }
    }
}

/// The first pixel `first` with `overlay` over it.
pub(super) fn frame(first: [u8; 3], overlay: Option<Overlay>) -> Vec<(usize, [u8; 3])> {
    let mut pixels = vec![(0, first)];
    pixels.extend(overlay.map(Overlay::pixels).unwrap_or_default());
    pixels
}

pub(super) fn script(
    state: &FakeState,
    script: impl Fn(usize, usize) -> Vec<(usize, [u8; 3])> + Send + Sync + 'static,
) {
    *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(script));
}

/// `overlay` until the device's input count passes `base`, then `away` until it passes
/// `base + 1`, then `home`.
pub(super) fn overlay_then_away_then_home(state: &FakeState, base: usize, overlay: Overlay) {
    script(state, move |_, inputs| match inputs.saturating_sub(base) {
        0 => frame(RED, Some(overlay)),
        1 => frame(RED, None),
        _ => frame(BLUE, None),
    });
}

/// `overlay` on every capture but the first after each input, on which the run's `away`
/// shows; `kind` chooses the overlay from the input count.
fn recurring_overlay(state: &FakeState, kind: impl Fn(usize) -> Overlay + Send + Sync + 'static) {
    let seen = std::sync::Mutex::new((0_usize, 0_usize));
    script(state, move |capture, inputs| {
        let mut seen = seen.lock().expect("seen input");
        if seen.0 != inputs {
            *seen = (inputs, capture);
        }
        if inputs > 0 && seen.1 == capture {
            frame(RED, None)
        } else {
            frame(RED, Some(kind(inputs)))
        }
    });
}

// ---- The run's own package: an assembled package with the device's pixels as its pages.

pub(super) const AWAY: &[&str] = &["pixel/first_red"];
pub(super) const HOME: &[&str] = &["pixel/first_blue", "pixel/second_green"];
pub(super) const OWN_NOTICE: &[&str] = &["pixel/first_white"];

pub(super) fn operation(id: &str, from: &str, to: &str) -> Value {
    json!({
        "id": id,
        "from": from,
        "to": to,
        "click": {"kind": "point", "x": 1, "y": 0},
        "unguarded_trusted_coordinate": true,
        "retryable": false
    })
}

/// A `navigable_route` package around `task` (control v2 for task schema 0.9, v1 otherwise).
pub(super) fn run_package(task: Value, pages: &[(&str, &[&str])]) -> Vec<u8> {
    let control = json!({
        "schema_version": if task["schema_version"] == "0.9" {
            "Lab-1y.control.v2"
        } else {
            "Lab-1y.control.v1"
        },
        "package_id": "neutral.test.run",
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": 16, "height": 9},
        "entry_task_id": "task",
        "capture_interval_ms": 10,
        "step_timeout_ms": 600,
        "timeout_ms": 8000,
        "max_steps": 4
    });
    let recognition = json!({
        "schema_version": "0.3",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": 16, "height": 9},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            {"type": "color", "id": "pixel/first_red", "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": [255, 0, 0]},
            {"type": "color", "id": "pixel/first_blue", "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": [0, 0, 255]},
            {"type": "color", "id": "pixel/first_white", "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": [255, 255, 255]},
            {"type": "color", "id": "pixel/second_green", "region": {"x": 1, "y": 0, "width": 1, "height": 1}, "expected": [0, 255, 0]}
        ]
    });
    let pages = json!({
        "schema_version": "0.3",
        "pages": pages
            .iter()
            .map(|(page, required)| json!({
                "id": format!("neutral/{page}"),
                "required": required,
                "optional": [],
                "forbidden": []
            }))
            .collect::<Vec<_>>()
    });
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, value) in [
        ("control.json", control),
        (
            "resources/manifest.json",
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json", task),
        ("resources/recognition/neutral.test.pack.json", recognition),
        ("resources/recognition/neutral.test.pages.json", pages),
    ] {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&serde_json::to_vec(&value).expect("package JSON"))
            .expect("zip content");
    }
    zip.finish().expect("finish zip").into_inner()
}

/// From `away` to `home`, with no entry check.
pub(super) fn away_to_home() -> Vec<u8> {
    run_package(
        json!({
            "schema_version": "0.6",
            "task_id": "task",
            "game": "neutral",
            "server_scope": ["test"],
            "coordinate_space": {"width": 16, "height": 9},
            "entry_page": "away",
            "target_page": "home",
            "operations": [operation("go", "away", "home")]
        }),
        &[("away", AWAY), ("home", HOME)],
    )
}

/// From `away` to `home` with the entry set `{away}`, which the host checks first; `own_notice`
/// also declares the page `notice`, which the package leaves from itself.
pub(super) fn entry_away_to_home(own_notice: bool) -> Vec<u8> {
    let mut operations = vec![operation("go", "away", "home")];
    let mut pages: Vec<(&str, &[&str])> = vec![("away", AWAY), ("home", HOME)];
    if own_notice {
        operations.push(operation("dismiss", "notice", "away"));
        pages.push(("notice", OWN_NOTICE));
    }
    run_package(
        json!({
            "schema_version": "0.9",
            "task_id": "task",
            "game": "neutral",
            "server_scope": ["test"],
            "coordinate_space": {"width": 16, "height": 9},
            "entry_page": ["away"],
            "target_page": "home",
            "operations": operations
        }),
        &pages,
    )
}

// ---- The game root: source package directories, `bundle.json`, `pages.json`, `interrupts.json`.

/// One colour probe of a source task by its id.
fn probe(id: &str) -> Value {
    let (x, expected) = match id {
        "first_red" => (0, RED),
        "first_blue" => (0, BLUE),
        "first_white" => (0, WHITE),
        "first_black" => (0, BLACK),
        "second_green" => (1, [0, 255, 0]),
        "second_white" => (1, WHITE),
        "third_white" => (2, WHITE),
        other => panic!("no probe {other}"),
    };
    json!({
        "id": id,
        "region": {"mode": "rect", "rect": {"x": x, "y": 0, "width": 1, "height": 1}},
        "expected": expected
    })
}

/// A source task: its pages by their probes, its entry and target page and its operations
/// (`post_delay_ms` on each when given).
fn source_task(
    rules: &[(&str, &[&str])],
    entry: &str,
    target: &str,
    operations: &[(&str, &str, &str)],
    post_delay_ms: Option<u64>,
    width: u32,
) -> Value {
    let probes = rules
        .iter()
        .flat_map(|(_, probes)| probes.iter().copied())
        .collect::<BTreeSet<_>>();
    let page_rules = rules
        .iter()
        .map(|(page, probes)| ((*page).to_owned(), json!({"required": probes})))
        .collect::<serde_json::Map<_, _>>();
    let height = width * 9 / 16;
    json!({
        "schema_version": "0.6",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "locale": "en-US",
        "goal": "neutral interrupt fixture",
        "coordinate_space": {"width": width, "height": height},
        "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
        "color_probes": probes.into_iter().map(probe).collect::<Vec<_>>(),
        "page_rules": page_rules,
        "entry_page": entry,
        "target_page": target,
        "operations": operations
            .iter()
            .map(|(id, from, to)| {
                let mut operation = operation(id, from, to);
                if let Some(delay) = post_delay_ms {
                    operation["post_delay_ms"] = json!(delay);
                }
                operation
            })
            .collect::<Vec<_>>()
    })
}

/// The feature package: the four pages of `pages.json`.
fn features_task() -> Value {
    source_task(
        &[
            ("home", &["first_blue", "second_green"]),
            ("notice", &["first_white"]),
            ("alert", &["third_white"]),
            ("banner", &["second_white"]),
        ],
        "home",
        "home",
        &[
            ("see_notice", "notice", "home"),
            ("see_alert", "alert", "home"),
            ("see_banner", "banner", "home"),
        ],
        None,
        16,
    )
}

/// A handler of the interrupt page `page` (its probe `probe`) that leaves it to `target`.
pub(super) fn handler_task(
    page: &str,
    probe: &'static str,
    target: (&str, &'static [&'static str]),
) -> Value {
    source_task(
        &[(page, &[probe]), target],
        page,
        target.0,
        &[("close", page, target.0)],
        None,
        16,
    )
}

pub(super) const TO_AWAY: (&str, &[&str]) = ("away", &["first_red"]);

pub(super) struct GameRoot {
    pub(super) root: PathBuf,
    game: PathBuf,
    packs: Vec<String>,
}

impl GameRoot {
    pub(super) fn new(base: &Path) -> Self {
        let root = base.join("packages");
        let game = root.join("neutral");
        fs::create_dir_all(&game).expect("game root");
        Self {
            root,
            game,
            packs: Vec::new(),
        }
    }

    /// A listed package whose directory holds `task` (16x9 unless `width` says otherwise).
    pub(super) fn pack(&mut self, package_id: &str, mode: &str, task: Value) -> &mut Self {
        let width = task["coordinate_space"]["width"].as_u64().expect("width");
        let height = task["coordinate_space"]["height"].as_u64().expect("height");
        // Workflow #336 PKG-S5: a bundle v4 pack's directory is its `package_id`.
        let directory = self.game.join(package_id);
        fs::create_dir_all(directory.join("resources/operations/task")).expect("package dirs");
        let control = json!({
            "schema_version": "Lab-1y.control.v1",
            "package_id": package_id,
            "execution_mode": mode,
            "game": "neutral",
            "server": "test",
            "resolution": {"width": width, "height": height},
            "entry_task_id": "task",
            "capture_interval_ms": 10,
            "step_timeout_ms": 1000,
            "timeout_ms": 5000,
            "max_steps": 2
        });
        for (path, value) in [
            ("control.json", control),
            (
                "resources/operations/resources.json",
                json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
            ),
            ("resources/operations/task/task.json", task),
        ] {
            fs::write(
                directory.join(path),
                serde_json::to_vec_pretty(&value).expect("package file"),
            )
            .expect("write package file");
        }
        self.packs.push(package_id.to_owned());
        self
    }

    /// A package `bundle.json` lists whose directory is not there.
    fn listed_only(&mut self, package_id: &str) -> &mut Self {
        self.packs.push(package_id.to_owned());
        self
    }

    pub(super) fn features(&mut self) -> &mut Self {
        self.pack(FEATURES, "recognize_only", features_task())
    }

    fn write(&self, file: &str, value: &Value) {
        fs::write(
            self.game.join(file),
            serde_json::to_vec_pretty(value).expect("root file"),
        )
        .expect("write root file");
    }

    pub(super) fn bundle(&self) -> &Self {
        self.write(
            "bundle.json",
            &json!({
                "schema_version": "actingcommand.bundle.v4",
                "game": "neutral",
                "packs": self
                    .packs
                    .iter()
                    .map(|package_id| json!({
                        "package_id": package_id,
                        "server": "test",
                        "entry_task_id": "task",
                        "path": format!("packs/{package_id}"),
                        "file_count": 3,
                        "byte_count": 64
                    }))
                    .collect::<Vec<_>>()
            }),
        );
        self
    }

    pub(super) fn pages(&self) -> &Self {
        self.write(
            "pages.json",
            &json!({
                "schema_version": "actingcommand.pages.v1",
                "game": "neutral",
                "features": [FEATURES],
                "pages": [
                    {"id": "home", "kind": "page"},
                    {"id": "notice", "kind": "overlay"},
                    {"id": "alert", "kind": "overlay"},
                    {"id": "banner", "kind": "overlay"}
                ]
            }),
        );
        self
    }

    pub(super) fn interrupts(&self, interrupts: Value) -> &Self {
        self.write(
            "interrupts.json",
            &json!({
                "schema_version": "actingcommand.interrupts.v1",
                "game": "neutral",
                "interrupts": interrupts
            }),
        );
        self
    }
}

pub(super) fn interrupt(page: &str, handler: &str, then: Value, max_per_run: u8) -> Value {
    json!({"page": page, "handlers": [handler], "then": then, "max_per_run": max_per_run})
}

/// A game root with the feature package, `close_notice` (to `away`) and its notice interrupt.
fn notice_root(base: &Path, then: Value, max_per_run: u8) -> GameRoot {
    let mut root = GameRoot::new(base);
    root.features()
        .pack(
            CLOSE_NOTICE,
            "navigable_route",
            handler_task("notice", "first_white", TO_AWAY),
        )
        .bundle()
        .pages()
        .interrupts(json!([interrupt(
            "notice",
            CLOSE_NOTICE,
            then,
            max_per_run
        )]));
    root
}

// ---- Running.

pub(super) fn start(
    temp: &TempDir,
    state: &Arc<FakeState>,
    root: Option<&GameRoot>,
) -> RuntimeHost {
    start_with(config(temp), state, root)
}

/// `start` with `config` as the host's configuration.
pub(super) fn start_with(
    config: RuntimeHostConfig,
    state: &Arc<FakeState>,
    root: Option<&GameRoot>,
) -> RuntimeHost {
    state.physical_task_geometry.store(true, Ordering::Release);
    RuntimeHost::start(
        config.with_standard_packs_root(root.map(|root| root.root.clone())),
        Arc::new(FakeProvider::one(ALIAS, instance_id(), Arc::clone(state))),
    )
    .expect("runtime host")
}

pub(super) struct Run {
    pub(super) receipt: RuntimeReceipt,
    events: Vec<PersistedEvent>,
}

impl Run {
    pub(super) fn facts(&self) -> Vec<&TaskSemanticFact> {
        self.events
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Task(TaskPayload::Semantic(payload)) => Some(payload.fact()),
                _ => None,
            })
            .collect()
    }

    /// The run's terminal outcome: a failed run's failure.
    pub(super) fn failure(&self) -> Outcome {
        self.facts()
            .into_iter()
            .find_map(|fact| match fact {
                TaskSemanticFact::TerminalCommitted {
                    outcome: Some(outcome),
                    ..
                } => Some(outcome.clone()),
                _ => None,
            })
            .expect("a failed terminal")
    }

    pub(super) fn handled(&self) -> Vec<(String, String, TaskInterruptThen, u8, Outcome)> {
        self.facts()
            .into_iter()
            .filter_map(|fact| match fact {
                TaskSemanticFact::InterruptHandled {
                    page,
                    handler_package_label,
                    then,
                    count,
                    outcome,
                } => Some((
                    page.clone(),
                    handler_package_label.clone(),
                    then.clone(),
                    *count,
                    outcome.clone(),
                )),
                _ => None,
            })
            .collect()
    }

    /// The `role: interrupt_handler` layers: each completed one's final page, `None` for a
    /// failed one with its failure.
    pub(super) fn handler_layers(&self) -> (usize, Vec<String>, Vec<Outcome>) {
        let role = Some(TaskEntryRecoveryRole::InterruptHandler);
        let facts = self.facts();
        let admitted = facts
            .iter()
            .filter(|fact| {
                matches!(fact, TaskSemanticFact::EntryRecoveryPackageAdmitted { role: admitted, .. } if *admitted == role)
            })
            .count();
        let completed = facts
            .iter()
            .filter_map(|fact| match fact {
                TaskSemanticFact::EntryRecoveryCompleted {
                    final_page,
                    role: completed,
                    ..
                } if *completed == role => Some(final_page.clone()),
                _ => None,
            })
            .collect();
        let failed = facts
            .iter()
            .filter_map(|fact| match fact {
                TaskSemanticFact::EntryRecoveryFailed {
                    outcome,
                    role: failed,
                    ..
                } if *failed == role => Some(outcome.clone()),
                _ => None,
            })
            .collect();
        (admitted, completed, failed)
    }

    pub(super) fn succeeded(&self) -> bool {
        self.receipt.state() == RuntimeReceiptState::Completed
            && matches!(
                self.receipt.result(),
                Some(RuntimeResult::ContainedTaskCompleted {
                    task_result: TaskOutcome::Success,
                    ..
                })
            )
    }
}

pub(super) fn run(host: &RuntimeHost, temp: &TempDir, name: &str, target: &[u8]) -> Run {
    let path = temp.path().join(format!("{name}.zip"));
    fs::write(&path, target).expect("write run package");
    run_at(host, &path)
}

/// The direct run of the package at `path` (a zip or a source package directory).
pub(super) fn run_at(host: &RuntimeHost, path: &Path) -> Run {
    let client = TestClient::connect(host);
    client.set_receipt_read_timeout();
    run_on(client, host, path)
}

/// [`run_at`] on `client`, connected to `host` with its receipt read timeout set (#71 FLK-18:
/// N6-7's run of seventeen handlings sets a longer one).
fn run_on(mut client: TestClient, host: &RuntimeHost, path: &Path) -> Run {
    let task_request = ContainedTaskRequest::new(path.display().to_string()).expect("task request");
    let correlation = client.ids.mint_correlation_id().expect("correlation");
    let correlation_id = *correlation.transport();
    let request = client.request_with_correlation(
        correlation,
        RuntimeOperation::run_contained_task(
            ALIAS,
            client.ids.mint_holder_id().expect("holder"),
            task_request,
        ),
    );
    let receipt = client.send(&request);
    drop(client);
    let events = host
        .query_persisted_events_for_test(EventQuery {
            correlation_id: Some(correlation_id),
            ..EventQuery::default()
        })
        .expect("run events");
    Run { receipt, events }
}

/// The outcomes of the `standard_pack_read` lifecycle records, in ledger order.
pub(super) fn standard_pack_reads(host: &RuntimeHost) -> Vec<Outcome> {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::RuntimeLifecycleObserved),
        ..EventQuery::default()
    })
    .expect("lifecycle events")
    .iter()
    .filter_map(|event| match event.payload() {
        EventPayload::Runtime(RuntimePayload::LifecycleObserved(value)) => match value.phase() {
            RuntimeLifecyclePhase::StandardPackRead { outcome } => Some(outcome.clone()),
            _ => None,
        },
        _ => None,
    })
    .collect()
}

pub(super) fn text<'a>(outcome: &'a Outcome, key: &str) -> Option<&'a str> {
    outcome.value(key).and_then(Value::as_str)
}

fn integer(outcome: &Outcome, key: &str) -> Option<u64> {
    outcome.value(key).and_then(Value::as_u64)
}

fn strings(outcome: &Outcome, key: &str) -> Vec<String> {
    outcome
        .value(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

// ---- N6-1, N6-2: the reader.

/// N6-1 (with the contract's table, `standard_pack.rs`): without `standard_packs.root` nothing
/// is read; a root that cannot be listed is recorded as `standard_pack_root_unreadable`; a
/// broken game root a run needs refuses the run in preparation with
/// `standard_pack_root_invalid`, before any lease and any task record.
#[test]
fn n6_1_the_root_reader_records_its_problems_and_refuses_a_run_that_needs_a_broken_root() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let host = start(&temp, &state, None);
    assert!(
        standard_pack_reads(&host).is_empty(),
        "no root, no registry"
    );
    host.close().expect("close runtime host");

    let temp = TempDir::new().expect("tempdir");
    let missing = GameRoot {
        root: temp.path().join("absent"),
        game: temp.path().join("absent/neutral"),
        packs: Vec::new(),
    };
    let host = start(&temp, &state, Some(&missing));
    let reads = standard_pack_reads(&host);
    let [unreadable] = reads.as_slice() else {
        panic!("one record of the root: {reads:?}");
    };
    assert_eq!(unreadable.code().as_str(), "standard_pack_root_unreadable");
    assert_eq!(unreadable.category(), Category::Error);
    assert!(text(unreadable, "path").is_some_and(|path| path.ends_with("absent")));
    assert!(unreadable.value("game").is_none());
    assert_eq!(
        unreadable
            .causes()
            .iter()
            .map(|link| link.outcome().code().as_str())
            .collect::<Vec<_>>(),
        ["foreign_os_error"]
    );
    host.close().expect("close runtime host");

    let temp = TempDir::new().expect("tempdir");
    let root = notice_root(temp.path(), json!("resume"), 0);
    let host = start(&temp, &state, Some(&root));
    let run = run(&host, &temp, "run", &away_to_home());
    assert_eq!(run.receipt.state(), RuntimeReceiptState::Denied);
    assert!(
        run.receipt.error_projection().is_some(),
        "refusal projection"
    );
    // Receipt v2 (Workflow #378 A4): the refusal is the top of the receipt's outcome.
    assert_eq!(
        run.receipt.outcome().code().as_str(),
        "standard_pack_root_invalid"
    );
    assert!(run.facts().is_empty(), "no task record");
    assert_eq!(state.input_count.load(Ordering::Acquire), 0);
    let reads = standard_pack_reads(&host);
    let [invalid] = reads.as_slice() else {
        panic!("one record of the game root: {reads:?}");
    };
    assert_eq!(invalid.code().as_str(), "standard_pack_root_invalid");
    assert_eq!(invalid.category(), Category::Error);
    assert_eq!(text(invalid, "game"), Some("neutral"));
    assert!(text(invalid, "path").is_some_and(|path| path.ends_with("interrupts.json")));
    assert_eq!(
        text(invalid, "standard_pack_problem"),
        Some("max_per_run_invalid")
    );
    assert_eq!(
        text(invalid, "json_pointer"),
        Some("/interrupts/0/max_per_run")
    );
    host.close().expect("close runtime host");
}

/// N6-2: two game roots, one valid and one broken: the Runtime starts as usual, records the
/// valid one as `standard_pack_registered` and the broken one as `standard_pack_root_invalid`,
/// and a run of the valid game runs (check-config's half is in actingd's process tests).
#[test]
fn n6_2_a_broken_game_root_never_stops_the_runtime() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = notice_root(temp.path(), json!("resume"), 1);
    let other = root.root.join("other");
    fs::create_dir_all(&other).expect("other game root");
    fs::write(
        other.join("bundle.json"),
        serde_json::to_vec(&json!({
            "schema_version": "actingcommand.bundle.v4",
            "game": "other",
            "packs": [{"package_id": "other.test.task", "server": "test", "entry_task_id": "task",
                       "path": "packs/other.test.task", "file_count": 1, "byte_count": 1}]
        }))
        .expect("bundle JSON"),
    )
    .expect("write bundle");
    fs::write(
        other.join("interrupts.json"),
        br#"{"schema_version":"actingcommand.interrupts.v1","game":"other","interrupts":[]}"#,
    )
    .expect("write interrupts");
    let host = start(&temp, &state, Some(&root));
    let reads = standard_pack_reads(&host);
    let [registered, invalid] = reads.as_slice() else {
        panic!("one record per game root: {reads:?}");
    };
    assert_eq!(registered.code().as_str(), "standard_pack_registered");
    assert_eq!(registered.category(), Category::Info);
    assert_eq!(text(registered, "game"), Some("neutral"));
    assert_eq!(integer(registered, "count"), Some(2));
    assert_eq!(
        strings(registered, "added_package_ids"),
        [CLOSE_NOTICE, FEATURES]
    );
    assert_eq!(invalid.code().as_str(), "standard_pack_root_invalid");
    assert_eq!(text(invalid, "game"), Some("other"));
    assert_eq!(
        text(invalid, "standard_pack_problem"),
        Some("pages_missing")
    );
    assert_eq!(text(invalid, "json_pointer"), Some(""));

    script(&state, |_, inputs| {
        frame(if inputs == 0 { RED } else { BLUE }, None)
    });
    let run = run(&host, &temp, "run", &away_to_home());
    assert!(run.succeeded(), "{:?}", run.receipt);
    host.close().expect("close runtime host");
}

// ---- N6-3 to N6-12, N6-15: the shared interrupt pages.

/// N6-3: the run waits for its step's destination when a notice covers it: the handler runs as
/// a layer of the run (`role: interrupt_handler`), and the step goes on waiting with its own
/// budget: the handling (its 800 ms `post_delay_ms` alone is longer than the step's 600 ms
/// budget) is not counted, so the destination that shows later than the budget after the step's
/// input still confirms the step, after frames of the step's own wait that show no page of the
/// run.
///
/// The budget is spent on the Runtime clock, which the kernel reads (test plan E-3, §3.10): a
/// manual clock that every capture moves `N6_3_CAPTURE_MS` forward and every wait of the kernel
/// by its length, so what the step's own frames spend no longer depends on the runner's load.
/// The page stays dark for `N6_3_DARK_MS` of the Runtime clock from the handler's frame on, about
/// half the step's 600 ms budget (what the ten dark frames of the earlier frame-counted script
/// spent; a loaded runner once spent the whole 600 ms of wall-clock time on them, CI run
/// 38603013861). The page arrives after a time however often the run captures (coordinator
/// ruling C-45): the step's own wait looks at the dark page at its own cadence, which lengthens
/// while the frames stay unchanged (PERF-B1), and still sees it before `home`.
#[test]
fn n6_3_a_notice_during_a_wait_is_handled_and_the_wait_keeps_its_own_budget() {
    const N6_3_CAPTURE_MS: u64 = 20;
    const N6_3_DARK_MS: u64 = 300;
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let mut root = GameRoot::new(temp.path());
    root.features()
        .pack(
            CLOSE_NOTICE,
            "navigable_route",
            source_task(
                &[("notice", &["first_white"]), ("dim", &["first_black"])],
                "notice",
                "dim",
                &[("close", "notice", "dim")],
                Some(800),
                16,
            ),
        )
        .bundle()
        .pages()
        .interrupts(json!([interrupt(
            "notice",
            CLOSE_NOTICE,
            json!("resume"),
            1
        )]));
    // After the run's input the notice covers the page; after the handler's input the page is
    // dark (the handler's destination) from the handler's own frame on, through frames of the
    // step's own wait, until `N6_3_DARK_MS` of the Runtime clock have passed; then `home` shows.
    // Each capture moves the Runtime clock; the process clock is not read (test plan v2.2 §2.1
    // guard 3).
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let script_clock = Arc::clone(&clock);
    let dark_from_ms = std::sync::Mutex::new(None::<u64>);
    script(&state, move |_capture, inputs| {
        script_clock.advance(N6_3_CAPTURE_MS);
        match inputs {
            0 => frame(RED, None),
            1 => frame(RED, Some(Overlay::Notice)),
            _ => {
                let now_ms = script_clock.monotonic_ms();
                let first_ms = *dark_from_ms
                    .lock()
                    .expect("dark from")
                    .get_or_insert(now_ms);
                if now_ms - first_ms < N6_3_DARK_MS {
                    frame(BLACK, None)
                } else {
                    frame(BLUE, None)
                }
            }
        }
    });
    let host = start_with(
        config(&temp).with_runtime_clock(clock.clone()),
        &state,
        Some(&root),
    );
    let run = run(&host, &temp, "run", &away_to_home());
    host.close().expect("close runtime host");

    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(state.input_count.load(Ordering::Acquire), 2);
    let handled = run.handled();
    let [(page, handler, then, count, outcome)] = handled.as_slice() else {
        panic!("one handled interrupt: {handled:?}");
    };
    assert_eq!(page, "notice");
    assert_eq!(handler, CLOSE_NOTICE);
    assert_eq!(*then, TaskInterruptThen::Resume);
    assert_eq!(*count, 1);
    assert_eq!(outcome.code().as_str(), "contained_task_interrupt_handled");
    assert_eq!(outcome.category(), Category::Info);
    assert_eq!(text(outcome, "page_id"), Some("notice"));
    assert_eq!(integer(outcome, "count"), Some(1));
    let (admitted, completed, failed) = run.handler_layers();
    assert_eq!(admitted, 1);
    assert_eq!(completed, ["neutral/dim"]);
    assert!(failed.is_empty());
    // The step went on waiting after the handling: its own frames after the handled record show
    // no page of the run (the handler's dark destination) before the first one on `home`.
    let after_handling = run
        .facts()
        .into_iter()
        .skip_while(|fact| !matches!(fact, TaskSemanticFact::InterruptHandled { .. }))
        .filter_map(|fact| match fact {
            TaskSemanticFact::RecognitionCompleted { matched_page, .. } => {
                Some(matched_page.as_deref())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let waited = after_handling
        .iter()
        .take_while(|page| page.is_none())
        .count();
    assert!(waited >= 1, "{after_handling:?}");
    assert_eq!(
        after_handling.get(waited),
        Some(&Some("neutral/home")),
        "{after_handling:?}"
    );
}

/// N6-4: no page of the page-graph run matches (it would end with `contained_task_page_unknown`)
/// because a notice covers the screen: the notice is handled and the run goes on by its pages.
#[test]
fn n6_4_an_unknown_page_that_is_a_notice_is_handled_and_the_run_goes_on() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = notice_root(temp.path(), json!("resume"), 1);
    overlay_then_away_then_home(&state, 0, Overlay::Notice);
    let host = start(&temp, &state, Some(&root));
    let run = run(&host, &temp, "run", &away_to_home());
    host.close().expect("close runtime host");

    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(state.input_count.load(Ordering::Acquire), 2);
    assert_eq!(run.handled().len(), 1);
    assert_eq!(run.handler_layers().1, ["neutral/away"]);
}

/// N6-5: the entry's first check ends unmatched on a notice: the notice is handled on that
/// frame, the first check is made again and passes, and the run starts with no prerequisite or
/// recovery package.
#[test]
fn n6_5_an_entry_check_unmatched_on_a_notice_handles_it_and_checks_again() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = notice_root(temp.path(), json!("resume"), 1);
    overlay_then_away_then_home(&state, 0, Overlay::Notice);
    let host = start(&temp, &state, Some(&root));
    let run = run(&host, &temp, "run", &entry_away_to_home(false));
    host.close().expect("close runtime host");

    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(state.input_count.load(Ordering::Acquire), 2);
    assert_eq!(run.handled().len(), 1);
    let facts = run.facts();
    assert!(
        !facts.iter().any(|fact| matches!(
            fact,
            TaskSemanticFact::EntryRecoveryPackageAdmitted { role: None, .. }
        )),
        "no prerequisite or recovery package ran"
    );
    let recognitions = facts
        .iter()
        .filter_map(|fact| match fact {
            TaskSemanticFact::EntryRecognition { matched_page, .. } => Some(matched_page.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(!recognitions.is_empty());
    assert!(
        recognitions
            .iter()
            .all(|matched| matched.as_deref() == Some("neutral/away")),
        "{recognitions:?}"
    );
}

/// N6-6: a package that declares the interrupt page itself keeps it: its entry check ends
/// unmatched on the notice and nothing intercepts it (no handler, no input); the run ends as it
/// would without shared interrupt pages.
#[test]
fn n6_6_a_page_the_package_declares_itself_is_not_intercepted() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = notice_root(temp.path(), json!("resume"), 1);
    script(&state, |_, _| frame(RED, Some(Overlay::Notice)));
    let host = start(&temp, &state, Some(&root));
    let run = run(&host, &temp, "run", &entry_away_to_home(true));
    host.close().expect("close runtime host");

    assert_eq!(run.receipt.state(), RuntimeReceiptState::Failed);
    assert_eq!(
        run.failure().code().as_str(),
        "contained_task_home_recovery_binding_missing"
    );
    assert!(run.handled().is_empty());
    assert_eq!(run.handler_layers().0, 0);
    assert_eq!(state.input_count.load(Ordering::Acquire), 0);
}

/// #71 FLK-18: how long N6-7's client waits for the receipt of the run of seventeen handlings,
/// many times what the slowest runner took.
const N6_7_RECEIPT_WAIT: Duration = Duration::from_secs(300);

/// N6-7: a page seen once more than its `max_per_run` ends the run with
/// `contained_task_interrupt_limit_reached`, and so does the 17th handling of a run whatever
/// the pages; nothing is input after either. #71 FLK-18: the run of seventeen handlings runs on
/// a manual Runtime clock, so its time limits cannot come before its seventeenth handling.
#[test]
fn n6_7_handling_beyond_max_per_run_or_sixteen_in_a_run_ends_the_run() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = notice_root(temp.path(), json!("resume"), 1);
    recurring_overlay(&state, |_| Overlay::Notice);
    let host = start(&temp, &state, Some(&root));
    let per_page = run(&host, &temp, "per_page", &away_to_home());
    host.close().expect("close runtime host");

    assert_eq!(per_page.receipt.state(), RuntimeReceiptState::Failed);
    let failure = per_page.failure();
    assert_eq!(
        failure.code().as_str(),
        "contained_task_interrupt_limit_reached"
    );
    assert_eq!(failure.category(), Category::Error);
    assert_eq!(text(&failure, "page_id"), Some("notice"));
    assert_eq!(integer(&failure, "count"), Some(2));
    assert_eq!(integer(&failure, "limit_count"), Some(1));
    assert_eq!(per_page.handled().len(), 1);
    assert_eq!(state.input_count.load(Ordering::Acquire), 1);

    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let mut root = GameRoot::new(temp.path());
    root.features()
        .pack(
            CLOSE_NOTICE,
            "navigable_route",
            handler_task("notice", "first_white", TO_AWAY),
        )
        .pack(
            CLOSE_ALERT,
            "navigable_route",
            handler_task("alert", "third_white", TO_AWAY),
        )
        .pack(
            CLOSE_BANNER,
            "navigable_route",
            handler_task("banner", "second_white", TO_AWAY),
        )
        .bundle()
        .pages()
        .interrupts(json!([
            interrupt("notice", CLOSE_NOTICE, json!("resume"), 8),
            interrupt("alert", CLOSE_ALERT, json!("resume"), 8),
            interrupt("banner", CLOSE_BANNER, json!("resume"), 8)
        ]));
    recurring_overlay(&state, |inputs| match inputs % 3 {
        0 => Overlay::Notice,
        1 => Overlay::Alert,
        _ => Overlay::Banner,
    });
    // #71 FLK-18: the run's task timeout (8 s), its step's timeout and its response deadline
    // read the Runtime clock. On the system clock a slow runner spent the 8 s on the seventeen
    // handlings' real work (each a handler layer's run, its input and its records) before the
    // seventeenth came. On this manual clock only the kernel's own waits move it, and those the
    // script fixes, so the seventeenth handling comes at the same Runtime time on any machine;
    // the client's wait for the receipt, the one bound left in real time, is `N6_7_RECEIPT_WAIT`.
    let host = start_with(
        config(&temp).with_runtime_clock(Arc::new(ManualRuntimeClock::new(1_000, 0))),
        &state,
        Some(&root),
    );
    let path = temp.path().join("total.zip");
    fs::write(&path, away_to_home()).expect("write run package");
    let client = TestClient::connect(&host);
    client
        .stream
        .set_read_timeout(Some(N6_7_RECEIPT_WAIT))
        .expect("receipt wait");
    let total = run_on(client, &host, &path);
    host.close().expect("close runtime host");

    assert_eq!(total.receipt.state(), RuntimeReceiptState::Failed);
    let failure = total.failure();
    assert_eq!(
        failure.code().as_str(),
        "contained_task_interrupt_limit_reached"
    );
    assert_eq!(text(&failure, "page_id"), Some("alert"));
    assert_eq!(integer(&failure, "count"), Some(17));
    assert_eq!(integer(&failure, "limit_count"), Some(16));
    assert_eq!(total.handled().len(), 16);
    assert_eq!(state.input_count.load(Ordering::Acquire), 16);
}

// ---- Workflow #357 DB-2: a layer the run admits binds its tables at its admission.

/// M-357a v1.1 §2.4, K1: the run's own package reads no table, so its preparation passes; the
/// handler it admits on a shared interrupt page reads a table the game root holds broken, so the
/// run ends with the table's own code. The Runtime stays up, and the broken table is the run's
/// failure alone. The handler is an assembled package: its `package_id` ends in `.zip`, so its
/// path in the game root is read as one.
#[test]
fn db2_a_layer_package_with_a_broken_table_ends_the_run_that_admits_it() {
    const LAYER: &str = "neutral.test.layer.zip";
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let mut root = GameRoot::new(temp.path());
    root.features()
        .listed_only(LAYER)
        .bundle()
        .pages()
        .interrupts(json!([interrupt("notice", LAYER, json!("resume"), 1)]));
    fs::write(
        root.game.join(LAYER),
        super::gate_308_l4b::scan_select_package_with(
            super::gate_357_db2::table_policy("none_allowed", super::gate_357_db2::literal_pin()),
            true,
        ),
    )
    .expect("write the layer package");
    fs::create_dir_all(root.game.join("tables")).expect("tables directory");
    fs::write(root.game.join("tables/unit_scores.json"), b"[1.5]").expect("write the table");
    overlay_then_away_then_home(&state, 0, Overlay::Notice);
    state.physical_task_geometry.store(true, Ordering::Release);
    let host = RuntimeHost::start(
        config(&temp).with_standard_packs_root(Some(root.root.clone())),
        Arc::new(
            FakeProvider::one(ALIAS, instance_id(), Arc::clone(&state))
                .with_vision_provider(Arc::new(super::gate_308_l4b::CardNames)),
        ),
    )
    .expect("runtime host");

    let ended = run(&host, &temp, "layer", &away_to_home());
    assert_eq!(ended.receipt.state(), RuntimeReceiptState::Failed);
    let failure = ended.failure();
    assert_eq!(failure.code().as_str(), "standard_pack_table_invalid");
    assert_eq!(text(&failure, "game"), Some("neutral"));
    assert_eq!(text(&failure, "standard_pack_problem"), Some("malformed"));
    assert_eq!(state.input_count.load(Ordering::Acquire), 0);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close runtime host");
}

// ---- Workflow #411 B43: an interrupt page whose limit is an environment problem.

const ENVIRONMENT_LIMIT: &str = "contained_task_interrupt_environment_limit_reached";
const PACK_LOGIC_LIMIT: &str = "contained_task_interrupt_limit_reached";
/// The fixture catalog's one task (`contracts/scheduling/examples/catalog-a`).
pub(super) const B43_TASK: &str = "fixture.observe";

/// `notice_root` with `then: resume`, whose notice entry declares `limit_cause` when one is
/// given.
fn notice_root_with_cause(base: &Path, max_per_run: u8, limit_cause: Option<&str>) -> GameRoot {
    let mut entry = interrupt("notice", CLOSE_NOTICE, json!("resume"), max_per_run);
    if let Some(cause) = limit_cause {
        entry["limit_cause"] = json!(cause);
    }
    let mut root = GameRoot::new(base);
    root.features()
        .pack(
            CLOSE_NOTICE,
            "navigable_route",
            handler_task("notice", "first_white", TO_AWAY),
        )
        .bundle()
        .pages()
        .interrupts(json!([entry]));
    root
}

/// B43-1: a notice whose entry declares `limit_cause: "environment"`, seen once more than its
/// `max_per_run`, ends the run with `contained_task_interrupt_environment_limit_reached` (error,
/// class `budget_or_permission`, the same values) and nothing is input after it. Without the
/// member, or with `"pack_logic"`, the same run ends as before with
/// `contained_task_interrupt_limit_reached`. The new code is rerun only in every scope, while
/// the old one still accumulates outside `prepare`; both name the data files in their identity.
#[test]
fn b43_1_an_environment_limit_ends_the_run_with_its_own_code_and_without_it_as_before() {
    for (limit_cause, expected) in [
        (Some("environment"), ENVIRONMENT_LIMIT),
        (Some("pack_logic"), PACK_LOGIC_LIMIT),
        (None, PACK_LOGIC_LIMIT),
    ] {
        let state = Arc::new(FakeState::default());
        let temp = TempDir::new().expect("tempdir");
        let root = notice_root_with_cause(temp.path(), 1, limit_cause);
        recurring_overlay(&state, |_| Overlay::Notice);
        let host = start(&temp, &state, Some(&root));
        let run = run(&host, &temp, "run", &away_to_home());
        host.close().expect("close runtime host");

        assert_eq!(
            run.receipt.state(),
            RuntimeReceiptState::Failed,
            "{limit_cause:?}"
        );
        let failure = run.failure();
        assert_eq!(failure.code().as_str(), expected, "{limit_cause:?}");
        assert_eq!(failure.category(), Category::Error, "{limit_cause:?}");
        assert_eq!(text(&failure, "page_id"), Some("notice"), "{limit_cause:?}");
        assert_eq!(integer(&failure, "count"), Some(2), "{limit_cause:?}");
        assert_eq!(integer(&failure, "limit_count"), Some(1), "{limit_cause:?}");
        assert_eq!(run.handled().len(), 1, "{limit_cause:?}");
        assert_eq!(
            state.input_count.load(Ordering::Acquire),
            1,
            "{limit_cause:?}"
        );
    }

    let environment = HostCode::ContainedTaskInterruptEnvironmentLimitReached;
    assert_eq!(environment.as_str(), ENVIRONMENT_LIMIT);
    assert_eq!(environment.ladder_class(), LadderClass::BudgetOrPermission);
    assert_eq!(
        HostCode::ContainedTaskInterruptLimitReached.ladder_class(),
        LadderClass::PackLogicMismatch
    );
    let environment = CodeStr::from(environment.code());
    let pack_logic = CodeStr::from(HostCode::ContainedTaskInterruptLimitReached.code());
    assert!(navigation_failure_code(&environment) && navigation_failure_code(&pack_logic));
    for scope in ["prepare", "gate", "pre:0123abcd", "main"] {
        for restart_segment in [false, true] {
            assert!(
                !failure_accumulates(&environment, scope, restart_segment),
                "{scope} {restart_segment}"
            );
            assert_eq!(
                failure_accumulates(&pack_logic, scope, restart_segment),
                scope != "prepare",
                "{scope} {restart_segment}"
            );
        }
    }
}

/// The fixture catalog with the recommended `on_failure` of a page-graph task
/// (`contracts/policy-suspension.md`, "Catalog"): a failure that repeats its identity pauses
/// the pair.
pub(super) fn pausing_policy_sources() -> CatalogSources {
    let mut sources = policy_sources(1);
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("policy tasks");
    tasks["tasks"][0]["on_failure"] = json!({
        "action": "pause",
        "retry_limit": 1,
        "retry_backoff_ms": 0,
        "escalation_threshold": 2
    });
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("policy task bytes");
    sources
}

/// The Runtime clock's time now.
pub(super) fn clock_now(clock: &ManualRuntimeClock) -> u64 {
    clock.sample().expect("sample the runtime clock").unix_ms
}

/// Evaluates at `at` (or at the Runtime clock's time when that is later; the clock moved there
/// first), admits the task's dispatch and runs it as a scheduled run that fails without
/// poisoning the Runtime (as `gate_390_exec3` does).
pub(super) fn b43_failed_scheduled_run(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    request: &ContainedTaskRequest,
    at: u64,
    seed: u64,
) -> (Box<PolicyRunContext>, RuntimeHostError) {
    let at = at.max(clock_now(clock));
    advance_manual_clock_to(clock, at);
    // Admission refuses a stale capacity sample (contracts/capacity-admission.md); a jump of
    // the Runtime clock leaves the monitor's last one stale, so one is taken at the new time.
    host.capacity_sampler_for_test().expect("capacity owner")()
        .expect("capacity sample at the admission time");
    let (_, intent, reasons) =
        evaluated_policy_dispatch_at(host, PolicyTrigger::FactsChanged, at, seed);
    assert_eq!(intent.task_id, B43_TASK);
    record_policy_approval(host, &intent);
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_scheduled_policy_dispatch(&intent, &reasons, &policy_context(host, &intent), request)
        .expect("policy admission")
    else {
        panic!("expected one policy run context")
    };
    let error = host
        .run_scheduled_contained_task(&context, request)
        .expect_err("the scheduled run fails");
    assert!(!error.is_fatal(), "{error:?}");
    (context, error)
}

/// The failure the policy execution record of `run_id` settled.
pub(super) fn b43_recorded_failure(
    host: &RuntimeHost,
    run_id: RunId,
) -> actingcommand_contract::PolicyFailureRecord {
    let mut client = TestClient::connect(host);
    let events = projected_events(
        &mut client,
        EventQuery {
            run_id: Some(run_id),
            ..EventQuery::default()
        },
    );
    drop(client);
    events
        .iter()
        .find_map(|event| match &event.payload {
            ProjectionPayload::Full(payload) => match payload.as_ref() {
                EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload)) => {
                    match payload.policy_result() {
                        PolicyExecutionOutcome::Failed { failure } => Some(failure.clone()),
                        PolicyExecutionOutcome::Succeeded { .. }
                        | PolicyExecutionOutcome::Stopped { .. } => None,
                    }
                }
                _ => None,
            },
            _ => None,
        })
        .expect("the failed execution record")
}

/// R22's rerun time: the retry backoff and the activity's sampled interval after the admission
/// of `context` have both passed.
pub(super) fn b43_rerun_time(
    failure: &actingcommand_contract::PolicyFailureRecord,
    context: &PolicyRunContext,
) -> u64 {
    failure
        .retry_at_unix_ms
        .expect("a failure scheduled for a retry has its retry time")
        .max(context.admission().activity.next_eligible_unix_ms)
}

/// A settled `limit_cause: environment` failure: rerun only (its identity's frame segment is
/// the decision's, so no later failure repeats it), still naming the data files, and scheduled
/// for a retry with no count carried over.
fn assert_rerun_only(failure: &actingcommand_contract::PolicyFailureRecord, case: &str) {
    assert_eq!(
        actingcommand_contract::scheduled_failure_code_str(&failure.outcome).as_str(),
        ENVIRONMENT_LIMIT,
        "{case}"
    );
    let identity = failure
        .failure_identity
        .as_deref()
        .and_then(FailureIdentity::parse)
        .unwrap_or_else(|| {
            panic!(
                "{case}: a format v2 failure identity: {:?}",
                failure.failure_identity
            )
        });
    assert_eq!(identity.base, ENVIRONMENT_LIMIT, "{case}");
    assert!(!identity.accumulates(), "{case}: rerun only: {identity:?}");
    assert!(
        identity
            .layers
            .iter()
            .any(|layer| matches!(layer, IdentityLayer::StandardPackRoot(_))),
        "{case}: the identity names the data files: {identity:?}"
    );
    assert_eq!(failure.consecutive_same_error, 1, "{case}");
    assert_eq!(
        failure.disposition,
        PolicyFailureDisposition::RetryScheduled,
        "{case}"
    );
}

/// B43-2: under the recommended catalog value, which pauses a pair whose failure repeats, a
/// scheduled run that ends with `contained_task_interrupt_environment_limit_reached` is rerun
/// at once (R22) and fails the same way again without pausing its pair: each failure is
/// scheduled for a retry, and the next evaluation reruns the pair with
/// `failure_retry_immediate` and no `policy_task_paused` (#503 PACE, register §1.545: after the
/// second failure in a row, the evaluation once its wait has passed).
#[test]
fn b43_2_a_scheduled_environment_limit_is_rerun_at_once_and_never_pauses_its_pair() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = notice_root_with_cause(temp.path(), 1, Some("environment"));
    recurring_overlay(&state, |_| Overlay::Notice);
    let package = away_to_home();
    let package_path = temp.path().join("scheduled.zip");
    fs::write(&package_path, &package).expect("write the scheduled package");
    let request = ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
        .expect("scheduled request");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    state.physical_task_geometry.store(true, Ordering::Release);
    let host = RuntimeHost::start(
        config(&temp)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(procedure_manifest_with_primary(
                &package,
                vec!["after_observation".to_owned()],
            ))
            .with_standard_packs_root(Some(root.root.clone())),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    host.activate_policy_catalog(&pausing_policy_sources())
        .expect("activate policy catalog");

    let (first_context, first_error) =
        b43_failed_scheduled_run(&host, &clock, &request, POLICY_NOW_UNIX_MS, 7);
    assert_eq!(first_error.code(), ENVIRONMENT_LIMIT);
    let first = b43_recorded_failure(&host, first_context.run_id());
    assert_rerun_only(&first, "first");

    // The immediate rerun meets the page again: the same failure, a new identity, no pause.
    let (second_context, second_error) = b43_failed_scheduled_run(
        &host,
        &clock,
        &request,
        b43_rerun_time(&first, &first_context),
        8,
    );
    assert_eq!(second_error.code(), ENVIRONMENT_LIMIT);
    let second = b43_recorded_failure(&host, second_context.run_id());
    assert_rerun_only(&second, "second");
    assert_ne!(
        second.failure_identity, first.failure_identity,
        "a repeat never carries the first identity"
    );

    // The pair is rerun again, at once and not paused. #503 PACE (register §1.545): a second
    // failure in a row first waits `scheduling.unavailable_probe`'s first interval (shipped, one
    // minute) from its settlement; at that wait's end the rerun is the immediate rerun still.
    let at = b43_rerun_time(&second, &second_context).max(clock_now(&clock) + 60_000);
    advance_manual_clock_to(&clock, at);
    let cycle = host
        .evaluate_policy_cycle_with_test_inputs(
            &policy_facts(),
            &policy_resources(),
            EvaluationTime {
                unix_ms: at,
                monotonic_ms: at,
            },
            9,
            PolicyTrigger::FactsChanged,
        )
        .expect("evaluate the policy");
    host.close().expect("close runtime host");
    let evaluation = cycle.evaluation.expect("an evaluation");
    let paused = evaluation
        .decisions
        .iter()
        .filter(|decision| {
            decision.task_id == B43_TASK
                && decision.instance_id.as_deref() == Some(POLICY_INSTANCE_ALIAS)
        })
        .flat_map(|decision| decision.reasons.iter())
        .any(|reason| reason.outcome.code().as_str() == "policy_task_paused");
    assert!(!paused, "no pause keeps the pair: {evaluation:#?}");
    let rerun = evaluation
        .dispatch_intents
        .iter()
        .find(|intent| intent.task_id == B43_TASK && intent.instance_id == POLICY_INSTANCE_ALIAS)
        .unwrap_or_else(|| panic!("the pair is rerun: {evaluation:#?}"));
    let chain = evaluation
        .reason_chains
        .iter()
        .find(|chain| chain.id == rerun.reason_chain_id)
        .expect("the rerun's reason chain");
    assert!(
        chain.reasons.iter().any(|reason| {
            reason
                .outcome
                .is(actingcommand_policy::PolicyCode::FailureRetryImmediate)
        }),
        "the rerun is the immediate rerun: {chain:#?}"
    );
}

/// N6-8: one frame matches two interrupt pages: an `interrupt_ambiguous` record, nothing is
/// handled, and the run goes on as it would.
#[test]
fn n6_8_two_interrupt_pages_on_one_frame_are_recorded_and_none_is_handled() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let mut root = GameRoot::new(temp.path());
    root.features()
        .pack(
            CLOSE_NOTICE,
            "navigable_route",
            handler_task("notice", "first_white", TO_AWAY),
        )
        .pack(
            CLOSE_ALERT,
            "navigable_route",
            handler_task("alert", "third_white", TO_AWAY),
        )
        .bundle()
        .pages()
        .interrupts(json!([
            interrupt("notice", CLOSE_NOTICE, json!("resume"), 1),
            interrupt("alert", CLOSE_ALERT, json!("resume"), 1)
        ]));
    script(&state, |capture, inputs| match (capture, inputs) {
        (1, _) => vec![(0, WHITE), (2, WHITE)],
        (_, 0) => frame(RED, None),
        _ => frame(BLUE, None),
    });
    let host = start(&temp, &state, Some(&root));
    let run = run(&host, &temp, "run", &away_to_home());
    host.close().expect("close runtime host");

    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(state.input_count.load(Ordering::Acquire), 1);
    assert!(run.handled().is_empty());
    let ambiguous = run
        .facts()
        .into_iter()
        .filter_map(|fact| match fact {
            TaskSemanticFact::InterruptAmbiguous { page_ids, outcome } => {
                Some((page_ids.clone(), outcome.clone()))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let [(page_ids, outcome)] = ambiguous.as_slice() else {
        panic!("one ambiguous frame: {ambiguous:?}");
    };
    assert_eq!(page_ids, &["notice", "alert"]);
    assert_eq!(
        outcome.code().as_str(),
        "contained_task_interrupt_ambiguous"
    );
    assert_eq!(outcome.category(), Category::Warning);
    assert_eq!(strings(outcome, "page_ids"), ["notice", "alert"]);
}

// ---- Workflow #463 U1, fix round 3 (`rd-1114/brief-1715-fix3.md`, item 5; contracts/linear-steps.md,
// "A screen the package never recorded"): the recognise-only entry of the shared interrupt pages.

/// The arrival budget of the step of [`write_linear_away_to_home`].
pub(super) const U1_ARRIVAL_MS: u64 = 100;
const U1_CONFIRMATION_FAILED: &str =
    actingcommand_execution_kernel::ExecutionKernelCode::PageConfirmationFailed.as_str();

/// A `linear_steps` source package at `directory`: one tap `go` from `away` to `home`, expected
/// within `U1_ARRIVAL_MS`, with no retry, so that a failed arrival is followed by the step's
/// closing decision, which waits the step timeout of 600 ms and never inputs.
pub(super) fn write_linear_away_to_home(directory: &Path) {
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.test.linear",
        "execution_mode": "linear_steps",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": 16, "height": 9},
        "entry_task_id": "task",
        "capture_interval_ms": 10,
        "step_timeout_ms": 600,
        "timeout_ms": 8000,
        "max_steps": 1
    });
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "locale": "en-US",
        "goal": "neutral interrupt fixture",
        "coordinate_space": {"width": 16, "height": 9},
        "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
        "color_probes": [probe("first_red"), probe("first_blue"), probe("second_green")],
        "page_rules": {
            "away": {"required": ["first_red"]},
            "home": {"required": ["first_blue", "second_green"]}
        },
        "entry_page": "away",
        "target_page": "home",
        "max_steps": 1,
        "operations": [{
            "id": "go",
            "from": "away",
            "to": "home",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true,
            "expect_after": {"page_id": "home", "timeout_ms": U1_ARRIVAL_MS}
        }]
    });
    for (path, value) in [
        ("control.json", control),
        (
            "resources/operations/resources.json",
            json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
        ),
        ("resources/operations/task/task.json", task),
    ] {
        let path = directory.join(path);
        fs::create_dir_all(path.parent().expect("package file parent")).expect("package dir");
        fs::write(
            path,
            serde_json::to_vec_pretty(&value).expect("package JSON"),
        )
        .expect("write package file");
    }
}

/// The interrupt pages `notice` and `alert`, each with its handler (to `away`).
fn notice_and_alert_root(base: &Path) -> GameRoot {
    let mut root = GameRoot::new(base);
    root.features()
        .pack(
            CLOSE_NOTICE,
            "navigable_route",
            handler_task("notice", "first_white", TO_AWAY),
        )
        .pack(
            CLOSE_ALERT,
            "navigable_route",
            handler_task("alert", "third_white", TO_AWAY),
        )
        .bundle()
        .pages()
        .interrupts(json!([
            interrupt("notice", CLOSE_NOTICE, json!("resume"), 1),
            interrupt("alert", CLOSE_ALERT, json!("resume"), 1)
        ]));
    root
}

/// The `InterruptAmbiguous` records of `run`, by their pages.
fn ambiguous_pages(run: &Run) -> Vec<Vec<String>> {
    run.facts()
        .into_iter()
        .filter_map(|fact| match fact {
            TaskSemanticFact::InterruptAmbiguous { page_ids, .. } => Some(page_ids.clone()),
            _ => None,
        })
        .collect()
}

/// Fix round 3, item 5: a frame on which the run's shared interrupt pages are shown (the notice
/// alone, or the notice and the alert at once), asked through the recognise-only entry, is answered
/// as shown, and that call presses, counts and records nothing. After the tap of the linear step
/// above, the first pixel is black (no page of the run or of the feature package) until the
/// arrival's 100 ms on the Runtime clock have passed, then the frame shows the interrupt pages: the
/// arrival's frames and the closing decision's first frame are black, its next frame shows them.
/// The closing decision ends on that frame with nothing classified: the run fails
/// `page_confirmation_failed` after its one tap, and the frame was taken once (an answer `not shown`
/// would have the decision observe it to its bound); no handler ran, nothing was handled or counted
/// (no `InterruptHandled`) and no `InterruptAmbiguous` was recorded. The same frame offered through
/// the usual entry is handled as before: the notice alone, shown before the tap, is handled once (its
/// handler's tap the run's first input, then the step's tap) and the run succeeds; the notice and
/// the alert, shown on the arrival's first frame, record one `InterruptAmbiguous` naming both,
/// nothing is handled or pressed, and the run succeeds on `home` after it.
#[test]
fn u1_the_recognise_only_entry_answers_shown_and_presses_counts_and_records_nothing() {
    let notice = frame(RED, Some(Overlay::Notice));
    let notice_and_alert = vec![(0, WHITE), (2, WHITE)];
    for (case, popup) in [
        ("the notice", notice),
        ("the notice and the alert", notice_and_alert.clone()),
    ] {
        let state = Arc::new(FakeState::default());
        let temp = TempDir::new().expect("tempdir");
        let root = notice_and_alert_root(temp.path());
        let package = temp.path().join("linear");
        write_linear_away_to_home(&package);
        let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
        let script_clock = Arc::clone(&clock);
        let shown = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let shown_frames = Arc::clone(&shown);
        let tapped_at = std::sync::Mutex::new(None::<u64>);
        script(&state, move |_capture, inputs| {
            if inputs == 0 {
                return frame(RED, None);
            }
            let now_ms = script_clock.monotonic_ms();
            let tapped_ms = *tapped_at
                .lock()
                .expect("the tap's time")
                .get_or_insert(now_ms);
            if now_ms - tapped_ms <= U1_ARRIVAL_MS {
                frame(BLACK, None)
            } else {
                shown_frames.fetch_add(1, Ordering::AcqRel);
                popup.clone()
            }
        });
        let host = start_with(
            config(&temp).with_runtime_clock(clock.clone()),
            &state,
            Some(&root),
        );
        let run = run_at(&host, &package);
        host.close().expect("close runtime host");

        assert_eq!(
            run.receipt.state(),
            RuntimeReceiptState::Failed,
            "{case}: {:?}",
            run.receipt
        );
        assert_eq!(
            run.failure().code().as_str(),
            U1_CONFIRMATION_FAILED,
            "{case}"
        );
        assert_eq!(
            state.input_count.load(Ordering::Acquire),
            1,
            "{case}: nothing pressed"
        );
        assert_eq!(
            shown.load(Ordering::Acquire),
            1,
            "{case}: answered as shown on the first frame that shows it"
        );
        assert!(
            run.handled().is_empty(),
            "{case}: nothing handled or counted"
        );
        assert_eq!(run.handler_layers().0, 0, "{case}: no handler ran");
        assert!(ambiguous_pages(&run).is_empty(), "{case}: nothing recorded");
    }

    // The usual entry, the notice alone before the tap: handled once.
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = notice_and_alert_root(temp.path());
    let package = temp.path().join("linear");
    write_linear_away_to_home(&package);
    overlay_then_away_then_home(&state, 0, Overlay::Notice);
    let host = start_with(
        config(&temp).with_runtime_clock(Arc::new(ManualRuntimeClock::new(1_000, 0))),
        &state,
        Some(&root),
    );
    let run = run_at(&host, &package);
    host.close().expect("close runtime host");
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(state.input_count.load(Ordering::Acquire), 2);
    let handled = run.handled();
    let [(page, handler, _, count, _)] = handled.as_slice() else {
        panic!("one handled interrupt: {handled:?}");
    };
    assert_eq!(page, "notice");
    assert_eq!(handler, CLOSE_NOTICE);
    assert_eq!(*count, 1);
    assert!(ambiguous_pages(&run).is_empty());

    // The usual entry, the notice and the alert on the arrival's first frame: recorded, none
    // handled.
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = notice_and_alert_root(temp.path());
    let package = temp.path().join("linear");
    write_linear_away_to_home(&package);
    let first_after_tap = std::sync::Mutex::new(None::<usize>);
    script(&state, move |capture, inputs| {
        if inputs == 0 {
            return frame(RED, None);
        }
        let first = *first_after_tap
            .lock()
            .expect("the first frame after the tap")
            .get_or_insert(capture);
        if capture == first {
            notice_and_alert.clone()
        } else {
            frame(BLUE, None)
        }
    });
    let host = start_with(
        config(&temp).with_runtime_clock(Arc::new(ManualRuntimeClock::new(1_000, 0))),
        &state,
        Some(&root),
    );
    let run = run_at(&host, &package);
    host.close().expect("close runtime host");
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(state.input_count.load(Ordering::Acquire), 1);
    assert!(run.handled().is_empty());
    assert_eq!(
        ambiguous_pages(&run),
        [vec!["notice".to_owned(), "alert".to_owned()]]
    );
}

/// N6-9: `then: end_run`: after its handler the run ends with
/// `contained_task_interrupt_escalated`; a direct run starts no recovery ladder (the default
/// ladder trigger of a routine run is D1c's).
#[test]
fn n6_9_end_run_ends_the_run_escalated_after_its_handler() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = notice_root(temp.path(), json!("end_run"), 1);
    overlay_then_away_then_home(&state, 0, Overlay::Notice);
    let host = start(&temp, &state, Some(&root));
    let run = run(&host, &temp, "run", &away_to_home());
    let ladders = host
        .query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::RuntimeLifecycleObserved),
            ..EventQuery::default()
        })
        .expect("lifecycle events")
        .iter()
        .filter(|event| {
            matches!(
                event.payload(),
                EventPayload::Runtime(RuntimePayload::LifecycleObserved(value))
                    if matches!(value.phase(), RuntimeLifecyclePhase::RecoveryLadderStarted { .. })
            )
        })
        .count();
    host.close().expect("close runtime host");

    assert_eq!(run.receipt.state(), RuntimeReceiptState::Failed);
    let failure = run.failure();
    assert_eq!(
        failure.code().as_str(),
        "contained_task_interrupt_escalated"
    );
    assert_eq!(failure.category(), Category::Error);
    assert_eq!(text(&failure, "page_id"), Some("notice"));
    let handled = run.handled();
    let [(_, _, then, 1, _)] = handled.as_slice() else {
        panic!("one handled interrupt: {handled:?}");
    };
    assert_eq!(*then, TaskInterruptThen::EndRun);
    assert_eq!(state.input_count.load(Ordering::Acquire), 1);
    assert_eq!(ladders, 0, "a direct run starts no ladder");
}

/// N6-9, the ladder half NAV-6 left to Workflow #387 D1c (coordinator ruling 2): a scheduled
/// run that ends `end_run` ends with `contained_task_interrupt_escalated`, class
/// `pack_logic_mismatch`, so its failed lease end starts the ladder by the default trigger item
/// `pack_logic` (M387 §3.3, §7.1; M373 §9.4).
#[test]
fn n6_9_a_scheduled_run_that_ends_end_run_starts_the_ladder_by_pack_logic() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = notice_root(temp.path(), json!("end_run"), 1);
    let (host_config, request) =
        super::instance_workers::ladder_setup_with_package(temp.path(), &away_to_home());
    overlay_then_away_then_home(&state, 0, Overlay::Notice);
    state.physical_task_geometry.store(true, Ordering::Release);
    let host = RuntimeHost::start(
        host_config.with_standard_packs_root(Some(root.root.clone())),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    let context = super::instance_workers::admit_ladder_run(&host, &request);
    let error = host
        .run_scheduled_contained_task(&context, &request)
        .expect_err("the scheduled run fails");
    assert!(!error.is_fatal(), "{}", error.code());
    super::instance_workers::wait_for_ladder_end(&host, POLICY_INSTANCE_ALIAS);
    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events");
    let triggers = super::instance_workers::phases(&events)
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryLadderStarted { trigger, .. } => Some(trigger),
            _ => None,
        })
        .collect::<Vec<_>>();
    host.close().expect("close runtime host");
    let [trigger] = triggers.as_slice() else {
        panic!("one ladder: {triggers:?}");
    };
    assert_eq!(
        trigger.stage,
        actingcommand_contract::RecoveryTriggerStage::Task
    );
    assert!(trigger.run_id.is_some(), "the failed run's ladder");
    assert_eq!(
        trigger.failure_code.as_str(),
        "contained_task_interrupt_escalated"
    );
    assert_eq!(trigger.rule.as_deref(), Some("pack_logic"));
    assert_eq!(
        trigger.matched,
        Some(actingcommand_contract::RecoveryTriggerMatch::Class {
            ladder_class: actingcommand_contract::outcome::LadderClass::PackLogicMismatch
        })
    );
}

/// N6-10: `then: {run}`: after the handler the named package runs as a layer too, and then the
/// run checks its page again.
#[test]
fn n6_10_then_run_runs_its_package_after_the_handler_and_resumes() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let mut root = GameRoot::new(temp.path());
    root.features()
        .pack(
            CLOSE_NOTICE,
            "navigable_route",
            handler_task("notice", "first_white", TO_AWAY),
        )
        .pack(
            CLEANUP,
            "navigable_route",
            source_task(
                &[
                    ("away", &["first_red"]),
                    ("home", &["first_blue", "second_green"]),
                ],
                "away",
                "home",
                &[("tidy", "away", "home")],
                None,
                16,
            ),
        )
        .bundle()
        .pages()
        .interrupts(json!([interrupt(
            "notice",
            CLOSE_NOTICE,
            json!({"run": [CLEANUP]}),
            1
        )]));
    overlay_then_away_then_home(&state, 0, Overlay::Notice);
    let host = start(&temp, &state, Some(&root));
    let run = run(&host, &temp, "run", &away_to_home());
    host.close().expect("close runtime host");

    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(state.input_count.load(Ordering::Acquire), 2);
    let handled = run.handled();
    let [(_, _, then, 1, _)] = handled.as_slice() else {
        panic!("one handled interrupt: {handled:?}");
    };
    assert_eq!(*then, TaskInterruptThen::Run(CLEANUP.to_owned()));
    let (admitted, completed, _) = run.handler_layers();
    assert_eq!(admitted, 2);
    assert_eq!(completed, ["neutral/away", "neutral/home"]);
}

/// N6-11 (M-373 §6.2 item 3, §6.3): a handler that fails ends the run with its own code,
/// recorded as the layer's `EntryRecoveryFailed` with `role: interrupt_handler`. The notice
/// never leaves: the handler's one step (`retryable: false`) sees its own page `notice` again
/// instead of its destination, which is the handler's `contained_task_step_unconfirmed`. The run
/// itself never started a step: without the notice it would have ended on its unknown page
/// (`contained_task_page_unknown`), and its only input is the handler's.
#[test]
fn n6_11_a_failed_handler_ends_the_run_with_its_own_code() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = notice_root(temp.path(), json!("resume"), 1);
    script(&state, |_, _| frame(RED, Some(Overlay::Notice)));
    let host = start(&temp, &state, Some(&root));
    let run = run(&host, &temp, "run", &away_to_home());
    host.close().expect("close runtime host");

    assert_eq!(run.receipt.state(), RuntimeReceiptState::Failed);
    let (admitted, completed, failed) = run.handler_layers();
    assert_eq!(admitted, 1);
    assert!(completed.is_empty());
    let [handler_failure] = failed.as_slice() else {
        panic!("one failed handler layer: {failed:?}");
    };
    assert_eq!(
        handler_failure.code().as_str(),
        "contained_task_step_unconfirmed"
    );
    assert_eq!(
        run.failure().code(),
        handler_failure.code(),
        "the run ends with the handler's own code"
    );
    assert_eq!(state.input_count.load(Ordering::Acquire), 1);
    assert!(run.handled().is_empty());
}

/// How an N6-12 case lays out the handler `close_notice` in the game root.
type ArrangeHandler = Box<dyn Fn(&mut GameRoot)>;

/// N6-12: a handler that cannot be admitted, is not eligible as a layer of the run, or whose
/// entry does not hold its page ends the run with `contained_task_navigation_package_invalid`
/// (`navigation_role: handler`) before any input.
#[test]
fn n6_12_a_handler_unfit_for_its_part_ends_the_run_before_any_input() {
    let cases: [(&str, ArrangeHandler, &str); 4] = [
        (
            "listed, not installed",
            Box::new(|root: &mut GameRoot| {
                root.listed_only(CLOSE_NOTICE);
            }),
            "admission_failed",
        ),
        (
            "recognize only",
            Box::new(|root: &mut GameRoot| {
                root.pack(
                    CLOSE_NOTICE,
                    "recognize_only",
                    handler_task("notice", "first_white", TO_AWAY),
                );
            }),
            "role_ineligible",
        ),
        (
            "another resolution",
            Box::new(|root: &mut GameRoot| {
                root.pack(
                    CLOSE_NOTICE,
                    "navigable_route",
                    source_task(
                        &[("notice", &["first_white"]), TO_AWAY],
                        "notice",
                        "away",
                        &[("close", "notice", "away")],
                        None,
                        32,
                    ),
                );
            }),
            "identity_mismatch",
        ),
        (
            "an entry without the page",
            Box::new(|root: &mut GameRoot| {
                root.pack(
                    CLOSE_NOTICE,
                    "navigable_route",
                    source_task(
                        &[("notice", &["first_white"]), TO_AWAY],
                        "away",
                        "away",
                        &[("close", "notice", "away")],
                        None,
                        16,
                    ),
                );
            }),
            "entry_mismatch",
        ),
    ];
    for (case, handler, problem) in cases {
        let state = Arc::new(FakeState::default());
        let temp = TempDir::new().expect("tempdir");
        let mut root = GameRoot::new(temp.path());
        root.features();
        handler(&mut root);
        root.bundle().pages().interrupts(json!([interrupt(
            "notice",
            CLOSE_NOTICE,
            json!("resume"),
            1
        )]));
        script(&state, |_, _| frame(RED, Some(Overlay::Notice)));
        // Handler validation should not depend on wall time spent closing the host.
        let host = start_with(
            config(&temp).with_runtime_clock(Arc::new(ManualRuntimeClock::new(1_000, 0))),
            &state,
            Some(&root),
        );
        let run = run(&host, &temp, "run", &away_to_home());
        host.close().expect("close runtime host");

        assert_eq!(run.receipt.state(), RuntimeReceiptState::Failed, "{case}");
        let failure = run.failure();
        assert_eq!(
            failure.code().as_str(),
            "contained_task_navigation_package_invalid",
            "{case}"
        );
        assert_eq!(failure.category(), Category::Error, "{case}");
        assert_eq!(text(&failure, "package_id"), Some(CLOSE_NOTICE), "{case}");
        assert_eq!(text(&failure, "navigation_role"), Some("handler"), "{case}");
        assert_eq!(
            text(&failure, "navigation_problem"),
            Some(problem),
            "{case}"
        );
        assert_eq!(
            failure.causes().is_empty(),
            problem != "admission_failed",
            "{case}: the loader's refusal is the cause of an admission failure"
        );
        assert_eq!(state.input_count.load(Ordering::Acquire), 0, "{case}");
        assert!(run.handled().is_empty(), "{case}");
    }
}

// ---- N6-13: without `interrupts.json` nothing changes.

/// A run's records as they compare across two hosts: each record's type and severity, and each
/// task fact in full but for what differs between any two runs (the response deadline instant,
/// the timing observations and the geometry's frame).
pub(super) fn comparable(run: &Run) -> Vec<String> {
    run.events
        .iter()
        .map(|event| {
            let fact = match event.payload() {
                EventPayload::Task(TaskPayload::Semantic(payload)) => {
                    let mut fact = serde_json::to_value(payload.fact()).expect("fact JSON");
                    if let Some(fact) = fact.as_object_mut() {
                        fact.remove("response_deadline_monotonic_ms");
                        fact.remove("task_timing");
                        if fact.get("kind") == Some(&json!("geometry_observed")) {
                            fact.remove("observation");
                        }
                    }
                    fact
                }
                _ => Value::Null,
            };
            format!("{:?} {:?} {fact}", event.event_type(), event.severity())
        })
        .collect()
}

/// N6-13: a game root without `interrupts.json` (its `bundle.json` and `pages.json` there) leaves
/// a run's records exactly as without a root: a run that passes an unknown frame and succeeds,
/// and a run that fails on a capture.
#[test]
fn n6_13_without_interrupts_a_run_records_what_it_records_without_a_root() {
    let scenario = |root: bool, failing: bool| {
        let state = Arc::new(FakeState::default());
        let temp = TempDir::new().expect("tempdir");
        let game_root = root.then(|| {
            let mut game_root = GameRoot::new(temp.path());
            game_root
                .features()
                .pack(
                    CLOSE_NOTICE,
                    "navigable_route",
                    handler_task("notice", "first_white", TO_AWAY),
                )
                .bundle()
                .pages();
            game_root
        });
        script(&state, |capture, inputs| match (capture, inputs) {
            (1, _) => frame(RED, Some(Overlay::Notice)),
            (_, 0) => frame(RED, None),
            _ => frame(BLUE, None),
        });
        if failing {
            state.fail_capture_on.store(3, Ordering::Release);
            state
                .transient_capture_failure
                .store(true, Ordering::Release);
        }
        let host = start(&temp, &state, game_root.as_ref());
        let run = run(&host, &temp, "run", &away_to_home());
        host.close().expect("close runtime host");
        (comparable(&run), run.succeeded())
    };
    for failing in [false, true] {
        let (without, succeeded) = scenario(false, failing);
        assert_eq!(succeeded, !failing);
        let (with, _) = scenario(true, failing);
        assert_eq!(with, without, "failing: {failing}");
    }
}

// ---- N6-15: the root is read for every run.

/// N6-15: replacing `interrupts.json` (and `bundle.json`, with a new handler) in place is used
/// by the next run, with no restart; the changed registry is recorded as
/// `standard_pack_registered` with the package it gained.
#[test]
fn n6_15_root_files_replaced_in_place_take_effect_at_the_next_run() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let mut root = notice_root(temp.path(), json!("resume"), 1);
    overlay_then_away_then_home(&state, 0, Overlay::Notice);
    let host = start(&temp, &state, Some(&root));
    let first = run(&host, &temp, "first", &away_to_home());
    assert!(first.succeeded(), "{:?}", first.receipt);
    assert_eq!(
        first
            .handled()
            .iter()
            .map(|(page, handler, ..)| (page.as_str(), handler.as_str()))
            .collect::<Vec<_>>(),
        [("notice", CLOSE_NOTICE)]
    );

    root.pack(
        CLOSE_ALERT,
        "navigable_route",
        handler_task("alert", "third_white", TO_AWAY),
    )
    .bundle()
    .interrupts(json!([interrupt("alert", CLOSE_ALERT, json!("resume"), 1)]));
    overlay_then_away_then_home(&state, 2, Overlay::Alert);
    let second = run(&host, &temp, "second", &away_to_home());
    let reads = standard_pack_reads(&host);
    host.close().expect("close runtime host");

    assert!(second.succeeded(), "{:?}", second.receipt);
    assert_eq!(
        second
            .handled()
            .iter()
            .map(|(page, handler, ..)| (page.as_str(), handler.as_str()))
            .collect::<Vec<_>>(),
        [("alert", CLOSE_ALERT)]
    );
    let [startup, changed] = reads.as_slice() else {
        panic!("the startup record and the change: {reads:?}");
    };
    assert_eq!(startup.code().as_str(), "standard_pack_registered");
    assert_eq!(changed.code().as_str(), "standard_pack_registered");
    assert_eq!(integer(changed, "count"), Some(3));
    assert_eq!(strings(changed, "added_package_ids"), [CLOSE_ALERT]);
    assert!(changed.value("removed_package_ids").is_none());
}

// ---- UPD-1 (design-upd1 §2, §3.3, §5; register §1.215): the game's update dialog.

const UPDATE_REQUIRED: &str = "contained_task_application_update_required";
const UPDATE_PENDING: &str = "application_update_pending";
const UPDATE_KEY: &str = "health.application.update_required";

/// The shared interrupt page `page` (handled by `handler`) as the update dialog: `then: end_run`
/// and `result: application_update_required`.
fn update_entry(page: &str, handler: &str) -> Value {
    let mut entry = interrupt(page, handler, json!("end_run"), 1);
    entry["result"] = json!("application_update_required");
    entry
}

/// A game root whose `notice` is the update dialog (Workflow #490 ENTRY-A's gate file too).
pub(super) fn update_root(base: &Path) -> GameRoot {
    let mut root = GameRoot::new(base);
    root.features()
        .pack(
            CLOSE_NOTICE,
            "navigable_route",
            handler_task("notice", "first_white", TO_AWAY),
        )
        .bundle()
        .pages()
        .interrupts(json!([update_entry("notice", CLOSE_NOTICE)]));
    root
}

/// Every publication of `health.application.update_required` for `alias`, in ledger order: its
/// event's sequence, its value and its `source_snapshot_id`.
fn update_publications(events: &[PersistedEvent], alias: &str) -> Vec<(u64, bool, String)> {
    let scope = FactScope::Instance {
        instance_id: alias.to_owned(),
    };
    events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Fact(actingcommand_contract::FactPayload::Published(payload)) => {
                Some((event.sequence(), payload.record()))
            }
            _ => None,
        })
        .filter(|(_, record)| record.key == UPDATE_KEY && record.scope == scope)
        .filter_map(|(sequence, record)| match &record.content {
            FactContent::Inline {
                value: ContractFactValue::Boolean(value),
            } => Some((sequence, *value, record.source_snapshot_id.clone())),
            _ => None,
        })
        .collect()
}

/// The sequence of the first failed task terminal (`task.failed`) in `events`.
fn failed_terminal(events: &[PersistedEvent]) -> u64 {
    events
        .iter()
        .find(|event| event.event_type() == EventType::TaskFailed)
        .map(PersistedEvent::sequence)
        .expect("a failed task terminal")
}

/// Whether any recovery ladder started in `events`.
pub(super) fn ladder_started(events: &[PersistedEvent]) -> bool {
    super::instance_workers::phases(events)
        .iter()
        .any(|(_, phase)| matches!(phase, RuntimeLifecyclePhase::RecoveryLadderStarted { .. }))
}

/// UPD-1 A9 (and the code's class, A1's "no ladder" by default): a direct run that meets the
/// update dialog runs its handler, then ends with `contained_task_application_update_required`
/// (warning, ladder class `planned_stop` since Workflow #469 D4a, `page_id`) with no further
/// input; the instance's
/// `health.application.update_required` is published true before the run's terminal; no ladder
/// starts. The code never accumulates toward a pause, in any scope.
#[test]
fn upd1_a9_a_direct_run_meeting_the_update_dialog_ends_with_its_code_and_records_the_fact() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = update_root(temp.path());
    overlay_then_away_then_home(&state, 0, Overlay::Notice);
    let host = start(&temp, &state, Some(&root));
    let run = run(&host, &temp, "run", &away_to_home());
    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events");
    let fact = host
        .application_update_for_test(ALIAS)
        .expect("the instance fact");
    host.close().expect("close runtime host");

    assert_eq!(run.receipt.state(), RuntimeReceiptState::Failed);
    let failure = run.failure();
    assert_eq!(failure.code().as_str(), UPDATE_REQUIRED);
    assert_eq!(failure.category(), Category::Warning);
    assert_eq!(text(&failure, "page_id"), Some("notice"));
    let handled = run.handled();
    let [(_, _, then, 1, _)] = handled.as_slice() else {
        panic!("one handled interrupt: {handled:?}");
    };
    assert_eq!(*then, TaskInterruptThen::EndRun);
    assert_eq!(
        state.input_count.load(Ordering::Acquire),
        1,
        "the handler's tap only"
    );
    let publications = update_publications(&events, ALIAS);
    let [(published_at, true, source)] = publications.as_slice() else {
        panic!("one publication of true: {publications:?}");
    };
    assert!(
        source.starts_with("application_update:run:"),
        "the run's write: {source}"
    );
    assert!(
        *published_at < failed_terminal(&events),
        "the fact before the terminal"
    );
    assert_eq!(fact.map(|(value, _)| value), Some(true));
    assert!(!ladder_started(&events), "a direct run starts no ladder");

    let code = crate::codes::ApplicationUpdateCode::RunEnded;
    assert_eq!(code.as_str(), UPDATE_REQUIRED);
    assert_eq!(code.category(), Category::Warning);
    // Workflow #469 D4a (register §1.400): the class is `planned_stop` (it was `none`).
    assert_eq!(code.ladder_class(), LadderClass::PlannedStop);
    let code = CodeStr::from(code.code());
    for scope in ["prepare", "gate", "pre:0123abcd", "main"] {
        for restart_segment in [false, true] {
            assert!(
                !failure_accumulates(&code, scope, restart_segment),
                "{scope} {restart_segment}"
            );
        }
    }
}

/// UPD-1 fix round 1 (review M2, the coordinator's decision of 2026-10-29), after N6-11: the
/// update dialog's handler fails (the dialog never leaves, so the handler's one step,
/// `retryable: false`, sees its own page again: `contained_task_step_unconfirmed`). The page seen
/// is what matters: the handler layer is still recorded failed with its own code, and the run
/// ends with `contained_task_application_update_required` (`page_id`, warning) with the handler's
/// failure as its `related` link; `health.application.update_required` is published true before
/// the terminal; no interrupt is recorded handled and no ladder starts.
#[test]
fn upd1_m2_a_failed_update_handler_still_ends_the_run_by_its_result() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = update_root(temp.path());
    script(&state, |_, _| frame(RED, Some(Overlay::Notice)));
    let host = start(&temp, &state, Some(&root));
    let run = run(&host, &temp, "run", &away_to_home());
    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events");
    let fact = host
        .application_update_for_test(ALIAS)
        .expect("the instance fact");
    host.close().expect("close runtime host");

    assert_eq!(run.receipt.state(), RuntimeReceiptState::Failed);
    let (admitted, completed, failed) = run.handler_layers();
    assert_eq!(admitted, 1);
    assert!(completed.is_empty());
    let [handler_failure] = failed.as_slice() else {
        panic!("one failed handler layer: {failed:?}");
    };
    assert_eq!(
        handler_failure.code().as_str(),
        "contained_task_step_unconfirmed"
    );
    let failure = run.failure();
    assert_eq!(failure.code().as_str(), UPDATE_REQUIRED);
    assert_eq!(failure.category(), Category::Warning);
    assert_eq!(text(&failure, "page_id"), Some("notice"));
    assert_eq!(
        failure
            .causes()
            .iter()
            .filter(|link| *link.relation() == CauseRelation::Related)
            .map(|link| link.outcome().code().as_str())
            .collect::<Vec<_>>(),
        ["contained_task_step_unconfirmed"],
        "the handler's failure is linked: {failure:?}"
    );
    assert!(run.handled().is_empty(), "the page was not handled");
    assert_eq!(
        state.input_count.load(Ordering::Acquire),
        1,
        "the handler's tap only"
    );
    let publications = update_publications(&events, ALIAS);
    let [(published_at, true, source)] = publications.as_slice() else {
        panic!("one publication of true: {publications:?}");
    };
    assert!(
        source.starts_with("application_update:run:"),
        "the run's write: {source}"
    );
    assert!(
        *published_at < failed_terminal(&events),
        "the fact before the terminal"
    );
    assert_eq!(fact.map(|(value, _)| value), Some(true));
    assert!(!ladder_started(&events), "a direct run starts no ladder");
}

/// UPD-1 A1 and B2 (design §2.3, §6): a scheduled run of a page-graph task, under the catalog
/// value that pauses a repeated failure, meets the update dialog. It ends with the new code, the
/// fact is true before its terminal, it starts no ladder, and its settlement is a condition
/// termination under the shipped `scheduling.rerun.condition_codes`: refunded, count 1, no streak,
/// no immediate rerun. While the fact is true the pair's owed rerun waits with
/// `application_update_pending` (position 4a). Once a store update's success has cleared the fact,
/// the pair is dispatched again first, as the owed rerun (`policy_rerun_owed`).
#[test]
fn upd1_a1_b2_a_scheduled_run_meeting_the_update_dialog_ends_by_a_condition_and_reruns_after() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = update_root(temp.path());
    overlay_then_away_then_home(&state, 0, Overlay::Notice);
    let package = away_to_home();
    let package_path = temp.path().join("scheduled.zip");
    fs::write(&package_path, &package).expect("write the scheduled package");
    let request = ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
        .expect("scheduled request");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    state.physical_task_geometry.store(true, Ordering::Release);
    let host = RuntimeHost::start(
        config(&temp)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(procedure_manifest_with_primary(
                &package,
                vec!["after_observation".to_owned()],
            ))
            .with_standard_packs_root(Some(root.root.clone())),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    host.activate_policy_catalog(&pausing_policy_sources())
        .expect("activate policy catalog");

    let (context, error) = b43_failed_scheduled_run(&host, &clock, &request, POLICY_NOW_UNIX_MS, 7);
    assert_eq!(error.code(), UPDATE_REQUIRED);
    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events");
    let publications = update_publications(&events, POLICY_INSTANCE_ALIAS);
    // This host starts with the policy configuration, so the start's seed (A7) comes first.
    let [(_, false, seed), (published_at, true, _)] = publications.as_slice() else {
        panic!("the start's seed, then one publication of true: {publications:?}");
    };
    assert_eq!(seed, "application_update:seed");
    assert!(*published_at < failed_terminal(&events));
    assert!(
        !ladder_started(&events),
        "class planned_stop opens no ladder"
    );
    let failure = b43_recorded_failure(&host, context.run_id());
    assert_eq!(
        actingcommand_contract::scheduled_failure_code_str(&failure.outcome).as_str(),
        UPDATE_REQUIRED
    );
    assert!(
        matches!(
            failure.condition,
            Some(actingcommand_contract::PolicyConditionSettlement {
                refunded: true,
                count: 1,
                ..
            })
        ),
        "a condition termination: {failure:?}"
    );
    assert_eq!(failure.consecutive_same_error, 0);
    assert_eq!(failure.escalation_streak, 0);
    assert_eq!(failure.disposition, PolicyFailureDisposition::Continue);

    // The fact is true: the owed rerun waits at position 4a, and nothing reruns at once.
    let evaluate = |at: u64, seed: u64| {
        advance_manual_clock_to(&clock, at);
        host.capacity_sampler_for_test().expect("capacity owner")()
            .expect("capacity sample at the evaluation time");
        host.evaluate_policy_cycle_with_test_inputs(
            &policy_facts(),
            &policy_resources(),
            EvaluationTime {
                unix_ms: at,
                monotonic_ms: at,
            },
            seed,
            PolicyTrigger::FactsChanged,
        )
        .expect("evaluate the policy")
        .evaluation
        .expect("an evaluation")
    };
    let at = context
        .admission()
        .activity
        .next_eligible_unix_ms
        .max(clock_now(&clock) + 600_000);
    let held = evaluate(at, 8);
    let reasons = held
        .decisions
        .iter()
        .filter(|decision| {
            decision.task_id == B43_TASK
                && decision.instance_id.as_deref() == Some(POLICY_INSTANCE_ALIAS)
        })
        .flat_map(|decision| decision.reasons.iter())
        .map(|reason| reason.outcome.clone())
        .collect::<Vec<_>>();
    let pending = reasons
        .iter()
        .find(|outcome| outcome.code().as_str() == UPDATE_PENDING)
        .unwrap_or_else(|| panic!("the pair waits for the update: {reasons:?}"));
    assert_eq!(text(pending, "instance_id"), Some(POLICY_INSTANCE_ALIAS));
    assert_eq!(text(pending, "fact_key"), Some(UPDATE_KEY));
    assert!(
        !reasons
            .iter()
            .any(|outcome| outcome.code().as_str() == "failure_retry_immediate"),
        "no immediate rerun: {reasons:?}"
    );
    assert!(
        !held
            .dispatch_intents
            .iter()
            .any(|intent| intent.task_id == B43_TASK),
        "nothing is dispatched while the fact is true"
    );

    // A store update's success clears the fact: the owed rerun goes first.
    host.record_application_update_for_test(POLICY_INSTANCE_ALIAS, false)
        .expect("clear the fact");
    let after = evaluate(clock_now(&clock) + 1_000, 9);
    host.close().expect("close runtime host");
    let rerun = after
        .dispatch_intents
        .iter()
        .find(|intent| intent.task_id == B43_TASK && intent.instance_id == POLICY_INSTANCE_ALIAS)
        .unwrap_or_else(|| panic!("the pair is dispatched again: {after:#?}"));
    let chain = after
        .reason_chains
        .iter()
        .find(|chain| chain.id == rerun.reason_chain_id)
        .expect("the rerun's reason chain");
    assert!(
        chain
            .reasons
            .iter()
            .any(|reason| reason.outcome.code().as_str() == "policy_rerun_owed"),
        "the owed rerun: {chain:#?}"
    );
}

/// UPD-1 A3 (design §5.2 item 1): the instance's startup package meets the update dialog. It
/// ends with the new code, recorded at Warning, the fact is true, no ladder starts and the Runtime
/// stays healthy (the instance is not fenced). Fix round 2: the end's record is the run's own
/// `task.failed` terminal, at Warning (the code's category). A host package's failure whose
/// terminal is recorded gets no second `runtime.failed` (`record_startup_package_failure` hands it
/// to `append_lifecycle_failure`, which records an already recorded failure once), so no record
/// that names the code may be above Warning.
#[test]
fn upd1_a3_a_startup_package_meeting_the_update_dialog_ends_with_its_code_and_opens_no_ladder() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = update_root(temp.path());
    let (host_config, _) =
        super::instance_workers::ladder_setup_with_package(temp.path(), &away_to_home());
    overlay_then_away_then_home(&state, 0, Overlay::Notice);
    state.physical_task_geometry.store(true, Ordering::Release);
    let host = RuntimeHost::start(
        host_config.with_standard_packs_root(Some(root.root.clone())),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    host.schedule_startup_package_for_test(POLICY_INSTANCE_ALIAS)
        .expect("schedule the startup package");
    super::instance_workers::wait_until("the startup run's end and its release", || {
        let events = super::instance_workers::all_events(&host);
        events
            .iter()
            .any(|event| event.event_type() == EventType::TaskFailed)
            && host
                .instance_claims_for_test(POLICY_INSTANCE_ALIAS)
                .expect("instance claims")
                .0
                .is_none()
    });
    let events = super::instance_workers::all_events(&host);
    let fact = host
        .application_update_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the instance fact");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close runtime host");

    let (terminal, terminal_severity) = events
        .iter()
        .find_map(|event| match event.payload() {
            EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                TaskSemanticFact::TerminalCommitted {
                    outcome: Some(outcome),
                    ..
                } => Some((outcome.clone(), event.severity())),
                _ => None,
            },
            _ => None,
        })
        .expect("the startup run's failed terminal");
    assert_eq!(terminal.code().as_str(), UPDATE_REQUIRED);
    assert_eq!(
        terminal_severity,
        EventSeverity::Warning,
        "the run's end is recorded at Warning"
    );
    let recorded = events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(payload))
                if payload.outcome().code().as_str() == UPDATE_REQUIRED =>
            {
                Some(event.severity())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(
        recorded
            .iter()
            .all(|severity| *severity == EventSeverity::Warning),
        "no runtime.failed of the code above Warning: {recorded:?}"
    );
    assert_eq!(fact.map(|(value, _)| value), Some(true));
    assert!(
        !ladder_started(&events),
        "a startup package opens no ladder"
    );
}

/// UPD-1 A4 (design §5.2 item 2): a scheduled run fails by the pack's logic (a notice that ends
/// it, no `result`) and opens the `pack_logic` ladder. Its return-home rung is skipped (the run
/// binds no return-home package); its application restart runs the startup package, which meets
/// the update dialog (`alert`, with `result`): the rung fails with `recovery_ladder_interrupted`
/// caused by the new code, the ladder ends `exhausted` at Warning with the same outcome, and it
/// climbs no further (no emulator restart rung is recorded). The fact is true.
#[test]
fn upd1_a4_the_ladder_s_application_restart_meeting_the_update_dialog_stops_the_ladder() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let mut root = GameRoot::new(temp.path());
    root.features()
        .pack(
            CLOSE_NOTICE,
            "navigable_route",
            handler_task("notice", "first_white", TO_AWAY),
        )
        .pack(
            CLOSE_ALERT,
            "navigable_route",
            handler_task("alert", "third_white", TO_AWAY),
        )
        .bundle()
        .pages()
        .interrupts(json!([
            interrupt("notice", CLOSE_NOTICE, json!("end_run"), 1),
            update_entry("alert", CLOSE_ALERT)
        ]));
    let (host_config, bound) =
        super::instance_workers::ladder_setup_with_package(temp.path(), &away_to_home());
    // The scheduled run binds no return-home package: the ladder's first rung is skipped.
    let request = ContainedTaskRequest::new(bound.package_path().to_owned())
        .expect("scheduled request without a return-home binding");
    // Before the application restart the notice, then `away`; after it the update dialog until
    // the next input (its handler's tap), then `away`.
    let device = Arc::downgrade(&state);
    let restarted_at = std::sync::Mutex::new(None::<usize>);
    script(&state, move |_, inputs| {
        let applications = device
            .upgrade()
            .map_or(0, |state| state.application_count.load(Ordering::Acquire));
        if applications == 0 {
            return frame(RED, (inputs == 0).then_some(Overlay::Notice));
        }
        let mut restarted_at = restarted_at.lock().expect("the restart's inputs");
        if *restarted_at.get_or_insert(inputs) == inputs {
            frame(RED, Some(Overlay::Alert))
        } else {
            frame(RED, None)
        }
    });
    state.physical_task_geometry.store(true, Ordering::Release);
    let host = RuntimeHost::start(
        host_config.with_standard_packs_root(Some(root.root.clone())),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    let context = super::instance_workers::admit_ladder_run(&host, &request);
    let error = host
        .run_scheduled_contained_task(&context, &request)
        .expect_err("the scheduled run fails");
    assert_eq!(error.code(), "contained_task_interrupt_escalated");
    super::instance_workers::wait_for_ladder_end(&host, POLICY_INSTANCE_ALIAS);
    let events = super::instance_workers::all_events(&host);
    let fact = host
        .application_update_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the instance fact");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close runtime host");

    let rungs = super::instance_workers::rung_outcomes(&events);
    assert!(
        !rungs
            .iter()
            .any(|(rung, ..)| *rung == actingcommand_contract::RecoveryRung::EmulatorRestart),
        "no emulator restart rung: {rungs:?}"
    );
    let restart = rungs
        .iter()
        .find(|(rung, ..)| *rung == actingcommand_contract::RecoveryRung::ApplicationRestart)
        .unwrap_or_else(|| panic!("the application restart rung: {rungs:?}"));
    assert_eq!(
        (restart.1, restart.2.as_deref()),
        (
            actingcommand_contract::RecoveryRungOutcome::Failed,
            Some(UPDATE_REQUIRED)
        ),
        "{rungs:?}"
    );
    let (finished, result, _) =
        super::instance_workers::ladder_finished(&events).expect("the ladder's end");
    assert_eq!(
        result,
        actingcommand_contract::RecoveryLadderOutcome::Exhausted
    );
    assert_eq!(finished.severity(), EventSeverity::Warning);
    assert_eq!(
        super::instance_workers::ladder_end_code(finished),
        Some("recovery_ladder_interrupted")
    );
    assert_eq!(fact.map(|(value, _)| value), Some(true));
}

/// Workflow #469 D4a (0.12.62; register §1.400; the owner's approval on board #469):
/// `contained_task_application_update_required` is of the ladder class `planned_stop` (the
/// package declares the update page and the run stops on purpose), and the ladder does with it
/// what it did, by its code: as in UPD-1 A4, a scheduled run fails by the pack's logic and opens
/// the `pack_logic` ladder, its application restart runs the startup package, which meets the
/// update dialog, and the ladder ends there: the rung fails with the code, the ladder ends
/// `exhausted` at Warning with `recovery_ladder_interrupted`, no emulator restart rung is recorded,
/// and no other ladder starts.
#[test]
fn d4a_the_update_dialog_is_a_planned_stop_and_still_ends_the_ladder_at_its_rung() {
    assert_eq!(
        crate::codes::ApplicationUpdateCode::RunEnded.ladder_class(),
        LadderClass::PlannedStop
    );
    assert_eq!(
        actingcommand_runtime_config::ladder_class_of(UPDATE_REQUIRED),
        Some(LadderClass::PlannedStop)
    );
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let mut root = GameRoot::new(temp.path());
    root.features()
        .pack(
            CLOSE_NOTICE,
            "navigable_route",
            handler_task("notice", "first_white", TO_AWAY),
        )
        .pack(
            CLOSE_ALERT,
            "navigable_route",
            handler_task("alert", "third_white", TO_AWAY),
        )
        .bundle()
        .pages()
        .interrupts(json!([
            interrupt("notice", CLOSE_NOTICE, json!("end_run"), 1),
            update_entry("alert", CLOSE_ALERT)
        ]));
    let (host_config, bound) =
        super::instance_workers::ladder_setup_with_package(temp.path(), &away_to_home());
    // The scheduled run binds no return-home package: the ladder's first rung is skipped.
    let request = ContainedTaskRequest::new(bound.package_path().to_owned())
        .expect("scheduled request without a return-home binding");
    // Before the application restart the notice, then `away`; after it the update dialog until
    // the next input (its handler's tap), then `away`.
    let device = Arc::downgrade(&state);
    let restarted_at = std::sync::Mutex::new(None::<usize>);
    script(&state, move |_, inputs| {
        let applications = device
            .upgrade()
            .map_or(0, |state| state.application_count.load(Ordering::Acquire));
        if applications == 0 {
            return frame(RED, (inputs == 0).then_some(Overlay::Notice));
        }
        let mut restarted_at = restarted_at.lock().expect("the restart's inputs");
        if *restarted_at.get_or_insert(inputs) == inputs {
            frame(RED, Some(Overlay::Alert))
        } else {
            frame(RED, None)
        }
    });
    state.physical_task_geometry.store(true, Ordering::Release);
    let host = RuntimeHost::start(
        host_config.with_standard_packs_root(Some(root.root.clone())),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    let context = super::instance_workers::admit_ladder_run(&host, &request);
    let error = host
        .run_scheduled_contained_task(&context, &request)
        .expect_err("the scheduled run fails");
    assert_eq!(error.code(), "contained_task_interrupt_escalated");
    super::instance_workers::wait_for_ladder_end(&host, POLICY_INSTANCE_ALIAS);
    let events = super::instance_workers::all_events(&host);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close runtime host");

    let rungs = super::instance_workers::rung_outcomes(&events);
    assert!(
        !rungs
            .iter()
            .any(|(rung, ..)| *rung == actingcommand_contract::RecoveryRung::EmulatorRestart),
        "no emulator restart rung: {rungs:?}"
    );
    let restart = rungs
        .iter()
        .find(|(rung, ..)| *rung == actingcommand_contract::RecoveryRung::ApplicationRestart)
        .unwrap_or_else(|| panic!("the application restart rung: {rungs:?}"));
    assert_eq!(
        (restart.1, restart.2.as_deref()),
        (
            actingcommand_contract::RecoveryRungOutcome::Failed,
            Some(UPDATE_REQUIRED)
        ),
        "{rungs:?}"
    );
    let (finished, result, _) =
        super::instance_workers::ladder_finished(&events).expect("the ladder's end");
    assert_eq!(
        result,
        actingcommand_contract::RecoveryLadderOutcome::Exhausted
    );
    assert_eq!(finished.severity(), EventSeverity::Warning);
    assert_eq!(
        super::instance_workers::ladder_end_code(finished),
        Some("recovery_ladder_interrupted")
    );
    let started = super::instance_workers::phases(&events)
        .iter()
        .filter(|(_, phase)| matches!(phase, RuntimeLifecyclePhase::RecoveryLadderStarted { .. }))
        .count();
    assert_eq!(started, 1, "the pack_logic ladder alone");
}

// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 C3. The run uses a synthetic two-colour route on the fixture
//! backend. Its root has a separate recognition-only package with two drawn marks.
//! Frame and template pixels are generated at the test boundary; no display map,
//! calibration search or page verdict is stubbed.

use super::gate_373_nav6::GameRoot;
use super::gate_392_da2a::{ALIAS, HOME, TERMINAL, package_at};
use super::gate_392_da2b_b::{configure_key, failed_terminals, manifest};
use super::gate_392_da3::{InputRun, run};
use super::gate_398_rd1b::{bound, resolved_handset};
use super::gate_412_b3_s2::lab_client;
use super::*;
use crate::display_calibration::{CalibrationDefect, Calibrations, KEY, Measurement, Shape};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    CaptureRotation, ContainedTaskCancellationReason, ContainedTaskLeaseTerminal, DeviceLinkState,
    DisplayArea, DisplayScaleBy, FactScalar, RuntimePayload,
};
use actingcommand_execution_kernel::DeviceLinkWatchEvent;
use serde_json::{Value, json};

pub(super) const FEATURES: &str = "neutral.test.features";
/// The handset's neutral fake serial, distinct from the other test modules'.
const SERIAL: &str = "TESTSERIAL0523";
pub(super) const FRAME: (u32, u32) = (280, 112);
const MARKS: [[&str; 3]; 2] = [["#.#", ".##", "#.."], ["##.", "..#", ".#."]];

pub(super) fn cell(mark: usize, x: usize, y: usize) -> [u8; 3] {
    [if MARKS[mark][y / 4].as_bytes()[x / 4] == b'#' {
        255
    } else {
        0
    }; 3]
}

fn template(mark: usize) -> Vec<u8> {
    let pixels = (0..12)
        .flat_map(|y| (0..12).flat_map(move |x| cell(mark, x, y)))
        .collect();
    Frame::from_pixels(
        12,
        12,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("template")
    .png_for_artifact()
    .expect("PNG")
}

pub(super) fn write_json(path: &Path, value: Value) {
    fs::write(path, serde_json::to_vec(&value).expect("fixture JSON")).expect("write fixture");
}

pub(super) fn root(temp: &TempDir) -> PathBuf {
    let mut root = GameRoot::new(temp.path());
    let rect =
        |x, y, size| json!({"mode": "rect", "rect": {"x":x,"y":y,"width":size,"height":size}});
    root.pack(FEATURES, "recognize_only", json!({
        "schema_version":"0.6", "task_id":"task", "game":"neutral", "server_scope":["test"],
        "locale":"en-US", "goal":"measure the two marks", "coordinate_space":{"width":128,"height":72},
        "defaults":{"template_threshold":0.95,"color_max_distance":0.0},
        "verify_templates":[
            {"id":"first","template":"assets/first.png","region":rect(0,0,68)},
            {"id":"last","template":"assets/last.png","region":rect(60,4,68)}
        ],
        "color_probes":[
            {"id":"home_light","region":rect(0,0,1),"expected":HOME},
            {"id":"away_light","region":rect(0,0,1),"expected":TERMINAL}
        ],
        "page_rules":{"home":{"required":["home_light"]},"away":{"required":["away_light"]}},
        "entry_page":"away","target_page":"home",
        "operations":[{"id":"return","from":"away","to":"home","click":{"kind":"point","x":1,"y":0},
            "unguarded_trusted_coordinate":true,"retryable":false}]
    })).bundle();
    let game = root.root.join("neutral");
    let assets = game.join(FEATURES).join("resources/operations/task/assets");
    fs::create_dir_all(&assets).expect("assets");
    fs::write(assets.join("first.png"), template(0)).expect("first");
    fs::write(assets.join("last.png"), template(1)).expect("last");
    write_json(
        &game.join("pages.json"),
        json!({
            "schema_version":"actingcommand.pages.v1","game":"neutral","features":[FEATURES],
            "pages":[{"id":"home","kind":"page"},{"id":"away","kind":"page"}]
        }),
    );
    write_json(
        &game.join("display-calibration.json"),
        json!({
            "schema_version":"actingcommand.display-calibration.v1","game":"neutral",
            "pages":[{"page":"home","marks":["first","last"]}]
        }),
    );
    root.root
}

#[derive(Clone, Copy)]
pub(super) enum Picture {
    Good,
    WithoutMarks,
    Shifted,
    SecondChanged,
    /// The marks are drawn by 1.75, `last` where a layout by 2.1 puts it: the score's peak lies
    /// apart from the factor the places fit. `first` is drawn two pixels low, off the scale
    /// frame's grid, so its score is the lowest while `last` lies farthest.
    Apart,
    /// One cell of `last` is black where its template is white: found at no factor.
    LastBroken,
}

pub(super) fn pixels(
    width: usize,
    height: usize,
    picture: Picture,
    home: bool,
) -> Vec<(usize, [u8; 3])> {
    // C1's two synthetic marks, in a 160x64 scale frame. Both axes have
    // whole four-pixel cells at factors 1.75 and 2.
    let (first, last) = match picture {
        Picture::Shifted => ((18, 8), (140, 44)),
        Picture::Apart => ((8, 10), (136, 40)),
        _ => ((8, 8), (140, 44)),
    };
    (0..width * height)
        .map(|i| {
            let x = i % width * 160 / width;
            let y = i / width * 64 / height;
            let mut rgb = [128; 3];
            if x < 3 && y < 3 {
                rgb = if home { HOME } else { TERMINAL };
            }
            if !matches!(picture, Picture::WithoutMarks) {
                for (mark, (left, top)) in [(0, first), (1, last)] {
                    if (left..left + 12).contains(&x) && (top..top + 12).contains(&y) {
                        let (x, y) = (x - left, y - top);
                        let broken = matches!(picture, Picture::LastBroken)
                            && (mark, x / 4, y / 4) == (1, 1, 0);
                        rgb = if broken { [0; 3] } else { cell(mark, x, y) };
                    }
                }
            }
            (i, rgb)
        })
        .collect()
}

/// `provider` whose instance is an emulator's endpoint.
fn on_emulator(instance: InstanceId, provider: FakeProvider) -> FakeProvider {
    let resolved =
        actingcommand_execution_kernel::ResolvedExecutionInstance::new(instance, "127.0.0.1:16384")
            .with_adb_endpoint(actingcommand_execution_kernel::ResolvedAdbEndpoint::new(
                "127.0.0.1",
                16384,
                false,
            ));
    provider.with_resolved_override(Arc::new(std::sync::Mutex::new(resolved)))
}

pub(super) struct Fixture {
    pub(super) host: RuntimeHost,
    pub(super) state: Arc<FakeState>,
    clock: Arc<ManualRuntimeClock>,
    instance: InstanceId,
    pub(super) temp: TempDir,
}

impl Fixture {
    pub(super) fn new() -> Self {
        Self::on_root(root)
    }

    /// The same instance of a host on the game root `root` writes.
    pub(super) fn on_root(root: impl FnOnce(&TempDir) -> PathBuf) -> Self {
        Self::driven_by(root, |instance, _, provider| {
            on_emulator(instance, provider)
        })
    }

    /// [`Self::on_root`] of a host that reads text by `reader`.
    pub(super) fn on_root_read_by(
        root: impl FnOnce(&TempDir) -> PathBuf,
        reader: Arc<dyn VisionProvider>,
    ) -> Self {
        Self::driven_by(root, |instance, _, provider| {
            on_emulator(instance, provider).with_vision_provider(reader)
        })
    }

    /// The instance a bound handset, with a device-link watch that reports nothing by itself.
    fn on_handset() -> Self {
        Self::driven_by(root, |instance, state, provider| {
            state.observed_open.store(true, Ordering::Release);
            provider
                .with_resolved_for(
                    ALIAS,
                    resolved_handset(ALIAS, instance, bound(ALIAS, SERIAL)),
                )
                .with_link_watch(Arc::default())
        })
    }

    /// The host on the game root `root` writes whose instance is the device `device` gives the
    /// provider.
    fn driven_by(
        root: impl FnOnce(&TempDir) -> PathBuf,
        device: impl FnOnce(InstanceId, &FakeState, FakeProvider) -> FakeProvider,
    ) -> Self {
        let temp = TempDir::new().expect("temporary root");
        let state = Arc::new(FakeState::default());
        state.physical_task_geometry.store(true, Ordering::Release);
        *state.physical_task_extent.lock().expect("extent") = Some(FRAME);
        let instance = instance_id();
        let provider = device(
            instance,
            &state,
            FakeProvider::one(ALIAS, instance, state.clone()),
        );
        let clock = Arc::new(ManualRuntimeClock::new(
            POLICY_NOW_UNIX_MS,
            POLICY_NOW_UNIX_MS,
        ));
        let host = RuntimeHost::start(
            config(&temp)
                .with_runtime_clock(clock.clone())
                .with_standard_packs_root(Some(root(&temp)))
                .with_config_manifest(manifest(
                    instance,
                    Some(json!({
                        "scale":{"by":"calibrated"},"anchor_area":"screen"
                    })),
                )),
            Arc::new(provider),
        )
        .expect("calibrated host");
        Self {
            host,
            state,
            clock,
            instance,
            temp,
        }
    }

    pub(super) fn run(&self, size: (u32, u32), picture: Picture) -> InputRun {
        let start = self.state.capture_count.load(Ordering::Acquire);
        self.run_drawn(size, &package_at(128, 72), move |capture, inputs| {
            pixels(
                size.0 as usize,
                size.1 as usize,
                picture,
                inputs == 0 && !(matches!(picture, Picture::SecondChanged) && capture > start + 1),
            )
        })
    }

    /// A run of `package` on frames of `size` whose pixels `drawn` gives by the capture's number
    /// and the inputs so far.
    pub(super) fn run_drawn(
        &self,
        size: (u32, u32),
        package: &[u8],
        drawn: impl Fn(usize, usize) -> Vec<(usize, [u8; 3])> + Send + Sync + 'static,
    ) -> InputRun {
        self.state.input_count.store(0, Ordering::Release);
        *self.state.physical_task_extent.lock().expect("extent") = Some(size);
        *self.state.pixel_script.lock().expect("script") = Some(Arc::new(drawn));
        self.clock.advance(1_000);
        run(&self.host, &self.temp, "calibration", package)
    }

    fn checks(&self) -> u64 {
        self.host.calibration_checks_for_test().expect("count")
    }

    pub(super) fn written(&self) -> Vec<FactRecord> {
        self.host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::FactPublished),
                ..EventQuery::default()
            })
            .expect("published facts")
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Fact(actingcommand_contract::FactPayload::Published(payload)) => {
                    payload.records().find(|record| record.key == KEY).cloned()
                }
                _ => None,
            })
            .collect()
    }

    pub(super) fn assert_no_input_or_write(&self, run: &InputRun) {
        assert!(run.inputs.is_empty() && run.effects.is_empty() && run.geometry.is_empty());
        assert!(self.written().is_empty());
        assert_eq!(self.state.input_count.load(Ordering::Acquire), 0);
        assert!(
            !self
                .host
                .query_persisted_events_for_test(EventQuery::default())
                .expect("ledger")
                .iter()
                .any(|event| matches!(event.payload(), EventPayload::Input(_)))
        );
    }
}

#[test]
fn c3_two_frames_verify_then_reuse_by_shape_digest_and_generation() {
    let fixture = Fixture::new();
    let first = fixture.run(FRAME, Picture::Good);
    assert_eq!(
        first.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        first.receipt
    );
    assert_eq!(first.inputs.len(), 1);
    let map = first.geometry[0].display_map.expect("the measured factor");
    assert_eq!(map.scale_by, DisplayScaleBy::Factor);
    assert_eq!((map.scale_width, map.scale_height), (160, 64));
    let written = fixture.written();
    assert_eq!(written.len(), 1);
    let FactContent::Inline {
        value: ContractFactValue::RecordList(rows),
    } = &written[0].content
    else {
        panic!("inline record_list")
    };
    assert_eq!(rows.len(), 2);
    assert!(matches!(
        rows[1]["factor_milli"],
        FactScalar::Integer(1749..=1751)
    ));
    assert_eq!(rows[1]["misplaced_px"], FactScalar::Integer(0));
    let at = fixture.checks();
    assert!(at > 1);
    // The route needs the colour alone: removing both marks proves a hit
    // would not depend on re-observing the calibration page.
    let cached = fixture.run(FRAME, Picture::WithoutMarks);
    assert_eq!(
        cached.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        cached.receipt
    );
    assert_eq!(fixture.checks(), at);
    assert_eq!(fixture.written().len(), 1);
    let larger = fixture.run((320, 128), Picture::Good);
    assert_eq!(
        larger.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        larger.receipt
    );
    let at = fixture.checks();
    assert_eq!(fixture.written().len(), 2);
    assert_eq!(
        fixture.run(FRAME, Picture::WithoutMarks).receipt.state(),
        RuntimeReceiptState::Completed
    );
    assert_eq!(fixture.checks(), at);
    let file = fixture
        .temp
        .path()
        .join("packages/neutral/display-calibration.json");
    let mut bytes = fs::read(&file).expect("declaration");
    bytes.push(b'\n');
    fs::write(file, bytes).expect("change the declaration bytes");
    assert_eq!(
        fixture.run(FRAME, Picture::Good).receipt.state(),
        RuntimeReceiptState::Completed
    );
    assert!(fixture.checks() > at);
    let at = fixture.checks();
    let id = serde_json::to_value(fixture.instance).expect("instance id");
    let key = format!(
        "instance.{}.display_layout.calibration.generation",
        id.as_str().expect("text")
    );
    assert_eq!(
        configure_key(&fixture.host, &key, json!(1)).state(),
        RuntimeReceiptState::Completed
    );
    assert_eq!(
        fixture.run(FRAME, Picture::Good).receipt.state(),
        RuntimeReceiptState::Completed
    );
    assert!(fixture.checks() > at);
    let written = fixture.written();
    assert_eq!(written.len(), 4);
    assert!(Calibrations::read(&written[3].content).is_ok());
    fixture.host.close().expect("close");
}

#[test]
fn c3_refused_measurements_never_send_an_input_or_write_a_factor() {
    for (picture, problem) in [
        (Picture::WithoutMarks, "calibration_unmatched"),
        (Picture::Shifted, "calibration_misplaced"),
        (Picture::SecondChanged, "calibration_unverified"),
    ] {
        let fixture = Fixture::new();
        let run = fixture.run(FRAME, picture);
        assert_eq!(
            run.receipt.state(),
            RuntimeReceiptState::Failed,
            "{:?}",
            run.receipt
        );
        fixture.assert_no_input_or_write(&run);
        let outcome = run.receipt.outcome();
        assert_eq!(
            outcome.code().as_str(),
            "display_map_unresolved",
            "{outcome:?}"
        );
        assert_eq!(
            outcome.value("display_problem"),
            Some(&json!(problem)),
            "{outcome:?}"
        );
        assert_eq!(outcome.value("stage"), Some(&json!("display_calibration")));
        fixture.host.close().expect("close");
    }
}

/// Since 0.12.197 (production, 2026-12-28: such a refusal on a handset nobody watched was told as
/// `device_link_lost`): the calibration a run on a bound handset is refused keeps that refusal as
/// the run's end and names no link state, whether the watch sees the handset gone or nobody
/// watches it. The handset delivered the frame that was refused.
#[test]
fn c3_a_refused_measurement_on_a_handset_whose_link_is_away_or_unwatched_keeps_its_code() {
    for (case, event) in [
        (
            "absent",
            DeviceLinkWatchEvent::Links(BTreeMap::from([(
                ALIAS.to_owned(),
                DeviceLinkState::Absent,
            )])),
        ),
        ("unwatched", DeviceLinkWatchEvent::ProtocolInvalid),
    ] {
        let fixture = Fixture::on_handset();
        fixture.clock.advance(1_000);
        fixture
            .host
            .device_link_event_for_test(event)
            .expect("the host applies the watch's event");
        let run = fixture.run(FRAME, Picture::Shifted);
        assert_eq!(
            run.receipt.state(),
            RuntimeReceiptState::Failed,
            "{case}: {:?}",
            run.receipt
        );
        fixture.assert_no_input_or_write(&run);
        let outcome = run.receipt.outcome();
        assert_eq!(
            outcome.code().as_str(),
            "display_map_unresolved",
            "{case}: {outcome:?}"
        );
        assert_eq!(
            outcome.value("display_problem"),
            Some(&json!("calibration_misplaced")),
            "{case}: {outcome:?}"
        );
        assert_eq!(outcome.value("device_link_state"), None, "{case}");
        assert!(
            fixture
                .host
                .fatal_error()
                .expect("runtime health")
                .is_none(),
            "{case}"
        );
        fixture.host.close().expect("close");
    }
}

/// Since 0.12.197 (`contracts/display-adapter.md` section 15, "What a failure measured"): each of
/// the three failures names, on the receipt and on the run's one failure record, the declared page,
/// the candidate and its lowest score, and, where one was placed, the mark farthest from its place
/// and how far it lies; the failed verification also the pages it recognised and, since 0.12.198,
/// the target that kept the declared page from being one of them, here on the second frame. Still
/// no input and no fact.
///
/// The marks are drawn by 1.75, a 160x64 scale frame that 1745 to 1755 share, 1750 its middle.
/// - `Apart`: `last` at (136, 40), 28 across and -12 down from its base place (108, 52), where the
///   rooms are 32 and -8: 4 off on both axes. `first` is 2 off and scores the lowest.
/// - `LastBroken`: no factor finds `last`, whose best score lies below its threshold of 0.95.
/// - `SecondChanged`: placed exactly, and the second frame shows the other page.
#[test]
fn c3_a_failed_measurement_names_its_page_its_candidate_and_the_farthest_mark() {
    for (picture, problem, score, farthest, recognised) in [
        (
            Picture::Apart,
            "calibration_misplaced",
            988,
            Some((4, "last")),
            None,
        ),
        (
            Picture::LastBroken,
            "calibration_unmatched",
            903,
            None,
            None,
        ),
        (
            Picture::SecondChanged,
            "calibration_unverified",
            1_000,
            Some((0, "first")),
            Some(json!(["away"])),
        ),
    ] {
        let fixture = Fixture::new();
        let run = fixture.run(FRAME, picture);
        let records = failed_terminals(&fixture.host);
        let [recorded] = records.as_slice() else {
            panic!("{problem}: one failure record, {records:?}")
        };
        for outcome in [run.receipt.outcome(), recorded] {
            assert_eq!(outcome.code().as_str(), "display_map_unresolved");
            let value = |key: &str| outcome.value(key).cloned();
            assert_eq!(
                value("display_problem"),
                Some(json!(problem)),
                "{outcome:?}"
            );
            assert_eq!(value("page_id"), Some(json!("home")), "{outcome:?}");
            assert!(
                matches!(
                    value("factor_milli").and_then(|factor| factor.as_u64()),
                    Some(1749..=1751)
                ),
                "{outcome:?}"
            );
            assert_eq!(value("score_milli"), Some(json!(score)), "{outcome:?}");
            assert_eq!(
                value("misplaced_px"),
                farthest.map(|(off, _)| json!(off)),
                "{outcome:?}"
            );
            assert_eq!(
                value("target_id"),
                farthest.map(|(_, mark)| json!(mark)),
                "{outcome:?}"
            );
            assert_eq!(value("page_ids"), recognised, "{outcome:?}");
            // A colour has no score; where no page was judged no target is named.
            let judged = recognised.is_some();
            assert_eq!(
                value("unmet_target_id"),
                judged.then(|| json!("home_light")),
                "{outcome:?}"
            );
            assert_eq!(
                value("unmet_target_problem"),
                judged.then(|| json!("color_mismatch")),
                "{outcome:?}"
            );
            assert_eq!(value("unmet_target_score_milli"), None, "{outcome:?}");
        }
        fixture.assert_no_input_or_write(&run);
        fixture.host.close().expect("close");
    }
}

/// Since 0.12.186 (the coordinator's ruling of 12-25): a game root whose
/// `display-calibration.json` is not one (another schema version, refused by its reader) or names a
/// page `pages.json` does not list (refused by its references' check) ends a run at its first frame
/// with everything section 15 names, `calibration_undeclared` at `display_calibration` with the
/// frame's and the base's sizes, beside the file and the pointer where it breaks: on the receipt and
/// on the run's own failure record. `DisplayRuleView` carries the same as the cause of its
/// `calibration_missing`. Until then the file and the pointer stood alone, in place of the rest.
#[test]
fn c3_a_broken_declaration_ends_a_run_with_its_word_and_the_sizes_and_where_it_breaks() {
    let pages = |page: &str| json!([{"page": page, "marks": ["first", "last"]}]);
    for (case, version, page, pointer) in [
        ("another version", "v0", "home", "/schema_version"),
        ("an unlisted page", "v1", "absent", "/pages/0/page"),
    ] {
        let fixture = Fixture::new();
        write_json(
            &fixture
                .temp
                .path()
                .join("packages/neutral/display-calibration.json"),
            json!({
                "schema_version": format!("actingcommand.display-calibration.{version}"),
                "game": "neutral",
                "pages": pages(page)
            }),
        );
        let run = fixture.run(FRAME, Picture::Good);
        let recorded = failed_terminals(&fixture.host);
        let client = lab_client(&fixture.temp);
        let view = client
            .display_rule_view(ALIAS, "neutral", FRAME, Some((128, 72)), None)
            .expect("the rule view");
        drop(client);

        let undeclared = |outcome: &Outcome| {
            let word = |key: &str| outcome.value(key).and_then(Value::as_str);
            let size = |width: &str, height: &str| {
                let number = |key: &str| outcome.value(key).and_then(Value::as_u64);
                number(width).zip(number(height))
            };
            outcome.code().as_str() == "display_map_unresolved"
                && word("display_problem") == Some("calibration_undeclared")
                && word("stage") == Some("display_calibration")
                && size("frame_width", "frame_height") == Some((280, 112))
                && size("base_width", "base_height") == Some((128, 72))
                && word("json_pointer") == Some(pointer)
        };
        assert_eq!(
            run.receipt.state(),
            RuntimeReceiptState::Failed,
            "{case}: {:?}",
            run.receipt
        );
        let outcome = run.receipt.outcome();
        assert!(undeclared(outcome), "{case}: the receipt, {outcome:?}");
        assert!(
            outcome
                .value("path")
                .and_then(Value::as_str)
                .is_some_and(|path| path.ends_with("display-calibration.json")),
            "{case}: the file, {outcome:?}"
        );
        assert!(
            matches!(recorded.as_slice(), [record] if undeclared(record)),
            "{case}: the run's failure record, {recorded:?}"
        );
        let unresolved = view.unresolved.as_ref().expect("no map");
        assert_eq!(
            unresolved.value("display_problem"),
            Some(&json!("calibration_missing")),
            "{case}: {unresolved:?}"
        );
        assert!(
            matches!(unresolved.causes(), [cause] if undeclared(cause.outcome())),
            "{case}: the view's cause, {unresolved:?}"
        );
        fixture.assert_no_input_or_write(&run);
        fixture.host.close().expect("close");
    }
}

#[test]
fn c3_the_run_deadline_interrupts_the_sweep_before_any_input_or_fact() {
    let fixture = Fixture::new();
    let clock = fixture.clock.clone();
    let admission = fixture
        .host
        .instance_admission_for_test(ALIAS)
        .expect("admission");
    fixture
        .host
        .interrupt_calibration_for_test(Box::new(move |deadline| {
            // The measurement has finished its own capture and must not still
            // hold the guard the verification frame needs.
            let _between_frames = admission.try_lock().expect("no admission spans the sweep");
            // The run's deadline is elapsed milliseconds since host start. Both raw
            // fixture clocks start at POLICY_NOW_UNIX_MS; advance them together.
            let target = POLICY_NOW_UNIX_MS
                .checked_add(deadline)
                .expect("raw deadline");
            advance_manual_clock_to(&clock, target);
            assert_eq!(clock.monotonic_ms(), target);
        }))
        .expect("move the manual clock after the first factor");
    let run = fixture.run(FRAME, Picture::Good);
    fixture.assert_no_input_or_write(&run);
    assert_eq!(fixture.checks(), 3);
    // A direct run reports a cancellation to its caller. The reason's code is
    // on the run's terminal, not the envelope of the request.
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Cancelled,
        "{:?}",
        run.receipt
    );
    assert_eq!(run.receipt.outcome().code().as_str(), "request_cancelled");
    let Some(RuntimeResult::ContainedTaskCancelled {
        run_id,
        task_request_id,
        reason: ContainedTaskCancellationReason::DeadlineExceeded,
        lease_terminal: Some(ContainedTaskLeaseTerminal::Released),
        response_deadline_monotonic_ms: Some(deadline),
        ..
    }) = run.receipt.result()
    else {
        panic!(
            "expected a released direct run at its host deadline: {:?}",
            run.receipt
        );
    };
    assert_eq!(*task_request_id, run.receipt.request_id());
    let terminal = run.receipt.terminal().expect("the run's terminal");
    let records = fixture
        .host
        .query_persisted_events_for_test(EventQuery {
            run_id: Some(*run_id),
            ..EventQuery::default()
        })
        .expect("the cancelled run's records");
    let admitted = records.iter().find_map(|record| match record.payload() {
        EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
            TaskSemanticFact::PackageAdmitted {
                response_deadline_monotonic_ms,
                ..
            } => *response_deadline_monotonic_ms,
            _ => None,
        },
        _ => None,
    });
    assert_eq!(admitted, Some(*deadline));
    let terminals: Vec<_> = records
        .iter()
        .filter(|record| {
            matches!(
                record.event_type(),
                EventType::TaskCompleted | EventType::TaskCancelled | EventType::TaskFailed
            )
        })
        .collect();
    let [record] = terminals.as_slice() else {
        panic!("expected exactly one terminal for the cancelled run");
    };
    assert_eq!(record.event_type(), EventType::TaskCancelled);
    assert_eq!(record.sequence(), terminal.sequence);
    assert_eq!(*record.event_id(), terminal.event_id);
    let EventPayload::Task(TaskPayload::Semantic(payload)) = record.payload() else {
        panic!("expected a task record");
    };
    let TaskSemanticFact::TerminalCommitted {
        task_result: TaskOutcome::Cancelled,
        outcome: Some(outcome),
        ..
    } = payload.fact()
    else {
        panic!("expected a cancelled task terminal with its own reason");
    };
    assert_eq!(outcome.code().as_str(), "contained_task_deadline_exceeded");
    fixture.host.close().expect("close");
}

#[test]
fn c3_a_broken_record_warns_and_is_replaced_by_one_verified_row() {
    let fixture = Fixture::new();
    fixture
        .host
        .publish_calibration_for_test(ALIAS, ContractFactValue::RecordList(Vec::new()))
        .expect("seed an unreadable record");
    let run = fixture.run(FRAME, Picture::Good);
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        run.receipt
    );
    let written = fixture.written();
    assert_eq!(written.len(), 2);
    assert!(Calibrations::read(&written[1].content).is_ok());
    let warnings = fixture
        .host
        .query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::RuntimeFailed),
            ..EventQuery::default()
        })
        .expect("warnings");
    assert_eq!(
        warnings
            .iter()
            .filter(|event| {
                matches!(event.payload(), EventPayload::Runtime(RuntimePayload::Failed(failure))
            if failure.outcome().code().as_str() == "display_calibration_record_unreadable"
                && failure.outcome().value("json_pointer") == Some(&json!("/0")))
            })
            .count(),
        1
    );
    fixture.host.close().expect("close");
}

#[test]
fn c3_the_reserved_key_is_never_a_policy_input() {
    let temp = TempDir::new().expect("tempdir");
    let host = RuntimeHost::start(
        config(&temp).with_runtime_clock(Arc::new(ManualRuntimeClock::new(
            POLICY_NOW_UNIX_MS,
            POLICY_NOW_UNIX_MS,
        ))),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("host");
    host.activate_policy_catalog(&policy_sources(1))
        .expect("catalog");
    let before = host.projected_policy_facts_for_test().expect("baseline");
    let value = ContractFactValue::RecordList(Vec::new());
    let record = stored_fact(
        FactScope::Instance {
            instance_id: POLICY_INSTANCE_ALIAS.into(),
        },
        KEY,
        value.clone(),
        "snapshot:c3-client",
        Vec::new(),
    );
    let mut client = TestClient::connect(&host);
    client.set_receipt_read_timeout();
    let request = client.agent_request(RuntimeOperation::PublishFact { record });
    let receipt = client.send(&request);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied);
    assert_eq!(
        receipt.outcome().code().as_str(),
        "display_calibration_key_reserved"
    );
    assert_eq!(receipt.outcome().value("fact_key"), Some(&json!(KEY)));
    drop(client);
    host.publish_calibration_for_test(POLICY_INSTANCE_ALIAS, value)
        .expect("Runtime publication");
    let mut after = host.projected_policy_facts_for_test().expect("projection");
    assert!(after.ledger_position > before.ledger_position);
    after.ledger_position = before.ledger_position;
    assert_eq!(after, before);
    host.close().expect("close");
}

#[test]
fn c3_record_holds_the_latest_sixteen_shapes_and_rejects_partial_records() {
    let make = |index: u32| Shape {
        width: 280 + index,
        height: 112,
        rotation: Some(CaptureRotation::R0),
        insets: None,
        anchor_area: DisplayArea::Screen,
        digest: "a".repeat(64),
        generation: 0,
    };
    let mut rows = Calibrations::default();
    for i in 0..17 {
        rows.add(Measurement {
            shape: make(i),
            factor_milli: 1_750 + i,
            score_milli: 985,
            misplaced_px: 1,
            page: "home".into(),
            run: format!("run_{:032x}", i + 1),
            measured_at_unix_ms: 1 + u64::from(i),
        });
    }
    let mut content = FactContent::Inline {
        value: rows.value(),
    };
    let read = Calibrations::read(&content).expect("whole record");
    assert_eq!(read.factor(&make(0)), None);
    for i in 1..17 {
        assert_eq!(read.factor(&make(i)), Some(1_750 + i));
    }
    let mut turned = make(1);
    turned.rotation = Some(CaptureRotation::R90);
    assert_eq!(read.factor(&turned), None);
    let mut inset = make(1);
    inset.insets = Some(actingcommand_contract::CaptureInsets {
        left: 2,
        right: 3,
        top: 0,
        bottom: 0,
    });
    assert_eq!(read.factor(&inset), None);
    let FactContent::Inline {
        value: ContractFactValue::RecordList(fields),
    } = &mut content
    else {
        panic!("record_list")
    };
    assert_eq!(fields.len(), 17);
    let mut duplicate_rows = fields.clone();
    duplicate_rows[16] = fields[1].clone();
    let duplicate = FactContent::Inline {
        value: ContractFactValue::RecordList(duplicate_rows),
    };
    assert_eq!(
        Calibrations::read(&duplicate).err(),
        Some(CalibrationDefect::DuplicateShape { row: 16 })
    );
    fields[16].remove("factor_milli");
    let Err(defect) = Calibrations::read(&content) else {
        panic!("accepted an incomplete measurement");
    };
    assert_eq!(defect, CalibrationDefect::InvalidMeasurement { row: 16 });
    assert_eq!(defect.pointer(), "/16");
}

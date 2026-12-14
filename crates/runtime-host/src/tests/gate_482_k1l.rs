// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 K1-L and 6b (0.12.112; contracts/resource-readings.md, "List readings", "How many
// were passed over" and "A list that must be read whole"), the host's halves. A list reading that
// passes over and declares `passed_over_fact_key` writes, beside its list read whole, how many
// positions it passed over, an integer instance fact observed on the same frame and valid for the
// same time, 0 included; a list that gives no reading writes neither. A reading that declares
// `on_unresolved: fail` fails its run on a list too large to write as on any miss.
//
// The screens and the fake device are S168-4's host gate's (`gate_428_s168_4`): one column of cards
// on a 64 x 96 frame, card k a noise marker at x 4 and y 10 + 12 k with a 4 x 4 patch of its own
// colour to its right; both checks pass on the first viewport, so the step makes no move, and the
// tap `leave` then goes to the detail page. The scripted OCR provider here reads cards 0 to 2 as
// the wanted keys `member-00` to `member-02` and cards 3 to 5 as names far from every one of them,
// which the reading passes over; card 6 reads as nothing, which leaves the list unread. The ids
// and keys are made up.

use super::gate_308_l4b::{ALIAS, HEIGHT, WIDTH, member};
use super::gate_428_s168_4::{
    Device, completed, detail, list, publications, run, start_reading_with,
};
use super::*;
use actingcommand_execution_kernel::ExecutionKernelCode;

const LIST_KEY: &str = "inventory.list.example_kind_k";
const COUNT_KEY: &str = "inventory.example_kind_k_passed_over";
const VALID_FOR_MS: u64 = 86_400_000;
// The anchor template's size.
const MARKER: (u32, u32) = (8, 6);
const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WHITE: [u8; 3] = [255, 255, 255];
// The names cards 3, 4 and 5 read as: each further than 2 from every wanted key.
const FAR_NAMES: [&str; 3] = ["zulu", "yankee", "xray"];

// Deterministic pixel noise, S168-4's: the anchor template's pixels.
fn noise(x: u32, y: u32) -> [u8; 3] {
    let mut state = u64::from(y * 64 + x).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x2545_f491;
    let mut next = || {
        state ^= state >> 33;
        state = state.wrapping_mul(0xff51_afd7_ed55_8ccd);
        state ^= state >> 33;
        state.to_le_bytes()[0]
    };
    [next(), next(), next()]
}

// The red level of card k's patch, as S168-4's screens paint it.
fn level(card: u32) -> u8 {
    u8::try_from(30 + 36 * card).expect("level")
}

// The name card k reads as: a wanted key, a far name, or nothing.
fn name_of(card: u32) -> String {
    match card {
        0..=2 => member(card),
        3..=5 => FAR_NAMES[usize::try_from(card - 3).expect("index")].to_owned(),
        _ => String::new(),
    }
}

// Reads a card's name from its patch, at 0.99.
#[derive(Debug)]
struct FarNames;

impl VisionProvider for FarNames {
    fn require_ocr_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        Ok(())
    }

    fn require_nn_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "no NN model in this fixture",
        ))
    }

    fn read_text(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        let x = usize::try_from(request.region.x + 9).expect("x");
        let y = usize::try_from(request.region.y + 1).expect("y");
        let width = usize::try_from(request.frame.width).expect("width");
        let red = request.frame.rgb8_pixels.get((y * width + x) * 3).copied();
        let text = (0..=6)
            .find(|card| Some(level(*card)) == red)
            .map_or_else(String::new, name_of);
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text,
            blocks: Vec::new(),
            confidence: Some(0.99),
            detection: None,
        })
    }

    fn classify(
        &self,
        _request: NnProviderRequest<'_>,
    ) -> Result<NnProviderResult, VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "no NN model in this fixture",
        ))
    }
}

// The scan of S168-4's host gate.
fn scan() -> serde_json::Value {
    serde_json::json!({
        "identity_feature": "member",
        "axis": "vertical",
        "advance": {"kind": "drag",
                    "from": {"x": 20, "y": 70, "width": 20, "height": 10},
                    "to": {"x": 20, "y": 30, "width": 20, "height": 10},
                    "duration_ms": 300, "min_content_step_px": 12,
                    "max_content_step_px": 60},
        "reposition": {"kind": "drag",
                       "from": {"x": 20, "y": 80, "width": 20, "height": 10},
                       "to": {"x": 20, "y": 10, "width": 20, "height": 10},
                       "duration_ms": 300, "max_content_step_px": 90},
        "settle": {"interval_ms": 1, "timeout_ms": 1000},
        "track": {"area": {"x": 0, "y": 0, "width": WIDTH, "height": HEIGHT},
                  "edge_margin_px": 2,
                  "signature": {"rect": {"x": 8, "y": 0, "width": 4, "height": 4},
                                "columns": 1, "rows": 1},
                  "signature_max_distance_milli": 500,
                  "position_tolerance_px": 1,
                  "min_overlap_instances": 2,
                  "spacing": {"max_axis_gap_px": 20, "columns": 1,
                              "max_trailing_gap_px": 100, "max_cross_lead_px": 10,
                              "max_cross_gap_px": 10}},
        "start": {"check": "check/list_start", "rewind": false},
        "end": {"check": "check/list_end"},
        "bounds": {"max_viewports": 8, "max_reposition_viewports": 4, "max_ms": 20_000}
    })
}

// The package of a page graph whose step `read_members` reads the cards' `member` into
// `list_key`, passing over every card that names none of `member-00` to `member-02`, with the
// members `members` beside, and whose tap `leave` then goes to the detail page.
fn package(list_key: &str, members: &[(&str, serde_json::Value)]) -> Vec<u8> {
    let space = serde_json::json!({"width": WIDTH, "height": HEIGHT});
    let layout = serde_json::json!({
        "id": "layout/cards", "page_id": "neutral/list", "kind": "repeated_anchor",
        "anchor": "ui/card", "max_instances": 8, "order": "top_to_bottom",
        "instance_rect": {"x": 0, "y": 0, "width": 16, "height": 8},
        "click": {"x": 2, "y": 1, "width": 4, "height": 4},
        "readable_band": {"x": 0, "y": 0, "width": WIDTH, "height": HEIGHT},
        "unknown_identity": "reject",
        "features": [
            {"name": "member", "value": "identity", "target": "card/name",
             "offset": {"x": 0, "y": 0},
             "identity": {
                 "entries": (0..=2)
                     .map(|card| serde_json::json!({"id": member(card), "aliases": [member(card)]}))
                     .collect::<Vec<_>>(),
                 "recognition": {"kind": "ocr_aliases", "max_distance": 1, "minimum_margin": 1,
                                 "minimum_confidence_milli": 800}}}
        ]
    });
    let control = serde_json::json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.list.counted",
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": space,
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 10_000,
        "timeout_ms": 40_000,
        "max_steps": 2
    });
    let mut read = serde_json::json!({"layout_id": "layout/cards", "key_feature": "member",
                                      "key_column": "id", "columns": [],
                                      "fact_key": list_key, "valid_for_ms": VALID_FOR_MS,
                                      "scan": scan(), "others": "pass_over"});
    for (name, value) in members {
        read[*name] = value.clone();
    }
    let task = serde_json::json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": space,
        "target_page": "detail",
        "scheduling_outcome": {"mappings": [
            {"outcome_key": "listed", "effect": "no_designated_effect",
             "terminal_pages": ["detail"]}
        ]},
        "candidate_layouts": [layout],
        "operations": [
            {
                "id": "read_members",
                "from": "list",
                "to": "list",
                "guard": {
                    "page_id": "list",
                    "target_id": "guard/list",
                    "expected_rect": {"x": 3, "y": 0, "width": 1, "height": 1},
                    "color_probe": "guard/list"
                },
                "read_list": read
            },
            {
                "id": "leave",
                "from": "list",
                "to": "detail",
                "click": {"kind": "point", "x": 40, "y": 50},
                "unguarded_trusted_coordinate": true,
                "retryable": false
            }
        ]
    });
    let color = |id: &str, x: u32, expected: [u8; 3]| {
        serde_json::json!({"type": "color", "id": id,
                           "region": {"x": x, "y": 0, "width": 1, "height": 1},
                           "expected": expected})
    };
    let pack = serde_json::json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": space,
        "defaults": {"match_metric": "ccoeff_normed", "color_max_distance": 0.0},
        "targets": [
            color("page/list", 0, RED),
            color("page/detail", 0, BLUE),
            color("check/list_start", 1, GREEN),
            color("check/list_end", 2, BLUE),
            color("guard/list", 3, WHITE),
            {"type": "template", "id": "ui/card", "template_path": "recognition/assets/card.png",
             "region": "full_frame", "threshold": 0.95},
            {"type": "ocr", "id": "card/name",
             "region": {"x": 0, "y": 0, "width": 12, "height": 4},
             "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact",
             "expected": [member(0)], "case_sensitive": true, "minimum_confidence": 0.8,
             "model_ref": "PP-OCRv6_medium", "model_sha256": "a".repeat(64)}
        ],
        "candidate_layouts": [layout]
    });
    let pages = serde_json::json!({
        "schema_version": "0.3",
        "pages": [
            {"id": "neutral/list", "required": ["page/list"], "optional": [], "forbidden": []},
            {"id": "neutral/detail", "required": ["page/detail"], "optional": [],
             "forbidden": []}
        ]
    });
    let marker = Frame::from_pixels(
        MARKER.0,
        MARKER.1,
        (0..MARKER.1)
            .flat_map(|y| (0..MARKER.0).flat_map(move |x| noise(x, y)))
            .collect(),
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("marker frame")
    .png_for_artifact()
    .expect("marker PNG");
    let json = |value: serde_json::Value| serde_json::to_vec(&value).expect("package JSON");
    let entries = [
        ("control.json", json(control)),
        (
            "resources/manifest.json",
            json(serde_json::json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", json(task)),
        ("resources/recognition/neutral.test.pack.json", json(pack)),
        ("resources/recognition/assets/card.png", marker),
        ("resources/recognition/neutral.test.pages.json", json(pages)),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, bytes) in entries {
        zip.start_file(path, options).expect("package entry");
        zip.write_all(&bytes).expect("package content");
    }
    zip.finish().expect("finish package").into_inner()
}

// The package of `package`, written under `root` as `name`.
fn write_package(
    root: &TempDir,
    name: &str,
    list_key: &str,
    members: &[(&str, serde_json::Value)],
) -> PathBuf {
    let path = root.path().join(name);
    fs::write(&path, package(list_key, members)).expect("write the package");
    path
}

// The integer a record holds.
fn integer_of(record: &FactRecord) -> i64 {
    match &record.content {
        FactContent::Inline {
            value: ContractFactValue::Integer(value),
        } => *value,
        other => panic!("an integer, got {other:?}"),
    }
}

// The task diagnostic rows of the run `correlation_id` whose outcome's code is `code`.
fn rows_of_code(
    root: &TempDir,
    host: &RuntimeHost,
    correlation_id: CorrelationId,
    code: &str,
) -> Vec<serde_json::Value> {
    let mut client = TestClient::connect(host);
    let events = projected_events(
        &mut client,
        EventQuery {
            correlation_id: Some(correlation_id),
            ..EventQuery::default()
        },
    );
    let stream = events
        .iter()
        .filter(|event| event.event_type == EventType::ArtifactVerified)
        .flat_map(|event| &event.artifacts)
        .find(|artifact| {
            artifact.kind == ArtifactKind::DiagnosticJson
                && artifact.redaction_state
                    == actingcommand_contract::ArtifactRedactionState::Pending
        })
        .expect("the run's task diagnostic stream");
    let document: serde_json::Value = serde_json::from_slice(
        &read_projected_verified(root.path(), stream).expect("verified stream bytes"),
    )
    .expect("task diagnostic JSON");
    document["records"]
        .as_array()
        .expect("diagnostic records")
        .iter()
        .filter(|record| record["data"]["error"]["outcome"]["code"] == code)
        .cloned()
        .collect()
}

// Test 1 (K1-L): a run over the list `member-00`, `zulu`, `member-01`, `yankee` publishes, after its
// successful terminal, the list of the two wanted keys and, beside it, the count 2 under the key
// its reading declares: the list's scope, observation, expiry, lifetime, detector and package, the
// confidence 1000, and the list's snapshot with `/passed_over` after it. Its note says the count
// and where the two passed over stand (positions 1 and 3, both first read on viewport 0), and no
// card's text. A second run over `member-00`, `member-01` publishes the list again and the count 0
// beside it, its note naming no position.
#[test]
fn k1l_a_list_read_whole_publishes_how_many_it_passed_over_beside_it() {
    let root = TempDir::new().expect("tempdir");
    let package = write_package(
        &root,
        "counted.zip",
        LIST_KEY,
        &[("passed_over_fact_key", serde_json::json!(COUNT_KEY))],
    );
    let device = Device::new();
    let host = start_reading_with(&root, &[(ALIAS, &device)], Arc::new(FarNames));
    device.shows(vec![list([0, 3, 1, 4]), detail()]);

    let (receipt, correlation_id) = run(&host, ALIAS, &package);
    completed(&host, &receipt);
    let lists = publications(&host, LIST_KEY);
    let counts = publications(&host, COUNT_KEY);
    let ([listed], [count]) = (lists.as_slice(), counts.as_slice()) else {
        panic!("one list and one count: {lists:#?} {counts:#?}");
    };
    assert_eq!(integer_of(count), 2);
    assert_eq!(count.scope, listed.scope);
    assert_eq!(count.observed_at_unix_ms, listed.observed_at_unix_ms);
    assert_eq!(count.expires_at_unix_ms, listed.expires_at_unix_ms);
    assert_eq!(
        count.expires_at_unix_ms,
        Some(count.observed_at_unix_ms + VALID_FOR_MS)
    );
    assert_eq!(count.ttl_policy, listed.ttl_policy);
    assert_eq!(count.source_detector, "list_reading:task/read_members");
    assert_eq!(count.source_detector, listed.source_detector);
    assert_eq!(
        count.source_snapshot_id,
        format!("{}/passed_over", listed.source_snapshot_id)
    );
    assert_eq!(count.confidence_milli, 1000);
    assert_eq!(count.resource_bundle_hash, listed.resource_bundle_hash);
    assert_eq!(count.schema_version, "fact.v1");
    assert!(count.invalidate_on.is_empty());

    let passed_over = ExecutionKernelCode::ContainedTaskResourceReadingPassedOver.as_str();
    let notes = rows_of_code(&root, &host, correlation_id, passed_over);
    let [note] = notes.as_slice() else {
        panic!("one note: {notes:?}");
    };
    let values = &note["data"]["error"]["outcome"]["values"];
    assert_eq!(values["count"], 2);
    assert_eq!(values["fact_key"], LIST_KEY);
    assert_eq!(
        values["passed_over_positions"],
        serde_json::json!([{"viewport_index": 0, "position_index": 1},
                           {"viewport_index": 0, "position_index": 3}])
    );
    for name in FAR_NAMES {
        assert!(!note.to_string().contains(name), "{note}");
    }

    device.shows(vec![list([0, 1]), detail()]);
    let (receipt, correlation_id) = run(&host, ALIAS, &package);
    completed(&host, &receipt);
    let lists = publications(&host, LIST_KEY);
    let counts = publications(&host, COUNT_KEY);
    let ([_, listed], [_, count]) = (lists.as_slice(), counts.as_slice()) else {
        panic!("two lists and two counts: {lists:#?} {counts:#?}");
    };
    assert_eq!(integer_of(count), 0, "0 is written too");
    assert_eq!(count.observed_at_unix_ms, listed.observed_at_unix_ms);
    let notes = rows_of_code(&root, &host, correlation_id, passed_over);
    let [note] = notes.as_slice() else {
        panic!("one note: {notes:?}");
    };
    assert_eq!(note["data"]["error"]["outcome"]["values"]["count"], 0);
    assert!(note["data"]["error"]["outcome"]["values"]["passed_over_positions"].is_null());
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// Test 2 (K1-L): after a run published the list and its count, a run whose list shows a card that
// reads as nothing (card 6) warns `list_position_unread`, and publishes neither the list nor the
// count: both records from before stay byte for byte. READ-LOUD: the run then fails with
// `contained_task_list_reading_unresolved` (`list_position_unread`, count 1), where it succeeded
// before; its warning row stays.
#[test]
fn k1l_a_list_that_gives_no_reading_publishes_neither_the_list_nor_its_count() {
    let root = TempDir::new().expect("tempdir");
    let package = write_package(
        &root,
        "counted.zip",
        LIST_KEY,
        &[("passed_over_fact_key", serde_json::json!(COUNT_KEY))],
    );
    let device = Device::new();
    let host = start_reading_with(&root, &[(ALIAS, &device)], Arc::new(FarNames));
    device.shows(vec![list([0, 3]), detail()]);
    let (receipt, _) = run(&host, ALIAS, &package);
    completed(&host, &receipt);
    let before = (
        publications(&host, LIST_KEY),
        publications(&host, COUNT_KEY),
    );
    assert_eq!((before.0.len(), before.1.len()), (1, 1));

    device.shows(vec![list([0, 3, 6]), detail()]);
    let (receipt, correlation_id) = run(&host, ALIAS, &package);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Failed,
        "{:?}",
        receipt.outcome()
    );
    assert_eq!(
        receipt.outcome().code().as_str(),
        ExecutionKernelCode::ContainedTaskListReadingUnresolved.as_str()
    );
    assert_eq!(
        receipt.outcome().value("reading_problem"),
        Some(&serde_json::json!("list_position_unread"))
    );
    assert_eq!(
        receipt.outcome().value("count"),
        Some(&serde_json::json!(1))
    );
    assert_eq!(
        (
            publications(&host, LIST_KEY),
            publications(&host, COUNT_KEY)
        ),
        before,
        "nothing is published"
    );
    let unresolved = ExecutionKernelCode::ContainedTaskResourceReadingUnresolved.as_str();
    let rows = rows_of_code(&root, &host, correlation_id, unresolved);
    let [miss] = rows.as_slice() else {
        panic!("one miss: {rows:?}");
    };
    assert_eq!(
        miss["data"]["error"]["outcome"]["values"]["reading_problem"],
        "list_position_unread"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// Test 3 (6b): a reading that declares `on_unresolved: fail`. Its list read whole and written ends
// the run as before; a list whose record is over the bound the host measures it against (lowered for
// this key alone, `set_list_observation_bytes_for_test`) is the miss `list_bytes_exceeded`, which
// the host finds and the kernel then asks for: the run fails `contained_task_list_reading_unresolved`
// with the operation, the key, `list_bytes_exceeded`, the rows read and the stage `read_list`, and
// publishes nothing; a list with a card that reads as nothing fails the same way with
// `list_position_unread`. Each failing run is a host of its own.
#[test]
fn k1l_6b_a_list_too_large_to_write_fails_the_run_that_must_read_it_whole() {
    const BYTES_KEY: &str = "inventory.list.example_kind_k_bytes";
    let fail = [("on_unresolved", serde_json::json!("fail"))];
    let root = TempDir::new().expect("tempdir");
    let package = write_package(&root, "whole.zip", BYTES_KEY, &fail);
    let device = Device::new();
    let host = start_reading_with(&root, &[(ALIAS, &device)], Arc::new(FarNames));
    device.shows(vec![list([0, 1, 2]), detail()]);
    let (receipt, _) = run(&host, ALIAS, &package);
    completed(&host, &receipt);
    assert_eq!(publications(&host, BYTES_KEY).len(), 1);
    host.close().expect("close the host");

    crate::host::set_list_observation_bytes_for_test(BYTES_KEY, 64);
    let failed = ExecutionKernelCode::ContainedTaskListReadingUnresolved.as_str();
    for (screen, problem, count) in [
        (list([0, 1, 2]), "list_bytes_exceeded", 3),
        (list([0, 6]), "list_position_unread", 1),
    ] {
        let root = TempDir::new().expect("tempdir");
        let package = write_package(&root, "whole.zip", BYTES_KEY, &fail);
        let device = Device::new();
        let host = start_reading_with(&root, &[(ALIAS, &device)], Arc::new(FarNames));
        device.shows(vec![screen, detail()]);
        let (receipt, _) = run(&host, ALIAS, &package);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Failed,
            "{problem}: {:?}",
            receipt.outcome()
        );
        let outcome = receipt.outcome();
        assert_eq!(outcome.code().as_str(), failed, "{problem}: {outcome:?}");
        assert_eq!(
            outcome.value("reading_id"),
            Some(&serde_json::json!("read_members")),
            "{problem}"
        );
        assert_eq!(
            outcome.value("fact_key"),
            Some(&serde_json::json!(BYTES_KEY)),
            "{problem}"
        );
        assert_eq!(
            outcome.value("reading_problem"),
            Some(&serde_json::json!(problem))
        );
        assert_eq!(
            outcome.value("count"),
            Some(&serde_json::json!(count)),
            "{problem}"
        );
        assert_eq!(
            outcome.value("stage"),
            Some(&serde_json::json!("read_list")),
            "{problem}"
        );
        assert!(
            publications(&host, BYTES_KEY).is_empty(),
            "{problem}: nothing is published"
        );
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close the host");
    }
}

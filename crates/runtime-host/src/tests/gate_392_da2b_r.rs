// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 DA-2b-R in the host (`contracts/display-adapter.md` section 8, "Evidence";
//! `contracts/ocr-fields.md`): a run that reads fields on a frame other than the package's base
//! keeps its OCR observation bound to the frame's recognition record, so the official client's
//! projection of the fields (the one a `run start` that waits reads) reads them as on the base.
//!
//! A synthetic `neutral` game, server `test`, with a 1280x720 package of schema `0.8` that reads
//! two fields on `home` and makes no input: `near` from the plain text area (1100, 500, 60, 30)
//! and `edge` from (1220, 20, 60, 25), whose right edge is the base's. The device's frames show
//! `home` in their 3x3 top-left block, and the OCR provider reads `home` on every frame that shows
//! it there. Every expected device box is worked out by the contract's hand rule (section 3's
//! zones, section 5's outward rounding), never by the code under test.

use super::*;
use actingcommand_contract::{
    OcrFieldReason, OcrFieldValue, OcrRegionEvidence, OcrRegionRect, RuntimeConfigManifest,
};
use actingcommand_recognition_pack::{
    OcrExecutionProviderKind, OcrProviderExecutionEvidence, OcrProviderObservation,
};
use actingcommand_runtime_client::{RuntimeChannel, RuntimeClient, RuntimeClientConfig};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use serde_json::{Value, json};

const ALIAS: &str = "neutral.instance";
const GAME: &str = "neutral";
const HOME: [u8; 3] = [255, 0, 0];
/// The device-state sampler's interval and fact lifetime: an hour, so no sample reads the device
/// while a test runs.
const QUIET_MS: u64 = 3_600_000;
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
/// The two fields' plain text areas, in base pixels.
const NEAR: (i32, i32, i32, i32) = (1100, 500, 60, 30);
const EDGE: (i32, i32, i32, i32) = (1220, 20, 60, 25);

/// A field as the projection reads it: its id, its reason and its value.
type FieldRead = (String, OcrFieldReason, Option<OcrFieldValue>);

/// The OCR provider: [`FakeVisionProvider`]'s read (`home` on a frame whose first pixel shows it),
/// with the execution evidence a fields collection requires, one invocation per read.
#[derive(Debug, Default)]
struct ReadingOcr(FakeVisionProvider);

impl VisionProvider for ReadingOcr {
    fn require_ocr_model(
        &self,
        model_ref: &str,
        model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        self.0.require_ocr_model(model_ref, model_sha256)
    }

    fn require_nn_model(
        &self,
        model_ref: &str,
        model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        self.0.require_nn_model(model_ref, model_sha256)
    }

    fn read_text(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        self.0.read_text(request)
    }

    fn read_text_with_execution_evidence(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderObservation, VisionProviderError> {
        let model_ref = request.model_ref.to_owned();
        let model_sha256 = request.model_sha256.to_owned();
        let result = self.0.read_text(request)?;
        Ok(OcrProviderObservation {
            result,
            execution: Some(OcrProviderExecutionEvidence {
                invocation_id: format!("reading-{}", self.0.ocr_calls.load(Ordering::Acquire)),
                session_id: "reading-session".to_owned(),
                session_generation: 1,
                requested_provider: OcrExecutionProviderKind::Cpu,
                resolved_provider: OcrExecutionProviderKind::Cpu,
                requested_cuda_ordinal: None,
                requested_cuda_identity: None,
                resolved_cuda_ordinal: None,
                resolved_cuda_identity: None,
                provider_implementation: "fixture-ocr".to_owned(),
                provider_binary_sha256: "b".repeat(64),
                runtime_version: "fixture-runtime".to_owned(),
                model_ref,
                model_sha256,
                cpu_ep_registered: true,
                cpu_fallback_disabled: false,
                fallback_forbidden: true,
                fallback_observed: None,
                complete: true,
            }),
        })
    }

    fn classify(
        &self,
        request: NnProviderRequest<'_>,
    ) -> Result<NnProviderResult, VisionProviderError> {
        self.0.classify(request)
    }
}

/// The instance's rule as its `instances[]` entry writes it: by height, on the screen.
fn by_height() -> Value {
    json!({"scale": {"by": "height", "area": "screen"}, "anchor_area": "screen"})
}

fn instance_text(instance: InstanceId) -> String {
    match serde_json::to_value(instance).expect("an instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// The configuration manifest actingd assembles over the defaults file for the one instance
/// `instance`, whose entry writes `rule` as its `display_layout` when given.
fn manifest(instance: InstanceId, rule: Option<Value>) -> RuntimeConfigManifest {
    let id = instance_text(instance);
    let mut entry = json!({ "instance_id": id.clone() });
    if let Some(rule) = rule {
        entry["display_layout"] = rule;
    }
    let file = json!({
        "device_state": {"sample_interval_ms": QUIET_MS, "fact_ttl_ms": QUIET_MS},
        "instances": [entry],
    });
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(&mechanism_rows(), &[id], &defaults, &file, &|_| None)
        .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// A host whose one instance is an emulator's endpoint with frames and display of
/// `width`x`height` (rotation `r0`), its entry writing `rule` when given, its OCR provider
/// [`ReadingOcr`]; every frame shows `home` in its 3x3 top-left block.
fn reading_host(
    temp: &TempDir,
    (width, height): (u32, u32),
    rule: Option<Value>,
) -> (RuntimeHost, Arc<FakeState>) {
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((width, height));
    let row = width as usize;
    *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
        move |_capture: usize, _inputs: usize| -> Vec<(usize, [u8; 3])> {
            (0..3)
                .flat_map(move |line| (0..3).map(move |column| (line * row + column, HOME)))
                .collect()
        },
    ));
    let registered = instance_id();
    let resolved = actingcommand_execution_kernel::ResolvedExecutionInstance::new(
        registered,
        "127.0.0.1:16384",
    )
    .with_adb_endpoint(actingcommand_execution_kernel::ResolvedAdbEndpoint::new(
        "127.0.0.1",
        16384,
        false,
    ));
    let provider = FakeProvider::one(ALIAS, registered, Arc::clone(&state))
        .with_resolved_override(Arc::new(std::sync::Mutex::new(resolved)))
        .with_vision_provider(Arc::new(ReadingOcr::default()));
    let host = RuntimeHost::start(
        config(temp).with_config_manifest(manifest(registered, rule)),
        Arc::new(provider),
    )
    .expect("runtime host with a device instance");
    (host, state)
}

/// The 1280x720 package of schema `0.8` that reads [`NEAR`] and [`EDGE`] on `home` and makes no
/// input (`contracts/ocr-fields.md`: `operations: []`, its fields page its target page).
fn reading_package() -> Vec<u8> {
    let space = json!({"width": 1280, "height": 720});
    let truth = serde_json::to_vec(&json!({
        "schema_version": "actingcommand.ocr-truth-set.v2",
        "items": ["home"],
        "aliases": []
    }))
    .expect("truth JSON");
    let truth_sha256 = format!("{:x}", Sha256::digest(&truth));
    let control = json!({
        "schema_version": "Lab-1y.control.v1",
        "package_id": "neutral.test.task",
        "execution_mode": "navigable_route",
        "game": GAME,
        "server": "test",
        "resolution": space,
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 20_000,
        "timeout_ms": 40_000,
        "max_steps": 4
    });
    let field = |id: &str| {
        json!({
            "id": id, "group": "page", "target_id": format!("reading/{id}"), "required": true,
            "privacy": "public", "trim": "whitespace_v1",
            "value": {"type": "dictionary_entry", "dictionary": {"path": "truth.json"}}
        })
    };
    let task = json!({
        "schema_version": "0.8",
        "task_id": "task",
        "game": GAME,
        "server_scope": ["test"],
        "coordinate_space": space,
        "entry_page": "home",
        "target_page": "home",
        "operations": [],
        "post_admission_ocr": {
            "mode": "fields_v1",
            "page_ids": ["home"],
            "fields": [field("near"), field("edge")],
            "limits": {"max_frames": 2, "max_items": 16, "max_string_bytes": 64,
                       "max_total_bytes": 4096, "max_truth_entries": 16},
            "outcome_key": "fields_recorded"
        },
        "scheduling_outcome": {"mappings": [{"outcome_key": "fields_recorded",
            "effect": "no_designated_effect", "terminal_pages": ["home"]}]}
    });
    let rect = |(x, y, width, height): (i32, i32, i32, i32)| json!({"x": x, "y": y, "width": width, "height": height});
    let ocr = |id: &str, region: (i32, i32, i32, i32)| {
        json!({
            "type": "ocr", "id": format!("reading/{id}"), "region": rect(region),
            "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact",
            "expected": ["unused"], "case_sensitive": true, "minimum_confidence": 0.0,
            "model_ref": "PP-OCRv6_medium", "model_sha256": MODEL_SHA256
        })
    };
    let recognition = json!({
        "schema_version": "0.6",
        "game": GAME,
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            {"type": "color", "id": "page/home", "region": rect((0, 0, 1, 1)), "expected": HOME},
            ocr("near", NEAR),
            ocr("edge", EDGE)
        ]
    });
    let pages = json!({
        "schema_version": "0.3",
        "pages": [{"id": "neutral/home", "required": ["page/home"], "optional": [],
                   "forbidden": []}]
    });
    let manifest = json!({
        "schema_version": "0.3",
        "entry_task_id": "task",
        "files": [{"path": "operations/task/truth.json", "sha256": truth_sha256}]
    });
    let encode = |value: &Value| serde_json::to_vec(value).expect("package JSON");
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, contents) in [
        ("control.json", encode(&control)),
        ("resources/manifest.json", encode(&manifest)),
        ("resources/operations/task/task.json", encode(&task)),
        ("resources/operations/task/truth.json", truth),
        (
            "resources/recognition/neutral.test.pack.json",
            encode(&recognition),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            encode(&pages),
        ),
    ] {
        zip.start_file(path, options).expect("package entry");
        zip.write_all(&contents).expect("package content");
    }
    zip.finish().expect("finish package").into_inner()
}

/// The region evidence of a plain text area read at `roi` on a device frame of `frame`.
fn read_at(frame: (u32, u32), (x, y, width, height): (i32, i32, i32, i32)) -> OcrRegionEvidence {
    OcrRegionEvidence {
        frame_width: frame.0,
        frame_height: frame.1,
        anchor_target_id: None,
        anchor_match: None,
        offset: None,
        width,
        height,
        roi: Some(OcrRegionRect {
            x,
            y,
            width,
            height,
        }),
        unresolved: None,
        between: None,
    }
}

/// The work order's test: the reading package on 1280x720 and 2560x1440 without a rule, and on
/// 1560x720 and 1334x750 under the instance's rule by height on the screen. Each run completes on
/// `home` with no input, and the official client's projection of its fields (what a waiting
/// `run start` reads) succeeds: both fields resolve `home`, as on 1280x720. Each field's region
/// evidence, which the client holds equal to the OCR observation's, names the device frame's size
/// and the device box of the area read:
/// - on 1280x720 the declared areas themselves;
/// - on 2560x1440 (a pure scale of 2) twice them, (2200, 1000, 120, 60) and (2440, 40, 120, 50);
/// - on 1560x720 (scale 1, room 280 across) both in the last third, moved by 280:
///   (1380, 500, 60, 30) and (1500, 20, 60, 25);
/// - on 1334x750 (scale 25/24, its scale frame 1281x720, room 1) both moved by 1, then outward:
///   (1101, 500, 60, 30) to (1146, 520, 64, 33), floor(1146.875), ceil(1209.375),
///   floor(520.83) and ceil(552.08); (1221, 20, 60, 25), whose right edge is the scale frame's
///   own (1281, 1334.375 on the device), to (1271, 20, 63, 27), held to the frame's 1334.
///
/// Before this slice every frame but the base's failed the projection,
/// `runtime_official_ocr_region_frame_mismatch`: the observation named the scale frame's size.
#[test]
fn da2b_r_a_reading_off_the_base_projects_its_fields_with_device_evidence() {
    let cases = [
        ((1280, 720), None, [NEAR, EDGE]),
        (
            (2560, 1440),
            None,
            [(2200, 1000, 120, 60), (2440, 40, 120, 50)],
        ),
        (
            (1560, 720),
            Some(by_height()),
            [(1380, 500, 60, 30), (1500, 20, 60, 25)],
        ),
        (
            (1334, 750),
            Some(by_height()),
            [(1146, 520, 64, 33), (1271, 20, 63, 27)],
        ),
    ];
    let mut read: Vec<Vec<FieldRead>> = Vec::new();
    for (size, rule, boxes) in cases {
        let temp = TempDir::new().expect("tempdir");
        let (host, state) = reading_host(&temp, size, rule);
        let path = temp.path().join("reading.zip");
        fs::write(&path, reading_package()).expect("write the package");
        let client = RuntimeClient::connect(RuntimeClientConfig::new(
            temp.path(),
            RuntimeChannel::Cli,
            EventActor::Cli,
            EventSource::Cli,
        ))
        .expect("the official client");
        let output = client.run_contained_task(
            ALIAS,
            ContainedTaskRequest::new(path.display().to_string()).expect("a task request"),
        );
        drop(client);
        host.close().expect("close runtime host");
        let output =
            output.unwrap_or_else(|error| panic!("{size:?}: the run and its fields: {error:?}"));
        assert!(
            matches!(
                output.receipt().result(),
                Some(RuntimeResult::ContainedTaskCompleted {
                    task_result: TaskOutcome::Success,
                    ..
                })
            ),
            "{size:?}: {:?}",
            output.receipt()
        );
        assert_eq!(state.input_count.load(Ordering::Acquire), 0, "{size:?}");
        let projection = output
            .official_ocr_fields_projection()
            .unwrap_or_else(|| panic!("{size:?}: the fields projection"));
        assert_eq!(projection.failure(), None, "{size:?}");
        let records = projection.records();
        assert_eq!(records.len(), 1, "{size:?}: one frame of one group");
        let fields = records[0].fields();
        assert_eq!(
            fields
                .iter()
                .map(|field| field.region.clone())
                .collect::<Vec<_>>(),
            boxes.map(|area| Some(read_at(size, area))),
            "{size:?}"
        );
        read.push(
            fields
                .iter()
                .map(|field| (field.field_id.clone(), field.reason, field.value.clone()))
                .collect(),
        );
    }
    let home = Some(OcrFieldValue::DictionaryEntry("home".to_owned()));
    assert_eq!(
        read[0],
        [
            ("near".to_owned(), OcrFieldReason::Resolved, home.clone()),
            ("edge".to_owned(), OcrFieldReason::Resolved, home),
        ]
    );
    for fields in &read[1..] {
        assert_eq!(*fields, read[0]);
    }
}

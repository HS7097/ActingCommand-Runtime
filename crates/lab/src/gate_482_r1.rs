// SPDX-License-Identifier: AGPL-3.0-only

// #482 R1 (0.12.111; contracts/lab-recording.md, "Reading a number"; contracts/resource-readings.md,
// "Declaration" and "Kernel reading"): an OCR mark of a Lab recording declares a reading (its id,
// fact key, value, confidence floor and validity), which is read on every live frame of its step
// as the kernel reads it, judged by the contract crate's rules of a declaration and of a task's
// readings, and written by record stop as the entry task's resource_readings entry on the mark's
// page. A public recording's case withholds its region; the step that takes a loop's page declares
// none; a recording without one generates what it generated before.
//
// Frames are synthetic: 96x64 pixels of flat gray (60) with neutral noise patches. The scripted OCR
// provider reads a text chosen by the gray value of the top-left pixel of the region it reads, at
// confidence 0.95, and gives a reading's read the evidence of one CPU read. The kernel run's clock
// is the scripted clock of `scripted_clock.rs`, which moves only by the run's pauses; the tests
// sleep nowhere and read no clock.

use crate::recording::crosscheck::admit;
use crate::recording::store::{old_record_path, recording_path};
use crate::scripted_clock::ScriptedClock;
use crate::{
    LAB_RECORD_MARK_SCHEMA, LabOcr, LabRecording, MarkOutcome, MarkRequest, RecordDestination,
    RecordRect, RecordStartOptions, RecordStopOptions, RecordingLock, record_mark, record_start,
    record_stop,
};
use actingcommand_contract::{InputAction, LabError, TaskOutcome};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_execution_kernel::{
    ContainedTaskRuntime, ContainedTaskTrace, InputFrameContext, ObservedFrame,
};
use actingcommand_pack_containment::{
    ContainmentLimits, ContentContainer, expand_content_container,
};
use actingcommand_recognition_pack::{
    NnProviderRequest, NnProviderResult, OcrExecutionProviderKind, OcrProviderExecutionEvidence,
    OcrProviderObservation, OcrProviderRequest, OcrProviderResult, OcrProviderTextBlock,
    VisionProvider, VisionProviderError, VisionProviderErrorCode,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const INSTANCE: &str = "neutral.instance";
const RECORD_ID: &str = "record_r1";
const TASK_ID: &str = "neutral_task";
const WIDTH: u32 = 96;
const HEIGHT: u32 = 64;
const BACKGROUND: u8 = 60;
const BLACK: [u8; 3] = [0, 0, 0];
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

// The OCR mark that reads the number, its reading's id and key, the floor and the validity.
const COUNT_MARK: &str = "ocr/count";
const READING_ID: &str = "count";
const FACT_KEY: &str = "resource.count";
const FLOOR_MILLI: u16 = 900;
const VALID_FOR_MS: u64 = 21_600_000;

const fn rect(x: i32, y: i32, width: i32, height: i32) -> RecordRect {
    RecordRect {
        x,
        y,
        width,
        height,
    }
}

// The template of step 1 (the list) and of the final screen, step 1's tap, and the region the
// number is read in. For the loop: the dialog's template and its confirm tap, the template of the
// list shown again and the tap that leaves it.
const BUTTON: RecordRect = rect(8, 8, 12, 12);
const NEXT: RecordRect = rect(8, 40, 12, 12);
const TAP: RecordRect = rect(26, 24, 8, 8);
const COUNT: RecordRect = rect(50, 4, 40, 10);
const DIALOG: RecordRect = rect(40, 30, 12, 12);
const CONFIRM: RecordRect = rect(60, 20, 8, 8);
const AGAIN: RecordRect = rect(70, 40, 12, 12);
const LEAVE: RecordRect = rect(30, 50, 8, 8);

// The gray value of a region's top-left pixel that makes the scripted provider read each text.
const READS_25000: u8 = 101;
const READS_31000: u8 = 102;
const READS_2A5: u8 = 104;
const READS_3_OF_5: u8 = 105;
const READS_7: u8 = 106;
const READS: [(u8, &str); 5] = [
    (READS_25000, "25000"),
    (READS_31000, "31000"),
    (READS_2A5, "2a5"),
    (READS_3_OF_5, "3/5"),
    (READS_7, "7"),
];

// Reads the text the top-left pixel of the requested region selects (`READS`), at confidence
// 0.95; any other pixel reads nothing.
#[derive(Debug)]
struct ScriptedOcr;

impl VisionProvider for ScriptedOcr {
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
        let index = (request.region.y as usize * request.frame.width as usize
            + request.region.x as usize)
            * 3;
        let pixel = request.frame.rgb8_pixels.get(index).copied();
        let text = READS
            .iter()
            .find(|(value, _)| Some(*value) == pixel)
            .map_or("", |(_, text)| *text);
        let blocks = if text.is_empty() {
            Vec::new()
        } else {
            vec![OcrProviderTextBlock {
                text: text.to_owned(),
                rect: request.region,
                confidence: Some(0.95),
            }]
        };
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text: text.to_owned(),
            blocks,
            confidence: Some(0.95),
            detection: None,
        })
    }

    // A reading is read as the kernel reads it, by the raw observation of the mark's target
    // (`RecognitionEvaluator::evaluate_ocr_observation`), which refuses a read without the evidence
    // of its execution, and `judge_resource_reading` then gives `provider_failed`. The same answer
    // as `read_text`, with the evidence of one CPU read of the request's model, as the kernel's
    // reading gates' providers give it (`gate_506_loop`'s).
    fn read_text_with_execution_evidence(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderObservation, VisionProviderError> {
        let result = self.read_text(request)?;
        Ok(OcrProviderObservation {
            result,
            execution: Some(OcrProviderExecutionEvidence {
                invocation_id: "reading-ocr".to_owned(),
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
                model_ref: request.model_ref.to_owned(),
                model_sha256: request.model_sha256.to_owned(),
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
        _request: NnProviderRequest<'_>,
    ) -> Result<NnProviderResult, VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "no NN model in this fixture",
        ))
    }
}

// A deterministic generator of neutral gray noise.
struct Noise(u64);

impl Noise {
    // A value in `low..=high`.
    fn between(&mut self, low: u8, high: u8) -> u8 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        low + ((self.0 >> 33) % (u64::from(high - low) + 1)) as u8
    }
}

// A gray image, row-major; it is drawn with equal red, green and blue.
#[derive(Clone)]
struct Gray {
    width: u32,
    height: u32,
    values: Vec<u8>,
}

impl Gray {
    fn from_fn(width: u32, height: u32, mut value: impl FnMut(u32, u32) -> u8) -> Self {
        let mut values = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            for x in 0..width {
                values.push(value(x, y));
            }
        }
        Self {
            width,
            height,
            values,
        }
    }

    fn frame() -> Self {
        Self::from_fn(WIDTH, HEIGHT, |_, _| BACKGROUND)
    }

    // A 12x12 patch of noise, its gray values above every value the provider reads a text by.
    fn noise(seed: u64) -> Self {
        let mut noise = Noise(seed);
        Self::from_fn(12, 12, |_, _| noise.between(110, 255))
    }

    // `image` drawn with its top-left corner at the rectangle's.
    fn draw(mut self, at: RecordRect, image: &Gray) -> Self {
        for row in 0..image.height {
            for column in 0..image.width {
                self.values[((at.y as u32 + row) * self.width + at.x as u32 + column) as usize] =
                    image.values[(row * image.width + column) as usize];
            }
        }
        self
    }

    // The top-left pixel of `region` set to `value`, which selects what the provider reads there.
    fn reads(mut self, region: RecordRect, value: u8) -> Self {
        self.values[(region.y as u32 * self.width + region.x as u32) as usize] = value;
        self
    }

    // The gray value at `(x, y)`.
    fn at(&self, x: u32, y: u32) -> u8 {
        self.values[(y * self.width + x) as usize]
    }

    fn png(&self) -> Vec<u8> {
        png_of(
            &|x, y| [self.at(x, y); 3],
            CaptureBackendName::FixtureSimulation,
        )
    }
}

// The PNG of a 96x64 frame whose pixel at `(x, y)` is `color(x, y)`, encoded as `backend` does.
fn png_of(color: &dyn Fn(u32, u32) -> [u8; 3], backend: CaptureBackendName) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((WIDTH * HEIGHT * 3) as usize);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            pixels.extend(color(x, y));
        }
    }
    Frame::from_pixels(WIDTH, HEIGHT, pixels, PixelFormat::Rgb8, backend)
        .expect("a frame")
        .encode_png_fast()
        .expect("a PNG")
}

// The scene of step 1's screen `image` built here pixel by pixel, apart from the Lab's builder: a
// black canvas with the frame's pixels inside the rectangles `pasted` and nothing else.
fn step_scene(image: &Gray, pasted: &[RecordRect]) -> Vec<u8> {
    let inside = |area: &RecordRect, x: u32, y: u32| {
        let (column, row) = (i64::from(x), i64::from(y));
        column >= i64::from(area.x)
            && row >= i64::from(area.y)
            && column < i64::from(area.x) + i64::from(area.width)
            && row < i64::from(area.y) + i64::from(area.height)
    };
    png_of(
        &|x, y| {
            if pasted.iter().any(|area| inside(area, x, y)) {
                [image.at(x, y); 3]
            } else {
                BLACK
            }
        },
        CaptureBackendName::AdbScreencap,
    )
}

// Step 1's screen: the button, and the number at `COUNT`, which reads what `read` selects.
fn first(read: u8) -> Gray {
    Gray::frame()
        .draw(BUTTON, &Gray::noise(0x0482_0101))
        .reads(COUNT, read)
}

// The final screen: the next mark.
fn second() -> Gray {
    Gray::frame().draw(NEXT, &Gray::noise(0x0482_0102))
}

// The loop's dialog: its title.
fn dialog() -> Gray {
    Gray::frame().draw(DIALOG, &Gray::noise(0x0482_0103))
}

// The list again after the dialog: the button, a mark of its own and the number, which reads
// 25000.
fn again() -> Gray {
    first(READS_25000).draw(AGAIN, &Gray::noise(0x0482_0104))
}

fn template(id: &str, area: RecordRect) -> Value {
    json!({"id": id, "family": "template", "region": area, "search": area})
}

// A reading of the number in 0..=99999.
fn reading(id: &str, fact_key: &str) -> Value {
    json!({
        "id": id,
        "fact_key": fact_key,
        "value": {"type": "unsigned_integer", "min": 0, "max": 99_999},
        "minimum_confidence_milli": FLOOR_MILLI,
        "valid_for_ms": VALID_FOR_MS
    })
}

// An OCR mark of `COUNT` that passes where a digit shows, with `reading` when given.
fn count_mark(id: &str, reading: Option<Value>) -> Value {
    let mut mark = json!({
        "id": id,
        "family": "ocr",
        "region": COUNT,
        "languages": ["en"],
        "timeout_ms": 1000,
        "match_mode": "contains",
        "expected": DIGITS,
        "case_sensitive": false,
        "minimum_confidence": 0.8,
        "model_ref": "neutral-ocr",
        "model_sha256": MODEL_SHA256
    });
    if let Some(reading) = reading {
        mark["reading"] = reading;
    }
    mark
}

fn request(mut value: Value) -> MarkRequest {
    value["schema_version"] = json!(LAB_RECORD_MARK_SCHEMA);
    serde_json::from_value(value).expect("a record mark request")
}

// The entry of `id` in a JSON array of marks.
fn entry(marks: &Value, id: &str) -> Value {
    marks
        .as_array()
        .expect("marks")
        .iter()
        .find(|mark| mark["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("no mark {id} in {marks}"))
}

// The refused marks of a `record_mark_rejected`.
fn rejected_marks(error: LabError) -> Value {
    assert_eq!(error.code, "record_mark_rejected", "{}", error.message);
    error.details.expect("details")["marks"].clone()
}

// A state directory with an active session of `INSTANCE` and its Lab recording of `destination`,
// before any step, with the scripted OCR provider. The lock is dropped before the directory.
struct Recording {
    lock: RecordingLock,
    ocr: LabOcr,
    temp: TempDir,
}

impl Recording {
    fn new(destination: RecordDestination) -> Self {
        let temp = TempDir::new().expect("temporary directory");
        let state = temp.path().join("state");
        fs::create_dir_all(&state).expect("state directory");
        // The session file `record start` writes before the Lab recording is created.
        fs::write(
            old_record_path(&state, INSTANCE),
            serde_json::to_vec(&json!({
                "record_id": RECORD_ID,
                "task_id": TASK_ID,
                "instance": INSTANCE,
                "status": "active",
                "started_at_unix_ms": 1_700_000_000_000_u64
            }))
            .expect("session JSON"),
        )
        .expect("session file");
        let lock = RecordingLock::acquire(&state, INSTANCE, "gate_482_r1", "Lab-CLI")
            .expect("recording lock");
        record_start(
            &lock,
            &RecordStartOptions {
                game: Some("neutral".to_owned()),
                server: Some("test".to_owned()),
                locale: Some("en-US".to_owned()),
                destination,
                ..RecordStartOptions::default()
            },
        )
        .expect("record start");
        Self {
            lock,
            ocr: LabOcr::with_provider(Arc::new(ScriptedOcr)),
            temp,
        }
    }

    fn state(&self) -> PathBuf {
        self.temp.path().join("state")
    }

    // Writes `image` as the frame file `name` on the caller's side and returns its path.
    fn frame(&self, name: &str, image: &Gray) -> String {
        let path = self.temp.path().join(format!("{name}.png"));
        fs::write(&path, image.png()).expect("frame file");
        path.display().to_string()
    }

    fn mark(&self, value: Value) -> Result<MarkOutcome, LabError> {
        record_mark(&self.lock, &request(value), false, &self.ocr)
    }

    fn marked(&self, value: Value) -> Value {
        let outcome = self
            .mark(value)
            .unwrap_or_else(|error| panic!("record mark: {} {:?}", error.code, error.details));
        serde_json::to_value(outcome).expect("outcome JSON")
    }

    // The business: step 1 on `image` with the marks `add` and the tap, step 2 the final screen.
    fn record(&self, image: &Gray, add: Value) {
        self.marked(json!({
            "frame": self.frame("first", image),
            "add": add,
            "click": {"region": TAP}
        }));
        self.marked(json!({
            "frame": self.frame("second", &second()),
            "add": [template("ui/next", NEXT)]
        }));
    }

    fn stop(&self) -> Result<Value, LabError> {
        record_stop(&self.lock, &RecordStopOptions::default(), &self.ocr).map(|outcome| {
            let mut lab = serde_json::to_value(&outcome.lab).expect("lab JSON");
            lab["lab_status"] = json!(outcome.lab_status);
            lab
        })
    }

    fn stopped(&self) -> Value {
        self.stop()
            .unwrap_or_else(|error| panic!("record stop: {} {:?}", error.code, error.details))
    }

    // The session file stopped as the command leaves it, so that the stopped recording takes
    // `record mark` ("Marking after stop").
    fn session_stopped(&self) {
        let path = old_record_path(&self.state(), INSTANCE);
        let mut session: Value =
            serde_json::from_slice(&fs::read(&path).expect("session file")).expect("session");
        session["status"] = json!("stopped");
        fs::write(&path, serde_json::to_vec(&session).expect("session JSON"))
            .expect("session file");
    }

    // The files of the package `record stop` wrote (a template makes it a ZIP).
    fn package(&self, lab: &Value) -> BTreeMap<String, Vec<u8>> {
        let path = lab["path"].as_str().expect("package path");
        let bytes = fs::read(path).expect("package file");
        expand_content_container(&bytes, ContentContainer::Zip, ContainmentLimits::default())
            .expect("package container")
    }

    // The case `id` `record stop` wrote beside the package: its `case.json` and its scene.
    fn case(&self, lab: &Value, id: &str) -> (Value, Vec<u8>) {
        let directory =
            Path::new(lab["cases"]["directory"].as_str().expect("cases directory")).join(id);
        let case = fs::read(directory.join("case.json")).expect("case.json");
        let scene = fs::read(directory.join("scene.png")).expect("scene.png");
        (serde_json::from_slice(&case).expect("case JSON"), scene)
    }

    fn recording_bytes(&self) -> Vec<u8> {
        fs::read(recording_path(&self.state(), RECORD_ID)).expect("recording file")
    }

    fn recording(&self) -> Value {
        serde_json::from_slice(&self.recording_bytes()).expect("recording")
    }
}

fn task_path() -> String {
    format!("resources/operations/{TASK_ID}/task.json")
}

fn task(entries: &BTreeMap<String, Vec<u8>>) -> Value {
    serde_json::from_slice(entries.get(&task_path()).expect("task.json")).expect("task JSON")
}

// A device for the kernel's interpreter (`PreparedContainedTask::run`): each capture shows the
// next of `screens`, the last one again once they are spent; each input performs nothing; every
// trace is kept. Its clock moves only by the run's pauses.
struct Device {
    screens: Vec<Vec<u8>>,
    shown: usize,
    traces: Vec<ContainedTaskTrace>,
    clock: ScriptedClock,
}

impl Device {
    fn showing(screens: Vec<Vec<u8>>) -> Self {
        Self {
            screens,
            shown: 0,
            traces: Vec::new(),
            clock: ScriptedClock::started(),
        }
    }
}

impl ContainedTaskRuntime for Device {
    type Error = &'static str;

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
        let index = self.shown.min(self.screens.len().saturating_sub(1));
        self.shown += 1;
        let png = self.screens.get(index).ok_or("no screen")?.clone();
        Frame::from_png(png, CaptureBackendName::AdbScreencap)
            .map(ObservedFrame::from)
            .map_err(|_| "a screen that does not decode")
    }

    fn input(
        &mut self,
        _action: InputAction,
        _frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
        self.traces.push(trace);
        Ok(())
    }

    fn monotonic_now(&mut self) -> Instant {
        self.clock.now()
    }

    fn pause(&mut self, duration: Duration) {
        self.clock.pause(duration);
    }
}

// The brief's end-to-end item: a reading declared on an OCR mark of step 1, read at the mark on
// its primary frame ("25000") and a sample ("31000"), is kept in recording.json and answered with
// the mark; record stop writes it as the entry task's one resource_readings entry on step 1's page
// with the mark's OCR target; the kernel's admission takes the package, whose reading key is the
// mark's; and the kernel's interpreter, run over step 1's screen and the final screen, succeeds and
// joins one reading: the number 25000 under the mark's key, at or above its floor.
#[test]
fn r1_a_reading_goes_from_its_mark_to_the_kernels_admission_and_reads_its_number() {
    let recording = Recording::new(RecordDestination::Local);
    let declared = reading(READING_ID, FACT_KEY);

    let marked = recording.marked(json!({
        "frame": recording.frame("first", &first(READS_25000)),
        "samples": [recording.frame("sample", &first(READS_31000))],
        "add": [template("ui/button", BUTTON), count_mark(COUNT_MARK, Some(declared.clone()))],
        "click": {"region": TAP}
    }));
    let answered = entry(&marked["marks"], COUNT_MARK);
    assert_eq!(answered["reading"], declared, "{answered}");
    assert_eq!(answered["self_test"]["status"], "passed", "{answered}");
    assert_eq!(answered["self_test"]["frames"], 2, "{answered}");
    let stored = recording.recording();
    assert_eq!(
        entry(&stored["steps"][0]["marks"], COUNT_MARK)["reading"],
        declared
    );
    recording.marked(json!({
        "frame": recording.frame("second", &second()),
        "add": [template("ui/next", NEXT)]
    }));

    let lab = recording.stopped();

    assert_eq!(lab["lab_status"], "generated", "{lab}");
    let entries = recording.package(&lab);
    let task = task(&entries);
    assert_eq!(
        task["resource_readings"],
        json!([{
            "id": READING_ID,
            "fact_key": FACT_KEY,
            "page_id": "step_01",
            "target_id": COUNT_MARK,
            "trim": "whitespace_v1",
            "value": {"type": "unsigned_integer", "min": 0, "max": 99_999},
            "minimum_confidence_milli": FLOOR_MILLI,
            "valid_for_ms": VALID_FOR_MS
        }]),
        "{task}"
    );
    let prepared = admit(&entries, &recording.ocr)
        .unwrap_or_else(|error| panic!("admission: {} {:?}", error.code, error.details));
    assert_eq!(prepared.reading_keys(), [FACT_KEY.to_owned()]);

    let mut device = Device::showing(vec![first(READS_25000).png(), second().png()]);
    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("the run: {error:?}"));

    assert_eq!(outcome.outcome, TaskOutcome::Success, "{outcome:?}");
    let joined = device
        .traces
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::ResourceReadings {
                readings,
                unresolved,
                ..
            } => Some((readings.clone(), unresolved.clone())),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(joined.len(), 1, "{:?}", device.traces);
    let (read, unresolved) = &joined[0];
    assert!(unresolved.is_empty(), "{unresolved:?}");
    assert_eq!(read.len(), 1, "{read:?}");
    assert_eq!(read[0].fact_key, FACT_KEY);
    assert_eq!(read[0].value, 25_000);
    assert_eq!(read[0].declaration.id, READING_ID);
    assert!(read[0].confidence_milli >= FLOOR_MILLI, "{read:?}");
}

// The brief's public-recording item: a public recording whose step 1 reads the number generates;
// the mark's region is withheld from the scenes, as every reading's is, and named with its target
// (`withheld`); step 1's case leaves the mark out, without the page judgement, and pins the button
// (`readings_left_out`); its scene holds the button's pixels and none of the number's.
#[test]
fn r1_a_public_recordings_case_withholds_the_readings_region() {
    let recording = Recording::new(RecordDestination::Public);
    recording.record(
        &first(READS_25000),
        json!([
            template("ui/button", BUTTON),
            count_mark(COUNT_MARK, Some(reading(READING_ID, FACT_KEY)))
        ]),
    );

    let lab = recording.stopped();

    assert_eq!(lab["lab_status"], "generated", "{lab}");
    assert_eq!(
        lab["withheld"],
        json!([{"x": 50, "y": 4, "width": 40, "height": 10, "targets": [COUNT_MARK]}]),
        "{lab}"
    );
    let left_out = lab["readings_left_out"]
        .as_array()
        .expect("readings_left_out");
    assert_eq!(left_out.len(), 1, "{lab}");
    assert_eq!(left_out[0]["case"], "step_01");
    assert_eq!(left_out[0]["targets"], json!([COUNT_MARK]));
    assert_eq!(left_out[0]["page_judged"], false);
    let (case, scene) = recording.case(&lab, "step_01");
    assert_eq!(
        case["expect"],
        json!({"recognize": [{"target": "ui/button", "passed": true}]}),
        "{case}"
    );
    assert!(
        scene == step_scene(&first(READS_25000), &[BUTTON]),
        "the number's pixels are in the scene"
    );
}

// The brief's byte-for-byte item: the same business recorded without the reading keeps no
// `reading` in recording.json (which loads and serialises unchanged) and generates no
// resource_readings; its package is the package with the reading but for that one member and the
// clock's `generated_at_unix_ms`: every other file byte for byte, and the entry task otherwise
// equal.
#[test]
fn r1_a_recording_without_a_reading_is_generated_as_before() {
    let marks = |declared: Option<Value>| {
        json!([
            template("ui/button", BUTTON),
            count_mark(COUNT_MARK, declared)
        ])
    };
    let with = Recording::new(RecordDestination::Local);
    with.record(
        &first(READS_25000),
        marks(Some(reading(READING_ID, FACT_KEY))),
    );
    let without = Recording::new(RecordDestination::Local);
    without.record(&first(READS_25000), marks(None));

    let stored = without.recording();
    let mark = entry(&stored["steps"][0]["marks"], COUNT_MARK);
    assert!(mark.get("reading").is_none(), "{mark}");
    let loaded: LabRecording =
        serde_json::from_slice(&without.recording_bytes()).expect("the recording loads");
    assert_eq!(
        serde_json::to_value(&loaded).expect("the recording serialises"),
        stored
    );
    let read = with.package(&with.stopped());
    let plain = without.package(&without.stopped());

    assert!(task(&plain).get("resource_readings").is_none());
    assert_eq!(
        read.keys().collect::<Vec<_>>(),
        plain.keys().collect::<Vec<_>>()
    );
    let task_file = task_path();
    for (name, bytes) in &plain {
        if *name != task_file {
            assert!(read.get(name) == Some(bytes), "{name} differs");
        }
    }
    let unclocked = |mut task: Value| {
        if let Some(provenance) = task["provenance"].as_object_mut() {
            provenance.remove("generated_at_unix_ms");
        }
        task
    };
    let mut with_task = task(&read);
    assert!(
        with_task
            .as_object_mut()
            .expect("the task")
            .remove("resource_readings")
            .is_some()
    );
    assert_eq!(unclocked(with_task), unclocked(task(&plain)));
}

// The brief's refusals: a fact key outside `resource.` and `inventory.` is the contract crate's
// declaration rule, validation_failed naming its code; beside the recording's readings an id or a
// fact key it already holds, and a 17th reading, are record_mark_rejected (reason reading_invalid,
// the contract crate's code); each time nothing is written.
#[test]
fn r1_each_reading_rule_is_refused_with_the_contracts_code() {
    let recording = Recording::new(RecordDestination::Local);
    let before = recording.recording_bytes();
    let step_one =
        |add: Value| json!({"frame": recording.frame("first", &first(READS_25000)), "add": add});

    let error = recording
        .mark(step_one(json!([
            template("ui/button", BUTTON),
            count_mark(COUNT_MARK, Some(reading(READING_ID, "account.count")))
        ])))
        .expect_err("a key outside resource. and inventory.");
    assert_eq!(error.code, "validation_failed", "{}", error.message);
    let details = error.details.expect("details");
    assert_eq!(details["mark"], COUNT_MARK, "{details}");
    assert_eq!(
        details["reading_code"], "resource_reading_fact_key_invalid",
        "{details}"
    );
    assert_eq!(recording.recording_bytes(), before, "nothing is written");

    recording.marked(step_one(json!([
        template("ui/button", BUTTON),
        count_mark(
            "ocr/count_01",
            Some(reading("count_01", "resource.count_01"))
        )
    ])));
    let after_one = recording.recording_bytes();
    for (mark, declared, code) in [
        (
            "ocr/same_id",
            reading("count_01", "resource.other"),
            "resource_reading_id_duplicate",
        ),
        (
            "ocr/same_key",
            reading("other", "resource.count_01"),
            "resource_reading_fact_key_duplicate",
        ),
    ] {
        let error = recording
            .mark(json!({"step": 1, "add": [count_mark(mark, Some(declared))]}))
            .expect_err("a reading the recording holds already");
        let refused = entry(&rejected_marks(error), mark);
        assert_eq!(refused["reason"], "reading_invalid", "{refused}");
        assert_eq!(refused["reading_code"], code, "{refused}");
        assert_eq!(recording.recording_bytes(), after_one, "nothing is written");
    }

    let more = (2..=16)
        .map(|index| {
            count_mark(
                &format!("ocr/count_{index:02}"),
                Some(reading(
                    &format!("count_{index:02}"),
                    &format!("resource.count_{index:02}"),
                )),
            )
        })
        .collect::<Vec<_>>();
    recording.marked(json!({"step": 1, "add": more}));
    let after_sixteen = recording.recording_bytes();
    let error = recording
        .mark(json!({"step": 1, "add": [
            count_mark("ocr/count_17", Some(reading("count_17", "resource.count_17")))
        ]}))
        .expect_err("a 17th reading");
    let refused = entry(&rejected_marks(error), "ocr/count_17");
    assert_eq!(refused["reason"], "reading_invalid", "{refused}");
    assert_eq!(
        refused["reading_code"], "resource_readings_count_invalid",
        "{refused}"
    );
    assert_eq!(
        recording.recording_bytes(),
        after_sixteen,
        "nothing is written"
    );
}

// The brief's parse failure: a frame whose text the reading's value does not parse ("2a5", which
// passes the mark's own `contains` a digit) refuses the batch with reading_unread and the kernel's
// reading_problem, on the primary frame and on a sample alike; a number outside the declared range
// is out_of_range; nothing is written.
#[test]
fn r1_a_reading_that_does_not_parse_on_a_live_frame_is_refused() {
    let recording = Recording::new(RecordDestination::Local);
    let before = recording.recording_bytes();
    let mut narrow = reading(READING_ID, FACT_KEY);
    narrow["value"]["max"] = json!(20_000);
    for (primary, samples, declared, frame_id, problem) in [
        (
            READS_2A5,
            Vec::new(),
            reading(READING_ID, FACT_KEY),
            "f0001",
            "invalid_integer",
        ),
        (
            READS_25000,
            vec![READS_2A5],
            reading(READING_ID, FACT_KEY),
            "f0002",
            "invalid_integer",
        ),
        (READS_25000, Vec::new(), narrow, "f0001", "out_of_range"),
    ] {
        let samples = samples
            .iter()
            .enumerate()
            .map(|(index, read)| recording.frame(&format!("sample_{index}"), &first(*read)))
            .collect::<Vec<_>>();
        let error = recording
            .mark(json!({
                "frame": recording.frame("first", &first(primary)),
                "samples": samples,
                "add": [template("ui/button", BUTTON), count_mark(COUNT_MARK, Some(declared))],
                "click": {"region": TAP}
            }))
            .expect_err("a reading that gives no number");
        let marks = rejected_marks(error);
        assert_eq!(marks.as_array().map(Vec::len), Some(1), "{marks}");
        let refused = entry(&marks, COUNT_MARK);
        assert_eq!(refused["reason"], "reading_unread", "{refused}");
        assert_eq!(refused["frame_id"], frame_id, "{refused}");
        assert_eq!(refused["reading_problem"], problem, "{refused}");
        assert_eq!(recording.recording_bytes(), before, "nothing is written");
    }
}

// Fix round 1: a mark that declares a reading stays a mark its page requires, so an `expected`
// that is the number it read (exact, or contained, "25000" on "25000") is refused with
// reading_expected_is_read_text on the frame, naming neither text nor value, nothing written; a
// fixed text beside the number ("/" of "3/5") and the ten digits on a one-digit number ("7") are
// taken.
#[test]
fn r1_a_reading_whose_page_requires_the_number_it_read_is_refused() {
    let recording = Recording::new(RecordDestination::Local);
    let before = recording.recording_bytes();
    for match_mode in ["exact", "contains"] {
        let mut mark = count_mark(COUNT_MARK, Some(reading(READING_ID, FACT_KEY)));
        mark["match_mode"] = json!(match_mode);
        mark["expected"] = json!(["25000"]);
        let error = recording
            .mark(json!({
                "frame": recording.frame("first", &first(READS_25000)),
                "add": [template("ui/button", BUTTON), mark],
                "click": {"region": TAP}
            }))
            .expect_err("an expected that is the number read");
        let marks = rejected_marks(error);
        assert_eq!(marks.as_array().map(Vec::len), Some(1), "{marks}");
        let refused = entry(&marks, COUNT_MARK);
        assert_eq!(
            refused["reason"], "reading_expected_is_read_text",
            "{match_mode}: {refused}"
        );
        assert_eq!(refused["frame_id"], "f0001", "{refused}");
        assert!(!refused.to_string().contains("25000"), "{refused}");
        assert_eq!(recording.recording_bytes(), before, "nothing is written");
    }

    let mut fraction = reading(READING_ID, FACT_KEY);
    fraction["value"] =
        json!({"type": "unsigned_integer", "min": 0, "max": 99, "format": "current_capacity"});
    let mut beside = count_mark(COUNT_MARK, Some(fraction));
    beside["expected"] = json!(["/"]);
    for (read, mark) in [
        (READS_3_OF_5, beside),
        (
            READS_7,
            count_mark(COUNT_MARK, Some(reading(READING_ID, FACT_KEY))),
        ),
    ] {
        let taken = Recording::new(RecordDestination::Local);
        let marked = taken.marked(json!({
            "frame": taken.frame("first", &first(read)),
            "add": [template("ui/button", BUTTON), mark],
            "click": {"region": TAP}
        }));
        assert_eq!(
            entry(&marked["marks"], COUNT_MARK)["self_test"]["status"],
            "passed",
            "{marked}"
        );
    }
}

// The brief's loop item: on a stopped recording whose loop runs over steps 1 and 2, step 3 takes
// the loop page and generates none of its own marks, so a reading marked there is refused
// (reading_on_loop_page); once the loop is given up the same mark is taken, and declaring the loop
// again is refused because a mark of step 3 declares a reading (record_mark_in_use, naming it);
// each time nothing is written.
#[test]
fn r1_the_step_that_takes_the_loop_page_declares_no_reading() {
    let recording = Recording::new(RecordDestination::Local);
    for (name, image, add, click) in [
        (
            "list",
            first(READS_25000),
            template("ui/button", BUTTON),
            Some(TAP),
        ),
        (
            "dialog",
            dialog(),
            template("ui/dialog", DIALOG),
            Some(CONFIRM),
        ),
        ("again", again(), template("ui/again", AGAIN), Some(LEAVE)),
        ("next", second(), template("ui/next", NEXT), None),
    ] {
        let mut value = json!({"frame": recording.frame(name, &image), "add": [add]});
        if let Some(click) = click {
            value["click"] = json!({"region": click});
        }
        recording.marked(value);
    }
    let lab = recording.stopped();
    assert_eq!(lab["lab_status"], "generated", "{lab}");
    recording.session_stopped();
    let declared = json!({"loop": {"first": 1, "last": 2, "rounds_at_most": 5,
                                   "round_ms": 20_000, "continue": "ui/button"}});
    recording.marked(declared.clone());
    let with_loop = recording.recording_bytes();
    let on_step_three = json!({"step": 3, "add": [
        count_mark(COUNT_MARK, Some(reading(READING_ID, FACT_KEY)))
    ]});

    let error = recording
        .mark(on_step_three.clone())
        .expect_err("a reading on the step that takes the loop page");
    let refused = entry(&rejected_marks(error), COUNT_MARK);
    assert_eq!(refused["reason"], "reading_on_loop_page", "{refused}");
    assert_eq!(refused["step"], 3, "{refused}");
    assert_eq!(refused["loop_first"], 1, "{refused}");
    assert_eq!(recording.recording_bytes(), with_loop, "nothing is written");

    recording.marked(json!({"remove_loop": true}));
    let marked = recording.marked(on_step_three);
    assert_eq!(
        entry(&marked["marks"], COUNT_MARK)["self_test"]["status"],
        "passed",
        "{marked}"
    );
    let with_reading = recording.recording_bytes();
    let error = recording
        .mark(declared)
        .expect_err("a loop whose step after its last holds a reading");
    assert_eq!(error.code, "record_mark_in_use", "{}", error.message);
    let details = error.details.expect("details");
    assert_eq!(details["step"], 3, "{details}");
    assert_eq!(details["marks"], json!([COUNT_MARK]), "{details}");
    assert_eq!(
        recording.recording_bytes(),
        with_reading,
        "nothing is written"
    );
}

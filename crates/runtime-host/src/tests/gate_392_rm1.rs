// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 RM-1 in the host (`contracts/runtime-config.md`, "A second comparison on a
//! resampled frame"; the coordinator's rulings of 12-06, item 8 and test 10): every place the host
//! prepares a package reads the switch `execution.smoothed_retry.enabled` in effect, with the
//! instance's template allowance, so an instruction that changes it while the Runtime runs takes
//! effect at the next run.
//!
//! A synthetic `neutral` game, server `test`, one instance whose device shows 320x180 frames of a
//! 160x90 package, each base pixel a 2x2 block, which the frame gate brings back to the base
//! exactly (a pure scale): mid gray, the page `home`'s mark (the first colour, base (0, 0) 2x2)
//! before any input and `terminal`'s (the second) after one, and at base (40, 20) a 10x10 texture
//! as a resampled frame softens it (the RM-1 kernel gate's texture smoothed once, its bytes below).
//! The package's one operation from `home` to `terminal` is a `target_center` click on the template
//! `icon` (the texture as it is, `ccoeff_normed`, searched in (36, 16) 20x18 at 0.75) its guard
//! found (`verify_template`). As it is the texture scores about 0.61 there, smoothed about 0.90.
//! The instance runs no recovery ladder, so a refused run changes nothing else.

use super::*;
use actingcommand_contract::{ConfigSettingChange, RuntimeConfigManifest};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use serde_json::{Value, json};

const ALIAS: &str = "neutral.handset";
const GAME: &str = "neutral";
/// The package's base and the device's frames, twice its size.
const BASE: (usize, usize) = (160, 90);
const DEVICE: (u32, u32) = (320, 180);
const HOME: [u8; 3] = [255, 0, 0];
const TERMINAL: [u8; 3] = [0, 255, 0];
const BACKGROUND: [u8; 3] = [128, 128, 128];
pub(super) const SIDE: usize = 10;
const TEXTURE_AT: (usize, usize) = (40, 20);
const GUARD_REFUSED: &str = "contained_task_guard_refused";
pub(super) const SWITCH: &str = "execution.smoothed_retry.enabled";
/// The device-state sampler's interval and fact lifetime: an hour, so no sample reads the device
/// while the test runs.
const QUIET_MS: u64 = 3_600_000;

/// The template's texture.
fn texture(x: usize, y: usize) -> u8 {
    (40 + (x * 53 + y * 97 + (x * y % 7) * 29 + ((x + 2 * y) % 5) * 41) % 176) as u8
}

/// The texture smoothed once by the RM-1 kernel (σ 1, radius 3, 16.16 fixed point), row by row:
/// computed off the repository by the kernel's reference arithmetic, and by the kernel itself in
/// the execution kernel's RM-1 gate.
pub(super) const SOFTENED: [u8; SIDE * SIDE] = [
    69, 97, 110, 117, 110, 98, 94, 100, 109, 132, //
    81, 114, 131, 133, 118, 102, 100, 106, 110, 125, //
    112, 139, 150, 141, 121, 109, 114, 115, 109, 110, //
    151, 156, 157, 143, 126, 120, 121, 119, 116, 114, //
    162, 144, 142, 136, 130, 127, 121, 119, 127, 133, //
    153, 128, 128, 135, 139, 138, 127, 122, 133, 137, //
    150, 126, 127, 136, 140, 143, 137, 129, 129, 119, //
    147, 123, 120, 128, 135, 142, 138, 129, 129, 117, //
    143, 118, 106, 116, 135, 146, 136, 128, 141, 139, //
    143, 119, 98, 107, 136, 147, 131, 125, 151, 164, //
];

/// The template's PNG: its texture in gray.
pub(super) fn template_png() -> Vec<u8> {
    let pixels = (0..SIDE)
        .flat_map(|y| (0..SIDE).map(move |x| texture(x, y)))
        .flat_map(|value| [value; 3])
        .collect::<Vec<_>>();
    Frame::from_pixels(
        SIDE as u32,
        SIDE as u32,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("the template image")
    .png_for_artifact()
    .expect("the template's PNG")
}

/// The base pixel at (`x`, `y`): the page's mark, the softened texture or mid gray.
fn base_pixel(x: usize, y: usize, page: [u8; 3]) -> [u8; 3] {
    let (left, top) = TEXTURE_AT;
    if x < 2 && y < 2 {
        page
    } else if (left..left + SIDE).contains(&x) && (top..top + SIDE).contains(&y) {
        [SOFTENED[(y - top) * SIDE + x - left]; 3]
    } else {
        BACKGROUND
    }
}

/// A device's state whose frames are the module header's: every device pixel the base pixel it
/// draws, `home`'s before any input and `terminal`'s after one.
fn device_state() -> Arc<FakeState> {
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some(DEVICE);
    let row = DEVICE.0 as usize;
    *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
        move |_capture: usize, inputs: usize| -> Vec<(usize, [u8; 3])> {
            let page = if inputs > 0 { TERMINAL } else { HOME };
            (0..DEVICE.1 as usize)
                .flat_map(|y| (0..row).map(move |x| (y * row + x, base_pixel(x / 2, y / 2, page))))
                .collect()
        },
    ));
    state
}

fn instance_text(instance: InstanceId) -> String {
    match serde_json::to_value(instance).expect("an instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// The configuration manifest actingd assembles over the defaults file for the one instance; the
/// file names no switch, so it has the defaults file's (off), and the instance runs no recovery
/// ladder.
fn manifest(instance: InstanceId) -> RuntimeConfigManifest {
    let id = instance_text(instance);
    let file = json!({
        "device_state": {"sample_interval_ms": QUIET_MS, "fact_ttl_ms": QUIET_MS},
        "instances": [{"instance_id": id, "stuck_recovery": false}],
    });
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        std::slice::from_ref(&id),
        &defaults,
        &file,
        &|_| None,
    )
    .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// The package of the module header.
fn package() -> Vec<u8> {
    let space = json!({"width": BASE.0, "height": BASE.1});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.test.rm1",
        "execution_mode": "navigable_route",
        "game": GAME,
        "server": "test",
        "resolution": space,
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 20_000,
        "timeout_ms": 30_000,
        "max_steps": 2
    });
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": GAME,
        "server_scope": ["test"],
        "coordinate_space": space,
        "entry_page": "home",
        "target_page": "terminal",
        "operations": [{
            "id": "press_icon", "from": "home", "to": "terminal",
            "click": {"kind": "target_center", "target_id": "icon"},
            "guard": {"page_id": "home", "target_id": "icon",
                      "expected_rect": {"x": 0, "y": 0, "width": BASE.0, "height": BASE.1},
                      "verify_template": "icon"}
        }]
    });
    let mark = json!({"x": 0, "y": 0, "width": 1, "height": 1});
    let (left, top) = TEXTURE_AT;
    let recognition = json!({
        "schema_version": "0.7",
        "game": GAME,
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0, "match_metric": "ccoeff_normed"},
        "targets": [
            {"type": "color", "id": "page/home", "region": mark, "expected": HOME},
            {"type": "color", "id": "page/terminal", "region": mark, "expected": TERMINAL},
            {"type": "template", "id": "icon", "template_path": "recognition/assets/icon.png",
             "region": {"x": left - 4, "y": top - 4, "width": SIDE + 10, "height": SIDE + 8},
             "threshold": 0.75}
        ]
    });
    let pages = json!({
        "schema_version": "0.3",
        "pages": [
            {"id": "neutral/home", "required": ["page/home"], "optional": ["icon"],
             "forbidden": []},
            {"id": "neutral/terminal", "required": ["page/terminal"], "optional": [],
             "forbidden": []}
        ]
    });
    let json_bytes = |value: &Value| serde_json::to_vec(value).expect("package JSON");
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, contents) in [
        ("control.json", json_bytes(&control)),
        (
            "resources/manifest.json",
            json_bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", json_bytes(&task)),
        (
            "resources/recognition/neutral.test.pack.json",
            json_bytes(&recognition),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            json_bytes(&pages),
        ),
        ("resources/recognition/assets/icon.png", template_png()),
    ] {
        zip.start_file(path, options).expect("package entry");
        zip.write_all(&contents).expect("package content");
    }
    zip.finish().expect("finish package").into_inner()
}

/// Runs the package written at `path` on the instance and answers its receipt.
fn run(host: &RuntimeHost, path: &Path) -> RuntimeReceipt {
    let task_request = ContainedTaskRequest::new(path.display().to_string()).expect("task request");
    let mut client = TestClient::connect(host);
    client
        .stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .expect("receipt timeout");
    let request = client.request(RuntimeOperation::run_contained_task(
        ALIAS,
        client.ids.mint_holder_id().expect("holder"),
        task_request,
    ));
    client.send(&request)
}

/// Sets the switch to `enabled` in one instruction.
fn configure(host: &RuntimeHost, enabled: bool) {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let receipt = host
        .process_request_for_test(
            &runtime_request(
                &ids,
                RuntimeOperation::ConfigureSettings {
                    expected_version: None,
                    changes: vec![ConfigSettingChange {
                        key: SWITCH.to_owned(),
                        value: Some(json!(enabled)),
                    }],
                },
            ),
            ConnectionId::new(392).expect("connection"),
        )
        .expect("configure receipt");
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
}

/// A run on a resampled frame with the switch off, as a configuration file that does not name it
/// has it (fix round 1, item 20): the softened texture does not reach 0.75 as it is, so the guard
/// refuses (`contained_task_guard_refused`) with no input. An instruction turns the switch on while
/// the Runtime runs, and the next run, prepared after it, finds the texture by the second
/// comparison: its guard passes, its one tap lands and the run completes.
#[test]
fn rm1_t10_a_run_on_a_resampled_frame_follows_the_switch_an_instruction_sets_while_it_runs() {
    let temp = TempDir::new().expect("tempdir");
    let state = device_state();
    let instance = instance_id();
    let host = RuntimeHost::start(
        config(&temp).with_config_manifest(manifest(instance)),
        Arc::new(FakeProvider::from_entries([(
            ALIAS.to_owned(),
            instance,
            Arc::clone(&state),
        )])),
    )
    .expect("runtime host with one instance");
    let path = temp.path().join("rm1.zip");
    fs::write(&path, package()).expect("write the package");

    let off = run(&host, &path);
    let inputs_while_off = state.input_count.load(Ordering::Acquire);
    configure(&host, true);
    let on = run(&host, &path);
    host.close().expect("close runtime host");

    assert_eq!(off.state(), RuntimeReceiptState::Failed, "{off:?}");
    assert_eq!(off.outcome().code().as_str(), GUARD_REFUSED);
    assert_eq!(inputs_while_off, 0, "no input with the switch off");

    assert_eq!(on.state(), RuntimeReceiptState::Completed, "{on:?}");
    assert_eq!(state.input_count.load(Ordering::Acquire), 1);
}

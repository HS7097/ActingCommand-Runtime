// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 DA-V in the host (`contracts/runtime-config.md`, "Template variants";
//! `contracts/package-reference.md`, "Template variants"; the coordinator's rulings of 12-06, item
//! 8): every place the host prepares a package for an instance hands it the instance's template
//! variants in effect, read with its template allowance, so the same package reads its templates
//! per instance.
//!
//! A synthetic `neutral` game, server `test`, two instances on one host whose devices show the same
//! 160x90 frames: the page `home` (its mark (0, 0, 1, 1) the first colour) before any input and
//! `terminal` (the second colour) after one, the icon at (40, 20), 16 pixels a side, four flat
//! quadrants bright at the top left and the bottom right, and the plate at (100, 20), 16 pixels a
//! side, horizontal stripes. One package: `home` requires its mark and the template `plate`; its
//! one operation from `home` to `terminal` is a `target_center` click on the template `icon` its
//! guard found (`verify_template`). The package's icon template is the quadrants dark at the top
//! left, which the frames' icon does not match (`ccorr_normed` about 0.26 where it lies, threshold
//! 0.9); its variant `phone` holds the frames' icon; no variant holds the plate. Neither instance
//! runs a recovery ladder (`stuck_recovery` false), so a refused run changes nothing else.

use super::*;
use actingcommand_contract::{ConfigSettingChange, RuntimeConfigManifest};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use serde_json::{Value, json};

/// The instance whose entry names the variant `phone`.
const PHONE: &str = "neutral.phone";
/// The instance whose entry names none.
const PLAIN: &str = "neutral.plain";
const GAME: &str = "neutral";
const SIZE: (u32, u32) = (160, 90);
/// The colours of `home` (before any input) and `terminal` (after one) in the 3x3 top-left block.
const HOME: [u8; 3] = [255, 0, 0];
const TERMINAL: [u8; 3] = [0, 255, 0];
const SIDE: usize = 16;
const ICON_AT: (usize, usize) = (40, 20);
const PLATE_AT: (usize, usize) = (100, 20);
const DARK: [u8; 3] = [30, 30, 30];
const BRIGHT: [u8; 3] = [230, 230, 230];
const GUARD_REFUSED: &str = "contained_task_guard_refused";
/// The device-state sampler's interval and fact lifetime: an hour, so no sample reads the device
/// while the test runs.
const QUIET_MS: u64 = 3_600_000;

/// Four flat quadrants, bright at the top left and the bottom right when `bright_first`.
fn quadrants(bright_first: bool) -> impl Fn(usize, usize) -> [u8; 3] {
    move |across, down| {
        if ((across < SIDE / 2) == (down < SIDE / 2)) == bright_first {
            BRIGHT
        } else {
            DARK
        }
    }
}

/// Horizontal stripes two pixels high, dark first.
fn stripes(_across: usize, down: usize) -> [u8; 3] {
    if (down / 2).is_multiple_of(2) {
        DARK
    } else {
        BRIGHT
    }
}

/// A `SIDE` x `SIDE` PNG of `draw`.
fn image(draw: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(SIDE * SIDE * 3);
    for down in 0..SIDE {
        for across in 0..SIDE {
            pixels.extend_from_slice(&draw(across, down));
        }
    }
    Frame::from_pixels(
        SIDE as u32,
        SIDE as u32,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("the image")
    .png_for_artifact()
    .expect("the image's PNG")
}

/// A device's state whose frames are the module header's.
fn device_state() -> Arc<FakeState> {
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some(SIZE);
    let row = SIZE.0 as usize;
    *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
        move |_capture: usize, inputs: usize| -> Vec<(usize, [u8; 3])> {
            let page = if inputs > 0 { TERMINAL } else { HOME };
            let mut pixels = (0..3)
                .flat_map(move |line| (0..3).map(move |column| (line * row + column, page)))
                .collect::<Vec<_>>();
            let icon = quadrants(true);
            for down in 0..SIDE {
                for across in 0..SIDE {
                    let (left, top) = ICON_AT;
                    pixels.push(((top + down) * row + left + across, icon(across, down)));
                    let (left, top) = PLATE_AT;
                    pixels.push(((top + down) * row + left + across, stripes(across, down)));
                }
            }
            pixels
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

/// The configuration manifest actingd assembles over the defaults file for `entries`, each an
/// instance's id and its entry's `execution.template_variants` when it names them; no instance
/// runs a recovery ladder.
fn manifest(entries: &[(InstanceId, Option<Value>)]) -> RuntimeConfigManifest {
    let ids = entries
        .iter()
        .map(|(instance, _)| instance_text(*instance))
        .collect::<Vec<_>>();
    let instances = entries
        .iter()
        .zip(&ids)
        .map(|((_, variants), id)| {
            let mut entry = json!({"instance_id": id, "stuck_recovery": false});
            if let Some(variants) = variants {
                entry["execution"] = json!({"template_variants": variants});
            }
            entry
        })
        .collect::<Vec<_>>();
    let file = json!({
        "device_state": {"sample_interval_ms": QUIET_MS, "fact_ttl_ms": QUIET_MS},
        "instances": instances,
    });
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(&mechanism_rows(), &ids, &defaults, &file, &|_| None)
        .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// The package of the module header, with the icon's variant `phone`.
fn package() -> Vec<u8> {
    let space = json!({"width": SIZE.0, "height": SIZE.1});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.test.da_v",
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
                      "expected_rect": {"x": 0, "y": 0, "width": SIZE.0, "height": SIZE.1},
                      "verify_template": "icon"}
        }]
    });
    let mark = json!({"x": 0, "y": 0, "width": 1, "height": 1});
    let around = |(left, top): (usize, usize)| json!({"x": left - 4, "y": top - 4, "width": SIDE + 8, "height": SIDE + 8});
    let recognition = json!({
        "schema_version": "0.7",
        "game": GAME,
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            {"type": "color", "id": "page/home", "region": mark, "expected": HOME},
            {"type": "color", "id": "page/terminal", "region": mark, "expected": TERMINAL},
            {"type": "template", "id": "icon", "template_path": "recognition/assets/icon.png",
             "region": around(ICON_AT), "threshold": 0.9},
            {"type": "template", "id": "plate", "template_path": "recognition/assets/plate.png",
             "region": around(PLATE_AT), "threshold": 0.9}
        ]
    });
    let pages = json!({
        "schema_version": "0.3",
        "pages": [
            {"id": "neutral/home", "required": ["page/home", "plate"], "optional": ["icon"],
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
        (
            "resources/recognition/assets/icon.png",
            image(quadrants(false)),
        ),
        ("resources/recognition/assets/plate.png", image(stripes)),
        (
            "resources/template_variants/phone/recognition/assets/icon.png",
            image(quadrants(true)),
        ),
    ] {
        zip.start_file(path, options).expect("package entry");
        zip.write_all(&contents).expect("package content");
    }
    zip.finish().expect("finish package").into_inner()
}

/// Runs the package written at `path` on `alias` and answers its receipt.
fn run(host: &RuntimeHost, alias: &str, path: &Path) -> RuntimeReceipt {
    let task_request = ContainedTaskRequest::new(path.display().to_string()).expect("task request");
    let mut client = TestClient::connect(host);
    client
        .stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .expect("receipt timeout");
    let request = client.request(RuntimeOperation::run_contained_task(
        alias,
        client.ids.mint_holder_id().expect("holder"),
        task_request,
    ));
    client.send(&request)
}

/// Sets (`Some`) or clears (`None`) the template variants of `instance` in one instruction.
fn configure(host: &RuntimeHost, instance: InstanceId, variants: Option<Value>) {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let receipt = host
        .process_request_for_test(
            &runtime_request(
                &ids,
                RuntimeOperation::ConfigureSettings {
                    expected_version: None,
                    changes: vec![ConfigSettingChange {
                        key: format!(
                            "instance.{}.execution.template_variants",
                            instance_text(instance)
                        ),
                        value: variants,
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

/// The one package on two instances of one host. The instance whose entry names `phone` finds the
/// icon through the variant's image on a frame where the template itself is not found: its guard
/// passes, its one tap lands and the run completes, `home` matched through the plate, which no
/// variant holds and which was read at its own path. The instance that names none prepares the
/// same package reading the template: its guard refuses (`contained_task_guard_refused`) with no
/// input. An instruction then sets `phone` on that instance while the Runtime runs, and its next
/// run, prepared after it, completes with its one tap.
#[test]
fn da_v_the_same_package_reads_each_instances_own_variants_and_an_instruction_takes_effect_next() {
    let temp = TempDir::new().expect("tempdir");
    let phone_state = device_state();
    let plain_state = device_state();
    let phone = instance_id();
    let plain = instance_id();
    let host = RuntimeHost::start(
        config(&temp)
            .with_config_manifest(manifest(&[(phone, Some(json!(["phone"]))), (plain, None)])),
        Arc::new(FakeProvider::from_entries([
            (PHONE.to_owned(), phone, Arc::clone(&phone_state)),
            (PLAIN.to_owned(), plain, Arc::clone(&plain_state)),
        ])),
    )
    .expect("runtime host with two instances");
    let path = temp.path().join("variants.zip");
    fs::write(&path, package()).expect("write the package");

    let declared = run(&host, PHONE, &path);
    let undeclared = run(&host, PLAIN, &path);
    let plain_inputs_before = plain_state.input_count.load(Ordering::Acquire);
    configure(&host, plain, Some(json!(["phone"])));
    let set_online = run(&host, PLAIN, &path);
    host.close().expect("close runtime host");

    assert_eq!(
        declared.state(),
        RuntimeReceiptState::Completed,
        "{declared:?}"
    );
    assert_eq!(phone_state.input_count.load(Ordering::Acquire), 1);

    assert_eq!(
        undeclared.state(),
        RuntimeReceiptState::Failed,
        "{undeclared:?}"
    );
    assert_eq!(undeclared.outcome().code().as_str(), GUARD_REFUSED);
    assert_eq!(plain_inputs_before, 0, "no input without the variant");

    assert_eq!(
        set_online.state(),
        RuntimeReceiptState::Completed,
        "{set_online:?}"
    );
    assert_eq!(plain_state.input_count.load(Ordering::Acquire), 1);
}

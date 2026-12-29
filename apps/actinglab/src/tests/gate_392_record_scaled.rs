// SPDX-License-Identifier: AGPL-3.0-only

// The owner's direction of 12-20 (the 16:9 half of DA-5; the coordinator's rulings of 12-20 on
// recording on a scaled display, items 3 to 6 and 11; `contracts/lab-recording.md`, "A recording's
// size"): `record start` on a display the Runtime last observed at a pure scale of the base size,
// and `observe --capture --record`'s judgement of a projection the Runtime made on a translation's
// scale frame.
// - `record_scaled_start_without_a_game_starts_nothing`: the Runtime knows the instance's display
//   at 1920x1080 and the recording names no game: `record start` fails `record_game_missing` with
//   the display's size and the base size after the handshake and the display read alone, nothing
//   asked of the scheduling, and nothing written but the recording lock's own files. Also the
//   explicit frame's syntax, connection, size, game and revision requirements.
// - `record_scaled_start_asks_the_rule_and_starts_on_a_pure_scale`: with `--game neutral` the start
//   asks the Runtime how it maps a frame of 1920x1080 of the instance for the game on the base
//   1280x720 (`DisplayRuleView`, on the same connection) and, answered a pure scale, holds the
//   instance as before, its answer naming the display last observed. The explicit frame starts
//   on both phone backends; a later failed check under --force leaves that start's hold alone.
// - `record_scaled_start_refuses_a_translation_and_a_rule_it_cannot_ask`: answered a translation,
//   the start fails `display_map_unresolved` (`translation_unsupported`); a request the Runtime
//   denies, with the denial's code; each after the display read and the question alone, nothing
//   asked of the scheduling and nothing written. An explicit frame needs a pure scale and its
//   own phone rotation even if an ordinary question would accept the map.
// - `record_scaled_a_recorded_observation_on_a_translation_is_refused`: a device frame of 1334x750
//   whose projection is on a scale frame of 1281x720 is refused `display_map_unresolved`
//   (`translation_unsupported`) with the frame's and the base's sizes; one projected on the base,
//   and any frame of the base size, passes.
// - `record_scaled_the_question_names_its_frame_where_the_runtime_takes_it` (since 0.12.198;
//   `contracts/display-adapter.md` section 11): the question about a frame whose identity the
//   caller has names it (`frame_id`, no rotation) to a Runtime whose installation declares
//   `runtime-client` 45, and is the question of before to one that declares 44. On a fresh
//   capture both the question and the recorded picture must be of the second observation.
// Synthetic neutral answers, temporary roots, a scripted Runtime on loopback; no device, no clock,
// no sleep.

use super::gate_392_da5cd::{DISPLAY_READ, display_known};
use super::gate_463_s17::{INSTANCE, Place, RECORD_ID, instance, operations, paused, status, wire};
use super::*;
use crate::cli_module::authoring;
use actingcommand_contract::{
    CaptureRotation, CaptureRotationObservation, CaptureRotationSource, CaptureSequence,
    CaptureSequenceSpec, DisplayMapKind, DisplayRuleSource, DisplayRuleView, ReadonlyObservation,
    RuntimeErrorCode, RuntimeErrorProjection, RuntimeOperation, RuntimeReceiptState,
    RuntimeRequest, RuntimeResult,
};
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedConnectionRecord, ScriptedRuntime,
};

/// The operation of the start's question, as the wire spells it.
const RULE_VIEW: &str = "display_rule_view";
const GAME: &str = "neutral";
const PHONE_FRAME: &str = "frame_0000000000000001000000000000002a";

/// The installation for the existing scripted Runtime, declaring `runtime-client` up to `client`.
fn installation(files: &TempDir, place: &Place, client: u64) -> authoring::test_place::Guard {
    let program = files.path().join("runtime");
    fs::create_dir_all(&program).expect("the Runtime's folder");
    let manifest = json!({"interfaces": super::gate_392_lab_live_rule::declaration(client)});
    fs::write(program.join("BUILD-MANIFEST.json"), manifest.to_string())
        .expect("write the Runtime manifest");
    let config = json!({"state_root": place.runtime()});
    fs::write(files.path().join("actingd.config.json"), config.to_string())
        .expect("write the configuration");
    authoring::test_place::set(program.join("actinglab.exe"))
}

/// The scripted answer to `DisplayRuleView`: the frame's map `kind`, under the game root's layout.
fn ruled(kind: DisplayMapKind) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    with_rotation(kind, None)
}

fn with_rotation(
    kind: DisplayMapKind,
    frame_rotation: Option<CaptureRotationObservation>,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        ScriptedAnswer::completed(
            request,
            RuntimeResult::DisplayRuleViewed {
                view: DisplayRuleView {
                    rule_source: DisplayRuleSource::GameRoot,
                    map_kind: Some(kind),
                    unresolved: None,
                    frame_rotation,
                },
            },
        )
    }
}

/// The scripted refusal of a request: denied with `code`.
fn denied(
    code: RuntimeErrorCode,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        ScriptedAnswer::failed(
            request,
            RuntimeReceiptState::Denied,
            RuntimeErrorProjection::new(code, false).receipt_outcome(None, None),
        )
    }
}

/// The question a connection asked, `DisplayRuleView`'s instance, game, frame and base.
fn asked(record: &ScriptedConnectionRecord) -> Option<Value> {
    record
        .requests
        .iter()
        .find_map(|request| match request.operation() {
            RuntimeOperation::DisplayRuleView {
                instance_alias,
                game,
                frame_width,
                frame_height,
                base_width,
                base_height,
                rotation,
                frame_id,
            } => Some(json!({
                "instance": instance_alias,
                "game": game,
                "frame": [frame_width, frame_height],
                "base": [base_width, base_height],
                "rotation": rotation,
                "frame_id": frame_id,
            })),
            _ => None,
        })
}

/// Every file of the session directory `state` but the recording lock's own files, in order.
fn session_files(state: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(state) else {
        return Vec::new();
    };
    let mut names = entries
        .map(|entry| {
            entry
                .expect("a directory entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| !name.contains(".lock"))
        .collect::<Vec<_>>();
    names.sort();
    names
}

#[test]
fn record_scaled_start_without_a_game_starts_nothing() {
    let _guard = env_lock();
    let place = Place::new();
    let runtime = ScriptedRuntime::start(&place.runtime(), |_| {
        vec![ScriptedConnection::new().request(display_known(Some((1920, 1080))))]
    });
    let (code, refused) = place.start(RECORD_ID, &[]);
    let record = runtime.finish();

    assert_eq!(code, 1, "{refused}");
    assert_eq!(
        refused["outcome"]["code"], "record_game_missing",
        "{refused}"
    );
    assert_eq!(
        refused["outcome"]["values"],
        json!({"frame_width": 1920, "frame_height": 1080, "base_width": 1280, "base_height": 720}),
        "{refused}"
    );
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    assert_eq!(record.connections.len(), 1);
    assert_eq!(operations(&record.connections[0]), wire(&[DISPLAY_READ]));
    assert!(!place.header_path().exists(), "no session header");
    assert_eq!(session_files(&place.session()), Vec::<String>::new());

    for (args, expected) in [
        (vec!["--display-frame-id"], "validation_failed"),
        (vec!["--display-frame-id", "f0001"], "validation_failed"),
        (
            vec![
                "--display-frame-id",
                PHONE_FRAME,
                "--display-frame-id",
                PHONE_FRAME,
            ],
            "validation_failed",
        ),
        (
            vec!["--display-frame-id", PHONE_FRAME],
            "runtime_not_running",
        ),
    ] {
        let place = Place::new();
        let (code, refused) = place.start(RECORD_ID, &args);
        assert_eq!(code, 1, "{refused}");
        assert_eq!(refused["outcome"]["code"], expected, "{refused}");
        assert!(!place.header_path().exists());
    }
    for (size, game, expected) in [
        (None, true, "device_error"),
        (Some((1280, 720)), true, "validation_failed"),
        (Some((2400, 1080)), true, "record_display_not_base"),
        (Some((1334, 750)), false, "record_game_missing"),
        (Some((1334, 750)), true, "runtime_operation_unsupported"),
    ] {
        let place = Place::new();
        let files = TempDir::new().expect("installation");
        let _installed = installation(&files, &place, 44);
        let runtime = ScriptedRuntime::start(&place.runtime(), |_| {
            vec![ScriptedConnection::new().request(display_known(size))]
        });
        let mut args = vec!["--display-frame-id", PHONE_FRAME];
        if game {
            args.extend(["--game", GAME]);
        }
        let (code, refused) = place.start(RECORD_ID, &args);
        let record = runtime.finish();
        assert_eq!(code, 1, "{refused}");
        assert_eq!(refused["outcome"]["code"], expected, "{refused}");
        assert!(record.unscripted.is_empty());
        assert_eq!(operations(&record.connections[0]), wire(&[DISPLAY_READ]));
        assert!(!place.header_path().exists());
    }
}

#[test]
fn record_scaled_start_asks_the_rule_and_starts_on_a_pure_scale() {
    let _guard = env_lock();
    let place = Place::new();
    let runtime = ScriptedRuntime::start(&place.runtime(), |owner_epoch| {
        vec![
            ScriptedConnection::new()
                .request(display_known(Some((1920, 1080))))
                .request(ruled(DisplayMapKind::Scale))
                .request(status(owner_epoch, vec![instance(INSTANCE, None)]))
                .request(paused),
        ]
    });
    let (code, started) = place.start(RECORD_ID, &["--game", GAME]);
    let record = runtime.finish();

    assert_eq!(code, 0, "{started}");
    assert_eq!(started["status"], "started", "{started}");
    assert_eq!(started["lab_recording"]["status"], "active", "{started}");
    assert_eq!(started["hold"]["state"], "own", "{started}");
    assert_eq!(
        started["display_last_observed"],
        json!({"width": 1920, "height": 1080, "observed_at_unix_ms": 1}),
        "{started}"
    );
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    assert_eq!(record.connections.len(), 1);
    assert_eq!(
        operations(&record.connections[0]),
        wire(&[DISPLAY_READ, RULE_VIEW, "status", "pause_scheduling"])
    );
    assert_eq!(
        asked(&record.connections[0]),
        Some(json!({
            "instance": INSTANCE,
            "game": GAME,
            "frame": [1920, 1080],
            "base": [1280, 720],
            "rotation": null,
            "frame_id": null,
        }))
    );

    for (source, rotation, size) in [
        (
            CaptureRotationSource::PictureShape,
            CaptureRotation::R90,
            (1334, 750),
        ),
        (
            CaptureRotationSource::FrameHeader,
            CaptureRotation::R270,
            (1920, 1080),
        ),
    ] {
        let place = Place::new();
        let files = TempDir::new().expect("installation");
        let _installed = installation(&files, &place, 45);
        let phone = Some(CaptureRotationObservation::Observed { source, rotation });
        let runtime = ScriptedRuntime::start(&place.runtime(), |epoch| {
            vec![
                ScriptedConnection::new()
                    .request(display_known(Some(size)))
                    .request(with_rotation(DisplayMapKind::Scale, phone))
                    .request(status(epoch, vec![instance(INSTANCE, None)]))
                    .request(paused),
                // The same ID is no longer held. A map still answers, but the start must fail.
                ScriptedConnection::new()
                    .request(display_known(Some(size)))
                    .request(ruled(DisplayMapKind::Scale)),
            ]
        });
        let (code, first) = place.start(
            RECORD_ID,
            &["--game", GAME, "--display-frame-id", PHONE_FRAME],
        );
        assert_eq!(code, 0, "{first}");
        assert_eq!(first["hold"]["state"], "own", "{first}");
        let before = fs::read(place.header_path()).expect("the original header");
        assert!(!String::from_utf8_lossy(&before).contains(PHONE_FRAME));
        let (code, refused) = place.start(
            "replacement",
            &["--force", "--game", GAME, "--display-frame-id", PHONE_FRAME],
        );
        let record = runtime.finish();
        assert_eq!(code, 1, "{refused}");
        assert_eq!(refused["outcome"]["code"], "device_error", "{refused}");
        assert_eq!(fs::read(place.header_path()).expect("kept header"), before);
        assert!(!place.recording_dir("replacement").exists());
        assert!(record.unscripted.is_empty());
        let [first, second] = record.connections.as_slice() else {
            panic!("one connection per start");
        };
        assert_eq!(
            operations(first),
            wire(&[DISPLAY_READ, RULE_VIEW, "status", "pause_scheduling"])
        );
        assert_eq!(operations(second), wire(&[DISPLAY_READ, RULE_VIEW]));
        for connection in [first, second] {
            assert_eq!(
                asked(connection),
                Some(json!({
                    "instance": INSTANCE, "game": GAME, "frame": size, "base": [1280, 720],
                    "rotation": null, "frame_id": PHONE_FRAME,
                }))
            );
        }
    }
}

#[test]
fn record_scaled_start_refuses_a_translation_and_a_rule_it_cannot_ask() {
    let _guard = env_lock();
    for translated in [true, false] {
        let place = Place::new();
        let runtime = ScriptedRuntime::start(&place.runtime(), move |_| {
            let connection = ScriptedConnection::new().request(display_known(Some((1920, 1080))));
            vec![if translated {
                connection.request(ruled(DisplayMapKind::Translate))
            } else {
                connection.request(denied(RuntimeErrorCode::InstanceUnknown))
            }]
        });
        let (code, refused) = place.start(RECORD_ID, &["--game", GAME]);
        let record = runtime.finish();

        assert_eq!(code, 1, "{translated}: {refused}");
        if translated {
            assert_eq!(
                refused["outcome"]["code"], "display_map_unresolved",
                "{refused}"
            );
            assert_eq!(
                refused["details"]["display_problem"], "translation_unsupported",
                "{refused}"
            );
        } else {
            assert_eq!(refused["outcome"]["code"], "instance_unknown", "{refused}");
        }
        assert!(
            record.unscripted.is_empty(),
            "{translated}: a connection beyond the one"
        );
        assert_eq!(record.connections.len(), 1, "{translated}");
        assert_eq!(
            operations(&record.connections[0]),
            wire(&[DISPLAY_READ, RULE_VIEW]),
            "{translated}: nothing asked of the scheduling"
        );
        assert!(
            !place.header_path().exists(),
            "{translated}: no session header"
        );
        assert_eq!(
            session_files(&place.session()),
            Vec::<String>::new(),
            "{translated}"
        );
    }

    let observed =
        |source, rotation| Some(CaptureRotationObservation::Observed { source, rotation });
    let ios = observed(CaptureRotationSource::PictureShape, CaptureRotation::R90);
    for (kind, rotation, expected) in [
        (
            DisplayMapKind::Scale,
            Some(CaptureRotationObservation::NotProvidedBySource),
            "device_error",
        ),
        (
            DisplayMapKind::Scale,
            observed(
                CaptureRotationSource::DumpsysDisplayOrientation,
                CaptureRotation::R90,
            ),
            "device_error",
        ),
        (
            DisplayMapKind::Scale,
            observed(CaptureRotationSource::PictureShape, CaptureRotation::R0),
            "device_error",
        ),
        (DisplayMapKind::Identity, ios, "device_error"),
        (DisplayMapKind::Translate, ios, "display_map_unresolved"),
    ] {
        let place = Place::new();
        let files = TempDir::new().expect("installation");
        let _installed = installation(&files, &place, 45);
        let runtime = ScriptedRuntime::start(&place.runtime(), |_| {
            vec![
                ScriptedConnection::new()
                    .request(display_known(Some((1334, 750))))
                    .request(with_rotation(kind, rotation)),
            ]
        });
        let (code, refused) = place.start(
            RECORD_ID,
            &["--game", GAME, "--display-frame-id", PHONE_FRAME],
        );
        let record = runtime.finish();
        assert_eq!(code, 1, "{refused}");
        assert_eq!(refused["outcome"]["code"], expected, "{refused}");
        if kind == DisplayMapKind::Translate {
            assert_eq!(
                refused["details"]["display_problem"],
                "translation_unsupported"
            );
        }
        assert!(record.unscripted.is_empty());
        assert_eq!(
            operations(&record.connections[0]),
            wire(&[DISPLAY_READ, RULE_VIEW])
        );
        assert_eq!(session_files(&place.session()), Vec::<String>::new());
    }
}

#[test]
fn record_scaled_a_recorded_observation_on_a_translation_is_refused() {
    let base = (1280, 720);
    let refused = crate::lab2_cli::recorded_projection_check(base, (1334, 750), (1281, 720))
        .expect_err("a projection on a translation's scale frame");
    assert_eq!(
        refused.code, "display_map_unresolved",
        "{}",
        refused.message
    );
    let details = refused.details.clone().unwrap_or(Value::Null);
    assert_eq!(
        details["display_problem"], "translation_unsupported",
        "{details}"
    );
    assert_eq!(
        (&details["frame_width"], &details["frame_height"]),
        (&json!(1334), &json!(750)),
        "{details}"
    );
    crate::lab2_cli::recorded_projection_check(base, (1920, 1080), base)
        .unwrap_or_else(|error| panic!("a projection on the base: {}", error.message));
    crate::lab2_cli::recorded_projection_check(base, (1280, 720), (1281, 720))
        .unwrap_or_else(|error| panic!("a frame of the base size: {}", error.message));
}

#[test]
fn record_scaled_the_question_names_its_frame_where_the_runtime_takes_it() {
    let _guard = env_lock();
    let _base = crate::commands::session_record::recording_base_for_tests::set(
        actingcommand_lab::RecordSize {
            width: 16,
            height: 9,
        },
    );
    for (client, fresh, map) in [
        (45, false, DisplayMapKind::Scale),
        (44, false, DisplayMapKind::Scale),
        (45, true, DisplayMapKind::Scale),
        (45, true, DisplayMapKind::Translate),
    ] {
        let place = Place::new();
        let state_root = place.runtime();
        let app = set_isolated_app_env();
        unsafe {
            env::remove_var(SESSION_STATE_ENV);
        }
        let (_adb, config) = user_config_with_test_adb();
        set_config_env(app.path().join("config.json"));
        write_user_config(&config).expect("the Lab configuration");
        let started = run_cli(
            [
                "--instance",
                INSTANCE,
                "record",
                "start",
                "--task-id",
                "neutral_task",
                "--game",
                GAME,
            ],
            true,
        );
        assert_eq!(started.exit_code(), 0, "{}", started.envelope_json());
        let files = TempDir::new().expect("the installation's folder");
        let _installed = installation(&files, &place, client);

        // Give the existing scripted frame a real, verifiable PNG for the Lab to read.
        let picture = |shade| {
            let sample = super::gate_realtime_s4::frame(&[], 0).frame.observation;
            let mut artifact = sample.artifact().clone();
            let png = super::gate_392_v5b::png(32, 18, vec![shade; 32 * 18 * 3]);
            let digest = crate::sha256::hex_sha256(&png);
            let id = json!(artifact.artifact_id);
            let key = format!(
                "artifacts/{}/{}.png",
                &digest[..2],
                id.as_str().expect("artifact id")
            );
            let path = state_root.join(&key);
            fs::create_dir_all(path.parent().expect("shard")).expect("artifact directory");
            fs::write(path, &png).expect("write verified frame");
            artifact.byte_count = png.len() as u64;
            artifact.sha256 = format!("sha256:{digest}");
            artifact.object_key = Some(key);
            ReadonlyObservation::new(32, 18, sample.verdict(), sample.capture_backend(), artifact)
                .expect("observation")
        };
        let selected = picture(120);
        let frame = *selected.artifact().frame_id().expect("the selected frame");
        let named = (client >= 45).then_some(frame);
        let capture = if fresh {
            RuntimeResult::CaptureSequenceCompleted {
                sequence: CaptureSequence::new(
                    CaptureSequenceSpec::new(2, 0).expect("fresh pair"),
                    vec![picture(30), selected],
                )
                .expect("capture sequence"),
            }
        } else {
            RuntimeResult::ReadonlyObservationCompleted {
                observation: selected,
            }
        };
        let runtime = ScriptedRuntime::start(&state_root, move |_| {
            vec![
                ScriptedConnection::new()
                    .request(move |request| ScriptedAnswer::completed(request, capture))
                    .ledger(Vec::new()),
                ScriptedConnection::new().request(ruled(map)),
            ]
        });
        let output = files.path().join("images").join("out.png");
        let mut line = vec![
            "--instance",
            INSTANCE,
            "capture",
            "--record",
            "--out",
            output.to_str().expect("path"),
        ];
        if fresh {
            line.extend(["--require-fresh", "--fresh-delay-ms", "0"]);
        }
        let result = run_cli(line, true);
        let record = runtime.finish();
        assert!(record.unscripted.is_empty());
        let [read, connection] = record.connections.as_slice() else {
            panic!("{client}: one capture and one judgement");
        };
        let operation = if fresh {
            "capture_sequence"
        } else {
            "observe_readonly"
        };
        assert_eq!(operations(read), wire(&[operation, "query_events"]));
        assert_eq!(operations(connection), wire(&[RULE_VIEW]), "{client}");
        let asked = connection
            .requests
            .iter()
            .find_map(|request| match request.operation() {
                RuntimeOperation::DisplayRuleView {
                    rotation, frame_id, ..
                } => Some((*rotation, *frame_id)),
                _ => None,
            });
        assert_eq!(asked, Some((None, named)), "{client}");
        if map == DisplayMapKind::Translate {
            let error = result.envelope.error.expect("a translation was refused");
            assert_eq!(error.code, "display_map_unresolved");
            assert_eq!(
                error.details.expect("details")["display_problem"],
                "translation_unsupported"
            );
            assert!(!output.parent().expect("output directory").exists());
            continue;
        }
        assert_eq!(result.exit_code(), 0, "{}", result.envelope_json());
        let answer = result.envelope.data.expect("capture answer");
        let stored = answer["record"]["frame"]["path"]
            .as_str()
            .expect("stored path");
        let bytes = fs::read(output).expect("written output");
        assert_eq!(bytes, fs::read(stored).expect("recorded picture"));
        assert_eq!(
            bytes,
            super::gate_392_v5b::png(16, 9, vec![120; 16 * 9 * 3])
        );
    }
}

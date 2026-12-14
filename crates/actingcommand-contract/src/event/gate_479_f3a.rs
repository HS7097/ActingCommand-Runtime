// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 F-3a fix round 1 (register §1.486; work order rd-1119/brief-479-f3a-fix1.md, item
// 4): the run's geometry record (`task.geometry_observed`) held no capture backend
// `acib_screen_capture`, which `ledger` 9 to 11 did not hold; the writer and the reader refused it.
// Workflow #479 IOS-RUN (`ledger` 12; contracts/component-interfaces.md, the `ledger` row of
// revision 12; contracts/device-binding.md, "An iOS handset", "A run's frames"): a run captures
// from an iOS handset, so the record names it, with the source `acib_screenshot`, whose display is
// the picture itself and whose rotation its shape says (`picture_shape`). The two tests of F-3a
// are adapted to what the revision pins (their retirements in ci/retired-gates.toml): such a record
// is written and read back, its conclusion `pass`; and one whose source disagrees with its display
// is refused by the writer and the reader alike. The same records of an Android handset's frame
// write and read back as before. Each record here is built with the contract's own types, or is a
// written record with a member changed.

use super::sh1::{AT_MS, holder, ids, read_back, refused, written};
use super::*;
use crate::{
    CaptureBackendName, CaptureExtent, CaptureFrameShape, CaptureFrameTransform, CaptureGeometry,
    CaptureGeometryObservation, CaptureGeometrySource, CaptureGeometryUnknownReason,
    CaptureRotation, CaptureRotationObservation, CaptureRotationSource, CaptureWmSizeKind,
};
use serde_json::{Value, json};
use std::time::{Duration, SystemTime};

const ACIB: CaptureBackendName = CaptureBackendName::AcibScreenCapture;
const ADB: CaptureBackendName = CaptureBackendName::AdbScreencap;

fn at() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_millis(AT_MS)
}

/// A landscape picture's size, as a landscape application in front gives it.
fn landscape() -> CaptureExtent {
    CaptureExtent::new(1334, 750).expect("an extent")
}

/// A display observed through adb, its geometry naming `backend`.
fn observed(backend: CaptureBackendName) -> CaptureGeometryObservation {
    CaptureGeometryObservation::Observed(CaptureGeometry {
        backend,
        source: CaptureGeometrySource::AdbDefaultDisplay {
            serial: "handset:neutral.handset".to_owned(),
            wm_extent: landscape(),
            wm_size_kind: CaptureWmSizeKind::Physical,
        },
        logical_display_extent: landscape(),
        rotation: CaptureRotationObservation::Observed {
            rotation: CaptureRotation::R0,
            source: CaptureRotationSource::DumpsysDisplayOrientation,
        },
        sampled_at: at(),
        frame_transform: None,
        safe_insets: None,
    })
}

/// An iOS handset's picture of `extent`, as its capture records it: the picture its display, its
/// shape's rotation.
fn picture(extent: CaptureExtent) -> CaptureGeometry {
    let shape = CaptureFrameShape::of(extent);
    CaptureGeometry {
        backend: ACIB,
        source: CaptureGeometrySource::AcibScreenshot { shape },
        logical_display_extent: extent,
        rotation: CaptureRotationObservation::Observed {
            rotation: shape.rotation(),
            source: CaptureRotationSource::PictureShape,
        },
        sampled_at: at(),
        frame_transform: Some(CaptureFrameTransform::Identity),
        safe_insets: None,
    }
}

/// What a frame whose producer observed no geometry carries.
fn absent() -> CaptureGeometryObservation {
    CaptureGeometryObservation::Unknown(CaptureGeometryUnknownReason::ProducerObservationAbsent)
}

/// The initial geometry record of a frame of `frame_backend` and `extent` whose producer observed
/// `producer`, and of the observation `observation`, its conclusion the contract's own assessment.
fn record(
    frame_backend: CaptureBackendName,
    extent: CaptureExtent,
    producer: CaptureGeometryObservation,
    observation: CaptureGeometryObservation,
) -> (EventPayloadDraft, TaskGeometryConclusion) {
    let frame = TaskGeometryFrame {
        frame_id: *ids().mint_frame_id().expect("frame id").transport(),
        extent,
        backend: frame_backend,
        captured_at: at(),
        producer,
    };
    let conclusion = TaskGeometryObservation::assess(&frame, &observation);
    let draft = TaskPayloadDraft::semantic(
        TaskSemanticFact::GeometryObserved {
            observation: Box::new(TaskGeometryObservation {
                phase: TaskGeometryPhase::Initial,
                frame: Some(frame),
                observation: Some(observation),
                conclusion,
                trigger: None,
                original_failure: None,
                unavailable: None,
                display_map: None,
            }),
        },
        AuditInput::new(),
    )
    .into();
    (draft, conclusion)
}

/// An iOS handset's run frame records its geometry: a landscape picture and a portrait one, each
/// the frame's producer and the observation, conclude `pass` (the picture is its display, of the
/// frame's size), are written and read back unchanged, the source `acib_screenshot` with its
/// `shape`, the rotation `r90` and `r0` by `picture_shape`; the records of an Android handset's
/// frame are written and read back as before.
#[test]
fn ios_run_a_geometry_record_of_an_ios_handsets_run_frame_is_written_and_read_back() {
    let (android, _) = record(ADB, landscape(), observed(ADB), observed(ADB));
    read_back(&written(android));
    let (unknown, _) = record(ADB, landscape(), absent(), absent());
    read_back(&written(unknown));
    for (extent, shape, rotation) in [
        (landscape(), "landscape", "r90"),
        (
            CaptureExtent::new(750, 1334).expect("an extent"),
            "portrait",
            "r0",
        ),
    ] {
        let geometry = CaptureGeometryObservation::Observed(picture(extent));
        let (draft, conclusion) = record(ACIB, extent, geometry.clone(), geometry);
        assert_eq!(conclusion, TaskGeometryConclusion::Pass, "{shape}");
        let mut stored = written(draft);
        read_back(&stored);
        let source = holder(&mut stored, "shape").expect("the source").clone();
        assert_eq!(
            Value::Object(source),
            json!({"kind": "acib_screenshot", "shape": shape})
        );
        let turned = holder(&mut stored, "rotation")
            .and_then(|holder| holder.get("rotation"))
            .cloned()
            .expect("the rotation");
        assert_eq!(
            turned,
            json!({"state": "observed", "rotation": rotation, "source": "picture_shape"})
        );
    }
}

/// An `acib_screenshot` source that disagrees with its display is refused by the writer and by the
/// reader: a landscape shape on a portrait display, a rotation its shape does not say, and a
/// rotation by `picture_shape` beside an adb source.
#[test]
fn ios_run_an_acib_screenshot_that_disagrees_with_its_display_is_refused() {
    let mut wrong_shape = picture(landscape());
    wrong_shape.source = CaptureGeometrySource::AcibScreenshot {
        shape: CaptureFrameShape::Portrait,
    };
    let mut wrong_rotation = picture(landscape());
    wrong_rotation.rotation = CaptureRotationObservation::Observed {
        rotation: CaptureRotation::R0,
        source: CaptureRotationSource::PictureShape,
    };
    let CaptureGeometryObservation::Observed(mut adb_by_shape) = observed(ADB) else {
        panic!("an observed geometry");
    };
    adb_by_shape.rotation = CaptureRotationObservation::Observed {
        rotation: CaptureRotation::R0,
        source: CaptureRotationSource::PictureShape,
    };
    for (place, geometry, backend) in [
        ("a landscape display named portrait", wrong_shape, ACIB),
        ("a landscape display at r0", wrong_rotation, ACIB),
        ("an adb source by its shape", adb_by_shape, ADB),
    ] {
        let observation = CaptureGeometryObservation::Observed(geometry);
        let (draft, _) = record(backend, landscape(), observation.clone(), observation);
        let error = draft
            .sanitize(&SpyFingerprinter::new())
            .expect_err("the writer refuses it");
        assert_eq!(
            error.code(),
            SanitizationCode::InvalidTaskSemanticPayload.code(),
            "{place}"
        );
    }
    let geometry = CaptureGeometryObservation::Observed(picture(landscape()));
    let (draft, _) = record(ACIB, landscape(), geometry.clone(), geometry);
    let mut stored = written(draft);
    holder(&mut stored, "shape")
        .expect("the source")
        .insert("shape".to_owned(), json!("portrait"));
    let error = refused(stored);
    assert_eq!(
        error.code(),
        SanitizationCode::InvalidTaskSemanticPayload.code()
    );
}

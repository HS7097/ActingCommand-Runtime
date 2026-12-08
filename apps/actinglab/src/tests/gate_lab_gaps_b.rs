// SPDX-License-Identifier: AGPL-3.0-only

// The coordinator's rulings of 12-08, B1 to B3 (contracts/resource-regression-case.md, the member
// `template_variants`): a regression case may name the template variants of the instance whose
// frame its scene comes from; the runner reads the package's templates for them as a run of such
// an instance does, refuses a name under which the package holds no image, and names them in the
// verdict. On V5b's checked package (`gate_392_v5b.rs`: a 160 x 90 package whose template `icon`
// is four flat quadrants, dark first, searched around its place; the variant `handset_a` holds it
// bright first, `tablet_b` as the package's own), admitted as the regression runner admits a
// package; the scenes are black with the icon pasted at its place, the case expecting the icon to
// pass. No Runtime, no device, no OCR model, no clock.
// - `lab_gaps_b1_a_case_naming_a_variant_passes_on_the_frame_only_its_image_matches`: on the frame
//   showing the icon bright first, the case without the member fails `target_mismatch` and the
//   same case naming `handset_a` passes, its verdict naming `handset_a`; on the frame of the
//   package's own icon the case without the member answers `{id, package_id, verdict, checks}` and
//   nothing more, and the case naming `tablet_b` answers the same and the member.
// - `lab_gaps_b2_a_variant_the_package_holds_no_image_under_fails_member_invalid`: a case naming
//   `handset_a` and a name the package holds nothing under fails `member_invalid` at that name's
//   place and evaluates nothing; a package without variants holds none, so naming `handset_a` there
//   fails the same way.

use super::gate_392_v5b::{
    CHECKED_SIDE, HANDSET, ICON_ASSET, TABLET, checked_package_bytes, png, quadrants, variant_entry,
};
use actingcommand_lab::{
    ExternallyVerifiedBundle, LabOcr, RegressionCaseVerdict, RegressionProblem, RegressionResult,
    RegressionVerdict, run_regression_case_on_bundle,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// The checked package's `package_id` and coordinate space.
const PACKAGE_ID: &str = "neutral.test.variants";
const WIDTH: usize = 160;
const HEIGHT: usize = 90;
/// Where the icon lies on a scene: inside its search region, 24 x 24 from (36, 16).
const ICON_AT: usize = 40;
const ICON_TOP: usize = 20;
/// The place of the case's one expectation.
const RECOGNIZE_AT: &str = "/expect/recognize/0";

/// The checked package with `handset_a`'s icon, bright first, and `tablet_b`'s, the package's own.
fn variants() -> Vec<(String, Vec<u8>)> {
    vec![
        (
            variant_entry(HANDSET, ICON_ASSET),
            quadrants(CHECKED_SIDE, true),
        ),
        (
            variant_entry(TABLET, ICON_ASSET),
            quadrants(CHECKED_SIDE, false),
        ),
    ]
}

/// The checked package with the files `extra`, admitted as the regression runner admits a package
/// (not for an observation, no vision provider).
fn admitted(extra: &[(String, Vec<u8>)]) -> ExternallyVerifiedBundle {
    ExternallyVerifiedBundle::load("resource_regression", &checked_package_bytes(extra))
        .unwrap_or_else(|error| panic!("the package is admitted: {error}"))
}

/// A black scene of the package's size with the icon at its place: bright first (the image only
/// `handset_a` holds) when `inverted`, else dark first (the package's own).
fn scene(inverted: bool) -> Vec<u8> {
    let mut pixels = vec![0_u8; WIDTH * HEIGHT * 3];
    let half = CHECKED_SIDE / 2;
    for down in 0..CHECKED_SIDE {
        for across in 0..CHECKED_SIDE {
            let bright = ((across < half) == (down < half)) == inverted;
            let level: u8 = if bright { 230 } else { 30 };
            let start = ((ICON_TOP + down) * WIDTH + ICON_AT + across) * 3;
            pixels[start..start + 3].copy_from_slice(&[level; 3]);
        }
    }
    png(WIDTH as u32, HEIGHT as u32, pixels)
}

/// A case of the checked package over `scene`, the icon's square pasted on the black canvas,
/// expecting the icon to pass; with `template_variants` when given.
fn case_document(scene: &[u8], template_variants: Option<Value>) -> Value {
    let mut case = json!({
        "schema_version": "actingcommand.resource-regression-case.v1",
        "id": "neutral-variant-case",
        "package_id": PACKAGE_ID,
        "scene": "scene.png",
        "scene_construction": {
            "kind": "roi_patch",
            "canvas": {"width": WIDTH, "height": HEIGHT, "fill": [0, 0, 0]},
            "rects": [{"x": ICON_AT, "y": ICON_TOP, "width": CHECKED_SIDE,
                       "height": CHECKED_SIDE, "content": "icon"}],
            "scene_sha256": format!("{:x}", Sha256::digest(scene))
        },
        "expect": {"recognize": [{"target": "icon", "passed": true}]}
    });
    if let Some(names) = template_variants {
        case["template_variants"] = names;
    }
    case
}

/// The regression runner's verdict on `case` and `scene` over `package`, without an OCR model.
fn verdict(
    package: &ExternallyVerifiedBundle,
    case: &Value,
    scene: &[u8],
) -> RegressionCaseVerdict {
    run_regression_case_on_bundle(
        package.loaded_bundle(),
        &serde_json::to_vec(case).expect("the case serializes"),
        scene,
        &LabOcr::from_installation(None),
    )
}

/// Each check of `verdict` as its place, its result and why it failed.
fn checks_of(
    verdict: &RegressionCaseVerdict,
) -> Vec<(&str, RegressionResult, Option<RegressionProblem>)> {
    verdict
        .checks
        .iter()
        .map(|check| (check.at.as_str(), check.result, check.problem))
        .collect()
}

/// `verdict` as it is answered.
fn answered(verdict: &RegressionCaseVerdict) -> Value {
    serde_json::to_value(verdict).expect("the verdict serializes")
}

#[test]
fn lab_gaps_b1_a_case_naming_a_variant_passes_on_the_frame_only_its_image_matches() {
    let package = admitted(&variants());
    let variant_scene = scene(true);

    // Without the member the package's own icon, dark first, is not on the frame.
    let plain = verdict(
        &package,
        &case_document(&variant_scene, None),
        &variant_scene,
    );
    assert_eq!(plain.verdict, RegressionVerdict::Failed, "{plain:?}");
    assert_eq!(
        checks_of(&plain),
        [(
            RECOGNIZE_AT,
            RegressionResult::Failed,
            Some(RegressionProblem::TargetMismatch)
        )],
        "{plain:?}"
    );
    assert!(plain.template_variants.is_empty(), "{plain:?}");

    // Naming `handset_a`, the icon is read from its image, which is.
    let named_case = case_document(&variant_scene, Some(json!([HANDSET])));
    let named = verdict(&package, &named_case, &variant_scene);
    assert_eq!(named.verdict, RegressionVerdict::Passed, "{named:?}");
    assert_eq!(
        checks_of(&named),
        [(RECOGNIZE_AT, RegressionResult::Passed, None)],
        "{named:?}"
    );
    assert_eq!(named.template_variants, [HANDSET], "{named:?}");
    let named_answer = answered(&named);
    assert_eq!(
        named_answer["template_variants"],
        json!([HANDSET]),
        "{named_answer}"
    );

    // Without the member a case answers as before: on the frame of the package's own icon it
    // passes with `{id, package_id, verdict, checks}` and nothing more; naming `tablet_b`, which
    // holds the package's own image, it answers the same and the member.
    let own_scene = scene(false);
    let own = verdict(&package, &case_document(&own_scene, None), &own_scene);
    assert_eq!(own.verdict, RegressionVerdict::Passed, "{own:?}");
    let own_answer = answered(&own);
    let members = own_answer
        .as_object()
        .expect("a verdict is an object")
        .keys()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    assert_eq!(
        members,
        BTreeSet::from(["checks", "id", "package_id", "verdict"]),
        "{own_answer}"
    );
    let tablet_case = case_document(&own_scene, Some(json!([TABLET])));
    let mut tablet_answer = answered(&verdict(&package, &tablet_case, &own_scene));
    let member = tablet_answer
        .as_object_mut()
        .expect("a verdict is an object")
        .remove("template_variants");
    assert_eq!(member, Some(json!([TABLET])), "{tablet_answer}");
    assert_eq!(tablet_answer, own_answer);
}

#[test]
fn lab_gaps_b2_a_variant_the_package_holds_no_image_under_fails_member_invalid() {
    let package = admitted(&variants());
    let variant_scene = scene(true);

    // The second name is held by nothing: refused at its place, nothing evaluated.
    let misspelt_case = case_document(&variant_scene, Some(json!([HANDSET, "handset_x"])));
    let misspelt = verdict(&package, &misspelt_case, &variant_scene);
    assert_eq!(misspelt.verdict, RegressionVerdict::Failed, "{misspelt:?}");
    assert_eq!(
        checks_of(&misspelt),
        [(
            "/template_variants/1",
            RegressionResult::Failed,
            Some(RegressionProblem::MemberInvalid)
        )],
        "{misspelt:?}"
    );
    assert_eq!(
        misspelt.template_variants,
        [HANDSET, "handset_x"],
        "{misspelt:?}"
    );

    // A package without variants holds an image under no name.
    let bare = admitted(&[]);
    let named_case = case_document(&variant_scene, Some(json!([HANDSET])));
    let unheld = verdict(&bare, &named_case, &variant_scene);
    assert_eq!(unheld.verdict, RegressionVerdict::Failed, "{unheld:?}");
    assert_eq!(
        checks_of(&unheld),
        [(
            "/template_variants/0",
            RegressionResult::Failed,
            Some(RegressionProblem::MemberInvalid)
        )],
        "{unheld:?}"
    );
}

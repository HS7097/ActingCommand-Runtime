// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 C2a (the coordinator's rulings of 12-20 on the first-run calibration, items 1, 3
// and 17; contracts/component-interfaces.md, the `package` row 56; contracts/resource-verify.md,
// "The `package` revision"; contracts/resource-declarations.md, the row
// `display-calibration.json`): a game root's `display-calibration.json` takes the `package`
// revision 56, which `standard-pack build`'s revision table counts by the file's presence at the
// zip's root, whatever it holds, and this build declares [3, 58]; `resource validate` reads a
// repository root's `display-calibration.json` by its one reader, for the game of the root's
// `pages.json`: well formed it is valid in its family `standard_pack_display_calibration`, refused
// it is `resource_declaration_invalid` with the first issue's `standard_pack_problem` and
// `json_pointer` and every issue in the message, and a Git deletion of it is a removal. The
// contract's margin, by which a mark's place is read from its box, is the Lab recording's. The
// repositories are neutral fixtures (game `neutral`) in a temporary directory. No clock is read and
// nothing sleeps.

use super::*;
use actingcommand_contract::{
    DISPLAY_CALIBRATION_PACKAGE_REVISION, DISPLAY_CALIBRATION_SEARCH_MARGIN_PX, package_edge_holds,
};
use std::collections::BTreeMap;

const PAGES: &str = "pages.json";
const CALIBRATION: &str = "display-calibration.json";
const INVALID: &str = "resource_declaration_invalid";

/// This build's own declaration of its interface ranges.
const OWN_DECLARATION: &str =
    include_str!("../../../../distribution/windows/component-interfaces.json");

/// This build's own `package` range.
fn own_package_range() -> [u64; 2] {
    let declared: Value =
        serde_json::from_str(OWN_DECLARATION).expect("the build's declaration is JSON");
    match declared["speaks"]["package"].as_array().map(Vec::as_slice) {
        Some([min, max]) => [
            min.as_u64().expect("a minimum"),
            max.as_u64().expect("a maximum"),
        ],
        other => panic!("the build's package range: {other:?}"),
    }
}

/// The root's page list of the game `neutral`.
fn pages() -> Value {
    json!({
        "schema_version": "actingcommand.pages.v1",
        "game": "neutral",
        "features": ["neutral.feature"],
        "pages": [{"id": "home", "kind": "page"}, {"id": "menu", "kind": "page"}]
    })
}

/// A `display-calibration.json` of `game`: two pages, two marks each.
fn calibration(game: &str) -> Value {
    json!({
        "schema_version": "actingcommand.display-calibration.v1",
        "game": game,
        "pages": [
            {"page": "home", "marks": ["home/left_mark", "home/right_mark"]},
            {"page": "menu", "marks": ["menu/title", "home/left_mark"]}
        ]
    })
}

fn write_json(path: &Path, value: &Value) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("the parent directory");
    }
    fs::write(
        path,
        format!("{}\n", serde_json::to_string_pretty(value).expect("JSON")),
    )
    .expect("write the fixture");
}

/// The revision `content_revision` gives the zip of `entries`, each a name and its bytes.
fn revision_of(entries: &[(&str, Vec<u8>)]) -> u64 {
    let zip = entries
        .iter()
        .map(|(name, bytes)| ((*name).to_owned(), bytes.clone()))
        .collect::<BTreeMap<_, _>>();
    crate::resource_verify::revision::content_revision(&zip)
}

/// `actinglab --json resource validate --repo <repo>` with `--changed-path` for each of `paths`.
fn validate(repo: &Path, paths: &[&str]) -> CliResult {
    let mut arguments = vec![
        "--json".to_owned(),
        "resource".to_owned(),
        "validate".to_owned(),
        "--repo".to_owned(),
        repo.display().to_string(),
    ];
    for path in paths {
        arguments.extend(["--changed-path".to_owned(), (*path).to_owned()]);
    }
    run_cli(arguments, true)
}

// The revision table counts `display-calibration.json` at the zip's root as 56, whatever it holds,
// and a zip without it stays at 3; the same name inside a pack counts nothing. This build's range,
// [3, 58] (revision 55 is another slice's), holds 56, and one that ends at 55, every earlier
// build's, does not. The contract's margin is the Lab recording's default search margin.
#[test]
fn c2a_the_file_needs_package_56_and_this_build_declares_it() {
    let declared = serde_json::to_vec(&calibration("neutral")).expect("JSON");
    let control = serde_json::to_vec(&json!({"execution_mode": "recognize_only"})).expect("JSON");
    assert_eq!(DISPLAY_CALIBRATION_PACKAGE_REVISION, 56);
    assert_eq!(
        revision_of(&[
            (CALIBRATION, declared.clone()),
            ("packs/neutral.feature/control.json", control.clone()),
        ]),
        56
    );
    assert_eq!(revision_of(&[(CALIBRATION, b"not json".to_vec())]), 56);
    assert_eq!(
        revision_of(&[("packs/neutral.feature/control.json", control.clone())]),
        3
    );
    assert_eq!(
        revision_of(&[
            ("packs/neutral.feature/control.json", control),
            ("packs/neutral.feature/display-calibration.json", declared),
        ]),
        3
    );

    let own = own_package_range();
    assert_eq!(own, [3, 58]);
    assert!(package_edge_holds(own, [56, 56]));
    assert!(!package_edge_holds([3, 55], [56, 56]));

    assert_eq!(
        DISPLAY_CALIBRATION_SEARCH_MARGIN_PX,
        i64::from(actingcommand_lab::LAB_RECORDING_DEFAULT_SEARCH_MARGIN)
    );
}

// With the root's `pages.json`, `display-calibration.json` well formed is valid in its family, with
// no warning; one of another game with a page written twice is `resource_declaration_invalid`
// naming the file, with the first issue (`game_mismatch` at `/game`) in the details and both in the
// message; and a Git deletion of it is a removal that needs no other document.
#[test]
fn c2a_resource_validate_reads_the_file_in_its_family() {
    let temp = TempDir::new().expect("a temporary directory");
    write_json(&temp.path().join(PAGES), &pages());
    write_json(&temp.path().join(CALIBRATION), &calibration("neutral"));
    let result = validate(temp.path(), &[CALIBRATION]);
    assert_eq!(result.exit_code(), 0, "{}", result.envelope_json());
    let data = result.envelope.data.as_ref().expect("the validation");
    assert_eq!(data["status"], "valid");
    assert_eq!(
        data["entries"],
        json!([{"path": CALIBRATION, "status": "valid",
                "family": "standard_pack_display_calibration"}])
    );
    assert_eq!(data["warnings"], json!([]));

    let mut refused = calibration("other");
    let page = refused["pages"][0].clone();
    refused["pages"] = json!([page.clone(), page]);
    write_json(&temp.path().join(CALIBRATION), &refused);
    let result = validate(temp.path(), &[CALIBRATION]);
    assert_eq!(result.exit_code(), 2, "{}", result.envelope_json());
    let error = result.envelope.error.as_ref().expect("a refusal");
    assert_eq!(error.code, INVALID, "{}", result.envelope_json());
    let details = error.details.clone().expect("its details");
    assert_eq!(details["declaration_file"], CALIBRATION, "{details}");
    assert_eq!(
        details["standard_pack_problem"], "game_mismatch",
        "{details}"
    );
    assert_eq!(details["json_pointer"], "/game", "{details}");
    for issue in [
        "standard_pack_problem=game_mismatch json_pointer=/game",
        "standard_pack_problem=display_calibration_duplicate json_pointer=/pages/1/page",
    ] {
        assert!(error.message.contains(issue), "{}", error.message);
    }

    let repo = temp.path().join("repo");
    fs::create_dir(&repo).expect("the repository");
    let list = temp.path().join("changes.bin");
    fs::write(&list, b"D\0display-calibration.json\0").expect("the Git list");
    let result = run_cli(
        [
            "--json".to_owned(),
            "resource".to_owned(),
            "validate".to_owned(),
            "--repo".to_owned(),
            repo.display().to_string(),
            "--changed-paths-file".to_owned(),
            list.display().to_string(),
        ],
        true,
    );
    assert_eq!(result.exit_code(), 0, "{}", result.envelope_json());
    let data = result.envelope.data.as_ref().expect("the validation");
    assert_eq!(
        data["entries"],
        json!([{"path": CALIBRATION, "status": "removed",
                "reference_scope": "current_local_declaration_dependencies",
                "checked_declarations": []}])
    );
}

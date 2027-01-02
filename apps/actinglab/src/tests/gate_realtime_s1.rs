// SPDX-License-Identifier: AGPL-3.0-only

// Realtime S1 (the coordinator's rulings of 12-20; contracts/component-interfaces.md, the
// `package` row 53; contracts/resource-verify.md, "The `package` revision";
// contracts/resource-declarations.md, the row `realtime.json`): a game root's `realtime.json`
// takes the `package` revision 53, which `standard-pack build`'s revision table counts by the
// file's presence at the zip's root, whatever it holds, and this build declares [3, 53]; `resource
// validate` reads a repository root's `realtime.json` by its one reader, for the game of the
// root's `pages.json`: well formed it is valid in its family `standard_pack_realtime`, refused it is
// `resource_declaration_invalid` with the first issue's `standard_pack_problem` and
// `json_pointer` and every issue in the message, and a Git deletion of it is a removal. The
// repositories are neutral fixtures (game `neutral`) in a temporary directory. No clock is read and
// nothing sleeps.

use super::*;
use actingcommand_contract::package_edge_holds;
use std::collections::BTreeMap;

const PAGES: &str = "pages.json";
const REALTIME: &str = "realtime.json";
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
        "pages": [{"id": "home", "kind": "page"}]
    })
}

/// A `realtime.json` of `game`: one server whose one set's clicks follow targets and a fixed box.
fn realtime(game: &str) -> Value {
    json!({
        "schema_version": "actingcommand.realtime.v1",
        "game": game,
        "servers": [{
            "server": "test",
            "package_id": "neutral.test.realtime",
            "settle_within_ms": 2000,
            "sets": [{
                "id": "field",
                "battle_pages": ["battle_field"],
                "paused_pages": ["battle_paused"],
                "pause": {"kind": "target", "target_id": "battle/pause_button"},
                "resume": {"kind": "rect", "x": 10, "y": 10, "width": 20, "height": 20},
                "confirm_within_ms": 1500,
                "max_presses": 1,
                "repress_after_ms": 800,
                "resume_lead_ms": 0,
                "operable_while_paused": true
            }]
        }]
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

// The revision table counts `realtime.json` at the zip's root as 53, whatever it holds, and a zip
// without it stays at 3; the same name inside a pack counts nothing. This build's range, [3, 60]
// (Workflow #522 BOOK-B2 raised it from [3, 53] to [3, 54], Workflow #522 C2a to [3, 56],
// `unknown_screen` of `interrupts.json` to [3, 57], a color probe's `share` to [3, 58], the
// maintenance use `standby` of a `bundle.json` to [3, 59] and a layout's
// `instance_suppress_iou_milli` to [3, 60]), holds 53, and one that ends at 52, every earlier
// build's, does not.
#[test]
fn realtime_s1_the_file_needs_package_53_and_this_build_declares_it() {
    let declared = serde_json::to_vec(&realtime("neutral")).expect("JSON");
    let control = serde_json::to_vec(&json!({"execution_mode": "recognize_only"})).expect("JSON");
    assert_eq!(
        revision_of(&[
            (REALTIME, declared.clone()),
            ("packs/neutral.test.realtime/control.json", control.clone()),
        ]),
        53
    );
    assert_eq!(revision_of(&[(REALTIME, b"not json".to_vec())]), 53);
    assert_eq!(
        revision_of(&[("packs/neutral.test.realtime/control.json", control.clone())]),
        3
    );
    assert_eq!(
        revision_of(&[
            ("packs/neutral.test.realtime/control.json", control),
            ("packs/neutral.test.realtime/realtime.json", declared),
        ]),
        3
    );

    let own = own_package_range();
    assert_eq!(own, [3, 60]);
    assert!(package_edge_holds(own, [53, 53]));
    assert!(!package_edge_holds([3, 52], [53, 53]));
}

// With the root's `pages.json`, `realtime.json` well formed is valid in its family, with no
// warning; one of another game with a server written twice is `resource_declaration_invalid`
// naming the file, with the first issue (`game_mismatch` at `/game`) in the details and both in
// the message; and a Git deletion of it is a removal that needs no other document.
#[test]
fn realtime_s1_resource_validate_reads_the_file_in_its_family() {
    let temp = TempDir::new().expect("a temporary directory");
    write_json(&temp.path().join(PAGES), &pages());
    write_json(&temp.path().join(REALTIME), &realtime("neutral"));
    let result = validate(temp.path(), &[REALTIME]);
    assert_eq!(result.exit_code(), 0, "{}", result.envelope_json());
    let data = result.envelope.data.as_ref().expect("the validation");
    assert_eq!(data["status"], "valid");
    assert_eq!(
        data["entries"],
        json!([{"path": REALTIME, "status": "valid", "family": "standard_pack_realtime"}])
    );
    assert_eq!(data["warnings"], json!([]));

    let mut refused = realtime("other");
    let server = refused["servers"][0].clone();
    refused["servers"] = json!([server.clone(), server]);
    write_json(&temp.path().join(REALTIME), &refused);
    let result = validate(temp.path(), &[REALTIME]);
    assert_eq!(result.exit_code(), 2, "{}", result.envelope_json());
    let error = result.envelope.error.as_ref().expect("a refusal");
    assert_eq!(error.code, INVALID, "{}", result.envelope_json());
    let details = error.details.clone().expect("its details");
    assert_eq!(details["declaration_file"], REALTIME, "{details}");
    assert_eq!(
        details["standard_pack_problem"], "game_mismatch",
        "{details}"
    );
    assert_eq!(details["json_pointer"], "/game", "{details}");
    for issue in [
        "standard_pack_problem=game_mismatch json_pointer=/game",
        "standard_pack_problem=realtime_duplicate json_pointer=/servers/1/server",
    ] {
        assert!(error.message.contains(issue), "{}", error.message);
    }

    let repo = temp.path().join("repo");
    fs::create_dir(&repo).expect("the repository");
    let list = temp.path().join("changes.bin");
    fs::write(&list, b"D\0realtime.json\0").expect("the Git list");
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
        json!([{"path": REALTIME, "status": "removed",
                "reference_scope": "current_local_declaration_dependencies",
                "checked_declarations": []}])
    );
}

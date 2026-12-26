// SPDX-License-Identifier: AGPL-3.0-only

// The coordinator's rulings of 12-25 on the unknown screen, item 1 (contracts/component-interfaces.md,
// the `package` row 57; contracts/resource-verify.md, "The `package` revision"): a game root whose
// `interrupts.json` writes the member `unknown_screen` takes the `package` revision 57, which
// `standard-pack build`'s revision table counts for the member of the file itself, whatever it
// holds; a file without it, and the same name anywhere else, keep their revision. This build
// declares [3, 58]. `resource validate` reads the member with the file, in its family. The zip
// entries and the repository are neutral fixtures; no clock is read and nothing sleeps.

use super::*;
use actingcommand_contract::package_edge_holds;
use std::collections::BTreeMap;

const INTERRUPTS: &str = "interrupts.json";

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

/// `interrupts.json` of the game `neutral` with the shared interrupt page `notice`, which names a
/// handler, and `unknown_screen` holding `declared` when one is given.
fn interrupts(declared: Option<Value>) -> Value {
    let mut file = json!({
        "schema_version": "actingcommand.interrupts.v1",
        "game": "neutral",
        "interrupts": [{"page": "notice", "handlers": ["neutral.close"], "then": "resume",
                        "max_per_run": 1}]
    });
    if let Some(declared) = declared {
        file["unknown_screen"] = declared;
    }
    file
}

/// The member that keeps every rule of the file's reader.
fn unknown_screen() -> Value {
    json!({
        "text_target": "unknown/text",
        "close_words": ["close-a"],
        "choice_words": ["choice-a"],
        "icon_targets": [],
        "positions": [{"id": "blank", "x": 20, "y": 560, "width": 60, "height": 60}],
        "back_key": false,
        "settle_ms": 8000,
        "after_press_ms": 2000,
        "max_presses": 8,
        "max_ms": 120_000
    })
}

/// The revision `content_revision` gives the zip of `entries`, each a name and its document.
fn revision_of(entries: &[(&str, &Value)]) -> u64 {
    let zip = entries
        .iter()
        .map(|(name, value)| {
            (
                (*name).to_owned(),
                serde_json::to_vec(value).expect("fixture JSON"),
            )
        })
        .collect::<BTreeMap<_, _>>();
    crate::resource_verify::revision::content_revision(&zip)
}

// `interrupts.json` with the member needs 57, whatever the member holds, over an entry whose word
// needs 44 too; without it the file needs what it needed, 3, and 44 with that entry. The name in an
// entry of the file, or in a pack's task file, counts nothing. This build's range holds 57, and one
// that ends at 56, every earlier build's, does not.
#[test]
fn us1_the_member_needs_package_57_and_a_file_without_it_keeps_its_revision() {
    assert_eq!(
        revision_of(&[(INTERRUPTS, &interrupts(Some(unknown_screen())))]),
        57
    );
    for held in [Value::Null, json!({}), json!("prose")] {
        assert_eq!(
            revision_of(&[(INTERRUPTS, &interrupts(Some(held.clone())))]),
            57,
            "{held}"
        );
    }
    assert_eq!(revision_of(&[(INTERRUPTS, &interrupts(None))]), 3);

    let maintenance = |declared: Option<Value>| {
        let mut file = interrupts(declared);
        file["interrupts"][0]["then"] = json!("end_run");
        file["interrupts"][0]["result"] = json!("maintenance");
        file
    };
    assert_eq!(revision_of(&[(INTERRUPTS, &maintenance(None))]), 44);
    assert_eq!(
        revision_of(&[(INTERRUPTS, &maintenance(Some(unknown_screen())))]),
        57
    );

    let mut elsewhere = interrupts(None);
    elsewhere["interrupts"][0]["unknown_screen"] = unknown_screen();
    let control = json!({"execution_mode": "linear_steps"});
    let task = json!({"unknown_screen": unknown_screen()});
    assert_eq!(
        revision_of(&[
            (INTERRUPTS, &elsewhere),
            ("packs/neutral.close/control.json", &control),
            (
                "packs/neutral.close/resources/operations/task/task.json",
                &task
            ),
        ]),
        3
    );

    let own = own_package_range();
    assert_eq!(own, [3, 58]);
    assert!(package_edge_holds(own, [57, 57]));
    assert!(!package_edge_holds([3, 56], [57, 57]));
}

/// `actinglab --json resource validate --repo <repo> --changed-path interrupts.json` over a
/// repository root with a page list and `file` as its `interrupts.json`.
fn validate(file: &Value) -> CliResult {
    let repo = TempDir::new().expect("a temporary directory");
    let pages = json!({
        "schema_version": "actingcommand.pages.v1",
        "game": "neutral",
        "features": ["neutral.feature"],
        "pages": [{"id": "home", "kind": "page"}, {"id": "notice", "kind": "overlay"}]
    });
    for (name, value) in [("pages.json", &pages), (INTERRUPTS, file)] {
        fs::write(
            repo.path().join(name),
            serde_json::to_vec_pretty(value).expect("fixture JSON"),
        )
        .expect("write the fixture");
    }
    run_cli(
        [
            "--json".to_owned(),
            "resource".to_owned(),
            "validate".to_owned(),
            "--repo".to_owned(),
            repo.path().display().to_string(),
            "--changed-path".to_owned(),
            INTERRUPTS.to_owned(),
        ],
        true,
    )
}

// `resource validate` reads the member with the file, valid in its family `standard_pack_interrupts`;
// a member past a bound is refused with its problem at its pointer.
#[test]
fn us1_resource_validate_reads_the_member_with_the_file() {
    let result = validate(&interrupts(Some(unknown_screen())));
    assert_eq!(result.exit_code(), 0, "{}", result.envelope_json());
    let data = result.envelope.data.as_ref().expect("the validation");
    assert_eq!(
        data["entries"],
        json!([{"path": INTERRUPTS, "status": "valid", "family": "standard_pack_interrupts"}])
    );

    let mut past = unknown_screen();
    past["settle_ms"] = json!(60_001);
    let result = validate(&interrupts(Some(past)));
    assert_eq!(result.exit_code(), 2, "{}", result.envelope_json());
    let error = result.envelope.error.as_ref().expect("a refusal");
    assert_eq!(error.code, "resource_declaration_invalid");
    let issue = "standard_pack_problem=unknown_screen_out_of_limits \
                 json_pointer=/unknown_screen/settle_ms";
    assert!(error.message.contains(issue), "{}", error.message);
}

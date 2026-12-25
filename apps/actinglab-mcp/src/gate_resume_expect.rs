// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.185 (the coordinator's ruling of 12-25; `contracts/scheduling-pause.md`, "Conditional
//! resume"): `ac_resume` hands on the pause it is given, and its schema says where one is read.
//!
//! - `resume_expect_ac_resume_hands_on_the_pause_it_is_given`: a pause as `ac_status` shows it, as
//!   the object and as the JSON text of it (`expect` has no type in the schema, so a client may
//!   send either), reaches the code that serves the row as it came (what that code does with each
//!   is `actinglab`'s `gate_resume_expect`); without it the call is refused `required` before
//!   anything is sent; the tool's description of `expect` names the answers that show a pause and
//!   the two members read. No Runtime, no clock.

use crate::calls;
use crate::tools::{Catalog, Listing};
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_lab_ops::cli_line;
use actingcommand_lab_ops::locate::AuthoringModule;
use actingcommand_lab_ops::table::{self, OperationModule};
use serde_json::{Value, json};

/// A place outside any installation root (the listing names its modules, so it is not read).
fn unrooted() -> Result<AuthoringModule, Outcome> {
    Ok(AuthoringModule::Unrooted)
}

#[test]
fn resume_expect_ac_resume_hands_on_the_pause_it_is_given() {
    let table = table::operation_table().expect("the operation table this build embeds reads");
    let operation = table.operation("resume").expect("the row resume");
    let exports = tempfile::tempdir().expect("tempdir");
    let pause = json!({
        "revision": 3,
        "pause_mode": "stand",
        "owner_epoch": "epoch_0123456789abcdef0123456789abcdef",
    });
    for expect in [pause.clone(), Value::String(pause.to_string())] {
        let arguments = json!({"instance": "neutral.a", "expect": expect});
        let Value::Object(arguments) = arguments else {
            panic!("arguments are an object");
        };
        let handed = calls::prepare(operation, &arguments, exports.path())
            .unwrap_or_else(|refused| panic!("the pause is taken: {}", refused.outcome));
        assert_eq!(handed, arguments, "handed on as given, nothing added");
    }

    let bare = serde_json::Map::from_iter([("instance".to_owned(), json!("neutral.a"))]);
    let refused = calls::prepare(operation, &bare, exports.path())
        .expect_err("ac_resume lifts no pause its caller did not name");
    let refused = cli_line::outcome_value(&refused.outcome, Detail::Full);
    assert_eq!(
        (
            &refused["values"]["argument"],
            &refused["values"]["argument_problem"]
        ),
        (&json!("expect"), &json!("required")),
        "{refused}"
    );

    let catalog = Catalog::of(&table).expect("the table's tools are generated");
    let listed = catalog.listed(&Listing::Named(vec![OperationModule::Core]), &unrooted);
    let tool = listed
        .iter()
        .find(|definition| definition["name"] == "ac_resume")
        .unwrap_or_else(|| panic!("ac_resume is listed"));
    let described = tool["inputSchema"]["properties"]["expect"]["description"]
        .as_str()
        .unwrap_or_else(|| panic!("expect is described: {tool}"));
    for named in [
        "instances[].pause",
        "global_pause",
        "owner_epoch",
        "revision",
    ] {
        assert!(described.contains(named), "{named}: {described}");
    }
}

// SPDX-License-Identifier: AGPL-3.0-only

//! A press that resumes its battle first (since 0.12.195; `contracts/lab-two-entries.md` §9.3, "A
//! press that resumes its battle first"; `apps/actinglab-mcp/MANUAL.md`): the parameters of the
//! four tools that take it, in the tools this build generates from the operation table it embeds. No
//! Runtime, no child process, no clock.
//!
//! - `resume_first_m1_the_four_presses_take_resume_first_and_run_ms`: `ac_tap`, `ac_swipe`,
//!   `ac_long_tap` and `ac_key` each list `resume_first` (a boolean) and `run_ms` (an integer),
//!   neither required; `ac_text`, `ac_do` and `ac_realtime_step` list neither; the instructions and
//!   the manual name the three parts of the answer an agent decides by.

use crate::tools::{self, Catalog, Listing};
use actingcommand_contract::outcome::Outcome;
use actingcommand_lab_ops::locate::AuthoringModule;
use actingcommand_lab_ops::table::{self, OperationModule};
use serde_json::{Value, json};

/// The manual, as the repository holds it beside this program.
const MANUAL: &str = include_str!("../MANUAL.md");

/// A place outside any installation root (the listing names its modules, so it is not read).
fn unrooted() -> Result<AuthoringModule, Outcome> {
    Ok(AuthoringModule::Unrooted)
}

#[test]
fn resume_first_m1_the_four_presses_take_resume_first_and_run_ms() {
    let table = table::operation_table().expect("the operation table this build embeds reads");
    let catalog = Catalog::of(&table).expect("the table's tools are generated");
    let listed = catalog.listed(&Listing::Named(vec![OperationModule::Debugging]), &unrooted);
    let schema = |name: &str| -> Value {
        listed
            .iter()
            .find(|definition| definition["name"] == name)
            .unwrap_or_else(|| panic!("{name} is listed"))["inputSchema"]
            .clone()
    };
    for name in ["ac_tap", "ac_swipe", "ac_long_tap", "ac_key"] {
        let schema = schema(name);
        for (member, kind) in [("resume_first", "boolean"), ("run_ms", "integer")] {
            assert_eq!(
                schema["properties"][member]["type"], kind,
                "{name}: {schema}"
            );
            assert!(
                !schema["required"]
                    .as_array()
                    .is_some_and(|required| required.contains(&json!(member))),
                "{name}: {member} is required: {schema}"
            );
        }
    }
    for name in ["ac_text", "ac_do", "ac_realtime_step"] {
        let schema = schema(name);
        for member in ["resume_first", "run_ms"] {
            assert!(
                schema["properties"].get(member).is_none(),
                "{name} takes no {member}: {schema}"
            );
        }
    }
    for (text, what) in [
        (tools::INSTRUCTIONS, "the instructions"),
        (MANUAL, "the manual"),
    ] {
        for word in ["resume_first", "agent_press", "resend"] {
            assert!(text.contains(word), "{what} name {word}");
        }
    }
}

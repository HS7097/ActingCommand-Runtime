// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 standby (since 0.12.193; `contracts/lab-two-entries.md` §9.3, "The standby
//! package"): the MCP face of the core rows `standby`, `standby set`, `standby clear`, (since
//! 0.12.200) `standby packages` and (since 0.12.205) `standby here set` and `standby here clear`. The
//! tools this build generates from the operation table it embeds: no Runtime, no child, no clock.
//!
//! - `sb_l4_the_tools_have_the_rows_names_and_parameters`: each row is offered as the tool of its name
//!   in the core module's list, its input schema has exactly the row's parameters in their order, no
//!   other member, and requires what the row requires; `standby` and `standby packages` read only and
//!   are served by a `serve` child, which reads packages; the four that write are served in this
//!   process and are not destructive.

use crate::tools::{self, Catalog, Listing, Serving};
use actingcommand_contract::outcome::Outcome;
use actingcommand_lab_ops::locate::AuthoringModule;
use actingcommand_lab_ops::table::{self, OperationModule};
use serde_json::{Value, json};

/// Parameter names in their order.
type Names = &'static [&'static str];

/// A place outside any installation root (the listing names its modules, so it is not read).
fn unrooted() -> Result<AuthoringModule, Outcome> {
    Ok(AuthoringModule::Unrooted)
}

#[test]
fn sb_l4_the_tools_have_the_rows_names_and_parameters() {
    let table = table::operation_table().expect("the operation table this build embeds reads");
    let catalog = Catalog::of(&table).expect("the table's tools are generated");
    let listed = catalog.listed(&Listing::Named(vec![OperationModule::Core]), &unrooted);
    let rows: [(&str, &str, Serving, Names, Names); 6] = [
        (
            "standby",
            "ac_standby",
            Serving::Child,
            &["instance", "all"],
            &[],
        ),
        (
            "standby set",
            "ac_standby_set",
            Serving::Core,
            &["instance", "package", "expected_version"],
            &["instance", "package"],
        ),
        (
            "standby clear",
            "ac_standby_clear",
            Serving::Core,
            &["instance", "expected_version"],
            &["instance"],
        ),
        (
            "standby here set",
            "ac_standby_here_set",
            Serving::Core,
            &["instance", "expected_version"],
            &["instance"],
        ),
        (
            "standby here clear",
            "ac_standby_here_clear",
            Serving::Core,
            &["instance", "expected_version"],
            &["instance"],
        ),
        (
            "standby packages",
            "ac_standby_packages",
            Serving::Child,
            &["root"],
            &["root"],
        ),
    ];
    for (name, tool, serving, params, required) in rows {
        let row = table
            .operation(name)
            .unwrap_or_else(|| panic!("the table has the row {name}"));
        assert_eq!(tools::tool_name(row), tool);
        assert!(catalog.offers(tool), "{tool} is offered");
        assert_eq!(tools::serving(row), serving, "{tool}");
        assert_eq!(
            row.params
                .iter()
                .map(|param| param.name.as_str())
                .collect::<Vec<_>>(),
            params,
            "{name}"
        );
        let definition = listed
            .iter()
            .find(|definition| definition["name"] == tool)
            .unwrap_or_else(|| panic!("{tool} is listed with the core module"));
        assert_eq!(
            definition["annotations"],
            json!({"readOnlyHint": serving == Serving::Child, "destructiveHint": false,
                   "openWorldHint": false}),
            "{definition}"
        );
        let schema = &definition["inputSchema"];
        let names = schema["properties"]
            .as_object()
            .map(|properties| properties.keys().map(String::as_str).collect::<Vec<_>>())
            .unwrap_or_default();
        assert_eq!(names, params, "{schema}");
        assert_eq!(
            schema.get("required").cloned().unwrap_or_else(|| json!([])),
            json!(required),
            "{schema}"
        );
        assert_eq!(
            schema["additionalProperties"],
            Value::Bool(false),
            "{schema}"
        );
    }
}

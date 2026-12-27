// SPDX-License-Identifier: AGPL-3.0-only

//! External runners L1 (since 0.12.194; `contracts/install-cli.md`, "Changing one external runner",
//! *Attached to an application*): the MCP face of the rescue rows `external-runner add`,
//! `external-runner update` and `external-runner remove`. The tools this build generates from the
//! operation table it embeds: no Runtime, no child, no clock.
//!
//! - `external_l1_m1_the_tools_take_the_rows_parameters`: each row is offered as the tool of its name in
//!   the rescue module's list, its input schema has exactly the row's parameters in their order, no
//!   other member, and requires what the row requires: an `add` the application and the program's
//!   folder, External runners L2 and no declaration; `external-runner inspect` that folder alone;
//!   External runners L3: `external-runner host place` the attachment's two files, and
//!   `external-runner host list` nothing. The command line's half is actinglab's gate of the same name,
//!   with the same lists.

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
fn external_l1_m1_the_tools_take_the_rows_parameters() {
    let table = table::operation_table().expect("the operation table this build embeds reads");
    let catalog = Catalog::of(&table).expect("the table's tools are generated");
    let listed = catalog.listed(&Listing::Named(vec![OperationModule::Rescue]), &unrooted);
    let rows: [(&str, &str, Names, Names); 6] = [
        (
            "external-runner inspect",
            "ac_external_runner_inspect",
            &["home", "instance", "declaration", "dir", "kind", "config"],
            &["home"],
        ),
        (
            "external-runner add",
            "ac_external_runner_add",
            &[
                "instance",
                "home",
                "declaration",
                "dir",
                "kind",
                "id",
                "plan",
                "expect",
                "config",
            ],
            &["instance", "home"],
        ),
        (
            "external-runner update",
            "ac_external_runner_update",
            &[
                "runner",
                "instance",
                "home",
                "declaration",
                "dir",
                "plan",
                "expect",
                "config",
            ],
            &["runner"],
        ),
        (
            "external-runner remove",
            "ac_external_runner_remove",
            &["runner", "plan", "config"],
            &["runner"],
        ),
        (
            "external-runner host place",
            "ac_external_runner_host_place",
            &["zip", "sums", "plan"],
            &["zip", "sums"],
        ),
        (
            "external-runner host list",
            "ac_external_runner_host_list",
            &["verify"],
            &[],
        ),
    ];
    for (name, tool, params, required) in rows {
        let row = table
            .operation(name)
            .unwrap_or_else(|| panic!("the table has the row {name}"));
        assert_eq!(tools::tool_name(row), tool);
        assert_eq!(tools::serving(row), Serving::Rescue, "{tool}");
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
            .unwrap_or_else(|| panic!("{tool} is listed with the rescue module"));
        let schema = &definition["inputSchema"];
        let names = schema["properties"]
            .as_object()
            .map(|properties| properties.keys().map(String::as_str).collect::<Vec<_>>())
            .unwrap_or_default();
        assert_eq!(names, params, "{schema}");
        // A schema that requires nothing leaves the member out.
        let stated = if required.is_empty() {
            Value::Null
        } else {
            json!(required)
        };
        assert_eq!(schema["required"], stated, "{schema}");
        assert_eq!(
            schema["additionalProperties"],
            Value::Bool(false),
            "{schema}"
        );
    }
}

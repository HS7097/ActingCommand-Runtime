// SPDX-License-Identifier: AGPL-3.0-only

// External runners L1 (since 0.12.194; contracts/install-cli.md, "Changing one external runner",
// *Attached to an application*): the command line of the rescue rows `external-runner add`,
// `external-runner update` and `external-runner remove`. Words read against the operation table this
// build embeds: no row runs, no Runtime, no clock.
// - `external_l1_m1_the_command_line_reads_the_rows_parameters`: a line with every parameter of a row is
//   read as exactly those, by the names and in the order the table declares them, which are the MCP
//   tool's (actinglab-mcp's gate of the same name has the same lists); an `add` that leaves out the
//   application or the program's folder is refused by that flag, and an `update` needs neither.
//   External runners L2: `external-runner inspect` takes that folder in its place, and neither row
//   needs a declaration. External runners L3: `external-runner host place` needs the zip and the file
//   that lists it, and `external-runner host list` nothing.

use crate::cli_module::{self, words};
use serde_json::{Value, json};

#[test]
fn external_l1_m1_the_command_line_reads_the_rows_parameters() {
    let table = cli_module::table().expect("the operation table");
    let read = |line: &[&str]| {
        let line = line
            .iter()
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>();
        words::parse(table, &line)
    };
    let zeros = "0".repeat(64);
    let digest = zeros.as_str();
    let rows: [(&str, &str, Vec<&str>, Value); 6] = [
        (
            "external-runner inspect",
            "ac_external_runner_inspect",
            vec![
                "engine",
                "--instance",
                "neutral.a",
                "--declaration",
                "declaration.json",
                "--dir",
                "overlay=one",
                "--kind",
                "engine_a",
                "--config",
                "candidate.json",
            ],
            json!({
                "home": "engine", "instance": "neutral.a", "declaration": "declaration.json",
                "dir": ["overlay=one"], "kind": "engine_a", "config": "candidate.json",
            }),
        ),
        (
            "external-runner add",
            "ac_external_runner_add",
            vec![
                "--instance",
                "neutral.a",
                "--home",
                "engine",
                "--declaration",
                "declaration.json",
                "--dir",
                "host=one",
                "--dir",
                "engine=two",
                "--kind",
                "engine_a",
                "--id",
                "engine_b",
                "--plan",
                "--expect",
                digest,
                "--config",
                "candidate.json",
            ],
            json!({
                "instance": "neutral.a", "home": "engine", "declaration": "declaration.json",
                "dir": ["host=one", "engine=two"], "kind": "engine_a", "id": "engine_b",
                "plan": true, "expect": digest, "config": "candidate.json",
            }),
        ),
        (
            "external-runner update",
            "ac_external_runner_update",
            vec![
                "engine_b",
                "--instance",
                "neutral.a",
                "--home",
                "engine",
                "--declaration",
                "declaration.json",
                "--dir",
                "host=one",
                "--plan",
                "--expect",
                digest,
                "--config",
                "candidate.json",
            ],
            json!({
                "runner": "engine_b", "instance": "neutral.a", "home": "engine",
                "declaration": "declaration.json", "dir": ["host=one"], "plan": true,
                "expect": digest, "config": "candidate.json",
            }),
        ),
        (
            "external-runner remove",
            "ac_external_runner_remove",
            vec!["engine_b", "--plan", "--config", "candidate.json"],
            json!({"runner": "engine_b", "plan": true, "config": "candidate.json"}),
        ),
        (
            "external-runner host place",
            "ac_external_runner_host_place",
            vec!["host.zip", "--sums", "SHA256SUMS", "--plan"],
            json!({"zip": "host.zip", "sums": "SHA256SUMS", "plan": true}),
        ),
        (
            "external-runner host list",
            "ac_external_runner_host_list",
            vec!["--verify"],
            json!({"verify": true}),
        ),
    ];
    for (name, tool, rest, params) in rows {
        let row = table.operation(name).expect("the row");
        assert!(words::offered(row), "{name}");
        assert_eq!(row.mcp_tool(), tool);
        let line = name.split(' ').chain(rest).collect::<Vec<_>>();
        let call = read(&line).unwrap_or_else(|outcome| panic!("{line:?}: {outcome:?}"));
        assert_eq!(call.name, name);
        assert_eq!(
            row.params
                .iter()
                .map(|param| param.name.as_str())
                .collect::<Vec<_>>(),
            params
                .as_object()
                .expect("the parameters")
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            "{name}: every parameter of the row, in its order"
        );
        assert_eq!(Value::Object(call.params), params, "{line:?}");
    }

    let whole = [
        "external-runner",
        "add",
        "--instance",
        "neutral.a",
        "--home",
        "engine",
    ];
    assert!(read(&whole).is_ok());
    for flag in ["--instance", "--home"] {
        let at = whole
            .iter()
            .position(|word| *word == flag)
            .expect("the flag");
        let line = [&whole[..at], &whole[at + 2..]].concat();
        let refused = read(&line).expect_err(flag);
        assert_eq!(refused.value("argument"), Some(&json!(flag)), "{refused:?}");
        assert_eq!(
            refused.value("argument_problem"),
            Some(&json!("required")),
            "{refused:?}"
        );
    }
    assert!(read(&["external-runner", "update", "engine_b"]).is_ok());
    assert!(read(&["external-runner", "inspect", "engine"]).is_ok());
    let refused = read(&["external-runner", "inspect"]).expect_err("no folder");
    assert_eq!(
        refused.value("argument_problem"),
        Some(&json!("required")),
        "{refused:?}"
    );
    // A host is placed only from an attachment that is listed.
    let refused = read(&["external-runner", "host", "place", "host.zip"]).expect_err("no sums");
    assert_eq!(
        refused.value("argument"),
        Some(&json!("--sums")),
        "{refused:?}"
    );
    assert_eq!(
        refused.value("argument_problem"),
        Some(&json!("required")),
        "{refused:?}"
    );
}

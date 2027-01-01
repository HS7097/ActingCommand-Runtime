// SPDX-License-Identifier: AGPL-3.0-only

// #398 DB-2 (register §1.467; contracts/device-binding.md, "Choosing a device"; the coordinator's
// ruling 5 in work order rd-1117/brief-398-db2-devices-before-install.md): a client learns what
// the Lab it carries can do without a new interface name, by asking it for a row of the operation
// table this build embeds: `actinglab --json help <row words>` (Workflow #434 CLI-HELP, register
// §1.313), which reads nothing else and sends nothing.
// - db2_t5_help_answers_the_parameters_of_devices_and_devices_bind_as_the_table_holds_them:
//   `--json help devices` and `--json help devices bind` answer `command.params`, each parameter's
//   name, form, type and required as the table file holds them, in its order; among them what an
//   installer looks for: `devices` takes `root`, `config`, `key_salt` and `key_salt_env`, and
//   `devices bind` takes `config` and `device_key`, its `handle` no longer required. Fix round 1
//   (work order rd-1118/brief-398-db2-fix1.md, item 4): every option either row takes is among
//   them, `devices bind`'s `root` too, and each parameter's written form (`params[].written`) is
//   pinned. A binding ticket is opt-in. The conditional write has its own Windows rescue row:
//   only an exact alias and the ticket are common to binding and unbinding.
//   A named group needs its own ticket and the complete, ordered list of member ids.
// The operation table this build embeds and the table file; no Runtime, no device, no clock.

use super::gate_434_lab5b4::{Isolated, printed};
use super::*;
use serde_json::{Value, json};

/// The operation table as this repository holds it.
const TABLE: &str = include_str!("../../../../contracts/lab-operations.json");

/// Fix round 1: each row's parameters as the command line writes them (row, parameter, written
/// form), in the table's order.
const WRITTEN: [(&str, &str, &str); 23] = [
    ("devices", "config", "--config <file>"),
    ("devices", "root", "--root <dir>"),
    ("devices", "key_salt", "--key-salt <string>"),
    ("devices", "key_salt_env", "--key-salt-env <string>"),
    ("devices", "with_runtime", "--with-runtime"),
    ("devices", "binding_ticket", "--binding-ticket"),
    (
        "devices",
        "group_binding_ticket",
        "--group-binding-ticket <string>",
    ),
    ("devices bind", "instance", "<instance>"),
    ("devices bind", "handle", "<handle>"),
    ("devices bind", "config", "--config <file>"),
    ("devices bind", "bound_via", "--bound-via <ui>"),
    ("devices bind", "device_key", "--device-key <string>"),
    ("devices bind", "key_salt", "--key-salt <string>"),
    ("devices bind", "key_salt_env", "--key-salt-env <string>"),
    ("devices bind", "root", "--root <dir>"),
    ("instance binding", "alias", "<alias>"),
    ("instance binding", "expect", "--expect <string>"),
    ("instance binding", "device_key", "--device-key <string>"),
    ("instance binding", "unbind", "--unbind"),
    ("instance group-binding", "device_group", "<device_group>"),
    ("instance group-binding", "member", "--member <string>..."),
    ("instance group-binding", "expect", "--expect <string>"),
    (
        "instance group-binding",
        "device_key",
        "--device-key <string>",
    ),
];

/// A parameter's name, form, type and required, as data.
fn shape(param: &Value) -> Value {
    json!({
        "name": param["name"],
        "form": param["form"],
        "type": param["type"],
        "required": param["required"],
    })
}

/// The table file's parameters of the row `name`, each as [`shape`] gives it, in their order.
fn declared(name: &str) -> Vec<Value> {
    let table: Value = serde_json::from_str(TABLE).expect("the table file reads");
    let row = table["operations"]
        .as_array()
        .expect("its operations")
        .iter()
        .find(|row| row["name"] == name)
        .unwrap_or_else(|| panic!("the table has the row {name}"))
        .clone();
    row["params"]
        .as_array()
        .expect("its parameters")
        .iter()
        .map(shape)
        .collect()
}

/// The names among `params`.
fn names(params: &[Value]) -> Vec<String> {
    params
        .iter()
        .map(|param| param["name"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn db2_t5_help_answers_the_parameters_of_devices_and_devices_bind_as_the_table_holds_them() {
    let _guard = env_lock();
    let _isolated = Isolated::new();
    let mut answered = Vec::new();
    for (name, spoken) in [
        ("devices", &["devices"][..]),
        ("devices bind", &["devices", "bind"][..]),
        #[cfg(windows)]
        ("instance binding", &["instance", "binding"][..]),
        #[cfg(windows)]
        ("instance group-binding", &["instance", "group-binding"][..]),
    ] {
        let exit = printed(&[&["--json", "help"][..], spoken].concat());
        assert_eq!(exit.code, 0, "{name}: {:?}", exit.line);
        let line = exit.line.expect("help's line");
        let command = &line["command"];
        assert_eq!(command["name"], name, "{line}");
        let given = command["params"]
            .as_array()
            .unwrap_or_else(|| panic!("{name}'s parameters: {line}"));
        let params = given.iter().map(shape).collect::<Vec<_>>();
        assert_eq!(params, declared(name), "{name}: as the table holds them");
        // Fix round 1: how the command line writes each, as a client passes it.
        let written = given
            .iter()
            .map(|param| (param["name"].clone(), param["written"].clone()))
            .collect::<Vec<_>>();
        let pinned = WRITTEN
            .iter()
            .filter(|(row, _, _)| *row == name)
            .map(|(_, param, form)| (json!(param), json!(form)))
            .collect::<Vec<_>>();
        assert_eq!(written, pinned, "{name}: each parameter's written form");
        if name == "instance binding" {
            assert_eq!(command["runtime"], "required");
            assert_eq!(command["writes"], true);
            assert_eq!(params[0]["type"], "string", "alias only, not a selector");
            assert_eq!(params[0]["required"], true);
            assert_eq!(params[1]["required"], true);
        }
        if name == "instance group-binding" {
            assert_eq!(command["runtime"], "required");
            assert_eq!(command["writes"], true);
            assert!(params.iter().all(|param| param["required"] == true));
            assert_eq!(given[1]["repeat"], true);
        }
        answered.push(params);
    }

    // What an installer looks for before it offers a phone.
    let devices = names(&answered[0]);
    for name in [
        "root",
        "config",
        "key_salt",
        "key_salt_env",
        "with_runtime",
        "binding_ticket",
        "group_binding_ticket",
    ] {
        assert!(devices.iter().any(|given| given == name), "devices: {name}");
    }
    let bind = names(&answered[1]);
    // Fix round 1: and `devices bind`'s `--root`, the command line's own, declared now.
    for name in ["config", "device_key", "root"] {
        assert!(
            bind.iter().any(|given| given == name),
            "devices bind: {name}"
        );
    }
    let handle = answered[1]
        .iter()
        .find(|param| param["name"] == "handle")
        .expect("devices bind's handle");
    assert_eq!(
        handle["required"], false,
        "the device key may take its place"
    );

    #[cfg(windows)]
    {
        use crate::cli_module::{self, words};

        let table = cli_module::table().expect("embedded table");
        let ticket = format!("b1:{}:{}", "a".repeat(64), "b".repeat(64));
        let line = [
            "instance", "binding", "node.a", "--expect", &ticket, "--unbind",
        ];
        let cli = words::parse(table, &line.map(str::to_owned)).expect("explicit unbind");
        let mut request = json!({
            "op": "instance binding",
            "params": {"alias": "node.a", "expect": ticket, "unbind": true},
        });
        let served = words::from_json(table, &request.to_string()).expect("serve unbind");
        assert_eq!(cli, served);
        request["params"]["handle"] = json!("usb:7");
        assert!(words::from_json(table, &request.to_string()).is_err());

        // The order comes from the aliases in the listing, not from sorting the ids.
        let first = "instance_22222222222222222222222222222222";
        let last = "instance_11111111111111111111111111111111";
        let ticket = format!("g1:{}:{}", "a".repeat(64), "b".repeat(64));
        let key = format!("sha256:{}", "c".repeat(64));
        let line = [
            "instance",
            "group-binding",
            "device.one",
            "--member",
            first,
            "--member",
            last,
            "--expect",
            &ticket,
            "--device-key",
            &key,
        ];
        let cli = words::parse(table, &line.map(str::to_owned)).expect("all group members");
        let mut request = json!({
            "op": "instance group-binding",
            "params": {"device_group": "device.one", "member": [first, last],
                       "expect": ticket, "device_key": key},
        });
        let served = words::from_json(table, &request.to_string()).expect("serve group move");
        assert_eq!(cli, served);
        assert_eq!(cli.params["member"], json!([first, last]));
        for invalid in [json!([]), json!(first)] {
            request["params"]["member"] = invalid;
            assert!(words::from_json(table, &request.to_string()).is_err());
        }
        request["params"]["member"] = json!([first]);
        assert!(words::from_json(table, &request.to_string()).is_ok());
        request["params"]["unbind"] = json!(true);
        assert!(words::from_json(table, &request.to_string()).is_err());
    }
}

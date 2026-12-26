// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #434 LAB-5G6 (register §1.287, "Slice LAB-5G6"; coordinator work order
// `rd-1112/brief-lab5g6.md`; contracts/install-cli.md, "Running images"; the coordinator's ruling 5
// on board #434, 6775192250, not the owner's words): the register's named test
// `deploy_not_blocked_by_mcp`. A running image of the Lab's MCP server `actinglab-mcp.exe` is
// treated as a running `actingctl.exe` is: a deploy that replaces its file is planned and applied,
// the plan listing it under `running.renamed`; its file is renamed aside (`<file>.old-<ms>`, still
// read by the process that holds it) and the new build's file takes its place; the apply lists it
// under `running_renamed`, noted by the caveat `mcp_clients_on_previous_build`; in `tools\` and in
// `runtime\` alike. A running `tools\actinglab.exe` that is not the planning process blocked until
// LAB-DECOUPLE (0.12.190; the coordinator's ruling 3 of 2026-12-26) and is now renamed aside too,
// listed under `running.renamed_lab`, never with the server; and
// `deploy_not_blocked_by_a_running_lab_program_or_ledger_reader`: with an `actinglab.exe` and an
// `actingledger.exe` running beside the program that deploys, the deploy goes through, and while
// they run two more deploys go through and prune every other file of the first but theirs. The
// second commit (the coordinator's ruling of 2026-11-12 on board
// #434) adds: the server serves MCP by its image name (`host::serves_mcp`), so `install status`
// lists it on its replaced file among `mcp_servers_on_old_images` as it lists today's
// `actingctl.exe mcp-serve`; and the second entry is an entry (`plan::MCP_ENTRY_IMAGES`), so
// `deploy_notice_counts_the_mcp_server_as_todays` finds the notice `mcp_clients_reconnect`
// counting the server as it counts today's. The running images are read from probe-shaped rows by
// `host::parse_processes`. The machine is the fake host of `fixture.rs` with its fake Runtime (not
// running) and fake clock: no device, no sleep; every root is a temporary folder with neutral
// files.

use super::fixture::{BuildSpec, C1, C2, FakeHost, code, live_root, run, word, write_json};
use super::host::RunningImage;
use crate::agent_channel::Answer as Answered;
use crate::rescue::{self, Context};
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Map, Value, json};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The initiator the test runs the module as: a Lab process the UI started.
const WORD: Initiator = Initiator::LabRescue;
/// The file name of the Lab's MCP server.
const SERVER: &str = "actinglab-mcp.exe";

fn assert_done(answer: &super::Answer, operation: &str) {
    assert_eq!(code(answer), "install_command_done", "{answer:?}");
    assert_eq!(
        answer.outcome.value("operation").and_then(Value::as_str),
        Some(operation),
        "{answer:?}"
    );
}

/// The server's bytes in the neutral build `commit`.
fn server_bytes(commit: &str) -> Vec<u8> {
    format!("neutral mcp server {commit}").into_bytes()
}

/// A neutral build of `commit` whose `tools\` also holds `actinglab.exe` and whose `tools\` (or,
/// with `in_runtime`, `runtime\`) holds the server, each with its commit's bytes.
fn with_server(commit: &str, in_runtime: bool) -> BuildSpec {
    let mut build = BuildSpec::new(commit);
    build.tools.files.push((
        "actinglab.exe".to_owned(),
        format!("neutral lab {commit}").into_bytes(),
    ));
    let server = (SERVER.to_owned(), server_bytes(commit));
    if in_runtime {
        build.runtime.files.push(server);
    } else {
        build.tools.files.push(server);
    }
    build
}

/// A root whose live build is C1 (adopted), with the release of C2 staged as a kept build (its
/// release-facts file beside it, as the download leaves it).
fn prepared(base: &Path, name: &str, host: &FakeHost, in_runtime: bool) -> PathBuf {
    let root = live_root(base, name, &with_server(C1, in_runtime));
    assert_done(
        &run(host, &["adopt", "--root", word(&root)]),
        "install_adopt",
    );
    let release = base.join(format!("{name}-release"));
    let target = with_server(C2, in_runtime);
    target.write_release(&release);
    let facts = release.join("release-facts.json");
    write_json(&facts, &target.facts(&release));
    assert_done(
        &run(
            host,
            &[
                "release",
                "stage",
                "--root",
                word(&root),
                "--dir",
                word(&release),
                "--facts",
                word(&facts),
            ],
        ),
        "install_release_stage",
    );
    root
}

/// A process the probe reports: its image relative to the root (`/` separators), its pid, whether
/// its command line holds `mcp-serve`, and its parent's pid.
type Probed<'a> = (&'a str, u32, bool, u32);

/// The running images of `rows` under `root`, read from the probe's rows as the installer reads
/// them (`host::parse_processes`, where an image serves MCP by `mcp-serve` in its command line or
/// by the server's image name).
fn probed(root: &Path, rows: &[Probed<'_>]) -> Vec<RunningImage> {
    let canonical = fs::canonicalize(root).expect("the canonical root");
    let plain = super::files::plain(&canonical);
    let rows = rows
        .iter()
        .map(|(relative, pid, mcp, parent)| {
            json!({
                "pid": pid,
                "path": format!("{plain}\\{}", relative.replace('/', "\\")),
                "mcp": mcp,
                "parent": parent,
            })
        })
        .collect::<Vec<_>>();
    super::host::parse_processes(&Value::Array(rows).to_string(), &canonical)
        .expect("the probe's rows")
}

/// The name of the one file of `dir` an update kept for `name` (`<name>.old-<ms>`).
fn kept_name(dir: &Path, name: &str) -> String {
    let prefix = format!("{name}.old-");
    let kept = fs::read_dir(dir)
        .expect("the folder")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|found| found.starts_with(prefix.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(kept.len(), 1, "one kept {name}: {kept:?}");
    kept[0].clone()
}

/// The rescue row `name` with `params` on `root`, as [`WORD`]; its one line and exit code.
fn rescue_line(host: &FakeHost, root: &Path, name: &str, params: Value) -> (Value, u8) {
    let config = root.join("actingd.config.json");
    let state_root = actingcommand_lab_ops::locate::configured_state_root(&config)
        .expect("the configured state root");
    let location = rescue::location_of(root, &config, &state_root);
    let context = Context {
        host,
        location: &location,
        initiator: WORD,
    };
    let params = match params {
        Value::Object(params) => params,
        _ => Map::new(),
    };
    match rescue::answer_with(&context, name, &params) {
        Answered::Line(exit) => (exit.line.expect("an encoded line"), exit.code),
        other => panic!("{name}: a line, not {other:?}"),
    }
}

/// The step `name` of a composite's line.
fn step<'a>(line: &'a Value, name: &str) -> &'a Value {
    line["steps"]
        .as_array()
        .and_then(|steps| {
            steps
                .iter()
                .find(|found| found["step"].as_str() == Some(name))
        })
        .unwrap_or_else(|| panic!("no step {name}: {line}"))
}

/// The pids of a list of running images.
fn pids(images: &Value) -> Vec<u64> {
    images
        .as_array()
        .map(|listed| {
            listed
                .iter()
                .filter_map(|listed_image| listed_image["pid"].as_u64())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

/// Whether `line` carries, as its top or as a link at any depth, an outcome `wanted` with every
/// one of `values`.
fn carries(line: &Value, wanted: &str, values: &[(&str, Value)]) -> bool {
    match line {
        Value::Object(members) => {
            (members.get("code").and_then(Value::as_str) == Some(wanted)
                && values.iter().all(|(key, value)| {
                    members.get("values").and_then(|found| found.get(*key)) == Some(value)
                }))
                || members.values().any(|inner| carries(inner, wanted, values))
        }
        Value::Array(items) => items.iter().any(|inner| carries(inner, wanted, values)),
        _ => false,
    }
}

// The register's `deploy_not_blocked_by_mcp`: a running `actinglab-mcp.exe` never blocks a deploy
// that replaces its file, in `tools\` or `runtime\`. LAB-DECOUPLE (adapted): nor does a running
// `actinglab.exe` beside it, which the plan lists apart from the server.
#[test]
fn deploy_not_blocked_by_mcp() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "tools-server", &host, false);
    let tools = root.join("tools");
    // A client's server (5201) and another actinglab (5202: a recording, say) run the live files
    // of `tools\`, which C2 replaces.
    *host.processes.borrow_mut() = probed(
        &root,
        &[
            ("tools/actinglab-mcp.exe", 5201, false, 1),
            ("tools/actinglab.exe", 5202, false, 1),
        ],
    );

    // Both are renamed aside and neither blocks: the server among the MCP servers, the other
    // actinglab apart from them.
    let (planned, exit) = rescue_line(&host, &root, "deploy", json!({"target": C2, "plan": true}));
    assert_eq!(exit, 0, "{planned}");
    let plan = &step(&planned, "plan")["result"];
    assert_eq!(pids(&plan["running"]["renamed"]), [5201], "{planned}");
    assert_eq!(pids(&plan["running"]["renamed_lab"]), [5202], "{planned}");
    assert!(pids(&plan["running"]["blocked"]).is_empty(), "{planned}");

    // With only the server running, holding its file open, the deploy is planned and applied.
    host.processes
        .borrow_mut()
        .retain(|running| running.pid == 5201);
    let mut open = File::open(tools.join(SERVER)).expect("an open image");
    let (planned, exit) = rescue_line(&host, &root, "deploy", json!({"target": C2, "plan": true}));
    assert_eq!(exit, 0, "{planned}");
    let plan = &step(&planned, "plan")["result"];
    assert_eq!(pids(&plan["running"]["renamed"]), [5201], "{planned}");
    assert!(pids(&plan["running"]["blocked"]).is_empty(), "{planned}");

    let (deployed, exit) = rescue_line(&host, &root, "deploy", json!({"target": C2}));
    assert_eq!(exit, 0, "{deployed}");
    assert_eq!(
        deployed["outcome"]["code"],
        json!("install_command_done"),
        "{deployed}"
    );
    // What the apply reports about the process still on the old build.
    let apply = step(&deployed, "apply");
    assert_eq!(
        pids(&apply["result"]["running_renamed"]),
        [5201],
        "{deployed}"
    );
    assert!(
        carries(
            &apply["outcome"],
            "install_caveat_noted",
            &[
                ("install_caveat", json!("mcp_clients_on_previous_build")),
                ("count", json!(1)),
            ],
        ),
        "{deployed}"
    );
    // The new build's server is in place, the old one kept beside it and still read by the
    // process that holds it.
    assert_eq!(
        fs::read(tools.join(SERVER)).expect("the new server"),
        server_bytes(C2)
    );
    let kept_server = kept_name(&tools, SERVER);
    assert_eq!(
        fs::read(tools.join(&kept_server)).expect("the kept old server"),
        server_bytes(C1)
    );
    let mut read = Vec::new();
    open.read_to_end(&mut read).expect("read the open image");
    assert_eq!(read, server_bytes(C1));
    drop(open);

    // The status lists the server still running on the replaced file among the MCP servers on
    // old images, as it lists today's `actingctl.exe mcp-serve` on its replaced file; a program
    // that serves no MCP on its replaced file is not listed. The probe names each running image
    // by the file it runs, now the kept one.
    let old_server = format!("tools/{kept_server}");
    let old_control = format!(
        "runtime/{}",
        kept_name(&root.join("runtime"), "actingctl.exe")
    );
    let old_ledger = format!("tools/{}", kept_name(&tools, "actingledger.exe"));
    *host.processes.borrow_mut() = probed(
        &root,
        &[
            (old_server.as_str(), 5201, false, 1),
            (old_control.as_str(), 7701, true, 1),
            (old_ledger.as_str(), 5401, false, 1),
        ],
    );
    let (status, exit) = rescue_line(&host, &root, "op status", json!({}));
    assert_eq!(exit, 0, "{status}");
    assert_eq!(
        pids(&status["mcp_servers_on_old_images"]),
        [5201, 7701],
        "{status}"
    );
    // LAB-DECOUPLE fix 1: the Lab's programs still on a replaced file are listed apart from them.
    assert_eq!(pids(&status["lab_on_old_images"]), [5401], "{status}");
    host.processes.borrow_mut().clear();

    // Should a build carry the server in `runtime\`, it is treated the same there.
    let root = prepared(temp.path(), "runtime-server", &host, true);
    *host.processes.borrow_mut() = probed(&root, &[("runtime/actinglab-mcp.exe", 5301, false, 1)]);
    let (deployed, exit) = rescue_line(&host, &root, "deploy", json!({"target": C2}));
    assert_eq!(exit, 0, "{deployed}");
    assert_eq!(
        pids(&step(&deployed, "plan")["result"]["running"]["renamed"]),
        [5301],
        "{deployed}"
    );
    assert_eq!(
        pids(&step(&deployed, "apply")["result"]["running_renamed"]),
        [5301],
        "{deployed}"
    );
    assert_eq!(
        fs::read(root.join("runtime").join(SERVER)).expect("the new server"),
        server_bytes(C2)
    );
    host.processes.borrow_mut().clear();
}

// LAB-DECOUPLE (0.12.190; the coordinator's ruling 3 of 2026-12-26): another `actinglab.exe` and an
// `actingledger.exe` run from the live `tools\` beside the program that deploys. The deploy is
// planned and applied with neither ended: the plan lists both under `running.renamed_lab`, the
// deploying program under `running.renamed_own` alone, no MCP client to reconnect; each old file is
// renamed aside and still read by the process that holds it. While they run on, two more deploys go
// through, and the second one's `prune`, which removes the first deploy's other files, leaves
// theirs, noted `prune_item_held`.
#[test]
fn deploy_not_blocked_by_a_running_lab_program_or_ledger_reader() {
    const PROGRAMS: [&str; 2] = ["actinglab.exe", "actingledger.exe"];
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "lab-programs", &host, false);
    let tools = root.join("tools");
    host.own_pid.set(Some(5500));
    *host.processes.borrow_mut() = probed(
        &root,
        &[
            ("tools/actinglab.exe", 5500, false, 1),
            ("tools/actinglab.exe", 5501, false, 1),
            ("tools/actingledger.exe", 5502, false, 1),
        ],
    );
    let before = PROGRAMS.map(|name| fs::read(tools.join(name)).expect("the live file"));
    let mut open = PROGRAMS.map(|name| File::open(tools.join(name)).expect("an open image"));

    let (deployed, exit) = rescue_line(&host, &root, "deploy", json!({"target": C2}));
    assert_eq!(exit, 0, "{deployed}");
    let plan = &step(&deployed, "plan")["result"];
    let running = &plan["running"];
    assert_eq!(pids(&running["renamed_own"]), [5500], "{deployed}");
    assert_eq!(pids(&running["renamed_lab"]), [5501, 5502], "{deployed}");
    assert_eq!(running["renamed"], json!([]), "{deployed}");
    assert_eq!(running["blocked"], json!([]), "{deployed}");
    assert_eq!(
        plan["notice"]["mcp_clients_reconnect"],
        json!(false),
        "{deployed}"
    );
    assert_eq!(
        step(&deployed, "apply")["result"]["running_renamed"],
        json!([]),
        "{deployed}"
    );
    let kept = PROGRAMS.map(|name| kept_name(&tools, name));
    for ((name, kept), old) in PROGRAMS.iter().zip(&kept).zip(&before) {
        assert_eq!(
            fs::read(tools.join(kept)).expect("the kept old file"),
            *old,
            "{name}"
        );
        assert_ne!(
            fs::read(tools.join(name)).expect("the new file"),
            *old,
            "{name}"
        );
    }
    // A file of the first deploy no process holds.
    let kept_server = kept_name(&tools, SERVER);

    // Both run on, named by the probe by the files they run, now the kept ones; the program that
    // deployed has ended. They are no longer images a deploy replaces.
    host.own_pid.set(None);
    let kept_paths = kept.clone().map(|name| format!("tools/{name}"));
    *host.processes.borrow_mut() = probed(
        &root,
        &[
            (kept_paths[0].as_str(), 5501, false, 1),
            (kept_paths[1].as_str(), 5502, false, 1),
        ],
    );
    let again = |target: &str| {
        let (deployed, exit) = rescue_line(&host, &root, "deploy", json!({"target": target}));
        assert_eq!(exit, 0, "{deployed}");
        let running = &step(&deployed, "plan")["result"]["running"];
        assert!(running.get("renamed_lab").is_none(), "{deployed}");
        assert_eq!(running["blocked"], json!([]), "{deployed}");
        deployed
    };
    again(C1);
    let deployed = again(C2);
    assert!(
        !tools.join(&kept_server).exists(),
        "the first deploy's files are pruned: {deployed}"
    );
    assert!(
        carries(
            &step(&deployed, "apply")["outcome"],
            "install_caveat_noted",
            &[("install_caveat", json!("prune_item_held"))],
        ),
        "{deployed}"
    );
    for ((kept, open), old) in kept.iter().zip(&mut open).zip(&before) {
        assert!(tools.join(kept).is_file(), "{kept}: {deployed}");
        let mut read = Vec::new();
        open.read_to_end(&mut read).expect("read the open image");
        assert_eq!(read, *old, "{kept}");
    }
    host.processes.borrow_mut().clear();
}

/// The image of the second MCP entry's program, in its generation's folder.
const ENTRY_G2: &str = "mcp-entry/g2/actingcommand-mcp-entry-g2.exe";

/// The plan notice's `mcp_clients_reconnect` of a deploy to C2 on `root` while `rows` run.
fn reconnect(host: &FakeHost, root: &Path, rows: &[Probed<'_>]) -> Value {
    *host.processes.borrow_mut() = probed(root, rows);
    let (planned, exit) = rescue_line(host, root, "deploy", json!({"target": C2, "plan": true}));
    assert_eq!(exit, 0, "{planned}");
    step(&planned, "plan")["result"]["notice"]["mcp_clients_reconnect"].clone()
}

// The coordinator's ruling of 2026-11-12 on board #434 (LAB-5G6's second commit): the plan's
// notice counts a renamed `actinglab-mcp.exe` by the rule it counts today's `actingctl.exe
// mcp-serve` by. One started by the second entry is switched by that entry and asks no client to
// reconnect, as one started by the first entry; one started without an entry asks its client to
// reconnect, as today's started without one does. Workflow #434 LAB-7 (adapted): actingctl.exe
// and the first entry are deleted, so the server is held to the rule's two answers themselves: no
// reconnect for the second entry's child, a reconnect for a server a client started itself.
#[test]
fn deploy_notice_counts_the_mcp_server_as_todays() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "notice", &host, false);
    let server = "tools/actinglab-mcp.exe";

    // Started by an entry.
    let new = reconnect(
        &host,
        &root,
        &[(ENTRY_G2, 60, false, 1), (server, 81, false, 60)],
    );
    assert_eq!(new, json!(false), "a server the second entry started");

    // Started without an entry.
    let new = reconnect(
        &host,
        &root,
        &[(ENTRY_G2, 60, false, 1), (server, 82, false, 99)],
    );
    assert_eq!(new, json!(true), "a server a client started itself");
    host.processes.borrow_mut().clear();
}

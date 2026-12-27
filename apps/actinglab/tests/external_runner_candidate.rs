// SPDX-License-Identifier: AGPL-3.0-only

//! External runners E3 (contracts/install-cli.md, "Changing one external runner"): which file
//! `--config` may name, as the rescue module finds it out where actinglab and the MCP server enter it
//! (`actingcommand_lab_rescue::rescue::answer_here`), from the place the program itself runs from. The
//! real binary runs as `tools\actinglab.exe` of a made-up single-location root in a temporary folder,
//! or outside any root. No Runtime runs: one that does is the owner lock of its state root, held by
//! the test. The row is `external-runner remove`, which takes no digest and would write at once.

#![cfg(windows)]

use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tempfile::TempDir;

/// The runner every configuration here registers.
const ENGINE: &str = "engine_a";

/// Writes `bytes` to `path`, its folders made first.
fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("the folder");
    fs::write(path, bytes).expect("the file");
}

/// The folder of a single-location root in `base`, without a configuration.
fn root_in(base: &Path) -> PathBuf {
    let root = base.join("root");
    write(&root.join("runtime").join("BUILD-MANIFEST.json"), b"{}");
    fs::create_dir_all(root.join("tools")).expect("the Tools member");
    root
}

/// A configuration of the state root `state` in `base` that registers [`ENGINE`].
fn configuration(base: &Path) -> Vec<u8> {
    json!({
        "state_root": base.join("state"),
        "instances": [],
        "external_runners": {
            ENGINE: {
                "program": base.join("program.exe"),
                "max_ms": 1_000,
                "device_access": "lent",
            },
        },
    })
    .to_string()
    .into_bytes()
}

/// The line of `actinglab --json external-runner remove engine_a --config <config>`, run at `program`
/// with the working folder `folder`.
fn removed(program: &Path, folder: &Path, config: &Path) -> Value {
    removal(program, folder, config, &[])
}

/// The line of the same with `--plan`, which writes nothing.
fn planned(program: &Path, folder: &Path, config: &Path) -> Value {
    removal(program, folder, config, &["--plan"])
}

fn removal(program: &Path, folder: &Path, config: &Path, more: &[&str]) -> Value {
    let output = Command::new(program)
        .env_remove("ACTINGCOMMAND_INITIATOR")
        .env_remove("ACTINGCOMMAND_DETAIL")
        .args(["--json", "external-runner", "remove", ENGINE, "--config"])
        .arg(config)
        .args(more)
        .current_dir(folder)
        .stdin(Stdio::null())
        .output()
        .expect("actinglab runs");
    let printed = String::from_utf8(output.stdout).expect("UTF-8");
    serde_json::from_str(printed.trim()).unwrap_or_else(|error| {
        panic!(
            "one JSON line ({error}): {printed}; stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

/// `line` refuses `--config` as no candidate.
#[track_caller]
fn assert_no_candidate(line: &Value) {
    let outcome = &line["outcome"];
    assert_eq!(outcome["code"], "actingctl_usage_invalid", "{line}");
    assert_eq!(outcome["values"]["argument"], "--config", "{line}");
    assert_eq!(outcome["values"]["argument_problem"], "unusable", "{line}");
}

/// `line` is done and the configuration `file` registers no runner any more.
#[track_caller]
fn assert_changed(line: &Value, file: &Path) {
    assert_eq!(line["outcome"]["code"], "install_command_done", "{line}");
    let changed = serde_json::from_slice::<Value>(&fs::read(file).expect("the configuration"))
        .expect("the configuration's JSON");
    assert_eq!(changed["external_runners"], json!({}), "{line}");
}

/// The owner lock of the state root the configurations of `base` name, held as a Runtime holds it until
/// the file is dropped.
fn owner_lock(base: &Path) -> fs::File {
    let state_root = base.join("state");
    fs::create_dir_all(&state_root).expect("the state root");
    let mut owner = fs::File::create(state_root.join("owner.lock")).expect("the owner journal");
    owner.write_all(b"{}\n").expect("write the owner journal");
    owner.lock().expect("hold the owner lock");
    owner
}

/// `line` refuses the file for the owner lock that is held.
#[track_caller]
fn assert_lock_held(line: &Value) {
    let outcome = &line["outcome"];
    assert_eq!(outcome["code"], "install_command_refused", "{line}");
    assert_eq!(
        outcome["values"]["install_refusal"], "owner_lock_held",
        "{line}"
    );
}

// From a program inside a root. Before the root has a configuration there is none of its own, and a
// candidate is changed, as an installer changes one. Then the root's own file is refused however it is
// written: its path, another case, a relative path, a path through a junction. Then it holds what the
// program cannot read to find its root (a byte order mark before the JSON): that file and any other are
// refused with that failure as the cause. The refused files are as they were each time.
#[test]
fn a_roots_own_configuration_is_no_candidate_nor_is_any_file_while_it_cannot_be_told() {
    let temp = TempDir::new().expect("tempdir");
    let base = temp.path();
    let root = root_in(base);
    let program = root.join("tools").join("actinglab.exe");
    fs::copy(env!("CARGO_BIN_EXE_actinglab"), &program).expect("actinglab placed in the root");
    let bytes = configuration(base);
    let candidate = base.join("candidate.json");
    write(&candidate, &bytes);
    assert_changed(&removed(&program, base, &candidate), &candidate);

    let own = root.join("actingd.config.json");
    write(&own, &bytes);
    let linked = base.join("linked");
    let made = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&linked)
        .arg(&root)
        .output()
        .expect("run mklink");
    assert!(made.status.success(), "make the junction");
    for spelled in [
        own.clone(),
        PathBuf::from(own.to_string_lossy().to_uppercase()),
        PathBuf::from("actingd.config.json"),
        linked.join("actingd.config.json"),
    ] {
        assert_no_candidate(&removed(&program, &root, &spelled));
        assert_eq!(
            fs::read(&own).expect("the file"),
            bytes,
            "{}",
            spelled.display()
        );
    }
    // Another file is a candidate, with the root's own readable.
    write(&candidate, &bytes);
    assert_changed(&removed(&program, base, &candidate), &candidate);

    let marked = [b"\xEF\xBB\xBF".as_slice(), bytes.as_slice()].concat();
    write(&own, &marked);
    write(&candidate, &bytes);
    for (file, holds) in [(&own, &marked), (&candidate, &bytes)] {
        let line = removed(&program, base, file);
        assert_no_candidate(&line);
        assert_eq!(
            line["outcome"]["causes"][0]["code"], "install_state_root_unresolved",
            "{line}"
        );
        assert_eq!(&fs::read(file).expect("the file"), holds, "{line}");
    }
}

// From a program outside any root, whose own configuration there is none of: the configuration of a
// root is refused while the owner lock of the state root it names is held, as a Runtime holds it, the
// file as it was; the same content outside the root is a candidate meanwhile, and the root's file is
// one once nothing holds the lock.
#[test]
fn a_file_beside_a_runtime_that_runs_is_no_candidate_from_outside_its_root_either() {
    let temp = TempDir::new().expect("tempdir");
    let base = temp.path();
    let program = Path::new(env!("CARGO_BIN_EXE_actinglab"));
    let config = root_in(base).join("actingd.config.json");
    let candidate = base.join("candidate.json");
    let bytes = configuration(base);
    write(&config, &bytes);
    write(&candidate, &bytes);
    let owner = owner_lock(base);

    let line = removed(program, base, &config);
    assert_lock_held(&line);
    assert_eq!(fs::read(&config).expect("the file"), bytes, "{line}");
    assert_changed(&removed(program, base, &candidate), &candidate);

    drop(owner);
    assert_changed(&removed(program, base, &config), &config);
}

// Since 0.12.195, while the owner lock of the state root is held, from a program of the root and from
// one outside any. A copy in the root's folder, beside the configuration its Runtime uses, is a
// candidate: planned, with nothing written, and then changed, the root's own file as it was. Once the
// root's own file has another name, the root no longer says which file its Runtime uses: the renamed one
// is refused, planned or not, as it was.
#[test]
fn a_copy_beside_the_file_a_runtime_runs_on_is_a_candidate_and_one_that_may_be_that_file_is_none() {
    let temp = TempDir::new().expect("tempdir");
    let base = temp.path();
    let root = root_in(base);
    let outside = PathBuf::from(env!("CARGO_BIN_EXE_actinglab"));
    let placed = root.join("tools").join("actinglab.exe");
    fs::copy(&outside, &placed).expect("actinglab placed in the root");
    let own = root.join("actingd.config.json");
    let copy = root.join("candidate.json");
    let renamed = root.join("renamed.json");
    let bytes = configuration(base);
    write(&own, &bytes);
    let _owner = owner_lock(base);

    for program in [&placed, &outside] {
        write(&copy, &bytes);
        let plan = planned(program, base, &copy);
        assert_eq!(plan["outcome"]["code"], "install_command_done", "{plan}");
        assert_eq!(fs::read(&copy).expect("the copy"), bytes, "{plan}");
        assert_changed(&removed(program, base, &copy), &copy);
        assert_eq!(fs::read(&own).expect("the root's own"), bytes);
    }

    fs::rename(&own, &renamed).expect("give the file in use another name");
    for program in [&placed, &outside] {
        for line in [
            planned(program, base, &renamed),
            removed(program, base, &renamed),
        ] {
            assert_lock_held(&line);
            assert_eq!(fs::read(&renamed).expect("the file"), bytes, "{line}");
        }
    }
}

// SPDX-License-Identifier: AGPL-3.0-only

// External runners L3 (contracts/install-cli.md, "The hosts placed in the root"; contracts/
// external-runner-declaration.md, "The attachment of a host"): the rescue rows `external-runner host
// place` and `external-runner host list`, and what `external-runner inspect` and `add` make of a placed
// host, on `gate_external_e3`'s bench: a root of two applications, one on an emulator and one on a phone,
// the engine in a folder of its own, no host beside it. An attachment (`host`) is what the packing side
// makes: the declaration, what the host says of itself, its program, the folder it is made of, its jobs,
// the notices and a page to read. Nothing is fetched, started or waited for.
// - p1: a version is placed whole while a Runtime runs, which is asked nothing: its folder has the
//   attachment's files and no other, each byte as it was packed, the journal its three steps done and every
//   digest; the configuration is as it was, nothing is left beside, and `op status` shows the operation.
//   `--plan` before it says where and what and writes nothing.
// - p2: a version that is there is refused, the same attachment, another one of that version and an empty
//   folder of that name alike, and nothing of what is there changes; the refusal says whether what is there
//   is the attachment, and else which files are missing, others or too many.
// - p3: a second version stands beside the first; the runner registered from the first runs as before, its
//   entry untouched, until it is updated; `inspect` takes the newest; the list says which runner uses which.
// - p4: an attachment as an ordinary tool packs it, its folders with entries of their own and its files
//   compressed, is placed byte for byte, a zip the declaration names among them.
// - r1: an entry that leads out of the folder, is absolute, has a drive, a backslash, a device's name or an
//   ending no file has, a link, two entries of one place and a folder written in two ways are refused by
//   name.
// - r2: a zip that is none, one with a changed byte, one the sums list otherwise or not at all, and one of
//   too many files.
// - r3: a file that runs and that the declaration does not name, by its ending or by its first bytes (a zip
//   is one), taken out by `exclude` too; a file every attachment has or the declaration names that is not
//   there.
// - r4: a declaration that is none of a host, one that does not read, and a version that is no name.
// - r5: more bytes than an attachment may have: as the zip says them, and as a file unpacks to them.
//   Every one of r1 to r5 leaves the root byte for byte as it was, with no folder of its own.
// - f1: an unpacking that fails half way leaves no version's folder and names what it left; the watchdog
//   does not stand aside for it, another operation does; `undo` sets it aside, named and listed.
// - f2: the same goes on with `op resume` once the cause is gone.
// - f3: a placement that stopped after any of its steps is finished by `op resume` without the attachment.
// - f4: a file that is gone from what was unpacked, as a virus scanner takes one, is `written_differs`: the
//   folder set aside and named, the operation ended, and the same attachment placed the next time.
// - f5: a rename that was made and not recorded before the run ended is found made by `op resume`.
// - u1: `undo` moves the version off the shelf, but not while a runner uses it.
// - v1: a list with `--verify` names what each version lost, has changed and has too many since it was
//   placed, one that lost its declaration too, and says which no operation placed; without it no file is
//   read, and either way nothing is written.
// - s1: a placed host goes before one beside the program, of its kind or of another: `inspect` and `add`
//   take the placed one and name those not asked; for a candidate configuration too; the one the caller
//   names goes before both.
// - s2: one beside the program is taken only where its kind is not placed, not even where the placed one
//   does not know the program; two placed kinds that know one program are not guessed between.
// - o1: the versions of a kind are told apart by their numbers, and what is no version is listed beside.

use super::files;
use super::fixture::{sha256_hex, tree, write_json};
use super::gate_external_e3::{
    ADD, APPLIES, Bench, EMULATOR, ENGINE, PHONE, UPDATE, at, journalled, top, written,
};
use super::runner_declaration::{MAX_FILES, SCHEMA, SCHEMA_SECOND};
use super::runner_host::{Contents, LIST_ROW, NOTICES_FILE, PLACE_ROW};
use super::runner_inspect::{DECLARATION_FILE, HOSTS_FOLDER, ROW as INSPECT};
use actingcommand_runtime_config::ExternalRunners;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use zip::CompressionMethod;

/// What the host says of itself, and the program a runner starts.
const ABOUT: &str = "runner-about.json";
const PROGRAM: &str = "runner.exe";
const LIBRARY: &str = "_internal/base.dll";
/// A clock no operation of the bench reached yet, so that a placement's own milliseconds are known.
const LATER: u64 = 1_900_000_000_000;

/// The files of an attachment, by their names in the zip, in its order.
type Entries = Vec<(String, Vec<u8>)>;

/// The declaration of the bench's host.
fn declaration() -> Value {
    json!({
        "schema_version": SCHEMA_SECOND,
        "id": ENGINE,
        "label": "Neutral engine",
        "home": "engine",
        "detect": ["lib/One.bin", "about.json"],
        "adb_server": "It has no such switch.",
        "folders": {"host": {"from": "declaration"}},
        "program": "host:runner.exe",
        "files": ["host:_internal/**/*", "host:jobs/*.json", "host:runner-about.json"],
        "args": ["--engine={dir:engine}"],
        "max_ms": 900_000,
        "device_access": "lent",
        "describe": {"file": "host:runner-about.json", "name": "/name", "version": "/version"},
    })
}

fn json_bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec_pretty(value).expect("JSON")
}

/// The attachment of the host's version `version`, declared by `declaration`.
fn declared(version: &str, declaration: &Value) -> Entries {
    let about = json!({"name": "Neutral host", "version": version});
    [
        (DECLARATION_FILE, json_bytes(declaration)),
        (ABOUT, json_bytes(&about)),
        (PROGRAM, format!("a host, version {version}").into_bytes()),
        (LIBRARY, b"MZ a library".to_vec()),
        ("_internal/lib/deep.pyd", b"MZ a deeper one".to_vec()),
        ("_internal/data.bin", b"its data".to_vec()),
        ("jobs/one.json", b"{}".to_vec()),
        (NOTICES_FILE, b"what it is made of".to_vec()),
        ("README.txt", b"a page to read".to_vec()),
    ]
    .into_iter()
    .map(|(name, bytes)| (name.to_owned(), bytes))
    .collect()
}

/// The attachment of the host's version `version`.
fn host(version: &str) -> Entries {
    declared(version, &declaration())
}

/// `entries` and one more file.
fn with(mut entries: Entries, name: &str, bytes: &[u8]) -> Entries {
    entries.push((name.to_owned(), bytes.to_vec()));
    entries
}

/// `entries` without the file `name`.
fn without(mut entries: Entries, name: &str) -> Entries {
    entries.retain(|(entry, _)| entry != name);
    entries
}

/// A zip of `entries`, each stored as it is; its path below the bench.
fn zipped(bench: &Bench, entries: &Entries) -> PathBuf {
    packed(bench, &[], entries, CompressionMethod::Stored)
}

/// A zip of an entry for each of `folders` and of `entries`, each file packed by `method`; its path below
/// the bench.
fn packed(
    bench: &Bench,
    folders: &[&str],
    entries: &Entries,
    method: CompressionMethod,
) -> PathBuf {
    let path = bench.temp.path().join("host.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&path).expect("create a zip"));
    let options = zip::write::FileOptions::default().compression_method(method);
    for folder in folders {
        writer
            .add_directory(*folder, options)
            .expect("a folder's entry");
    }
    for (name, bytes) in entries {
        writer
            .start_file(name.as_str(), options)
            .expect("start a zip entry");
        writer.write_all(bytes).expect("write a zip entry");
    }
    writer.finish().expect("finish a zip");
    path
}

/// A file that lists `zip` as it is now; its path.
fn listed(zip: &Path) -> PathBuf {
    let name = zip.file_name().expect("a name").to_string_lossy();
    let sums = zip.with_file_name("SHA256SUMS");
    let digest = sha256_hex(&fs::read(zip).expect("the zip"));
    fs::write(&sums, format!("{digest}  {name}\n")).expect("the sums");
    sums
}

/// The bytes of the file at `path` changed by `change`.
fn patched(path: &Path, change: impl FnOnce(&mut Vec<u8>)) {
    let mut bytes = fs::read(path).expect("the file");
    change(&mut bytes);
    fs::write(path, bytes).expect("write the file");
}

/// Where `needle` first is in `bytes`.
fn found(bytes: &[u8], needle: &[u8]) -> usize {
    bytes
        .windows(needle.len())
        .position(|window| window == needle)
        .expect("it is there")
}

/// Where the entry `name` begins in the directory of the zip whose bytes are `bytes`.
fn in_directory(bytes: &[u8], name: &str) -> usize {
    (0..bytes.len())
        .find(|at| {
            bytes[*at..].starts_with(b"PK\x01\x02")
                && bytes[*at + 46..].starts_with(name.as_bytes())
        })
        .expect("the entry in the zip's directory")
}

/// `external-runner host place` of the zip at `zip`, listed by the file at `sums`, with `more`.
fn placing(bench: &Bench, zip: &Path, sums: &Path, more: Value) -> (Value, u8) {
    let mut params = json!({"zip": zip, "sums": sums});
    for (name, value) in more.as_object().expect("an object") {
        params[name.as_str()] = value.clone();
    }
    bench.row(PLACE_ROW, params)
}

/// The same of an attachment of `entries`, as it is packed.
fn place(bench: &Bench, entries: &Entries) -> (Value, u8) {
    let zip = zipped(bench, entries);
    placing(bench, &zip, &listed(&zip), json!({}))
}

/// The version `version` placed.
fn placed(bench: &Bench, version: &str) -> Value {
    let (line, exit) = place(bench, &host(version));
    assert_eq!(exit, 0, "{line}");
    line
}

/// The root's folder of placed hosts, and the one a host is in when it is not placed.
fn shelf(bench: &Bench) -> PathBuf {
    bench.root.join(HOSTS_FOLDER)
}

fn aside(bench: &Bench) -> PathBuf {
    bench.root.join("install").join(HOSTS_FOLDER)
}

/// The folder of the version `version`, relative to the root.
fn version_folder(version: &str) -> String {
    format!("{HOSTS_FOLDER}/{ENGINE}/{version}")
}

/// What a placement that began at [`LATER`] unpacks the version `version` into.
fn part(bench: &Bench, version: &str) -> PathBuf {
    aside(bench).join(format!("{ENGINE}-{version}.new-{LATER}.part"))
}

/// The files of `entries` by their names, as [`tree`] reads a folder.
fn files_of(entries: &Entries) -> BTreeMap<String, Vec<u8>> {
    entries.iter().cloned().collect()
}

/// The version `version` is placed as it was packed, and nothing is under way.
fn assert_whole(bench: &Bench, version: &str) {
    let folder = files::join_relative(&bench.root, &version_folder(version));
    assert_eq!(tree(&folder), files_of(&host(version)), "{version}");
    assert!(!bench.unfinished(), "{version}");
}

/// `line` refuses the attachment for `problem`.
fn assert_problem(line: &Value, problem: &str) {
    assert_eq!(
        top(line, "install_refusal"),
        "runner_host_attachment_invalid",
        "{line}"
    );
    assert_eq!(top(line, "runner_host_problem"), problem, "{line}");
}

/// The refusal of the zip at `zip`, listed by `sums`: the root is byte for byte as it was, with no folder
/// of a host in it and no operation.
fn refused_from(bench: &Bench, zip: &Path, sums: &Path) -> Value {
    let before = tree(&bench.root);
    let (line, exit) = placing(bench, zip, sums, json!({}));
    assert_eq!(exit, 1, "{line}");
    assert_eq!(tree(&bench.root), before, "nothing is written: {line}");
    assert!(!shelf(bench).exists(), "{line}");
    assert!(!aside(bench).exists(), "{line}");
    line
}

/// The same of an attachment of `entries`.
fn refused(bench: &Bench, entries: &Entries) -> Value {
    let zip = zipped(bench, entries);
    refused_from(bench, &zip, &listed(&zip))
}

/// `external-runner inspect` of the folder `home` below the bench's programs, with `more`.
fn inspected(bench: &Bench, home: &str, more: Value) -> (Value, u8) {
    let mut params = json!({"home": bench.programs.join(home)});
    for (name, value) in more.as_object().expect("an object") {
        params[name.as_str()] = value.clone();
    }
    bench.row(INSPECT, params)
}

/// The rows of the versions in the list, by version: the runners that use each.
fn used(bench: &Bench) -> Vec<(String, Value)> {
    let (line, exit) = bench.row(LIST_ROW, json!({}));
    assert_eq!(exit, 0, "{line}");
    let hosts = line["hosts"].as_array().expect("the hosts");
    hosts
        .iter()
        .flat_map(|host| host["versions"].as_array().expect("the versions"))
        .map(|row| {
            let version = row["version"].as_str().expect("a version").to_owned();
            (version, row["used_by"].clone())
        })
        .collect()
}

/// The words of an `external-runner add` of the bench's engine by its folder alone.
fn engine(bench: &Bench) -> Value {
    json!({"instance": EMULATOR, "home": bench.programs.join("engine")})
}

#[test]
fn external_l3_p1_a_version_is_placed_whole_while_a_runtime_runs() {
    let bench = Bench::running(APPLIES, None);
    let entries = host("1.0.0");
    let zip = zipped(&bench, &entries);
    let sums = listed(&zip);
    let (config, before) = (bench.bytes(), tree(&bench.root));
    bench.asked();

    let (plan, exit) = placing(&bench, &zip, &sums, json!({"plan": true}));
    assert_eq!(exit, 0, "{plan}");
    assert_eq!(tree(&bench.root), before, "a plan writes nothing");
    assert!(!shelf(&bench).exists(), "{plan}");
    assert_eq!(top(&plan, "installation_changed"), false, "{plan}");
    let contents = plan["contents"].as_array().expect("what is in it");
    assert_eq!(contents.len(), entries.len(), "{plan}");

    let (done, exit) = placing(&bench, &zip, &sums, json!({}));
    assert_eq!(exit, 0, "{done}");
    assert_whole(&bench, "1.0.0");
    let folder = at(&bench.root, &version_folder("1.0.0"));
    for (member, value) in [
        ("kind", json!(ENGINE)),
        ("label", json!("Neutral engine")),
        ("name", json!("Neutral host")),
        ("version", json!("1.0.0")),
        ("folder", json!(folder)),
        (
            "declaration",
            json!(format!("{folder}\\{DECLARATION_FILE}")),
        ),
        ("program", json!(format!("{folder}\\{PROGRAM}"))),
        ("files", json!(entries.len())),
        ("unnamed", json!(["README.txt"])),
        ("beside", json!([])),
        ("newest", json!(true)),
    ] {
        assert_eq!(done[member], value, "{member}: {done}");
        assert_eq!(plan[member], value, "{member}, planned: {plan}");
    }
    assert_eq!(top(&done, "installation_changed"), true, "{done}");
    assert_eq!(bench.bytes(), config, "the configuration is as it was");
    assert!(tree(&aside(&bench)).is_empty(), "nothing is left beside");
    assert!(bench.asked().is_empty(), "no Runtime is asked anything");

    let journal = bench.journal();
    assert_eq!(journal["kind"], "runner_host_place", "{journal}");
    assert_eq!(
        journalled(&journal),
        [
            ("extract", "done"),
            ("verify_tree", "done"),
            ("place_host", "done")
        ]
    );
    for (name, bytes) in &entries {
        assert_eq!(
            journal["inputs"]["files"][name],
            sha256_hex(bytes),
            "{name}"
        );
    }
    let id = bench.operation();
    assert_eq!(done["next"], json!({"undo": ["undo", id]}), "{done}");
    let (status, exit) = bench.row("op status", json!({"op": id}));
    assert_eq!(exit, 0, "{status}");
    assert_eq!(status["journal"]["operation_id"], json!(id), "{status}");
    assert_eq!(
        status["last_operations"][0]["kind"], "runner_host_place",
        "{status}"
    );
}

#[test]
fn external_l3_p2_a_version_that_is_there_is_never_replaced() {
    let bench = Bench::stopped(APPLIES, None);
    placed(&bench, "1.0.0");
    let mut other = host("1.0.0");
    other[2].1 = b"another host that says the same version".to_vec();
    let same = json!({"whole": true, "files": [], "extra": []});
    let changed = json!({
        "whole": false, "files": [{"file": PROGRAM, "state": "sha256_mismatch"}], "extra": [],
    });
    for (entries, compared) in [(host("1.0.0"), same), (other, changed)] {
        let before = tree(&bench.root);
        let (line, exit) = place(&bench, &entries);
        assert_eq!(exit, 1, "{line}");
        assert_eq!(
            top(&line, "install_refusal"),
            "runner_host_version_exists",
            "{line}"
        );
        let folder = at(&bench.root, &version_folder("1.0.0"));
        assert_eq!(top(&line, "path"), folder.as_str(), "{line}");
        assert_eq!(line["compared"], compared, "{line}");
        assert_eq!(tree(&bench.root), before, "nothing changes: {line}");
    }
    assert_whole(&bench, "1.0.0");

    // A file taken from it since, as a virus scanner takes one, and one that was not packed are named.
    let folder = files::join_relative(&bench.root, &version_folder("1.0.0"));
    fs::rename(
        files::join_relative(&folder, LIBRARY),
        folder.join("more.txt"),
    )
    .expect("take the file");
    let (line, exit) = place(&bench, &host("1.0.0"));
    assert_eq!(exit, 1, "{line}");
    let taken = json!({
        "whole": false, "files": [{"file": LIBRARY, "state": "missing"}], "extra": ["more.txt"],
    });
    assert_eq!(line["compared"], taken, "{line}");

    let empty = files::join_relative(&bench.root, &version_folder("2.0.0"));
    fs::create_dir_all(&empty).expect("a folder");
    let (line, exit) = place(&bench, &host("2.0.0"));
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top(&line, "install_refusal"),
        "runner_host_version_exists",
        "{line}"
    );
    assert_eq!(line["compared"]["whole"], false, "{line}");
    let missing = line["compared"]["files"].as_array().map(Vec::len);
    assert_eq!(missing, Some(host("2.0.0").len()), "{line}");
    assert!(tree(&empty).is_empty(), "it is not filled");
}

#[test]
fn external_l3_p3_a_registered_runner_keeps_its_version_until_it_is_updated() {
    let bench = Bench::running(APPLIES, None);
    placed(&bench, "1.9.0");
    let (added, exit) = bench.confirmed(ADD, &engine(&bench));
    assert_eq!(exit, 0, "{added}");
    assert_eq!(added["declaration"]["source"], "installed", "{added}");
    let entry = bench.section()[ENGINE].clone();
    let program = |version: &str| {
        json!(at(
            &bench.root,
            &format!("{}/{PROGRAM}", version_folder(version))
        ))
    };
    assert_eq!(entry["program"], program("1.9.0"), "{entry}");
    assert_eq!(entry["args"], json!(["--engine={home}"]), "{entry}");
    assert_eq!(added["describe"]["version"], "1.9.0", "{added}");

    let config = bench.bytes();
    let done = placed(&bench, "1.10.0");
    assert_eq!(done["beside"], json!(["1.9.0"]), "{done}");
    assert_eq!(done["newest"], true, "{done}");
    assert_eq!(bench.bytes(), config, "no registration changes");
    assert_whole(&bench, "1.9.0");
    assert_whole(&bench, "1.10.0");
    let runners = ExternalRunners::parse(&bench.section()).expect("a section a start reads");
    assert!(runners.recheck(ENGINE).is_ok(), "it runs as before");

    let one = json!([{"external_runner": ENGINE, "instance": EMULATOR}]);
    let rows = |newer: &Value, older: &Value| {
        [
            ("1.10.0".to_owned(), newer.clone()),
            ("1.9.0".to_owned(), older.clone()),
        ]
    };
    assert_eq!(used(&bench), rows(&json!([]), &one));
    let (line, exit) = inspected(&bench, "engine", json!({}));
    assert_eq!(exit, 0, "{line}");
    let newest = at(
        &bench.root,
        &format!("{}/{DECLARATION_FILE}", version_folder("1.10.0")),
    );
    assert_eq!(
        line["declaration"],
        json!({"path": newest, "source": "installed"}),
        "{line}"
    );
    let looked = line["declarations"].as_array().expect("the declarations");
    assert_eq!(looked.len(), 1, "the newest of the kind alone: {line}");

    // Its declaration given, the runner goes on with the new version.
    let update = json!({"runner": ENGINE, "declaration": newest});
    let (done, exit) = bench.confirmed(UPDATE, &update);
    assert_eq!(exit, 0, "{done}");
    assert_eq!(bench.section()[ENGINE]["program"], program("1.10.0"));
    assert_eq!(used(&bench), rows(&one, &json!([])));
}

#[test]
fn external_l3_p4_an_attachment_with_folder_entries_and_compressed_files_is_placed() {
    let bench = Bench::stopped(APPLIES, None);
    let mut library = b"PK\x03\x04".to_vec();
    library.resize(100_000, 7);
    let entries = with(host("1.0.0"), "_internal/base_library.zip", &library);
    let folders = ["_internal", "_internal/lib", "jobs"];
    let zip = packed(&bench, &folders, &entries, CompressionMethod::Deflated);
    let size = fs::metadata(&zip).expect("the zip").len();
    assert!(size < library.len() as u64, "it is compressed: {size}");
    let (line, exit) = placing(&bench, &zip, &listed(&zip), json!({}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["files"], entries.len(), "no folder counts: {line}");
    assert_eq!(line["unnamed"], json!(["README.txt"]), "{line}");
    let folder = files::join_relative(&bench.root, &version_folder("1.0.0"));
    assert_eq!(tree(&folder), files_of(&entries), "{line}");
}

#[test]
fn external_l3_r1_an_entry_that_is_no_file_of_the_folder_is_refused() {
    let bench = Bench::stopped(APPLIES, None);
    for name in [
        "../evil.txt",
        "jobs/../../evil.txt",
        "/evil.txt",
        "C:/evil.txt",
        "jobs\\evil.txt",
        "./evil.txt",
        "jobs//evil.txt",
        "jobs/nul.txt",
        "jobs/COM1",
        "conin$",
        "jobs/evil.",
        "jobs/evil ",
        "jobs/evil.txt:stream",
    ] {
        let line = refused(&bench, &with(host("1.0.0"), name, b"evil"));
        assert_problem(&line, "member_path");
    }
    for name in [
        "RUNNER.exe",
        "jobs",
        "jobs/one.json/more.json",
        // This system would make one folder of the two.
        "Jobs/two.json",
        "_internal/Lib/more.bin",
    ] {
        let line = refused(&bench, &with(host("1.0.0"), name, b"twice"));
        assert_problem(&line, "member_repeated");
    }

    // An entry made to be a link: what a zip made elsewhere says of its kind.
    let zip = zipped(&bench, &host("1.0.0"));
    patched(&zip, |bytes| {
        let entry = in_directory(bytes, "README.txt");
        bytes[entry + 5] = 3;
        bytes[entry + 38..entry + 42].copy_from_slice(&(0o120_777_u32 << 16).to_le_bytes());
    });
    let line = refused_from(&bench, &zip, &listed(&zip));
    assert_problem(&line, "member_link");
    let path = top(&line, "path").as_str().expect("the entry");
    assert!(path.ends_with("host.zip\\README.txt"), "{line}");
}

#[test]
fn external_l3_r2_an_attachment_that_is_not_the_one_listed_is_refused() {
    let bench = Bench::stopped(APPLIES, None);
    let zip = zipped(&bench, &host("1.0.0"));
    let sums = listed(&zip);
    patched(&zip, |bytes| {
        let at = found(bytes, b"a page to read");
        bytes[at] ^= 1;
    });
    let line = refused_from(&bench, &zip, &sums);
    assert_problem(&line, "sums_mismatch");
    for digest in ["expected_sha256", "actual_sha256"] {
        assert!(top(&line, digest).is_string(), "{digest}: {line}");
    }
    // Listed as it is now, the changed file does not unpack to what was packed.
    let line = refused_from(&bench, &zip, &listed(&zip));
    assert_problem(&line, "zip_unreadable");
    let path = top(&line, "path").as_str().expect("the entry");
    assert!(path.ends_with("host.zip\\README.txt"), "{line}");

    fs::write(&zip, "no zip").expect("the file");
    let line = refused_from(&bench, &zip, &listed(&zip));
    assert_problem(&line, "zip_unreadable");
    fs::write(&sums, format!("{}  other.zip\n", "0".repeat(64))).expect("the sums");
    let line = refused_from(&bench, &zip, &sums);
    assert_problem(&line, "sums_missing");
    let gone = bench.temp.path().join("gone.zip");
    let line = refused_from(&bench, &gone, &sums);
    assert_eq!(line["outcome"]["code"], "actingctl_usage_invalid", "{line}");
    assert_eq!(top(&line, "argument"), "<zip>", "{line}");

    let mut many = host("1.0.0");
    for at in many.len()..=MAX_FILES {
        many.push((format!("jobs/part-{at:04}.json"), b"{}".to_vec()));
    }
    let line = refused(&bench, &many);
    assert_problem(&line, "files_too_many");
    assert_eq!(top(&line, "count"), 513, "{line}");
    assert_eq!(top(&line, "limit_count"), 512, "{line}");
}

#[test]
fn external_l3_r3_the_declaration_names_what_runs_and_what_it_names_is_there() {
    let bench = Bench::stopped(APPLIES, None);
    let mut excluding = declaration();
    excluding["exclude"] = json!(["host:_internal/lib/*.pyd"]);
    for (entries, first) in [
        (with(host("1.0.0"), "tool.exe", b"a program"), "tool.exe"),
        (with(host("1.0.0"), "run.CMD", b"a script"), "run.CMD"),
        (
            with(host("1.0.0"), "notes.txt", b"MZ no notes"),
            "notes.txt",
        ),
        (with(host("1.0.0"), "more.pth", b"import one"), "more.pth"),
        (
            with(host("1.0.0"), "pages.bin", b"PK\x03\x04 its pages"),
            "pages.bin",
        ),
        (declared("1.0.0", &excluding), "_internal\\lib\\deep.pyd"),
    ] {
        let line = refused(&bench, &entries);
        assert_problem(&line, "executable_unnamed");
        assert_eq!(top(&line, "count"), 1, "{line}");
        let path = top(&line, "path").as_str().expect("the file");
        assert!(path.ends_with(&format!("host.zip\\{first}")), "{line}");
    }

    for (name, pointer) in [
        (DECLARATION_FILE, Value::Null),
        (NOTICES_FILE, Value::Null),
        (PROGRAM, json!("/program")),
        ("jobs/one.json", json!("/files/1")),
        (ABOUT, json!("/files/2")),
    ] {
        let line = refused(&bench, &without(host("1.0.0"), name));
        assert_problem(&line, "file_missing");
        assert_eq!(top(&line, "json_pointer"), &pointer, "{name}: {line}");
    }
}

/// What a mistake writes over the declaration, and the place it is refused with.
type Mistake = (Value, &'static str);

#[test]
fn external_l3_r4_a_declaration_of_no_host_and_a_version_that_is_no_name_are_refused() {
    let bench = Bench::stopped(APPLIES, None);
    let mistakes: Vec<Mistake> = vec![
        (json!({"program": "engine:lib/One.bin"}), "/program"),
        (json!({"files": ["other:*.txt"]}), "/files/0"),
        (json!({"files": ["host:_internal/**"]}), "/files/0"),
        (json!({"describe": null}), "/describe/file"),
        (
            json!({"describe": {"file": "engine:about.json", "name": "/name", "version": "/v"}}),
            "/describe/file",
        ),
        // A start would refuse a description from a file the entry does not register.
        (
            json!({"describe": {"file": "host:README.txt", "name": "/name", "version": "/v"}}),
            "/describe/file",
        ),
        (
            json!({"describe": {"file": "host:runner-about.json", "name": "/name"}}),
            "/describe/version",
        ),
    ];
    for (members, pointer) in mistakes {
        let mut document = declaration();
        for (name, value) in members.as_object().expect("the members") {
            document[name.as_str()] = value.clone();
        }
        let line = refused(&bench, &declared("1.0.0", &document));
        assert_problem(&line, "declaration_unfit");
        assert_eq!(top(&line, "json_pointer"), pointer, "{members}: {line}");
    }
    let first = json!({
        "schema_version": SCHEMA, "id": ENGINE, "program": "host:runner.exe",
        "max_ms": 1_000, "device_access": "lent",
    });
    let line = refused(&bench, &declared("1.0.0", &first));
    assert_problem(&line, "declaration_unfit");
    assert_eq!(top(&line, "json_pointer"), "/schema_version", "{line}");

    // One that does not read, and one whose entry no start would.
    let mut unread = host("1.0.0");
    unread[0].1 = b"no json".to_vec();
    let mut document = declaration();
    document["max_ms"] = json!(0);
    for entries in [unread, declared("1.0.0", &document)] {
        let line = refused(&bench, &entries);
        assert_eq!(
            top(&line, "install_refusal"),
            "runner_declaration_invalid",
            "{line}"
        );
    }

    for version in ["1.0 beta", "1/0", "..", "1.0.", "V1", "nul", "-1"] {
        let line = refused(&bench, &host(version));
        assert_problem(&line, "name_invalid");
        assert_eq!(top(&line, "json_pointer"), "/describe/version", "{line}");
    }
    let mut document = declaration();
    document["id"] = json!("nul");
    let line = refused(&bench, &declared("1.0.0", &document));
    assert_problem(&line, "name_invalid");
    assert_eq!(top(&line, "json_pointer"), "/id", "{line}");
    let line = refused(&bench, &host(""));
    assert_problem(&line, "about_unread");
    let mut silent = host("1.0.0");
    silent[1].1 = b"no json".to_vec();
    let line = refused(&bench, &silent);
    assert_problem(&line, "about_unread");
}

#[test]
fn external_l3_r5_an_attachment_of_too_many_bytes_is_refused() {
    let bench = Bench::stopped(APPLIES, None);
    let zip = zipped(&bench, &host("1.0.0"));
    // What a file unpacks to is counted, whatever the zip says of its size.
    let bytes = fs::read(&zip).expect("the zip");
    let mut contents = Contents::open(&zip, &bytes).expect("it opens");
    let page = b"a page to read";
    let room = page.len() as u64;
    let read = contents.read("README.txt", room).expect("it has room");
    assert_eq!(read, page);
    let refused = contents
        .read("README.txt", room - 1)
        .expect_err("a byte too many");
    assert_eq!(
        refused.value("runner_host_problem"),
        Some(&json!("bytes_too_many")),
        "{refused:?}"
    );

    // What the zip says is counted before anything is unpacked.
    patched(&zip, |bytes| {
        let entry = in_directory(bytes, "README.txt");
        let size = 256 * 1_024 * 1_024_u32;
        bytes[entry + 24..entry + 28].copy_from_slice(&size.to_le_bytes());
    });
    let line = refused_from(&bench, &zip, &listed(&zip));
    assert_problem(&line, "bytes_too_many");
    assert_eq!(top(&line, "limit_bytes"), 268_435_456, "{line}");
}

/// The version 1.0.0 whose unpacking fails half way: a folder is where one of its files goes.
fn stopped_half_way(bench: &Bench) -> Value {
    bench.host.set_clock(LATER);
    fs::create_dir_all(files::join_relative(&part(bench, "1.0.0"), LIBRARY)).expect("in its way");
    let (line, exit) = place(bench, &host("1.0.0"));
    assert_eq!(exit, 2, "{line}");
    assert_eq!(
        line["outcome"]["code"], "install_operation_interrupted",
        "{line}"
    );
    line
}

#[test]
fn external_l3_f1_an_unpacking_that_fails_half_way_leaves_no_version_and_names_what_it_left() {
    let bench = Bench::stopped(APPLIES, None);
    let line = stopped_half_way(&bench);
    let part = part(&bench, "1.0.0");
    assert!(part.join("README.txt").is_file(), "it began: {line}");
    assert!(!shelf(&bench).exists(), "no version's folder: {line}");
    let id = bench.operation();
    let left = files::plain(&fs::canonicalize(&part).expect("the folder"));
    assert_eq!(line["left"], json!([left]), "{line}");
    assert_eq!(
        line["next"],
        json!({"resume": ["op", "resume", id], "undo": ["undo", id]}),
        "{line}"
    );
    assert!(bench.unfinished());
    assert_eq!(
        super::unfinished_operation(&bench.root),
        None,
        "the watchdog does not stand aside for it"
    );
    let (line, exit) = place(&bench, &host("2.0.0"));
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top(&line, "install_refusal"),
        "operation_unfinished",
        "{line}"
    );

    let (undone, exit) = bench.row("undo", json!({"op": id}));
    assert_eq!(exit, 0, "{undone}");
    let kept = undone["kept"].as_array().expect("what is kept");
    assert_eq!(kept.len(), 1, "{undone}");
    let kept = kept[0].as_str().expect("a folder");
    assert!(kept.contains(&format!("{ENGINE}-1.0.0.abandoned-")));
    assert!(Path::new(kept).join("README.txt").is_file(), "{undone}");
    assert!(!part.exists() && !shelf(&bench).exists(), "{undone}");
    assert!(!bench.unfinished());
    let (line, exit) = bench.row("leftovers", json!({}));
    assert_eq!(exit, 0, "{line}");
    let rows = line["leftovers"].as_array().expect("the leftovers");
    let row = rows
        .iter()
        .find(|row| row["path"] == kept)
        .unwrap_or_else(|| panic!("{kept} is listed: {line}"));
    assert_eq!(row["operation_id"], json!(id), "{line}");
}

#[test]
fn external_l3_f2_an_unpacking_that_failed_goes_on_once_its_cause_is_gone() {
    let bench = Bench::stopped(APPLIES, None);
    stopped_half_way(&bench);
    let id = bench.operation();
    let (line, exit) = bench.row("op resume", json!({"op": id}));
    assert_eq!(exit, 2, "it is still in its way: {line}");
    assert!(line["left"].is_array(), "{line}");
    assert!(!shelf(&bench).exists(), "{line}");

    let in_its_way = files::join_relative(&part(&bench, "1.0.0"), LIBRARY);
    fs::remove_dir(in_its_way).expect("out of its way");
    // Another zip under its name is not the one it began with.
    let began_with = fs::read(bench.temp.path().join("host.zip")).expect("the zip");
    let zip = zipped(&bench, &with(host("1.0.0"), "more.txt", b"one more"));
    listed(&zip);
    let (line, exit) = bench.row("op resume", json!({"op": id}));
    assert_eq!(exit, 2, "{line}");
    let cause = json!({"outcome": line["outcome"]["causes"][0]});
    assert_problem(&cause, "sums_mismatch");

    fs::write(&zip, began_with).expect("the zip it began with");
    listed(&zip);
    let (line, exit) = bench.row("op resume", json!({"op": id}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["version"], "1.0.0", "{line}");
    assert_whole(&bench, "1.0.0");
    assert!(tree(&aside(&bench)).is_empty(), "nothing is left beside");
}

#[test]
fn external_l3_f3_a_placement_that_stopped_after_any_step_is_finished_without_the_attachment() {
    for step in 1..=3 {
        let bench = Bench::stopped(APPLIES, None);
        bench.host.crash_after.set(Some(step));
        let (line, exit) = place(&bench, &host("1.0.0"));
        assert_eq!(exit, 2, "{step}: {line}");
        assert_eq!(shelf(&bench).exists(), step == 3, "{step}: {line}");
        assert_eq!(
            line["left"].as_array().map(Vec::len),
            Some(usize::from(step < 3)),
            "{step}: {line}"
        );
        fs::rename(
            bench.temp.path().join("host.zip"),
            bench.temp.path().join("moved.zip"),
        )
        .expect("the attachment is gone");
        let id = bench.operation();
        let (line, exit) = bench.row("op resume", json!({"op": id}));
        assert_eq!(exit, 0, "{step}: {line}");
        assert_whole(&bench, "1.0.0");
        let journal = bench.journal();
        let steps = journalled(&journal);
        assert!(steps.iter().all(|(_, state)| *state == "done"), "{steps:?}");
    }
}

#[test]
fn external_l3_f4_a_file_that_is_gone_from_what_was_unpacked_is_found_before_it_is_placed() {
    let bench = Bench::stopped(APPLIES, None);
    bench.host.set_clock(LATER);
    let taken = files::join_relative(&part(&bench, "1.0.0"), LIBRARY);
    let moved = bench.temp.path().join("taken");
    *bench.host.on_step.borrow_mut() = Some(Box::new(move |step| {
        if step == 1 {
            fs::rename(&taken, &moved).expect("take the file");
        }
    }));
    let (line, exit) = place(&bench, &host("1.0.0"));
    assert_eq!(exit, 1, "{line}");
    assert_problem(&line, "written_differs");
    let path = top(&line, "path").as_str().expect("the file");
    assert!(path.ends_with("host.zip\\_internal\\base.dll"), "{line}");
    let abandoned = line["abandoned"].as_str().expect("the folder set aside");
    assert!(Path::new(abandoned).join("README.txt").is_file(), "{line}");
    assert!(!shelf(&bench).exists(), "{line}");
    assert!(!bench.unfinished(), "it ended");
    let states = bench.journal();
    let states = journalled(&states);
    assert_eq!(
        states,
        [
            ("extract", "undone"),
            ("verify_tree", "undone"),
            ("place_host", "planned")
        ]
    );

    *bench.host.on_step.borrow_mut() = None;
    placed(&bench, "1.0.0");
    assert_whole(&bench, "1.0.0");
}

#[test]
fn external_l3_f5_a_rename_that_was_made_and_not_recorded_is_found_made() {
    let bench = Bench::stopped(APPLIES, None);
    bench.host.set_clock(LATER);
    bench.host.crash_after.set(Some(2));
    let (line, exit) = place(&bench, &host("1.0.0"));
    assert_eq!(exit, 2, "{line}");
    // The disk and the journal as a run leaves them that ends between the rename and its record.
    let folder = files::join_relative(&bench.root, &version_folder("1.0.0"));
    fs::create_dir_all(folder.parent().expect("the kind's folder")).expect("a folder");
    fs::rename(part(&bench, "1.0.0"), &folder).expect("the rename");
    let id = bench.operation();
    let mut journal = bench.journal();
    journal["steps"][2]["state"] = json!("started");
    let operations = bench.root.join("install").join("operations");
    write_json(&operations.join(format!("{id}.json")), &journal);
    fs::rename(
        bench.temp.path().join("host.zip"),
        bench.temp.path().join("moved.zip"),
    )
    .expect("the attachment is gone");

    let (line, exit) = bench.row("op resume", json!({"op": id}));
    assert_eq!(exit, 0, "{line}");
    assert_whole(&bench, "1.0.0");
    let journal = bench.journal();
    let steps = journalled(&journal);
    assert!(steps.iter().all(|(_, state)| *state == "done"), "{steps:?}");
}

#[test]
fn external_l3_v1_a_list_that_verifies_names_what_a_version_lost_since() {
    let bench = Bench::stopped(APPLIES, None);
    placed(&bench, "1.0.0");
    let first = json!(bench.operation());
    placed(&bench, "1.1.0");
    let second = bench.operation();
    let folder = |version: &str| files::join_relative(&bench.root, &version_folder(version));
    // One no operation of this root placed.
    let copied = folder("0.9").join(DECLARATION_FILE);
    written(&copied, &declaration().to_string());

    files::hashed::take();
    let (line, exit) = bench.row(LIST_ROW, json!({}));
    assert_eq!(exit, 0, "{line}");
    assert!(line.get("verified").is_none(), "{line}");
    assert_eq!(files::hashed::take(), 0, "no file of a version is read");

    let verified = || {
        let before = tree(&bench.root);
        let (line, exit) = bench.row(LIST_ROW, json!({"verify": true}));
        assert_eq!(exit, 0, "{line}");
        assert_eq!(tree(&bench.root), before, "nothing is written: {line}");
        line["verified"].clone()
    };
    let row = |version: &str, operation: &Value, compared: &Value| {
        json!({
            "kind": ENGINE, "version": version, "operation_id": operation, "compared": compared,
        })
    };
    let whole = json!({"whole": true, "files": [], "extra": []});
    let unknown = row("0.9", &Value::Null, &Value::Null);
    let newer = row("1.1.0", &json!(second), &whole);
    let older = row("1.0.0", &first, &whole);
    assert_eq!(verified(), json!([newer, older, unknown]));

    let taken = bench.temp.path().join("taken");
    fs::rename(files::join_relative(&folder("1.1.0"), LIBRARY), taken).expect("take a file");
    written(&folder("1.1.0").join(PROGRAM), "another program");
    written(&folder("1.1.0").join("more.txt"), "one more");
    let (from, to) = (DECLARATION_FILE, "renamed.json");
    fs::rename(folder("1.0.0").join(from), folder("1.0.0").join(to)).expect("rename a file");
    let changed = json!({
        "whole": false,
        "files": [
            {"file": LIBRARY, "state": "missing"},
            {"file": PROGRAM, "state": "sha256_mismatch"},
        ],
        "extra": ["more.txt"],
    });
    let undeclared = json!({
        "whole": false,
        "files": [{"file": DECLARATION_FILE, "state": "missing"}],
        "extra": ["renamed.json"],
    });
    let newer = row("1.1.0", &json!(second), &changed);
    let older = row("1.0.0", &first, &undeclared);
    assert_eq!(verified(), json!([newer, unknown, older]));

    // One that was taken back is no version to verify.
    let (line, exit) = bench.row("undo", json!({"op": second}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(verified(), json!([unknown, older]));
}

#[test]
fn external_l3_u1_an_undo_takes_a_version_back_but_not_from_under_a_runner() {
    let bench = Bench::stopped(APPLIES, None);
    let done = placed(&bench, "1.0.0");
    let id = bench.operation();
    let unregistered = bench.document();
    let mut config = bench.document();
    config["external_runners"] = json!({ENGINE: {
        "program": done["program"], "max_ms": 1_000, "device_access": "lent",
    }});
    write_json(&bench.config(), &config);
    let before = tree(&bench.root);
    let (line, exit) = bench.row("undo", json!({"op": id}));
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top(&line, "install_refusal"),
        "runner_host_version_in_use",
        "{line}"
    );
    assert_eq!(top(&line, "external_runner"), ENGINE, "{line}");
    assert_eq!(top(&line, "path"), &done["folder"], "{line}");
    assert_eq!(tree(&bench.root), before, "nothing moves: {line}");

    write_json(&bench.config(), &unregistered);
    let (line, exit) = bench.row("undo", json!({"op": id}));
    assert_eq!(exit, 0, "{line}");
    let kept = line["kept"].as_array().expect("what is kept");
    assert_eq!(kept.len(), 1, "{line}");
    let kept = Path::new(kept[0].as_str().expect("a folder"));
    assert_eq!(tree(kept), files_of(&host("1.0.0")), "whole: {line}");
    let name = kept.file_name().expect("a name").to_string_lossy();
    assert!(name.starts_with(&format!("{ENGINE}-1.0.0.rolledback-")));
    assert!(used(&bench).is_empty(), "it is placed no more");
    let (line, exit) = inspected(&bench, "engine", json!({}));
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top(&line, "count"), 0, "{line}");
    // Its place is free again.
    placed(&bench, "1.0.0");
    assert_whole(&bench, "1.0.0");
}

/// A host of the kind `kind` that a person put in the folder `name` beside the bench's programs; its
/// declaration.
fn put_beside(bench: &Bench, name: &str, kind: &str) -> String {
    let folder = bench.programs.join(HOSTS_FOLDER).join(name);
    written(&folder.join(PROGRAM), "a host of its own");
    let mut own = declaration();
    own["id"] = json!(kind);
    own["files"] = json!([]);
    own.as_object_mut()
        .expect("an object")
        .shift_remove("describe");
    write_json(&folder.join(DECLARATION_FILE), &own);
    at(&folder, DECLARATION_FILE)
}

#[test]
fn external_l3_s1_a_placed_host_goes_before_one_beside_the_program() {
    let bench = Bench::running(APPLIES, None);
    placed(&bench, "1.0.0");
    let version = format!("{}/{DECLARATION_FILE}", version_folder("1.0.0"));
    let mut taken = json!({"path": at(&bench.root, &version), "source": "installed"});
    let (line, exit) = inspected(&bench, "engine", json!({"instance": PHONE}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["declaration"], taken, "{line}");
    assert_eq!(line["add_refused"], Value::Null, "{line}");

    // One of another kind and one of its own that know the program too are not asked, and named.
    let beside = [
        put_beside(&bench, "other", "engine_z"),
        put_beside(&bench, "own", ENGINE),
    ];
    taken["skipped"] = json!(beside);
    let (line, exit) = inspected(&bench, "engine", json!({"instance": PHONE}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["declaration"], taken, "{line}");
    let rows = line["declarations"].as_array().expect("the declarations");
    let rows = rows
        .iter()
        .map(|row| (&row["source"], &row["state"], &row["skipped"]))
        .collect::<Vec<_>>();
    let (state, skipped) = (json!("recognised"), json!(true));
    let (installed, beside_it) = (json!("installed"), json!("beside_program"));
    assert_eq!(
        rows,
        [
            (&installed, &state, &Value::Null),
            (&beside_it, &state, &skipped),
            (&beside_it, &state, &skipped)
        ]
    );

    // Of a candidate that no root has yet too.
    let candidate = bench.temp.path().join("candidate.json");
    write_json(&candidate, &bench.document());
    let (line, exit) = inspected(&bench, "engine", json!({"config": candidate}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["declaration"], taken, "{line}");
    let mut add = engine(&bench);
    add["config"] = json!(candidate);
    let (line, exit) = bench.confirmed(ADD, &add);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["declaration"], taken, "{line}");

    // The one the caller names is the one, wherever it is.
    let named = json!({"declaration": beside[1]});
    let (line, exit) = inspected(&bench, "engine", named);
    assert_eq!(exit, 0, "{line}");
    let given = json!({"path": beside[1], "source": "given"});
    assert_eq!(line["declaration"], given, "{line}");

    let (done, exit) = bench.confirmed(ADD, &engine(&bench));
    assert_eq!(exit, 0, "{done}");
    assert_eq!(done["declaration"], taken, "{done}");
    let program = format!("{}/{PROGRAM}", version_folder("1.0.0"));
    let registered = bench.section()[ENGINE]["program"].clone();
    assert_eq!(registered, json!(at(&bench.root, &program)), "{done}");
}

#[test]
fn external_l3_s2_one_beside_the_program_is_for_a_kind_that_is_not_placed() {
    let bench = Bench::stopped(APPLIES, None);
    let mut unknowing = declaration();
    unknowing["detect"] = json!(["lib/Other.bin"]);
    let (line, exit) = place(&bench, &declared("1.0.0", &unknowing));
    assert_eq!(exit, 0, "{line}");

    // The kind is placed: the one beside the program does not take its place, though it knows the program.
    let own = put_beside(&bench, "own", ENGINE);
    let (line, exit) = inspected(&bench, "engine", json!({}));
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top(&line, "install_refusal"),
        "runner_not_recognised",
        "{line}"
    );
    assert_eq!(top(&line, "count"), 2, "{line}");
    let row = &line["declarations"][1];
    assert_eq!(row["path"], json!(own), "{line}");
    assert_eq!(row["skipped"], true, "{line}");

    let other = put_beside(&bench, "other", "engine_z");
    let (line, exit) = inspected(&bench, "engine", json!({}));
    assert_eq!(exit, 0, "{line}");
    let taken = json!({"path": other, "source": "beside_program", "skipped": [own]});
    assert_eq!(line["declaration"], taken, "{line}");

    // Two placed kinds that ask for the same files: which is meant is not guessed.
    placed(&bench, "1.1.0");
    let mut second = declaration();
    second["id"] = json!("engine_y");
    let (line, exit) = place(&bench, &declared("0.1", &second));
    assert_eq!(exit, 0, "{line}");
    let (line, exit) = inspected(&bench, "engine", json!({}));
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top(&line, "install_refusal"),
        "runner_kind_ambiguous",
        "{line}"
    );
    assert_eq!(top(&line, "count"), 2, "{line}");
}

#[test]
fn external_l3_o1_the_versions_are_told_apart_by_their_numbers() {
    let bench = Bench::stopped(APPLIES, None);
    let newest_first = [
        "2.0",
        "1.10.0",
        "1.9.0",
        "1.2.0",
        "1.2.0-rc10",
        "1.2.0-rc2",
        "1.2",
    ];
    let mut by_name = newest_first;
    by_name.sort_unstable();
    for version in by_name {
        let folder = files::join_relative(&bench.root, &version_folder(version));
        written(
            &folder.join(DECLARATION_FILE),
            &serde_json::to_string(&declaration()).expect("JSON"),
        );
    }
    // Neither a version's name nor a version's folder.
    for name in ["Mine", "3.0"] {
        fs::create_dir_all(shelf(&bench).join(ENGINE).join(name)).expect("a folder");
    }
    let versions = used(&bench)
        .into_iter()
        .map(|(version, _)| version)
        .collect::<Vec<_>>();
    assert_eq!(versions, newest_first);
    let (line, _) = bench.row(LIST_ROW, json!({}));
    assert_eq!(line["hosts"][0]["newest"], "2.0", "{line}");
    let others = line["others"].as_array().expect("what else is there");
    assert_eq!(others.len(), 2, "{line}");
    let done = placed(&bench, "1.11");
    assert_eq!(done["newest"], false, "{done}");
    assert_eq!(done["beside"], json!(newest_first), "{done}");
}

// SPDX-License-Identifier: AGPL-3.0-only

//! The tool never runs on a state root a Runtime uses. Each test takes a directory shaped like a
//! production one, lacking nothing but the one thing it is about, gives it to both commands that
//! open a ledger, and proves that the refusal left every file and folder of it as it was: the same
//! names, the same bytes, the same times of change, and no output directory.

use crate::{command_line, mark, mark_as, state_root};
use actingcommand_contract::{IdentifierIssuer, OWNER_JOURNAL_SCHEMA};
use actingcommand_host_metrics::{ProcessProbe, probe_process};
use actingcommand_ledger::owner_journal::RuntimeOwnerRecord;
use actingcommand_ledger_stress::copy_guard::{MARKER_FILE, MARKER_SENTENCE, MarkedCopy};
use actingcommand_ledger_stress::error::{Refusal, StressError};
use actingcommand_ledger_stress::writer::{
    self, ProcessClock, WatchedClock, WriterParts, WriterSaid,
};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::SystemTime;
use tempfile::TempDir;

const LOAD: [&str; 6] = [
    "--records-per-second",
    "10",
    "--record-bytes",
    "2000",
    "--seconds",
    "1",
];

/// Everything under a directory, itself included: when each was changed and what each file holds. A
/// link is not followed.
pub type Contents = BTreeMap<PathBuf, (SystemTime, Option<Vec<u8>>)>;

pub fn contents(directory: &Path) -> Contents {
    let mut found = Contents::new();
    let mut left = vec![directory.to_path_buf()];
    while let Some(path) = left.pop() {
        let metadata = fs::symlink_metadata(&path).expect("metadata");
        let bytes = if metadata.is_dir() {
            left.extend(
                fs::read_dir(&path)
                    .expect("a folder")
                    .map(|entry| entry.expect("an entry").path()),
            );
            None
        } else if metadata.file_type().is_symlink() {
            None
        } else {
            Some(fs::read(&path).expect("a file"))
        };
        found.insert(path, (metadata.modified().expect("a time"), bytes));
    }
    found
}

/// What the tool says to `root`, which a `run` and a `segment` must both refuse for the same cause.
/// `held` is kept locked meanwhile, as a live Runtime keeps its owner journal.
fn refused(home: &TempDir, root: &Path, held: Option<&Path>) -> Refusal {
    let out = home.path().join("out");
    let before = contents(home.path());
    let lock = held.map(|path| {
        let file = File::open(path).expect("the file to hold");
        file.try_lock().expect("nobody else holds it");
        file
    });
    let refusals = ["run", "segment"].map(|command| {
        let line = command_line(command, root, &out, &LOAD);
        match actingcommand_ledger_stress::run(&line) {
            Err(StressError::Refused(refusal)) => refusal,
            other => panic!("{command} did not refuse: {other:?}"),
        }
    });
    drop(lock);
    assert!(
        contents(home.path()) == before,
        "a refusal changed something: {refusals:?}"
    );
    let [run, segment] = refusals;
    assert_eq!(run.to_string(), segment.to_string());
    run
}

/// A copy in order but for what a test takes from it or adds to it.
fn marked_copy() -> (TempDir, PathBuf) {
    let home = tempfile::tempdir().expect("a home");
    let root = state_root(home.path());
    mark(&root);
    (home, root)
}

/// An owner journal whose last owner is this very process, `active` or closed, started at
/// `started_at_unix_ms`.
fn write_owner(root: &Path, active: bool, started_at_unix_ms: u64) -> PathBuf {
    let epoch = IdentifierIssuer::new()
        .and_then(|issuer| issuer.mint_owner_epoch())
        .expect("an owner epoch");
    let record = RuntimeOwnerRecord {
        schema_version: OWNER_JOURNAL_SCHEMA.to_owned(),
        revision: 1,
        owner_epoch: *epoch.transport(),
        pid: std::process::id(),
        started_at_unix_ms,
        active,
        active_instances: Vec::new(),
        closed_at_unix_ms: (!active).then_some(started_at_unix_ms + 1),
        resource_disposition: None,
        closed_by: None,
    };
    let path = root.join("owner.lock");
    let line = serde_json::to_string(&record).expect("an owner record");
    fs::write(&path, format!("{line}\n")).expect("the owner journal");
    path
}

fn this_process_started() -> u64 {
    match probe_process(std::process::id()) {
        ProcessProbe::Running { created_at_unix_ms } => created_at_unix_ms,
        other => panic!("this process runs: {other:?}"),
    }
}

#[test]
fn a_directory_nobody_marked_is_refused_untouched() {
    let home = tempfile::tempdir().expect("a home");
    let root = state_root(home.path());
    // That a Runtime owns it comes second: without a marker no file is opened.
    write_owner(&root, true, this_process_started());

    let refusal = refused(&home, &root, None);
    let Refusal::MarkerMissing { expected } = &refusal else {
        panic!("{refusal:?}");
    };
    // It says what a person has to write, and where.
    let said = refusal.to_string();
    assert!(
        said.contains(MARKER_FILE) && said.contains(MARKER_SENTENCE) && said.contains(expected),
        "{said}"
    );

    // Of one an installation uses it says that alone, and hands nobody the marker to write into it.
    fs::write(root.join("installation.json"), "{}").expect("the installation record");
    let refusal = refused(&home, &root, None);
    assert!(
        matches!(refusal, Refusal::Installation { .. }),
        "{refusal:?}"
    );
    let said = refusal.to_string();
    assert!(
        !said.contains(MARKER_FILE) && !said.contains(MARKER_SENTENCE),
        "{said}"
    );
}

#[test]
fn a_marker_of_another_directory_is_refused_untouched() {
    let home = tempfile::tempdir().expect("a home");
    let root = state_root(home.path());
    let other = home.path().join("marked copy");
    fs::create_dir(&other).expect("the copy the marker was written for");
    // The marker came along with a copy of the marked copy.
    mark_as(&root, &other);

    let refusal = refused(&home, &root, None);
    assert!(
        matches!(refusal, Refusal::MarkerOfAnotherDirectory { .. }),
        "{refusal:?}"
    );
}

#[test]
fn a_marker_that_does_not_say_it_is_refused_untouched() {
    let (home, root) = marked_copy();
    let marker = root.join(MARKER_FILE);
    let whole = fs::read_to_string(&marker).expect("the marker");
    let (sentence, named) = whole.split_once("\r\n").expect("two lines");
    let texts = [
        Vec::new(),
        sentence.as_bytes().to_vec(),
        named.as_bytes().to_vec(),
        format!("A copy.\n{named}").into_bytes(),
        format!("{whole}and something else\n").into_bytes(),
        vec![0xff, 0xfe, 0x54, 0x00],
    ];
    for text in texts {
        fs::write(&marker, &text).expect("another marker");
        let refusal = refused(&home, &root, None);
        assert!(
            matches!(refusal, Refusal::MarkerInvalid { .. }),
            "{text:?}: {refusal:?}"
        );
    }
}

#[test]
fn a_marked_directory_with_a_live_owner_is_refused_untouched() {
    let (home, root) = marked_copy();

    // A running Runtime holds its journal locked, whatever the journal says.
    let journal = write_owner(&root, false, 1);
    let refusal = refused(&home, &root, Some(&journal));
    assert!(
        matches!(refusal, Refusal::OwnerLive { pid: None, .. }),
        "{refusal:?}"
    );

    // And its process runs, should the lock be lost.
    write_owner(&root, true, this_process_started());
    let refusal = refused(&home, &root, None);
    assert!(
        matches!(refusal, Refusal::OwnerLive { pid: Some(pid), .. } if pid == std::process::id()),
        "{refusal:?}"
    );

    for journal in ["not a record\n", "a line nobody ended"] {
        fs::write(root.join("owner.lock"), journal).expect("another journal");
        let refusal = refused(&home, &root, None);
        assert!(
            matches!(refusal, Refusal::OwnerUnreadable { .. }),
            "{journal:?}: {refusal:?}"
        );
    }
}

#[test]
fn a_marked_directory_with_an_installation_is_refused_untouched() {
    // The record of an installation in the state root, one a hand-over kept, an installation in it,
    // and an installation it lies in.
    let places: [&[&str]; 4] = [
        &["state", "installation.json"],
        &["state", "installation.json.old-1752147200000"],
        &["state", "install", "identity.json"],
        &["install", "state.json"],
    ];
    for place in places {
        let (home, root) = marked_copy();
        let path = place
            .iter()
            .fold(home.path().to_path_buf(), |path, part| path.join(part));
        fs::create_dir_all(path.parent().expect("its folder")).expect("its folder");
        fs::write(&path, "{}").expect("a file of an installation");

        let refusal = refused(&home, &root, None);
        assert!(
            matches!(refusal, Refusal::Installation { .. }),
            "{place:?}: {refusal:?}"
        );
    }
}

#[test]
fn a_marked_directory_that_is_no_whole_copy_is_refused_untouched() {
    for missing in [
        "runtime-state.sqlite",
        "runtime-state.key",
        "ledger/writer.lock",
    ] {
        let (home, root) = marked_copy();
        // Moved aside: the copy never had it.
        fs::rename(root.join(missing), home.path().join("aside")).expect("move it aside");
        let refusal = refused(&home, &root, None);
        assert!(
            matches!(refusal, Refusal::MaterialMissing { .. }),
            "{missing}: {refusal:?}"
        );
    }
}

#[test]
fn a_copy_with_a_hard_linked_file_is_refused_and_the_other_directory_untouched() {
    for linked in [
        "runtime-state.sqlite",
        "runtime-state.sqlite-wal",
        "runtime-state.sqlite-shm",
        "runtime-state.key",
        "ledger/writer.lock",
        "owner.lock",
    ] {
        let (home, root) = marked_copy();
        // A state root in use, whose file got a second name in the copy to save the space.
        let in_use = home.path().join("in use");
        fs::create_dir(&in_use).expect("the state root in use");
        let original = in_use.join("the file");
        let second = root.join(linked);
        if second.exists() {
            fs::rename(&second, &original).expect("the file of the state root in use");
        } else {
            fs::write(&original, "what the Runtime wrote").expect("a file beside the database");
        }
        fs::hard_link(&original, &second).expect("its second name");

        // `refused` compares every byte and time of change beside the copy too: the original's.
        let refusal = refused(&home, &root, None);
        let Refusal::HardLinked { path, names: 2 } = &refusal else {
            panic!("{linked}: {refusal:?}");
        };
        assert!(path.ends_with(linked), "{linked}: {refusal:?}");
    }
}

/// Makes `link` a junction to the folder `target`.
#[cfg(windows)]
fn junction(link: &Path, target: &Path) {
    let output = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .expect("mklink runs");
    assert!(output.status.success(), "{output:?}");
}

/// A folder of the copy that is a junction leads the writer's lock out of it.
#[cfg(windows)]
#[test]
fn a_copy_whose_ledger_folder_is_a_junction_is_refused_untouched() {
    let (home, root) = marked_copy();
    let elsewhere = home.path().join("elsewhere");
    fs::rename(root.join("ledger"), &elsewhere).expect("the folder of another state root");
    junction(&root.join("ledger"), &elsewhere);

    let refusal = refused(&home, &root, None);
    assert!(
        matches!(refusal, Refusal::LinkedElsewhere { .. }),
        "{refusal:?}"
    );
}

#[test]
fn a_copy_that_is_none_any_more_once_its_lock_is_held_is_refused_untouched() {
    let (home, root) = marked_copy();
    let copy = MarkedCopy::check(&root).expect("a marked copy");
    // Between the look and the lock another directory came to its place.
    fs::rename(root.join(MARKER_FILE), home.path().join("aside")).expect("move the marker aside");
    let before = contents(home.path());

    let section = writer::section(&BTreeMap::new()).expect("the shipped section");
    let parts = WriterParts {
        scrub_clock: Arc::new(WatchedClock::new(Arc::new(ProcessClock::start()))),
        log_clock: None,
        said: Arc::new(WriterSaid::default()),
    };
    let error =
        writer::open(&copy, &section, &parts, 1_752_147_200_000).expect_err("no ledger is opened");
    assert!(
        matches!(
            error,
            StressError::RefusedAtTheLock(Refusal::MarkerMissing { .. })
        ),
        "{error:?}"
    );
    // It is a refusal by its exit code, and says no more than is so: the curve has begun by then.
    assert!(error.is_refusal());
    assert!(!error.to_string().contains("nothing written"), "{error}");
    assert!(contents(home.path()) == before, "a refusal changed a file");
}

/// That each command with an output directory refuses `out`, for it lies in a state root, and leaves
/// everything in `home` as it was.
fn output_refused(home: &TempDir, root: &Path, out: &Path) {
    let before = contents(home.path());
    let summary = [
        "summary",
        "--out",
        out.to_str().expect("a path of this test"),
    ];
    for line in [
        command_line("run", root, out, &LOAD),
        command_line("segment", root, out, &LOAD),
        summary.map(str::to_owned).to_vec(),
    ] {
        let answer = actingcommand_ledger_stress::run(&line);
        assert!(
            matches!(
                answer,
                Err(StressError::Refused(Refusal::OutputInStateRoot { .. }))
            ),
            "{line:?}: {answer:?}"
        );
    }
    assert!(
        contents(home.path()) == before,
        "{out:?}: a refusal changed something"
    );
}

#[test]
fn an_output_directory_in_any_state_root_is_refused_untouched() {
    // Each thing a state root in use or an installation shows is enough by itself.
    for sign in [
        "runtime-state.sqlite",
        "runtime-state.key",
        "owner.lock",
        "ledger/writer.lock",
        "installation.json",
        "install/state.json",
    ] {
        let (home, root) = marked_copy();
        let in_use = home.path().join("in use");
        let path = in_use.join(sign);
        fs::create_dir_all(path.parent().expect("its folder")).expect("its folder");
        fs::write(&path, "{}").expect("what the state root shows");
        for out in [in_use.clone(), in_use.join("not yet").join("out")] {
            output_refused(&home, &root, &out);
        }
    }
}

/// Only the resolved path shows the state root a junction leads into, and only the path as written
/// the one it leads out of.
#[cfg(windows)]
#[test]
fn an_output_directory_a_junction_leads_into_or_out_of_a_state_root_is_refused_untouched() {
    let (home, root) = marked_copy();
    let in_use = home.path().join("in use");
    let inside = in_use.join("inside");
    fs::create_dir_all(&inside).expect("a folder of the state root in use");
    fs::write(in_use.join("runtime-state.sqlite"), "{}").expect("what the state root shows");
    let elsewhere = home.path().join("elsewhere");
    fs::create_dir(&elsewhere).expect("a folder in no state root");

    let into = home.path().join("into");
    junction(&into, &inside);
    let out_of = in_use.join("out of");
    junction(&out_of, &elsewhere);
    for link in [into, out_of] {
        for out in [link.clone(), link.join("not yet").join("out")] {
            output_refused(&home, &root, &out);
        }
    }
}

#[test]
fn an_output_directory_inside_the_copy_is_refused_untouched() {
    let (home, root) = marked_copy();
    let before = contents(home.path());
    for command in ["run", "segment"] {
        let line = command_line(command, &root, &root.join("not yet").join("out"), &LOAD);
        let answer = actingcommand_ledger_stress::run(&line);
        assert!(
            matches!(
                answer,
                Err(StressError::Refused(Refusal::OutputInside { .. }))
            ),
            "{command}: {answer:?}"
        );
    }
    assert!(contents(home.path()) == before, "a refusal changed a file");
}

#[test]
fn a_marked_copy_is_found_without_a_change_to_it() {
    let (home, root) = marked_copy();
    // As a copy comes: no owner yet, one that closed its journal, and one whose process is gone,
    // its number taken by another since.
    let owners: [&dyn Fn(); 3] = [
        &|| {},
        &|| {
            write_owner(&root, false, this_process_started());
        },
        &|| {
            write_owner(&root, true, 1);
        },
    ];
    for write in owners {
        write();
        let before = contents(home.path());
        let copy = MarkedCopy::check(&root).expect("a marked copy");
        copy.check_output(&home.path().join("out"))
            .expect("an output directory beside it");
        assert!(contents(home.path()) == before, "the look changed a file");
    }
}

#[test]
fn the_program_ends_a_refusal_with_its_own_exit_code() {
    let home = tempfile::tempdir().expect("a home");
    let root = state_root(home.path());
    let out = home.path().join("out");
    let before = contents(home.path());
    let output = Command::new(env!("CARGO_BIN_EXE_ledger-stress"))
        .args(command_line("run", &root, &out, &LOAD))
        .output()
        .expect("the program runs");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(MARKER_SENTENCE),
        "{output:?}"
    );
    assert!(contents(home.path()) == before, "a refusal changed a file");
}

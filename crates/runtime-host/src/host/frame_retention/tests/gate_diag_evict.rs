// SPDX-License-Identifier: AGPL-3.0-only

//! The diagnostic JSON objects of ended runs (`contracts/ledger-store.md`, "Frame cleaner"), the
//! cleaner's half: on the fake ledger query of `tests.rs`, whose statement D answers each object
//! by the conditions a test sets, and on real files in a temporary state root.
//! - Without `frame_retention_diagnostic_max_age_days` the cleaner lists no JSON object (a store
//!   it could not list refuses nothing), asks statement D nothing and touches no file or lock; the
//!   pass's line ends with three zero counts.
//! - Set to a number of days while the Runtime runs, the key takes effect at the next pass start,
//!   not before: an ended run's diagnostic of that age is then removed with its use lock, between
//!   passes, and the next line counts it.
//! - Each condition that does not hold keeps an object with its lock: no row (an object the ledger
//!   does not know, a diagnostic without a run), a run not ended, a Lab run, an object an index
//!   row names, an object younger than the age. An object with no row is asked about at two pass
//!   starts ten minutes apart, then no more; a Lab run's and a referenced object never again; a
//!   young one at its age (a shorter age at the next pass start); a run not ended's when
//!   statement C names its run.
//! - Frames first: a round's 16 objects go to its frames, and only the room they leave to queued
//!   objects; the frames' counts are as without the key, and the pass completes with objects left,
//!   which go between passes.
//! - A removal that fails leaves the object and its lock, is warned once with the object's id, and
//!   is not tried again by the process.

use super::*;

/// One diagnostic JSON object of the root: its id, its file at its object key and its use lock.
struct Object {
    id: ArtifactId,
    path: PathBuf,
    lock: PathBuf,
    bytes: u64,
}

/// The settings of the tests' passes with the key set to `days`.
fn with_days(days: u64) -> CleanerSettings {
    CleanerSettings {
        diagnostic_max_age_days: Some(days),
        ..SETTINGS
    }
}

/// A diagnostic JSON object of `run` ingested at `at`, its run ended: its file at its object key
/// (a folder there when `folder`) and its empty use lock, as a publication leaves them, and the
/// fake's answer for it.
fn object_at(root: &Root, fake: &mut Fake, at: u64, run: Option<RunId>, folder: bool) -> Object {
    let bytes = format!("{{\"diagnostic\":{}}}", fake.diagnostics.len()).into_bytes();
    let id = *root.ids.mint_artifact_id().expect("artifact").transport();
    let name = crate::failure_identity::identifier_text(&id);
    let sha256 = format!("sha256:{:x}", Sha256::digest(&bytes));
    let object_key = format!("artifacts/{}/{name}.json", &sha256[7..9]);
    let reference = ProjectedArtifactReference {
        artifact_id: id,
        kind: ArtifactKind::DiagnosticJson,
        run_id: run,
        frame_id: None,
        correlation_id: None,
        object_key: Some(object_key.clone()),
        media_type: ArtifactKind::DiagnosticJson.media_type(),
        byte_count: bytes.len() as u64,
        sha256,
        created_at_unix_ms: at,
        producer: ArtifactProducer::ArtifactStore,
        retention_class: RetentionClass::DebugFull,
        redaction_state: ArtifactRedactionState::NotRequired,
    };
    reference.validate().expect("valid reference");
    let path = root.path.join(object_key.as_str());
    std::fs::create_dir_all(path.parent().expect("shard")).expect("shard folder");
    if folder {
        std::fs::create_dir_all(&path).expect("a folder at the object key");
    } else {
        std::fs::write(&path, bytes.as_slice()).expect("object file");
    }
    let lock = root
        .path
        .join("artifact-use-locks")
        .join(format!("{name}.lock"));
    std::fs::create_dir_all(lock.parent().expect("lock folder")).expect("lock folder");
    std::fs::write(&lock, b"").expect("use lock");
    fake.diagnostics.insert(
        id,
        FakeDiagnostic {
            reference,
            run,
            ended: true,
            lab: false,
            referenced: false,
        },
    );
    Object {
        id,
        path,
        lock,
        bytes: bytes.len() as u64,
    }
}

/// An ended run's diagnostic ingested at `T0`.
fn object(root: &Root, fake: &mut Fake) -> Object {
    let run = *root.ids.mint_run_id().expect("run").transport();
    object_at(root, fake, T0, Some(run), false)
}

/// One pass at `now` over the live frames `live` with `settings`: its start, its diagnostic work
/// begun, its rounds until it ends; its line, if printed. Warnings join `warnings`.
fn pass(
    retention: &mut FrameRetention,
    root: &Root,
    fake: &mut Fake,
    live: BTreeSet<ArtifactId>,
    now: u64,
    settings: CleanerSettings,
    warnings: &mut Vec<FrameRetentionWarning>,
) -> Option<SweepReport> {
    let started = retention
        .begin_pass(fake, live, Vec::new(), clock(now, 0), settings)
        .expect("a pass begins");
    assert_eq!(started, PassStart::Started);
    retention
        .begin_diagnostics(&root.path, clock(now, 0), settings)
        .expect("the diagnostic work begins");
    for _ in 0..100 {
        let ended = retention
            .round(
                fake,
                &root.path,
                clock(now, 0),
                settings,
                &|| false,
                &mut |warning| {
                    warnings.push(warning.clone());
                    Ok(())
                },
            )
            .expect("a round never fails on a file");
        if retention.pass.is_none() {
            return match ended {
                Some(PassEnd::Completed(report)) => Some(report),
                Some(PassEnd::Skipped) => panic!("the fake covers the ledger"),
                None => None,
            };
        }
    }
    panic!("the pass ends within 100 rounds");
}

/// Between passes, the diagnostic work's rounds at `now` until none is left.
fn between(
    retention: &mut FrameRetention,
    root: &Root,
    fake: &mut Fake,
    now: u64,
    settings: CleanerSettings,
    warnings: &mut Vec<FrameRetentionWarning>,
) {
    for _ in 0..100 {
        if !retention.diagnostics.has_work() {
            return;
        }
        retention
            .diagnostic_round(
                fake,
                &root.path,
                clock(now, 0),
                settings,
                &|| false,
                &mut |warning| {
                    warnings.push(warning.clone());
                    Ok(())
                },
            )
            .expect("a round never fails on a file");
    }
    panic!("the diagnostic work ends within 100 rounds");
}

/// The objects statement D was asked about, each time it was asked.
fn asked(fake: &Fake) -> Vec<ArtifactId> {
    fake.asked_diagnostics
        .iter()
        .flat_map(|(_, objects)| objects.iter().copied())
        .collect()
}

fn assert_kept(object: &Object, what: &str) {
    assert!(object.path.exists(), "{what}: its object stays");
    assert!(object.lock.is_file(), "{what}: its lock stays");
}

fn assert_removed(object: &Object, what: &str) {
    assert!(!object.path.exists(), "{what}: its object is removed");
    assert!(!object.lock.exists(), "{what}: its lock is removed with it");
}

#[test]
fn diag_evict_without_the_key_no_json_object_is_listed_asked_about_or_touched() {
    let root = Root::new();
    let mut fake = root.answers();
    let ended = object(&root, &mut fake);
    let mut retention = cleaner();
    let mut warnings = Vec::new();
    let report = pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        NOW,
        SETTINGS,
        &mut warnings,
    )
    .expect("the first pass prints its line");
    between(
        &mut retention,
        &root,
        &mut fake,
        NOW,
        SETTINGS,
        &mut warnings,
    );
    let later = NOW + SWEEP_INTERVAL_MS;
    pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        later,
        SETTINGS,
        &mut warnings,
    );
    between(
        &mut retention,
        &root,
        &mut fake,
        later,
        SETTINGS,
        &mut warnings,
    );
    assert!(fake.asked_diagnostics.is_empty(), "statement D never runs");
    assert!(!retention.diagnostics.has_work());
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_kept(&ended, "an ended run's old diagnostic, without the key");
    assert_eq!(
        (
            report.diagnostic_examined,
            report.diagnostic_removed,
            report.diagnostic_removed_bytes
        ),
        (0, 0, 0)
    );
    assert!(
        report
            .to_string()
            .ends_with(" diagnostic_examined=0 diagnostic_removed=0 diagnostic_removed_bytes=0"),
        "{report}"
    );

    // Nothing is listed: a store that cannot be listed (a file where `artifacts` stands) refuses
    // nothing without the key, and refuses the work with it.
    let unlistable = Root::new();
    std::fs::write(unlistable.path.join("artifacts"), b"not a folder").expect("a file");
    let mut retention = cleaner();
    retention
        .begin_diagnostics(&unlistable.path, clock(NOW, 0), SETTINGS)
        .expect("without the key nothing is listed");
    retention
        .begin_diagnostics(&unlistable.path, clock(NOW, 0), with_days(1))
        .expect_err("with the key the store is listed");
}

#[test]
fn diag_evict_the_key_set_while_running_takes_effect_at_the_next_pass_with_the_objects_lock() {
    let root = Root::new();
    let mut fake = root.answers();
    let ended = object(&root, &mut fake);
    let mut retention = cleaner();
    let mut warnings = Vec::new();
    pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        NOW,
        SETTINGS,
        &mut warnings,
    );
    // An instruction sets one day after that pass start: the rounds until the next pass start do
    // not reach the object.
    between(
        &mut retention,
        &root,
        &mut fake,
        NOW,
        with_days(1),
        &mut warnings,
    );
    retention
        .diagnostic_round(
            &mut fake,
            &root.path,
            clock(NOW, 0),
            with_days(1),
            &|| false,
            &mut |_| panic!("no warning"),
        )
        .expect("a round between passes");
    assert!(
        fake.asked_diagnostics.is_empty(),
        "not before the next pass"
    );
    assert_kept(&ended, "before the next pass start");

    // The next pass start takes the key: the object is examined at that start's time, then
    // re-checked at the round's and removed with its lock.
    let next = NOW + SWEEP_INTERVAL_MS;
    let report = pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        next,
        with_days(1),
        &mut warnings,
    );
    assert_eq!(report, None, "an idle pass after the first prints nothing");
    let removed_at = next + 1_000;
    between(
        &mut retention,
        &root,
        &mut fake,
        removed_at,
        with_days(1),
        &mut warnings,
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(
        fake.asked_diagnostics,
        vec![(next, vec![ended.id]), (removed_at, vec![ended.id])]
    );
    assert_removed(&ended, "an ended run's diagnostic of one day");
    // The pass after it counts it on its line.
    let report = pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        next + SWEEP_INTERVAL_MS,
        with_days(1),
        &mut warnings,
    )
    .expect("a pass after a removal prints its line");
    assert_eq!(
        (
            report.diagnostic_examined,
            report.diagnostic_removed,
            report.diagnostic_removed_bytes,
            report.frames,
            report.deleted
        ),
        (1, 1, ended.bytes, 0, 0)
    );
    assert!(
        report.to_string().ends_with(&format!(
            " diagnostic_examined=1 diagnostic_removed=1 diagnostic_removed_bytes={}",
            ended.bytes
        )),
        "{report}"
    );
}

#[test]
fn diag_evict_each_condition_that_does_not_hold_keeps_its_object_and_lock() {
    let root = Root::new();
    let mut fake = root.answers();
    let run = || *root.ids.mint_run_id().expect("run").transport();
    let control = object_at(&root, &mut fake, T0, Some(run()), false);
    // Not a diagnostic JSON object of a run this ledger verified: no row.
    let unknown = object_at(&root, &mut fake, T0, Some(run()), false);
    fake.diagnostics.remove(&unknown.id);
    // A diagnostic without a run link: no row.
    let runless = object_at(&root, &mut fake, T0, None, false);
    // Its run has not ended.
    let running_run = run();
    let running = object_at(&root, &mut fake, T0, Some(running_run), false);
    fake.diagnostics
        .get_mut(&running.id)
        .expect("the running object")
        .ended = false;
    // Its run is in a Lab scope.
    let lab = object_at(&root, &mut fake, T0, Some(run()), false);
    fake.diagnostics
        .get_mut(&lab.id)
        .expect("the Lab object")
        .lab = true;
    // An index row `published_artifact` or `summary_pin` names it.
    let referenced = object_at(&root, &mut fake, T0, Some(run()), false);
    fake.diagnostics
        .get_mut(&referenced.id)
        .expect("the referenced object")
        .referenced = true;
    // Younger than the age: an hour before the pass, at two days.
    let young_at = NOW - 3_600_000;
    let young = object_at(&root, &mut fake, young_at, Some(run()), false);

    let settings = with_days(2);
    let mut retention = cleaner();
    let mut warnings = Vec::new();
    pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        NOW,
        settings,
        &mut warnings,
    );
    between(
        &mut retention,
        &root,
        &mut fake,
        NOW,
        settings,
        &mut warnings,
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_removed(&control, "every condition holds");
    for (object, what) in [
        (&unknown, "an object the ledger does not know"),
        (&runless, "a diagnostic without a run"),
        (&running, "its run has not ended"),
        (&lab, "its run is in a Lab scope"),
        (&referenced, "an index row names it"),
        (&young, "younger than the age"),
    ] {
        assert_kept(object, what);
    }

    // Ten minutes later: only the two objects with no row are asked about once more, then never.
    fake.asked_diagnostics.clear();
    let second = NOW + SWEEP_INTERVAL_MS;
    pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        second,
        settings,
        &mut warnings,
    );
    between(
        &mut retention,
        &root,
        &mut fake,
        second,
        settings,
        &mut warnings,
    );
    let mut second_look = asked(&fake);
    second_look.sort();
    let mut expected = vec![unknown.id, runless.id];
    expected.sort();
    assert_eq!(second_look, expected);
    fake.asked_diagnostics.clear();
    let third = second + SWEEP_INTERVAL_MS;
    pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        third,
        settings,
        &mut warnings,
    );
    between(
        &mut retention,
        &root,
        &mut fake,
        third,
        settings,
        &mut warnings,
    );
    assert!(asked(&fake).is_empty(), "nothing has changed");

    // The run ends, and statement C names it: its object is asked about and removed.
    fake.diagnostics
        .get_mut(&running.id)
        .expect("the running object")
        .ended = true;
    fake.changes.runs.insert(running_run);
    let fourth = third + SWEEP_INTERVAL_MS;
    pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        fourth,
        settings,
        &mut warnings,
    );
    between(
        &mut retention,
        &root,
        &mut fake,
        fourth,
        settings,
        &mut warnings,
    );
    assert_eq!(asked(&fake), vec![running.id, running.id]);
    assert_removed(&running, "its run ended");
    fake.changes = FrameChanges::default();

    // The age shortened to one day at a pass start makes the young object due then: it is two
    // hours old at most, so it stays; at one day old it goes.
    fake.asked_diagnostics.clear();
    let fifth = fourth + SWEEP_INTERVAL_MS;
    pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        fifth,
        with_days(1),
        &mut warnings,
    );
    between(
        &mut retention,
        &root,
        &mut fake,
        fifth,
        with_days(1),
        &mut warnings,
    );
    assert!(asked(&fake).is_empty(), "not yet at its age");
    assert_kept(&young, "younger than the shorter age");
    let aged = young_at + DAY_MS;
    pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        aged,
        with_days(1),
        &mut warnings,
    );
    between(
        &mut retention,
        &root,
        &mut fake,
        aged,
        with_days(1),
        &mut warnings,
    );
    assert_eq!(asked(&fake), vec![young.id, young.id]);
    assert_removed(&young, "at its age");

    // The Lab run's and the referenced object were never asked about again, and stay.
    assert!(warnings.is_empty(), "{warnings:?}");
    for (object, what) in [
        (&unknown, "an object the ledger does not know"),
        (&runless, "a diagnostic without a run"),
        (&lab, "its run is in a Lab scope"),
        (&referenced, "an index row names it"),
    ] {
        assert_kept(object, what);
    }
}

#[test]
fn diag_evict_frames_go_first_and_share_each_rounds_sixteen_objects() {
    let mut root = Root::new();
    let frames = (0..20)
        .map(|_| root.frame(FrameRetentionClass::Duplicate, Some(T0), None, true))
        .collect::<Vec<_>>();
    let mut fake = root.answers();
    // In the order the listing names them, which the queue keeps.
    let mut objects = (0..14)
        .map(|_| object(&root, &mut fake))
        .collect::<Vec<_>>();
    objects.sort_by_key(|object| object.id);
    let settings = with_days(1);
    let mut retention = cleaner();
    let mut warnings = Vec::new();
    // A pass over no frame lists the objects; one round between passes examines them all, and
    // leaves them queued.
    pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        NOW,
        settings,
        &mut warnings,
    );
    retention
        .diagnostic_round(
            &mut fake,
            &root.path,
            clock(NOW, 0),
            settings,
            &|| false,
            &mut |_| panic!("no warning"),
        )
        .expect("a round between passes");
    assert_eq!(retention.diagnostics.queue.len(), 14);

    // The next pass, over twenty due frames: its first round acts on sixteen frames and on no
    // object; its second on the four frames left and twelve objects, and the pass completes.
    let next = NOW + SWEEP_INTERVAL_MS;
    retention
        .begin_pass(&mut fake, root.live(), Vec::new(), clock(next, 0), settings)
        .expect("a pass begins");
    retention
        .begin_diagnostics(&root.path, clock(next, 0), settings)
        .expect("the diagnostic work begins");
    let first = retention
        .round(
            &mut fake,
            &root.path,
            clock(next, 0),
            settings,
            &|| false,
            &mut |_| panic!("no warning"),
        )
        .expect("round");
    assert_eq!(first, None, "the pass needs a second round");
    assert_eq!(
        frames
            .iter()
            .filter(|index| !root.object(**index).exists())
            .count(),
        16
    );
    for object in &objects {
        assert_kept(object, "behind the frames");
    }
    let Some(PassEnd::Completed(report)) = retention
        .round(
            &mut fake,
            &root.path,
            clock(next, 0),
            settings,
            &|| false,
            &mut |_| panic!("no warning"),
        )
        .expect("round")
    else {
        panic!("the pass completes and prints its line");
    };
    for index in &frames {
        assert!(!root.object(*index).exists(), "frame {index} is removed");
    }
    // The frames' counts are as without the key; the objects' are their own.
    assert_eq!((report.frames, report.deleted, report.rounds), (20, 20, 2));
    assert_eq!(
        (
            report.diagnostic_examined,
            report.diagnostic_removed,
            report.diagnostic_removed_bytes
        ),
        (
            14,
            12,
            objects[..12].iter().map(|object| object.bytes).sum::<u64>()
        )
    );
    for object in &objects[..12] {
        assert_removed(object, "in the room the frames left");
    }
    for object in &objects[12..] {
        assert_kept(object, "past the round's sixteen objects");
    }
    // The pass completed with objects left: they go between passes.
    assert!(retention.diagnostics.has_work());
    between(
        &mut retention,
        &root,
        &mut fake,
        next,
        settings,
        &mut warnings,
    );
    for object in &objects {
        assert_removed(object, "between passes");
    }
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn diag_evict_a_failed_removal_keeps_the_object_and_its_lock_and_warns_once() {
    let root = Root::new();
    let mut fake = root.answers();
    let run = *root.ids.mint_run_id().expect("run").transport();
    // A folder stands at the object key: the file cannot be opened for deletion or deleted.
    let stuck = object_at(&root, &mut fake, T0, Some(run), true);
    let settings = with_days(1);
    let mut retention = cleaner();
    let mut warnings = Vec::new();
    pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        NOW,
        settings,
        &mut warnings,
    );
    between(
        &mut retention,
        &root,
        &mut fake,
        NOW,
        settings,
        &mut warnings,
    );
    assert!(stuck.path.is_dir(), "the object stays");
    assert!(stuck.lock.is_file(), "its lock stays with it");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let warning = &warnings[0];
    assert_eq!(warning.code, HostCode::FrameRetentionRemoveFailed);
    assert_eq!(warning.artifact_id, Some(stuck.id));
    assert_eq!(warning.entry, None);
    assert!(warning.io_kind.is_some(), "{warning:?}");
    assert_eq!(
        warning.outcome().code().as_str(),
        "frame_retention_remove_failed"
    );
    // Left until a restart: the next pass neither asks about it nor warns again.
    fake.asked_diagnostics.clear();
    let next = NOW + SWEEP_INTERVAL_MS;
    let report = pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        next,
        settings,
        &mut warnings,
    );
    between(
        &mut retention,
        &root,
        &mut fake,
        next,
        settings,
        &mut warnings,
    );
    assert_eq!(report, None, "nothing was removed");
    assert!(fake.asked_diagnostics.is_empty());
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(stuck.path.is_dir() && stuck.lock.is_file());
}

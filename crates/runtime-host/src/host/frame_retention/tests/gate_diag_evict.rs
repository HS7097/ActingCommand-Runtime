// SPDX-License-Identifier: AGPL-3.0-only

//! The diagnostic JSON objects of ended runs (`contracts/ledger-store.md`, "Frame cleaner"), the
//! cleaner's half: on the fake ledger query of `tests.rs`, whose statement D answers each object
//! by the conditions a test sets, and on real files in a temporary state root.
//! - Without `frame_retention_diagnostic_max_age_days` the cleaner lists no JSON object, asks
//!   statement D nothing and touches no file or lock; the pass's line ends with three zero counts.
//!   The pass start walks the live store once: its frames are listed as the frames' own listing
//!   lists them, with or without the key, and the JSON objects only with it.
//! - Set to a number of days while the Runtime runs, the key takes effect at the next pass start,
//!   not before: an ended run's diagnostic of that age is then removed with its use lock, between
//!   passes, and the next line counts it.
//! - Each condition that does not hold keeps an object with its lock: no row (an object the ledger
//!   does not know, a diagnostic without a run), a run not ended, a Lab run, an object an index
//!   row names, an object younger than the age. An object with no row is asked about at two pass
//!   starts ten minutes apart, then no more; a Lab run's and a referenced object never again; a
//!   young one at its age (a shorter age at the next pass start); a run not ended's when
//!   statement C names its run. An object answered `remove` at its examination that a Lab use or
//!   an index row reaches before the round that removes it stays, and is not asked about again.
//! - Viewed diagnostics: at the pass whose statement C names a read confirmation of a run, the run's
//!   young object is asked about and removed with its lock; no other object is asked about or
//!   touched, a confirmed Lab run's neither. One whose run goes on waits for the end of the run.
//!   One a failed statement D took out of the work is asked about again at the next pass start,
//!   though C names a confirmation once. While no pass of the process has completed, C has no head,
//!   and every object kept young is asked about again. Without the key a confirmation removes
//!   nothing.
//! - Frames first: a round's 16 objects go to its frames, and only the room they leave to queued
//!   objects; the frames' counts are as without the key, and the pass completes with objects left,
//!   which go between passes.
//! - A removal that fails leaves the object and its lock, is warned once with the object's id, and
//!   is not tried again by the process, the key cleared and set again included.
//! - A statement D that fails is the round's error and leaves its objects to the next pass start,
//!   which asks about them again; in a pass's round, one that fails, finds the frame index short
//!   or is stopped never ends or voids the frames' pass, which completes and prints its line.
//! - A pass start takes the key before its walk of the store: a longer age whose walk failed is in
//!   effect all the same, so a queued object is never removed by the shorter one.
//! - `maintain` on a formal writer ledger keeps the pass's query while objects wait between passes
//!   and drops it once none is left, or once the key is cleared.

use super::gate_h5g13::{Fixture, artifact_store, formal_writer, round_clock};
use super::*;
use actingcommand_ledger::Sha256SecretFingerprinter;

/// One diagnostic JSON object of the root: its id, its file at its object key and its use lock.
pub(super) struct Object {
    pub(super) id: ArtifactId,
    path: PathBuf,
    lock: PathBuf,
    bytes: u64,
}

/// The settings of the tests' passes with the key set to `days`.
pub(super) fn with_days(days: u64) -> CleanerSettings {
    CleanerSettings {
        diagnostic_max_age_days: Some(days),
        ..SETTINGS
    }
}

/// A diagnostic JSON object of `run` ingested at `at`, its run ended: its file at its object key
/// (a folder there when `folder`) and its empty use lock, as a publication leaves them, and the
/// fake's answer for it.
pub(super) fn object_at(
    root: &Root,
    fake: &mut Fake,
    at: u64,
    run: Option<RunId>,
    folder: bool,
) -> Object {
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
            confirmed: false,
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

/// A pass start at `now` over the live frames `live` with `settings`, as `maintain` makes it: the
/// key taken and the store walked, statement W, then the diagnostic work begun.
fn start(
    retention: &mut FrameRetention,
    root: &Root,
    fake: &mut Fake,
    live: BTreeSet<ArtifactId>,
    now: u64,
    settings: CleanerSettings,
) {
    let listed = retention
        .list_store(&root.path, settings)
        .expect("the live store is listed");
    let started = retention
        .begin_pass(fake, live, Vec::new(), clock(now, 0), settings)
        .expect("a pass begins");
    assert_eq!(started, PassStart::Started);
    retention.begin_diagnostics(&listed.json, clock(now, 0), settings);
}

/// One between-passes round at `now` that must not warn.
fn quiet_round(
    retention: &mut FrameRetention,
    root: &Root,
    fake: &mut Fake,
    now: u64,
    settings: CleanerSettings,
) -> RuntimeHostResult<()> {
    retention.diagnostic_round(
        fake,
        &root.path,
        clock(now, 0),
        settings,
        &|| false,
        &mut |warning| panic!("no warning: {warning:?}"),
    )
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
    start(retention, root, fake, live, now, settings);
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
pub(super) fn between(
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

pub(super) fn assert_kept(object: &Object, what: &str) {
    assert!(object.path.exists(), "{what}: its object stays");
    assert!(object.lock.is_file(), "{what}: its lock stays");
}

pub(super) fn assert_removed(object: &Object, what: &str) {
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

    // The pass start's one walk of the store: its frames as the frames' own listing names them,
    // with or without the key, and its JSON objects only with the key.
    let mut both = Root::new();
    both.frame(FrameRetentionClass::Default, None, None, true);
    let mut fake = both.answers();
    let json = object(&both, &mut fake);
    let mut retention = cleaner();
    let without = retention
        .list_store(&both.path, SETTINGS)
        .expect("the walk without the key");
    let with = retention
        .list_store(&both.path, with_days(1))
        .expect("the walk with the key");
    let frames = actingcommand_ledger::live_frame_ids(&both.path).expect("the frames' listing");
    assert_eq!(frames, both.live());
    assert_eq!((&without.frames, &with.frames), (&frames, &frames));
    assert!(without.json.is_empty(), "no JSON object without the key");
    assert_eq!(with.json, BTreeSet::from([json.id]));
    // A store that cannot be listed (a file where `artifacts` stands) fails the walk, with or
    // without the key, as it failed the frames' listing.
    let unlistable = Root::new();
    std::fs::write(unlistable.path.join("artifacts"), b"not a folder").expect("a file");
    actingcommand_ledger::live_frame_ids(&unlistable.path).expect_err("the frames' listing fails");
    for settings in [SETTINGS, with_days(1)] {
        cleaner()
            .list_store(&unlistable.path, settings)
            .expect_err("the walk fails");
    }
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

    // The age shortened to one day at a pass start does not make the young object due then: it is
    // examined again when it is one day old by its ingestion time (under two hours old now, it is
    // not asked about and stays); at one day old it is examined and goes.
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
    start(
        &mut retention,
        &root,
        &mut fake,
        root.live(),
        next,
        settings,
    );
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
    // Nor when the key is cleared at a pass start and set again at the next: warned once per
    // process.
    let cleared = next + SWEEP_INTERVAL_MS;
    pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        cleared,
        SETTINGS,
        &mut warnings,
    );
    let again = cleared + SWEEP_INTERVAL_MS;
    pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        again,
        settings,
        &mut warnings,
    );
    between(
        &mut retention,
        &root,
        &mut fake,
        again,
        settings,
        &mut warnings,
    );
    assert!(fake.asked_diagnostics.is_empty(), "not asked about again");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(stuck.path.is_dir() && stuck.lock.is_file());
}

#[test]
fn diag_evict_a_failed_statement_d_asks_about_its_objects_again_at_the_next_pass_start() {
    let root = Root::new();
    let mut fake = root.answers();
    let ended = object(&root, &mut fake);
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
    // The examination's statement D fails: the round's error, not fatal; nothing is left to do
    // until the next pass start.
    fake.diagnostic_failures.push_back(DiagnosticFailure::Error);
    let error = quiet_round(&mut retention, &root, &mut fake, NOW, settings)
        .expect_err("a failed statement is the round's error");
    assert!(!error.is_fatal(), "{error:?}");
    assert!(!retention.diagnostics.has_work());
    assert_kept(&ended, "after the failed examination");

    // The next pass start asks about it again and the examination queues it; the re-check of the
    // round that would remove it fails, and the pass start after asks about it once more.
    let next = NOW + SWEEP_INTERVAL_MS;
    pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        next,
        settings,
        &mut warnings,
    );
    quiet_round(&mut retention, &root, &mut fake, next, settings).expect("the examination");
    assert_eq!(retention.diagnostics.queue.len(), 1);
    fake.diagnostic_failures.push_back(DiagnosticFailure::Error);
    quiet_round(&mut retention, &root, &mut fake, next, settings)
        .expect_err("a failed re-check is the round's error");
    assert!(!retention.diagnostics.has_work());
    assert_kept(&ended, "after the failed re-check");
    let last = next + SWEEP_INTERVAL_MS;
    pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        last,
        settings,
        &mut warnings,
    );
    between(
        &mut retention,
        &root,
        &mut fake,
        last,
        settings,
        &mut warnings,
    );
    assert_removed(&ended, "asked about again at the next pass start");
    assert_eq!(
        fake.asked_diagnostics,
        vec![
            (NOW, vec![ended.id]),
            (next, vec![ended.id]),
            (next, vec![ended.id]),
            (last, vec![ended.id]),
            (last, vec![ended.id]),
        ]
    );
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn diag_evict_a_statement_d_that_fails_or_does_not_answer_in_a_pass_leaves_the_frames_pass_whole() {
    for failure in [
        DiagnosticFailure::Error,
        DiagnosticFailure::Incomplete,
        DiagnosticFailure::Stopped,
    ] {
        let mut root = Root::new();
        let frames = (0..4)
            .map(|_| root.frame(FrameRetentionClass::Duplicate, Some(T0), None, true))
            .collect::<Vec<_>>();
        let mut fake = root.answers();
        let queued = object(&root, &mut fake);
        let settings = with_days(1);
        let mut retention = cleaner();
        let mut warnings = Vec::new();
        // A pass over no frame lists the object; a round between passes queues it.
        pass(
            &mut retention,
            &root,
            &mut fake,
            BTreeSet::new(),
            NOW,
            settings,
            &mut warnings,
        );
        quiet_round(&mut retention, &root, &mut fake, NOW, settings).expect("the examination");
        assert_eq!(retention.diagnostics.queue.len(), 1);

        // The next pass over four due frames: its round removes them, then re-checks the object
        // in the room they leave, and statement D does not answer.
        fake.diagnostic_failures.push_back(failure);
        let next = NOW + SWEEP_INTERVAL_MS;
        start(
            &mut retention,
            &root,
            &mut fake,
            root.live(),
            next,
            settings,
        );
        let ended = retention
            .round(
                &mut fake,
                &root.path,
                clock(next, 0),
                settings,
                &|| false,
                &mut |warning| panic!("no warning: {warning:?}"),
            )
            .expect("the objects' statement never fails the frames' round");
        let Some(PassEnd::Completed(report)) = ended else {
            panic!("{failure:?}: the frames' pass completes and prints its line");
        };
        assert_eq!(
            (report.frames, report.deleted, report.diagnostic_removed),
            (4, 4, 0),
            "{failure:?}"
        );
        for index in &frames {
            assert!(!root.object(*index).exists(), "{failure:?}: frame {index}");
        }
        assert_eq!(
            fake.asked_diagnostics.last(),
            Some(&(next, vec![queued.id])),
            "{failure:?}: re-checked at the round's clock"
        );
        assert_kept(&queued, "statement D did not answer for it");
        // A failed statement is held for the round to report as its error, not fatal; the others
        // are no error. A stopped statement puts the object back; a failed one or an index that
        // does not cover the ledger drops the work until the next pass start.
        assert_eq!(
            retention
                .take_diagnostic_failure()
                .map(|error| error.is_fatal()),
            (failure == DiagnosticFailure::Error).then_some(false),
            "{failure:?}"
        );
        assert_eq!(
            retention.diagnostics.has_work(),
            failure == DiagnosticFailure::Stopped,
            "{failure:?}"
        );
        between(
            &mut retention,
            &root,
            &mut fake,
            next,
            settings,
            &mut warnings,
        );
        let last = next + SWEEP_INTERVAL_MS;
        pass(
            &mut retention,
            &root,
            &mut fake,
            BTreeSet::new(),
            last,
            settings,
            &mut warnings,
        );
        between(
            &mut retention,
            &root,
            &mut fake,
            last,
            settings,
            &mut warnings,
        );
        assert_removed(&queued, "by a later round");
        assert!(warnings.is_empty(), "{failure:?}: {warnings:?}");
    }
}

#[test]
fn diag_evict_a_longer_age_whose_pass_start_failed_to_list_never_removes_by_the_shorter_one() {
    let root = Root::new();
    let mut fake = root.answers();
    // Ingested two days before `NOW`.
    let queued = object(&root, &mut fake);
    let mut retention = cleaner();
    let mut warnings = Vec::new();
    // At one day the object is due: examined and queued to be removed.
    pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        NOW,
        with_days(1),
        &mut warnings,
    );
    quiet_round(&mut retention, &root, &mut fake, NOW, with_days(1)).expect("the examination");
    assert_eq!(retention.diagnostics.queue.len(), 1);

    // The next pass start takes three days, and its walk of the store fails (a file where
    // `artifacts` stands).
    let unlistable = Root::new();
    std::fs::write(unlistable.path.join("artifacts"), b"not a folder").expect("a file");
    let next = NOW + SWEEP_INTERVAL_MS;
    retention
        .list_store(&unlistable.path, with_days(3))
        .expect_err("the walk fails");
    // A round that re-checks the queued object still does so at three days: it stays.
    quiet_round(&mut retention, &root, &mut fake, next, with_days(3)).expect("the re-check");
    assert_eq!(
        fake.asked_diagnostics.last(),
        Some(&(next, vec![queued.id]))
    );
    assert_kept(&queued, "two days old at an age of three days");
    assert!(!retention.diagnostics.has_work());

    // Three days after its ingestion time it goes.
    let aged = T0 + 3 * DAY_MS;
    pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        aged,
        with_days(3),
        &mut warnings,
    );
    between(
        &mut retention,
        &root,
        &mut fake,
        aged,
        with_days(3),
        &mut warnings,
    );
    assert_removed(&queued, "at three days");
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn diag_evict_an_object_its_removals_recheck_finds_kept_for_good_stays_and_is_not_asked_again() {
    let root = Root::new();
    let mut fake = root.answers();
    let referenced = object(&root, &mut fake);
    let lab = object(&root, &mut fake);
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
    quiet_round(&mut retention, &root, &mut fake, NOW, settings).expect("the examination");
    assert_eq!(
        retention.diagnostics.queue.len(),
        2,
        "both answered `remove` at the examination"
    );
    // Before the round that removes them, a fact publishes one as its content and a Lab use
    // reaches the other's run.
    fake.diagnostics
        .get_mut(&referenced.id)
        .expect("the referenced object")
        .referenced = true;
    fake.diagnostics
        .get_mut(&lab.id)
        .expect("the Lab object")
        .lab = true;
    let removal = NOW + 1_000;
    between(
        &mut retention,
        &root,
        &mut fake,
        removal,
        settings,
        &mut warnings,
    );
    let mut rechecked = fake.asked_diagnostics.last().expect("the re-check").clone();
    rechecked.1.sort();
    let mut both = vec![referenced.id, lab.id];
    both.sort();
    assert_eq!(
        rechecked,
        (removal, both),
        "re-checked at the round's clock"
    );
    assert_kept(&referenced, "an index row names it at the re-check");
    assert_kept(&lab, "its run is in a Lab scope at the re-check");
    // Kept for good: no later pass start asks about them.
    fake.asked_diagnostics.clear();
    let next = NOW + SWEEP_INTERVAL_MS;
    pass(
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
    assert!(fake.asked_diagnostics.is_empty());
    assert_kept(&referenced, "named by an index row");
    assert_kept(&lab, "of a Lab run");
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn diag_evict_maintain_keeps_the_pass_query_while_objects_wait_and_drops_it_after() {
    let temp = tempfile::tempdir().expect("state root");
    let ledger = formal_writer(temp.path());
    let fingerprinter =
        Sha256SecretFingerprinter::new(b"gate-diag-evict-fixture").expect("fingerprinter");
    let ids = IdentifierIssuer::new().expect("issuer");
    let owner = *ids.mint_owner_epoch().expect("owner").transport();
    let fixture = Fixture {
        ledger: &ledger,
        fingerprinter: &fingerprinter,
        ids: &ids,
        owner,
        instance: ids.mint_instance_id().expect("instance"),
    };
    let artifacts = artifact_store(temp.path(), &ids, owner);
    fixture.record_owner();
    // A JSON object of the live store that this ledger has no record of.
    let stranger = *ids.mint_artifact_id().expect("artifact").transport();
    let path = artifacts.root().join("artifacts").join("ab").join(format!(
        "{}.json",
        crate::failure_identity::identifier_text(&stranger)
    ));
    std::fs::create_dir_all(path.parent().expect("shard")).expect("shard folder");
    std::fs::write(&path, b"{}").expect("a JSON object");
    // One call of the performance loop, a minute apart on the monotonic clock.
    let round = |retention: &mut FrameRetention, call: u64, settings: CleanerSettings| {
        retention
            .maintain(
                &ledger,
                artifacts.root(),
                round_clock(call),
                settings,
                Arc::new(|| false),
                &|| false,
                &mut |warning| panic!("no warning: {warning:?}"),
            )
            .expect("every round returns Ok")
    };

    // The first call starts a pass, which lists the object and, with no frame, completes: the
    // pass's query stays for the objects' work between passes.
    let settings = with_days(1);
    let mut retention = cleaner();
    let first = round(&mut retention, 0, settings);
    assert!(matches!(first, Some(PassEnd::Completed(_))), "{first:?}");
    assert!(retention.pass.is_none());
    assert!(retention.query.is_some(), "kept while objects wait");
    assert_eq!(
        retention
            .diagnostics
            .examine
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![stranger]
    );
    // A minute later, between passes, statement D on that query gives the object no row: nothing
    // is left to do, and the query goes.
    assert_eq!(round(&mut retention, 1, settings), None);
    assert!(retention.query.is_none(), "no query is held without work");
    assert!(retention.diagnostics.unanswered.contains_key(&stranger));
    assert!(path.is_file(), "an object this ledger does not know stays");
    // The key cleared at the next pass start drops the work and its memory; the pass keeps its
    // query only while it runs.
    for call in 11..20 {
        round(&mut retention, call, SETTINGS);
        if retention.pass.is_none() {
            break;
        }
    }
    assert!(retention.pass.is_none(), "the pass completes");
    assert!(retention.query.is_none());
    assert!(retention.diagnostics.max_age_ms.is_none());
    assert!(retention.diagnostics.unanswered.is_empty());
    // Without the key a completed pass keeps no query, and lists no JSON object.
    let mut plain = cleaner();
    round(&mut plain, 0, SETTINGS);
    assert!(plain.pass.is_none() && plain.query.is_none());
    assert!(plain.diagnostics.examine.is_empty());
    assert!(path.is_file());
    ledger
        .check_writer_health()
        .expect("the writer stays healthy");
}

/// An ended run's diagnostic an hour old at `NOW`, with its run.
fn young_object(root: &Root, fake: &mut Fake) -> (Object, RunId) {
    let run = *root.ids.mint_run_id().expect("run").transport();
    (
        object_at(root, fake, NOW - 3_600_000, Some(run), false),
        run,
    )
}

/// The object as statement D reads it, for a test to change.
fn known<'a>(fake: &'a mut Fake, object: &Object) -> &'a mut FakeDiagnostic {
    fake.diagnostics
        .get_mut(&object.id)
        .expect("an object statement D knows")
}

/// A read confirmation of `run`, recorded after its `object` was whole: statement D reads it, and
/// the next statement C names it.
fn confirm(fake: &mut Fake, object: &Object, run: RunId) {
    known(fake, object).confirmed = true;
    fake.changes.confirmed_runs.insert(run);
}

/// A pass over no frame at `now` and, between passes, its diagnostic work to the end; no warning.
/// The objects statement D was asked about, in id order, each time it was asked; the pass's line.
fn whole_pass(
    retention: &mut FrameRetention,
    root: &Root,
    fake: &mut Fake,
    now: u64,
    settings: CleanerSettings,
) -> (Vec<ArtifactId>, Option<SweepReport>) {
    fake.asked_diagnostics.clear();
    let mut warnings = Vec::new();
    let report = pass(
        retention,
        root,
        fake,
        BTreeSet::new(),
        now,
        settings,
        &mut warnings,
    );
    between(retention, root, fake, now, settings, &mut warnings);
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut objects = asked(fake);
    objects.sort();
    (objects, report)
}

/// `objects` in id order, each twice: asked about at the examination and at the re-check of the
/// round that removes them.
fn asked_twice(objects: &[&Object]) -> Vec<ArtifactId> {
    let mut ids = objects
        .iter()
        .flat_map(|object| [object.id, object.id])
        .collect::<Vec<_>>();
    ids.sort();
    ids
}

#[test]
fn viewed_diag_a_confirmed_runs_object_goes_at_the_next_pass_and_no_other_is_touched() {
    let root = Root::new();
    let mut fake = root.answers();
    let (viewed, viewed_run) = young_object(&root, &mut fake);
    let (unviewed, _) = young_object(&root, &mut fake);
    let (lab_viewed, lab_viewed_run) = young_object(&root, &mut fake);
    let (lab_unviewed, _) = young_object(&root, &mut fake);
    let (referenced, referenced_run) = young_object(&root, &mut fake);
    known(&mut fake, &lab_viewed).lab = true;
    known(&mut fake, &lab_unviewed).lab = true;
    known(&mut fake, &referenced).referenced = true;
    let settings = with_days(2);
    let mut retention = cleaner();
    let all = [&viewed, &unviewed, &lab_viewed, &lab_unviewed, &referenced];
    let (first, _) = whole_pass(&mut retention, &root, &mut fake, NOW, settings);
    assert_eq!(first.len(), all.len(), "each is examined once");
    for object in all {
        assert_kept(object, "nobody confirmed its run");
    }

    // The runs of three are confirmed: the next pass asks about the one that waits for it, and it
    // goes with its lock. A Lab run's and the one an index row names stay, and are not asked about.
    confirm(&mut fake, &viewed, viewed_run);
    confirm(&mut fake, &lab_viewed, lab_viewed_run);
    confirm(&mut fake, &referenced, referenced_run);
    let second = NOW + SWEEP_INTERVAL_MS;
    let (looked, _) = whole_pass(&mut retention, &root, &mut fake, second, settings);
    assert_eq!(looked, asked_twice(&[&viewed]));
    assert_removed(&viewed, "its run was confirmed");
    for (object, what) in [
        (&unviewed, "younger than the age, its run not confirmed"),
        (&lab_viewed, "a Lab run's, confirmed"),
        (&lab_unviewed, "a Lab run's, not confirmed"),
        (&referenced, "an index row names it"),
    ] {
        assert_kept(object, what);
    }

    // Nothing more is recorded: nothing is asked about, and the line counts the one.
    fake.changes = FrameChanges::default();
    let third = second + SWEEP_INTERVAL_MS;
    let (looked, report) = whole_pass(&mut retention, &root, &mut fake, third, settings);
    assert!(looked.is_empty(), "nothing has changed");
    let report = report.expect("a pass after a removal prints its line");
    assert_eq!(
        (report.diagnostic_examined, report.diagnostic_removed),
        (1, 1)
    );

    // At its age the young one goes as before; the Lab runs' have none.
    let aged = NOW + 2 * DAY_MS;
    let (looked, _) = whole_pass(&mut retention, &root, &mut fake, aged, settings);
    assert_eq!(looked, asked_twice(&[&unviewed]));
    assert_removed(&unviewed, "at its age");
    assert_kept(&lab_viewed, "a Lab run's, confirmed");
    assert_kept(&lab_unviewed, "a Lab run's, not confirmed");
    assert_kept(&referenced, "an index row names it");
}

#[test]
fn viewed_diag_a_confirmed_run_that_goes_on_keeps_its_object_until_it_ends() {
    let root = Root::new();
    let mut fake = root.answers();
    let (object, run) = young_object(&root, &mut fake);
    known(&mut fake, &object).ended = false;
    let settings = with_days(2);
    let mut retention = cleaner();
    whole_pass(&mut retention, &root, &mut fake, NOW, settings);
    confirm(&mut fake, &object, run);
    let second = NOW + SWEEP_INTERVAL_MS;
    let (looked, _) = whole_pass(&mut retention, &root, &mut fake, second, settings);
    assert_eq!(looked, vec![object.id], "asked about once: its run goes on");
    assert_kept(&object, "its run goes on");
    fake.changes = FrameChanges::default();
    let third = second + SWEEP_INTERVAL_MS;
    let (looked, _) = whole_pass(&mut retention, &root, &mut fake, third, settings);
    assert!(looked.is_empty(), "it waits for the end of its run");
    assert_kept(&object, "its run goes on");

    known(&mut fake, &object).ended = true;
    fake.changes.runs.insert(run);
    let fourth = third + SWEEP_INTERVAL_MS;
    let (looked, _) = whole_pass(&mut retention, &root, &mut fake, fourth, settings);
    assert_eq!(looked, asked_twice(&[&object]));
    assert_removed(&object, "its run ended, long before its age");
}

#[test]
fn viewed_diag_a_confirmation_is_not_lost_to_a_failed_statement_or_an_uncompleted_pass() {
    // Statement D fails for the object statement C just named: C names it no more, and the next
    // pass start asks about it all the same.
    let root = Root::new();
    let mut fake = root.answers();
    let (object, run) = young_object(&root, &mut fake);
    let settings = with_days(2);
    let mut retention = cleaner();
    whole_pass(&mut retention, &root, &mut fake, NOW, settings);
    confirm(&mut fake, &object, run);
    let second = NOW + SWEEP_INTERVAL_MS;
    pass(
        &mut retention,
        &root,
        &mut fake,
        BTreeSet::new(),
        second,
        settings,
        &mut Vec::new(),
    );
    fake.diagnostic_failures.push_back(DiagnosticFailure::Error);
    quiet_round(&mut retention, &root, &mut fake, second, settings)
        .expect_err("a failed statement is the round's error");
    assert_kept(&object, "after the failed statement");
    fake.changes = FrameChanges::default();
    let third = second + SWEEP_INTERVAL_MS;
    let (looked, _) = whole_pass(&mut retention, &root, &mut fake, third, settings);
    assert_eq!(looked, asked_twice(&[&object]));
    assert_removed(&object, "asked about again at the next pass start");

    // The process's first pass ends without completing, and its objects are examined all the same;
    // the confirmation comes then. The next pass has no head for statement C and asks about both
    // young objects.
    let mut root = Root::new();
    root.frame(FrameRetentionClass::Default, None, None, true);
    let mut fake = root.answers();
    let (viewed, viewed_run) = young_object(&root, &mut fake);
    let (unviewed, _) = young_object(&root, &mut fake);
    let mut retention = cleaner();
    start(&mut retention, &root, &mut fake, root.live(), NOW, settings);
    fake.incomplete = true;
    let ended = retention
        .round(
            &mut fake,
            &root.path,
            clock(NOW, 0),
            settings,
            &|| false,
            &mut |warning| panic!("no warning: {warning:?}"),
        )
        .expect("the round");
    assert_eq!(ended, Some(PassEnd::Skipped), "the pass does not complete");
    fake.incomplete = false;
    between(
        &mut retention,
        &root,
        &mut fake,
        NOW,
        settings,
        &mut Vec::new(),
    );
    assert_kept(&viewed, "nobody confirmed its run yet");
    confirm(&mut fake, &viewed, viewed_run);
    let (looked, _) = whole_pass(&mut retention, &root, &mut fake, second, settings);
    assert!(fake.asked_changes.is_empty(), "no pass had completed");
    let mut expected = asked_twice(&[&viewed]);
    expected.push(unviewed.id);
    expected.sort();
    assert_eq!(looked, expected);
    assert_removed(&viewed, "its run was confirmed");
    assert_kept(&unviewed, "younger than the age, its run not confirmed");
}

#[test]
fn viewed_diag_without_the_key_a_confirmed_runs_object_stays() {
    let root = Root::new();
    let mut fake = root.answers();
    let (viewed, viewed_run) = young_object(&root, &mut fake);
    let (lab, lab_run) = young_object(&root, &mut fake);
    known(&mut fake, &lab).lab = true;
    let mut retention = cleaner();
    whole_pass(&mut retention, &root, &mut fake, NOW, SETTINGS);
    confirm(&mut fake, &viewed, viewed_run);
    confirm(&mut fake, &lab, lab_run);
    let second = NOW + SWEEP_INTERVAL_MS;
    let (looked, _) = whole_pass(&mut retention, &root, &mut fake, second, SETTINGS);
    assert!(looked.is_empty(), "statement D never runs");
    assert_kept(&viewed, "without the key");
    assert_kept(&lab, "without the key");

    // The key set later finds the confirmed one at the first pass start that takes it, whatever its
    // days; the Lab run's, confirmed as long ago, is asked about once and stays.
    fake.changes = FrameChanges::default();
    let third = second + SWEEP_INTERVAL_MS;
    let (looked, _) = whole_pass(&mut retention, &root, &mut fake, third, with_days(3_650));
    let mut expected = asked_twice(&[&viewed]);
    expected.push(lab.id);
    expected.sort();
    assert_eq!(looked, expected);
    assert_removed(&viewed, "its run was confirmed");
    assert_kept(&lab, "a Lab run's, confirmed before the key was set");
}

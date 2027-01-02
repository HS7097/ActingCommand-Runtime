// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285, ledger holds, the frame cleaner's half (since 0.12.206; `contracts/ledger-store.md`,
//! "Ledger holds"): on the fake ledger query of `tests.rs` and on real files in a temporary state root.
//! - a: a held run keeps its live frames whose removal is due, its kept frame past its age and its
//!   diagnostic JSON object, while those of another run go in the same pass and its own evidence frame
//!   is moved into `kept\` all the same; what stays is not asked about again and the pass's line counts
//!   it; once the hold is gone, the next pass removes every one of them.
//! - b: a held range of one application keeps what it recorded in that time, and every run of it that
//!   touches the range whole, at all three removals; nothing of another application, and nothing that
//!   lies outside.
//! - c: a row that does not read whole holds as far as it reads, and a record that is no list leaves the
//!   holds of before in effect: neither stops the removal of what no hold keeps.
//! - d: a run whose records cannot be read now, and a kept frame of no run whose own record cannot, leave
//!   their own file to the next pass, which removes it; the others go in the same pass, a kept frame of a
//!   run by its run's records alone, and the round has the failure to report.
//! - e: on a formal writer ledger and its real query, a range by time keeps the frame captured in it.
//! - f: a hold added asks about no kept file again; one let go has all of them examined, and only what no
//!   other hold keeps takes a place in the queue, a run's records read once for all its files.

use super::gate_diag_evict::{Object, assert_kept, assert_removed, between, object_at, with_days};
use super::gate_h5g13::{
    CAPTURED, Fixture, SETTINGS as FORMAL, artifact_store, formal_writer, round_clock,
};
use super::*;
use actingcommand_contract::{FactScalar, LedgerHeld, LedgerHold, LedgerHoldReason};
use actingcommand_ledger::Sha256SecretFingerprinter;

const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;

fn hold(name: &str, held: LedgerHeld) -> LedgerHold {
    LedgerHold {
        name: name.to_owned(),
        held,
        reason: LedgerHoldReason::new("looked at later").expect("a reason"),
        marked_by: "lab".to_owned(),
        marked_at_unix_ms: T0,
    }
}

/// The holds as the host reads them from the fact's rows.
fn held(holds: &[LedgerHold]) -> LedgerHolds {
    let rows = holds
        .iter()
        .map(|hold| hold.to_row().expect("the hold's row"))
        .collect::<Vec<_>>();
    let read = LedgerHolds::of_rows(&rows);
    assert!(read.unread.is_empty(), "{read:?}");
    read
}

fn run_of(root: &Root) -> RunId {
    *root.ids.mint_run_id().expect("run").transport()
}

/// A live default frame of `run` captured at `at`, due since it was.
fn due_frame(root: &mut Root, at: u64, run: Option<RunId>) -> usize {
    let index = root.frame_at(FrameRetentionClass::Default, at, Some(at), None, true);
    root.frames[index].frame.run_id = run;
    index
}

/// An evidence frame of `run` captured at `at` whose file is in `kept\` already.
fn kept_frame(root: &mut Root, at: u64, run: Option<RunId>) -> usize {
    let index = root.frame_at(
        FrameRetentionClass::Error,
        at,
        None,
        Some(ERROR_LEAF),
        false,
    );
    root.frames[index].frame.run_id = run;
    let path = root.kept(index);
    std::fs::create_dir_all(path.parent().expect("the leaf")).expect("the kept folder");
    std::fs::write(&path, b"kept").expect("the kept file");
    index
}

/// One whole pass over what the live store and `kept\` have now, then the diagnostic work between
/// passes until none is left; the pass's line, if printed.
fn pass(retention: &mut FrameRetention, root: &Root, fake: &mut Fake) -> Option<SweepReport> {
    let settings = with_days(1);
    let listed = retention
        .list_store(&root.path, settings)
        .expect("the live store is listed");
    let started = retention
        .begin_pass(
            fake,
            listed.frames,
            root.kept_listing(),
            clock(NOW, 0),
            settings,
        )
        .expect("a pass begins");
    assert_eq!(started, PassStart::Started);
    retention.begin_diagnostics(&listed.json, clock(NOW, 0), settings);
    let mut ended = None;
    for _ in 0..100 {
        if retention.pass.is_none() {
            break;
        }
        ended = retention
            .round(
                fake,
                &root.path,
                clock(NOW, 0),
                settings,
                &|| false,
                &mut |warning| panic!("no warning: {warning:?}"),
            )
            .expect("a round of files that can all be removed");
    }
    assert!(retention.pass.is_none(), "the pass ends within 100 rounds");
    let mut warnings = Vec::new();
    between(retention, root, fake, NOW, settings, &mut warnings);
    assert!(warnings.is_empty(), "{warnings:?}");
    ended.map(|ended| match ended {
        PassEnd::Completed(report) => report,
        PassEnd::Skipped => panic!("the fake covers the ledger"),
    })
}

/// What was asked of statements L, K and D so far.
fn asked(fake: &Fake) -> BTreeSet<ArtifactId> {
    let live = fake.asked_live.iter().flat_map(|(_, ids)| ids);
    let kept = fake.asked_kept.iter().flatten();
    let objects = fake.asked_diagnostics.iter().flat_map(|(_, ids)| ids);
    live.chain(kept).chain(objects).copied().collect()
}

fn forget_asked(fake: &mut Fake) {
    fake.asked_live.clear();
    fake.asked_kept.clear();
    fake.asked_diagnostics.clear();
}

#[test]
fn r6_cleaner_a_a_held_run_keeps_all_three_kinds_of_file_until_it_is_released() {
    let mut root = Root::new();
    let (run, other) = (run_of(&root), run_of(&root));
    let old = NOW - 20 * DAY_MS;
    let due = due_frame(&mut root, T0, Some(run));
    let due_of_another = due_frame(&mut root, T0, Some(other));
    let duplicate = root.frame(FrameRetentionClass::Duplicate, Some(T0), None, true);
    root.frames[duplicate].frame.run_id = Some(run);
    let evidence = root.frame(FrameRetentionClass::Error, None, Some(ERROR_LEAF), true);
    root.frames[evidence].frame.run_id = Some(run);
    let expired = kept_frame(&mut root, old, Some(run));
    let expired_of_another = kept_frame(&mut root, old, Some(other));
    let mut fake = root.answers();
    let diagnostic = object_at(&root, &mut fake, T0, Some(run), false);
    let diagnostic_of_another = object_at(&root, &mut fake, T0, Some(other), false);

    let mut retention = cleaner();
    assert_eq!(retention.holds_read_at(), None);
    retention.take_holds(
        Some(1),
        held(&[hold("trial", LedgerHeld::Run { run_id: run })]),
    );
    assert_eq!(retention.holds_read_at(), Some(1));
    let first = pass(&mut retention, &root, &mut fake).expect("the first pass prints its line");
    // The two live frames and the kept one; the diagnostic is asked about once the pass ended.
    assert_eq!((first.held, first.held_now), (3, 3), "{first:?}");
    assert_eq!((first.deleted, first.moved), (2, 1), "{first:?}");
    for (what, stays) in [("due", due), ("duplicate", duplicate)] {
        assert!(root.object(stays).is_file(), "the held run's {what} frame");
    }
    assert!(root.kept(expired).is_file(), "the held run's kept frame");
    assert_kept(&diagnostic, "the held run's diagnostic");
    assert!(!root.object(due_of_another).exists());
    assert!(!root.kept(expired_of_another).exists());
    assert_removed(&diagnostic_of_another, "the other run's diagnostic");
    // A move is no removal.
    assert!(!root.object(evidence).exists());
    assert!(root.kept(evidence).is_file());
    // A hold of a run asks for no record of the run.
    assert!(fake.asked_spans.is_empty());

    // While the hold is there, the next pass asks about none of them, and its line counts them.
    forget_asked(&mut fake);
    let second = pass(&mut retention, &root, &mut fake).expect("a diagnostic went since");
    assert_eq!((second.held, second.held_now), (1, 4), "{second:?}");
    assert!(
        second.to_string().ends_with(" held=1 held_now=4"),
        "{second}"
    );
    let stays = [
        root.id(due),
        root.id(duplicate),
        root.id(expired),
        diagnostic.id,
    ];
    let again = asked(&fake);
    assert!(stays.iter().all(|id| !again.contains(id)), "{again:?}");
    // The same holds, recorded anew with another hold's coming and going, change nothing of that.
    retention.take_holds(
        Some(2),
        held(&[hold("trial", LedgerHeld::Run { run_id: run })]),
    );
    forget_asked(&mut fake);
    assert_eq!(pass(&mut retention, &root, &mut fake), None);
    let again = asked(&fake);
    assert!(stays.iter().all(|id| !again.contains(id)), "{again:?}");
    assert!(root.object(due).is_file() && root.kept(expired).is_file());

    // Released: the next pass removes them by the rules there were all along.
    retention.take_holds(Some(3), LedgerHolds::default());
    let last = pass(&mut retention, &root, &mut fake).expect("a pass that removes");
    assert_eq!((last.deleted, last.held, last.held_now), (3, 0, 0));
    assert!(!last.to_string().contains("held"), "{last}");
    assert!(!root.object(due).exists() && !root.object(duplicate).exists());
    assert!(!root.kept(expired).exists());
    assert_removed(&diagnostic, "the released run's diagnostic");
    assert!(root.kept(evidence).is_file(), "15 days are not over");
}

#[test]
fn r6_cleaner_b_a_held_range_keeps_one_applications_time_and_the_runs_that_touch_it_whole() {
    let mut root = Root::new();
    let application = root.instance;
    let elsewhere = *root.ids.mint_instance_id().expect("instance").transport();
    let (inside, before) = (T0 + MINUTE_MS, T0 - HOUR_MS);
    let range = LedgerHeld::Range {
        instance_id: Some(application),
        from_sequence: 100,
        to_sequence: 200,
        from_unix_ms: T0,
        to_unix_ms: T0 + HOUR_MS,
    };
    // A run that ends with the range's first record, one that ends right before it, and one of the
    // other application in the middle of it.
    let (touching, earlier, theirs) = (run_of(&root), run_of(&root), run_of(&root));
    let spans = [
        (touching, (90, 100), application),
        (earlier, (10, 99), application),
        (theirs, (120, 130), elsewhere),
    ];

    let mut stays = vec![
        due_frame(&mut root, inside, None),
        due_frame(&mut root, before, Some(touching)),
    ];
    let mut goes = vec![
        due_frame(&mut root, before, None),
        due_frame(&mut root, before, Some(earlier)),
    ];
    let of_elsewhere = due_frame(&mut root, inside, Some(theirs));
    root.frames[of_elsewhere].frame.instance_id = elsewhere;
    goes.push(of_elsewhere);
    // The same three ways for the kept frames, whose range lies as far back as their age.
    let old = 20 * DAY_MS;
    let old_range = LedgerHeld::Range {
        instance_id: Some(application),
        from_sequence: 100,
        to_sequence: 200,
        from_unix_ms: T0 - old,
        to_unix_ms: T0 - old + HOUR_MS,
    };
    let kept_inside = kept_frame(&mut root, inside - old, None);
    let kept_touching = kept_frame(&mut root, before - old, Some(touching));
    let kept_earlier = kept_frame(&mut root, before - old, Some(earlier));
    let kept_elsewhere = kept_frame(&mut root, inside - old, None);
    root.frames[kept_elsewhere].frame.instance_id = elsewhere;
    stays.extend([kept_inside, kept_touching]);
    goes.extend([kept_earlier, kept_elsewhere]);

    let mut fake = root.answers();
    for (run, (first_sequence, last_sequence), instance_id) in spans {
        fake.spans.insert(
            run,
            LedgerRunSpan {
                first_sequence,
                last_sequence,
                instance_id: Some(instance_id),
            },
        );
    }
    // A diagnostic names no application: its run's records do. One whose run has none of them is
    // anybody's.
    let nobodys = run_of(&root);
    let objects: [(Object, bool); 4] = [
        (
            object_at(&root, &mut fake, before, Some(touching), false),
            true,
        ),
        (
            object_at(&root, &mut fake, inside, Some(nobodys), false),
            true,
        ),
        (
            object_at(&root, &mut fake, before, Some(earlier), false),
            false,
        ),
        (
            object_at(&root, &mut fake, inside, Some(theirs), false),
            false,
        ),
    ];

    let mut retention = cleaner();
    retention.take_holds(
        Some(1),
        held(&[hold("evening", range), hold("three-weeks-ago", old_range)]),
    );
    let report = pass(&mut retention, &root, &mut fake).expect("the first pass prints its line");
    assert_eq!(report.held, stays.len() as u64, "{report:?}");
    assert_eq!(report.deleted, goes.len() as u64, "{report:?}");
    let there = |index: usize| {
        if root.frames[index].folder.is_some() {
            root.kept(index).is_file()
        } else {
            root.object(index).is_file()
        }
    };
    for index in stays {
        assert!(there(index), "frame {index} is held");
    }
    for index in goes {
        assert!(!there(index), "frame {index} is nobody's to keep");
    }
    for (index, (object, held)) in objects.iter().enumerate() {
        if *held {
            assert_kept(object, &format!("object {index}"));
        } else {
            assert_removed(object, &format!("object {index}"));
        }
    }
}

#[test]
fn r6_cleaner_c_a_hold_that_does_not_read_keeps_what_it_says_and_stops_nothing_else() {
    let mut root = Root::new();
    let (run, other) = (run_of(&root), run_of(&root));
    let kept_by_it = due_frame(&mut root, T0, Some(run));
    let free = due_frame(&mut root, T0, Some(other));
    // One row with a member this build does not know, and one that says nothing but its name.
    let mut newer = hold("newer", LedgerHeld::Run { run_id: run })
        .to_row()
        .expect("the hold's row");
    newer.insert("until".to_owned(), FactScalar::Integer(1));
    let nameless = BTreeMap::from([("name".to_owned(), FactScalar::String("empty".to_owned()))]);
    let holds = LedgerHolds::of_rows(&[newer, nameless]);
    assert_eq!((holds.holds.len(), holds.unread.len()), (0, 2));

    let mut retention = cleaner();
    retention.take_holds(Some(1), holds);
    let mut fake = root.answers();
    let first = pass(&mut retention, &root, &mut fake).expect("the first pass prints its line");
    assert_eq!((first.held, first.deleted), (1, 1), "{first:?}");
    assert!(root.object(kept_by_it).is_file(), "the run the row names");
    assert!(!root.object(free).exists(), "no row says anything of it");

    // A record that is no list: what was held stays held, and what is not goes as before.
    retention.keep_holds(Some(2));
    assert_eq!(retention.holds_read_at(), Some(2));
    let later = due_frame(&mut root, T0, Some(other));
    let of_the_run = due_frame(&mut root, T0, Some(run));
    let mut fake = root.answers();
    let second = pass(&mut retention, &root, &mut fake).expect("a pass that removes");
    assert_eq!(
        (second.held, second.held_now, second.deleted),
        (1, 2, 1),
        "{second:?}"
    );
    assert!(!root.object(later).exists());
    assert!(root.object(kept_by_it).is_file() && root.object(of_the_run).is_file());
}

#[test]
fn r6_cleaner_d_a_run_that_cannot_be_read_now_keeps_its_own_file_to_the_next_pass_only() {
    let mut root = Root::new();
    let (unread, read) = (run_of(&root), run_of(&root));
    let before = T0 - HOUR_MS;
    let waits = due_frame(&mut root, before, Some(unread));
    let goes = due_frame(&mut root, before, Some(read));
    // Of two kept frames neither's own record can be read; only the one of no run asks for it.
    let old = before - 20 * DAY_MS;
    let kept_waits = kept_frame(&mut root, old, None);
    let kept_goes = kept_frame(&mut root, old, Some(read));
    let mut fake = root.answers();
    for run in [unread, read] {
        fake.spans.insert(
            run,
            LedgerRunSpan {
                first_sequence: 10,
                last_sequence: 20,
                instance_id: Some(root.instance),
            },
        );
    }
    fake.unread_spans.insert(unread);
    fake.unread_frames
        .extend([root.id(kept_waits), root.id(kept_goes)]);
    let object = object_at(&root, &mut fake, before, Some(unread), false);

    let mut retention = cleaner();
    retention.take_holds(
        Some(1),
        held(&[hold(
            "evening",
            LedgerHeld::Range {
                instance_id: Some(root.instance),
                from_sequence: 100,
                to_sequence: 200,
                from_unix_ms: T0,
                to_unix_ms: T0 + HOUR_MS,
            },
        )]),
    );
    let first = pass(&mut retention, &root, &mut fake).expect("the first pass prints its line");
    assert_eq!((first.deleted, first.held), (2, 0), "{first:?}");
    assert!(!root.object(goes).exists(), "the others go all the same");
    assert!(root.object(waits).is_file());
    assert!(
        !root.kept(kept_goes).exists(),
        "the records of its run say whose it is"
    );
    assert!(root.kept(kept_waits).is_file());
    assert_kept(&object, "the run that cannot be read");
    let failure = retention
        .take_diagnostic_failure()
        .expect("the round has it to report");
    assert!(!failure.is_fatal(), "{failure:?}");

    fake.unread_spans.clear();
    fake.unread_frames.clear();
    let second = pass(&mut retention, &root, &mut fake).expect("a pass that removes");
    assert_eq!((second.deleted, second.held_now), (2, 0), "{second:?}");
    assert!(!root.object(waits).exists() && !root.kept(kept_waits).exists());
    assert_removed(&object, "the run that reads again");
    assert!(retention.take_diagnostic_failure().is_none());
}

#[test]
fn r6_cleaner_f_a_hold_added_asks_nothing_again_and_one_released_queues_only_what_none_keeps() {
    const FRAMES: u64 = 40;
    let mut root = Root::new();
    let (long, trial) = (run_of(&root), run_of(&root));
    let before = T0 - HOUR_MS;
    // A run that began before the range and goes on into it, and one that ended long before.
    let of_long = (0..FRAMES)
        .map(|_| due_frame(&mut root, before, Some(long)))
        .collect::<Vec<_>>();
    let of_trial = due_frame(&mut root, before, Some(trial));
    let kept_of_long = kept_frame(&mut root, before - 20 * DAY_MS, Some(long));
    let mut fake = root.answers();
    for (run, first_sequence, last_sequence) in [(long, 90, 150), (trial, 10, 20)] {
        fake.spans.insert(
            run,
            LedgerRunSpan {
                first_sequence,
                last_sequence,
                instance_id: Some(root.instance),
            },
        );
    }
    let object = object_at(&root, &mut fake, before, Some(long), false);
    let evening = hold(
        "evening",
        LedgerHeld::Range {
            instance_id: None,
            from_sequence: 100,
            to_sequence: 200,
            from_unix_ms: T0,
            to_unix_ms: T0 + HOUR_MS,
        },
    );
    let of_the_trial = hold("trial", LedgerHeld::Run { run_id: trial });
    let elsewhere = hold(
        "elsewhere",
        LedgerHeld::Run {
            run_id: run_of(&root),
        },
    );

    // The run's first file reads where its records lie; no other file of it does.
    let mut retention = cleaner();
    retention.take_holds(Some(1), held(&[evening.clone(), of_the_trial.clone()]));
    let first = pass(&mut retention, &root, &mut fake).expect("the first pass prints its line");
    assert_eq!((first.held, first.deleted), (FRAMES + 2, 0), "{first:?}");
    assert_eq!(fake.asked_spans, [long]);
    assert_eq!(retention.held_files(), FRAMES + 3, "and the diagnostic");

    // One hold more: nothing that is kept is asked about again.
    retention.take_holds(
        Some(2),
        held(&[evening.clone(), of_the_trial, elsewhere.clone()]),
    );
    forget_asked(&mut fake);
    let second = pass(&mut retention, &root, &mut fake).expect("a diagnostic was kept since");
    assert_eq!(second.held_now, FRAMES + 3, "{second:?}");
    assert!(asked(&fake).is_empty());

    // One let go: its frame alone is queued and removed, in the pass's one round; what another hold
    // keeps is settled as it is examined, its run's records not read again.
    retention.take_holds(Some(3), held(&[evening, elsewhere.clone()]));
    let third = pass(&mut retention, &root, &mut fake).expect("a pass that removes");
    assert_eq!(
        (third.frames, third.deleted, third.rounds),
        (1, 1, 1),
        "{third:?}"
    );
    assert_eq!(fake.asked_spans, [long, trial]);
    assert!(!root.object(of_trial).exists());
    assert!(of_long.iter().all(|index| root.object(*index).is_file()));
    assert!(root.kept(kept_of_long).is_file());
    assert_kept(&object, "the long run's diagnostic");
    assert_eq!(retention.held_files(), FRAMES + 2);

    // The range let go as well: nothing of the run is kept any more.
    retention.take_holds(Some(4), held(std::slice::from_ref(&elsewhere)));
    let last = pass(&mut retention, &root, &mut fake).expect("a pass that removes");
    assert_eq!((last.deleted, last.held_now), (FRAMES + 1, 0), "{last:?}");
    assert!(of_long.iter().all(|index| !root.object(*index).exists()));
    assert!(!root.kept(kept_of_long).exists());
    assert_removed(&object, "the long run's diagnostic");
    assert_eq!(retention.held_files(), 0);
}

#[test]
fn r6_cleaner_e_on_a_formal_ledger_a_held_time_keeps_its_frame_until_it_is_released() {
    let temp = tempfile::tempdir().expect("state root");
    let ledger = formal_writer(temp.path());
    let fingerprinter = Sha256SecretFingerprinter::new(b"gate-285-r6-fixture").expect("secret");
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
    let frames =
        CAPTURED.map(|at| fixture.observe(&artifacts, at, format!("frame of {at}").as_bytes()));

    let mut retention = cleaner();
    let application = Some(*fixture.instance.transport());
    retention.take_holds(
        Some(1),
        held(&[hold(
            "one-second",
            LedgerHeld::Range {
                instance_id: application,
                // The sequences of a time nothing of this ledger was recorded at: the frame's time
                // alone keeps it.
                from_sequence: 1_000,
                to_sequence: 2_000,
                from_unix_ms: CAPTURED[1],
                to_unix_ms: CAPTURED[1],
            },
        )]),
    );
    // Passes an hour apart on the monotonic clock, each until it ends.
    let pass_from = |retention: &mut FrameRetention, first_round: u64| {
        for round in first_round..first_round + 8 {
            retention
                .maintain(
                    &ledger,
                    artifacts.root(),
                    round_clock(round),
                    FORMAL,
                    Arc::new(|| false),
                    &|| false,
                    &mut |warning| panic!("no warning: {warning:?}"),
                )
                .expect("every round returns Ok");
            if retention.pass.is_none() {
                return;
            }
        }
        panic!("the pass ends within 8 rounds");
    };
    pass_from(&mut retention, 0);
    let there = || frames.each_ref().map(|frame| frame.material.is_file());
    assert_eq!(there(), [false, true, false]);
    pass_from(&mut retention, 60);
    assert_eq!(there(), [false, true, false], "still held");
    retention.take_holds(None, LedgerHolds::default());
    pass_from(&mut retention, 120);
    assert_eq!(there(), [false; 3], "released");
    ledger
        .check_writer_health()
        .expect("the writer stays healthy");
}

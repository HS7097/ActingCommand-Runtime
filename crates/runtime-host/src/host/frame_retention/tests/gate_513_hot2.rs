// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #513 (`contracts/ledger-store.md`, "Frame cleaner"; since 0.12.197): the cleaner takes
//! the frame classes' two dedup switches at each pass start, on the fake ledger query of
//! `tests.rs`, which records the switches each statement L was asked with. A pass under way keeps
//! the switches it began with, its re-check before a removal included, whatever its rounds read; the
//! next pass takes the changed ones and asks about every live frame again, one that waited for its
//! decision age too; a pass with the same switches asks about none of them; changed back, the next
//! pass asks with the switches before.

use super::*;

/// The defaults: error windows on, Lab output off.
const ON: FrameRetentionSwitches = SETTINGS.switches;
const ERROR_OFF: FrameRetentionSwitches = FrameRetentionSwitches {
    dedup_error: false,
    dedup_lab: false,
};
const LAB_ON: FrameRetentionSwitches = FrameRetentionSwitches {
    dedup_error: true,
    dedup_lab: true,
};

/// One whole pass at `now` that begins with the switches `begun` while its rounds read `read`; the
/// switches its statements L were asked with, and the frames of the first one.
fn pass_with(
    retention: &mut FrameRetention,
    root: &Root,
    fake: &mut Fake,
    now: u64,
    begun: FrameRetentionSwitches,
    read: FrameRetentionSwitches,
) -> (Vec<FrameRetentionSwitches>, Vec<ArtifactId>) {
    let settings = |switches| CleanerSettings {
        switches,
        ..SETTINGS
    };
    fake.asked_live.clear();
    fake.asked_switches.clear();
    let started = retention
        .begin_pass(
            fake,
            root.live(),
            Vec::new(),
            clock(now, 0),
            settings(begun),
        )
        .expect("a pass begins");
    assert_eq!(started, PassStart::Started);
    for _ in 0..100 {
        retention
            .round(
                fake,
                &root.path,
                clock(now, 0),
                settings(read),
                &|| false,
                &mut |warning| panic!("the cleaner warns about no frame: {warning:?}"),
            )
            .expect("a round never fails here");
        if retention.pass.is_none() {
            let first = fake
                .asked_live
                .first()
                .map(|(_, frames)| frames.clone())
                .unwrap_or_default();
            return (fake.asked_switches.clone(), first);
        }
    }
    panic!("the pass ends within 100 rounds");
}

#[test]
fn hot2_a_pass_keeps_its_dedup_switches_and_the_next_one_takes_the_changed_ones() {
    let mut root = Root::new();
    // Settled, and a day before their decision age: two default frames; and a duplicate.
    let first = T0 + 2 * SETTLE_MS;
    let error_later = root.frame(
        FrameRetentionClass::Default,
        Some(T0 + DAY_MS),
        Some(ERROR_LEAF),
        true,
    );
    let ordinary = root.frame(FrameRetentionClass::Default, Some(T0 + DAY_MS), None, true);
    let duplicate = root.frame(FrameRetentionClass::Duplicate, None, None, true);
    let mut fake = root.answers();
    let mut retention = cleaner();

    // The switch turned off once the pass began: its examination and its re-check of the duplicate
    // are still asked with the switches it began with, and end as they would have.
    let (asked, frames) = pass_with(&mut retention, &root, &mut fake, first, ON, ERROR_OFF);
    assert_eq!(asked, [ON, ON]);
    assert_eq!(frames.len(), 3);
    assert!(!root.object(duplicate).exists(), "the duplicate is removed");
    assert!(root.object(error_later).exists() && root.object(ordinary).exists());
    assert_eq!(retention.switches(), ON);

    // The next pass takes it, and asks about the two frames whose age has not come: the one an error
    // window no longer drops is moved to its error folder.
    fake.frames
        .get_mut(&root.id(error_later))
        .expect("the frame")
        .class = FrameRetentionClass::Error;
    let second = first + SWEEP_INTERVAL_MS;
    let (asked, frames) = pass_with(
        &mut retention,
        &root,
        &mut fake,
        second,
        ERROR_OFF,
        ERROR_OFF,
    );
    assert_eq!(asked, [ERROR_OFF, ERROR_OFF]);
    assert_eq!(
        frames.into_iter().collect::<BTreeSet<_>>(),
        BTreeSet::from([root.id(error_later), root.id(ordinary)])
    );
    assert!(!root.object(error_later).exists() && root.kept(error_later).exists());

    // The same switches: nothing is asked again.
    let third = second + SWEEP_INTERVAL_MS;
    assert_eq!(
        pass_with(
            &mut retention,
            &root,
            &mut fake,
            third,
            ERROR_OFF,
            ERROR_OFF
        ),
        (Vec::new(), Vec::new())
    );

    // Changed back, and the Lab output's switch: each at the next pass.
    let mut now = third;
    for switches in [ON, LAB_ON] {
        now += SWEEP_INTERVAL_MS;
        assert_eq!(
            pass_with(&mut retention, &root, &mut fake, now, switches, switches),
            (vec![switches], vec![root.id(ordinary)])
        );
        assert_eq!(retention.switches(), switches);
    }
    assert!(root.object(ordinary).exists(), "kept until its age");
}

// SPDX-License-Identifier: AGPL-3.0-only

// SETTLE-PAIR (`contracts/selection-graph.md` and `contracts/resource-readings.md`, "Offline"): a
// viewport settles once two consecutive captures agree, and two captures agree when they hold as
// many core anchors (instances inside the tracking area and its core) and these pair one to one,
// each pair within `position_tolerance_px` on both axes, in whatever order the captures list them;
// the pairing is found whole, never nearest first. On the parent gate's grid (three columns, cards
// of 100 x 80 px, the tracking area from y 40 to 560 less its 12 px margins, so the core runs from
// y 52 to 548, and a tolerance of 4 px): cards of one row that swap their order by a pixel settle
// on the capture that shows it, and no further capture is taken; a list still moving 50 px between
// captures never settles; an anchor that crosses the core's edge makes two captures differ.

use super::*;
use crate::codes::ExecutionKernelCode;

impl Script {
    // `Pin`'s dispatched frame `dispatched`, then the captures `frames`, each taken once.
    fn pinned(dispatched: &View, frames: Vec<View>) -> Self {
        Self {
            dispatched: rects(dispatched),
            captures: frames.into_iter().map(Ok).collect(),
        }
    }

    // After a move: the captures `frames`, each taken once, so that two different frames follow
    // each other (`then` captures one frame twice).
    fn then_each(mut self, frames: Vec<View>) -> Self {
        self.captures.extend(frames.into_iter().map(Ok));
        self
    }
}

// A frame's instance rectangles, as the source hands them to the settle.
fn rects(frame: &View) -> Vec<CandidateRect> {
    frame
        .instances
        .iter()
        .map(|instance| instance.rect)
        .collect()
}

// A card's rectangle at (`x`, `y`) in the frame.
fn rect(x: i32, y: i32) -> CandidateRect {
    CandidateRect {
        x,
        y,
        width: 100,
        height: 80,
    }
}

// The parent gate's `run` over `script`, and the captures the session left untaken. A capture
// past the script's last fails the run (`no further capture`), so a run that ends as expected and
// leaves none took exactly the scripted captures.
fn run_counted(scan: &ScanDeclaration, list: &[Card], script: Script) -> (Run, usize) {
    let identities = domain(list);
    let layout = layout(&identities);
    let policy = policy(&identities);
    let facts = SelectionFactSnapshot {
        snapshot_id: "empty".into(),
        snapshot_at_unix_ms: 0,
        facts: BTreeMap::new(),
    };
    let mut session = ScanSession::new(
        scan,
        &layout,
        &policy,
        &facts,
        1_000,
        FRAME,
        Duration::from_secs(1_800),
    )
    .expect("session");
    let mut fake = Fake {
        script,
        current: None,
        clock: Duration::ZERO,
        cost: Duration::ZERO,
        drags: Vec::new(),
    };
    let result = session.run(&mut fake);
    let summary = session.summary(result.as_ref().ok());
    let left = fake.script.captures.len();
    let run = Run {
        result,
        summary,
        drags: fake.drags,
    };
    (run, left)
}

// Whether a session of the gate's declaration judges two captures, given as their instance
// rectangles, to agree.
fn agree(previous: &[CandidateRect], current: &[CandidateRect]) -> bool {
    let scan = declaration(|_| {});
    let identities = domain(&cards(4));
    let layout = layout(&identities);
    let policy = policy(&identities);
    let facts = SelectionFactSnapshot {
        snapshot_id: "empty".into(),
        snapshot_at_unix_ms: 0,
        facts: BTreeMap::new(),
    };
    let session = ScanSession::new(
        &scan,
        &layout,
        &policy,
        &facts,
        1_000,
        FRAME,
        Duration::from_secs(1_800),
    )
    .expect("session");
    session.same_core_anchors_for_test(previous, current)
}

// T1, at the dispatched frame: four rows on one screen, the dispatched frame with every row's cards
// at one y, the first capture with the first card (member-00) 1 px lower. In (y, x) order the
// capture lists member-01 before member-00, so pairing the two captures in sorted order would pair
// cards of two columns; one to one, every card pairs with itself within 1 px. The viewport settles
// on that first capture, takes no other, and the one screen is covered.
#[test]
fn settle_pair_t1_a_card_1_px_lower_than_its_row_settles_on_the_capture_that_shows_it() {
    let list = cards(4);
    let mut lower = list.clone();
    lower[0].axis += 1;
    let script = Script::pinned(
        &view(&list, 0, true, true),
        vec![view(&lower, 0, true, true)],
    );
    let (run, left) = run_counted(&declaration(|_| {}), &list, script);
    assert_covered(&run);
    assert_eq!(left, 0);
    assert_eq!(offsets(&run), [0]);
    assert!(run.drags.is_empty());
    assert_eq!(run.summary.positions, 12);
    assert_eq!(run.summary.members.len(), 12);
}

// T1, after an advance: at offset 300 the first capture shows each row's first card 1 px lower and
// its second 1 px higher (the two swap places in (y, x) order), the second capture the list still.
// The two agree, so the viewport settles on the second capture, and the scan reads on as over
// pairs of one frame: covered at 0, 300, 600 and 760, every scripted capture taken and no other.
#[test]
fn settle_pair_t1_two_cards_of_a_row_1_px_apart_each_way_settle_on_the_second_capture() {
    let list = cards(12);
    let shaken = list
        .iter()
        .map(|card| Card {
            axis: card.axis + [1, -1, 0][usize::try_from(card.cross / 120).expect("column")],
            ..card.clone()
        })
        .collect::<Vec<_>>();
    let script = Script::starting_with(view(&list, 0, true, false))
        .then_each(vec![
            view(&shaken, 300, false, false),
            view(&list, 300, false, false),
        ])
        .then(view(&list, 600, false, false))
        .then(view(&list, 760, false, true));
    let (run, left) = run_counted(&declaration(|_| {}), &list, script);
    assert_covered(&run);
    assert_eq!(left, 0);
    assert_eq!(offsets(&run), [0, 300, 600, 760]);
    assert_eq!(run.drags, [ScanDragMotion::Advance; 3]);
    assert_eq!(run.summary.positions, 36);
}

// T2 and what agreed before: the pairing is one to one and found whole. In one column (x 20) the
// earlier core holds y 104 and 100, the later y 104 and 108: pairing 104 with 104 first would
// leave 100 only 108, 8 px away, while 100 with 104 and 104 with 108 pair both within the 4 px
// tolerance, so the captures agree; with 109 in place of 108 no pairing holds. Captures that
// agreed in sorted order still agree: a screen against itself, and against itself moved by the
// tolerance on both axes; moved 1 px further on the axis, it does not.
#[test]
fn settle_pair_t2_a_pairing_that_nearest_first_misses_is_found() {
    assert!(agree(
        &[rect(20, 104), rect(20, 100)],
        &[rect(20, 104), rect(20, 108)]
    ));
    assert!(!agree(
        &[rect(20, 104), rect(20, 100)],
        &[rect(20, 104), rect(20, 109)]
    ));
    let screen = rects(&view(&cards(4), 0, true, true));
    let moved = |dx: i32, dy: i32| {
        screen
            .iter()
            .map(|card| rect(card.x + dx, card.y + dy))
            .collect::<Vec<_>>()
    };
    assert!(agree(&screen, &screen));
    assert!(agree(&screen, &moved(-4, 4)));
    assert!(!agree(&screen, &moved(0, 5)));
}

// T3: a list still moving. Its captures jump between offsets 0 and 50, and between 20 and 70,
// where both hold twelve core anchors, so that only the pairing tells them apart. No two
// consecutive captures agree, and at the settle timeout (1000 ms at 200 ms a capture: the fifth
// capture) the scan fails `selection_scan_settle_incomplete` at viewport 0, before any move.
#[test]
fn settle_pair_t3_a_list_still_moving_50_px_between_captures_fails_settle_incomplete() {
    for (list, from, to) in [(cards(4), 0, 50), (cards(12), 20, 70)] {
        let frames = [to, from, to, from, to, from]
            .into_iter()
            .map(|offset| view(&list, offset, false, false))
            .collect();
        let script = Script::pinned(&view(&list, from, false, false), frames);
        let (run, left) = run_counted(&declaration(|_| {}), &list, script);
        let error = failure(&run);
        assert_eq!(
            error.code().as_str(),
            ExecutionKernelCode::SelectionScanSettleIncomplete.as_str()
        );
        assert_eq!(value(error, "stage"), "select_scan_settle");
        assert_eq!(value(error, "viewport_index"), 0);
        assert_eq!(value(error, "timeout_ms"), 1000);
        assert_eq!(left, 1);
        assert!(run.drags.is_empty());
    }
}

// T4: the counts must match. Card member-00 lies on the core's leading edge (y 52) and then 1 px
// past it, in the margin (y 51): the cores hold six anchors and then five, so the captures differ
// though no card moved more than a pixel. In the core on both (y 52 and 53), or in the margin on
// both (y 51 and 50), they agree.
#[test]
fn settle_pair_t4_an_anchor_that_leaves_the_core_makes_two_captures_differ() {
    let rows = |first: i32| {
        [
            rect(20, first),
            rect(140, 52),
            rect(260, 52),
            rect(20, 152),
            rect(140, 152),
            rect(260, 152),
        ]
    };
    assert!(!agree(&rows(52), &rows(51)));
    assert!(!agree(&rows(51), &rows(52)));
    assert!(agree(&rows(52), &rows(53)));
    assert!(agree(&rows(51), &rows(50)));
}

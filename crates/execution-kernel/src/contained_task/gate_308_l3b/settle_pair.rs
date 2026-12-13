// SPDX-License-Identifier: AGPL-3.0-only

// SETTLE-PAIR (`contracts/selection-graph.md` and `contracts/resource-readings.md`, "Offline"): two
// captures agree when their core anchors pair one to one, each pair within `position_tolerance_px`
// on both axes, in whatever order the captures list them. On the parent gate's strip along x
// (columns 100 px apart, three cards stacked across each, at y 20, 140 and 260), cards stacked in
// one column that swap their order along the axis by a pixel settle as cards of one row do on a
// vertical list.

use super::*;

impl Script {
    // After a move: the captures `frames`, each taken once, so that two different frames follow
    // each other (`then` captures one frame twice).
    fn then_each(mut self, frames: Vec<View>) -> Self {
        self.captures.extend(frames);
        self
    }
}

// The parent gate's `run` over `script`, and the captures the session left untaken. A capture
// past the script's last fails the run (`no further capture`), so a run that ends as expected and
// leaves none took exactly the scripted captures.
fn run_counted(scan: &ScanDeclaration, cards: &[Card], script: Script) -> (Run, usize) {
    let identities = domain(cards);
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

// T5: twelve columns read from the start in steps of 300 px. At offset 300 the first capture after
// the advance shows every column's top card 1 px further along x and its middle card 1 px back
// (the two swap places in (x, y) order), the second capture the strip still. The two agree, so the
// viewport settles on the second capture, and the scan reads on as over pairs of one frame:
// covered at 0, 300, 600 and 760, every scripted capture taken and no other.
#[test]
fn settle_pair_t5_stacked_cards_that_swap_order_along_x_settle_on_the_second_capture() {
    let cards = strip(12);
    let shaken = cards
        .iter()
        .map(|card| Card {
            axis: card.axis + [1, -1, 0][usize::try_from(card.cross / 120).expect("place")],
            ..card.clone()
        })
        .collect::<Vec<_>>();
    let script = Script::starting_with(view(&cards, 0, true, false))
        .then_each(vec![
            view(&shaken, 300, false, false),
            view(&cards, 300, false, false),
        ])
        .then(view(&cards, 600, false, false))
        .then(view(&cards, 760, false, true));
    let (run, left) = run_counted(&declaration(|_| {}), &cards, script);
    assert_covered(&run);
    assert_eq!(left, 0);
    assert_eq!(offsets(&run), [0, 300, 600, 760]);
    assert_eq!(motions(&run), [ScanDragMotion::Advance; 3]);
    assert_eq!(run.summary.positions, 36);
}

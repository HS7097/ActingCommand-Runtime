// SPDX-License-Identifier: AGPL-3.0-only

//! The coordinator's rulings of 12-25 on the unknown screen, items 1 and 20
//! (contracts/package-reference.md, "Standard package root", `unknown_screen`): the Runtime reads
//! the member with the root's `interrupts.json`, and only a run on its way to the home page uses it
//! (`gate_unknown_screen_s2`). A game root that writes it registers, prepares the runs of any other
//! package and records them as the same root without it: a run whose first screen is a shared
//! interrupt page, which its handler closes, and one whose first screen no page is recognised on.
//!
//! The fixtures are NAV-6's (`gate_373_nav6`): the synthetic `neutral` game, whose overlay page
//! `notice` its handler `close_notice` closes to the run's page `away`. No clock is read here.

use super::gate_373_nav6::{
    BLACK, CLOSE_NOTICE, GameRoot, Overlay, RED, TO_AWAY, away_to_home, comparable, frame,
    handler_task, interrupt, overlay_then_away_then_home, run, script, standard_pack_reads, start,
};
use super::*;
use serde_json::{Value, json};

/// The first pixel of the run's page `home`.
const HOME_BLUE: [u8; 3] = [0, 0, 255];

/// NAV-6's game root whose `notice` is closed by its handler; with `member`, its `interrupts.json`
/// writes `unknown_screen` too, whose target no feature package has: nothing of these runs looks.
fn notice_root(base: &Path, member: bool) -> GameRoot {
    let mut root = GameRoot::new(base);
    root.features()
        .pack(
            CLOSE_NOTICE,
            "navigable_route",
            handler_task("notice", "first_white", TO_AWAY),
        )
        .bundle()
        .pages()
        .interrupts(json!([interrupt(
            "notice",
            CLOSE_NOTICE,
            json!("resume"),
            1
        )]));
    if member {
        let path = root.root.join("neutral").join("interrupts.json");
        let mut file: Value =
            serde_json::from_slice(&fs::read(&path).expect("the root's interrupts.json"))
                .expect("interrupts JSON");
        file["unknown_screen"] = json!({
            "text_target": "unknown/text",
            "close_words": ["close-a"],
            "choice_words": ["choice-a"],
            "icon_targets": [],
            "positions": [{"id": "blank", "x": 0, "y": 0, "width": 4, "height": 4,
                           "display_anchor": "top_left"}],
            "back_key": true,
            "settle_ms": 3000,
            "after_press_ms": 500,
            "max_presses": 16,
            "max_ms": 10_000
        });
        fs::write(&path, serde_json::to_vec_pretty(&file).expect("root file"))
            .expect("write the root's interrupts.json");
    }
    root
}

/// What the start read of the root, what a run from `away` to `home` recorded and how many inputs
/// the device took, over the root with the member or without it. With `notice` the first screen is
/// the shared interrupt page; otherwise the first frame shows no page of the run or of the root.
#[test]
fn us1_a_root_that_writes_the_member_runs_as_the_same_root_without_it() {
    let scenario = |member: bool, notice: bool| {
        let state = Arc::new(FakeState::default());
        let temp = TempDir::new().expect("tempdir");
        let root = notice_root(temp.path(), member);
        if notice {
            overlay_then_away_then_home(&state, 0, Overlay::Notice);
        } else {
            script(&state, |capture, inputs| match (capture, inputs) {
                (1, _) => frame(BLACK, None),
                (_, 0) => frame(RED, None),
                _ => frame(HOME_BLUE, None),
            });
        }
        let host = start(&temp, &state, Some(&root));
        let reads = standard_pack_reads(&host)
            .iter()
            .map(|outcome| outcome.code().as_str().to_owned())
            .collect::<Vec<_>>();
        let run = run(&host, &temp, "run", &away_to_home());
        host.close().expect("close runtime host");
        assert!(run.succeeded(), "{:?}", run.receipt);
        assert_eq!(run.handled().len(), usize::from(notice));
        (
            reads,
            comparable(&run),
            state.input_count.load(Ordering::Acquire),
        )
    };
    for (notice, inputs) in [(true, 2), (false, 1)] {
        let without = scenario(false, notice);
        assert_eq!(without.0, ["standard_pack_registered"], "{notice}");
        assert_eq!(without.2, inputs, "{notice}");
        assert_eq!(scenario(true, notice), without, "a notice first: {notice}");
    }
}

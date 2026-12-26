// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 standby (contracts/runtime-config.md, "The standby package"; the coordinator's
//! ruling of 12-26): a run of an instance's standby package is a run the host starts itself, but it
//! is not on its way to the home page, so on a screen no page is recognised on the Runtime presses
//! nothing of its own, whatever the game root's `unknown_screen` declares.

use super::*;

// h8: one package, its step from `home` to `listed` met by a popup with one close word, in a game
// whose `unknown_screen` declares that word. Run as a run the host starts to go home, the word is
// read and pressed and the run reaches its page; run as the standby package, nothing of the screen
// is read, nothing is pressed after the package's own step, and the run fails.
#[test]
fn sb_h8_a_standby_package_presses_nothing_on_a_screen_it_does_not_know() {
    let ran = |standby: bool| {
        let mut game = Game::declaring(member());
        game.packs.push(route(MAIN, "home", "listed"));
        let bench = bench(&game);
        bench.show(vec![vec![HOME], vec![POPUP], vec![LISTED]]);
        let request = request_at(&bench.packages.join(GAME).join(MAIN));
        let run = if standby {
            bench
                .host
                .run_standby_package_on_held_claim_for_test(ALIAS, request)
        } else {
            bench
                .host
                .run_package_on_held_claim_for_test(ALIAS, request)
        };
        let (_claim, result) = run.expect("the claim is granted");
        let seen = (
            result.is_ok(),
            bench.inputs(),
            bench.reader.reads(),
            said(&all_events(&bench.host)).is_empty(),
        );
        bench.close();
        seen
    };
    assert_eq!(
        ran(false),
        (true, vec![STEP, CLOSE_A], 1, false),
        "on its way home the close word is pressed"
    );
    assert_eq!(
        ran(true),
        (false, vec![STEP], 0, true),
        "the standby package: its own step alone"
    );
}

// SPDX-License-Identifier: AGPL-3.0-only

//! The coordinator's rulings of 12-26 on the unknown screen, items 27 to 32
//! (contracts/contained-page-observation.md, "A screen no page is recognised on"): what holds the
//! run's handling of such a screen back further. The fixture, its screens, words and packages are
//! `gate_unknown_screen_s2`'s: the manual Runtime clock moves on by the waits of a run alone, and by
//! what a test adds inside a look for a page.
//!
//! The package's press is followed by two frames of its own wait, 200 ms apart; the second starts
//! the handling, which looks at the screen every second until it stood for `settle_ms` (3000).

use super::*;

/// `SHELF` in another shade, one step of 8 from it: no page is recognised on it.
const SHELF_SHADE: Colour = [255, 0, 247];
/// No word; what a test writes on it changes from one read to the next.
const SPECKLED: Colour = [40, 80, 160];

// The screens that move: each frame is one step of 8 on from the frame before it, below the 1500
// milli of a change and above the 500 a press asks for. The last channel tells what is written.
/// The same sentence on every frame.
const ONE_NOTICE: u8 = 104;
/// Another text at each read.
const MANY_NOTICES: u8 = 112;
/// `close-a` on every frame.
const CLOSING: u8 = 120;

/// The frame `step` of the moving screen `shade`.
fn drift(step: usize, shade: u8) -> Colour {
    let steps = u8::try_from(step.min(28)).expect("a few steps");
    [16, 24 + 8 * steps, shade]
}

/// What is written on a moving screen, after `earlier` reads.
fn moving_texts(colour: Colour, earlier: usize) -> Option<Vec<Text>> {
    const NOTICES: [&str; 3] = ["a first notice", "a second notice", "a third notice"];
    let [16, _, shade] = colour else {
        return None;
    };
    let text = match shade {
        ONE_NOTICE => SENTENCE,
        MANY_NOTICES => NOTICES[earlier % NOTICES.len()],
        _ => "close-a",
    };
    Some(vec![(text, rect(4, 2, 6, 3), 0.9)])
}

/// How many frames the run took before each of its inputs, since the input before it, and after the
/// last.
fn frames_between_inputs(events: &[PersistedEvent]) -> Vec<usize> {
    let mut frames = vec![0];
    for event in events {
        match event.payload() {
            EventPayload::Capture(CapturePayload::Completed(_)) => {
                *frames.last_mut().expect("a count") += 1;
            }
            EventPayload::Input(InputPayload::Intent(_)) => frames.push(0),
            _ => {}
        }
    }
    frames
}

/// Item 27: a screen that changes a little on every frame has its text read, once more after the
/// first look that shows a change, and is left as one that moves at the next, which shows neither
/// frame that was read. Whether it has no word, another text at each read, or the one close word,
/// nothing of it is pressed.
#[test]
fn us3_a_screen_that_moves_is_read_twice_and_left() {
    for shade in [ONE_NOTICE, MANY_NOTICES, CLOSING] {
        let bench = bench(&Game::declaring(member()));
        *bench.reader.own.lock().expect("own texts") = Some(Box::new(moving_texts));
        let frames = AtomicUsize::new(0);
        paint(&bench.state, move |inputs| {
            if inputs == 0 {
                TITLE
            } else {
                drift(frames.fetch_add(1, Ordering::AcqRel), shade)
            }
        });
        let run = bench.run(STARTUP);
        assert!(!run.succeeded(), "{shade}: {:?}", run.receipt);
        assert_eq!(run.said(), ["left screen_moving after 0"], "{shade}");
        assert_eq!(bench.inputs(), [STEP], "{shade}");
        assert_eq!(bench.reader.reads(), 2, "{shade}");
        bench.close();
    }
}

/// Item 27, after a press: the screen the press brought moves. It is read twice while it is waited
/// for (item 28), and left.
#[test]
fn us3_a_screen_that_moves_after_a_press_is_read_twice_and_left() {
    let bench = bench(&Game::declaring(member()));
    *bench.reader.own.lock().expect("own texts") = Some(Box::new(moving_texts));
    let frames = AtomicUsize::new(0);
    paint(&bench.state, move |inputs| match inputs {
        0 => TITLE,
        1 => POPUP,
        _ => drift(frames.fetch_add(1, Ordering::AcqRel), ONE_NOTICE),
    });
    let run = bench.run(STARTUP);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "pressed 1/8 close_word close-a",
            "left screen_moving after 1"
        ]
    );
    assert_eq!(bench.inputs(), [STEP, CLOSE_A]);
    assert_eq!(bench.reader.reads(), 3, "one of the first screen");
    bench.close();
}

/// Item 27: a screen goes to and fro between two looks that read differently, `close-a` at one place
/// and `close-b` at another. Both are read; the last look shows the first again, and what was read of
/// that one is pressed, not what was read last.
#[test]
fn us3_a_screen_between_two_looks_is_pressed_by_the_read_of_the_one_it_shows() {
    let bench = bench(&Game::declaring(member()));
    let turns = AtomicUsize::new(0);
    paint(&bench.state, move |inputs| match inputs {
        0 => TITLE,
        1 if turns.fetch_add(1, Ordering::AcqRel).is_multiple_of(2) => POPUP,
        1 => POPUP_NEXT,
        _ => HOME,
    });
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-a", "cleared home after 1"]
    );
    assert_eq!(bench.inputs(), [STEP, CLOSE_A]);
    assert_eq!(bench.reader.reads(), 2);
    bench.close();
}

/// Item 28: a press brings a still screen without a word, and the next page comes before it stood for
/// `settle_ms`. No position is pressed: the page is what came.
#[test]
fn us3_a_page_that_follows_a_screen_without_a_word_is_waited_for() {
    let bench = bench(&Game::declaring(member()));
    bench.show(vec![
        vec![TITLE],
        vec![POPUP],
        vec![PLAIN, PLAIN, PLAIN, HOME],
    ]);
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-a", "cleared home after 1"]
    );
    assert_eq!(bench.inputs(), [STEP, CLOSE_A]);
    bench.close();
}

/// Item 28: the same screen stays. Its first position is pressed once it stood for the whole of
/// `settle_ms`: a look at once after the press and one each second, then its text again and the last
/// look. A screen with one close word is pressed after two looks that show it still and the last.
#[test]
fn us3_a_position_is_pressed_only_on_a_screen_that_stood_for_settle_ms() {
    for (settle_ms, screen, press, input, reads, frames) in [
        (3_000, PLAIN, "position blank", BLANK, 3, 5),
        (5_000, PLAIN, "position blank", BLANK, 3, 7),
        (5_000, SECOND, "close_word close-b", CLOSE_B, 2, 3),
    ] {
        let bench = bench(&Game::declaring(member_with(&[(
            "settle_ms",
            json!(settle_ms),
        )])));
        bench.show(vec![vec![TITLE], vec![POPUP], vec![screen], vec![HOME]]);
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{press}: {:?}", run.receipt);
        assert_eq!(
            run.said(),
            [
                "pressed 1/8 close_word close-a".to_owned(),
                format!("pressed 2/8 {press} changed"),
                "cleared home after 2".to_owned()
            ]
        );
        assert_eq!(bench.inputs(), [STEP, CLOSE_A, input]);
        assert_eq!(bench.reader.reads(), reads, "{press}");
        assert_eq!(
            frames_between_inputs(&run.events)[2],
            frames,
            "{press}, {settle_ms}"
        );
        bench.close();
    }
}

/// The startup package, a step of which waits for 30 s, over a feature package whose page `shelf` is
/// told by a text of its own, so that each look for the feature package's pages is counted.
fn counted_pages() -> Game {
    let mut game = Game::declaring(member());
    game.packs = vec![startup().patient()];
    game.page_text = true;
    game
}

/// Item 29: a page only the page list holds stays on the screen while a step waits. It is looked for
/// on one of the frames alone; another page after it is looked for once more. Nothing is read of
/// either screen, nothing pressed and nothing recorded.
#[test]
fn us3_a_still_page_is_looked_for_once() {
    for (screens, looks) in [
        (vec![SHELF], 1),
        (vec![SHELF, SHELF, SHELF, LISTED], 2),
        (vec![SHELF, SHELF, SHELF, LISTED, LISTED, LISTED, SHELF], 3),
    ] {
        let bench = bench(&counted_pages());
        bench.show(vec![vec![TITLE], screens.clone()]);
        let run = bench.run(STARTUP);
        assert!(!run.succeeded(), "{screens:?}: {:?}", run.receipt);
        assert!(run.said().is_empty(), "{:?}", run.said());
        assert_eq!(bench.inputs(), [STEP]);
        assert_eq!(bench.reader.reads(), 0, "{screens:?}");
        assert_eq!(bench.reader.page_reads(), looks, "{screens:?}");
        let frames = frames_between_inputs(&run.events);
        assert!(frames[1] > 5, "{frames:?}");
        bench.close();
    }
}

/// Items 28 and 29: after three frames of the page comes a screen no page is recognised on, too like
/// the page for a change but not for a press. It is looked at anew, and it did not stand for the time
/// the page did: `settle_ms` counts from the page's last frame. Of the wait's frames the second and
/// the fourth are looked at for a page, then the three of the screen's own waiting and the last
/// before the press.
#[test]
fn us3_a_screen_in_the_place_of_a_page_is_looked_at_anew() {
    let bench = bench(&counted_pages());
    bench.show(vec![
        vec![TITLE],
        vec![SHELF, SHELF, SHELF, SHELF_SHADE],
        vec![HOME],
    ]);
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 position blank", "cleared home after 1"]
    );
    assert_eq!(bench.inputs(), [STEP, BLANK]);
    assert_eq!(bench.reader.page_reads(), 6);
    bench.close();
}

/// Item 30: a package of 20 s meets the screen right after it started the application. On an
/// emulator a press keeps 3000 ms beside the rest: the screen is closed and the run succeeds. On an
/// iOS handset it keeps 23000, for which the package has no time: the screen is left before it is
/// read.
#[test]
fn us3_a_press_keeps_the_time_its_device_needs() {
    let mut game = Game::declaring(member());
    game.packs = vec![Package {
        timeout_ms: 20_000,
        ..two_steps(false)
    }];
    let emulator = bench(&game);
    emulator.show(vec![vec![PLAIN], vec![POPUP], vec![TITLE], vec![HOME]]);
    let run = emulator.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-a", "cleared title after 1"]
    );
    assert_eq!(emulator.inputs(), [CLOSE_A, STEP]);
    emulator.close();

    let handset = handset_bench(&game);
    handset.show(vec![vec![PLAIN], vec![POPUP]]);
    let run = handset.run(STARTUP);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    assert_eq!(run.said(), ["left run_time_short after 0"]);
    assert!(handset.inputs().is_empty(), "{:?}", handset.inputs());
    assert_eq!(handset.reader.reads(), 0);
    handset.close();
}

/// Makes the look for a page right after the first read of a screen take `took_ms`, and answers
/// whether that look was made.
fn slow_look_after_the_read(bench: &Bench, took_ms: u64) -> Arc<AtomicBool> {
    let made = Arc::new(AtomicBool::new(false));
    let (clock, looked) = (Arc::clone(&bench.clock), Arc::clone(&made));
    *bench.reader.on_page.lock().expect("page hook") = Some(Box::new(move |reads: usize| {
        if reads == 1 && !looked.swap(true, Ordering::AcqRel) {
            clock.advance(took_ms);
        }
    }));
    made
}

/// Item 31: telling whether a page is on the last look takes its time, and meanwhile another dialog
/// comes in the place of the one that was read. After more than a second one more frame is compared:
/// the new dialog is read, and its own word pressed. A second is not too long.
#[test]
fn us3_a_last_look_too_old_is_made_again() {
    for (took_ms, word, input, reads) in [
        (1_000, "close-a", CLOSE_A, 1),
        (1_001, "close-b", CLOSE_B, 2),
    ] {
        let bench = bench(&counted_pages());
        let looked = slow_look_after_the_read(&bench, took_ms);
        paint(&bench.state, move |inputs| match inputs {
            0 => TITLE,
            1 if looked.load(Ordering::Acquire) => POPUP_NEXT,
            1 => POPUP,
            _ => HOME,
        });
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{took_ms}: {:?}", run.receipt);
        assert_eq!(
            run.said(),
            [
                format!("pressed 1/8 close_word {word}"),
                "cleared home after 1".to_owned()
            ]
        );
        assert_eq!(bench.inputs(), [STEP, input], "{took_ms}");
        assert_eq!(bench.reader.reads(), reads, "{took_ms}");
        bench.close();
    }
}

/// Item 31: the screen is the same after the look that took too long. The one more frame says so, and
/// its button is pressed with nothing read again.
#[test]
fn us3_a_last_look_made_again_on_the_same_screen_presses() {
    for (took_ms, frames) in [(1_000, 6), (1_001, 7)] {
        let bench = bench(&counted_pages());
        slow_look_after_the_read(&bench, took_ms);
        bench.show(vec![vec![TITLE], vec![POPUP], vec![HOME]]);
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{took_ms}: {:?}", run.receipt);
        assert_eq!(
            run.said(),
            ["pressed 1/8 close_word close-a", "cleared home after 1"]
        );
        assert_eq!(bench.inputs(), [STEP, CLOSE_A]);
        assert_eq!(bench.reader.reads(), 1, "{took_ms}");
        assert_eq!(frames_between_inputs(&run.events)[1], frames, "{took_ms}");
        bench.close();
    }
}

/// Item 32: the first position did nothing, and the screen's next read holds one text more. Read
/// below the target's floor it is a speck: the same screen, and the second position is tried. Read
/// above it, it is another screen, tried from its first position once it stood for `settle_ms`.
#[test]
fn us3_a_text_below_the_floor_makes_no_new_screen() {
    let first = "pressed 1/8 position blank";
    for (confidence, second, input, reads) in [
        (0.3, "pressed 2/8 position middle unchanged", MIDDLE, 2),
        (0.9, "pressed 2/8 position blank changed", BLANK, 3),
    ] {
        let bench = bench(&Game::declaring(member()));
        *bench.reader.own.lock().expect("own texts") =
            Some(Box::new(move |colour: Colour, earlier: usize| {
                let sentence = (SENTENCE, rect(0, 0, 3, 1), 0.9);
                let speck = ("a speck", rect(10, 5, 2, 1), confidence);
                (colour == SPECKLED).then(|| match earlier {
                    0 => vec![sentence],
                    _ => vec![sentence, speck],
                })
            }));
        bench.show(vec![
            vec![TITLE],
            vec![SPECKLED],
            vec![SPECKLED],
            vec![HOME],
        ]);
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{confidence}: {:?}", run.receipt);
        assert_eq!(run.said(), [first, second, "cleared home after 2"]);
        assert_eq!(bench.inputs(), [STEP, BLANK, input], "{confidence}");
        assert_eq!(bench.reader.reads(), reads, "{confidence}");
        bench.close();
    }
}

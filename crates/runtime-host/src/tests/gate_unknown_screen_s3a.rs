// SPDX-License-Identifier: AGPL-3.0-only

//! The coordinator's rulings of 12-26 on the unknown screen, items 27 to 32, 40 and 42 to 44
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
/// `PLAIN` in another shade, one step of 8 from it: the same sentence.
const PLAIN_SHADE: Colour = [120, 40, 208];

/// Two looks of one screen: `close-a` at its box on the one, `close-b` at its own on the other.
const BY_TURNS: [Colour; 2] = [POPUP, POPUP_NEXT];
/// A third look beside them, one step of 8 from the second and two from the first.
const THIRD_LOOK: Colour = [208, 128, 40];

// The first pixels of three frames alike in every other pixel, of 16 by 9 in all: 48 steps of 8 from
// the first to the second, 45 more to the third, so 333 milli, 312, and 645 from the first to the
// third.
const DARK: Colour = [0, 0, 0];
const GREY: Colour = [128, 128, 128];
const LIGHT: Colour = [248, 248, 248];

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

/// After `at` inputs the screen goes from the first of `looks` to the second and back, a look a
/// frame; `title` before the first input, `POPUP` after it until then, and home after one more.
fn to_and_fro(bench: &Bench, at: usize, looks: [Colour; 2]) {
    let turns = AtomicUsize::new(0);
    paint(&bench.state, move |inputs| match inputs {
        0 => TITLE,
        _ if inputs < at => POPUP,
        _ if inputs == at => looks[turns.fetch_add(1, Ordering::AcqRel) % looks.len()],
        _ => HOME,
    });
}

/// A bench of the wide base on which `POPUP` shows `close-a` and `POPUP_SHADE` shows `word` in a box
/// `far` pixels farther on.
fn two_buttons(word: &'static str, far: i32) -> Bench {
    let mut package = startup();
    package.base = WIDE_BASE;
    let mut game = Game::declaring(member());
    game.packs = vec![package];
    let bench = bench_of(&game, WIDE_BASE);
    *bench.reader.own.lock().expect("own texts") =
        Some(Box::new(move |colour: Colour, _: usize| match colour {
            POPUP => Some(vec![("close-a", rect(20, 40, 20, 10), 0.9)]),
            POPUP_SHADE => Some(vec![(word, rect(20 + far, 40, 20, 10), 0.9)]),
            _ => None,
        }));
    bench
}

/// A bench of the startup package, a step of which waits for 30 s, over a member of 20 s for all such
/// screens of a run.
fn waiting_bench() -> Bench {
    let mut game = Game::declaring(member_with(&[("max_ms", json!(20_000))]));
    game.packs = vec![startup().patient()];
    bench(&game)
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

/// Item 27: a screen goes to and fro between two looks that show one button, its box at one place in
/// both or 8 pixels farther on in the second. Both are read; the last look shows the first again, and
/// what was read of that one is pressed, not what was read last.
#[test]
fn us3_a_screen_between_two_looks_is_pressed_by_the_read_of_the_one_it_shows() {
    for far in [0, 8] {
        let bench = two_buttons("close-a", far);
        to_and_fro(&bench, 1, [POPUP, POPUP_SHADE]);
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{far}: {:?}", run.receipt);
        assert_eq!(
            run.said(),
            ["pressed 1/8 close_word close-a", "cleared home after 1"],
            "{far}"
        );
        assert_eq!(
            bench.inputs(),
            [STEP, InputAction::Tap { x: 30, y: 45 }],
            "{far}"
        );
        assert_eq!(bench.reader.reads(), 2, "{far}");
        bench.close();
    }
}

/// Item 42: the same, but the second look shows another button: another word at the same place, or the
/// same word 9 pixels farther on. The last look shows the first again; the two reads make two buttons,
/// and nothing is pressed.
#[test]
fn us3_two_looks_with_a_button_each_are_left() {
    for (word, far) in [("close-b", 0), ("close-a", 9)] {
        let bench = two_buttons(word, far);
        to_and_fro(&bench, 1, [POPUP, POPUP_SHADE]);
        let run = bench.run(STARTUP);
        assert!(!run.succeeded(), "{word}: {:?}", run.receipt);
        assert_eq!(run.said(), ["left buttons_differ after 0"], "{word}");
        assert_eq!(bench.inputs(), [STEP], "{word}");
        assert_eq!(bench.reader.reads(), 2, "{word}");
        bench.close();
    }
}

/// Item 42, whichever look comes last: the second look is there from the first read on, so the last
/// look shows the frame read last. The two reads make two buttons all the same, and nothing is
/// pressed.
#[test]
fn us3_two_looks_with_a_button_each_are_left_on_the_one_read_last() {
    for (word, far) in [("close-b", 0), ("close-a", 9)] {
        let bench = two_buttons(word, far);
        bench.show_until_read(POPUP, POPUP_SHADE);
        let run = bench.run(STARTUP);
        assert!(!run.succeeded(), "{word}: {:?}", run.receipt);
        assert_eq!(run.said(), ["left buttons_differ after 0"], "{word}");
        assert_eq!(bench.inputs(), [STEP], "{word}");
        assert_eq!(bench.reader.reads(), 2, "{word}");
        bench.close();
    }
}

/// Items 40 and 42: a dialog comes in the place of another while that one's text is read, and stays,
/// while the step waits for 30 s. The two reads make two buttons, and the screen is left. The step's
/// later frames bring it again: it stands for the whole of `settle_ms` anew, three looks after the
/// two frames that start it, is read once, and its own button is pressed, once. Where `max_ms` has no
/// room for another handling it is not tried again.
#[test]
fn us3_a_dialog_in_the_place_of_another_is_pressed_once_it_stands() {
    let run_within = |max_ms: u64| {
        let mut game = Game::declaring(member_with(&[("max_ms", json!(max_ms))]));
        game.packs = vec![startup().patient()];
        let bench = bench(&game);
        bench.show_until_read(POPUP, POPUP_NEXT);
        let run = bench.run(STARTUP);
        (bench, run)
    };

    let (stood, run) = run_within(60_000);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "left buttons_differ after 0",
            "pressed 1/8 close_word close-b",
            "cleared home after 1"
        ]
    );
    assert_eq!(stood.inputs(), [STEP, CLOSE_B]);
    assert_eq!(stood.reader.reads(), 3);
    assert_eq!(frames_between_inputs(&run.events)[1], 13);
    stood.close();

    let (short, run) = run_within(10_000);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    assert_eq!(run.said(), ["left buttons_differ after 0"]);
    assert_eq!(short.inputs(), [STEP]);
    assert_eq!(short.reader.reads(), 2);
    short.close();
}

/// Item 42: a screen left as two buttons goes on between its two looks, while the step waits for 30 s:
/// a frame each, on which it never stands for a second frame of the step's; or two frames each, on
/// which the step's frames start a handling, whose looks a second apart start the time anew every
/// other time until `max_ms` is used. Its text is not read again and nothing is pressed.
#[test]
fn us3_two_buttons_that_go_on_by_turns_are_never_pressed() {
    for (each, notes) in [
        (1, vec!["left buttons_differ after 0"]),
        (
            2,
            vec!["left buttons_differ after 0", "left time_used after 0"],
        ),
    ] {
        let mut game = Game::declaring(member_with(&[("max_ms", json!(20_000))]));
        game.packs = vec![startup().patient()];
        let bench = bench(&game);
        let frames = AtomicUsize::new(0);
        paint(&bench.state, move |inputs| match inputs {
            0 => TITLE,
            // The first handling takes seven frames.
            1 => match frames.fetch_add(1, Ordering::AcqRel) {
                frame @ 0..7 => BY_TURNS[frame % 2],
                frame => BY_TURNS[(7 + (frame - 7) / each) % 2],
            },
            _ => HOME,
        });
        let run = bench.run(STARTUP);
        assert!(!run.succeeded(), "{each}: {:?}", run.receipt);
        assert_eq!(run.said(), notes, "{each}");
        assert_eq!(bench.inputs(), [STEP], "{each}");
        assert_eq!(bench.reader.reads(), 2, "{each}");
        bench.close();
    }
}

/// Item 42, after a press: a screen left as two buttons gives way to another one, whose button is
/// pressed, and comes back, three frames a look. The handling that pressed waits for it to stand by
/// the same bound, which it never does: it is not read again and nothing of it is pressed.
#[test]
fn us3_two_buttons_a_press_brings_back_are_not_pressed() {
    let mut game = Game::declaring(member_with(&[("max_ms", json!(20_000))]));
    game.packs = vec![startup().patient()];
    let bench = bench(&game);
    let (before, after) = (AtomicUsize::new(0), AtomicUsize::new(0));
    paint(&bench.state, move |inputs| match inputs {
        0 => TITLE,
        1 => match before.fetch_add(1, Ordering::AcqRel) {
            frame @ 0..7 => BY_TURNS[frame % 2],
            _ => SECOND,
        },
        2 => BY_TURNS[after.fetch_add(1, Ordering::AcqRel) / 3 % 2],
        _ => HOME,
    });
    let run = bench.run(STARTUP);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "left buttons_differ after 0",
            "pressed 1/8 close_word close-b",
            "left time_used after 1"
        ]
    );
    assert_eq!(bench.inputs(), [STEP, CLOSE_B]);
    assert_eq!(bench.reader.reads(), 3);
    bench.close();
}

/// Items 42 and 43: the two buttons go on by turns of 1600 ms on the clock, whenever they are looked
/// at. The step's waits grow to 3200 ms, two turns: its frames before and after that wait show one
/// look, and the other one was there between them, unseen. That wait is no part of the time the
/// screen stands: the handling looks for itself, each second, and finds no 3000 ms of one look until
/// `max_ms` is used. The text is not read again and nothing is pressed.
#[test]
fn us3_two_buttons_that_go_on_by_the_clock_are_never_pressed() {
    const TURN_MS: u64 = 1_600;
    let bench = waiting_bench();
    let clock = Arc::clone(&bench.clock);
    let origin = std::sync::OnceLock::<u64>::new();
    paint(&bench.state, move |inputs| match inputs {
        0 => TITLE,
        1 => {
            // The first frame is 1000 ms into the first look's turn.
            let now = clock.monotonic_ms();
            let shown_ms = now - *origin.get_or_init(|| now) + 1_000;
            BY_TURNS[usize::from(shown_ms / TURN_MS % 2 == 1)]
        }
        _ => HOME,
    });
    // The first read takes one turn, so that the look after it shows the other button.
    let clock = Arc::clone(&bench.clock);
    bench.on_read(move |_| clock.advance(TURN_MS));
    let run = bench.run(STARTUP);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["left buttons_differ after 0", "left time_used after 0"]
    );
    assert_eq!(bench.inputs(), [STEP]);
    assert_eq!(bench.reader.reads(), 2);
    bench.close();
}

/// Items 42 and 43, after a press on such a screen itself: left as two buttons, it stands on its
/// second look, whose button is pressed and does nothing, and the first look is there instead. That
/// one stands for the whole of `settle_ms` too before it is read: it is pressed after the two frames
/// that show it still, three looks and the last. Where the looks go on by turns, three frames each, it
/// never stands, and nothing more is read or pressed.
#[test]
fn us3_the_other_look_after_a_press_stands_before_it_is_pressed() {
    let (left, first) = (
        "left buttons_differ after 0",
        "pressed 1/8 close_word close-b",
    );
    for (stays, notes, inputs, reads) in [
        (
            true,
            vec![
                left,
                first,
                "pressed 2/8 close_word close-a changed",
                "cleared home after 2",
            ],
            vec![STEP, CLOSE_B, CLOSE_A],
            4,
        ),
        (
            false,
            vec![left, first, "left time_used after 1"],
            vec![STEP, CLOSE_B],
            3,
        ),
    ] {
        let bench = waiting_bench();
        let (before, after) = (AtomicUsize::new(0), AtomicUsize::new(0));
        paint(&bench.state, move |inputs| match inputs {
            0 => TITLE,
            1 => match before.fetch_add(1, Ordering::AcqRel) {
                frame @ 0..7 => BY_TURNS[frame % 2],
                _ => POPUP_NEXT,
            },
            2 if stays => POPUP,
            2 => BY_TURNS[after.fetch_add(1, Ordering::AcqRel) / 3 % 2],
            _ => HOME,
        });
        let run = bench.run(STARTUP);
        assert_eq!(run.succeeded(), stays, "{stays}: {:?}", run.receipt);
        assert_eq!(run.said(), notes, "{stays}");
        assert_eq!(bench.inputs(), inputs, "{stays}");
        assert_eq!(bench.reader.reads(), reads, "{stays}");
        if stays {
            assert_eq!(frames_between_inputs(&run.events)[2], 6);
        }
        bench.close();
    }
}

/// Item 43: such a screen was pressed in vain and is waited for, and another screen comes, with the
/// same button at the same place. What was read before the press is of the screen that went: the new
/// one is tried from its button on, not from the first position.
#[test]
fn us3_a_screen_that_comes_during_the_wait_after_a_press_is_tried_anew() {
    let bench = waiting_bench();
    let (before, after) = (AtomicUsize::new(0), AtomicUsize::new(0));
    paint(&bench.state, move |inputs| match inputs {
        0 => TITLE,
        1 => match before.fetch_add(1, Ordering::AcqRel) {
            frame @ 0..7 => BY_TURNS[frame % 2],
            _ => POPUP_NEXT,
        },
        2 => match after.fetch_add(1, Ordering::AcqRel) {
            0 | 1 => POPUP_NEXT,
            _ => SECOND,
        },
        _ => HOME,
    });
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(bench.inputs(), [STEP, CLOSE_B, CLOSE_B]);
    assert_eq!(bench.reader.reads(), 4);
    assert_eq!(frames_between_inputs(&run.events)[2], 6);
    bench.close();
}

/// Items 42 and 43: two looks were read with a button each, and the look after them shows neither: a
/// third one, a little farther on, and the screen is left as one that moves; or another screen, and
/// the wait has it back with nothing recorded. The two buttons then go on by turns, two frames each.
/// They are two buttons since both were read: the screen never stands by the bound a press asks for
/// until `max_ms` is used, its text is not read again and nothing is pressed.
#[test]
fn us3_two_buttons_and_a_third_look_are_never_pressed() {
    for (third, notes) in [
        (
            THIRD_LOOK,
            vec!["left screen_moving after 0", "left time_used after 0"],
        ),
        (SECOND, vec!["left time_used after 0"]),
    ] {
        let bench = waiting_bench();
        let frames = AtomicUsize::new(0);
        paint(&bench.state, move |inputs| match inputs {
            0 => TITLE,
            1 => match frames.fetch_add(1, Ordering::AcqRel) {
                0..=4 => POPUP,
                5 => POPUP_NEXT,
                6 => third,
                frame => BY_TURNS[(frame - 5) / 2 % 2],
            },
            _ => HOME,
        });
        let run = bench.run(STARTUP);
        assert!(!run.succeeded(), "{third:?}: {:?}", run.receipt);
        assert_eq!(run.said(), notes, "{third:?}");
        assert_eq!(bench.inputs(), [STEP], "{third:?}");
        assert_eq!(bench.reader.reads(), 2, "{third:?}");
        bench.close();
    }
}

/// Item 43: a screen left as one that moves goes on moving a little at a time, farther and farther
/// from where it was left, while the step waits for 30 s: on every frame, on which it never stands for
/// a second frame of the step's; or on every other one, on which the step's frames start a handling,
/// whose looks a second apart start the time anew every other time until `max_ms` is used. With its
/// one button or without a word, its text is not read again and nothing is pressed.
#[test]
fn us3_a_screen_that_goes_on_moving_is_not_read_again() {
    for shade in [CLOSING, ONE_NOTICE] {
        for (each, notes) in [
            (1, vec!["left screen_moving after 0"]),
            (
                2,
                vec!["left screen_moving after 0", "left time_used after 0"],
            ),
        ] {
            let bench = waiting_bench();
            *bench.reader.own.lock().expect("own texts") = Some(Box::new(moving_texts));
            let frames = AtomicUsize::new(0);
            paint(&bench.state, move |inputs| match inputs {
                0 => TITLE,
                // The first handling takes seven frames.
                1 => match frames.fetch_add(1, Ordering::AcqRel) {
                    frame @ 0..7 => drift(frame, shade),
                    frame => drift(7 + (frame - 7) / each, shade),
                },
                _ => HOME,
            });
            let run = bench.run(STARTUP);
            assert!(!run.succeeded(), "{shade}, {each}: {:?}", run.receipt);
            assert_eq!(run.said(), notes, "{shade}, {each}");
            assert_eq!(bench.inputs(), [STEP], "{shade}, {each}");
            assert_eq!(bench.reader.reads(), 2, "{shade}, {each}");
            bench.close();
        }
    }
}

/// Items 27 and 28: a press brings a screen without a word that goes to and fro between two looks. Its
/// first position is pressed once it stood for the whole of `settle_ms`. The read after 3000 ms is of
/// another look than the read before it, and the last look shows that one again. The read after 4000
/// ms is of the same look as the read before it; the last look shows the other one, read before both,
/// so it is read once more, and the press goes by the next look.
#[test]
fn us3_a_screen_between_two_looks_is_pressed_once_it_stood() {
    for (settle_ms, reads, frames) in [(3_000, 4, 5), (4_000, 5, 7)] {
        let bench = bench(&Game::declaring(member_with(&[(
            "settle_ms",
            json!(settle_ms),
        )])));
        to_and_fro(&bench, 2, [PLAIN, PLAIN_SHADE]);
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{settle_ms}: {:?}", run.receipt);
        assert_eq!(
            run.said(),
            [
                "pressed 1/8 close_word close-a",
                "pressed 2/8 position blank changed",
                "cleared home after 2"
            ],
            "{settle_ms}"
        );
        assert_eq!(bench.inputs(), [STEP, CLOSE_A, BLANK], "{settle_ms}");
        assert_eq!(bench.reader.reads(), reads, "{settle_ms}");
        assert_eq!(frames_between_inputs(&run.events)[2], frames, "{settle_ms}");
        bench.close();
    }
}

/// Items 27 and 44: one look of a screen has no word, the other a button. The first is read, then the
/// second, and the last look shows the first again: no position is pressed on it, the second is
/// waited for. That one comes back to stay at the next look: what was read of it is not forgotten, the
/// screen is none that moves, and it is read once more and its button pressed.
#[test]
fn us3_a_look_with_a_button_is_pressed_when_it_comes_back() {
    let bench = bench(&Game::declaring(member()));
    bench.show(vec![
        vec![TITLE],
        vec![
            PLAIN, PLAIN, PLAIN, PLAIN, PLAIN, PLAIN_NEXT, PLAIN, PLAIN_NEXT,
        ],
        vec![HOME],
    ]);
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-b", "cleared home after 1"]
    );
    assert_eq!(bench.inputs(), [STEP, CLOSE_B]);
    assert_eq!(bench.reader.reads(), 3);
    assert_eq!(frames_between_inputs(&run.events)[1], 9);
    bench.close();
}

/// Item 44: the same two looks, the one without a word there again after both were read. No position is
/// pressed on it while the button is waited for, 3000 ms at most. The button is not back by then: the
/// look without a word is a new screen, which stands for the whole of `settle_ms` from there, is read
/// again and pressed at its first position, once; and so where the button came first and a dialog
/// without a word took its place. Where the button is back while that new screen is waited for, it is
/// read and pressed instead. Where it is back on every other frame, read once a second and gone again at
/// the look after each read, nothing is pressed until `max_ms` is used.
#[test]
fn us3_no_position_is_pressed_while_the_other_look_has_a_button() {
    let after_both = |after: Vec<Colour>| [vec![PLAIN; 5], vec![PLAIN_NEXT], after].concat();
    let blank = ("pressed 1/8 position blank", BLANK);
    let word = ("pressed 1/8 close_word close-b", CLOSE_B);
    for (looks, (note, input), frames) in [
        (after_both(vec![PLAIN]), blank.clone(), 14),
        ([vec![PLAIN_NEXT; 5], vec![PLAIN]].concat(), blank, 13),
        (
            after_both([vec![PLAIN; 6], vec![PLAIN_NEXT]].concat()),
            word,
            14,
        ),
    ] {
        let bench = waiting_bench();
        bench.show(vec![vec![TITLE], looks.clone(), vec![HOME]]);
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{looks:?}: {:?}", run.receipt);
        assert_eq!(run.said(), [note, "cleared home after 1"], "{looks:?}");
        assert_eq!(bench.inputs(), [STEP, input], "{looks:?}");
        assert_eq!(bench.reader.reads(), 3, "{looks:?}");
        assert_eq!(frames_between_inputs(&run.events)[1], frames, "{looks:?}");
        bench.close();
    }

    let bench = waiting_bench();
    let looks = after_both([PLAIN, PLAIN_NEXT].repeat(20));
    bench.show(vec![vec![TITLE], looks, vec![HOME]]);
    let run = bench.run(STARTUP);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    assert_eq!(run.said(), ["left time_used after 0"]);
    assert_eq!(bench.inputs(), [STEP]);
    assert_eq!(bench.reader.reads(), 14);
    bench.close();
}

/// Item 40: a screen moves while its text is read twice, is left, and stands still from then on, while
/// the step waits for 30 s. The step's later frames bring it again: it stands for the whole of
/// `settle_ms` anew, three looks after the two frames that start it, is read and its button is
/// pressed. Where `max_ms` has no room for another handling, 7500 of the 10000 ms after the 2800 of
/// the first, it is not tried again.
#[test]
fn us3_a_screen_that_moved_is_dealt_with_once_it_stands() {
    let run_within = |max_ms: u64| {
        let mut game = Game::declaring(member_with(&[("max_ms", json!(max_ms))]));
        game.packs = vec![startup().patient()];
        let bench = bench(&game);
        *bench.reader.own.lock().expect("own texts") = Some(Box::new(moving_texts));
        let frames = AtomicUsize::new(0);
        paint(&bench.state, move |inputs| match inputs {
            0 => TITLE,
            1 => drift(frames.fetch_add(1, Ordering::AcqRel).min(6), CLOSING),
            _ => HOME,
        });
        let run = bench.run(STARTUP);
        (bench, run)
    };

    let (stood, run) = run_within(60_000);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "left screen_moving after 0",
            "pressed 1/8 close_word close-a",
            "cleared home after 1"
        ]
    );
    assert_eq!(stood.inputs(), [STEP, CLOSE_A]);
    assert_eq!(stood.reader.reads(), 3);
    assert_eq!(frames_between_inputs(&run.events)[1], 13);
    stood.close();

    let (short, run) = run_within(10_000);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    assert_eq!(run.said(), ["left screen_moving after 0"]);
    assert_eq!(short.inputs(), [STEP]);
    assert_eq!(short.reader.reads(), 2);
    short.close();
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

/// Item 31: telling whether a page is on the last look takes its time, and meanwhile a dialog with a
/// word comes in the place of the one that was read, which has none. After more than a second one more
/// frame is compared: the new dialog is read, and its word pressed. A second is not too long.
#[test]
fn us3_a_last_look_too_old_is_made_again() {
    for (took_ms, press, input, reads) in [
        (1_000, "position blank", BLANK, 1),
        (1_001, "close_word close-b", CLOSE_B, 2),
    ] {
        let bench = bench(&counted_pages());
        let looked = slow_look_after_the_read(&bench, took_ms);
        paint(&bench.state, move |inputs| match inputs {
            0 => TITLE,
            1 if looked.load(Ordering::Acquire) => PLAIN_NEXT,
            1 => PLAIN,
            _ => HOME,
        });
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{took_ms}: {:?}", run.receipt);
        assert_eq!(
            run.said(),
            [
                format!("pressed 1/8 {press}"),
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

/// Item 31: two small changes make a greater one. The last look is 333 milli from the frame that was
/// read, which has no word, and telling whether a page is on it takes more than a second; the one more
/// frame is 312 from that look and 645 from the frame that was read, and shows a dialog with a word:
/// it is read, and its word pressed. A second is not too long, and no other frame is taken.
#[test]
fn us3_two_small_changes_since_the_read_are_read_again() {
    for (took_ms, press, input, reads) in [
        (1_000, "position blank", BLANK, 1),
        (1_001, "close_word close-b", CLOSE_B, 2),
    ] {
        let bench = bench(&counted_pages());
        *bench.reader.own.lock().expect("own texts") =
            Some(Box::new(|colour: Colour, _: usize| {
                (colour == LIGHT).then(|| vec![("close-b", rect(2, 5, 4, 2), 0.9)])
            }));
        let looked = slow_look_after_the_read(&bench, took_ms);
        let reader = Arc::clone(&bench.reader);
        *bench.state.pixel_script.lock().expect("pixel script") =
            Some(Arc::new(move |_: usize, inputs: usize| {
                let first = match inputs {
                    0 => TITLE,
                    1 if looked.load(Ordering::Acquire) => LIGHT,
                    1 if reader.reads() > 0 => GREY,
                    1 => DARK,
                    _ => HOME,
                };
                (0..BASE.0 as usize * BASE.1 as usize)
                    .map(|pixel| (pixel, if pixel == 0 { first } else { PLAIN }))
                    .collect()
            }));
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{took_ms}: {:?}", run.receipt);
        assert_eq!(
            run.said(),
            [
                format!("pressed 1/8 {press}"),
                "cleared home after 1".to_owned()
            ]
        );
        assert_eq!(bench.inputs(), [STEP, input], "{took_ms}");
        assert_eq!(bench.reader.reads(), reads, "{took_ms}");
        bench.close();
    }
}

/// Item 31: telling whether a page is on the last look may take the time the press needs, 500 ms after
/// it and the 3000 it keeps. After more than a second the limits are asked again: of a `max_ms` of
/// 10000, of which 2800 went before that look, 3700 ms leave just enough and 3701 do not; nor do 6000
/// of a package of 12 s, on which the screen came 3000 ms before.
#[test]
fn us3_a_last_look_that_took_the_time_of_a_press_leaves_the_screen() {
    for (max_ms, timeout_ms, took_ms, left) in [
        (10_000, 50_000, 3_700, None),
        (10_000, 50_000, 3_701, Some("left time_used after 0")),
        (60_000, 12_000, 1_001, None),
        (60_000, 12_000, 6_000, Some("left run_time_short after 0")),
    ] {
        let mut game = Game::declaring(member_with(&[("max_ms", json!(max_ms))]));
        game.packs = vec![Package {
            timeout_ms,
            ..startup()
        }];
        game.page_text = true;
        let bench = bench(&game);
        slow_look_after_the_read(&bench, took_ms);
        bench.show(vec![vec![TITLE], vec![POPUP], vec![HOME]]);
        let run = bench.run(STARTUP);
        assert_eq!(
            run.succeeded(),
            left.is_none(),
            "{took_ms}: {:?}",
            run.receipt
        );
        match left {
            Some(left) => {
                assert_eq!(run.said(), [left], "{took_ms}");
                assert_eq!(bench.inputs(), [STEP], "{took_ms}");
            }
            None => {
                assert_eq!(
                    run.said(),
                    ["pressed 1/8 close_word close-a", "cleared home after 1"],
                    "{took_ms}"
                );
                assert_eq!(bench.inputs(), [STEP, CLOSE_A], "{took_ms}");
            }
        }
        assert_eq!(bench.reader.reads(), 1, "{took_ms}");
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

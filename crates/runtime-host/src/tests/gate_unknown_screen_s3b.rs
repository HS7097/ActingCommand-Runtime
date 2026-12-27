// SPDX-License-Identifier: AGPL-3.0-only

//! The coordinator's rulings of 12-26 on the unknown screen, items 33 to 37, 46 to 54 and 56, and of their
//! reviews (contracts/contained-page-observation.md, "A screen no page is recognised on"): the icons of
//! the declaration, the back key, a screen that does not stand still, a frame that shows no screen, one
//! choice word alone, and what comes between a press and the screen after it. The fixture, its screens,
//! words and packages are `gate_unknown_screen_s2`'s, on the manual Runtime clock, which moves on by the
//! waits of a run alone.
//!
//! The package's press is followed by the frames of its own wait, 200 ms apart while each differs from
//! the one before it by a change. The icons are two pictures of four flat quadrants, 4 by 4 pixels, each
//! the other's opposite.

use super::super::gate_463_train_key::registry_tables;
use super::gate_unknown_screen_s3a::{
    CLOSING, ONE_NOTICE, counted_pages, drift, frames_between_inputs, moving_texts,
};
use super::*;
use actingcommand_execution_kernel::StepKey;

// ---- The icons.

const ICON_SIDE: usize = 4;
const FIRST_ICON: &str = "icon/first";
const SECOND_ICON: &str = "icon/second";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Icon {
    First,
    Second,
}

/// Each icon alone, and both.
const FIRST: &[Icon] = &[Icon::First];
const BOTH: &[Icon] = &[Icon::First, Icon::Second];

/// The middles of the icons' boxes, on the base.
const FIRST_AT: InputAction = InputAction::Tap { x: 11, y: 4 };
const SECOND_AT: InputAction = InputAction::Tap { x: 5, y: 5 };

impl Icon {
    /// The left and top pixel it is drawn at, on a frame of the base's size.
    const fn corner(self) -> (usize, usize) {
        match self {
            Self::First => (9, 2),
            Self::Second => (3, 3),
        }
    }

    fn pixel(self, across: usize, down: usize) -> Colour {
        let falling = (across < ICON_SIDE / 2) == (down < ICON_SIDE / 2);
        if falling == (self == Self::First) {
            [30, 30, 30]
        } else {
            [230, 230, 230]
        }
    }

    /// Its template, a PNG.
    fn picture(self) -> Vec<u8> {
        let side = u32::try_from(ICON_SIDE).expect("a small side");
        let pixels = (0..ICON_SIDE)
            .flat_map(|down| (0..ICON_SIDE).flat_map(move |across| self.pixel(across, down)))
            .collect();
        Frame::from_pixels(
            side,
            side,
            pixels,
            PixelFormat::Rgb8,
            CaptureBackendName::FixtureSimulation,
        )
        .expect("the icon")
        .png_for_artifact()
        .expect("the icon's PNG")
    }
}

/// Gives the feature package `package` a template of each icon, searched on the whole frame.
pub(super) fn add_icons(package: &mut Package) {
    package.members["defaults"] = json!({
        "template_threshold": 0.9, "color_max_distance": 0.0, "match_metric": "ccoeff_normed"
    });
    package.members["verify_templates"] = json!([
        {"id": FIRST_ICON, "template": "assets/first.png", "region": {"mode": "full_frame"}},
        {"id": SECOND_ICON, "template": "assets/second.png", "region": {"mode": "full_frame"}}
    ]);
    package.pictures = vec![
        (
            "resources/operations/task/assets/first.png",
            Icon::First.picture(),
        ),
        (
            "resources/operations/task/assets/second.png",
            Icon::Second.picture(),
        ),
    ];
}

// ---- What the device shows.

/// One frame of the device.
#[derive(Debug, Clone, Copy)]
enum Picture {
    /// A screen, as [`paint`] draws it.
    Of(Colour),
    /// The same with icons on it.
    With(Colour, &'static [Icon]),
    /// A frame of this colour alone.
    Blank(Colour),
}

/// The colour of a blank frame no screen is near to.
const DARK: Colour = [16, 16, 16];

/// `title` before the first input; after it what `picture` answers for the inputs so far, from 1, and
/// how many frames were taken since the last of them.
fn film(bench: &Bench, picture: impl Fn(usize, usize) -> Picture + Send + Sync + 'static) {
    let shown = std::sync::Mutex::new((usize::MAX, 0_usize));
    draw(&bench.state, move |inputs, pixels| {
        let mut shown = shown.lock().expect("the shown frames");
        if shown.0 != inputs {
            *shown = (inputs, 0);
        }
        let picture = if inputs == 0 {
            Picture::Of(TITLE)
        } else {
            picture(inputs, shown.1)
        };
        shown.1 += 1;
        match picture {
            Picture::Of(colour) => (colour, Vec::new()),
            Picture::With(colour, icons) => (colour, drawn(icons)),
            Picture::Blank(colour) => (colour, vec![(pixels - 1, colour)]),
        }
    });
}

/// The pixels of `icons` on a frame of the base's size.
fn drawn(icons: &[Icon]) -> Pixels {
    let width = usize::try_from(BASE.0).expect("the base's width");
    icons
        .iter()
        .flat_map(|&icon| {
            let (left, top) = icon.corner();
            (0..ICON_SIDE).flat_map(move |down| {
                (0..ICON_SIDE).map(move |across| {
                    let pixel = (top + down) * width + left + across;
                    (pixel, icon.pixel(across, down))
                })
            })
        })
        .collect()
}

/// After the `n`-th input the device shows `pictures[n - 1]`, the last one after that.
fn show_pictures(bench: &Bench, pictures: Vec<Picture>) {
    film(bench, move |inputs, _| {
        pictures[(inputs - 1).min(pictures.len() - 1)]
    });
}

/// The cards of one dialog, which take each other's place by a change of the whole frame.
const CARDS: [Colour; 3] = [[16, 64, 232], [16, 128, 232], [16, 192, 232]];

fn card(turn: usize) -> Picture {
    Picture::Of(CARDS[turn % CARDS.len()])
}

/// `close-a` on every card at the same place, beside a sentence.
fn card_texts(colour: Colour, _earlier: usize) -> Option<Vec<Text>> {
    CARDS.contains(&colour).then(|| {
        vec![
            (SENTENCE, rect(0, 0, 3, 1), 0.9),
            ("close-a", rect(4, 2, 6, 3), 0.9),
        ]
    })
}

/// A bench of the startup package, a step of which waits for 30 s, over [`member_with`] `values` and
/// the feature package with the icons.
fn patient_bench(values: &[(&str, Value)]) -> Bench {
    let mut game = Game::declaring(member_with(values));
    game.packs = vec![startup().patient()];
    game.icons = true;
    bench(&game)
}

/// [`patient_bench`] of the plain member, on which every card has [`card_texts`].
fn card_bench() -> Bench {
    let bench = patient_bench(&[]);
    *bench.reader.own.lock().expect("own texts") = Some(Box::new(card_texts));
    bench
}

/// A bench of the startup package over the plain member, a step of which waits for `step_ms`, at most 60 s.
fn long_bench(step_ms: u64) -> Bench {
    let mut game = Game::declaring(member());
    game.packs = vec![Package {
        step_timeout_ms: step_ms,
        timeout_ms: 100_000,
        ..startup()
    }];
    bench(&game)
}

/// Writes `texts` on the screens of `bench` and notes when each of them is read, on the Runtime clock.
fn note_reads(
    bench: &Bench,
    texts: fn(Colour) -> Option<Vec<Text>>,
) -> Arc<std::sync::Mutex<Vec<u64>>> {
    let times = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (noted, clock) = (Arc::clone(&times), Arc::clone(&bench.clock));
    *bench.reader.own.lock().expect("own texts") =
        Some(Box::new(move |colour: Colour, _: usize| {
            noted.lock().expect("the times").push(clock.monotonic_ms());
            texts(colour)
        }));
    times
}

/// The first of each two reads noted in `times`, in milliseconds after the very first.
fn pairs(times: &std::sync::Mutex<Vec<u64>>) -> Vec<u64> {
    let times = times.lock().expect("the times");
    times.iter().step_by(2).map(|at| at - times[0]).collect()
}

/// A bench over [`member_with`] `values` and the feature package with the icons.
fn icon_bench(values: &[(&str, Value)]) -> Bench {
    let mut game = Game::declaring(member_with(values));
    game.icons = true;
    bench(&game)
}

// ---- The icons (items 33 to 35).

/// Item 33 and 34: a screen without a word on which the declared icon is found is pressed in the middle
/// of the icon's box, not at a position; where the icon did nothing, the positions follow; where it is
/// not found, the first position is pressed. A close word goes before the icon.
#[test]
fn us3b_an_icon_is_pressed_before_a_position() {
    let with = |colour: Colour| Picture::With(colour, FIRST);
    let home = Picture::Of(HOME);
    for (pictures, notes, inputs, reads) in [
        (
            vec![with(PLAIN), home],
            vec!["pressed 1/8 icon icon/first", "cleared home after 1"],
            vec![STEP, FIRST_AT],
            1,
        ),
        (
            vec![Picture::Of(PLAIN), home],
            vec!["pressed 1/8 position blank", "cleared home after 1"],
            vec![STEP, BLANK],
            1,
        ),
        (
            vec![with(PLAIN), with(PLAIN), home],
            vec![
                "pressed 1/8 icon icon/first",
                "pressed 2/8 position blank unchanged",
                "cleared home after 2",
            ],
            vec![STEP, FIRST_AT, BLANK],
            2,
        ),
        (
            vec![with(POPUP), with(POPUP), with(POPUP), home],
            vec![
                "pressed 1/8 close_word close-a",
                "pressed 2/8 icon icon/first unchanged",
                "pressed 3/8 position blank unchanged",
                "cleared home after 3",
            ],
            vec![STEP, CLOSE_A, FIRST_AT, BLANK],
            3,
        ),
    ] {
        let bench = icon_bench(&[("icon_targets", json!([FIRST_ICON]))]);
        show_pictures(&bench, pictures.clone());
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{pictures:?}: {:?}", run.receipt);
        assert_eq!(run.said(), notes, "{pictures:?}");
        assert_eq!(bench.inputs(), inputs, "{pictures:?}");
        assert_eq!(bench.reader.reads(), reads, "{pictures:?}");
        bench.close();
    }
}

/// Item 34: an icon a press brought is pressed after two looks that show its screen still and the last
/// one, as a word is, not after the whole of `settle_ms`.
#[test]
fn us3b_an_icon_does_not_wait_for_settle_ms() {
    let bench = icon_bench(&[
        ("icon_targets", json!([FIRST_ICON])),
        ("settle_ms", json!(5_000)),
    ]);
    show_pictures(
        &bench,
        vec![
            Picture::Of(POPUP),
            Picture::With(PLAIN, FIRST),
            Picture::Of(HOME),
        ],
    );
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "pressed 1/8 close_word close-a",
            "pressed 2/8 icon icon/first changed",
            "cleared home after 2"
        ]
    );
    assert_eq!(bench.inputs(), [STEP, CLOSE_A, FIRST_AT]);
    assert_eq!(frames_between_inputs(&run.events)[2], 3);
    bench.close();
}

/// Items 33 and 34: both icons are on the screen. That is no question: each is pressed once, in the
/// order they are declared in.
#[test]
fn us3b_two_icons_are_pressed_in_the_order_they_are_declared() {
    let bench = icon_bench(&[("icon_targets", json!([SECOND_ICON, FIRST_ICON]))]);
    let both = Picture::With(PLAIN, BOTH);
    show_pictures(&bench, vec![both, both, Picture::Of(HOME)]);
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "pressed 1/8 icon icon/second",
            "pressed 2/8 icon icon/first unchanged",
            "cleared home after 2"
        ]
    );
    assert_eq!(bench.inputs(), [STEP, SECOND_AT, FIRST_AT]);
    bench.close();
}

/// Item 35: a press leads to a page only the page list holds. Without a word it is pressed by the first
/// icon found on it, once: where that did nothing the page is left, with neither the other icon nor a
/// position nor the back key tried. Without an icon the wait has it back, and where it has a word that
/// is pressed alone.
#[test]
fn us3b_a_listed_page_is_pressed_by_its_first_icon_alone() {
    let icon = "pressed 2/8 icon icon/first changed";
    let word = "pressed 2/8 close_word close-b changed";
    let left = "left no_gesture_left after 2";
    for (page, passes, notes, inputs) in [
        (
            Picture::With(SHELF, BOTH),
            true,
            vec![icon, "cleared home after 2"],
            vec![FIRST_AT],
        ),
        (
            Picture::With(SHELF, BOTH),
            false,
            vec![icon, left],
            vec![FIRST_AT],
        ),
        (
            Picture::Of(SHELF),
            false,
            vec!["cleared shelf after 1"],
            Vec::new(),
        ),
        (
            Picture::With(LISTED, BOTH),
            false,
            vec![word, left],
            vec![CLOSE_B],
        ),
    ] {
        let bench = icon_bench(&[
            ("icon_targets", json!([FIRST_ICON, SECOND_ICON])),
            ("back_key", json!(true)),
        ]);
        let after = if passes { Picture::Of(HOME) } else { page };
        show_pictures(&bench, vec![Picture::Of(POPUP), page, after]);
        let run = bench.run(STARTUP);
        assert_eq!(run.succeeded(), passes, "{page:?}: {:?}", run.receipt);
        let first = "pressed 1/8 close_word close-a";
        assert_eq!(run.said(), [vec![first], notes].concat(), "{page:?}");
        assert_eq!(
            bench.inputs(),
            [vec![STEP, CLOSE_A], inputs].concat(),
            "{page:?}"
        );
        bench.close();
    }
}

/// The second sample of the design: a greeting without a word does nothing on its blank place and goes
/// on at its middle; the letter after it shows the icon alone, which leads home.
#[test]
fn us3b_a_greeting_and_a_letter_are_passed_by_a_position_and_an_icon() {
    let bench = icon_bench(&[("icon_targets", json!([FIRST_ICON]))]);
    show_pictures(
        &bench,
        vec![
            Picture::Of(PLAIN),
            Picture::Of(PLAIN),
            Picture::With(PLAIN_TOO, FIRST),
            Picture::Of(HOME),
        ],
    );
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "pressed 1/8 position blank",
            "pressed 2/8 position middle unchanged",
            "pressed 3/8 icon icon/first changed",
            "cleared home after 3"
        ]
    );
    assert_eq!(bench.inputs(), [STEP, BLANK, MIDDLE, FIRST_AT]);
    assert_eq!(bench.reader.reads(), 3);
    bench.close();
}

// ---- The back key (item 36).

/// What the three positions of [`member`] and the back key after them are recorded as.
const FOUR_BLIND: [&str; 4] = [
    "pressed 1/8 position blank",
    "pressed 2/8 position middle unchanged",
    "pressed 3/8 position back unchanged",
    "pressed 4/8 back_key back_key unchanged",
];

/// Item 36: after every position did nothing the back key is pressed once, where the declaration says so
/// and the table of the instance's backends says that its input sends it: the emulator's own input.
/// `minitouch` sends none, and without the declaration's word none is asked for: the screen is left with
/// nothing recorded of the key.
#[test]
fn us3b_the_back_key_comes_after_every_position_where_the_device_sends_it() {
    let (nemu, minitouch) = registry_tables();
    for (case, back_key, table, sent) in [
        ("declared and sent", true, nemu.clone(), true),
        ("declared and not sent", true, minitouch, false),
        ("not declared", false, nemu, false),
    ] {
        let game = Game::declaring(member_with(&[("back_key", json!(back_key))]));
        let bench = bench_on(&game, BASE, Device::Declaring(table));
        let plain = Picture::Of(PLAIN);
        show_pictures(&bench, vec![plain, plain, plain, plain, Picture::Of(HOME)]);
        let run = bench.run(STARTUP);
        assert_eq!(run.succeeded(), sent, "{case}: {:?}", run.receipt);
        let places = vec![STEP, BLANK, MIDDLE, BACK];
        let (notes, inputs) = if sent {
            (
                [&FOUR_BLIND[..], &["cleared home after 4"]].concat(),
                [places, vec![StepKey::Back.action()]].concat(),
            )
        } else {
            (
                [&FOUR_BLIND[..3], &["left no_gesture_left after 3"]].concat(),
                places,
            )
        };
        assert_eq!(run.said(), notes, "{case}");
        assert_eq!(bench.inputs(), inputs, "{case}");
        bench.close();
    }
}

/// A game on the wide base, its frames brought to it by their height, whose member has the back key and
/// one position that lies beyond the right edge of a frame of 240 by 180.
fn key_alone(package: Package) -> Game {
    let mut game = Game::declaring(member_with(&[
        (
            "positions",
            json!([{"id": "far", "x": 140, "y": 40, "width": 10, "height": 6,
                    "display_anchor": "top_left"}]),
        ),
        ("back_key", json!(true)),
    ]));
    game.packs = vec![Package {
        base: WIDE_BASE,
        ..package
    }];
    game.by_height = true;
    game
}

const NARROW: (u32, u32) = (240, 180);

/// Item 36: the key is blind as a position is. The screen a press brought gives way to the next page
/// before it stood for `settle_ms`: the key is not pressed. Where it stays, the key is pressed after the
/// looks of 3000 ms, its text read again, and the last look.
#[test]
fn us3b_the_back_key_waits_for_settle_ms() {
    let word = InputAction::Tap { x: 8, y: 12 };
    for (stays, notes, inputs) in [
        (
            false,
            vec!["pressed 1/8 close_word close-b", "cleared home after 1"],
            vec![word.clone()],
        ),
        (
            true,
            vec![
                "pressed 1/8 close_word close-b",
                "pressed 2/8 back_key back_key changed",
                "cleared home after 2",
            ],
            vec![word, StepKey::Back.action()],
        ),
    ] {
        let bench = bench_of(&key_alone(startup()), NARROW);
        let brought = if stays {
            vec![PLAIN]
        } else {
            vec![PLAIN, PLAIN, PLAIN, HOME]
        };
        bench.show(vec![vec![TITLE], vec![SECOND], brought, vec![HOME]]);
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{stays}: {:?}", run.receipt);
        assert_eq!(run.said(), notes, "{stays}");
        assert_eq!(bench.inputs()[1..], inputs, "{stays}");
        if stays {
            assert_eq!(frames_between_inputs(&run.events)[2], 5);
        }
        bench.close();
    }
}

/// Item 36, on an iOS handset, whose system has no key: with no position on its display there is nothing
/// to press, and the screen is left with nothing sent. The same root on an emulator presses the key.
#[test]
fn us3b_an_ios_handset_has_no_back_key() {
    let game = key_alone(two_steps(false));
    let screens = || vec![vec![PLAIN], vec![PLAIN], vec![TITLE], vec![HOME]];
    let handset = bench_on(&game, NARROW, Device::Handset);
    handset.show(screens());
    let run = handset.run(STARTUP);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    assert_eq!(run.said(), ["left position_unplaced after 0"]);
    assert!(handset.inputs().is_empty(), "{:?}", handset.inputs());
    handset.close();

    let emulator = bench_of(&game, NARROW);
    emulator.show(screens());
    let run = emulator.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 back_key back_key", "cleared title after 1"]
    );
    assert_eq!(emulator.inputs().first(), Some(&StepKey::Back.action()));
    emulator.close();
}

/// Item 36: the back key brings a dialog with two answers. The run ends with nothing of it pressed.
#[test]
fn us3b_a_question_the_back_key_brings_ends_the_run() {
    let bench = bench(&Game::declaring(member_with(&[("back_key", json!(true))])));
    let plain = Picture::Of(PLAIN);
    show_pictures(
        &bench,
        vec![plain, plain, plain, plain, Picture::Of(POPUP_ASKS)],
    );
    let run = bench.run(STARTUP);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    let failure = run.failure();
    assert_eq!(failure.code().as_str(), CHOICE_CODE);
    for (key, shown) in [
        ("close_words_shown", 1),
        ("choice_words_shown", 1),
        ("presses", 4),
    ] {
        assert_eq!(failure.value(key), Some(&json!(shown)), "{key}: {failure}");
    }
    assert_eq!(run.said(), FOUR_BLIND);
    assert_eq!(
        bench.inputs(),
        [STEP, BLANK, MIDDLE, BACK, StepKey::Back.action()]
    );
    bench.close();
}

/// The review of the items above: the table of the instance's backends says that its input sends a key,
/// and the input answers the back key as one it does not perform, nothing sent, as an emulator's library
/// without the calls does. The key is passed over as where the table says so: nothing is recorded of it,
/// the screen is left with nothing more to try, and the run goes on, its later frames of the capture
/// session it began with, which such a refusal does not close. No later screen of the run is pressed by
/// it. Each screen has one position.
#[test]
fn us3b_a_back_key_the_input_does_not_perform_is_passed_over() {
    let (nemu, _) = registry_tables();
    let mut game = Game::declaring(member_with(&[
        (
            "positions",
            json!([{"id": "blank", "x": 0, "y": 6, "width": 2, "height": 2}]),
        ),
        ("back_key", json!(true)),
    ]));
    game.packs = vec![startup().patient()];
    let bench = bench_on(&game, BASE, Device::Declaring(nemu));
    // The input after the second read is the key's.
    let device = Arc::clone(&bench.state);
    *bench.reader.own.lock().expect("own texts") =
        Some(Box::new(move |_: Colour, earlier: usize| {
            if earlier == 1 {
                *device.input_error_once.lock().expect("input error") = Some(
                    DeviceError::fatal("a library without the key calls").with_input_unsupported(),
                );
            }
            None
        }));
    let device = Arc::downgrade(&bench.state);
    film(&bench, move |inputs, frame| {
        let refused = device
            .upgrade()
            .is_some_and(|state| inputs_of(&state).contains(&StepKey::Back.action()));
        Picture::Of(match inputs {
            1 => PLAIN,
            2 if !refused => PLAIN,
            2 => PLAIN_TOO,
            _ if frame < 4 => PLAIN_TOO,
            _ => HOME,
        })
    });
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    let left = "left no_gesture_left after 1";
    assert_eq!(
        run.said(),
        [
            "pressed 1/8 position blank",
            left,
            "pressed 2/8 position blank",
            left
        ]
    );
    // The fake input notes the key it refuses.
    assert_eq!(bench.inputs(), [STEP, BLANK, StepKey::Back.action(), BLANK]);
    bench.close();
}

/// Since 0.12.190, item 36 on an instance configured with the emulator's own input, whose back key the
/// host refuses without a frame: the handling's key goes out as its taps do, once, each naming the frame
/// taken right before it. Where the input fails the key, as it fails one whose frame is no longer the
/// display's, the key is not one the input does not perform: it is not passed over and not recorded as
/// pressed, nothing is pressed after it, and the run ends failed.
#[test]
fn us3b_the_back_key_of_an_emulators_own_input_goes_on_the_frame_taken_last() {
    for fails in [false, true] {
        let (nemu, _) = registry_tables();
        let mut game = Game::declaring(member_with(&[
            (
                "positions",
                json!([{"id": "blank", "x": 0, "y": 6, "width": 2, "height": 2}]),
            ),
            ("back_key", json!(true)),
        ]));
        game.packs = vec![startup().patient()];
        let bench = bench_on(&game, BASE, Device::Nemu(nemu));
        // The input after the second read is the key's.
        let device = Arc::clone(&bench.state);
        *bench.reader.own.lock().expect("own texts") =
            Some(Box::new(move |_: Colour, earlier: usize| {
                if fails && earlier == 1 {
                    *device.input_error_once.lock().expect("input error") = Some(
                        DeviceError::fatal("Nemu input frame target or geometry changed"),
                    );
                }
                None
            }));
        let plain = Picture::Of(PLAIN);
        show_pictures(&bench, vec![plain, plain, Picture::Of(HOME)]);
        let run = bench.run(STARTUP);
        assert_eq!(run.succeeded(), !fails, "{fails}: {:?}", run.receipt);
        let mut said = vec!["pressed 1/8 position blank"];
        if !fails {
            said.extend([
                "pressed 2/8 back_key back_key unchanged",
                "cleared home after 2",
            ]);
        }
        assert_eq!(run.said(), said, "{fails}");
        assert_eq!(
            bench.inputs(),
            [STEP, BLANK, StepKey::Back.action()],
            "{fails}"
        );
        let mut last = None;
        let mut taken = Vec::new();
        for event in &run.events {
            match event.payload() {
                EventPayload::Capture(CapturePayload::Completed(_)) => {
                    last = event.links().frame_id().copied();
                }
                EventPayload::Input(InputPayload::Intent(_)) => taken.push(last),
                _ => {}
            }
        }
        assert!(taken.iter().all(Option::is_some), "{fails}: {taken:?}");
        assert_eq!(
            intents(&run.events)
                .iter()
                .map(|(_, intent)| intent.before_frame_id)
                .collect::<Vec<_>>(),
            taken,
            "{fails}: the frame right before each input"
        );
        bench.close();
    }
}

// ---- What comes between a press and the screen after it.

/// Item 28, as the review of the items above asks for it: a press on a dialog does nothing, but another
/// screen shows before the same one stands again: for one look; for four, no two alike, the last of
/// which is read as one that moves, with the look after it; or a page only the page list holds. What was
/// tried on the dialog stays tried, and its first position comes next; the dialog stands since it is
/// back, 1000, 4000 and 1000 ms after the first of the looks, not since before the press: the position is
/// pressed 3000 ms after that. With nothing in between it is pressed at the third look.
#[test]
fn us3b_a_screen_that_is_back_stands_anew_before_a_position_is_pressed() {
    for (between, frames, reads) in [
        (vec![], 3, 2),
        (vec![PLAIN_TOO], 6, 3),
        (vec![CARDS[0], CARDS[1], CARDS[2], CARDS[0]], 10, 5),
        (vec![SHELF], 6, 3),
    ] {
        let bench = bench(&Game::declaring(member()));
        let after = [between.clone(), vec![POPUP]].concat();
        bench.show(vec![vec![TITLE], vec![POPUP], after, vec![HOME]]);
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{between:?}: {:?}", run.receipt);
        assert_eq!(
            run.said(),
            [
                "pressed 1/8 close_word close-a",
                "pressed 2/8 position blank unchanged",
                "cleared home after 2"
            ],
            "{between:?}"
        );
        assert_eq!(bench.inputs(), [STEP, CLOSE_A, BLANK], "{between:?}");
        assert_eq!(frames_between_inputs(&run.events)[2], frames, "{between:?}");
        assert_eq!(bench.reader.reads(), reads, "{between:?}");
        bench.close();
    }
}

// ---- One choice word alone (item 49).

/// The last channel of a screen of [`drift`] with one choice word.
const BREAKING_OFF: u8 = 96;

/// Item 49: a still screen shows one choice word and no other declared word, as a download shows beside
/// its progress. Nothing of it is pressed, no position either, and the run does not end by it: the
/// screen is left, once, and not read again. On the first screen of a handling the step's wait runs out,
/// and the run fails as over a root without the member. After a press the screen goes on so slowly that
/// each look differs from the one before it by less than a change; `home` follows, and the run succeeds.
#[test]
fn us3b_one_choice_word_alone_leaves_a_still_screen() {
    let screens = [vec![TITLE], vec![CHOICE]];
    let first = bench(&Game::declaring(member()));
    first.show(screens.to_vec());
    let run = first.run(STARTUP);
    assert_eq!(run.said(), ["left lone_choice after 0"]);
    assert_eq!(first.inputs(), [STEP]);
    assert_eq!(first.reader.reads(), 1);
    assert_eq!(
        run.failure().code().as_str(),
        failure_without_the_member(&screens)
    );
    first.close();

    let slow = patient_bench(&[]);
    *slow.reader.own.lock().expect("own texts") = Some(Box::new(|colour: Colour, _: usize| {
        matches!(colour, [16, _, BREAKING_OFF]).then(|| vec![("choice-a", rect(4, 2, 6, 3), 0.9)])
    }));
    film(&slow, |inputs, frame| {
        Picture::Of(match inputs {
            1 => POPUP,
            _ if frame < 8 => drift(frame % 2, BREAKING_OFF),
            _ => HOME,
        })
    });
    let run = slow.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-a", "left lone_choice after 1"]
    );
    assert_eq!(slow.inputs(), [STEP, CLOSE_A]);
    assert_eq!(slow.reader.reads(), 2);
    slow.close();
}

/// Item 53: a press on a dialog brings a still screen with one choice word alone, in a step whose own
/// limit is 1000 ms, less than the handling takes. The wait has that time back: 800 ms of its limit were
/// left before it, and the page that comes after the screen's fourth frame, 600 ms into them, is what
/// the step waits for. This once: a page after its ninth frame comes too late, as the frames that show
/// the screen still are the wait's own time. Where another application is in front the screen is left for
/// that, and the wait, whose limit the handling used up, ends.
#[test]
fn us3b_one_choice_word_alone_gives_the_wait_its_time_back() {
    let (own, other) = ("neutral.application", "neutral.other");
    for (front, frames, left, passes) in [
        (own, 4, "left lone_choice after 1", true),
        (own, 9, "left lone_choice after 1", false),
        (other, 4, "left other_application after 1", false),
    ] {
        let bench = bench(&Game::declaring(member()));
        film(&bench, move |inputs, frame| {
            Picture::Of(match inputs {
                1 => POPUP,
                _ if frame < frames => CHOICE,
                _ => HOME,
            })
        });
        bench.front_from(2, Some(front));
        let run = bench.run(STARTUP);
        assert_eq!(
            run.succeeded(),
            passes,
            "{front}, {frames}: {:?}",
            run.receipt
        );
        assert_eq!(
            run.said(),
            ["pressed 1/8 close_word close-a", left],
            "{front}, {frames}"
        );
        assert_eq!(bench.inputs(), [STEP, CLOSE_A], "{front}, {frames}");
        assert_eq!(bench.reader.reads(), 2, "{front}, {frames}");
        bench.close();
    }
}

// ---- Screens that do not stand still (items 37, 46, 48, 50 and 52).

/// Items 37, 46 and 50, the shape met in production: the cards of a dialog take each other's place by a
/// change of the whole frame, at every look or at every other one, and its close word stays where it is.
/// No card stands for `settle_ms`. After as long two looks a second apart are read, and the word both
/// have at one place is pressed, once, after one more look.
///
/// At every look: the sixteenth frame comes 3000 ms after the first and is read, and so is the one a
/// second later. At every other one: each two frames alike start a handling, which a later look breaks
/// 1200, 2600 and 4000 ms after the first frame; the last break is the thirteen frames' eleventh.
#[test]
fn us3b_cards_that_turn_are_pressed_by_the_word_two_looks_have() {
    for (each, frames) in [(1, 18), (2, 13)] {
        let bench = card_bench();
        film(&bench, move |inputs, frame| match inputs {
            1 => card(frame / each),
            _ => Picture::Of(HOME),
        });
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{each}: {:?}", run.receipt);
        assert_eq!(
            run.said(),
            ["pressed 1/8 close_word close-a", "cleared home after 1"],
            "{each}"
        );
        assert_eq!(bench.inputs(), [STEP, CLOSE_A], "{each}");
        assert_eq!(bench.reader.reads(), 2, "{each}");
        assert_eq!(frames_between_inputs(&run.events)[1], frames, "{each}");
        bench.close();
    }
}

/// Item 37: the screen changes at every look, between two looks of which one has the close word. Nothing
/// is pressed where the other has none, has it 9 pixels on, has another one, has a second one, has a
/// choice word beside it or alone, was not read whole, or has the word below the target's floor; nor
/// does the run end where one shows a choice word alone and the other a close word beside it; nor,
/// where neither has a word, is a position, the icon both show or the back key pressed. The text is
/// read twice at most in every `settle_ms` of the step's 30 s; where neither look has a word, after 3,
/// 6 and 12 s of them, and the next time would be after 24 more (item 52).
#[test]
fn us3b_a_screen_that_moves_is_pressed_by_nothing_less() {
    // The word at the same place on both but for 9 pixels.
    let apart = |colour: Colour, _: usize| -> Option<Vec<Text>> {
        let x = match CARDS.iter().position(|card| *card == colour)? {
            0 => 0,
            _ => 9,
        };
        Some(vec![("close-a", rect(x, 2, 6, 3), 0.9)])
    };
    for looks in [
        [POPUP, PLAIN],
        [CARDS[0], CARDS[1]],
        [POPUP, SECOND],
        [POPUP, TWO_BUTTONS],
        [POPUP, COUNTING_ASKS],
        [POPUP, CHOICE],
        [POPUP, DROPPED],
        [POPUP, UNSURE],
        [CHOICE, COUNTING_ASKS],
        [PLAIN, PLAIN_TOO],
    ] {
        let bench = patient_bench(&[
            ("icon_targets", json!([FIRST_ICON])),
            ("back_key", json!(true)),
        ]);
        *bench.reader.own.lock().expect("own texts") = Some(Box::new(apart));
        film(&bench, move |_, frame| {
            Picture::With(looks[frame % looks.len()], FIRST)
        });
        let run = bench.run(STARTUP);
        assert!(!run.succeeded(), "{looks:?}: {:?}", run.receipt);
        assert!(run.said().is_empty(), "{looks:?}: {:?}", run.said());
        assert_eq!(bench.inputs(), [STEP], "{looks:?}");
        let reads = bench.reader.reads();
        let most = if looks == [PLAIN, PLAIN_TOO] { 6 } else { 20 };
        assert!((4..=most).contains(&reads), "{looks:?}: {reads}");
        bench.close();
    }
}

/// Item 52: an animation without a word goes on for 52 s, another picture at every look, and a still
/// dialog with a word follows. The reads of it leave the run the time for the dialog: nothing is
/// recorded of the animation, `max_ms` is not used up by it, and the dialog is pressed by its word. The
/// time to the next two reads doubles from `settle_ms` on: they come 3, 10, 23 and 48 s after its first
/// picture. Two reads, a second apart, are made only where they leave the time a still screen takes, in
/// all 10500 ms: of a `max_ms` of 12500 three pairs, a second each, leave 9500, and the fourth is passed
/// over. Each read of the dialog is the last one.
#[test]
fn us3b_a_long_animation_leaves_the_time_for_the_dialog_after_it() {
    for (max_ms, reads) in [(60_000, 9), (12_500, 7)] {
        let mut game = Game::declaring(member_with(&[("max_ms", json!(max_ms))]));
        game.packs = vec![Package {
            step_timeout_ms: 60_000,
            timeout_ms: 100_000,
            ..startup()
        }];
        let bench = bench(&game);
        let clock = Arc::clone(&bench.clock);
        let origin = std::sync::OnceLock::<u64>::new();
        film(&bench, move |inputs, frame| {
            let now = clock.monotonic_ms();
            let shown_ms = now - *origin.get_or_init(|| now);
            Picture::Of(match inputs {
                1 if shown_ms < 52_000 => [PLAIN, PLAIN_TOO][frame % 2],
                1 => POPUP,
                _ => HOME,
            })
        });
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{max_ms}: {:?}", run.receipt);
        assert_eq!(
            run.said(),
            ["pressed 1/8 close_word close-a", "cleared home after 1"],
            "{max_ms}"
        );
        assert_eq!(bench.inputs(), [STEP, CLOSE_A], "{max_ms}");
        assert_eq!(bench.reader.reads(), reads, "{max_ms}");
        bench.close();
    }
}

/// Item 52: an animation without a word goes on while the press waits for its page for 80 s, which its own
/// `expect_after` says, as a package's `step_timeout_ms` is at most 60 s; and the request gives the run 100
/// s, not the 60 a request has that says nothing. The time to the next two reads of the animation doubles
/// from 3000 ms to 24000, eight times `settle_ms`, and stays there: it starts with the frame after the last
/// look of the two before, a second after the first of them. A fifth time would otherwise be 48000 and no
/// fifth two were made. The wait then runs out and leaves the step unconfirmed.
#[test]
fn us3b_the_reads_of_an_animation_are_at_most_eight_settle_ms_apart() {
    let mut package = Package {
        timeout_ms: 100_000,
        ..startup()
    };
    package.members["operations"][0]["expect_after"] =
        json!({"page_id": "home", "timeout_ms": 80_000});
    let mut game = Game::declaring(member());
    game.packs = vec![package];
    let bench = bench(&game);
    let times = note_reads(&bench, |_| None);
    film(&bench, |_, frame| {
        Picture::Of([PLAIN, PLAIN_TOO][frame % 2])
    });
    let request = request_at(&bench.packages.join(GAME).join(STARTUP))
        .with_response_deadline_ms(100_000)
        .expect("the request's deadline");
    let run = bench.run_request(request);
    assert_eq!(
        run.failure().code().as_str(),
        "contained_task_step_unconfirmed",
        "{:?}",
        run.receipt
    );
    assert_eq!(bench.inputs(), [STEP], "{:?}", run.receipt);
    assert_eq!(
        pairs(&times),
        [0, 7_000, 20_000, 45_000, 70_000],
        "{:?}",
        run.receipt
    );
    assert!(run.said().is_empty(), "{:?}: {:?}", run.said(), run.receipt);
    bench.close();
}

/// Item 52: two pairs of reads of an animation find no word, and the third, 12 s after the second, finds
/// one: a choice word alone on cards that turn, by which nothing is done. The next ones come every
/// `settle_ms` again.
#[test]
fn us3b_a_word_that_is_read_brings_the_reads_back_to_every_settle_ms() {
    let bench = patient_bench(&[]);
    let times = note_reads(&bench, |colour| {
        CARDS
            .contains(&colour)
            .then(|| vec![("choice-a", rect(4, 2, 6, 3), 0.9)])
    });
    let reader = Arc::clone(&bench.reader);
    film(&bench, move |_, frame| {
        if reader.reads() < 4 {
            Picture::Of([PLAIN, PLAIN_TOO][frame % 2])
        } else {
            card(frame)
        }
    });
    let run = bench.run(STARTUP);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    assert!(run.said().is_empty(), "{:?}", run.said());
    assert_eq!(bench.inputs(), [STEP]);
    assert_eq!(pairs(&times)[..5], [0, 7_000, 20_000, 24_000, 28_000]);
    bench.close();
}

/// Item 52: the package has 6 s in all, too little for the next step on either of two still screens that
/// follow each other while its step waits. The run says so once.
#[test]
fn us3b_a_run_too_short_for_the_next_step_says_so_once() {
    let mut game = Game::declaring(member());
    game.packs = vec![Package {
        timeout_ms: 6_000,
        ..startup().patient()
    }];
    let bench = bench(&game);
    bench.show(vec![
        vec![TITLE],
        [vec![PLAIN; 4], vec![PLAIN_TOO]].concat(),
    ]);
    let run = bench.run(STARTUP);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    assert_eq!(run.said(), ["left run_time_short after 0"]);
    assert_eq!(bench.inputs(), [STEP]);
    assert_eq!(bench.reader.reads(), 0);
    assert!(frames_between_inputs(&run.events)[1] > 6);
    bench.close();
}

/// Item 48: both looks of the cards show the same buttons. A close word and a choice word, two close
/// words, or two words read as one box: the screen asks something, and the run ends with nothing of it
/// pressed, both words counted. A choice word alone, as a download shows beside its progress: nothing
/// is pressed and the run does not end by it, though three pairs of reads and more say the same; the
/// step waits out its 30 s, the text read twice at most in every `settle_ms` of them.
#[test]
fn us3b_a_screen_that_moves_ends_the_run_by_two_buttons_not_by_a_lone_one() {
    let (first, second) = (rect(4, 2, 6, 3), rect(2, 5, 4, 2));
    for (words, counts) in [
        (vec![("close-a", first), ("choice-a", second)], Some((1, 1))),
        (vec![("close-a", first), ("close-b", second)], Some((2, 0))),
        (vec![("close-a choice-a", first)], Some((1, 1))),
        (vec![("choice-a", first)], None),
    ] {
        let bench = patient_bench(&[]);
        let shown = words.clone();
        *bench.reader.own.lock().expect("own texts") =
            Some(Box::new(move |colour: Colour, _: usize| {
                CARDS.contains(&colour).then(|| {
                    shown
                        .iter()
                        .map(|(text, place)| (*text, *place, 0.9))
                        .collect()
                })
            }));
        film(&bench, |_, frame| card(frame));
        let run = bench.run(STARTUP);
        assert!(!run.succeeded(), "{words:?}: {:?}", run.receipt);
        let failure = run.failure();
        let reads = bench.reader.reads();
        match counts {
            Some((close_words, choice_words)) => {
                assert_eq!(failure.code().as_str(), CHOICE_CODE, "{words:?}");
                for (key, shown) in [
                    ("close_words_shown", close_words),
                    ("choice_words_shown", choice_words),
                    ("presses", 0),
                ] {
                    assert_eq!(failure.value(key), Some(&json!(shown)), "{key}: {failure}");
                }
                assert_eq!(reads, 2, "{words:?}");
            }
            None => {
                assert_ne!(failure.code().as_str(), CHOICE_CODE, "{failure}");
                assert!((6..=20).contains(&reads), "{words:?}: {reads}");
            }
        }
        assert!(run.said().is_empty(), "{words:?}: {:?}", run.said());
        assert_eq!(bench.inputs(), [STEP], "{words:?}");
        bench.close();
    }
}

/// Item 37: a page comes between the two looks, and nothing is pressed or recorded; another application
/// is in front, and the screen is left with nothing pressed.
#[test]
fn us3b_a_page_or_another_application_keeps_a_screen_that_moves_from_a_press() {
    for (cards, front, notes, reads) in [
        (16, "neutral.application", Vec::new(), 1),
        (
            17,
            "neutral.other",
            vec!["left other_application after 0"],
            2,
        ),
    ] {
        let bench = card_bench();
        film(&bench, move |_, frame| {
            if frame < cards {
                card(frame)
            } else {
                Picture::Of(HOME)
            }
        });
        bench.front_from(1, Some(front));
        let run = bench.run(STARTUP);
        assert_eq!(run.said(), notes, "{front}");
        assert_eq!(bench.inputs(), [STEP], "{front}");
        assert_eq!(bench.reader.reads(), reads, "{front}");
        bench.close();
    }
}

/// Item 37 on an iOS handset, since 0.12.196 (the coordinator's ruling of 12-27): the cards of a dialog
/// are read twice with their word at one place. Where the handset does not say what is in front the
/// screen is left and the word not asked for, the step's own tap the only one; with the application in
/// front the word is pressed.
#[test]
fn us3b_an_ios_handset_that_does_not_say_what_is_in_front_keeps_cards_from_a_press() {
    let in_front = IosFront::InFront(IosOrientation::LandscapeRight);
    for (front, notes, inputs) in [
        (None, vec!["left press_refused after 0"], vec![STEP]),
        (
            Some(in_front),
            vec!["pressed 1/8 close_word close-a", "cleared home after 1"],
            vec![STEP, CLOSE_A],
        ),
    ] {
        let mut game = Game::declaring(member());
        game.packs = vec![startup().patient()];
        let bench = turned_handset_bench(&game, front);
        *bench.reader.own.lock().expect("own texts") = Some(Box::new(card_texts));
        film(&bench, |inputs, frame| match inputs {
            1 if frame < 18 => card(frame),
            _ => Picture::Of(HOME),
        });
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{front:?}: {:?}", run.receipt);
        assert_eq!(run.said(), notes, "{front:?}");
        assert_eq!(bench.inputs(), inputs, "{front:?}");
        assert_eq!(
            bench.state.ios_orientation_reads.load(Ordering::Acquire),
            inputs.len(),
            "{front:?}: one read for each tap asked for"
        );
        assert_eq!(bench.reader.reads(), 2, "{front:?}");
        bench.close();
    }
}

/// Item 50: while the second look's text is read the application goes on: to `home`, to a page only the
/// page list holds, or by a blank frame to `home`. Both reads have the word at one place, and the look
/// right before the press shows that the screen is gone: nothing is pressed or recorded.
#[test]
fn us3b_a_page_that_comes_during_the_second_read_is_not_pressed_on() {
    for (case, came) in [
        ("home", Picture::Of(HOME)),
        ("a listed page", Picture::Of(LISTED)),
        ("blank", Picture::Blank(DARK)),
    ] {
        let bench = card_bench();
        let (reader, after) = (Arc::clone(&bench.reader), AtomicUsize::new(0));
        film(&bench, move |_, frame| {
            if reader.reads() < 2 {
                card(frame)
            } else if after.fetch_add(1, Ordering::AcqRel) == 0 {
                came
            } else {
                Picture::Of(HOME)
            }
        });
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{case}: {:?}", run.receipt);
        assert!(run.said().is_empty(), "{case}: {:?}", run.said());
        assert_eq!(bench.inputs(), [STEP], "{case}");
        assert_eq!(bench.reader.reads(), 2, "{case}");
        bench.close();
    }
}

/// Item 31, on a screen that moves: telling whether a page is on the look right before the press takes its
/// time, and more than a second is too long, since a page may have come by then. Nothing is pressed by
/// those two reads, nothing is recorded, and the next two, 3000 ms on, are pressed by. A second is not
/// too long.
#[test]
fn us3b_a_last_look_too_old_keeps_a_screen_that_moves_from_a_press() {
    for (took_ms, frames, reads) in [(1_000, 18, 2), (1_001, 36, 4)] {
        let bench = bench(&counted_pages());
        *bench.reader.own.lock().expect("own texts") = Some(Box::new(card_texts));
        let (clock, mut taken) = (Arc::clone(&bench.clock), false);
        *bench.reader.on_page.lock().expect("page hook") = Some(Box::new(move |reads: usize| {
            if reads == 2 && !std::mem::replace(&mut taken, true) {
                clock.advance(took_ms);
            }
        }));
        film(&bench, |inputs, frame| match inputs {
            1 => card(frame),
            _ => Picture::Of(HOME),
        });
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{took_ms}: {:?}", run.receipt);
        assert_eq!(
            run.said(),
            ["pressed 1/8 close_word close-a", "cleared home after 1"],
            "{took_ms}"
        );
        assert_eq!(bench.inputs(), [STEP, CLOSE_A], "{took_ms}");
        assert_eq!(bench.reader.reads(), reads, "{took_ms}");
        assert_eq!(frames_between_inputs(&run.events)[1], frames, "{took_ms}");
        bench.close();
    }
}

/// Items 37 and 42, as their review asks for them: a screen left as two buttons comes back among cards
/// that have the same word at the place of one of them. Whether it shows at the second look, which is
/// then not read, or at the one right before the press, nothing is pressed while the step waits for 30 s.
#[test]
fn us3b_two_buttons_on_any_look_of_a_screen_that_moves_are_not_pressed() {
    for every in [2, 3] {
        let bench = card_bench();
        film(&bench, move |_, frame| match frame {
            // The first handling takes seven frames and reads both.
            0..7 => Picture::Of([POPUP, POPUP_NEXT][frame % 2]),
            _ if (frame - 7) % every == every - 1 => Picture::Of(POPUP),
            _ => card(frame),
        });
        let run = bench.run(STARTUP);
        assert!(!run.succeeded(), "{every}: {:?}", run.receipt);
        assert_eq!(run.said(), ["left buttons_differ after 0"], "{every}");
        assert_eq!(bench.inputs(), [STEP], "{every}");
        let reads = bench.reader.reads();
        assert!((3..=22).contains(&reads), "{every}: {reads}");
        bench.close();
    }
}

/// Item 46, as its review asks for it: a screen the run left stays for longer than `settle_ms`, and
/// another one takes its place. One of them stood, so the time in which none does starts with the other:
/// its first frame is not read as one that moves, it stands for `settle_ms` and is read once. The first
/// handling takes five frames, the wait of the step six more, the last of them 6200 ms after the first;
/// then come two frames of the wait, three looks and the last.
#[test]
fn us3b_a_left_screen_that_stood_does_not_make_the_next_one_move() {
    let bench = patient_bench(&[]);
    film(&bench, |inputs, frame| {
        Picture::Of(match inputs {
            1 if frame < 11 => CHOICE,
            1 => POPUP,
            _ => HOME,
        })
    });
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "left lone_choice after 0",
            "pressed 1/8 close_word close-a",
            "cleared home after 1"
        ]
    );
    assert_eq!(bench.inputs(), [STEP, CLOSE_A]);
    assert_eq!(bench.reader.reads(), 2);
    assert_eq!(frames_between_inputs(&run.events)[1], 17);
    bench.close();
}

/// Item 37: the press on a screen that moves brings one that stands, without a word. It is dealt with as
/// every still screen: its first position once it stood for `settle_ms`. Whether the press before it
/// changed the screen is not said: that one changed by itself.
#[test]
fn us3b_a_screen_that_stands_after_one_that_moved_is_a_still_one() {
    let bench = card_bench();
    film(&bench, |inputs, frame| match inputs {
        1 => card(frame),
        2 => Picture::Of(PLAIN),
        _ => Picture::Of(HOME),
    });
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "pressed 1/8 close_word close-a",
            "pressed 2/8 position blank",
            "cleared home after 2"
        ]
    );
    assert_eq!(bench.inputs(), [STEP, CLOSE_A, BLANK]);
    assert_eq!(frames_between_inputs(&run.events)[2], 5);
    assert_eq!(bench.reader.reads(), 4);
    bench.close();
}

/// Item 46, within one handling: a press brings the dialog whose cards turn at every other look. Each
/// card is still for two looks and read, and gone at the last look before the press; the second time so,
/// 3000 ms after the first card, the handling waits for no other: that look and the next are read, and
/// the word both have is pressed after one more.
#[test]
fn us3b_a_handling_goes_on_with_cards_that_turn_by_their_word() {
    let bench = card_bench();
    film(&bench, |inputs, frame| match inputs {
        1 => Picture::Of(SECOND),
        2 => card(frame / 2),
        _ => Picture::Of(HOME),
    });
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "pressed 1/8 close_word close-b",
            "pressed 2/8 close_word close-a changed",
            "cleared home after 2"
        ]
    );
    assert_eq!(bench.inputs(), [STEP, CLOSE_B, CLOSE_A]);
    assert_eq!(bench.reader.reads(), 5);
    assert_eq!(frames_between_inputs(&run.events)[2], 10);
    bench.close();
}

/// Items 37, 43 and 46: a screen left as one that moves goes on moving a little at a time while the step
/// waits for 30 s, on every frame, or on every other one, on which the step's frames start a handling
/// that never sees it stand. Its close word stays where it is: after `settle_ms` it is pressed by two
/// more reads. Without a word nothing is pressed, however long it moves, no position either, and it is
/// left as one that moves once: two reads of it, and the frames after them, are of the same screen still.
/// On every frame three pairs of reads follow the first handling's two (item 52); on every other one the
/// handlings that wait for it to stand use `max_ms` up.
#[test]
fn us3b_a_screen_left_as_moving_is_pressed_by_its_word_as_it_goes_on() {
    for each in [1, 2] {
        let bench = patient_bench(&[("max_ms", json!(20_000))]);
        *bench.reader.own.lock().expect("own texts") = Some(Box::new(moving_texts));
        film(&bench, move |inputs, frame| {
            Picture::Of(match (inputs, frame) {
                // The first handling takes seven frames.
                (1, 0..7) => drift(frame, CLOSING),
                (1, _) => drift(7 + (frame - 7) / each, CLOSING),
                _ => HOME,
            })
        });
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{each}: {:?}", run.receipt);
        assert_eq!(
            run.said(),
            [
                "left screen_moving after 0",
                "pressed 1/8 close_word close-a",
                "cleared home after 1"
            ],
            "{each}"
        );
        assert_eq!(bench.inputs(), [STEP, CLOSE_A], "{each}");
        assert_eq!(bench.reader.reads(), 4, "{each}");
        bench.close();
    }

    let left = "left screen_moving after 0";
    for (each, notes) in [(1, vec![left]), (2, vec![left, "left time_used after 0"])] {
        let bench = patient_bench(&[("max_ms", json!(20_000))]);
        *bench.reader.own.lock().expect("own texts") = Some(Box::new(moving_texts));
        film(&bench, move |_, frame| {
            // To and fro over 28 steps, one on every frame of the first handling.
            let step = if frame < 7 {
                frame
            } else {
                (7 + (frame - 7) / each) % 56
            };
            Picture::Of(drift(step.min(56 - step), ONE_NOTICE))
        });
        let run = bench.run(STARTUP);
        assert!(!run.succeeded(), "{each}: {:?}", run.receipt);
        assert_eq!(run.said(), notes, "{each}");
        assert_eq!(bench.inputs(), [STEP], "{each}");
        let reads = bench.reader.reads();
        assert!((4..=8).contains(&reads), "{each}: {reads}");
        bench.close();
    }
}

/// Item 54: a screen left as one that moves goes on by the clock, a step every 1300 or 2500 ms, and each
/// read of it from then on takes 1000 or 3000 ms. The second of two looks that are read, or the first
/// after them, then differs from the look before it by a change, and it is the same screen all the same:
/// without a word no position is pressed on it and it is left as one that moves once, while the step
/// waits for 60 s; its close word is pressed by the first two reads. The first shape loses the screen
/// between the two looks, the third after them, the second at either place.
#[test]
fn us3b_a_screen_left_as_moving_is_the_same_one_over_reads_that_take_long() {
    let left = "left screen_moving after 0";
    for (step_ms, read_ms, into_ms) in [
        (1_300, 1_000, 0),
        (1_300, 3_000, 600),
        (2_500, 3_000, 1_500),
    ] {
        for shade in [ONE_NOTICE, CLOSING] {
            let case = format!("{step_ms}, {read_ms}, {shade}");
            let bench = long_bench(60_000);
            let clock = Arc::clone(&bench.clock);
            *bench.reader.own.lock().expect("own texts") =
                Some(Box::new(move |colour: Colour, earlier: usize| {
                    if earlier >= 2 {
                        clock.advance(read_ms);
                    }
                    moving_texts(colour, earlier)
                }));
            let clock = Arc::clone(&bench.clock);
            let origin = std::sync::OnceLock::<u64>::new();
            film(&bench, move |inputs, frame| {
                if inputs > 1 {
                    return Picture::Of(HOME);
                }
                // The first handling takes seven frames, a step each, and its reads no time.
                let steps = if frame < 7 {
                    frame
                } else {
                    let now = clock.monotonic_ms();
                    let shown_ms = now - *origin.get_or_init(|| now) + into_ms;
                    7 + usize::try_from(shown_ms / step_ms).expect("a few steps")
                };
                // To and fro over 28 steps.
                let step = steps % 56;
                Picture::Of(drift(step.min(56 - step), shade))
            });
            let run = bench.run(STARTUP);
            let said = run.said();
            if shade == CLOSING {
                assert!(run.succeeded(), "{case}: {:?}", run.receipt);
                assert_eq!(
                    said,
                    [
                        left,
                        "pressed 1/8 close_word close-a",
                        "cleared home after 1"
                    ],
                    "{case}"
                );
                assert_eq!(bench.inputs(), [STEP, CLOSE_A], "{case}");
                assert_eq!(bench.reader.reads(), 4, "{case}");
            } else {
                assert!(!run.succeeded(), "{case}: {:?}", run.receipt);
                let moved = said.iter().filter(|note| note.as_str() == left).count();
                assert_eq!(moved, 1, "{case}: {said:?}");
                assert_eq!(bench.inputs(), [STEP], "{case}");
            }
            bench.close();
        }
    }
}

/// A bench of the startup package, a step of which waits for 60 s, whose screen is left as one that moves
/// and goes on by the clock, a step every 1300 ms, `into_ms` into one at first, `close-a` on it. After the
/// press of its word, and until the next input, the device shows `after` of the step it is at. Each read
/// after the first handling's two takes `read_ms`. The back key is declared.
fn bench_left_moving(read_ms: u64, into_ms: u64, after: fn(usize) -> Colour) -> Bench {
    let mut game = Game::declaring(member_with(&[("back_key", json!(true))]));
    game.packs = vec![Package {
        step_timeout_ms: 60_000,
        timeout_ms: 100_000,
        ..startup()
    }];
    let bench = bench(&game);
    let clock = Arc::clone(&bench.clock);
    *bench.reader.own.lock().expect("own texts") =
        Some(Box::new(move |colour: Colour, earlier: usize| {
            if earlier >= 2 {
                clock.advance(read_ms);
            }
            moving_texts(colour, earlier)
        }));
    let clock = Arc::clone(&bench.clock);
    let origin = std::sync::OnceLock::<u64>::new();
    film(&bench, move |inputs, frame| {
        // The first handling takes seven frames, a step each, and its reads no time.
        let steps = if inputs == 1 && frame < 7 {
            frame
        } else {
            let now = clock.monotonic_ms();
            let shown_ms = now - *origin.get_or_init(|| now) + into_ms;
            7 + usize::try_from(shown_ms / 1_300).expect("a few steps")
        };
        // To and fro over 28 steps.
        let step = (steps % 56).min(56 - steps % 56);
        Picture::Of(match inputs {
            1 => drift(step, CLOSING),
            2 => after(step),
            _ => HOME,
        })
    });
    bench
}

/// Item 56: a screen left as one that moves is pressed by its word, by two reads, and the press does not
/// close it. The first look after it differs from the one before it by a change, and the screen goes on a
/// step every 1300 ms, without a word: two looks a second apart never differ by a change, and no step stays
/// for `settle_ms`. It is the same screen, which never stands: neither a position nor the back key is
/// pressed on it until the time for it is used. The run has 60 s from its request on and `max_ms` is as
/// many, of which the step's own wait before the two handlings, 800 ms, takes none: so the run's time is
/// short first, by 200 ms where a read takes 700 ms. After the last two reads of 3000 ms each the next step
/// needs 7500 ms and `max_ms` has 3700 left, which is what is said where both are too short.
#[test]
fn us3b_a_screen_that_moves_on_after_its_press_is_pressed_at_no_position() {
    for (read_ms, into_ms, left) in [
        (700, 700, "left run_time_short after 1"),
        (3_000, 0, "left time_used after 1"),
    ] {
        let bench = bench_left_moving(read_ms, into_ms, |step| drift(step, ONE_NOTICE));
        let run = bench.run(STARTUP);
        assert!(!run.succeeded(), "{read_ms}: {:?}", run.receipt);
        assert_eq!(
            run.said(),
            [
                "left screen_moving after 0",
                "pressed 1/8 close_word close-a",
                left
            ],
            "{read_ms}: {:?}",
            run.receipt
        );
        assert_eq!(bench.inputs(), [STEP, CLOSE_A], "{read_ms}");
        bench.close();
    }
}

/// Item 56: the same press brings a screen that stands, without a word. It stands by the bound a press asks
/// for, for the whole of `settle_ms` from the second look on, before it is read: its first position is
/// pressed after the two looks that show it still, three more and the last, however long the reads take.
#[test]
fn us3b_a_still_screen_after_a_press_on_an_unsteady_one_stands_before_a_position() {
    for (read_ms, into_ms) in [(700, 700), (3_000, 0)] {
        let bench = bench_left_moving(read_ms, into_ms, |_| PLAIN);
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{read_ms}: {:?}", run.receipt);
        assert_eq!(
            run.said(),
            [
                "left screen_moving after 0",
                "pressed 1/8 close_word close-a",
                "pressed 2/8 position blank",
                "cleared home after 2"
            ],
            "{read_ms}"
        );
        assert_eq!(bench.inputs(), [STEP, CLOSE_A, BLANK], "{read_ms}");
        assert_eq!(frames_between_inputs(&run.events)[2], 6, "{read_ms}");
        assert_eq!(bench.reader.reads(), 5, "{read_ms}");
        bench.close();
    }
}

// ---- Frames that show no screen (items 47 and 51).

/// Item 47: frames of one colour alone are offered for more than `settle_ms`, and `home` follows.
/// Nothing is read, no page is looked for on them, nothing pressed and nothing recorded. A screen with a
/// word after such frames, which differs from them in one pixel alone, is first seen when it shows: it
/// stands for the whole of `settle_ms` from there, and a `max_ms` with room for one handling has it
/// still. The three blank frames, the two of the wait that show the screen 1600 ms apart, the two looks
/// of what is left and the last make eight.
#[test]
fn us3b_a_frame_of_one_colour_is_no_screen() {
    let empty = bench(&counted_pages());
    film(&empty, |_, frame| {
        if frame < 8 {
            Picture::Blank(DARK)
        } else {
            Picture::Of(HOME)
        }
    });
    let run = empty.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert!(run.said().is_empty(), "{:?}", run.said());
    assert_eq!(empty.inputs(), [STEP]);
    assert_eq!(empty.reader.reads(), 0);
    assert_eq!(empty.reader.page_reads(), 0);
    empty.close();

    let followed = patient_bench(&[("max_ms", json!(10_000))]);
    film(&followed, |inputs, frame| match (inputs, frame) {
        (1, 0..3) => Picture::Blank(POPUP),
        (1, _) => Picture::Of(POPUP),
        _ => Picture::Of(HOME),
    });
    let run = followed.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-a", "cleared home after 1"]
    );
    assert_eq!(followed.inputs(), [STEP, CLOSE_A]);
    assert_eq!(followed.reader.reads(), 1);
    assert_eq!(frames_between_inputs(&run.events)[1], 8);
    followed.close();
}

/// Item 47, on an iOS handset, whose capture refuses an all-black picture as no frame, which the step's
/// wait never offers: a dialog shows for one frame, twenty such captures follow, 4000 ms of them, and
/// the dialog is back, or another one is there. It is first seen when it shows after them: it is read
/// 3000 ms later, once, not at once as a screen that stood all the while or as one that moves. The
/// handset does not say what is in front, so it is left then with nothing pressed.
#[test]
fn us3b_captures_without_a_picture_break_the_time_a_screen_stands() {
    for after in [POPUP, SECOND] {
        let mut game = Game::declaring(member());
        game.packs = vec![two_steps(false).patient()];
        let bench = handset_bench(&game);
        let (device, clock) = (Arc::downgrade(&bench.state), Arc::clone(&bench.clock));
        let back = Arc::new(std::sync::OnceLock::<u64>::new());
        let (shown, frames) = (Arc::clone(&back), AtomicUsize::new(0));
        paint(&bench.state, move |_| {
            let Some(state) = device.upgrade() else {
                return PLAIN;
            };
            if state.application_count.load(Ordering::Acquire) == 0 {
                return PLAIN;
            }
            if frames.fetch_add(1, Ordering::AcqRel) == 0 {
                state.black_next.store(20, Ordering::Release);
                return POPUP;
            }
            shown.get_or_init(|| clock.monotonic_ms());
            after
        });
        let read = Arc::new(std::sync::OnceLock::<u64>::new());
        let (at, clock) = (Arc::clone(&read), Arc::clone(&bench.clock));
        bench.on_read(move |_| {
            at.get_or_init(|| clock.monotonic_ms());
        });
        let run = bench.run(STARTUP);
        assert!(!run.succeeded(), "{after:?}: {:?}", run.receipt);
        assert_eq!(run.said(), ["left press_refused after 0"], "{after:?}");
        let (back, read) = (back.get().expect("back"), read.get().expect("read"));
        assert_eq!(read - back, 3_000, "{after:?}");
        assert_eq!(bench.reader.reads(), 1, "{after:?}");
        bench.close();
    }
}

/// Item 51: a press is followed by two blank frames, as a game shows between two of its screens. They
/// are waited out, and the handling goes on as after its press: with a page only the page list holds,
/// which no handling starts on, by its close word (item 35); or with the same dialog, which is a new
/// screen, not the one the press did nothing on, and is pressed by its word again.
#[test]
fn us3b_a_blank_flash_after_a_press_is_waited_out() {
    for (after, word, input) in [(LISTED, "close-b", CLOSE_B), (POPUP, "close-a", CLOSE_A)] {
        let bench = bench(&Game::declaring(member()));
        film(&bench, move |inputs, frame| match (inputs, frame) {
            (1, _) => Picture::Of(POPUP),
            (2, 0..2) => Picture::Blank(DARK),
            (2, _) => Picture::Of(after),
            _ => Picture::Of(HOME),
        });
        let run = bench.run(STARTUP);
        assert!(run.succeeded(), "{word}: {:?}", run.receipt);
        assert_eq!(
            run.said(),
            [
                "pressed 1/8 close_word close-a".to_owned(),
                format!("pressed 2/8 close_word {word} changed"),
                "cleared home after 2".to_owned()
            ]
        );
        assert_eq!(bench.inputs(), [STEP, CLOSE_A, input], "{word}");
        assert_eq!(bench.reader.reads(), 2, "{word}");
        bench.close();
    }
}

/// Items 47 and 51: a screen goes blank while it is waited for, and the page after it is the wait's, with
/// nothing recorded; it goes blank after a press and stays so for `settle_ms`, four looks, and it is left
/// for that reason. The same dialog after two blank frames more is a new screen, not one tried already:
/// it is waited for, read and pressed again. Where it stays blank for ever nothing else is recorded.
#[test]
fn us3b_a_screen_that_stays_blank_ends_its_handling() {
    let waited = patient_bench(&[]);
    film(&waited, |_, frame| match frame {
        0..4 => Picture::Of(POPUP),
        4 => Picture::Blank(DARK),
        _ => Picture::Of(HOME),
    });
    let run = waited.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert!(run.said().is_empty(), "{:?}", run.said());
    assert_eq!(waited.inputs(), [STEP]);
    assert_eq!(waited.reader.reads(), 0);
    waited.close();

    let pressed = patient_bench(&[]);
    film(&pressed, |inputs, frame| match (inputs, frame) {
        (2, 0..6) => Picture::Blank(DARK),
        (1 | 2, _) => Picture::Of(POPUP),
        _ => Picture::Of(HOME),
    });
    let run = pressed.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "pressed 1/8 close_word close-a",
            "left screen_blank after 1",
            "pressed 2/8 close_word close-a",
            "cleared home after 1"
        ]
    );
    assert_eq!(pressed.inputs(), [STEP, CLOSE_A, CLOSE_A]);
    assert_eq!(pressed.reader.reads(), 2);
    pressed.close();

    let gone = bench(&Game::declaring(member()));
    film(&gone, |inputs, _| match inputs {
        1 => Picture::Of(POPUP),
        _ => Picture::Blank(DARK),
    });
    let run = gone.run(STARTUP);
    assert!(!run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        [
            "pressed 1/8 close_word close-a",
            "left screen_blank after 1"
        ]
    );
    assert_eq!(gone.inputs(), [STEP, CLOSE_A]);
    assert_eq!(gone.reader.reads(), 1);
    gone.close();
}

/// Item 51: a screen goes blank while it is waited for, before any press, and stays so for `settle_ms`.
/// Nothing is recorded, and the wait, whose own limit is 1000 ms, has the time of the handling back: two
/// blank frames more, and the page the step waits for comes 600 ms on. The screen's four frames, four
/// blank looks of the handling, two frames of the wait and the page make eleven.
#[test]
fn us3b_a_screen_that_stays_blank_before_a_press_gives_the_wait_its_time_back() {
    let bench = bench(&Game::declaring(member()));
    film(&bench, |_, frame| match frame {
        0..4 => Picture::Of(POPUP),
        4..10 => Picture::Blank(DARK),
        _ => Picture::Of(HOME),
    });
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert!(run.said().is_empty(), "{:?}", run.said());
    assert_eq!(bench.inputs(), [STEP]);
    assert_eq!(bench.reader.reads(), 0);
    assert_eq!(frames_between_inputs(&run.events)[1], 11);
    bench.close();
}

/// Items 46 and 47: cards that turn at every frame, one blank frame among them, the eleventh. The time
/// in which none stands counts from the card after it: the two reads are of the frames 3000 and 4000 ms
/// after that one, the twenty-seventh and the twenty-eighth, and one more look comes before the press.
#[test]
fn us3b_a_blank_frame_starts_the_time_of_cards_that_turn_anew() {
    let bench = card_bench();
    film(&bench, |inputs, frame| match (inputs, frame) {
        (1, 10) => Picture::Blank(DARK),
        (1, _) => card(frame),
        _ => Picture::Of(HOME),
    });
    let run = bench.run(STARTUP);
    assert!(run.succeeded(), "{:?}", run.receipt);
    assert_eq!(
        run.said(),
        ["pressed 1/8 close_word close-a", "cleared home after 1"]
    );
    assert_eq!(bench.inputs(), [STEP, CLOSE_A]);
    assert_eq!(bench.reader.reads(), 2);
    assert_eq!(frames_between_inputs(&run.events)[1], 29);
    bench.close();
}

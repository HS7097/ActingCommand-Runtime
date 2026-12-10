// SPDX-License-Identifier: AGPL-3.0-only

// LINEAR-IDENTITY (contracts/linear-steps.md, "Select steps"; contracts/selection-graph.md,
// "Expected identity"; the coordinator's ruling of 12-10, K1 to K7 and its tests 1 to 9, not the
// owner's words): a select step of a `linear_steps` package may declare its own
// `expect_after.expect_identity`, whose `choice_of` names the step itself. Once the step's arrival
// passed on its one destination page, and before the step finishes, the page graph's reading reads
// that page for the business ID the step's own tap chose in this attempt: the arrival's frame,
// then a frame every `expect_after.interval_ms` until a Known reading or `expect_after.timeout_ms`,
// with no input. The chosen ID passes and the next step goes on; another Known ID fails at once
// (`different`), readings without a Known one until the timeout fail `unknown`, each
// `selection_identity_mismatch` after the step's `StepFinished`, and no later step sends anything:
// the dialog's confirm button is never pressed. In a loop each round compares with its own round's
// choice. One on a later step that names the select step stays refused (`expect_identity`), and
// the select step's arrival must be its one destination page (`expect_identity_optional`,
// `expect_identity_ending`).
//
// Every expected value comes from the ruling and the package values below, never from the code.
// The fixtures take the shape of a recorded linear package: a select step `pick` taps an item of a
// list into a confirmation dialog, and a tap after it presses the dialog's confirm button. On K1's
// fixed slots (the parent gate's 6 x 1 frames) the detail page stands for the dialog: its pixel 2,
// where the list shows its first card's name, shows the name the dialog confirms, which
// `card/first_name` reads, and `close` (detail to done) is the confirm button. The scrolling list
// is K1's card list of six cards (the SEL-L6b gate's): `pick` scans it and taps `WANTED`, the third
// card, into a dialog page that shows a card's name as that card's patch colour, which the card
// reader reads through `dialog/name`, or a member's icon (an 8 x 8 noise image) in its identity
// region, read through a pool of two template targets; `confirm` presses the dialog's button into
// the done page. The runs play scripted frames on the kernel's scripted clock (EXEC-I4): the
// device shows `screens[n]` after `n` inputs, a segment's frames in order, its last one repeating.

use super::*;

// The dialog page of the card list's package, told by pixel (0, 0): blue, as K1's card fixture
// tells its detail page; the done page yellow.
const DIALOG_PAGE: &str = "neutral/dialog";
const DIALOG_COLOUR: [u8; 3] = [0, 0, 255];
const DONE_COLOUR: [u8; 3] = [255, 255, 0];
// The background of K1's card frames.
const BACKGROUND: [u8; 3] = [30, 31, 32];
// The dialog's name patch, 4 x 4 from (20, 50): the card reader reads the pixel 9 px right of and
// 1 px below the start of its region, so `dialog/name` starts at (11, 49).
const NAME_PATCH: (u32, u32) = (20, 50);
// The dialog's identity region and the icon it shows inside it, 8 x 8 from (28, 64).
const ICON_SIDE: u32 = 8;
const ICON_AT: (u32, u32) = (28, 64);
// The cards whose icon the pack holds, by index: the first (`member-a`) and `WANTED`'s.
const ICON_CARDS: [u32; 2] = [0, 2];
// The time `pick` waits for the dialog and reads its name, as K1's card package waits.
const DIALOG_MS: u64 = 5_000;

// The select step's own `expect_identity` on K1's path: the dialog's name, where the list shows its
// first card's, read by `card/first_name` and compared with what `pick` chose.
fn own_identity() -> Value {
    json!({"target_id": "card/first_name", "choice_of": "pick"})
}

// K1's base task (`open`, `pick`, `close`, without `on_empty`) whose `pick` declares its own
// `expect_identity`.
fn reading_task() -> Value {
    let mut task = base_task(false);
    task["operations"][1]["expect_after"]["expect_identity"] = own_identity();
    task
}

fn reading_package() -> PreparedContainedTask {
    admitted(
        "the select step reads its own choice",
        &control(3),
        &reading_task(),
        &member_policy(),
    )
}

// The dialog (the detail page) showing the name of `code` where the list shows its first card's.
fn dialog(code: u8) -> ScriptedFrame {
    screen(DETAIL, (code, false), (UNREAD, false))
}

// A loop of two rounds over `pick` (its own `expect_identity` declared) and `ok`, which brings the
// list back from the dialog; `close` then taps from the list to done.
fn loop_task() -> Value {
    let mut chooser = pick("layout/cards", false);
    chooser["expect_after"]["expect_identity"] = own_identity();
    json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": WIDTH, "height": 1},
        "entry_page": "home",
        "target_page": "done",
        "max_steps": 4,
        "candidate_layouts": [cards_layout()],
        "scheduling_outcome": {"mappings": [mapping(DONE_KEY, "done")]},
        "operations": [tap("open", "home", "list"), chooser, tap("ok", "detail", "list"),
                       tap("close", "list", "done")],
        "loop": {"first": "pick", "last": "ok", "rounds": {"at_most": 2}, "round_ms": 1_000}
    })
}

// `selection_identity_mismatch` at `select_expect_identity` with `state`, the expected and the
// observed business ID (each absent where `None`).
fn assert_mismatch(
    error: &ContainedTaskError,
    state: &str,
    expected: Option<&str>,
    observed: Option<&str>,
) {
    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::SelectionIdentityMismatch.as_str(),
        "{error}"
    );
    assert_eq!(
        value(error, "stage"),
        json!("select_expect_identity"),
        "{error}"
    );
    assert_eq!(value(error, "identity_state"), json!(state), "{error}");
    assert_eq!(
        value(error, "expected_identity"),
        expected.map_or(Value::Null, |id| json!(id)),
        "{error}"
    );
    assert_eq!(
        value(error, "observed_identity"),
        observed.map_or(Value::Null, |id| json!(id)),
        "{error}"
    );
}

// Each effect intent's step index and operation, in order.
fn intended(device: &Device) -> Vec<(u32, &str)> {
    device
        .intents()
        .iter()
        .map(|(step, operation, _)| (*step, *operation))
        .collect()
}

// One pixel of a member's icon (`seed`): deterministic noise, the SEL-L4b-T gate's, which another
// icon correlates with near zero.
fn icon_pixel(seed: u32, x: u32, y: u32) -> [u8; 3] {
    let mut state = ((u64::from(seed) << 32) | (u64::from(y) << 16) | u64::from(x))
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ 0x2545_f491_4f6c_dd1d;
    let mut next = || {
        state ^= state >> 33;
        state = state.wrapping_mul(0xff51_afd7_ed55_8ccd);
        state ^= state >> 33;
        (state & 0xff) as u8
    };
    [next(), next(), next()]
}

// The seed of card `card`'s icon.
fn icon_seed(card: u32) -> u32 {
    100 + card
}

// Card `card`'s icon as the pack's template image.
fn icon_png(card: u32) -> Vec<u8> {
    let pixels = (0..ICON_SIDE)
        .flat_map(|y| (0..ICON_SIDE).flat_map(move |x| icon_pixel(icon_seed(card), x, y)))
        .collect::<Vec<u8>>();
    Frame::from_pixels(
        ICON_SIDE,
        ICON_SIDE,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("icon frame")
    .png_for_artifact()
    .expect("icon PNG")
}

// The card list's dialog: the name patch of card `name` (black, which reads as no name, without
// one) and the icon of card `icon` where one is given, on K1's background.
fn card_dialog(name: Option<u32>, icon: Option<u32>) -> ScriptedFrame {
    let (name_x, name_y) = NAME_PATCH;
    let (icon_x, icon_y) = ICON_AT;
    let pixels = (0..CARD_HEIGHT)
        .flat_map(|y| (0..CARD_WIDTH).map(move |x| (x, y)))
        .map(|(x, y)| {
            let in_icon = (icon_x..icon_x + ICON_SIDE).contains(&x)
                && (icon_y..icon_y + ICON_SIDE).contains(&y);
            if (x, y) == (0, 0) {
                DIALOG_COLOUR
            } else if (name_x..name_x + 4).contains(&x) && (name_y..name_y + 4).contains(&y) {
                name.map_or(BLACK, |card| {
                    let red = patch_level(card);
                    [red, 220 - red / 2, 90]
                })
            } else if let Some(card) = icon.filter(|_| in_icon) {
                icon_pixel(icon_seed(card), x - icon_x, y - icon_y)
            } else {
                BACKGROUND
            }
        })
        .collect::<Vec<_>>();
    ScriptedFrame::rgb(CARD_WIDTH, CARD_HEIGHT, &pixels)
}

// The done page of the card list's package.
fn card_done() -> ScriptedFrame {
    let pixels = (0..CARD_WIDTH * CARD_HEIGHT)
        .map(|index| if index == 0 { DONE_COLOUR } else { BACKGROUND })
        .collect::<Vec<_>>();
    ScriptedFrame::rgb(CARD_WIDTH, CARD_HEIGHT, &pixels)
}

// The linear package of K1's card list: `pick` scans the list, its policy keeping `WANTED` alone,
// and taps it into the dialog, its `expect_after` declaring `identity` as its own
// `expect_identity`; `confirm` presses the dialog's button into done. Beside the card list's
// targets the pack holds the dialog's and done's pages, the dialog's name and the icons of
// `ICON_CARDS` in the dialog's identity region (`dialog/icon_<card>`).
fn dialog_package(identity: &Value) -> Vec<u8> {
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.linear.scan.dialog",
        "execution_mode": "linear_steps",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": CARD_WIDTH, "height": CARD_HEIGHT},
        "entry_task_id": "task",
        "capture_interval_ms": 100,
        "step_timeout_ms": 32_000,
        "timeout_ms": 300_000,
        "max_steps": 2
    });
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": CARD_WIDTH, "height": CARD_HEIGHT},
        "entry_page": "list",
        "target_page": "done",
        "max_steps": 2,
        "candidate_layouts": [card_layout()],
        "operations": [
            {
                "id": "pick", "from": "list", "to": "dialog",
                "expect_after": {"page_id": "dialog", "timeout_ms": DIALOG_MS, "interval_ms": 200,
                                 "expect_identity": identity},
                "guard": {"page_id": "list", "target_id": "guard/list",
                          "expected_rect": {"x": 3, "y": 0, "width": 1, "height": 1},
                          "color_probe": "guard/list"},
                "select": {"layout_id": "layout/cards", "policy": {"path": "policies/select.json"},
                           "scan": card_list_scan()}
            },
            {
                "id": "confirm", "from": "dialog", "to": "done",
                "click": {"kind": "point", "x": 32, "y": 88},
                "unguarded_trusted_coordinate": true,
                "expect_after": {"page_id": "done", "timeout_ms": DIALOG_MS}
            }
        ]
    });
    let policy = json!({
        "schema_version": "actingcommand.selection-policy.v1",
        "policy_id": "cards-wanted",
        "applies_to": {
            "candidate_layout_id": "layout/cards",
            "outcome_keys": {"selected": "card_selected", "empty": "card_empty",
                             "insufficient": "card_insufficient",
                             "ambiguous": "card_ambiguous", "unknown": "card_unknown"}
        },
        "fields": [{"name": "member",
                    "value_type": {"type": "enum_string", "allowed": CARD_MEMBERS}}],
        "facts": [],
        "gates": [{"gate_id": "wanted",
                   "predicate": {"kind": "string_in",
                                 "value": {"source": "field", "field": "member"},
                                 "allowed": [WANTED]},
                   "on_unknown": {"kind": "drop_candidate"}}],
        "scoring": [],
        "selection": {"mode": "none_allowed", "required_count": 1},
        "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
    });
    let colour = |id: &str, x: u32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    // The card reader reads 9 px right of and 1 px below where a region starts; the identity
    // region holds the icon with 4 px around it.
    let name_region = json!({"x": NAME_PATCH.0 - 9, "y": NAME_PATCH.1 - 1,
                             "width": 12, "height": 4});
    let icon_region = json!({"x": ICON_AT.0 - 4, "y": ICON_AT.1 - 4,
                             "width": ICON_SIDE + 8, "height": ICON_SIDE + 8});
    let mut targets = vec![
        colour("page/list", 0, [255, 0, 0]),
        colour("page/dialog", 0, DIALOG_COLOUR),
        colour("page/done", 0, DONE_COLOUR),
        colour("check/list_start", 1, [0, 255, 0]),
        colour("check/list_end", 2, [0, 0, 255]),
        colour("guard/list", 3, [0, 255, 0]),
        json!({"type": "template", "id": "ui/card", "template_path": "assets/card.png",
               "region": "full_frame", "threshold": 0.95}),
        json!({"type": "ocr", "id": "card/name",
               "region": {"x": 0, "y": 0, "width": 12, "height": 4},
               "languages": ["en"], "timeout_ms": 2000, "match_mode": "exact",
               "expected": ["alpha"], "case_sensitive": true, "minimum_confidence": 0.8,
               "model_ref": "PP-OCRv6_medium", "model_sha256": MODEL_SHA256}),
        json!({"type": "ocr", "id": "dialog/name", "region": name_region,
               "languages": ["en"], "timeout_ms": 2000, "match_mode": "exact",
               "expected": ["0"], "case_sensitive": false, "minimum_confidence": 0.0,
               "model_ref": "PP-OCRv6_medium", "model_sha256": MODEL_SHA256}),
    ];
    for card in ICON_CARDS {
        targets.push(json!({
            "type": "template", "id": format!("dialog/icon_{card}"),
            "template_path": format!("assets/icon-{card}.png"),
            "region": icon_region,
            "threshold": 0.9
        }));
    }
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": CARD_WIDTH, "height": CARD_HEIGHT},
        "defaults": {"match_metric": "ccoeff_normed", "color_max_distance": 0.0},
        "targets": targets,
        "candidate_layouts": [card_layout()]
    });
    let pages = ["list", "dialog", "done"].map(|page| {
        json!({"id": format!("neutral/{page}"), "required": [format!("page/{page}")],
               "optional": [], "forbidden": []})
    });
    let icons =
        ICON_CARDS.map(|card| (format!("resources/assets/icon-{card}.png"), icon_png(card)));
    let mut entries = vec![
        ("control.json", bytes(&control)),
        (
            "resources/manifest.json",
            bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", bytes(&task)),
        (
            "resources/operations/task/policies/select.json",
            bytes(&policy),
        ),
        ("resources/assets/card.png", marker_png()),
        ("resources/recognition/neutral.test.pack.json", bytes(&pack)),
        (
            "resources/recognition/neutral.test.pages.json",
            bytes(&json!({"schema_version": "0.3", "pages": pages})),
        ),
    ];
    entries.extend(
        icons
            .iter()
            .map(|(path, image)| (path.as_str(), image.clone())),
    );
    zip_entries(&entries)
}

// The card list's package with `identity` as `pick`'s own `expect_identity`, admitted by the
// kernel's whole admission with the card reader.
fn dialog_task(identity: &Value) -> PreparedContainedTask {
    PreparedContainedTask::load_with_vision_provider(
        "neutral.instance",
        &dialog_package(identity),
        Arc::new(CardNames),
    )
    .unwrap_or_else(|error| panic!("the dialog package: refused: {error}"))
}

// Tests 1 and 5 (fixed slots): the first card reads `alpha` and is open, the second `bravo` and
// closed. `pick` taps the first card into the dialog, whose first frame shows no name yet; the
// frame read 50 ms later (the control's capture interval) shows `alpha`, the business ID
// `member-a` that `pick` chose: the step finishes on the dialog, `close` presses its confirm
// button and the run ends Completed on done after its three steps. The dialog was captured twice
// before the press, the arrival's frame and the one after it.
#[test]
fn li_the_chosen_name_on_the_dialog_lets_its_confirm_button_be_pressed() {
    let task = reading_package();
    let mut device = Device::new(path(
        vec![list((ALPHA, true), (BRAVO, false))],
        vec![dialog(UNREAD), dialog(ALPHA)],
    ));

    let outcome = task
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected the run to end normally, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 3, None));
    assert_eq!(device.inputs().len(), 3, "{:?}", device.inputs());
    assert!(
        matches!(device.inputs()[1], InputAction::Tap { x: 2..=3, y: 0 }),
        "{:?}",
        device.inputs()[1]
    );
    assert_eq!(intended(&device), [(0, "open"), (1, "pick"), (2, "close")]);
    assert_eq!(
        device.finished(),
        [
            (0, "open", LIST_PAGE),
            (1, "pick", DETAIL_PAGE),
            (2, "close", DONE_PAGE)
        ]
    );
    assert_eq!(device.script.captures_after(2), 2);
}

// Test 2: `pick` taps the first card (`member-a`) and the dialog shows `bravo`, another Known
// name: the step fails at once, on the arrival's frame, `different` with the chosen and the
// observed ID, after its `StepFinished` on the dialog. The confirm button is never pressed: two
// inputs, `open`'s and `pick`'s, and no effect intent of `close`.
#[test]
fn li_another_name_on_the_dialog_fails_different_and_presses_no_confirm_button() {
    let task = reading_package();
    let mut device = Device::new(path(
        vec![list((ALPHA, true), (BRAVO, false))],
        vec![dialog(BRAVO)],
    ));

    let error = failed("another name", task.run(&mut device));

    assert_mismatch(&error, "different", Some("member-a"), Some("member-b"));
    assert_eq!(device.inputs().len(), 2, "{:?}", device.inputs());
    assert_eq!(intended(&device), [(0, "open"), (1, "pick")]);
    assert_eq!(
        device.finished(),
        [(0, "open", LIST_PAGE), (1, "pick", DETAIL_PAGE)]
    );
    assert_eq!(device.script.captures_after(2), 1);
}

// Test 3: the dialog's name never reads. Its frames are read from the arrival's frame, one every
// 50 ms, until `pick`'s `expect_after.timeout_ms` (1 000 ms): 21 frames, no input among them. The
// step fails `unknown` with the chosen ID and nothing observed, after its `StepFinished` on the
// dialog, and the confirm button is never pressed.
#[test]
fn li_a_name_that_never_reads_fails_unknown_at_its_timeout_and_presses_nothing() {
    // A read of 1 000 ms at 50 ms, from the arrival's frame.
    const DIALOG_FRAMES: usize = 21;
    let task = reading_package();
    let mut device = Device::new(path(
        vec![list((ALPHA, true), (BRAVO, false))],
        vec![dialog(UNREAD)],
    ));

    let error = failed("a name that never reads", task.run(&mut device));

    assert_mismatch(&error, "unknown", Some("member-a"), None);
    assert_eq!(device.inputs().len(), 2, "{:?}", device.inputs());
    assert_eq!(intended(&device), [(0, "open"), (1, "pick")]);
    assert_eq!(
        device.finished(),
        [(0, "open", LIST_PAGE), (1, "pick", DETAIL_PAGE)]
    );
    assert_eq!(device.script.captures_after(2), DIALOG_FRAMES);
}

// Test 4 (the template path): the dialog shows the chosen member as an icon, read through a pool
// of two templates in its identity region, `WANTED`'s and the first card's (`member-a`). `pick`
// scans the card list and taps `WANTED`. Where the dialog shows `WANTED`'s icon, the one entry
// that passes is the chosen ID: `confirm` presses the dialog's button, Completed on done after the
// two steps. Where it shows `member-a`'s, that entry alone passes, another Known ID: `different`,
// `WANTED` expected and `member-a` observed, after `pick`'s `StepFinished` on the dialog; the one
// input is `pick`'s tap.
#[test]
fn li_the_template_path_passes_on_the_chosen_icon_and_fails_different_on_another() {
    let pool = json!({"choice_of": "pick", "templates": [
        {"id": WANTED, "target_id": "dialog/icon_2"},
        {"id": CARD_MEMBERS[0], "target_id": "dialog/icon_0"}
    ]});
    let task = dialog_task(&pool);
    let screens = |icon: u32| {
        vec![
            vec![card_screen(true)],
            vec![card_dialog(None, Some(icon))],
            vec![card_done()],
        ]
    };

    let mut device = Device::committing(screens(2));
    let outcome = task
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected the run to end normally, got {error:?}"));
    assert_eq!(outcome, completed(DONE_PAGE, 2, None));
    assert_eq!(device.inputs().len(), 2, "{:?}", device.inputs());
    assert_eq!(intended(&device), [(0, "pick"), (1, "confirm")]);
    assert_eq!(
        device.finished(),
        [(0, "pick", DIALOG_PAGE), (1, "confirm", DONE_PAGE)]
    );

    let mut device = Device::committing(screens(0));
    let error = failed("another member's icon", task.run(&mut device));
    assert_mismatch(&error, "different", Some(WANTED), Some(CARD_MEMBERS[0]));
    assert_eq!(device.inputs().len(), 1, "{:?}", device.inputs());
    assert_eq!(intended(&device), [(0, "pick")]);
    assert_eq!(device.finished(), [(0, "pick", DIALOG_PAGE)]);
}

// Test 5 (a scrolling list): `pick` scans K1's card list, which fits one screen, and taps `WANTED`,
// the third card (`charlie`), inside its click box (x 6 to 9, y 35 to 38). The dialog shows the
// third card's name: the step's own `expect_identity` reads `WANTED` on the arrival's frame,
// `confirm` presses the dialog's button and the run ends Completed on done after its two steps.
#[test]
fn li_a_scrolling_select_s_choice_read_on_the_dialog_lets_its_confirm_button_be_pressed() {
    let task = dialog_task(&json!({"target_id": "dialog/name", "choice_of": "pick"}));
    let mut device = Device::committing(vec![
        vec![card_screen(true)],
        vec![card_dialog(Some(2), None)],
        vec![card_done()],
    ]);

    let outcome = task
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected the run to end normally, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 2, None));
    let [select, _] = device.inputs() else {
        panic!("two inputs: {:?}", device.inputs());
    };
    assert!(
        matches!(
            select,
            InputAction::Tap {
                x: 6..=9,
                y: 35..=38
            }
        ),
        "{select:?}"
    );
    assert_eq!(intended(&device), [(0, "pick"), (1, "confirm")]);
    assert_eq!(
        device.finished(),
        [(0, "pick", DIALOG_PAGE), (1, "confirm", DONE_PAGE)]
    );
}

// Test 6 (K3): `pick` opens each of two rounds of a loop (`pick` to `ok`, the list the loop page)
// and reads its own choice back in each. The first round's list has the first card open, so `pick`
// chooses `member-a`, and the dialog shows `alpha`; `ok` brings the list back with the second card
// open, so the second round's `pick` chooses `member-b`. Where the second dialog shows `bravo`,
// each round passes on its own choice, the rounds reached end the loop and `close` runs: Completed
// on done after six steps. Where it shows `alpha`, the first round's item, the second round's step
// fails `different`, `member-b` expected and `member-a` observed: that round's `ok` is never
// pressed, four inputs.
#[test]
fn li_in_a_loop_each_round_reads_its_own_choice_and_not_the_round_before() {
    let task = admitted(
        "a loop that reads its choices",
        &control(4),
        &loop_task(),
        &member_policy(),
    );
    let screens = |second: u8| {
        vec![
            vec![plain(HOME)],
            vec![list((ALPHA, true), (BRAVO, false))],
            vec![dialog(ALPHA)],
            vec![list((ALPHA, false), (BRAVO, true))],
            vec![dialog(second)],
            vec![list((ALPHA, false), (BRAVO, false))],
            vec![plain(DONE)],
        ]
    };

    let mut device = Device::new(screens(BRAVO));
    let outcome = task
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected the run to end normally, got {error:?}"));
    assert_eq!(outcome, completed(DONE_PAGE, 6, None));
    assert_eq!(device.inputs().len(), 6, "{:?}", device.inputs());
    assert!(
        matches!(device.inputs()[1], InputAction::Tap { x: 2..=3, y: 0 }),
        "{:?}",
        device.inputs()[1]
    );
    assert!(
        matches!(device.inputs()[3], InputAction::Tap { x: 4..=5, y: 0 }),
        "{:?}",
        device.inputs()[3]
    );
    assert_eq!(
        device.finished(),
        [
            (0, "open", LIST_PAGE),
            (1, "pick", DETAIL_PAGE),
            (2, "ok", LIST_PAGE),
            (3, "pick", DETAIL_PAGE),
            (4, "ok", LIST_PAGE),
            (5, "close", DONE_PAGE)
        ]
    );

    let mut device = Device::new(screens(ALPHA));
    let error = failed(
        "the first round's name in the second round",
        task.run(&mut device),
    );
    assert_mismatch(&error, "different", Some("member-b"), Some("member-a"));
    assert_eq!(device.inputs().len(), 4, "{:?}", device.inputs());
    assert_eq!(
        intended(&device),
        [(0, "open"), (1, "pick"), (2, "ok"), (3, "pick")]
    );
    assert_eq!(
        device.finished(),
        [
            (0, "open", LIST_PAGE),
            (1, "pick", DETAIL_PAGE),
            (2, "ok", LIST_PAGE),
            (3, "pick", DETAIL_PAGE)
        ]
    );
}

// Tests 7 and 8 (K1, K2), linear admission on K1's base task changed in the one declaration under
// test: the select step's own `expect_identity` is admitted where its tap reaches the detail page
// alone. Refused, each `contained_task_linear_invalid` with its reason and the operation at fault:
// one on the later step `close` that names `pick`, as before (`expect_identity`); the select step's
// own where `close`, after it, is optional, so that its tap may reach `close`'s page or the run's
// skip target (`expect_identity_optional`); and the select step's own where it is the last step and
// the scheduling outcome maps an ending page, which its arrival awaits beside its destination
// (`expect_identity_ending`). The same two plans without the declaration are admitted.
#[test]
fn li_linear_admission_takes_the_select_step_s_own_identity_on_one_destination_page_only() {
    linear_admission(control(3), reading_task())
        .expect("the select step's own expect_identity is admitted");

    let mut later = base_task(false);
    later["operations"][2]["expect_after"]["expect_identity"] = own_identity();
    let optional = |mut task: Value| {
        task["operations"][2]["optional"] = json!({"settle_ms": 100});
        task
    };
    let ending = |mut task: Value| {
        task["target_page"] = json!("detail");
        task["max_steps"] = json!(2);
        task["operations"]
            .as_array_mut()
            .expect("the operations")
            .truncate(2);
        task["scheduling_outcome"]["mappings"] =
            json!([mapping(DONE_KEY, "detail"), mapping("task_ended", "done")]);
        task
    };

    for (case, steps, task) in [
        (
            "an optional step after the select step",
            3,
            optional(base_task(false)),
        ),
        (
            "the select step last beside an ending page",
            2,
            ending(base_task(false)),
        ),
    ] {
        linear_admission(control(steps), task)
            .unwrap_or_else(|error| panic!("{case}, without the declaration: refused: {error}"));
    }
    for (case, steps, task, detail) in [
        (
            "a later step's expect_identity of the select step",
            3,
            later,
            "reason=expect_identity operation=close",
        ),
        (
            "an optional step after the select step",
            3,
            optional(reading_task()),
            "reason=expect_identity_optional operation=pick",
        ),
        (
            "the select step last beside an ending page",
            2,
            ending(reading_task()),
            "reason=expect_identity_ending operation=pick",
        ),
    ] {
        let error = linear_admission(control(steps), task)
            .err()
            .unwrap_or_else(|| panic!("{case}: admitted"));
        assert_eq!(error.code().as_str(), LINEAR_INVALID, "{case}: {error}");
        assert_eq!(error.detail(), Some(detail), "{case}: {error}");
    }
}

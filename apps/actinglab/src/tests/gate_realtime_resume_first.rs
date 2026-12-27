// SPDX-License-Identifier: AGPL-3.0-only

// A press that resumes its battle first (since 0.12.195; the owner's direction that resuming a
// paused battle, the agent's press and pausing again are one action; the coordinator's rulings of
// 12-27 on it; contracts/lab-two-entries.md §9.3, "A press that resumes its battle first"): `tap`,
// `swipe`, `long-tap` and `key` with `--resume-first`, on the fixture of `gate_realtime_s5` (the
// runtime client's scripted Runtime, made-up judgements and looks), from a made-up install root
// declaring `runtime-client` 42. No device, no clock read, no sleep; made-up aliases and a neutral
// game.
// - a: through the command line each of the four sends, after one status read and one read of the
//   realtime fact on the same connection, the Runtime's one `RealtimeControl` `press` with its own
//   input and its `--run-ms` (0 when not given, 0, 250, 10000), once, and nothing else: no lease, no
//   input, no capture; the line says it was sent and is never sent again.
// - b: without the switch each sends its own path's requests as before: one status read, then the
//   lease of its input; no realtime request, no read of the realtime fact.
// - c: a Runtime below 42, or no install root, is refused before any connection; no takeover, and
//   another party's pause, after the status read alone (`lab_realtime_takeover_missing`); a normal
//   takeover, whose realtime fact holds no row of it, after the fact's read
//   (`realtime_not_declared`); each says nothing was submitted, and no press is sent.
// - d: `--run-ms` over 10000, negative or fractional, `--run-ms` without the switch, a dry run,
//   `--record` and a timing of a look taken until still are refused before the Runtime is reached; 0
//   and 10000 are taken; `text` takes neither flag.
// - e: a press that was sent answers its members in their order, its look made from the paused frame.
//   One the Runtime completed without sending it fails, exit 1, `lab_realtime_press_not_sent`,
//   `not_sent`, which may be sent again: `out_of_battle` where no battle was on, and where a page
//   that came after the resume stayed, its message saying to press without the switch;
//   `paused_again` where the battle showed after that page and was paused again, to press with it.
// - f: each failure the Runtime's answer tells: the resume not pressed, the resume not confirmed, the
//   press refused before it was sent (its cause beside it), the battle not paused again; its code,
//   exit 1, what became of the press and whether it may be sent again, one request and no other.
// - g: a press that failed at its device, and one after which no pause could be judged, are followed
//   by one after-press under the same takeover, whose judgement is the pause's; one that fell short
//   or was refused is `realtime_outcome`; the press itself is never sent twice.
// - h: a refusal without an answer sent nothing and asks nothing more; a failure without one may have
//   sent it: look first, one after-press.
// - i: the operation table's `resume_first` and `run_ms` reach the four commands as their flags.
// - j: a connection that ended before the receipt, the same Runtime answering again: what became of
//   the press is not known (`look_first`), one after-press, the press not sent again.
// - k: a press refused before it was sent, and a resume not confirmed, whose pause could not be
//   judged: one after-press too; the press may be sent again.

use super::gate_434_lab5b4::{Isolated, printed};
use super::gate_realtime_s5::{
    A, App, DEADLINE, FACTS, PERSON, Ports, REALTIME, STATUS, completed, denied, failed_with,
    fell_short, held, hold_row, holds, id_of, install_root, judged, lease_refused, look_of,
    members_of, not_in_battle, not_pressed, operations, pause, paused_once, paused_view,
    realtime_asked, resumed_once, state_root, status_at, unconfirmed, wire,
};
use super::*;
use crate::cli_module::{authoring, engine, own_line};
use crate::commands::device_commands::DIRECT_TOUCH_SWITCHES;
use crate::realtime::{ResumeFirst, ResumedPress, press_resumed};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    InputAction, OwnerEpoch, RealtimeAction, RealtimeAgentPress, RealtimeControlAnswer,
    RealtimeJudgement, RealtimeMode, RealtimePress, RuntimeErrorCode, RuntimeErrorProjection,
    RuntimeOperation, RuntimeReceiptState, RuntimeRequest,
};
use actingcommand_lab_ops::table;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedRuntime,
};
use serde_json::{Value, json};

/// The four commands with their positional words.
const PRESSES: [&[&str]; 4] = [
    &["tap", "10", "20"],
    &["swipe", "1", "2", "3", "4", "300"],
    &["long-tap", "10", "20", "800"],
    &["key", "back"],
];

/// The Runtime's answer of a press in one action: the judgement of its resume, what became of its
/// input, and the judgement of its pause where one was made.
fn press_answer(
    resumed: RealtimeJudgement,
    agent_press: RealtimeAgentPress,
    pause: Option<RealtimeJudgement>,
) -> RealtimeControlAnswer {
    RealtimeControlAnswer {
        instance_alias: A.to_owned(),
        mode: RealtimeMode::Realtime,
        declaration: None,
        ran_ms: pause.as_ref().map(|_| 480),
        judgement: pause.map(Box::new),
        resumed: Some(Box::new(resumed)),
        agent_press: Some(agent_press),
        run_out: None,
    }
}

/// `judgement` made the judgement of a resume.
fn of_the_resume(judgement: RealtimeJudgement) -> RealtimeJudgement {
    RealtimeJudgement {
        press: RealtimePress::Resume,
        ..judgement
    }
}

/// A connection whose status shows `app` under the takeover and whose facts show that takeover
/// declared realtime.
fn under_realtime(epoch: OwnerEpoch, app: App) -> ScriptedConnection {
    ScriptedConnection::new()
        .request(status_at(epoch, vec![app.status(held())]))
        .request(holds(vec![hold_row(DEADLINE)]))
}

/// A tap at (10, 20) with `--resume-first`.
fn tap() -> ResumedPress {
    let flags = FlagArgs::parse_switches(&["--resume-first".to_owned()], &DIRECT_TOUCH_SWITCHES);
    ResumedPress {
        input: InputAction::Tap { x: 10, y: 20 },
        action: json!({"type": "tap", "x": 10, "y": 20}),
        resume_first: ResumeFirst::of_press(&flags, false)
            .expect("its flags")
            .expect("the switch"),
    }
}

/// That tap as the Runtime is asked it.
fn tap_asked() -> (String, String, RealtimeAction) {
    let action = RealtimeAction::Press {
        input: InputAction::Tap { x: 10, y: 20 },
        run_ms: 0,
    };
    (A.to_owned(), id_of(DEADLINE), action)
}

/// The after-press under the same takeover.
fn after_press_asked() -> (String, String, RealtimeAction) {
    (A.to_owned(), id_of(DEADLINE), RealtimeAction::AfterPress)
}

#[test]
fn resume_first_a_each_command_sends_the_runtimes_one_press_once() {
    let _guard = env_lock();
    let _isolated = Isolated::new();
    let (temp, state, _place) = state_root();
    let _state_root = use_runtime_state_root(&state);
    let root = install_root(temp.path(), 42);
    let _program = authoring::test_place::set(root.join("runtime").join("actinglab.exe"));
    let a = App::new(A);
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        (0..4)
            .map(|_| {
                under_realtime(epoch, a).request(completed(press_answer(
                    resumed_once(),
                    RealtimeAgentPress::Sent,
                    Some(paused_once()),
                )))
            })
            .collect()
    });

    let mut expected = Vec::new();
    for (words, input, run_ms) in [
        (
            &["tap", "10", "20", "--resume-first", "--run-ms", "0"][..],
            InputAction::Tap { x: 10, y: 20 },
            0_u64,
        ),
        (
            &[
                "swipe",
                "1",
                "2",
                "3",
                "4",
                "300",
                "--resume-first",
                "--run-ms",
                "250",
            ][..],
            InputAction::Swipe {
                x1: 1,
                y1: 2,
                x2: 3,
                y2: 4,
                duration_ms: 300,
            },
            250,
        ),
        (
            &[
                "long-tap",
                "10",
                "20",
                "800",
                "--run-ms",
                "10000",
                "--resume-first",
            ][..],
            InputAction::LongTap {
                x: 10,
                y: 20,
                duration_ms: 800,
            },
            10_000,
        ),
        // The switch takes no value: the key after it stays the key.
        (
            &["key", "--resume-first", "back"][..],
            InputAction::Key {
                key: "4".to_owned(),
            },
            0,
        ),
    ] {
        let line = [&["--json"][..], words, &["--instance", A][..]].concat();
        let exit = printed(&line);
        assert_eq!(exit.code, 0, "{line:?}: {:?}", exit.line);
        let shown = exit.line.expect("a line");
        assert_eq!(
            shown["outcome"]["code"], "lab_operation_completed",
            "{shown}"
        );
        assert_eq!(shown["status"], "sent", "{shown}");
        assert_eq!(shown["agent_press"], "sent", "the Runtime's word: {shown}");
        assert_eq!(shown["resend"], "never", "{shown}");
        assert_eq!(shown["run_ms"], run_ms, "{shown}");
        assert_eq!(shown["realtime"]["ran_ms"], 480, "{shown}");
        assert_eq!(
            shown["realtime"]["resumed"]["verdict"], "resumed",
            "{shown}"
        );
        assert_eq!(
            shown["realtime"]["judgement"]["verdict"], "paused",
            "{shown}"
        );
        assert!(shown["look"].is_object(), "{shown}");
        expected.push([(
            A.to_owned(),
            id_of(DEADLINE),
            RealtimeAction::Press { input, run_ms },
        )]);
    }

    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the four");
    for (connection, asked) in record.connections.iter().zip(&expected) {
        assert_eq!(
            operations(connection),
            wire(&[STATUS, FACTS, REALTIME]),
            "two reads and the one request"
        );
        assert_eq!(realtime_asked(connection), asked);
    }
}

#[test]
fn resume_first_b_without_the_switch_each_command_sends_its_own_input() {
    let _guard = env_lock();
    let _isolated = Isolated::new();
    let (temp, state, _place) = state_root();
    let _state_root = use_runtime_state_root(&state);
    let root = install_root(temp.path(), 42);
    let _program = authoring::test_place::set(root.join("runtime").join("actinglab.exe"));
    let a = App::new(A);
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        (0..4)
            .flat_map(|_| {
                [
                    ScriptedConnection::new().request(status_at(epoch, vec![a.status(held())])),
                    ScriptedConnection::new().request(lease_refused),
                ]
            })
            .collect()
    });

    for words in PRESSES {
        let line = [&["--json"][..], words, &["--instance", A][..]].concat();
        let exit = printed(&line);
        assert_eq!(exit.code, 1, "{line:?}: the lease refused");
        let shown = exit.line.expect("a line");
        for member in ["agent_press", "resend", "run_ms"] {
            assert!(shown["details"].get(member).is_none(), "{member}: {shown}");
        }
    }

    let record = runtime.finish();
    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the eight"
    );
    for pair in record.connections.chunks(2) {
        let [read, lease] = pair else {
            panic!("a status read and a lease for each command");
        };
        assert_eq!(operations(read), wire(&[STATUS]), "one status read");
        assert_eq!(
            lease.count(|operation| matches!(operation, RuntimeOperation::AcquireLease { .. })),
            1,
            "the lease of its own input"
        );
        assert_eq!(lease.requests.len(), read.requests.len(), "and no more");
    }
}

#[test]
fn resume_first_c_no_takeover_a_normal_one_and_an_old_runtime_are_refused_unsent() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    let a = App::new(A);
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        vec![
            // No pause; another party's pause.
            ScriptedConnection::new().request(status_at(epoch, vec![a.status(None)])),
            ScriptedConnection::new()
                .request(status_at(epoch, vec![a.status(pause(PERSON, None))])),
            // A normal takeover: no row; the row of another takeover.
            ScriptedConnection::new()
                .request(status_at(epoch, vec![a.status(held())]))
                .request(holds(Vec::new())),
            ScriptedConnection::new()
                .request(status_at(epoch, vec![a.status(held())]))
                .request(holds(vec![hold_row(DEADLINE + 1)])),
        ]
    });
    let mut ports = Ports::new(temp.path().join("look"));
    let served = install_root(temp.path(), 42);
    let old = install_root(temp.path(), 41);
    let missing = "lab_realtime_takeover_missing";
    let normal = SharedCode::RealtimeNotDeclared.as_str();

    for (root, code) in [
        (Some(old.as_path()), "runtime_operation_unsupported"),
        (None, "runtime_operation_unsupported"),
        (Some(served.as_path()), missing),
        (Some(served.as_path()), missing),
        (Some(served.as_path()), normal),
        (Some(served.as_path()), normal),
    ] {
        let error = press_resumed(&place, root, &tap(), None, &mut ports)
            .expect_err("the press is refused");
        assert_eq!(error.code, code, "{}", error.message);
        if code == "runtime_operation_unsupported" {
            assert!(
                error.message.contains("does not support resume_first"),
                "{}",
                error.message
            );
        }
        let details = error.details.clone().expect("its details");
        assert_eq!(members_of(&details), ["outcome", "input_outcome"]);
        assert_eq!(details["outcome"]["code"], code, "{details}");
        assert_eq!(
            details["input_outcome"]["input_stage"], "not_submitted",
            "{details}"
        );
        if code == normal {
            assert_eq!(details["outcome"]["values"]["alias"], A, "{details}");
            assert_eq!(
                details["outcome"]["values"]["hold_reason"],
                id_of(DEADLINE),
                "{details}"
            );
        }
        let exit = own_line::exit(&CliResult::err("tap".to_owned(), error, true));
        assert_eq!(exit.code, 1, "{code}");
    }

    assert!(ports.framed.is_empty() && ports.settled.is_empty());
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the four");
    let asked = record
        .connections
        .iter()
        .map(operations)
        .collect::<Vec<_>>();
    assert_eq!(
        asked,
        [
            wire(&[STATUS]),
            wire(&[STATUS]),
            wire(&[STATUS, FACTS]),
            wire(&[STATUS, FACTS]),
        ],
        "reads alone: no press, nothing judged"
    );
}

#[test]
fn resume_first_d_its_values_and_conflicts_are_refused_before_the_runtime() {
    let _guard = env_lock();
    let isolated = Isolated::new();
    let refused = |words: &[&str], flags: &[&str], argument: &str, why: &str| {
        let line = [&["--json"][..], words, &["--instance", A][..], flags].concat();
        let exit = printed(&line);
        assert_eq!(exit.code, 1, "{line:?}");
        let shown = exit.line.expect("a line");
        assert_eq!(
            shown["outcome"]["code"], "validation_failed",
            "{line:?}: {shown}"
        );
        assert_eq!(shown["details"]["argument"], argument, "{line:?}: {shown}");
        assert_eq!(shown["details"]["reason"], why, "{line:?}: {shown}");
        assert_eq!(
            shown["details"]["input_outcome"]["input_stage"], "not_submitted",
            "{line:?}: {shown}"
        );
        shown
    };
    for words in PRESSES {
        let over = refused(
            words,
            &["--resume-first", "--run-ms", "10001"],
            "run_ms",
            "range",
        );
        assert_eq!(over["details"]["min"], 0, "{over}");
        assert_eq!(over["details"]["max"], 10_000, "{over}");
        for value in ["-1", "1.5", "soon"] {
            refused(
                words,
                &["--resume-first", "--run-ms", value],
                "run_ms",
                "wrong_type",
            );
        }
        refused(words, &["--run-ms", "5"], "run_ms", "resume_first_only");
        refused(
            words,
            &["--resume-first", "--dry-run"],
            "resume_first",
            "conflicting",
        );
    }
    for words in &PRESSES[..3] {
        refused(
            words,
            &["--record", "--resume-first"],
            "resume_first",
            "conflicting",
        );
        refused(
            words,
            &["--resume-first", "--look", "--still-ms", "300"],
            "still_ms",
            "conflicting",
        );
    }
    let text = printed(&["--json", "text", "hello", "--resume-first"])
        .line
        .expect("a line");
    assert_eq!(text["outcome"]["code"], "validation_failed", "{text}");
    assert!(
        !isolated.runtime.exists(),
        "a refusal reached the Runtime's state root"
    );

    // The bounds themselves are taken, and nothing is asked without the switch.
    let read = |words: &[&str]| {
        let words = words
            .iter()
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>();
        ResumeFirst::of_press(
            &FlagArgs::parse_switches(&words, &DIRECT_TOUCH_SWITCHES),
            false,
        )
        .expect("taken")
    };
    for bound in ["0", "10000"] {
        assert!(read(&["--resume-first", "--run-ms", bound]).is_some());
    }
    assert_eq!(read(&[]), None);
}

#[test]
fn resume_first_e_a_completed_press_answers_what_became_of_it() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    let root = install_root(temp.path(), 42);
    let a = App::new(A);
    let resumed_elsewhere = || RealtimeJudgement {
        presses: 1,
        ..of_the_resume(not_in_battle())
    };
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let unsent = |resumed, pause| {
            under_realtime(epoch, a).request(completed(press_answer(
                resumed,
                RealtimeAgentPress::NotSent,
                pause,
            )))
        };
        vec![
            under_realtime(epoch, a).request(completed(press_answer(
                resumed_once(),
                RealtimeAgentPress::Sent,
                Some(paused_once()),
            ))),
            // No battle from the start.
            unsent(of_the_resume(not_in_battle()), None),
            // The resume pressed, another page, then the battle, paused again.
            unsent(resumed_elsewhere(), Some(paused_once())),
            // The resume pressed, another page, which stays.
            unsent(resumed_elsewhere(), Some(not_in_battle())),
        ]
    });
    let mut ports = Ports::new(temp.path().join("look"));
    let asked = look_of(&["--look", "--look-edge", "640"]);
    let members = [
        "status",
        "instance",
        "action",
        "run_ms",
        "agent_press",
        "resend",
        "realtime",
        "look",
    ];

    let sent = press_resumed(
        &place,
        Some(root.as_path()),
        &tap(),
        Some(asked),
        &mut ports,
    )
    .expect("the press");
    assert_eq!(members_of(&sent), members, "{sent}");
    assert_eq!(sent["status"], "sent", "{sent}");
    assert_eq!(sent["instance"], A, "{sent}");
    assert_eq!(sent["action"], tap().action, "{sent}");
    assert_eq!(sent["run_ms"], 0, "{sent}");
    assert_eq!(sent["resend"], "never", "{sent}");
    assert_eq!(
        members_of(&sent["realtime"]),
        ["judgement", "resumed", "ran_ms"],
        "{sent}"
    );
    assert_eq!(
        sent["realtime"]["judgement"],
        paused_view()["judgement"],
        "{sent}"
    );
    assert!(sent["look"]["path"].is_string(), "{sent}");
    assert_eq!(ports.framed, [32], "the paused frame");

    // Completed and not sent: never a success, whatever the Runtime called the request.
    for (screen, says, judged) in [
        ("out_of_battle", "send it again without resume_first", None),
        (
            "paused_again",
            "send it again with resume_first",
            Some("paused"),
        ),
        (
            "out_of_battle",
            "send it again without resume_first",
            Some("not_in_battle"),
        ),
    ] {
        let error = press_resumed(
            &place,
            Some(root.as_path()),
            &tap(),
            Some(asked),
            &mut ports,
        )
        .expect_err("a press that was not sent is no success");
        assert_eq!(
            error.code, "lab_realtime_press_not_sent",
            "{}",
            error.message
        );
        assert!(
            error.message.contains("the press was not sent") && error.message.contains(says),
            "{}",
            error.message
        );
        let details = error.details.clone().expect("its details");
        assert_eq!(
            members_of(&details),
            [&members[1..], &["outcome"][..]].concat(),
            "a success's members but status: {details}"
        );
        assert_eq!(details["agent_press"], "not_sent", "{details}");
        assert_eq!(details["resend"], "allowed", "{details}");
        assert_eq!(
            details["outcome"]["values"],
            json!({"alias": A, "realtime_screen": screen}),
            "{details}"
        );
        assert_eq!(
            details["realtime"]["resumed"]["verdict"], "not_in_battle",
            "the Runtime's own judgement: {details}"
        );
        assert_eq!(
            details["realtime"]["judgement"]["verdict"].as_str(),
            judged,
            "{details}"
        );
        assert!(details["look"].is_object(), "{details}");
        let exit = own_line::exit(&CliResult::err("tap".to_owned(), error, true));
        assert_eq!(exit.code, 1, "{screen}");
        let line = exit.line.expect("the failure's line");
        assert_eq!(
            line["outcome"]["values"]["realtime_screen"], screen,
            "{line}"
        );
        assert!(
            line.get("status").is_none(),
            "nothing says it was sent: {line}"
        );
    }
    assert_eq!(ports.framed, [32, 32], "the battle's paused frames");
    let settled = ports
        .settled
        .iter()
        .map(|look| (look.after.after_ms, look.edge))
        .collect::<Vec<_>>();
    assert_eq!(
        settled,
        [(0, 640), (0, 640)],
        "out of battle: taken until still"
    );

    let record = runtime.finish();
    assert!(
        record.unscripted.is_empty(),
        "no after-press: nothing is left running"
    );
    for connection in &record.connections {
        assert_eq!(operations(connection), wire(&[STATUS, FACTS, REALTIME]));
        assert_eq!(realtime_asked(connection), [tap_asked()], "sent once");
    }
}

#[test]
fn resume_first_f_each_shortfall_says_what_became_of_the_press_and_the_battle() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    let root = install_root(temp.path(), 42);
    let a = App::new(A);
    let not_sent = RealtimeAgentPress::NotSent;
    let refusal = Outcome::relayed("invalid_input_coordinate");
    // The answer, its outcome, what the row says of the press, of sending it again and of the
    // battle, and the width of the frame its look is made from.
    let cases = [
        (
            press_answer(of_the_resume(not_pressed()), not_sent, None),
            Outcome::relayed("realtime_not_pressed"),
            ("not_sent", "allowed", "nothing was pressed"),
            48_u32,
        ),
        (
            press_answer(of_the_resume(unconfirmed()), not_sent, Some(paused_once())),
            Outcome::relayed("realtime_unconfirmed"),
            ("not_sent", "allowed", "the battle is paused again"),
            32,
        ),
        (
            press_answer(resumed_once(), not_sent, Some(paused_once())),
            Outcome::relayed("realtime_not_pressed").caused_by(refusal),
            ("not_sent", "allowed", "the press was refused before"),
            32,
        ),
        (
            press_answer(
                resumed_once(),
                RealtimeAgentPress::Sent,
                Some(unconfirmed()),
            ),
            Outcome::relayed("realtime_unconfirmed"),
            ("sent", "never", "never send it again"),
            56,
        ),
    ];
    let script = cases
        .iter()
        .map(|(answer, why, _, _)| (answer.clone(), why.clone()))
        .collect::<Vec<_>>();
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        script
            .into_iter()
            .map(|(answer, why)| under_realtime(epoch, a).request(failed_with(answer, why)))
            .collect()
    });
    let mut ports = Ports::new(temp.path().join("look"));

    for (answer, why, (agent_press, resend, says), width) in cases {
        let code = why.code().as_str().to_owned();
        let error = press_resumed(&place, Some(root.as_path()), &tap(), None, &mut ports)
            .expect_err("the press fails");
        assert_eq!(error.code, code, "{}", error.message);
        assert!(error.message.contains(says), "{says}: {}", error.message);
        let details = error.details.clone().expect("its details");
        assert_eq!(
            members_of(&details),
            [
                "instance",
                "action",
                "run_ms",
                "agent_press",
                "resend",
                "realtime",
                "look",
                "outcome"
            ],
            "{details}"
        );
        assert_eq!(details["agent_press"], agent_press, "{details}");
        assert_eq!(details["resend"], resend, "{details}");
        assert_eq!(
            details["realtime"].get("judgement").is_some(),
            answer.judgement.is_some(),
            "the pause as the Runtime judged it: {details}"
        );
        assert_eq!(details["outcome"]["code"], code, "{details}");
        let causes = details["outcome"]["causes"].as_array().map_or(0, Vec::len);
        assert_eq!(causes, why.causes().len(), "{details}");
        if causes == 1 {
            assert_eq!(
                details["outcome"]["causes"][0]["code"], "invalid_input_coordinate",
                "why it was refused: {details}"
            );
        }
        assert!(details["look"]["path"].is_string(), "{details}");
        assert_eq!(ports.framed.last(), Some(&width), "its last frame");
        let exit = own_line::exit(&CliResult::err("tap".to_owned(), error, true));
        assert_eq!(exit.code, 1);
    }

    let record = runtime.finish();
    assert!(
        record.unscripted.is_empty(),
        "nothing asked after a judged pause or an untouched battle"
    );
    for connection in &record.connections {
        assert_eq!(realtime_asked(connection), [tap_asked()], "sent once");
    }
}

#[test]
fn resume_first_g_a_battle_left_running_is_judged_once_more_and_the_press_never_resent() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    let root = install_root(temp.path(), 42);
    let a = App::new(A);
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let left_running = |agent_press| {
            under_realtime(epoch, a).request(fell_short(
                press_answer(resumed_once(), agent_press, None),
                "realtime_unconfirmed",
            ))
        };
        vec![
            // The press failed at its device; the after-press pauses the battle.
            left_running(RealtimeAgentPress::Uncertain),
            ScriptedConnection::new().request(completed(judged(paused_once()))),
            // The same; the after-press falls short.
            left_running(RealtimeAgentPress::Uncertain),
            ScriptedConnection::new()
                .request(fell_short(judged(unconfirmed()), "realtime_unconfirmed")),
            // The same; the after-press is refused while the hold still stands.
            left_running(RealtimeAgentPress::Uncertain),
            ScriptedConnection::new()
                .request(denied("realtime_hold_missing"))
                .request(status_at(epoch, vec![a.status(held())])),
            // The press was sent and no pause could be judged.
            left_running(RealtimeAgentPress::Sent),
            ScriptedConnection::new().request(completed(judged(paused_once()))),
        ]
    });
    let mut ports = Ports::new(temp.path().join("look"));

    // The members of the details after `resend`, and the pause's judgement and its outcome.
    for (agent_press, resend, after, verdict, outcome) in [
        (
            "uncertain",
            "look_first",
            &["realtime", "look", "outcome"][..],
            json!("paused"),
            Value::Null,
        ),
        (
            "uncertain",
            "look_first",
            &["realtime", "look", "realtime_outcome", "outcome"][..],
            Value::Null,
            json!("realtime_unconfirmed"),
        ),
        (
            "uncertain",
            "look_first",
            &["realtime", "realtime_outcome", "outcome"][..],
            Value::Null,
            json!("realtime_hold_missing"),
        ),
        (
            "sent",
            "never",
            &["realtime", "look", "outcome"][..],
            json!("paused"),
            Value::Null,
        ),
    ] {
        let error = press_resumed(&place, Some(root.as_path()), &tap(), None, &mut ports)
            .expect_err("the press fails");
        assert_eq!(error.code, "realtime_unconfirmed", "{}", error.message);
        let details = error.details.expect("its details");
        assert_eq!(
            members_of(&details),
            [
                &["instance", "action", "run_ms", "agent_press", "resend"][..],
                after
            ]
            .concat(),
            "{details}"
        );
        assert_eq!(details["agent_press"], agent_press, "{details}");
        assert_eq!(details["resend"], resend, "{details}");
        assert_eq!(
            details["realtime"]["resumed"]["verdict"], "resumed",
            "the press's own resume: {details}"
        );
        assert_eq!(
            details["realtime"]["judgement"]["verdict"], verdict,
            "the after-press's pause: {details}"
        );
        assert_eq!(details["realtime_outcome"]["code"], outcome, "{details}");
        assert_eq!(
            error.message.contains("the battle is paused again"),
            verdict == "paused",
            "{}",
            error.message
        );
    }

    assert_eq!(ports.framed, [32, 56, 32], "the after-press's last frames");
    let record = runtime.finish();
    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the eight"
    );
    for pair in record.connections.chunks(2) {
        let [press, after] = pair else {
            panic!("a press and its after-press");
        };
        assert_eq!(realtime_asked(press), [tap_asked()], "sent once");
        assert_eq!(realtime_asked(after), [after_press_asked()], "judged once");
    }
}

#[test]
fn resume_first_h_a_request_without_an_answer_says_whether_it_may_have_pressed() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    let root = install_root(temp.path(), 42);
    let a = App::new(A);
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        vec![
            // The Runtime refuses the request: nothing was sent.
            under_realtime(epoch, a).request(denied("realtime_hold_missing")),
            // The Runtime took it and failed it without an answer: nothing is known.
            under_realtime(epoch, a).request(|request: &RuntimeRequest| {
                ScriptedAnswer::failed(
                    request,
                    RuntimeReceiptState::Failed,
                    RuntimeErrorProjection::new(RuntimeErrorCode::RuntimeUnavailable, false)
                        .with_receipt_values(Outcome::new(RuntimeErrorCode::RuntimeUnavailable)),
                )
            }),
            ScriptedConnection::new().request(completed(judged(paused_once()))),
        ]
    });
    let mut ports = Ports::new(temp.path().join("look"));

    let refused = press_resumed(&place, Some(root.as_path()), &tap(), None, &mut ports)
        .expect_err("the Runtime's refusal");
    assert_eq!(refused.code, "realtime_hold_missing", "as it is");
    assert!(
        refused.message.contains("nothing of it was sent"),
        "{}",
        refused.message
    );
    let details = refused.details.expect("its details");
    assert_eq!(
        members_of(&details),
        ["instance", "action", "run_ms", "resend", "outcome"],
        "{details}"
    );
    assert_eq!(details["resend"], "allowed", "{details}");
    assert!(ports.framed.is_empty(), "nothing judged");

    let unknown = press_resumed(&place, Some(root.as_path()), &tap(), None, &mut ports)
        .expect_err("a failure without an answer");
    let failed = Outcome::new(RuntimeErrorCode::RuntimeUnavailable);
    assert_eq!(unknown.code, failed.code().as_str(), "{}", unknown.message);
    let details = unknown.details.expect("its details");
    assert_eq!(
        members_of(&details),
        [
            "instance",
            "action",
            "run_ms",
            "resend",
            "request_sent",
            "result_unknown",
            "realtime",
            "look",
            "outcome"
        ],
        "{details}"
    );
    assert_eq!(details["resend"], "look_first", "{details}");
    assert_eq!(details["realtime"], paused_view(), "{details}");
    assert_eq!(ports.framed, [32], "the after-press's paused frame");

    let record = runtime.finish();
    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the three"
    );
    let asked = record
        .connections
        .iter()
        .flat_map(realtime_asked)
        .collect::<Vec<_>>();
    assert_eq!(
        asked,
        [tap_asked(), tap_asked(), after_press_asked()],
        "each press once; an after-press only where it may have been sent"
    );
}

#[test]
fn resume_first_i_the_tables_parameters_reach_the_commands_as_their_flags() {
    let table = table::operation_table().expect("the operation table this build embeds reads");
    for (row, own, positionals) in [
        ("tap", json!({"x": 10, "y": 20}), &["10", "20"][..]),
        (
            "swipe",
            json!({"x1": 1, "y1": 2, "x2": 3, "y2": 4, "duration_ms": 300}),
            &["1", "2", "3", "4", "300"][..],
        ),
        (
            "long-tap",
            json!({"x": 10, "y": 20, "duration_ms": 800}),
            &["10", "20", "800"][..],
        ),
        ("key", json!({"key": "back"}), &["back"][..]),
    ] {
        let operation = table.operation(row).expect("the row");
        let Value::Object(mut params) = own else {
            panic!("an object");
        };
        params.insert("instance".to_owned(), json!(A));
        params.insert("resume_first".to_owned(), json!(true));
        params.insert("run_ms".to_owned(), json!(250));
        let line = engine::arguments(operation, &params).expect("the row's command line");
        assert_eq!(
            line,
            [
                &[row][..],
                positionals,
                &["--instance", A, "--resume-first", "--run-ms", "250"][..],
            ]
            .concat(),
            "{row}"
        );
    }
}

#[test]
fn resume_first_j_a_connection_that_ended_says_nothing_of_the_press() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    let root = install_root(temp.path(), 42);
    let a = App::new(A);
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        vec![
            // The press is read and the connection ends without its receipt.
            under_realtime(epoch, a).request(|_| ScriptedAnswer::Close),
            // The same Runtime answers the client again.
            ScriptedConnection::new(),
            ScriptedConnection::new().request(completed(judged(paused_once()))),
        ]
    });
    let mut ports = Ports::new(temp.path().join("look"));

    let ended = press_resumed(&place, Some(root.as_path()), &tap(), None, &mut ports)
        .expect_err("no receipt came");
    assert_eq!(
        ended.code, "runtime_operation_unsupported",
        "the client's own conclusion, as it is: {}",
        ended.message
    );
    assert!(
        ended
            .message
            .contains("look at the screen before sending it again"),
        "{}",
        ended.message
    );
    let details = ended.details.expect("its details");
    assert_eq!(
        members_of(&details),
        [
            "instance",
            "action",
            "run_ms",
            "resend",
            "request_sent",
            "result_unknown",
            "realtime",
            "look",
            "outcome"
        ],
        "{details}"
    );
    assert_eq!(details["resend"], "look_first", "{details}");
    assert_eq!(details["result_unknown"], true, "{details}");
    assert_eq!(details["realtime"], paused_view(), "{details}");
    assert_eq!(ports.framed, [32], "the after-press's paused frame");

    let record = runtime.finish();
    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the three"
    );
    let asked = record
        .connections
        .iter()
        .map(realtime_asked)
        .collect::<Vec<_>>();
    assert_eq!(
        asked,
        [vec![tap_asked()], Vec::new(), vec![after_press_asked()]],
        "the press sent once, its battle judged once"
    );
}

#[test]
fn resume_first_k_a_press_not_sent_whose_pause_was_not_judged_is_judged_once_more() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    let root = install_root(temp.path(), 42);
    let a = App::new(A);
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let not_sent = |resumed, code| {
            under_realtime(epoch, a).request(fell_short(
                press_answer(resumed, RealtimeAgentPress::NotSent, None),
                code,
            ))
        };
        vec![
            // The press refused before it was sent, the battle seen running.
            not_sent(resumed_once(), "realtime_not_pressed"),
            ScriptedConnection::new().request(completed(judged(paused_once()))),
            // The resume pressed and not confirmed.
            not_sent(of_the_resume(unconfirmed()), "realtime_unconfirmed"),
            ScriptedConnection::new().request(completed(judged(paused_once()))),
        ]
    });
    let mut ports = Ports::new(temp.path().join("look"));

    for code in ["realtime_not_pressed", "realtime_unconfirmed"] {
        let error = press_resumed(&place, Some(root.as_path()), &tap(), None, &mut ports)
            .expect_err("the press fails");
        assert_eq!(error.code, code, "{}", error.message);
        assert!(
            error.message.contains("the battle is paused again"),
            "{}",
            error.message
        );
        let details = error.details.expect("its details");
        assert_eq!(details["agent_press"], "not_sent", "{details}");
        assert_eq!(details["resend"], "allowed", "{details}");
        assert_eq!(
            details["realtime"]["judgement"],
            paused_view()["judgement"],
            "the after-press's pause: {details}"
        );
    }

    assert_eq!(ports.framed, [32, 32], "the after-presses' paused frames");
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the four");
    let asked = record
        .connections
        .iter()
        .flat_map(realtime_asked)
        .collect::<Vec<_>>();
    assert_eq!(
        asked,
        [
            tap_asked(),
            after_press_asked(),
            tap_asked(),
            after_press_asked()
        ],
        "each press sent once, each battle judged once"
    );
}

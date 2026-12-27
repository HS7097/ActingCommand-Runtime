// SPDX-License-Identifier: AGPL-3.0-only

// The hand-back of a realtime takeover (since 0.12.197; the owner's direction that an application
// handed back while its battle still runs is resumed and marked as being operated; the coordinator's
// rulings of 12-28 on it; contracts/lab-two-entries.md §9.3, "Taking an application over"), served by
// the CLI module's code (`lab_ops::core_ops`) on the runtime client's scripted Runtime (loopback, a
// temporary state root), from a made-up install root whose manifest declares `runtime-client`
// revisions. The Runtime's answers to `hand_over` are made up as its own gates give them; the Runtime
// itself is not here. Every request frame of every connection is written down in order. No device, no
// clock read, no sleep; made-up aliases and a neutral game.
// - a: a battle resumed, and one that already ran: one `hand_over` under the takeover id; both
//   members of the device answer `running_out`, `run_out` as the Runtime gave it, what it saw in the
//   application's row; no hold is released and no warning made up.
// - b: no battle on, and a takeover the Runtime answers `normal`: every hold is released as before,
//   by the owner epoch and the revision the status shows, no `run_out`.
// - c: the application named is not the one declared realtime: the declared one alone is asked, and
//   before any hold is released; with its battle on the one named is not released either.
// - d: the Runtime's warnings come as it gave them, their causes with them, `watched` false too.
// - e: a failure without an answer, and a connection that ended before the receipt: the application
//   shows `takeover.running_out` in the status read after it: handed over, `run_out` without
//   `watched`, the failure a warning, the request not sent again and nothing released.
// - f: the same failure, the application still under the takeover's hold: the row fails with it,
//   every hold kept, `note` and `next` saying the way on, nothing sent after it.
// - g: refused `package_changed`: the row fails, nothing released; `next` declares the takeover
//   realtime again, or switches it to normal, and hands back.
// - h: a takeover with no application declared realtime (no row, a row of another takeover) sends the
//   requests it always sent and answers the line of before byte for byte, from a Runtime too old to
//   take a hand-over too.
// - i: a Runtime that takes no hand-over (`runtime-client` 43) is not asked: the row fails, every hold
//   kept; and where the status after a failure cannot be read, `result_unknown`, nothing sent.
// - j: a person's pause took the application's place before the hand-over: the refusal is a warning,
//   that member `already_gone`, the other one released.
// - k: `takeover` of a device under `takeover.running_out` holds each member as a free one, normal and
//   realtime, its row naming the pause it replaced.
// - l: that takeover undone keeps the hold that replaced the pause, and says so; nothing is released.

use super::gate_realtime_s4::{
    A, App, B, BATTLE_PAGE, FACTS, GROUP, MINUTE, NOW, PAUSE, PERSON, REALTIME, RESUME, SET,
    STATUS, already_paused, answered_from, configuration, configuration_and_holds, declaration_of,
    declaring, denied, frame, id_of, members_of, normal_answer, operations, paused_at,
    persons_pause, program_root, realtime_answer, realtime_asked, realtime_completed, reason,
    resume_of, resumed, resumes_asked, state_root, status_at, takeover_hold, wire,
};
use super::*;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    FactScalar, InstancePauseStage, InstancePauseState, RealtimeAction, RealtimeControlAnswer,
    RealtimeJudgement, RealtimeLimit, RealtimeMode, RealtimePress, RealtimeProblem, RealtimeRunOut,
    RealtimeShortfall, RealtimeVerdict, RuntimeErrorCode, RuntimeErrorProjection, RuntimeReceipt,
    RuntimeReceiptState, RuntimeRequest, SchedulingPauseMode, TAKEOVER_RUNNING_OUT_PAUSE_REASON,
};
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedConnectionRecord, ScriptedRuntime,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The takeover's deadline, and the one of the pause its battle runs out under.
const DEADLINE: u64 = NOW + 30 * MINUTE;
const RUN_OUT_UNTIL: u64 = NOW + 50 * MINUTE;
/// The page of a battle that is over.
const RESULT_PAGE: &str = "battle_result";
/// The `runtime-client` revision that takes a hand-over.
const HAND_OVER: u64 = 44;

/// The two applications of the one device.
fn pair() -> (App, App) {
    (App::new(A, Some(GROUP)), App::new(B, Some(GROUP)))
}

/// A row of `host.realtime_holds` declaring `alias` realtime under the takeover of `deadline`.
fn hold_row(alias: &str, deadline: u64) -> BTreeMap<String, FactScalar> {
    let text = |value: &str| FactScalar::String(value.to_owned());
    BTreeMap::from([
        ("instance_alias".to_owned(), text(alias)),
        ("hold_reason".to_owned(), text(&id_of(deadline))),
        (
            "hold_due_unix_ms".to_owned(),
            FactScalar::TimestampMs(deadline),
        ),
        ("mode".to_owned(), text("realtime")),
        ("game".to_owned(), text("neutral")),
        ("server".to_owned(), text("test")),
        ("package_id".to_owned(), text("neutral.test.realtime")),
        ("since_unix_ms".to_owned(), FactScalar::TimestampMs(NOW)),
    ])
}

/// The Runtime's own pause at `revision` under which a battle runs out.
fn running_out(revision: u64) -> Option<InstancePauseState> {
    Some(InstancePauseState {
        revision,
        pause_reason: reason(TAKEOVER_RUNNING_OUT_PAUSE_REASON),
        since_unix_ms: NOW,
        stage: InstancePauseStage::Released,
        pause_mode: Some(SchedulingPauseMode::Stand),
        in_the_way: Vec::new(),
        expires_at_unix_ms: Some(RUN_OUT_UNTIL),
    })
}

/// The judgement of a hand-over's resume.
fn resume_judged(
    verdict: Option<RealtimeVerdict>,
    shortfall: Option<RealtimeShortfall>,
    presses: u64,
    page: &str,
) -> RealtimeJudgement {
    let in_a_set = verdict != Some(RealtimeVerdict::NotInBattle);
    RealtimeJudgement {
        press: RealtimePress::Resume,
        verdict,
        shortfall,
        set_id: in_a_set.then(|| SET.to_owned()),
        operable_while_paused: in_a_set.then_some(true),
        presses,
        waited_ms: 300,
        captures: 1,
        frames: vec![frame(&[page], 0)],
    }
}

fn resumed_battle() -> RealtimeJudgement {
    resume_judged(Some(RealtimeVerdict::Resumed), None, 1, BATTLE_PAGE)
}

fn battle_ran() -> RealtimeJudgement {
    resume_judged(Some(RealtimeVerdict::AlreadyRunning), None, 0, BATTLE_PAGE)
}

fn no_battle() -> RealtimeJudgement {
    resume_judged(Some(RealtimeVerdict::NotInBattle), None, 0, RESULT_PAGE)
}

fn unconfirmed() -> RealtimeJudgement {
    let shortfall = RealtimeShortfall::Unconfirmed {
        limit: Some(RealtimeLimit::Confirm),
    };
    resume_judged(None, Some(shortfall), 1, RESULT_PAGE)
}

/// The pause that took the place of the holds of `aliases`, the battle's application first.
fn run_out(aliases: &[&str], watched: bool) -> RealtimeRunOut {
    RealtimeRunOut {
        pause_reason: reason(TAKEOVER_RUNNING_OUT_PAUSE_REASON),
        expires_at_unix_ms: RUN_OUT_UNTIL,
        instance_aliases: aliases.iter().map(|alias| (*alias).to_owned()).collect(),
        watched,
    }
}

/// The Runtime's answer to a hand-over of `alias` judged as `judgement`.
fn hand_over_answer(
    alias: &str,
    judgement: RealtimeJudgement,
    run_out: Option<RealtimeRunOut>,
) -> RealtimeControlAnswer {
    RealtimeControlAnswer {
        declaration: None,
        run_out,
        ..realtime_answer(alias, judgement)
    }
}

/// A hand-over completed with `warning`, as the Runtime completes one.
fn completed_with(
    answer: RealtimeControlAnswer,
    warning: Outcome,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let receipt =
            RuntimeReceipt::realtime_controlled(request, None, Box::new(answer), Some(warning))
                .expect("a completed receipt with its warning");
        ScriptedAnswer::Receipt(Box::new(receipt))
    }
}

/// A request the Runtime took and failed without an answer.
fn failed(request: &RuntimeRequest) -> ScriptedAnswer {
    ScriptedAnswer::failed(
        request,
        RuntimeReceiptState::Failed,
        RuntimeErrorProjection::new(RuntimeErrorCode::RuntimeUnavailable, false)
            .with_receipt_values(Outcome::new(RuntimeErrorCode::RuntimeUnavailable)),
    )
}

/// The hand-over of `alias` as the Runtime is asked it.
fn hand_over_of(alias: &str) -> (String, String, RealtimeAction) {
    (alias.to_owned(), id_of(DEADLINE), RealtimeAction::HandOver)
}

/// A hand-back's row of a member the pause of a battle that runs out holds.
fn runs_out(alias: &str) -> Value {
    json!({
        "alias": alias,
        "release": "running_out",
        "pause_reason": TAKEOVER_RUNNING_OUT_PAUSE_REASON,
    })
}

/// `row` with what the Runtime saw at its hand-over.
fn with_judgement(mut row: Value, judgement: Value) -> Value {
    row["realtime"] = json!({"judgement": judgement});
    row
}

/// The judgement of [`resumed_battle`] as a row answers it.
fn resumed_view() -> Value {
    json!({
        "press": "resume",
        "verdict": "resumed",
        "set_id": SET,
        "operable_while_paused": true,
        "presses": 1,
        "waited_ms": 300,
        "captures": 1,
        "pages": [BATTLE_PAGE],
    })
}

/// The takeover `mode` row's words that switch `alias` to `mode`, as `next` names them.
fn mode_words(alias: &str, mode: &str) -> Value {
    json!([
        "takeover",
        "mode",
        alias,
        "--takeover",
        id_of(DEADLINE),
        "--mode",
        mode
    ])
}

/// The words of the hand-back itself, as `next` names them.
fn handback_words(alias: &str) -> Value {
    json!(["handback", alias, "--takeover", id_of(DEADLINE)])
}

/// The one scripted connection of `record`, no other having been made.
fn only(connections: &[ScriptedConnectionRecord]) -> &ScriptedConnectionRecord {
    let [connection] = connections else {
        panic!("one connection: {connections:?}");
    };
    connection
}

#[test]
fn hand_back_a_a_battle_still_on_runs_out_and_no_hold_is_released() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(HAND_OVER)));
    let (a, b) = pair();
    for (judgement, verdict) in [
        (resumed_battle(), "resumed"),
        (battle_ran(), "already_running"),
    ] {
        let runtime = ScriptedRuntime::start(&state, move |epoch| {
            let holding = vec![
                a.status(takeover_hold(3, DEADLINE)),
                b.status(takeover_hold(4, DEADLINE)),
            ];
            let answer = hand_over_answer(A, judgement, Some(run_out(&[A, B], true)));
            vec![
                ScriptedConnection::new()
                    .request(status_at(epoch, NOW + MINUTE, holding))
                    .request(configuration_and_holds(
                        vec![a, b],
                        vec![hold_row(A, DEADLINE)],
                    ))
                    .request(realtime_completed(answer)),
            ]
        });
        let id = id_of(DEADLINE);
        let (code, line) = answered_from(
            Some(&root),
            &state,
            &["handback", A, "--takeover", id.as_str()],
        );
        let record = runtime.finish();

        assert_eq!(code, 0, "{verdict}: {line}");
        assert_eq!(line["outcome"]["code"], "lab_operation_completed", "{line}");
        assert_eq!(
            members_of(&line),
            ["instance", "members", "run_out", "outcome"],
            "no warning made up: {line}"
        );
        assert_eq!(
            line["members"][0]["realtime"]["judgement"]["verdict"], verdict,
            "what the Runtime saw: {line}"
        );
        assert_eq!(line["members"][0]["release"], "running_out", "{line}");
        assert_eq!(line["members"][1], runs_out(B), "{line}");
        assert_eq!(
            line["run_out"],
            json!({
                "pause_reason": "takeover.running_out",
                "expires_at_unix_ms": RUN_OUT_UNTIL,
                "instance_aliases": [A, B],
                "watched": true,
            }),
            "as the Runtime gave it: {line}"
        );
        assert!(record.unscripted.is_empty(), "a connection beyond the one");
        let handback = only(&record.connections);
        assert_eq!(
            operations(handback),
            wire(&[STATUS, FACTS, REALTIME]),
            "nothing released"
        );
        assert_eq!(realtime_asked(handback), [hand_over_of(A)]);
    }
}

#[test]
fn hand_back_b_with_no_battle_on_every_hold_is_released_by_its_revision() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(HAND_OVER)));
    let (a, b) = pair();
    for (answer, judged) in [
        (hand_over_answer(A, no_battle(), None), true),
        // Declared normal between the row's read and the request.
        (normal_answer(A), false),
    ] {
        let runtime = ScriptedRuntime::start(&state, move |epoch| {
            let holding = || {
                vec![
                    a.status(takeover_hold(3, DEADLINE)),
                    b.status(takeover_hold(4, DEADLINE)),
                ]
            };
            vec![
                ScriptedConnection::new()
                    .request(status_at(epoch, NOW + MINUTE, holding()))
                    .request(configuration_and_holds(
                        vec![a, b],
                        vec![hold_row(A, DEADLINE)],
                    ))
                    .request(realtime_completed(answer))
                    .request(status_at(epoch, NOW + MINUTE, holding()))
                    .request(resumed)
                    .request(status_at(epoch, NOW + MINUTE, holding()))
                    .request(resumed),
            ]
        });
        let epoch = runtime.owner_epoch();
        let id = id_of(DEADLINE);
        let (code, line) = answered_from(
            Some(&root),
            &state,
            &["handback", A, "--takeover", id.as_str()],
        );
        let record = runtime.finish();

        assert_eq!(code, 0, "{line}");
        assert_eq!(
            members_of(&line),
            ["instance", "members", "outcome"],
            "{line}"
        );
        for member in [&line["members"][0], &line["members"][1]] {
            assert_eq!(member["release"], "resumed", "{line}");
        }
        if judged {
            assert_eq!(
                line["members"][0]["realtime"]["judgement"]["verdict"], "not_in_battle",
                "why it was released: {line}"
            );
        } else {
            assert!(line["members"][0].get("realtime").is_none(), "{line}");
        }
        assert!(record.unscripted.is_empty(), "a connection beyond the one");
        let handback = only(&record.connections);
        assert_eq!(
            operations(handback),
            wire(&[STATUS, FACTS, REALTIME, STATUS, RESUME, STATUS, RESUME]),
            "the hand-over before any release"
        );
        assert_eq!(
            resumes_asked(handback),
            [resume_of(A, epoch, 3), resume_of(B, epoch, 4)],
            "each by the pause the status shows"
        );
    }
}

#[test]
fn hand_back_c_the_application_declared_realtime_is_asked_before_any_other_is_released() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(HAND_OVER)));
    let (a, b) = pair();
    // B is named and handed back; A, declared realtime, has the battle.
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let holding = || {
            vec![
                a.status(takeover_hold(3, DEADLINE)),
                b.status(takeover_hold(4, DEADLINE)),
            ]
        };
        let facts = || configuration_and_holds(vec![a, b], vec![hold_row(A, DEADLINE)]);
        let on = hand_over_answer(A, resumed_battle(), Some(run_out(&[A, B], true)));
        vec![
            ScriptedConnection::new()
                .request(status_at(epoch, NOW + MINUTE, holding()))
                .request(facts())
                .request(realtime_completed(on)),
            ScriptedConnection::new()
                .request(status_at(epoch, NOW + MINUTE, holding()))
                .request(facts())
                .request(realtime_completed(hand_over_answer(A, no_battle(), None)))
                .request(status_at(epoch, NOW + MINUTE, holding()))
                .request(resumed)
                .request(status_at(epoch, NOW + MINUTE, holding()))
                .request(resumed),
        ]
    });
    let id = id_of(DEADLINE);
    let words = ["handback", B, "--takeover", id.as_str()];
    let (on_code, on) = answered_from(Some(&root), &state, &words);
    let (off_code, off) = answered_from(Some(&root), &state, &words);
    let record = runtime.finish();

    assert_eq!((on_code, off_code), (0, 0), "{on} {off}");
    assert_eq!(on["instance"], B, "{on}");
    assert_eq!(
        on["members"],
        json!([runs_out(B), with_judgement(runs_out(A), resumed_view())]),
        "the one named is not released while the other's battle runs: {on}"
    );
    assert_eq!(off["members"][0]["release"], "resumed", "{off}");
    assert_eq!(off["members"][1]["release"], "resumed", "{off}");
    assert!(record.unscripted.is_empty(), "a connection beyond the two");
    let [battle_on, battle_over] = &record.connections[..] else {
        panic!("two connections");
    };
    assert_eq!(operations(battle_on), wire(&[STATUS, FACTS, REALTIME]));
    assert_eq!(
        operations(battle_over),
        wire(&[STATUS, FACTS, REALTIME, STATUS, RESUME, STATUS, RESUME]),
        "asked before the first release"
    );
    for connection in [battle_on, battle_over] {
        assert_eq!(
            realtime_asked(connection),
            [hand_over_of(A)],
            "the one declared alone"
        );
    }
}

#[test]
fn hand_back_d_the_runtimes_warnings_come_as_it_gave_them() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(HAND_OVER)));
    let a = App::new(A, None);
    let warned = |code: &str, cause: &str| {
        Outcome::relayed(code)
            .alias(A)
            .due_at_unix_ms(RUN_OUT_UNTIL)
            .caused_by(Outcome::relayed(cause))
    };
    let cases = [
        (
            hand_over_answer(A, unconfirmed(), Some(run_out(&[A], true))),
            warned("realtime_hand_over_unresumed", "realtime_unconfirmed"),
        ),
        (
            hand_over_answer(A, resumed_battle(), Some(run_out(&[A], false))),
            warned("realtime_hand_over_unwatched", "invalid_runtime_state_fact"),
        ),
        // What the Runtime's answer does not say: its receipt alone does.
        (
            hand_over_answer(A, resumed_battle(), Some(run_out(&[A], true))),
            warned("realtime_hand_over_unrecorded", "runtime_unavailable"),
        ),
    ];
    for (answer, warning) in cases {
        let watched = answer.run_out.as_ref().is_some_and(|pause| pause.watched);
        let (code_given, cause_given) = (
            warning.code().as_str().to_owned(),
            warning.causes()[0].outcome().code().as_str().to_owned(),
        );
        let runtime = ScriptedRuntime::start(&state, move |epoch| {
            let holding = vec![a.status(takeover_hold(3, DEADLINE))];
            vec![
                ScriptedConnection::new()
                    .request(status_at(epoch, NOW + MINUTE, holding))
                    .request(configuration_and_holds(
                        vec![a],
                        vec![hold_row(A, DEADLINE)],
                    ))
                    .request(completed_with(answer, warning)),
            ]
        });
        let id = id_of(DEADLINE);
        let (code, line) = answered_from(
            Some(&root),
            &state,
            &["handback", A, "--takeover", id.as_str()],
        );
        let record = runtime.finish();

        assert_eq!(code, 0, "a warning fails nothing: {line}");
        assert_eq!(line["members"][0]["release"], "running_out", "{line}");
        assert_eq!(line["run_out"]["watched"], json!(watched), "{line}");
        let warnings = line["warnings"].as_array().expect("warnings");
        assert_eq!(warnings.len(), 1, "{line}");
        let outcome = &warnings[0]["outcome"];
        assert_eq!(outcome["code"], code_given.as_str(), "{line}");
        assert_eq!(
            outcome["values"]["due_at_unix_ms"],
            json!(RUN_OUT_UNTIL),
            "{line}"
        );
        assert_eq!(
            outcome["causes"][0]["code"],
            cause_given.as_str(),
            "why, under it: {line}"
        );
        assert_eq!(
            operations(only(&record.connections)),
            wire(&[STATUS, FACTS, REALTIME])
        );
    }
}

#[test]
fn hand_back_e_a_hand_over_without_an_answer_is_read_from_the_pause() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(HAND_OVER)));
    let (a, b) = pair();
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let asked = || {
            ScriptedConnection::new()
                .request(status_at(
                    epoch,
                    NOW + MINUTE,
                    vec![
                        a.status(takeover_hold(3, DEADLINE)),
                        b.status(takeover_hold(4, DEADLINE)),
                    ],
                ))
                .request(configuration_and_holds(
                    vec![a, b],
                    vec![hold_row(A, DEADLINE)],
                ))
        };
        let replaced = || {
            ScriptedConnection::new().request(status_at(
                epoch,
                NOW + 2 * MINUTE,
                vec![a.status(running_out(6)), b.status(running_out(7))],
            ))
        };
        vec![
            // The Runtime took it and failed it without an answer.
            asked().request(failed),
            replaced(),
            // The connection ended before the receipt; the client reaches the same Runtime again.
            asked().request(|_: &RuntimeRequest| ScriptedAnswer::Close),
            ScriptedConnection::new(),
            replaced(),
        ]
    });
    let id = id_of(DEADLINE);
    let words = ["handback", A, "--takeover", id.as_str()];
    let lines = [
        (
            answered_from(Some(&root), &state, &words),
            "runtime_unavailable",
        ),
        (
            answered_from(Some(&root), &state, &words),
            "runtime_operation_unsupported",
        ),
    ];
    let record = runtime.finish();

    for ((code, line), failure) in &lines {
        assert_eq!(*code, 0, "it was handed over: {line}");
        assert_eq!(line["members"], json!([runs_out(A), runs_out(B)]), "{line}");
        assert_eq!(
            line["run_out"],
            json!({
                "pause_reason": "takeover.running_out",
                "expires_at_unix_ms": RUN_OUT_UNTIL,
                "instance_aliases": [A, B],
            }),
            "as the status shows it, which does not say whether it is watched: {line}"
        );
        assert_eq!(
            line["warnings"][0]["outcome"]["code"], *failure,
            "the failure is said: {line}"
        );
        assert_eq!(line["warnings"].as_array().map(Vec::len), Some(1), "{line}");
    }
    assert!(record.unscripted.is_empty(), "a connection beyond the five");
    let [first, first_read, second, _reconnected, second_read] = &record.connections[..] else {
        panic!("five connections");
    };
    for connection in [first, second] {
        assert_eq!(
            operations(connection),
            wire(&[STATUS, FACTS, REALTIME]),
            "never sent again"
        );
    }
    for connection in [first_read, second_read] {
        assert_eq!(operations(connection), wire(&[STATUS]), "nothing released");
    }
}

#[test]
fn hand_back_f_a_failure_that_left_the_takeovers_hold_keeps_the_takeover() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(HAND_OVER)));
    let (a, b) = pair();
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let holding = || {
            vec![
                a.status(takeover_hold(3, DEADLINE)),
                b.status(takeover_hold(4, DEADLINE)),
            ]
        };
        vec![
            ScriptedConnection::new()
                .request(status_at(epoch, NOW + MINUTE, holding()))
                .request(configuration_and_holds(
                    vec![a, b],
                    vec![hold_row(A, DEADLINE)],
                ))
                .request(failed),
            ScriptedConnection::new().request(status_at(epoch, NOW + 2 * MINUTE, holding())),
        ]
    });
    let id = id_of(DEADLINE);
    let (code, line) = answered_from(
        Some(&root),
        &state,
        &["handback", A, "--takeover", id.as_str()],
    );
    let record = runtime.finish();

    assert_eq!(code, 1, "{line}");
    assert_eq!(line["outcome"]["code"], "runtime_unavailable", "{line}");
    assert_eq!(
        members_of(&line),
        [
            "instance",
            "takeover",
            "expires_at_unix_ms",
            "members",
            "note",
            "next",
            "outcome"
        ],
        "{line}"
    );
    assert_eq!(line["takeover"], id.as_str(), "{line}");
    assert_eq!(line["expires_at_unix_ms"], json!(DEADLINE), "{line}");
    assert_eq!(line["members"][0]["alias"], A, "{line}");
    assert_eq!(line["members"][0]["release"], "kept", "{line}");
    assert_eq!(
        line["members"][0]["outcome"]["code"], "runtime_unavailable",
        "{line}"
    );
    assert_eq!(
        line["members"][1],
        json!({"alias": B, "release": "kept"}),
        "{line}"
    );
    assert!(
        line["note"]
            .as_str()
            .is_some_and(|note| note.contains("At the takeover's deadline the Runtime")),
        "the caller is told what follows by itself: {line}"
    );
    assert_eq!(
        line["next"],
        json!({
            "takeover_mode_normal": mode_words(A, "normal"),
            "handback": handback_words(A),
        }),
        "{line}"
    );
    assert!(record.unscripted.is_empty(), "a connection beyond the two");
    let [asked, read] = &record.connections[..] else {
        panic!("two connections");
    };
    assert_eq!(operations(asked), wire(&[STATUS, FACTS, REALTIME]));
    assert_eq!(operations(read), wire(&[STATUS]), "nothing sent after it");
}

#[test]
fn hand_back_g_a_changed_package_names_the_two_ways_on() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(HAND_OVER)));
    let (a, b) = pair();
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let holding = || {
            vec![
                a.status(takeover_hold(3, DEADLINE)),
                b.status(takeover_hold(4, DEADLINE)),
            ]
        };
        vec![
            ScriptedConnection::new()
                .request(status_at(epoch, NOW + MINUTE, holding()))
                .request(configuration_and_holds(
                    vec![a, b],
                    vec![hold_row(A, DEADLINE)],
                ))
                .request(|request: &RuntimeRequest| {
                    let refused = Outcome::relayed("realtime_declaration_invalid")
                        .realtime_problem(RealtimeProblem::PackageChanged);
                    ScriptedAnswer::failed(
                        request,
                        RuntimeReceiptState::Denied,
                        RuntimeErrorProjection::new(RuntimeErrorCode::PackageInvalid, false)
                            .with_receipt_values(refused),
                    )
                }),
            ScriptedConnection::new().request(status_at(epoch, NOW + MINUTE, holding())),
        ]
    });
    let id = id_of(DEADLINE);
    // B is named: the ways on switch A, whose declaration it is, and hand B's device back.
    let (code, line) = answered_from(
        Some(&root),
        &state,
        &["handback", B, "--takeover", id.as_str()],
    );
    let record = runtime.finish();

    assert_eq!(code, 1, "{line}");
    assert_eq!(
        line["outcome"]["code"], "realtime_declaration_invalid",
        "{line}"
    );
    assert_eq!(
        line["next"],
        json!({
            "takeover_mode_realtime": mode_words(A, "realtime"),
            "takeover_mode_normal": mode_words(A, "normal"),
            "handback": handback_words(B),
        }),
        "{line}"
    );
    assert!(
        line["note"]
            .as_str()
            .is_some_and(|note| note.contains("declare it realtime again")),
        "{line}"
    );
    for member in [&line["members"][0], &line["members"][1]] {
        assert_eq!(member["release"], "kept", "{line}");
    }
    let [asked, read] = &record.connections[..] else {
        panic!("two connections");
    };
    assert_eq!(operations(asked), wire(&[STATUS, FACTS, REALTIME]));
    assert_eq!(operations(read), wire(&[STATUS]), "nothing released");
}

#[test]
fn hand_back_h_a_normal_takeovers_is_as_before_byte_for_byte() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    // A Runtime too old to take a hand-over hands a normal takeover back as before.
    let old = program_root(temp.path(), "old", Some(&declaring(34)));
    let new = program_root(temp.path(), "new", Some(&declaring(HAND_OVER)));
    let (a, b) = pair();
    for (root, rows) in [
        (&old, Vec::new()),
        (&new, Vec::new()),
        // The row of another takeover is none of this one's.
        (&new, vec![hold_row(A, DEADLINE + MINUTE)]),
    ] {
        let runtime = ScriptedRuntime::start(&state, move |epoch| {
            let holding = || {
                vec![
                    a.status(takeover_hold(3, DEADLINE)),
                    b.status(takeover_hold(4, DEADLINE)),
                ]
            };
            vec![
                ScriptedConnection::new()
                    .request(status_at(epoch, NOW + MINUTE, holding()))
                    .request(configuration_and_holds(vec![a, b], rows))
                    .request(status_at(epoch, NOW + MINUTE, holding()))
                    .request(resumed)
                    .request(status_at(epoch, NOW + MINUTE, holding()))
                    .request(resumed),
            ]
        });
        let epoch = runtime.owner_epoch();
        let id = id_of(DEADLINE);
        let (code, line) = answered_from(
            Some(root),
            &state,
            &["handback", A, "--takeover", id.as_str()],
        );
        let record = runtime.finish();

        assert_eq!(code, 0, "{line}");
        let before = json!({
            "instance": A,
            "members": [
                {
                    "alias": A,
                    "release": "resumed",
                    "resumed": line["members"][0]["resumed"].clone(),
                },
                {
                    "alias": B,
                    "release": "resumed",
                    "resumed": line["members"][1]["resumed"].clone(),
                },
            ],
            "outcome": line["outcome"].clone(),
        });
        assert_eq!(
            serde_json::to_string(&line).expect("the line's text"),
            serde_json::to_string(&before).expect("the text of before"),
            "member for member and in its order"
        );
        assert_eq!(
            line["members"][0]["resumed"]["kind"], "scheduling_resumed",
            "{line}"
        );
        assert_eq!(line["outcome"]["code"], "lab_operation_completed", "{line}");
        assert!(record.unscripted.is_empty(), "a connection beyond the one");
        let handback = only(&record.connections);
        assert_eq!(
            operations(handback),
            wire(&[STATUS, FACTS, STATUS, RESUME, STATUS, RESUME]),
            "no hand-over and no further read"
        );
        assert_eq!(
            resumes_asked(handback),
            [resume_of(A, epoch, 3), resume_of(B, epoch, 4)]
        );
    }
}

#[test]
fn hand_back_i_an_old_runtime_is_not_asked_and_an_unread_status_says_so() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let old = program_root(temp.path(), "old", Some(&declaring(HAND_OVER - 1)));
    let new = program_root(temp.path(), "new", Some(&declaring(HAND_OVER)));
    let a = App::new(A, None);
    let other_epoch = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_owner_epoch()
        .expect("another owner epoch")
        .transport();
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let asked = || {
            ScriptedConnection::new()
                .request(status_at(
                    epoch,
                    NOW + MINUTE,
                    vec![a.status(takeover_hold(3, DEADLINE))],
                ))
                .request(configuration_and_holds(
                    vec![a],
                    vec![hold_row(A, DEADLINE)],
                ))
        };
        vec![
            asked(),
            asked().request(failed),
            // Another Runtime answers at the address now: the status is not read.
            ScriptedConnection::in_other_epoch(other_epoch),
        ]
    });
    let id = id_of(DEADLINE);
    let words = ["handback", A, "--takeover", id.as_str()];
    let (old_code, unserved) = answered_from(Some(&old), &state, &words);
    let (unread_code, unread) = answered_from(Some(&new), &state, &words);
    let record = runtime.finish();

    assert_eq!(old_code, 1, "{unserved}");
    assert_eq!(
        unserved["outcome"]["code"], "runtime_operation_unsupported",
        "{unserved}"
    );
    assert_eq!(unserved["members"][0]["release"], "kept", "{unserved}");
    assert_eq!(
        unserved["next"],
        json!({
            "takeover_mode_normal": mode_words(A, "normal"),
            "handback": handback_words(A),
        }),
        "{unserved}"
    );

    assert_eq!(unread_code, 1, "{unread}");
    assert_eq!(unread["outcome"]["code"], "runtime_unavailable", "{unread}");
    assert_eq!(
        unread["outcome"]["causes"].as_array().map(Vec::len),
        Some(1),
        "why the status was not read, under it: {unread}"
    );
    assert_eq!(unread["result_unknown"], json!(true), "{unread}");
    assert!(unread.get("members").is_none(), "nothing is said: {unread}");
    assert_eq!(
        unread["next"],
        json!({"handback": handback_words(A)}),
        "{unread}"
    );

    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the three"
    );
    let [unasked, asked, _other] = &record.connections[..] else {
        panic!("three connections");
    };
    assert_eq!(
        operations(unasked),
        wire(&[STATUS, FACTS]),
        "nothing sent to a Runtime that does not take it"
    );
    assert_eq!(operations(asked), wire(&[STATUS, FACTS, REALTIME]));
}

#[test]
fn hand_back_j_an_application_no_longer_held_is_gone_and_the_others_are_released() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(HAND_OVER)));
    let (a, b) = pair();
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let displaced = || {
            vec![
                a.status(persons_pause(5)),
                b.status(takeover_hold(4, DEADLINE)),
            ]
        };
        vec![
            ScriptedConnection::new()
                .request(status_at(
                    epoch,
                    NOW + MINUTE,
                    vec![
                        a.status(takeover_hold(3, DEADLINE)),
                        b.status(takeover_hold(4, DEADLINE)),
                    ],
                ))
                .request(configuration_and_holds(
                    vec![a, b],
                    vec![hold_row(A, DEADLINE)],
                ))
                .request(denied("realtime_hold_missing")),
            ScriptedConnection::new()
                .request(status_at(epoch, NOW + MINUTE, displaced()))
                .request(status_at(epoch, NOW + MINUTE, displaced()))
                .request(status_at(epoch, NOW + MINUTE, displaced()))
                .request(resumed),
        ]
    });
    let epoch = runtime.owner_epoch();
    let id = id_of(DEADLINE);
    let (code, line) = answered_from(
        Some(&root),
        &state,
        &["handback", A, "--takeover", id.as_str()],
    );
    let record = runtime.finish();

    assert_eq!(code, 0, "{line}");
    assert_eq!(
        line["members"][0],
        json!({"alias": A, "release": "already_gone", "pause_reason": PERSON}),
        "{line}"
    );
    assert_eq!(line["members"][1]["release"], "resumed", "{line}");
    assert!(line.get("run_out").is_none(), "{line}");
    assert_eq!(
        line["warnings"][0]["outcome"]["code"], "realtime_hold_missing",
        "the refusal is said: {line}"
    );
    let [_asked, rest] = &record.connections[..] else {
        panic!("two connections");
    };
    assert_eq!(resumes_asked(rest), [resume_of(B, epoch, 4)]);
}

#[test]
fn hand_back_k_a_takeover_takes_the_place_of_a_pause_a_battle_runs_out_under() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(HAND_OVER)));
    let (a, b) = pair();
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let first = || {
            ScriptedConnection::new()
                .request(status_at(
                    epoch,
                    NOW,
                    vec![a.status(running_out(6)), b.status(running_out(7))],
                ))
                .request(configuration(vec![a, b]))
                .request(paused_at(8))
                .request(paused_at(9))
        };
        vec![
            first(),
            first().request(realtime_completed(realtime_answer(A, already_paused()))),
        ]
    });
    let normal = answered_from(Some(&root), &state, &["takeover", A]);
    let realtime = answered_from(Some(&root), &state, &["takeover", A, "--mode", "realtime"]);
    let record = runtime.finish();

    for ((code, line), mode) in [(&normal, "normal"), (&realtime, "realtime")] {
        assert_eq!(*code, 0, "no other party's pause: {line}");
        assert_eq!(line["takeover"], id_of(DEADLINE), "{line}");
        assert_eq!(line["mode"], mode, "{line}");
        let taken = |alias: &str, revision: u64| {
            json!({
                "alias": alias,
                "hold": "taken",
                "revision": revision,
                "expires_at_unix_ms": DEADLINE,
                "replaced": "takeover.running_out",
            })
        };
        assert_eq!(line["members"], json!([taken(A, 8), taken(B, 9)]), "{line}");
    }
    assert!(record.unscripted.is_empty(), "a connection beyond the two");
    let [normal, realtime] = &record.connections[..] else {
        panic!("two connections");
    };
    assert_eq!(operations(normal), wire(&[STATUS, FACTS, PAUSE, PAUSE]));
    assert_eq!(
        operations(realtime),
        wire(&[STATUS, FACTS, PAUSE, PAUSE, REALTIME])
    );
    assert_eq!(
        realtime_asked(realtime),
        [declaration_of(A, DEADLINE, RealtimeMode::Realtime)]
    );
}

#[test]
fn hand_back_l_an_undone_takeover_keeps_the_hold_over_a_battle_that_may_run() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(HAND_OVER)));
    let (a, b) = pair();
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_at(
                    epoch,
                    NOW,
                    vec![a.status(running_out(6)), b.status(running_out(7))],
                ))
                .request(configuration(vec![a, b]))
                .request(paused_at(8))
                .request(denied("scheduling_already_paused"))
                .request(status_at(
                    epoch,
                    NOW,
                    vec![
                        a.status(takeover_hold(8, DEADLINE)),
                        b.status(persons_pause(9)),
                    ],
                )),
        ]
    });
    let (code, line) = answered_from(Some(&root), &state, &["takeover", A]);
    let record = runtime.finish();

    assert_eq!(code, 1, "{line}");
    assert_eq!(
        line["outcome"]["code"], "scheduling_already_paused",
        "{line}"
    );
    assert_eq!(line["takeover"], id_of(DEADLINE), "{line}");
    assert_eq!(line["released"], json!([]), "{line}");
    assert_eq!(
        line["kept"],
        json!([{"alias": A, "replaced": "takeover.running_out"}]),
        "{line}"
    );
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    let takeover = only(&record.connections);
    assert_eq!(
        operations(takeover),
        wire(&[STATUS, FACTS, PAUSE, PAUSE, STATUS]),
        "no release: without a hold a task could take the game from the front"
    );
}

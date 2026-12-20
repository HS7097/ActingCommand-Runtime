// SPDX-License-Identifier: AGPL-3.0-only

//! A pause lifted by hand (`runtime-client` 36, since 0.12.183; the owner's direction of 12-20
//! that a paused task a person checked may be lifted; the coordinator's rulings of 12-20 on
//! lifting a pause by hand; `contracts/policy-suspension.md`, "Lifting (R19)"): the request
//! `LiftTaskPause` names a pair (task, application) the policy holds paused and the word of why a
//! person lifts it, and its answer `TaskPauseLifted` says which pause was lifted.

use crate::outcome::CodeStr;
use serde::{Deserialize, Serialize};

/// The most bytes of the task id and of the dispatch id a `LiftTaskPause` names.
pub const MAX_TASK_PAUSE_LIFT_ID_BYTES: usize = 256;

crate::outcome_vocabulary! {
    /// Why a person lifts a pause (vocabulary `lift_reason`; the coordinator's rulings of 12-20 on
    /// lifting a pause by hand, item 4): a closed list, never free text. The value `lift_reason`
    /// of `policy_task_pause_released` and the request's `reason`.
    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum TaskPauseLiftReason: "lift_reason" {
        /// The evidence was checked and nothing was found wrong (the owner's "marked as
        /// checked"). The word when the request gives none.
        Checked => "checked",
        /// The screen that held the pair has passed.
        ScreenPassed => "screen_passed",
        /// A person dealt with it in the game.
        PersonDealtWith => "person_dealt_with",
        /// The fault was repaired outside the main package.
        RepairedElsewhere => "repaired_elsewhere",
    }
}

impl TaskPauseLiftReason {
    /// The word a request without one lifts with.
    pub const DEFAULT: Self = Self::Checked;

    /// The word `word` names; `None` for any other text.
    pub fn named(word: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|reason| reason.as_str() == word)
    }
}

/// What `LiftTaskPause` answers (`RuntimeResult::TaskPauseLifted`): the pair, the dispatch whose
/// pause was lifted, why its settlement paused it (`pause_cause`, a word of the vocabulary
/// `pause_cause`) and with which failure (`failure_code`, left out for a spelling the catalog does
/// not register), the word of the lift, and whether this request recorded it: `false` when an
/// earlier request had lifted the same pause, `lift_reason` then being that request's word.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskPauseLift {
    pub instance_alias: String,
    pub task_id: String,
    pub decision_id: String,
    pub pause_cause: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_code: Option<CodeStr>,
    pub lift_reason: TaskPauseLiftReason,
    pub recorded: bool,
}

/// Whether `value` is a task id or a dispatch id a `LiftTaskPause` may name: 1 to
/// [`MAX_TASK_PAUSE_LIFT_ID_BYTES`] bytes without a control character.
pub fn task_pause_lift_id_valid(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_TASK_PAUSE_LIFT_ID_BYTES
        && !value.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RuntimeOperation, RuntimeOperationKind, ui_allows};
    use serde_json::json;

    // A lift by hand: the request's wire shape, its closed list of words and its answer.
    #[test]
    fn task_lift_c1_the_request_and_its_answer_take_the_closed_words_only() {
        let request = RuntimeOperation::LiftTaskPause {
            instance_alias: "node.a".to_owned(),
            task_id: "neutral.task".to_owned(),
            decision_id: None,
            reason: TaskPauseLiftReason::DEFAULT,
        };
        assert_eq!(request.kind(), RuntimeOperationKind::LiftTaskPause);
        assert!(request.validate().is_ok());
        assert!(ui_allows(RuntimeOperationKind::LiftTaskPause));
        assert_eq!(
            RuntimeOperationKind::LiftTaskPause
                .success_code()
                .map(|code| code.as_str()),
            Some("request_lift_task_pause_completed")
        );
        let wire = serde_json::to_value(&request).expect("the request's JSON");
        assert_eq!(
            wire,
            json!({
                "operation": "lift_task_pause",
                "instance_alias": "node.a",
                "task_id": "neutral.task",
                "reason": "checked",
            })
        );
        for word in [
            "checked",
            "screen_passed",
            "person_dealt_with",
            "repaired_elsewhere",
        ] {
            let reason = TaskPauseLiftReason::named(word).expect("a word of the list");
            assert_eq!(reason.as_str(), word);
            assert_eq!(serde_json::to_value(reason).expect("the word"), json!(word));
        }
        assert!(TaskPauseLiftReason::named("looked").is_none());
        let mut unknown = wire.clone();
        unknown["reason"] = json!("looked");
        assert!(serde_json::from_value::<RuntimeOperation>(unknown).is_err());
        let mut extra = wire;
        extra["note"] = json!("free text");
        assert!(serde_json::from_value::<RuntimeOperation>(extra).is_err());
        let named = RuntimeOperation::LiftTaskPause {
            instance_alias: "node.a".to_owned(),
            task_id: "neutral.task".to_owned(),
            decision_id: Some("decision-1".to_owned()),
            reason: TaskPauseLiftReason::PersonDealtWith,
        };
        assert!(named.validate().is_ok());
        let named_wire = serde_json::to_value(&named).expect("the request's JSON");
        assert_eq!(named_wire["decision_id"], json!("decision-1"));
        assert_eq!(named_wire["reason"], json!("person_dealt_with"));

        for (task_id, decision_id) in [
            ("", None),
            ("neutral\ntask", None),
            ("neutral.task", Some(String::new())),
            (
                "neutral.task",
                Some("d".repeat(MAX_TASK_PAUSE_LIFT_ID_BYTES + 1)),
            ),
        ] {
            let refused = RuntimeOperation::LiftTaskPause {
                instance_alias: "node.a".to_owned(),
                task_id: task_id.to_owned(),
                decision_id,
                reason: TaskPauseLiftReason::Checked,
            };
            assert!(refused.validate().is_err(), "{refused:?}");
        }

        let answer = TaskPauseLift {
            instance_alias: "node.a".to_owned(),
            task_id: "neutral.task".to_owned(),
            decision_id: "decision-1".to_owned(),
            pause_cause: "unrecorded_screen".to_owned(),
            failure_code: None,
            lift_reason: TaskPauseLiftReason::ScreenPassed,
            recorded: true,
        };
        let answered = serde_json::to_value(&answer).expect("the answer's JSON");
        assert_eq!(answered["lift_reason"], json!("screen_passed"));
        assert!(answered.get("failure_code").is_none());
        assert_eq!(
            serde_json::from_value::<TaskPauseLift>(answered.clone()).expect("the answer reads"),
            answer
        );
        let mut more = answered;
        more["note"] = json!(1);
        assert!(serde_json::from_value::<TaskPauseLift>(more).is_err());
    }
}

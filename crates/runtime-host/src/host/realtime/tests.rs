// SPDX-License-Identifier: AGPL-3.0-only

//! What a receipt without an answer says of an input, by its state (`contracts/runtime-interface.md`,
//! `RealtimeControl`; the review of the press in one action, its last remark): Denied, nothing of it
//! was sent; Failed, what became of it is not known. Built by hand, no host and no clock.

use super::*;

/// A refusal of the hold, as the lease's checks answer once the input was handed to its device.
fn refusal() -> RequestFailure {
    denied(RuntimeHostError::request(
        RealtimeCode::HoldMissing,
        OPERATION,
        RuntimeErrorCode::InvalidRequest,
    ))
}

#[test]
fn a_failure_after_the_input_was_handed_over_is_failed_whatever_it_was() {
    let refused = refusal();
    assert_eq!(refused.state, RuntimeReceiptState::Denied);
    let after = unanswered(refused);
    assert_eq!(after.state, RuntimeReceiptState::Failed);
    assert_eq!(after.error.code(), RealtimeCode::HoldMissing.as_str());
    assert!(!after.poison_runtime, "nothing else of it changes");

    // The terminal record of a press refused by a failure that poisons, which leaves no answer to
    // say what was sent; that of a hand-over that replaced nothing, by any failure.
    let press = RealtimeAction::Press {
        input: InputAction::Tap { x: 5, y: 4 },
        run_ms: 0,
    };
    let poisoned = RequestFailure {
        poison_runtime: true,
        ..refusal()
    };
    for (action, unwritten) in [(press, poisoned), (RealtimeAction::HandOver, refusal())] {
        let Err(ended) = unrecorded(&action, normal("fixture-instance-a"), None, unwritten) else {
            panic!("no answer without its record: {action:?}");
        };
        assert_eq!(ended.state, RuntimeReceiptState::Failed, "{action:?}");
    }

    // Every other action sends nothing of the agent's: its failure is answered as it is.
    let Err(ended) = unrecorded(
        &RealtimeAction::AfterPress,
        normal("fixture-instance-a"),
        None,
        refusal(),
    ) else {
        panic!("no answer without its record");
    };
    assert_eq!(ended.state, RuntimeReceiptState::Denied);
}

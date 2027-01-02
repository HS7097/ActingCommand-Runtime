// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.205 (`contracts/agent-wake.md`, "What went wrong, by kind"; `actingd-config` 83): a wake
// rule may name each of the nine kinds of what went wrong, needs no code for it and turns nothing on
// by itself: a configuration with no section has no key of it, and no default names a rule. The names
// are made up.

use super::*;
use crate::agent_wake::*;
use actingcommand_contract::RuntimeConfigManifest;
use serde_json::{Value, json};

const DEVICE: DeviceBounds = DeviceBounds {
    application_stop_ms: 60_000,
    emulator_stop_ms: 200_000,
    emulator_start_ms: 190_000,
};

// What a start and `check-config` make of a file with these members over the shipped defaults.
fn checked(file: Value) -> Result<EffectiveConfig, ConfigFailure> {
    let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
    let mut parameters = render_parameters(&mechanism_rows(), &[], &defaults, &file, &|_| None)?;
    annotate_settable(&mut parameters)?;
    let config = EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    })?;
    config.check(&CheckContext::new(5_000, DEVICE))?;
    Ok(config)
}

// A whole section whose one rule names `kind`.
fn naming(kind: &str) -> Value {
    json!({
        "agent_wake": {
            "enabled": true,
            "summary": {"max_chars": 100},
            "body": {
                "dir": "agent-wakes", "max_bytes": 65536, "retention_days": 14, "max_files": 512,
            },
            "delivery": {
                "queue_capacity": 64, "coalesce_ms": 3000, "send_deadline_ms": 30000,
                "retry_interval_ms": 300000, "give_up_ms": 86400000, "channel_gap_ms": 5000,
                "history_rows": 32, "panic_backoff_ms": 60000, "panic_backoff_max_ms": 900000,
            },
            "quiet": {"windows": [], "hold_until_unix_ms": 0},
            "budget": {"daily_cap": 24},
            "rules": [{
                "id": "wrong", "on": {"kinds": [kind]}, "instances": "*", "to": "总览",
                "cooldown_ms": 1800000, "daily_cap": 8,
            }],
        },
    })
}

#[test]
fn a_rule_may_name_each_kind_of_what_went_wrong_and_no_default_does() {
    for kind in [
        "standby_set_aside",
        "rest_here_failed",
        "application_not_back",
        "takeover_unresumed",
        "switch_failing",
        "runtime_started",
        "disk_gate_closed",
        "emulator_withheld",
        "awaiting_person",
    ] {
        let section = checked(naming(kind))
            .unwrap_or_else(|refused| panic!("{kind}: {refused:?}"))
            .agent_wake()
            .expect("the section in effect")
            .expect("the configuration carries it");
        let [rule] = section.rules.as_slice() else {
            panic!("{kind}: one rule: {:?}", section.rules);
        };
        assert_eq!(rule.kinds, [kind]);
        assert!(rule.codes.is_empty(), "{kind} needs no code");
        assert_eq!(rule.summary_at, None, "{kind} has no time of its own");
    }
    // A word near one of them is none.
    let refused = checked(naming("runtime_restarted")).expect_err("a kind outside the closed list");
    assert_eq!(refused.failure_code(), ConfigCode::AgentWakeConfigInvalid);
    assert_eq!(refused.problem(), Some(ConfigValueProblem::KindUnknown));
    // Without the section there is none of it: nothing is on by default.
    let without = checked(json!({})).expect("the defaults pass");
    assert!(
        without
            .agent_wake()
            .expect("the configuration reads")
            .is_none()
    );
}

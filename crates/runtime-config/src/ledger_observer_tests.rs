// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #383 AO-1 (`contracts/ledger-observer.md` §15; `contracts/v012-register.md` §5): every
// `ledger_observer` key is parsed, checked and defaulted in v0.12.0, the keys only 0.12.x slices
// read included. The defaults are the contract's §15 table; whether an instruction may change a
// key is AO-1's decision on §15's proposal (watermark, batch and write-path values are read when
// the ledger opens; the probes' own periods and thresholds when they run); the rules are §7's
// configuration check and §9.1's one wait per attempt.

use super::*;
use crate::ledger_observer::{
    BUFFER_BYTES, BUFFER_HYSTERESIS_RATIO, BUFFER_RECORDS, BUFFER_TIER1_RATIO, BUFFER_TIER2_RATIO,
    BUFFER_TIER3_RATIO, DUMP_MAX_BYTES, FACT_SNAPSHOT_INTERVAL_MS, FLUSH_ATTEMPT_STALL_MS,
    FLUSH_BATCH_RECORDS, FLUSH_BATCH_RECORDS_BUSY, FLUSH_LAG_WARN_MS, HEALTH_PROBE_INTERVAL_MS,
    OPEN_TIMEOUT_MS, OPEN_WARN_RATIO_MILLI, PROBE_INTERVAL_MS, PROBE_SAMPLE_KEYS, READ_BUDGET_MS,
    REQUEST_INDEX_RECORDS, SCRUB_CHUNK_ROWS, SCRUB_OVERDUE_DAYS, SCRUB_PASS_INTERVAL_MS,
    SCRUB_PROGRESS_INTERVAL_MS, SCRUB_ROWS_PER_SECOND, SCRUB_TABLE_CHECK_BURST_BYTES,
    SCRUB_TABLE_CHECK_BYTES_PER_SECOND, SCRUB_TABLE_CHECK_DEFERRALS_WARN,
    SCRUB_TABLE_CHECK_ESTIMATE_WINDOW_MS, SCRUB_TABLE_CHECK_MEMORY_RESUME_MILLI,
    SCRUB_TABLE_CHECK_MEMORY_YIELD_MAX_BYTES, SCRUB_TABLE_CHECK_MEMORY_YIELD_MILLI,
    SCRUB_TABLE_CHECK_MEMORY_YIELD_MIN_BYTES, SCRUB_WHOLE_FILE_CHECK_INTERVAL_MS,
    SCRUB_WHOLE_FILE_CHECK_WAL_LIMIT_BYTES, SPILL_BATCH_BYTES, START_READ_LOG_PATH,
    STATUS_GAP_WINDOW_MS, TAG_REOBSERVE_PREFIXES, TAG_WORKBENCH_PATTERNS,
    WAL_CHECKPOINT_INTERVAL_MS, WAL_LIMIT_BYTES, WAL_OVER_LIMIT_MS, WRITE_ATTEMPTS,
    WRITE_RETRY_BACKOFF_MS, WRITER_REPLY_TIMEOUT_MS,
};
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, ConfigSettingChange, FactScalar, RuntimeConfigManifest,
};
use serde_json::{Value, json};

const DEVICE: DeviceBounds = DeviceBounds {
    application_stop_ms: 60_000,
    emulator_stop_ms: 200_000,
    emulator_start_ms: 190_000,
};

// §15 `tag.workbench_patterns`.
const WORKBENCH_PATTERNS: [&str; 19] = [
    "task.*.last_duration_ms",
    "task.*.last_outcome",
    "task.*.failure_streak",
    "task.*.completed_at_unix_ms",
    "host.scheduling_pause",
    "host.install_transition",
    "host.install_transition.pauses",
    "host.perf_baseline.*",
    "host.perf_calibration.*",
    "host.config_overrides",
    "host.contained_settlement",
    "host.idle_state",
    "host.agent_wake",
    "host.capped_episodes",
    "host.state_root_installation",
    // Workflow #453 S2: the entries whose first-start pause was applied.
    "host.start_pause_applied",
    // Realtime S2: the takeovers declared realtime.
    "host.realtime_holds",
    // #285 S12: how much is stored.
    "host.storage",
    // #285: what a person marked to be left where it is.
    "host.ledger_holds",
];
// §15 `tag.reobserve_prefixes`.
const REOBSERVE_PREFIXES: [&str; 10] = [
    "device.",
    "backend.",
    "application.",
    "lease.",
    "provider.",
    "config.",
    "task.page",
    "task.game",
    "task.server",
    "host.pack_registry.",
];

fn context() -> CheckContext {
    CheckContext::new(5_000, DEVICE)
}

fn shipped() -> Value {
    DefaultsFile::shipped()
        .expect("the shipped defaults file parses")
        .1
}

// The rows a start renders from a file whose `ledger_observer` section is `section`.
fn render(section: Value) -> Result<Vec<ConfigParameter>, ConfigFailure> {
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &[],
        &shipped(),
        &json!({ "ledger_observer": section }),
        &|_| None,
    )?;
    annotate_settable(&mut parameters)?;
    Ok(parameters)
}

fn from_file(section: Value) -> EffectiveConfig {
    EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters: render(section).expect("every key resolves"),
    })
    .expect("every key is in the key table")
}

fn json_text(value: &FactScalar) -> Value {
    match value {
        FactScalar::String(text) => serde_json::from_str(text).expect("canonical JSON"),
        other => panic!("a list or decimal is reported as JSON text: {other:?}"),
    }
}

// §15: every key of the section, defaulted from the defaults file (source `default`), with
// AO-1's settable decision; the section in effect reads the same values and passes its check.
#[test]
fn ao1_keys_every_ledger_observer_key_has_its_contract_default() {
    let parameters = render(json!({})).expect("the defaults resolve");
    let reported = |key: &str| {
        parameters
            .iter()
            .find(|parameter| parameter.key == key)
            .unwrap_or_else(|| panic!("no parameter {key}"))
    };
    // (key, default, settable while the Runtime runs).
    let scalars = [
        (BUFFER_BYTES, FactScalar::Integer(67_108_864), false),
        (BUFFER_RECORDS, FactScalar::Integer(20_480), false),
        (SPILL_BATCH_BYTES, FactScalar::Integer(4_194_304), false),
        (DUMP_MAX_BYTES, FactScalar::Integer(1_073_741_824), false),
        (FLUSH_BATCH_RECORDS, FactScalar::Integer(256), false),
        (FLUSH_BATCH_RECORDS_BUSY, FactScalar::Integer(2_048), false),
        (WRITE_ATTEMPTS, FactScalar::Integer(5), false),
        (
            FLUSH_ATTEMPT_STALL_MS,
            FactScalar::DurationMs(120_000),
            false,
        ),
        (FLUSH_LAG_WARN_MS, FactScalar::DurationMs(5_000), true),
        (
            HEALTH_PROBE_INTERVAL_MS,
            FactScalar::DurationMs(1_000),
            false,
        ),
        (PROBE_INTERVAL_MS, FactScalar::DurationMs(60_000), true),
        (PROBE_SAMPLE_KEYS, FactScalar::Integer(1_024), true),
        (REQUEST_INDEX_RECORDS, FactScalar::Integer(4_096), false),
        (
            STATUS_GAP_WINDOW_MS,
            FactScalar::DurationMs(86_400_000),
            true,
        ),
    ];
    for (key, value, settable) in &scalars {
        let parameter = reported(key);
        assert_eq!(&parameter.value, value, "{key}");
        assert_eq!(parameter.source, ConfigParameterSource::Default, "{key}");
        assert_eq!(parameter.settable, *settable, "{key}");
    }
    let texts = [
        (BUFFER_TIER1_RATIO, json!(0.60)),
        (BUFFER_TIER2_RATIO, json!(0.75)),
        (BUFFER_TIER3_RATIO, json!(0.90)),
        (BUFFER_HYSTERESIS_RATIO, json!(0.10)),
        (WRITE_RETRY_BACKOFF_MS, json!([0, 100, 250, 500, 1000])),
        (TAG_WORKBENCH_PATTERNS, json!(WORKBENCH_PATTERNS)),
        (TAG_REOBSERVE_PREFIXES, json!(REOBSERVE_PREFIXES)),
    ];
    for (key, value) in &texts {
        let parameter = reported(key);
        assert_eq!(&json_text(&parameter.value), value, "{key}");
        assert_eq!(parameter.source, ConfigParameterSource::Default, "{key}");
        assert!(!parameter.settable, "{key}");
    }
    // The 21 keys of §15, #411 A51's `read_budget_ms` and `close_timeout_ms`, P0-LO's
    // `open_timeout_ms` and `open_warn_ratio_milli`, LN-5's `history_page_rows`, LN-TUNE's
    // `writer_reply_timeout_ms`, LN-8's `open_verify_tail_records`, LN-9's three scrub keys and
    // LN-WS's `read_check_vm_steps` and `history_scan_rows`, #422 LN-7c Q's
    // `frame_query_steps_per_second` and `frame_query_chunk_frames`, 0.12.193's
    // `scrub_whole_file_check_interval_ms`, `wal_checkpoint_interval_ms`, `wal_limit_bytes` and
    // `wal_over_limit_ms`, 0.12.196's `scrub_progress_interval_ms` and `scrub_overdue_days`,
    // 0.12.200's `scrub_whole_file_check_wal_limit_bytes`, and 0.12.205's
    // `fact_snapshot_interval_ms` and eight `scrub_table_check_*`.
    assert_eq!(
        parameters
            .iter()
            .filter(|parameter| parameter.key.starts_with("ledger_observer."))
            .count(),
        51
    );

    let config = from_file(json!({}));
    config
        .check(&context())
        .expect("the defaults pass the check");
    let section = config.ledger_observer().expect("the section in effect");
    assert_eq!(section.write_attempts, 5);
    assert_eq!(section.write_retry_backoff_ms, vec![0, 100, 250, 500, 1000]);
    assert_eq!(section.flush_attempt_stall_ms, 120_000);
    assert_eq!(section.health_probe_interval_ms, 1_000);
    assert_eq!(section.dump_max_bytes, 1_073_741_824);
    assert_eq!(section.tag_workbench_patterns, WORKBENCH_PATTERNS);
    assert_eq!(section.tag_reobserve_prefixes, REOBSERVE_PREFIXES);
    // A host started without a manifest reads the same section from the defaults file.
    assert_eq!(EffectiveConfig::default().ledger_observer(), Ok(section));
}

// §7 "configuration check" and §9.1: a value of the wrong type or outside its range is refused
// as the file layer is rendered, a broken section rule by the check a start and check-config
// make, both `config_value_invalid` with the key and why. Through an instruction a key read when
// the ledger opens is `config_key_not_settable`, and a probe value outside its range is refused
// while the configuration in effect stays.
#[test]
fn ao1_keys_ledger_observer_values_that_break_a_rule_are_refused() {
    let refusals = [
        (
            "tier 1 at tier 2",
            json!({"buffer": {"tier1_ratio": 0.75}}),
            BUFFER_TIER1_RATIO,
            ConfigValueProblem::SectionCheck,
        ),
        (
            "tier 2 above tier 3",
            json!({"buffer": {"tier2_ratio": 0.95}}),
            BUFFER_TIER2_RATIO,
            ConfigValueProblem::SectionCheck,
        ),
        (
            "tier 3 above the budget",
            json!({"buffer": {"tier3_ratio": 1.5}}),
            BUFFER_TIER3_RATIO,
            ConfigValueProblem::SectionCheck,
        ),
        (
            "no hysteresis",
            json!({"buffer": {"hysteresis_ratio": 0.0}}),
            BUFFER_HYSTERESIS_RATIO,
            ConfigValueProblem::SectionCheck,
        ),
        (
            "a ratio as text",
            json!({"buffer": {"tier1_ratio": "0.6"}}),
            BUFFER_TIER1_RATIO,
            ConfigValueProblem::WrongType,
        ),
        (
            "a spill batch larger than the gap between tiers 2 and 3",
            json!({"spill_batch_bytes": 16_777_216}),
            SPILL_BATCH_BYTES,
            ConfigValueProblem::SectionCheck,
        ),
        (
            "no write attempt",
            json!({"write_attempts": 0}),
            WRITE_ATTEMPTS,
            ConfigValueProblem::OutOfRange,
        ),
        (
            "fewer waits than attempts",
            json!({"write_attempts": 2, "write_retry_backoff_ms": [0]}),
            WRITE_RETRY_BACKOFF_MS,
            ConfigValueProblem::SectionCheck,
        ),
        (
            "a wait that is no number of milliseconds",
            json!({"write_retry_backoff_ms": [0, 100, 250, 500, -1]}),
            WRITE_RETRY_BACKOFF_MS,
            ConfigValueProblem::WrongType,
        ),
        (
            "a stall limit of zero",
            json!({"flush_attempt_stall_ms": 0}),
            FLUSH_ATTEMPT_STALL_MS,
            ConfigValueProblem::OutOfRange,
        ),
        (
            "an empty tag pattern",
            json!({"tag": {"workbench_patterns": [""]}}),
            TAG_WORKBENCH_PATTERNS,
            ConfigValueProblem::SectionCheck,
        ),
        (
            "a prefix that is no text",
            json!({"tag": {"reobserve_prefixes": [1]}}),
            TAG_REOBSERVE_PREFIXES,
            ConfigValueProblem::WrongType,
        ),
    ];
    for (case, section, config_key, problem) in refusals {
        let refused = match render(section) {
            Err(refused) => refused,
            Ok(parameters) => EffectiveConfig::from_manifest(&RuntimeConfigManifest {
                subsystems: Vec::new(),
                parameters,
            })
            .expect("every key is in the key table")
            .check(&context())
            .expect_err(case),
        };
        assert_eq!(
            refused.failure_code(),
            ConfigCode::ConfigValueInvalid,
            "{case}"
        );
        assert_eq!(refused.config_key(), config_key, "{case}");
        assert_eq!(refused.problem(), Some(problem), "{case}");
    }

    // Two attempts with two waits is a whole policy.
    let two = from_file(json!({"write_attempts": 2, "write_retry_backoff_ms": [0, 50]}));
    two.check(&context()).expect("two attempts, two waits");
    let section = two.ledger_observer().expect("the section in effect");
    assert_eq!(
        (section.write_attempts, section.write_retry_backoff_ms),
        (2, vec![0, 50])
    );

    let stamp = InstructionStamp {
        set_unix_ms: 1,
        set_in_owner_epoch: "epoch".to_owned(),
        request_id: "request".to_owned(),
        channel: None,
    };
    let running = from_file(json!({}));
    let change = |key: &str, value: Value| ConfigSettingChange {
        key: key.to_owned(),
        value: Some(value),
    };
    let refused = running
        .apply(&[change(WRITE_ATTEMPTS, json!(3))], &stamp, &context())
        .expect_err("a write-path key is read when the ledger opens");
    assert_eq!(refused.failure_code(), ConfigCode::ConfigKeyNotSettable);
    assert_eq!(refused.config_key(), WRITE_ATTEMPTS);
    let refused = running
        .apply(&[change(PROBE_INTERVAL_MS, json!(0))], &stamp, &context())
        .expect_err("a probe period of zero");
    assert_eq!(refused.failure_code(), ConfigCode::ConfigValueInvalid);
    assert_eq!(refused.config_key(), PROBE_INTERVAL_MS);
    assert_eq!(refused.problem(), Some(ConfigValueProblem::OutOfRange));
    assert_eq!(
        running.ledger_observer(),
        from_file(json!({})).ledger_observer()
    );
}

// P0-LO (brief model items 1, 3, 4): a file that names neither key, a revision-5 section, is
// accepted and the open's deadline is 600 000 ms and its warning ratio 500 from the defaults
// file; an explicit in-range value is taken; neither key may be changed while running.
#[test]
fn p0_lo_the_open_deadline_and_its_warning_ratio_default_and_take_an_explicit_value() {
    // A revision-5 section and one that names both keys are both members the file accepts.
    serde_json::from_value::<LedgerObserverFile>(json!({"close_timeout_ms": 60_000}))
        .expect("a section that names neither key");
    serde_json::from_value::<LedgerObserverFile>(
        json!({"open_timeout_ms": 120_000, "open_warn_ratio_milli": 800}),
    )
    .expect("a section that names both keys");

    fn reported(parameters: &[ConfigParameter], key: &str) -> ConfigParameter {
        parameters
            .iter()
            .find(|parameter| parameter.key == key)
            .cloned()
            .unwrap_or_else(|| panic!("no parameter {key}"))
    }
    let parameters = render(json!({})).expect("a file that names neither key resolves");
    for (key, value) in [
        (OPEN_TIMEOUT_MS, FactScalar::DurationMs(600_000)),
        (OPEN_WARN_RATIO_MILLI, FactScalar::Integer(500)),
    ] {
        let parameter = reported(&parameters, key);
        assert_eq!(parameter.value, value, "{key}");
        assert_eq!(parameter.source, ConfigParameterSource::Default, "{key}");
        assert!(!parameter.settable, "{key}");
    }
    let defaulted = from_file(json!({}));
    defaulted
        .check(&context())
        .expect("the defaults pass the check");
    let section = defaulted.ledger_observer().expect("the section in effect");
    assert_eq!(
        (section.open_timeout_ms, section.open_warn_ratio_milli),
        (600_000, 500)
    );
    // A host started without a manifest reads the same values from the defaults file.
    assert_eq!(EffectiveConfig::default().ledger_observer(), Ok(section));

    let explicit = json!({"open_timeout_ms": 120_000, "open_warn_ratio_milli": 800});
    let parameters = render(explicit.clone()).expect("in-range values resolve");
    for (key, value) in [
        (OPEN_TIMEOUT_MS, FactScalar::DurationMs(120_000)),
        (OPEN_WARN_RATIO_MILLI, FactScalar::Integer(800)),
    ] {
        let parameter = reported(&parameters, key);
        assert_eq!(parameter.value, value, "{key}");
        assert_eq!(parameter.source, ConfigParameterSource::Explicit, "{key}");
    }
    let configured = from_file(explicit);
    configured
        .check(&context())
        .expect("in-range values pass the check");
    let section = configured.ledger_observer().expect("the section in effect");
    assert_eq!(
        (section.open_timeout_ms, section.open_warn_ratio_milli),
        (120_000, 800)
    );

    // Start-time only: an instruction is refused for each key and the values in effect stay.
    let stamp = InstructionStamp {
        set_unix_ms: 1,
        set_in_owner_epoch: "epoch".to_owned(),
        request_id: "request".to_owned(),
        channel: None,
    };
    for (key, value) in [
        (OPEN_TIMEOUT_MS, json!(300_000)),
        (OPEN_WARN_RATIO_MILLI, json!(700)),
    ] {
        let refused = configured
            .apply(
                &[ConfigSettingChange {
                    key: key.to_owned(),
                    value: Some(value),
                }],
                &stamp,
                &context(),
            )
            .expect_err("the key is read when the ledger opens");
        assert_eq!(
            refused.failure_code(),
            ConfigCode::ConfigKeyNotSettable,
            "{key}"
        );
        assert_eq!(refused.config_key(), key);
    }
    assert_eq!(configured.ledger_observer(), Ok(section));
}

// P0-LO (brief model items 1, 3): a deadline below 10 000 ms or above 600 000 ms and a warning
// ratio below 100 or above 1 000 are refused as `config_value_invalid` (`out_of_range`) for
// their key.
#[test]
fn p0_lo_open_values_outside_their_ranges_are_refused() {
    for (section, config_key) in [
        (json!({"open_timeout_ms": 9_999}), OPEN_TIMEOUT_MS),
        (json!({"open_timeout_ms": 600_001}), OPEN_TIMEOUT_MS),
        (json!({"open_warn_ratio_milli": 99}), OPEN_WARN_RATIO_MILLI),
        (
            json!({"open_warn_ratio_milli": 1_001}),
            OPEN_WARN_RATIO_MILLI,
        ),
    ] {
        let case = section.to_string();
        let refused = render(section).expect_err(&case);
        assert_eq!(
            refused.failure_code(),
            ConfigCode::ConfigValueInvalid,
            "{case}"
        );
        assert_eq!(refused.config_key(), config_key, "{case}");
        assert_eq!(
            refused.problem(),
            Some(ConfigValueProblem::OutOfRange),
            "{case}"
        );
    }
}

// #422 LN-TUNE (brief rd-1026/brief-ln-tune.md item 1): `writer_reply_timeout_ms` is read from
// the defaults file (10 000 ms) and from an explicit value, is read when the ledger opens (an
// instruction is refused), and a value below 1 000 ms or above 600 000 ms is refused as
// `config_value_invalid` (`out_of_range`); a read budget at the reply limit in effect breaks the
// section's rule that a read stops before its caller stops waiting.
#[test]
fn ln_tune_the_writer_reply_timeout_is_read_and_refuses_an_out_of_range_value() {
    let defaulted = from_file(json!({}));
    defaulted
        .check(&context())
        .expect("the defaults pass the check");
    let section = defaulted.ledger_observer().expect("the section in effect");
    assert_eq!(section.writer_reply_timeout_ms, 10_000);
    let parameter = render(json!({}))
        .expect("the defaults resolve")
        .into_iter()
        .find(|parameter| parameter.key == WRITER_REPLY_TIMEOUT_MS)
        .expect("the key is reported");
    assert_eq!(parameter.value, FactScalar::DurationMs(10_000));
    assert_eq!(parameter.source, ConfigParameterSource::Default);
    assert!(!parameter.settable);

    let configured = from_file(json!({"writer_reply_timeout_ms": 30_000}));
    configured
        .check(&context())
        .expect("an in-range value passes the check");
    let section = configured.ledger_observer().expect("the section in effect");
    assert_eq!(section.writer_reply_timeout_ms, 30_000);
    let stamp = InstructionStamp {
        set_unix_ms: 1,
        set_in_owner_epoch: "epoch".to_owned(),
        request_id: "request".to_owned(),
        channel: None,
    };
    let refused = configured
        .apply(
            &[ConfigSettingChange {
                key: WRITER_REPLY_TIMEOUT_MS.to_owned(),
                value: Some(json!(60_000)),
            }],
            &stamp,
            &context(),
        )
        .expect_err("the key is read when the ledger opens");
    assert_eq!(refused.failure_code(), ConfigCode::ConfigKeyNotSettable);
    assert_eq!(configured.ledger_observer(), Ok(section));

    for value in [999, 600_001] {
        let case = format!("writer_reply_timeout_ms {value}");
        let refused = render(json!({"writer_reply_timeout_ms": value})).expect_err(&case);
        assert_eq!(
            refused.failure_code(),
            ConfigCode::ConfigValueInvalid,
            "{case}"
        );
        assert_eq!(refused.config_key(), WRITER_REPLY_TIMEOUT_MS, "{case}");
        assert_eq!(
            refused.problem(),
            Some(ConfigValueProblem::OutOfRange),
            "{case}"
        );
    }

    let refused = from_file(json!({"writer_reply_timeout_ms": 1_000, "read_budget_ms": 1_000}))
        .check(&context())
        .expect_err("a read budget at the reply limit");
    assert_eq!(refused.failure_code(), ConfigCode::ConfigValueInvalid);
    assert_eq!(refused.config_key(), READ_BUDGET_MS);
    assert_eq!(refused.problem(), Some(ConfigValueProblem::SectionCheck));
}

// #422 LN-9 (LEAN-L §3.7, §6; Alice's ruling 57): the scrub's three keys are read from the defaults
// file (625 rows a second, chunks of 256 rows, a pass every 2 400 000 ms) and from explicit values;
// the rate is settable (an instruction in its range takes effect, one out of it is refused and the
// rate in effect stays), the chunk and the pass interval are read when the ledger opens; a value
// outside its range is `config_value_invalid` (`out_of_range`).
#[test]
fn ln9_the_scrub_keys_default_take_explicit_values_and_refuse_out_of_range_values() {
    let defaulted = from_file(json!({}));
    defaulted
        .check(&context())
        .expect("the defaults pass the check");
    let section = defaulted.ledger_observer().expect("the section in effect");
    assert_eq!(
        (
            section.scrub_rows_per_second,
            section.scrub_chunk_rows,
            section.scrub_pass_interval_ms
        ),
        (625, 256, 2_400_000)
    );
    let parameters = render(json!({})).expect("the defaults resolve");
    for (key, value, settable) in [
        (SCRUB_ROWS_PER_SECOND, FactScalar::Integer(625), true),
        (SCRUB_CHUNK_ROWS, FactScalar::Integer(256), false),
        (
            SCRUB_PASS_INTERVAL_MS,
            FactScalar::DurationMs(2_400_000),
            false,
        ),
    ] {
        let parameter = parameters
            .iter()
            .find(|parameter| parameter.key == key)
            .unwrap_or_else(|| panic!("no parameter {key}"));
        assert_eq!(parameter.value, value, "{key}");
        assert_eq!(parameter.source, ConfigParameterSource::Default, "{key}");
        assert_eq!(parameter.settable, settable, "{key}");
    }

    let configured = from_file(json!({
        "scrub_rows_per_second": 1_000,
        "scrub_chunk_rows": 512,
        "scrub_pass_interval_ms": 3_600_000
    }));
    configured
        .check(&context())
        .expect("in-range values pass the check");
    let section = configured.ledger_observer().expect("the section in effect");
    assert_eq!(
        (
            section.scrub_rows_per_second,
            section.scrub_chunk_rows,
            section.scrub_pass_interval_ms
        ),
        (1_000, 512, 3_600_000)
    );

    let stamp = InstructionStamp {
        set_unix_ms: 1,
        set_in_owner_epoch: "epoch".to_owned(),
        request_id: "request".to_owned(),
        channel: None,
    };
    let change = |key: &str, value: Value| ConfigSettingChange {
        key: key.to_owned(),
        value: Some(value),
    };
    let applied = configured
        .apply(
            &[change(SCRUB_ROWS_PER_SECOND, json!(250))],
            &stamp,
            &context(),
        )
        .expect("the rate is settable");
    assert_eq!(
        applied
            .config
            .ledger_observer()
            .expect("the section in effect")
            .scrub_rows_per_second,
        250
    );
    let refused = configured
        .apply(
            &[change(SCRUB_ROWS_PER_SECOND, json!(100_001))],
            &stamp,
            &context(),
        )
        .expect_err("a rate out of range");
    assert_eq!(refused.failure_code(), ConfigCode::ConfigValueInvalid);
    assert_eq!(refused.problem(), Some(ConfigValueProblem::OutOfRange));
    for (key, value) in [
        (SCRUB_CHUNK_ROWS, json!(128)),
        (SCRUB_PASS_INTERVAL_MS, json!(600_000)),
    ] {
        let refused = configured
            .apply(&[change(key, value)], &stamp, &context())
            .expect_err("the key is read when the ledger opens");
        assert_eq!(
            refused.failure_code(),
            ConfigCode::ConfigKeyNotSettable,
            "{key}"
        );
    }
    assert_eq!(configured.ledger_observer(), Ok(section));

    for (section, config_key) in [
        (json!({"scrub_rows_per_second": 0}), SCRUB_ROWS_PER_SECOND),
        (
            json!({"scrub_rows_per_second": 100_001}),
            SCRUB_ROWS_PER_SECOND,
        ),
        (json!({"scrub_chunk_rows": 0}), SCRUB_CHUNK_ROWS),
        (json!({"scrub_chunk_rows": 4_097}), SCRUB_CHUNK_ROWS),
        (
            json!({"scrub_pass_interval_ms": 59_999}),
            SCRUB_PASS_INTERVAL_MS,
        ),
        (
            json!({"scrub_pass_interval_ms": 86_400_001}),
            SCRUB_PASS_INTERVAL_MS,
        ),
    ] {
        let case = section.to_string();
        let refused = render(section).expect_err(&case);
        assert_eq!(
            refused.failure_code(),
            ConfigCode::ConfigValueInvalid,
            "{case}"
        );
        assert_eq!(refused.config_key(), config_key, "{case}");
        assert_eq!(
            refused.problem(),
            Some(ConfigValueProblem::OutOfRange),
            "{case}"
        );
    }
}

// Workflow #285 R4 (`actingd-config` revision 87): where the Runtime says which ledger records it read
// has no default and then no row; an absolute path is taken as it is, and a relative one or no text is
// refused; it is read before the ledger opens, so an instruction never sets it.
#[test]
fn r4_the_start_read_log_has_no_default_and_takes_an_absolute_path_alone() {
    let without = from_file(json!({}));
    let section = without.ledger_observer().expect("the section in effect");
    assert_eq!(section.start_read_log_path, None);
    assert!(
        render(json!({}))
            .expect("the defaults resolve")
            .iter()
            .all(|parameter| parameter.key != START_READ_LOG_PATH)
    );

    let path = std::env::temp_dir().join("start-reads.bits");
    let with = from_file(json!({ "start_read_log_path": path }));
    with.check(&context()).expect("an absolute path");
    let section = with.ledger_observer().expect("the section in effect");
    assert_eq!(section.start_read_log_path, Some(path));
    for configured in [&without, &with] {
        let refused = configured
            .apply(
                &[ConfigSettingChange {
                    key: START_READ_LOG_PATH.to_owned(),
                    value: Some(json!(std::env::temp_dir())),
                }],
                &InstructionStamp {
                    set_unix_ms: 1,
                    set_in_owner_epoch: "epoch".to_owned(),
                    request_id: "request".to_owned(),
                    channel: None,
                },
                &context(),
            )
            .expect_err("the key is read before the ledger opens");
        assert_eq!(refused.failure_code(), ConfigCode::ConfigKeyNotSettable);
    }

    let refused = from_file(json!({ "start_read_log_path": "start-reads.bits" }))
        .check(&context())
        .expect_err("a relative path");
    assert_eq!(refused.failure_code(), ConfigCode::ConfigValueInvalid);
    assert_eq!(refused.config_key(), START_READ_LOG_PATH);
    assert_eq!(refused.problem(), Some(ConfigValueProblem::SectionCheck));
    let refused = render(json!({ "start_read_log_path": 1 })).expect_err("no text");
    assert_eq!(refused.problem(), Some(ConfigValueProblem::WrongType));
}

// Since 0.12.193 (`actingd-config` revision 69; the production stop of 2026-12-27): the interval of
// the scrub's whole-file check, the write-ahead log's background copy, its limit and how long it may
// stay over it are read from the defaults file and from explicit values, are read when the ledger
// opens (an instruction is refused), and are refused outside their ranges.
#[test]
fn wal_c1_the_log_keys_default_take_explicit_values_and_refuse_out_of_range_values() {
    let values = |section: &crate::LedgerObserverConfig| {
        [
            section.scrub_whole_file_check_interval_ms,
            section.wal_checkpoint_interval_ms,
            section.wal_limit_bytes,
            section.wal_over_limit_ms,
        ]
    };
    let defaulted = from_file(json!({}));
    defaulted
        .check(&context())
        .expect("the defaults pass the check");
    let section = defaulted.ledger_observer().expect("the section in effect");
    assert_eq!(
        values(&section),
        [86_400_000, 1_000, 1_073_741_824, 300_000]
    );
    let parameters = render(json!({})).expect("the defaults resolve");
    for (key, value) in [
        (
            SCRUB_WHOLE_FILE_CHECK_INTERVAL_MS,
            FactScalar::DurationMs(86_400_000),
        ),
        (WAL_CHECKPOINT_INTERVAL_MS, FactScalar::DurationMs(1_000)),
        (WAL_LIMIT_BYTES, FactScalar::Integer(1_073_741_824)),
        (WAL_OVER_LIMIT_MS, FactScalar::DurationMs(300_000)),
    ] {
        let parameter = parameters
            .iter()
            .find(|parameter| parameter.key == key)
            .unwrap_or_else(|| panic!("no parameter {key}"));
        assert_eq!(parameter.value, value, "{key}");
        assert_eq!(parameter.source, ConfigParameterSource::Default, "{key}");
        assert!(!parameter.settable, "{key}");
    }

    let configured = from_file(json!({
        "scrub_whole_file_check_interval_ms": 3_600_000,
        "wal_checkpoint_interval_ms": 100,
        "wal_limit_bytes": 16_777_216,
        "wal_over_limit_ms": 1_000
    }));
    configured
        .check(&context())
        .expect("the least values pass the check");
    let section = configured.ledger_observer().expect("the section in effect");
    assert_eq!(values(&section), [3_600_000, 100, 16_777_216, 1_000]);
    let refused = configured
        .apply(
            &[ConfigSettingChange {
                key: WAL_LIMIT_BYTES.to_owned(),
                value: Some(json!(33_554_432)),
            }],
            &InstructionStamp {
                set_unix_ms: 1,
                set_in_owner_epoch: "epoch".to_owned(),
                request_id: "request".to_owned(),
                channel: None,
            },
            &context(),
        )
        .expect_err("the key is read when the ledger opens");
    assert_eq!(refused.failure_code(), ConfigCode::ConfigKeyNotSettable);

    for (key, member, least, most) in [
        (
            SCRUB_WHOLE_FILE_CHECK_INTERVAL_MS,
            "scrub_whole_file_check_interval_ms",
            3_600_000_u64,
            2_592_000_000_u64,
        ),
        (
            WAL_CHECKPOINT_INTERVAL_MS,
            "wal_checkpoint_interval_ms",
            100,
            60_000,
        ),
        (
            WAL_LIMIT_BYTES,
            "wal_limit_bytes",
            16_777_216,
            17_179_869_184,
        ),
        (WAL_OVER_LIMIT_MS, "wal_over_limit_ms", 1_000, 86_400_000),
    ] {
        render(json!({ (member): most })).expect("the greatest value");
        for value in [least - 1, most + 1] {
            let refused = render(json!({ (member): value })).expect_err(key);
            assert_eq!(
                refused.failure_code(),
                ConfigCode::ConfigValueInvalid,
                "{key} {value}"
            );
            assert_eq!(refused.config_key(), key, "{key} {value}");
            assert_eq!(
                refused.problem(),
                Some(ConfigValueProblem::OutOfRange),
                "{key} {value}"
            );
        }
    }
}

// Since 0.12.200 (`actingd-config` revision 78): the write-ahead log's limit while the scrub's
// whole-file check reads a table is read from the defaults file and from explicit values, is read when
// the ledger opens (an instruction is refused), and is refused outside its range and below the log's
// ordinary limit.
#[test]
fn scrub_c2_the_checks_own_log_limit_defaults_and_is_refused_out_of_range_and_below_the_ordinary_one()
 {
    const KEY: &str = SCRUB_WHOLE_FILE_CHECK_WAL_LIMIT_BYTES;
    let defaulted = from_file(json!({}));
    defaulted
        .check(&context())
        .expect("the defaults pass the check");
    let section = defaulted.ledger_observer().expect("the section in effect");
    assert_eq!(
        section.scrub_whole_file_check_wal_limit_bytes,
        17_179_869_184
    );
    let parameters = render(json!({})).expect("the defaults resolve");
    let parameter = parameters
        .iter()
        .find(|parameter| parameter.key == KEY)
        .expect("the key's parameter");
    assert_eq!(parameter.value, FactScalar::Integer(17_179_869_184));
    assert_eq!(parameter.source, ConfigParameterSource::Default);
    assert!(!parameter.settable);
    let refused = defaulted
        .apply(
            &[ConfigSettingChange {
                key: KEY.to_owned(),
                value: Some(json!(34_359_738_368_u64)),
            }],
            &InstructionStamp {
                set_unix_ms: 1,
                set_in_owner_epoch: "epoch".to_owned(),
                request_id: "request".to_owned(),
                channel: None,
            },
            &context(),
        )
        .expect_err("the key is read when the ledger opens");
    assert_eq!(refused.failure_code(), ConfigCode::ConfigKeyNotSettable);

    // As low as the ordinary limit, both at their least value, and as high as it goes.
    for (limit, ordinary) in [
        (16_777_216_u64, 16_777_216_u64),
        (68_719_476_736, 1_073_741_824),
    ] {
        let configured = from_file(json!({
            "wal_limit_bytes": ordinary,
            "scrub_whole_file_check_wal_limit_bytes": limit
        }));
        configured.check(&context()).expect("a value in its range");
        let section = configured.ledger_observer().expect("the section in effect");
        assert_eq!(section.scrub_whole_file_check_wal_limit_bytes, limit);
    }
    for value in [16_777_215_u64, 68_719_476_737] {
        let refused = render(json!({ "scrub_whole_file_check_wal_limit_bytes": value }))
            .expect_err("a value out of range");
        assert_eq!(refused.failure_code(), ConfigCode::ConfigValueInvalid);
        assert_eq!(refused.config_key(), KEY);
        assert_eq!(refused.problem(), Some(ConfigValueProblem::OutOfRange));
    }
    // Below the ordinary limit, here its default of 1 GiB.
    let refused = from_file(json!({ "scrub_whole_file_check_wal_limit_bytes": 1_073_741_823 }))
        .check(&context())
        .expect_err("a value below the ordinary limit");
    assert_eq!(refused.failure_code(), ConfigCode::ConfigValueInvalid);
    assert_eq!(refused.config_key(), KEY);
    assert_eq!(refused.problem(), Some(ConfigValueProblem::SectionCheck));
}

// Since 0.12.205 (`actingd-config` revision 80): the least time between two writes of the Runtime's
// whole fact store. A section that does not name it, as every file before it is written, is accepted
// and reads ten minutes from the defaults file; an explicit value is taken, its least and its
// greatest included; it is settable, an instruction out of its range is refused and leaves the value
// in effect; a value outside its range in the file is refused.
#[test]
fn fact_snapshot_c1_the_interval_is_ten_minutes_unless_set_and_is_refused_out_of_range() {
    const KEY: &str = FACT_SNAPSHOT_INTERVAL_MS;
    const MEMBER: &str = "fact_snapshot_interval_ms";
    let interval = |config: &EffectiveConfig| {
        config
            .ledger_observer()
            .expect("the section in effect")
            .fact_snapshot_interval_ms
    };
    // An earlier file: the section without the member.
    let earlier = json!({"scrub_overdue_days": 7});
    serde_json::from_value::<LedgerObserverFile>(earlier.clone())
        .expect("a section that does not name the key");
    for section in [json!({}), earlier] {
        let parameter = render(section.clone())
            .expect("the defaults resolve")
            .into_iter()
            .find(|parameter| parameter.key == KEY)
            .expect("the key's parameter");
        assert_eq!(parameter.value, FactScalar::DurationMs(600_000));
        assert_eq!(parameter.source, ConfigParameterSource::Default);
        assert!(parameter.settable);
        let defaulted = from_file(section);
        defaulted
            .check(&context())
            .expect("the default passes the check");
        assert_eq!(interval(&defaulted), 600_000);
    }
    // A host started without a manifest reads the same value from the defaults file.
    assert_eq!(interval(&EffectiveConfig::default()), 600_000);

    serde_json::from_value::<LedgerObserverFile>(json!({ (MEMBER): 120_000 }))
        .expect("a section that names the key");
    for value in [60_000_u64, 120_000, 3_600_000] {
        let configured = from_file(json!({ (MEMBER): value }));
        configured.check(&context()).expect("a value in its range");
        assert_eq!(interval(&configured), value);
    }
    for value in [0_u64, 59_999, 3_600_001] {
        let refused = render(json!({ (MEMBER): value })).expect_err("a value out of range");
        assert_eq!(
            refused.failure_code(),
            ConfigCode::ConfigValueInvalid,
            "{value}"
        );
        assert_eq!(refused.config_key(), KEY, "{value}");
        assert_eq!(
            refused.problem(),
            Some(ConfigValueProblem::OutOfRange),
            "{value}"
        );
    }

    let stamp = InstructionStamp {
        set_unix_ms: 1,
        set_in_owner_epoch: "epoch".to_owned(),
        request_id: "request".to_owned(),
        channel: None,
    };
    let change = |value: u64| ConfigSettingChange {
        key: KEY.to_owned(),
        value: Some(json!(value)),
    };
    let running = from_file(json!({ (MEMBER): 120_000 }));
    let applied = running
        .apply(&[change(1_800_000)], &stamp, &context())
        .expect("the interval is settable");
    assert_eq!(interval(&applied.config), 1_800_000);
    for value in [59_999, 3_600_001] {
        let refused = running
            .apply(&[change(value)], &stamp, &context())
            .expect_err("an instruction out of range");
        assert_eq!(
            refused.failure_code(),
            ConfigCode::ConfigValueInvalid,
            "{value}"
        );
        assert_eq!(
            refused.problem(),
            Some(ConfigValueProblem::OutOfRange),
            "{value}"
        );
    }
    assert_eq!(interval(&running), 120_000);
}

// Since 0.12.205 (`actingd-config` revision 81): what the scrub's check of a table may use, whether it
// estimates before each, and after how many deferrals in a row it warns, are read from the defaults
// file, where the first six are what was fixed before, and from explicit values, are read when the
// ledger opens (an instruction is refused), and are refused outside their ranges, and so are a greatest
// yield line below the least and a window too short to measure in.
#[test]
fn scrub_c3_the_table_check_keys_default_to_the_fixed_values_and_refuse_out_of_range_values() {
    // (key, member, default, least, greatest), in the order of `values`.
    let keys: [(&str, &str, u64, u64, u64); 7] = [
        (
            SCRUB_TABLE_CHECK_BYTES_PER_SECOND,
            "scrub_table_check_bytes_per_second",
            32 * 1_048_576,
            1_048_576,
            1_073_741_824,
        ),
        (
            SCRUB_TABLE_CHECK_BURST_BYTES,
            "scrub_table_check_burst_bytes",
            4 * 1_048_576,
            65_536,
            268_435_456,
        ),
        (
            SCRUB_TABLE_CHECK_MEMORY_YIELD_MILLI,
            "scrub_table_check_memory_yield_milli",
            125,
            10,
            500,
        ),
        (
            SCRUB_TABLE_CHECK_MEMORY_YIELD_MIN_BYTES,
            "scrub_table_check_memory_yield_min_bytes",
            512 * 1_048_576,
            67_108_864,
            68_719_476_736,
        ),
        (
            SCRUB_TABLE_CHECK_MEMORY_YIELD_MAX_BYTES,
            "scrub_table_check_memory_yield_max_bytes",
            8_192 * 1_048_576,
            67_108_864,
            68_719_476_736,
        ),
        (
            SCRUB_TABLE_CHECK_MEMORY_RESUME_MILLI,
            "scrub_table_check_memory_resume_milli",
            1_250,
            1_000,
            2_000,
        ),
        (
            SCRUB_TABLE_CHECK_DEFERRALS_WARN,
            "scrub_table_check_deferrals_warn",
            3,
            2,
            100,
        ),
    ];
    let values = |config: &EffectiveConfig| {
        let section = config.ledger_observer().expect("the section in effect");
        [
            section.scrub_table_check_bytes_per_second,
            section.scrub_table_check_burst_bytes,
            section.scrub_table_check_memory_yield_milli,
            section.scrub_table_check_memory_yield_min_bytes,
            section.scrub_table_check_memory_yield_max_bytes,
            section.scrub_table_check_memory_resume_milli,
            section.scrub_table_check_deferrals_warn,
        ]
    };
    let window = |config: &EffectiveConfig| {
        config
            .ledger_observer()
            .expect("the section in effect")
            .scrub_table_check_estimate_window_ms
    };
    let defaulted = from_file(json!({}));
    defaulted
        .check(&context())
        .expect("the defaults pass the check");
    assert_eq!(
        values(&defaulted),
        keys.map(|(_, _, default, _, _)| default)
    );
    assert_eq!(window(&defaulted), 0, "no estimate");
    let parameters = render(json!({})).expect("the defaults resolve");
    for (key, ..) in keys {
        let parameter = parameters
            .iter()
            .find(|parameter| parameter.key == key)
            .unwrap_or_else(|| panic!("no parameter {key}"));
        assert_eq!(parameter.source, ConfigParameterSource::Default, "{key}");
        assert!(!parameter.settable, "{key}");
    }

    // The least and the greatest of every range together, and nothing beyond them.
    for greatest in [false, true] {
        let mut section = json!({ "scrub_table_check_estimate_window_ms": 60_000 });
        for (_, member, _, least, most) in keys {
            section[member] = json!(if greatest { most } else { least });
        }
        let configured = from_file(section);
        configured
            .check(&context())
            .expect("values at the ends of their ranges");
        let expected = keys.map(|(_, _, _, least, most)| if greatest { most } else { least });
        assert_eq!(values(&configured), expected);
        assert_eq!(window(&configured), 60_000);
    }
    for (key, member, _, least, most) in keys {
        for value in [least - 1, most + 1] {
            let refused = render(json!({ (member): value })).expect_err(key);
            assert_eq!(
                refused.failure_code(),
                ConfigCode::ConfigValueInvalid,
                "{key} {value}"
            );
            assert_eq!(refused.config_key(), key, "{key} {value}");
            assert_eq!(
                refused.problem(),
                Some(ConfigValueProblem::OutOfRange),
                "{key} {value}"
            );
        }
    }

    // A window is a minute at least and a day at most; a greatest line is not below the least, here
    // its default of 512 MiB.
    let refused = render(json!({ "scrub_table_check_estimate_window_ms": 86_400_001 }))
        .expect_err("more than a day");
    assert_eq!(refused.config_key(), SCRUB_TABLE_CHECK_ESTIMATE_WINDOW_MS);
    assert_eq!(refused.problem(), Some(ConfigValueProblem::OutOfRange));
    for (section, key) in [
        (
            json!({ "scrub_table_check_estimate_window_ms": 1 }),
            SCRUB_TABLE_CHECK_ESTIMATE_WINDOW_MS,
        ),
        (
            json!({ "scrub_table_check_estimate_window_ms": 59_999 }),
            SCRUB_TABLE_CHECK_ESTIMATE_WINDOW_MS,
        ),
        (
            json!({ "scrub_table_check_memory_yield_max_bytes": 536_870_911 }),
            SCRUB_TABLE_CHECK_MEMORY_YIELD_MAX_BYTES,
        ),
    ] {
        let refused = from_file(section)
            .check(&context())
            .expect_err("a rule of the section");
        assert_eq!(refused.failure_code(), ConfigCode::ConfigValueInvalid);
        assert_eq!(refused.config_key(), key);
        assert_eq!(refused.problem(), Some(ConfigValueProblem::SectionCheck));
    }

    let stamp = InstructionStamp {
        set_unix_ms: 1,
        set_in_owner_epoch: "epoch".to_owned(),
        request_id: "request".to_owned(),
        channel: None,
    };
    for (key, value) in [
        (SCRUB_TABLE_CHECK_BYTES_PER_SECOND, json!(67_108_864)),
        (SCRUB_TABLE_CHECK_ESTIMATE_WINDOW_MS, json!(3_600_000)),
        (SCRUB_TABLE_CHECK_DEFERRALS_WARN, json!(5)),
    ] {
        let change = ConfigSettingChange {
            key: key.to_owned(),
            value: Some(value),
        };
        let refused = defaulted
            .apply(&[change], &stamp, &context())
            .expect_err("the key is read when the ledger opens");
        assert_eq!(
            refused.failure_code(),
            ConfigCode::ConfigKeyNotSettable,
            "{key}"
        );
    }
}

// Since 0.12.196 (`actingd-config` revision 73): how often the scrub records its progress and after
// how many days a missing round is said are read from the defaults file and from explicit values, are
// read when the ledger opens (an instruction is refused), and are refused outside their ranges.
#[test]
fn scrub_c1_the_progress_keys_default_take_explicit_values_and_refuse_out_of_range_values() {
    let values = |section: &crate::LedgerObserverConfig| {
        (
            section.scrub_progress_interval_ms,
            section.scrub_overdue_days,
        )
    };
    let defaulted = from_file(json!({}));
    defaulted
        .check(&context())
        .expect("the defaults pass the check");
    let section = defaulted.ledger_observer().expect("the section in effect");
    assert_eq!(values(&section), (600_000, 7));
    let parameters = render(json!({})).expect("the defaults resolve");
    for (key, value) in [
        (SCRUB_PROGRESS_INTERVAL_MS, FactScalar::DurationMs(600_000)),
        (SCRUB_OVERDUE_DAYS, FactScalar::Integer(7)),
    ] {
        let parameter = parameters
            .iter()
            .find(|parameter| parameter.key == key)
            .unwrap_or_else(|| panic!("no parameter {key}"));
        assert_eq!(parameter.value, value, "{key}");
        assert_eq!(parameter.source, ConfigParameterSource::Default, "{key}");
        assert!(!parameter.settable, "{key}");
    }

    let configured = from_file(json!({
        "scrub_progress_interval_ms": 60_000,
        "scrub_overdue_days": 1
    }));
    configured
        .check(&context())
        .expect("the least values pass the check");
    let section = configured.ledger_observer().expect("the section in effect");
    assert_eq!(values(&section), (60_000, 1));
    let refused = configured
        .apply(
            &[ConfigSettingChange {
                key: SCRUB_OVERDUE_DAYS.to_owned(),
                value: Some(json!(14)),
            }],
            &InstructionStamp {
                set_unix_ms: 1,
                set_in_owner_epoch: "epoch".to_owned(),
                request_id: "request".to_owned(),
                channel: None,
            },
            &context(),
        )
        .expect_err("the key is read when the ledger opens");
    assert_eq!(refused.failure_code(), ConfigCode::ConfigKeyNotSettable);

    for (key, member, least, most) in [
        (
            SCRUB_PROGRESS_INTERVAL_MS,
            "scrub_progress_interval_ms",
            60_000_u64,
            86_400_000_u64,
        ),
        (SCRUB_OVERDUE_DAYS, "scrub_overdue_days", 1, 365),
    ] {
        render(json!({ (member): most })).expect("the greatest value");
        for value in [least - 1, most + 1] {
            let refused = render(json!({ (member): value })).expect_err(key);
            assert_eq!(
                refused.failure_code(),
                ConfigCode::ConfigValueInvalid,
                "{key} {value}"
            );
            assert_eq!(refused.config_key(), key, "{key} {value}");
            assert_eq!(
                refused.problem(),
                Some(ConfigValueProblem::OutOfRange),
                "{key} {value}"
            );
        }
    }
}

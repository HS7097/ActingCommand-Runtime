// SPDX-License-Identifier: AGPL-3.0-only

//! Rust mainline contract definitions for ActingCommand runtime boundaries.
//!
//! These models define the Rust-side API vocabulary. They are skeleton
//! contracts for protocol, device, and engine boundaries, not game logic.

#![forbid(unsafe_code)]
#![allow(clippy::result_large_err)]

// Since 0.12.195 (`contracts/runtime-config.md`, "The `adb_gate` section"): the one start of an adb
// program, its environment made here; not re-exported at the root.
pub mod adb_child;
// Since 0.12.198 (`contracts/linear-steps.md`, "External steps", "The adb gate"): what the program of an
// external step may ask of adb, the one table of the adb guard and the adb gate; not re-exported at the
// root.
pub mod adb_lent;
// Since 0.12.195 (`contracts/runtime-config.md`, "The adb gate"): what a request to the adb server
// is, the one classification of the adb guard and the adb gate; not re-exported at the root.
pub mod adb_request;
pub mod agent;
// Workflow #479 APP-SYS (since 0.12.116): a game root's applications table, a server's application
// per device system.
pub mod applications;
pub mod backend_open;
pub mod candidate_projection;
pub mod capture_geometry;
// Workflow #357 DB-1: canonical JSON, moved here from selection-policy (M-357a v1.1 §2.2).
pub mod canonical;
pub mod codes;
pub mod device_binding;
pub mod emulator;
pub mod event;
// Since 0.12.194 (`contracts/linear-steps.md`, "The adb guard"): what the host and the adb guard of
// an external step share; not re-exported at the root.
pub mod external_adb;
// Workflow #501 P1: the line protocol between the Runtime and an external runner
// (`contracts/external-proxy.md`, interface `external-proxy`); not re-exported at the root.
pub mod external_proxy;
// Workflow #501 L-1 (ledger revision 14): the ledger's shapes of an external step, its runner's tag
// and its program's result.
pub mod external_runner;
pub mod fact;
pub mod game_engine;
pub mod installation;
pub mod interaction;
pub mod lab;
// Workflow #383 AO-2: the capture interface, the flush barrier and the tier read.
pub mod ledger_capture;
// Workflow #285 (since 0.12.206): what a person marked to be left where it is, its row of the fact
// `host.ledger_holds` and what it covers.
pub mod ledger_hold;
pub mod monitor;
pub mod outcome;
pub mod package;
// Workflow #463 V1 (since 0.12.61): a package's declared variables, `control.json` `variables`.
pub mod package_variables;
pub mod page_projection;
pub mod performance;
pub mod ppocr_diagnostic;
pub mod primitive;
// Workflow #501 S4 fix round 1: the one lock of a process under which it starts a child process;
// not re-exported at the root.
pub mod process_start;
pub mod project;
pub mod proposal;
pub mod resource_declaration;
// Workflow #477 CV-1 (since 0.12.79): a V2 task's resource effect, the one definition the policy
// crate's compiler and a version 2 `pack-catalog.json` share; not re-exported at the root.
pub mod resource_effect;
pub mod resource_targets;
// Workflow #285 (since 0.12.205): what each event type's records are to the ledger's retention
// profiles; not re-exported at the root.
pub mod retention_class;
// #422 P32 B-1 (since 0.12.27): a contained run's status folded by one commutative accumulator.
pub mod run_summary;
pub mod runtime;
pub mod runtime_fact;
pub mod runtime_observation;
pub mod standard_pack;
// Workflow #477 PC-1 (since 0.12.68): a game root's package declaration `pack-catalog.json`, which
// replaced Workflow #429 R-11's `ui.json`.
pub mod standard_pack_catalog;
// Workflow #392 DA-4: a game root's display declaration `display-layout.json` (model 392 §4.1).
pub mod standard_pack_display;
// Workflow #522 C2a (since 0.12.183): what a game root's first-run calibration of a wide display
// measures against, `display-calibration.json`.
pub mod standard_pack_display_calibration;
// Workflow #455 RR1 (since 0.12.92): a game root's table of the game's rules for raising,
// `goal-tables.json`, which a `records` entry of `goals.json` names.
pub mod standard_pack_goal_tables;
// Workflow #455 G-R1 (since 0.12.60): a game root's goal declaration `goals.json`.
pub mod standard_pack_goals;
// Workflow #407 LOAD-1 (since 0.12.37): a game's `loading.json` and a pack's loading copy.
pub mod standard_pack_loading;
// Workflow #444 NOTICES-1 (since 0.12.58): the rules of a bundle's notices directory `notices/`.
pub mod standard_pack_notices;
// Realtime S1 (since 0.12.181): a game root's declaration of its realtime battles, `realtime.json`.
pub mod standard_pack_realtime;
// ROUT-L RL-1a: a game root's `schedule.json`, the schedule rules of the standard package.
pub mod standard_pack_schedule;
// Workflow #357 DB-1: the shared tables of a standard-pack game root (M-357a v1.1 §2).
pub mod standard_pack_table;
// The owner's direction of 12-25 (since 0.12.185): what a run on its way to the home page may do on
// a screen no page is recognised on, the member `unknown_screen` of a game root's `interrupts.json`.
pub mod standard_pack_unknown_screen;
pub mod state;
// STORE-FG-1 (since 0.12.29): a package's `control.json` `store_update` declaration.
pub mod store_update;
// Workflow #392 DA-5a: the ordered task schema of a `task.json`.
pub mod task_schema;
pub mod taskflow;
// #479 TPL-ALLOW (since 0.12.116): an instance's template score allowance and its one rule.
pub mod template_allowance;
// Workflow #392 RM-1 (since 0.12.141): the evidence of a match found by a template's second
// comparison on a resampled frame, both sides smoothed.
pub mod template_smoothing;
// Workflow #392 DA-V (since 0.12.138): an instance's template variants, their names and places.
pub mod template_variants;
pub mod types;

pub use agent::*;
pub use applications::*;
pub use backend_open::*;
pub use candidate_projection::*;
pub use capture_geometry::*;
pub use device_binding::*;
pub use emulator::*;
pub use event::*;
pub use external_runner::{
    ExternalDeviceAccess, ExternalHandshake, ExternalHashCheck, ExternalProbeLevel,
    ExternalProbeSummary, ExternalProxyCounts, ExternalRunnerTag, ExternalStepOutput,
    ExternalStepResult, MAX_EXTERNAL_ADAPTER_TEXT_BYTES, MAX_EXTERNAL_ENGINE_VERSION_BYTES,
    MAX_EXTERNAL_RUNNER_ID_BYTES, external_runner_id_valid,
};
pub use fact::*;
pub use game_engine::*;
pub use installation::*;
pub use interaction::*;
pub use lab::*;
pub use ledger_capture::*;
pub use ledger_hold::*;
pub use monitor::*;
pub use package::*;
pub use package_variables::*;
pub use performance::*;
pub use ppocr_diagnostic::*;
pub use primitive::*;
pub use project::*;
pub use proposal::*;
pub use resource_targets::*;
pub use run_summary::*;
pub use runtime::*;
pub use runtime_fact::*;
pub use runtime_observation::*;
pub use standard_pack::*;
pub use standard_pack_catalog::*;
pub use standard_pack_display::*;
pub use standard_pack_display_calibration::*;
pub use standard_pack_goal_tables::*;
pub use standard_pack_goals::*;
pub use standard_pack_loading::*;
pub use standard_pack_notices::*;
pub use standard_pack_realtime::*;
pub use standard_pack_schedule::*;
pub use standard_pack_table::*;
pub use standard_pack_unknown_screen::*;
pub use state::*;
pub use store_update::*;
pub use task_schema::TaskSchema;
pub use taskflow::*;
pub use template_allowance::{TemplateAllowance, TemplateAllowanceEvidence, TemplateReach};
pub use template_smoothing::TemplateSmoothingEvidence;
pub use template_variants::{
    MAX_INSTANCE_TEMPLATE_VARIANTS, MAX_TEMPLATE_VARIANT_NAME_BYTES, TEMPLATE_VARIANTS_DIRECTORY,
    template_variant_name, template_variant_path,
};
pub use types::{
    AcquisitionCapture, ContractResult, DurationMillis, ENGINE_DELEGATED, ENGINE_NATIVE,
    EngineKind, GameKey, LogEvent, Metadata, ProfileId, ProfileSummary, RUNTIME_DEGRADED,
    RUNTIME_FATAL, RUNTIME_RUNNING, RUNTIME_STARTING, RUNTIME_STOPPED, RUNTIME_STOPPING,
    RUNTIME_UNKNOWN, Resolution, Resource, ResourceHistoryPoint, ResourceKey, RuntimeCapability,
    RuntimeContext, RuntimeState, RuntimeStatus, SEVERITY_DEGRADED, SEVERITY_ERROR, SEVERITY_FATAL,
    SEVERITY_INFO, SEVERITY_WARNING, SchedulerSummary, ServerKey, Severity, TaskRunId, Timestamp,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsigned_integer_comma_grouping_is_explicit_and_canonical() {
        use serde_json::json;

        let source = json!({"type":"unsigned_integer","min":0,"max":u64::MAX});
        let declared: OcrFieldType = serde_json::from_value(source.clone()).unwrap();
        assert_eq!(serde_json::to_value(&declared).unwrap(), source);
        let OcrFieldType::UnsignedInteger { min, max, format } = declared else {
            panic!("unsigned integer declaration expected");
        };
        assert_eq!(format, OcrUnsignedIntegerFormat::AsciiDecimal);
        for (text, expected) in [("0", 0), ("00017", 17), ("18446744073709551615", u64::MAX)] {
            assert_eq!(format.parse(text, min, max), Ok(expected), "{text}");
        }
        for text in ["1,234", "1/2", "+1", "-1", "1.0", "１", " 1"] {
            assert_eq!(
                format.parse(text, min, max),
                Err(OcrFieldReason::InvalidInteger),
                "{text}"
            );
        }
        assert_eq!(format.parse("", min, max), Err(OcrFieldReason::Empty));
        assert_eq!(
            format.parse("18446744073709551616", min, max),
            Err(OcrFieldReason::Overflow)
        );

        let grouped_source = json!({
            "type":"unsigned_integer","min":0,"max":u64::MAX,"format":"comma_grouped"
        });
        let grouped: OcrFieldType = serde_json::from_value(grouped_source.clone()).unwrap();
        assert_eq!(serde_json::to_value(&grouped).unwrap(), grouped_source);
        let OcrFieldType::UnsignedInteger { format, .. } = grouped else {
            panic!("unsigned integer declaration expected");
        };
        for (text, expected) in [
            ("0", 0),
            ("17", 17),
            ("999", 999),
            ("1,000", 1000),
            ("1,234,567", 1_234_567),
            ("18,446,744,073,709,551,615", u64::MAX),
        ] {
            assert_eq!(format.parse(text, 0, u64::MAX), Ok(expected), "{text}");
        }
        for text in [
            "1000",
            "1,00",
            "12,34,567",
            "1,,000",
            ",123",
            "123,",
            "0,123",
            "01,234",
            "00",
            "1.234",
            "1 234",
            "+1,234",
            "１,234",
            "1,234x",
        ] {
            assert_eq!(
                format.parse(text, 0, u64::MAX),
                Err(OcrFieldReason::InvalidInteger),
                "{text}"
            );
        }
        assert_eq!(format.parse("", 0, u64::MAX), Err(OcrFieldReason::Empty));
        assert_eq!(
            format.parse("18,446,744,073,709,551,616", 0, u64::MAX),
            Err(OcrFieldReason::Overflow)
        );
        assert_eq!(format.parse("1,234", 1234, 1234), Ok(1234));
        assert_eq!(
            format.parse("1,234", 1235, 2000),
            Err(OcrFieldReason::OutOfRange)
        );
        assert_eq!(
            format.parse("1,234", 0, 1233),
            Err(OcrFieldReason::OutOfRange)
        );
        let mut unknown = grouped_source;
        unknown["format"] = json!("automatic");
        assert!(serde_json::from_value::<OcrFieldType>(unknown).is_err());
    }

    #[test]
    fn unsigned_integer_current_capacity_validates_both_complete_parts() {
        use serde_json::json;

        let source = json!({
            "type":"unsigned_integer","min":0,"max":u64::MAX,"format":"current_capacity"
        });
        let declared: OcrFieldType = serde_json::from_value(source.clone()).unwrap();
        assert_eq!(serde_json::to_value(&declared).unwrap(), source);
        let OcrFieldType::UnsignedInteger { format, .. } = declared else {
            panic!("unsigned integer declaration expected");
        };
        for (text, expected) in [
            ("17/20", 17),
            ("30/20", 30),
            ("0/0", 0),
            ("0007/0009", 7),
            ("18446744073709551615/0", u64::MAX),
            ("0/18446744073709551615", 0),
        ] {
            assert_eq!(format.parse(text, 0, u64::MAX), Ok(expected), "{text}");
            assert_eq!(
                OcrUnsignedIntegerFormat::AsciiDecimal.parse(text, 0, u64::MAX),
                Err(OcrFieldReason::InvalidInteger)
            );
        }
        for text in [
            "17",
            "/20",
            "17/",
            "17/20/1",
            "17 /20",
            "17/ 20",
            "+17/20",
            "17/-20",
            "17/20x",
            "17/2,000",
            "1,000/2000",
            "17/20.0",
            "17/２０",
        ] {
            assert_eq!(
                format.parse(text, 0, u64::MAX),
                Err(OcrFieldReason::InvalidInteger),
                "{text}"
            );
        }
        assert_eq!(format.parse("", 0, u64::MAX), Err(OcrFieldReason::Empty));
        for text in ["18446744073709551616/1", "1/18446744073709551616"] {
            assert_eq!(
                format.parse(text, 0, u64::MAX),
                Err(OcrFieldReason::Overflow),
                "{text}"
            );
        }
        assert_eq!(format.parse("17/999", 17, 17), Ok(17));
        assert_eq!(
            format.parse("17/20", 18, 30),
            Err(OcrFieldReason::OutOfRange)
        );
        assert_eq!(
            format.parse("17/20", 0, 16),
            Err(OcrFieldReason::OutOfRange)
        );
        let raw = " 17/20 ";
        assert_eq!(format.parse(raw.trim(), 0, u64::MAX), Ok(17));
        assert_eq!(raw, " 17/20 ");
    }

    #[test]
    fn unsigned_integer_times_prefixed_accepts_one_optional_multiplier_prefix() {
        use serde_json::json;

        let source = json!({
            "type":"unsigned_integer","min":0,"max":9999,"format":"times_prefixed"
        });
        let declared: OcrFieldType = serde_json::from_value(source.clone()).unwrap();
        assert_eq!(serde_json::to_value(&declared).unwrap(), source);
        let OcrFieldType::UnsignedInteger { min, max, format } = declared else {
            panic!("unsigned integer declaration expected");
        };
        assert_eq!(format, OcrUnsignedIntegerFormat::TimesPrefixed);
        for (text, expected) in [("x2", 2), ("\u{00D7}6", 6), ("X10", 10), ("1", 1)] {
            assert_eq!(format.parse(text, min, max), Ok(expected), "{text}");
        }
        for text in ["<1", "x", "x 2", "xx2", "2x", "x-2", "\u{00D7}"] {
            assert_eq!(
                format.parse(text, min, max),
                Err(OcrFieldReason::InvalidInteger),
                "{text}"
            );
        }
        assert_eq!(format.parse("", min, max), Err(OcrFieldReason::Empty));
        assert_eq!(
            format.parse("x10000", min, max),
            Err(OcrFieldReason::OutOfRange)
        );
        for other in [
            OcrUnsignedIntegerFormat::AsciiDecimal,
            OcrUnsignedIntegerFormat::CommaGrouped,
            OcrUnsignedIntegerFormat::CurrentCapacity,
        ] {
            assert_eq!(
                other.parse("x2", min, max),
                Err(OcrFieldReason::InvalidInteger)
            );
        }
        let reading: ResourceReadingType = serde_json::from_value(source).unwrap();
        assert_eq!(
            reading,
            ResourceReadingType::UnsignedInteger {
                min: 0,
                max: 9999,
                format: OcrUnsignedIntegerFormat::TimesPrefixed,
                dictionary: None,
            }
        );
    }

    #[test]
    fn declared_suffix_extraction_preserves_exact_dictionary_input() {
        use serde_json::json;
        let rule_json = json!({"mode":"strip_declared_suffix_v1","suffix":[
            {"type":"ascii_digits","count":2}, {"type":"literal","value":"/"},
            {"type":"ascii_digits","count":4}, {"type":"literal","value":":"},
            {"type":"ascii_digits","count":2}, {"type":"literal","value":"期限"}
        ]});
        let rule: OcrFieldTextExtraction = serde_json::from_value(rule_json.clone()).unwrap();
        let original = "  Échantillon Ω 09/2803:59期限  ";
        let normalized = original.trim();
        let evidence = rule.extract(normalized).unwrap().unwrap();
        assert_eq!(evidence.extracted_text, "Échantillon Ω");
        assert_eq!(
            &normalized[evidence.matched_suffix.start..evidence.matched_suffix.end],
            "09/2803:59期限"
        );
        assert_eq!(
            &normalized[evidence.extracted_range.start..evidence.extracted_range.end],
            "Échantillon Ω"
        );
        assert_eq!(
            evidence.rule_version,
            OcrFieldExtractionVersion::StripDeclaredSuffixV1
        );
        rule.verify(normalized, &evidence).unwrap();
        assert_eq!(normalized, "Échantillon Ω 09/2803:59期限");
        assert_eq!(original, "  Échantillon Ω 09/2803:59期限  ");
        for text in [
            "Échantillon Ω",
            "Échantillon Ω09/2803:59other",
            "Échantillon Ω０9/2803:59期限",
            "Échantillon Ω09/2803:59期限 extra",
            "09/2803:59期限",
            " 09/2803:59期限",
            "期限",
        ] {
            assert!(rule.extract(text).unwrap().is_none(), "{text}");
        }
        for case in 0..6 {
            let mut forged = evidence.clone();
            match case {
                0 => forged.matched_suffix.start = 1,
                1 => forged.matched_suffix.end = normalized.len() + 1,
                2 => forged.extracted_range.start = 1,
                3 => forged.extracted_range.end = usize::MAX,
                4 => forged.extracted_text = "Other".into(),
                _ => forged.extracted_range.start = forged.extracted_range.end + 1,
            }
            assert!(rule.verify(normalized, &forged).is_err());
        }
        let mut unknown_version = serde_json::to_value(&evidence).unwrap();
        unknown_version["rule_version"] = json!("unknown");
        assert!(serde_json::from_value::<OcrFieldExtractionEvidence>(unknown_version).is_err());
        let other_rule: OcrFieldTextExtraction = serde_json::from_value(json!({
            "mode":"strip_declared_suffix_v1","suffix":[{"type":"literal","value":"期限"}]
        }))
        .unwrap();
        assert!(other_rule.verify(normalized, &evidence).is_err());

        let declaration_json = json!({"mode":"fields_v1","page_ids":["panel"],"fields":[{
            "id":"name","group":"item","target_id":"name","required":true,"privacy":"public",
            "trim":"whitespace_v1","value":{"type":"dictionary_entry","dictionary":{"path":"words.json"}}
        }],"limits":{"max_frames":1,"max_items":2,"max_string_bytes":128,"max_total_bytes":4096,"max_truth_entries":16},"outcome_key":"fields_recorded"});
        let mut declaration: OcrFieldsDeclaration =
            serde_json::from_value(declaration_json.clone()).unwrap();
        declaration.validate().unwrap();
        assert_eq!(
            serde_json::to_value(&declaration).unwrap(),
            declaration_json
        );
        assert!(declaration.fields[0].text_extraction.is_none());
        declaration.fields[0].text_extraction = Some(rule.clone());
        declaration.validate().unwrap();
        let roundtrip: OcrFieldsDeclaration =
            serde_json::from_value(serde_json::to_value(&declaration).unwrap()).unwrap();
        assert_eq!(roundtrip, declaration);
        declaration.fields[0].value = OcrFieldType::UnsignedInteger {
            min: 0,
            max: 99,
            format: OcrUnsignedIntegerFormat::default(),
        };
        assert_eq!(
            declaration.validate().map_err(|code| code.as_str()),
            Err("ocr_fields_text_extraction_type_invalid")
        );

        for invalid in [
            json!({"mode":"unknown","suffix":[]}),
            json!({"mode":"strip_declared_suffix_v1","suffix":[{"type":"unknown"}]}),
            json!({"mode":"strip_declared_suffix_v1","suffix":[],"extra":true}),
        ] {
            assert!(serde_json::from_value::<OcrFieldTextExtraction>(invalid).is_err());
        }
        for suffix in [
            json!([]),
            json!([{"type":"ascii_digits","count":0}]),
            json!([{"type":"ascii_digits","count":9}]),
            json!([{"type":"literal","value":""}]),
            json!([{"type":"literal","value":"界".repeat(22)}]),
            json!(vec![json!({"type":"literal","value":"x"}); 17]),
            json!(vec![json!({"type":"literal","value":"x".repeat(64)}); 5]),
        ] {
            let invalid: OcrFieldTextExtraction =
                serde_json::from_value(json!({"mode":"strip_declared_suffix_v1","suffix":suffix}))
                    .unwrap();
            assert!(invalid.validate().is_err());
            assert!(invalid.extract(normalized).is_err());
        }
        for suffix in [
            json!([{"type":"ascii_digits","count":1}]),
            json!([{"type":"ascii_digits","count":8}]),
            json!(vec![json!({"type":"literal","value":"x"}); 16]),
            json!(vec![json!({"type":"literal","value":"x".repeat(64)}); 4]),
        ] {
            let valid: OcrFieldTextExtraction =
                serde_json::from_value(json!({"mode":"strip_declared_suffix_v1","suffix":suffix}))
                    .unwrap();
            valid.validate().unwrap();
        }
    }
}

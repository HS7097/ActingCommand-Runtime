// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #341: the global `--dry-run` flag is never silently ignored. A side-effecting command
// either previews (sends, controls and writes nothing) or refuses with `dry_run_unsupported`
// before its first Runtime connection and its first write. Every command declares its mode in
// the table below; `contracts/actinglab-dry-run.md` is the contract.

use crate::{CliError, CliOutcome, ErrorKind, GlobalOptions};
use serde_json::{Map, Value, json};

pub(crate) const REFUSAL_CODE: &str = "dry_run_unsupported";

/// `record` / `session record` actions refused under `--dry-run` (Workflow #449 REC-ARCH: and
/// `archive` and `reopen`, which have no dry run).
pub(crate) const RECORD_REFUSED_ACTIONS: &[&str] = &["start", "step", "amend", "archive", "reopen"];

/// Fails with `dry_run_unsupported` (exit 2) when the global `--dry-run` flag is set; otherwise
/// returns `Ok(())` and the command continues. `extra` (an object) is merged into the details.
pub(crate) fn refuse(
    global: &GlobalOptions,
    form: &str,
    read_only_alternative: Option<&str>,
    extra: Value,
) -> CliOutcome<()> {
    if !global.dry_run {
        return Ok(());
    }
    let next = match read_only_alternative {
        Some(alternative) => format!("Run `{alternative}` for a read-only view"),
        None => "There is no read-only alternative".to_string(),
    };
    let message = format!(
        "{form} has no dry run; this is not an argument error and nothing was sent or written. \
         {next}; drop --dry-run only if the user asked for this action."
    );
    let mut details = Map::new();
    details.insert("form".to_string(), json!(form));
    details.insert("dry_run".to_string(), json!(true));
    details.insert("executed".to_string(), json!(false));
    details.insert(
        "read_only_alternative".to_string(),
        json!(read_only_alternative),
    );
    if let Value::Object(extra) = extra {
        for (key, value) in extra {
            details.entry(key).or_insert(value);
        }
    }
    Err(
        CliError::new(ErrorKind::UsageValidation, REFUSAL_CODE, message, &[])
            .with_details(Value::Object(details)),
    )
}

/// The preview of a direct input command (tap, swipe, long-tap, key, text): nothing is sent and
/// no Runtime connection is opened, so the instance and the lease are not checked. Since 0.12.185
/// the sent input asks no emulator and no Android handset which application is in front, so the
/// preview names no such check either.
pub(crate) fn input_preview(instance: &str, action: Value) -> Value {
    json!({
        "status": "planned",
        "mode": "dry_run",
        "dry_run": true,
        "executed": false,
        "backend": "runtime_proxy",
        "control_mode": "direct_trusted_manual",
        "instance": instance,
        "action": action,
        "checked": ["arguments", "instance_selection"],
        "not_checked": ["runtime_instance", "lease"],
        "input_outcome": {"input_stage": "not_submitted", "input_receipt": Value::Null}
    })
}

#[derive(Clone, Copy)]
enum Mode {
    /// Previews; the value is the `dry_run_marker` its data carries.
    Preview(&'static str),
    /// Rejects the flag; the value is the `dry_run_refusal_code`.
    Refused(&'static str),
    NoEffect,
    /// The forms differ; each form declares its own mode.
    Mixed(&'static [(&'static str, Mode)]),
}

const DRY_RUN: Mode = Mode::Preview("dry_run");
const EXECUTED_FALSE: Mode = Mode::Preview("executed_false");
const UNSUPPORTED: Mode = Mode::Refused(REFUSAL_CODE);

const CAPTURE_FORMS: &[(&str, Mode)] = &[
    ("--out <path>", UNSUPPORTED),
    ("--record", UNSUPPORTED),
    ("diagnose", Mode::NoEffect),
];
const OBSERVE_FORMS: &[(&str, Mode)] = &[
    (
        "--capture --record",
        Mode::Refused("record_flag_unsupported"),
    ),
    ("--with-frame <path>", UNSUPPORTED),
    // Workflow #410 item 1: the preview is a file written.
    ("--preview", UNSUPPORTED),
    (
        "without --with-frame <path>, --preview or --record",
        Mode::NoEffect,
    ),
];
const STREAM_FORMS: &[(&str, Mode)] = &[
    ("check", Mode::NoEffect),
    ("other forms", Mode::Preview("capture_dry_run")),
];
const MONITOR_POLICY_FORMS: &[(&str, Mode)] = &[
    ("status", Mode::NoEffect),
    ("set", UNSUPPORTED),
    ("clear", UNSUPPORTED),
];
const SESSION_INSTANCE_FORMS: &[(&str, Mode)] = &[
    ("list", Mode::NoEffect),
    ("registry", Mode::NoEffect),
    (
        "connect|health|keep-alive|reconnect (retired)",
        Mode::NoEffect,
    ),
    ("app <launch|stop|force-stop|restart>", UNSUPPORTED),
];
// Workflow #390 TOOL-1: `--check` only reads; the other form rewrites JSON files.
const PACKAGE_FMT_FORMS: &[(&str, Mode)] = &[
    ("--check", Mode::NoEffect),
    ("without --check", UNSUPPORTED),
];
// Workflow #407 LOAD-1: `--check` only reads; `--write` previews and writes nothing.
const PACKAGE_LOADING_FORMS: &[(&str, Mode)] = &[("--check", Mode::NoEffect), ("--write", DRY_RUN)];
const RECORD_FORMS: &[(&str, Mode)] = &[
    ("start", UNSUPPORTED),
    ("stop", DRY_RUN),
    ("mark", DRY_RUN),
    ("step", UNSUPPORTED),
    ("amend", UNSUPPORTED),
    // Workflow #449 REC-ARCH.
    ("archive", UNSUPPORTED),
    ("reopen", UNSUPPORTED),
    ("status", Mode::NoEffect),
    ("candidates", Mode::NoEffect),
    // #463 S2-1: it reads under no lock and writes nothing.
    ("ready", Mode::NoEffect),
    // #463 S2-13: it reads the step table only.
    ("frames", Mode::NoEffect),
    // #463 S2-2: its previews are files written; with `--no-preview` it writes nothing.
    ("review", Mode::Mixed(REVIEW_FORMS)),
    ("build-task", Mode::Refused("resource_production_retired")),
    ("promote", Mode::Refused("resource_production_retired")),
    ("publish", Mode::Refused("resource_production_retired")),
];
// #463 S2-2: `record review --no-preview` reads and writes nothing; without it the previews are
// files written, so it is refused after the flags, before the recording is read.
const REVIEW_FORMS: &[(&str, Mode)] = &[
    ("--no-preview", Mode::NoEffect),
    ("without --no-preview", UNSUPPORTED),
];
// Workflow #463 S3-11: `--plan` reads and writes nothing; the run sends one run and writes its
// record, and `--collect` writes the record, so both are refused after the flags.
const TRIAL_FORMS: &[(&str, Mode)] = &[
    ("--plan", Mode::NoEffect),
    ("without --plan (the run, --collect)", UNSUPPORTED),
];
// Workflow #477 PC-1: `--plan` reads the root and writes nothing; without it the line writes the
// file.
const CATALOG_FORMS: &[(&str, Mode)] =
    &[("--plan", Mode::NoEffect), ("without --plan", UNSUPPORTED)];
// Workflow #522 C: `layout boxes` reads and writes nothing; with `--out` the picture is a file
// written, so it is refused after the flags, before the package is read.
const BOXES_FORMS: &[(&str, Mode)] = &[
    ("without --out", Mode::NoEffect),
    ("--out <png>", UNSUPPORTED),
];

/// The declaration table of `commands[].dry_run_mode`. A capability entry not listed here is
/// `no_effect` when its status is retired, reserved or unavailable, and `undeclared` otherwise.
const DECLARATIONS: &[(&str, Mode)] = &[
    // preview
    ("user-config set", DRY_RUN),
    ("tap", DRY_RUN),
    ("swipe", DRY_RUN),
    ("long-tap", DRY_RUN),
    ("key", DRY_RUN),
    ("text", DRY_RUN),
    ("detect", DRY_RUN),
    ("record stop", DRY_RUN),
    ("record mark", DRY_RUN),
    ("session record stop", DRY_RUN),
    ("session record mark", DRY_RUN),
    ("do", EXECUTED_FALSE),
    ("ensure", EXECUTED_FALSE),
    ("tap-target", EXECUTED_FALSE),
    ("navigate", EXECUTED_FALSE),
    ("session recover", EXECUTED_FALSE),
    ("session stream", Mode::Preview("capture_dry_run")),
    // Workflow #390 TOOL-1: the edits are applied and admitted in memory; no file is written.
    ("package edit", DRY_RUN),
    // #463 SEL-F: the conversion is made and the converted package admitted in memory; no file
    // is written.
    ("package fix-select", DRY_RUN),
    // Workflow #464 P1: every check runs, the check tree under the state directory included;
    // nothing is written in the repository and no copy is kept.
    ("standard-pack adopt", DRY_RUN),
    // refused
    (
        "resource convert",
        Mode::Refused("resource_production_retired"),
    ),
    (
        "package build-task",
        Mode::Refused("resource_production_retired"),
    ),
    (
        "package build-pack",
        Mode::Refused("resource_production_retired"),
    ),
    (
        "record build-task",
        Mode::Refused("resource_production_retired"),
    ),
    (
        "record promote",
        Mode::Refused("resource_production_retired"),
    ),
    (
        "record publish",
        Mode::Refused("resource_production_retired"),
    ),
    (
        "session record build-task",
        Mode::Refused("resource_production_retired"),
    ),
    (
        "session record promote",
        Mode::Refused("resource_production_retired"),
    ),
    (
        "session record publish",
        Mode::Refused("resource_production_retired"),
    ),
    ("capture --record", UNSUPPORTED),
    ("session capture --record", UNSUPPORTED),
    (
        "session app --record",
        Mode::Refused("record_flag_unsupported"),
    ),
    (
        "session instance app --record",
        Mode::Refused("record_flag_unsupported"),
    ),
    (
        "observe --capture --record",
        Mode::Refused("record_flag_unsupported"),
    ),
    (
        "do --capture --record",
        Mode::Refused("record_flag_unsupported"),
    ),
    // #463 S1-1: a press recorded by the command that makes it has no dry run.
    ("tap --record", Mode::Refused("record_flag_unsupported")),
    ("swipe --record", Mode::Refused("record_flag_unsupported")),
    (
        "long-tap --record",
        Mode::Refused("record_flag_unsupported"),
    ),
    ("session app", UNSUPPORTED),
    ("session app launch", UNSUPPORTED),
    ("session app stop", UNSUPPORTED),
    ("session app force-stop", UNSUPPORTED),
    ("session app restart", UNSUPPORTED),
    ("session instance app", UNSUPPORTED),
    ("session instance app launch", UNSUPPORTED),
    ("session instance app stop", UNSUPPORTED),
    ("session instance app force-stop", UNSUPPORTED),
    ("session instance app restart", UNSUPPORTED),
    // #402 HS-L: a backend switch has no dry run; `session instance list` reads the backends.
    ("session backend", UNSUPPORTED),
    ("touch-probe", UNSUPPORTED),
    // #517 LOOK-2: it releases its frames' pins and writes its image; `frame` reads only.
    ("look", UNSUPPORTED),
    // Realtime S5: each may press the battle's pause or resume; there is no read-only form.
    ("realtime pause", UNSUPPORTED),
    ("realtime resume", UNSUPPORTED),
    ("realtime step", UNSUPPORTED),
    ("record start", UNSUPPORTED),
    ("record step", UNSUPPORTED),
    ("record amend", UNSUPPORTED),
    ("session record start", UNSUPPORTED),
    ("session record step", UNSUPPORTED),
    ("session record amend", UNSUPPORTED),
    // Workflow #449 REC-ARCH: each writes the recording's files; `record status` reads them.
    ("record archive", UNSUPPORTED),
    ("record reopen", UNSUPPORTED),
    ("session record archive", UNSUPPORTED),
    ("session record reopen", UNSUPPORTED),
    ("lab signatures register", UNSUPPORTED),
    ("lab signatures match", UNSUPPORTED),
    ("lab signatures retire", UNSUPPORTED),
    ("lab unpin", UNSUPPORTED),
    ("lab debug-package", UNSUPPORTED),
    ("lab export-evidence", UNSUPPORTED),
    ("package bundle", UNSUPPORTED),
    // ROUT-L RL-1a: it writes a new directory; `standard-pack check` reads the same rules.
    ("standard-pack compose", UNSUPPORTED),
    // Workflow #411 RV-1: it writes its work directory and report; no read-only alternative.
    ("resource verify", UNSUPPORTED),
    // Workflow #464 P2: it writes its product and its work; no read-only alternative.
    ("standard-pack build", UNSUPPORTED),
    ("package run", UNSUPPORTED),
    ("resource restore", UNSUPPORTED),
    ("lab run", Mode::Refused("explicit_offline_entry_required")),
    (
        "package dry-run",
        Mode::Refused("offline_device_scope_forbidden"),
    ),
    // Both forms only read: the whole package (SEL-L6a) and one select step's scan with
    // `--select <operation> --scan <file>` (Workflow #308 SEL-L6b).
    ("replay", Mode::Refused("offline_device_scope_forbidden")),
    // Workflow #503 LIST-A3: it reads a package and saved frames only, and refuses actinglab's
    // global Runtime and execution flags as `replay` does.
    (
        "package list-check",
        Mode::Refused("offline_device_scope_forbidden"),
    ),
    (
        "recognition-regression",
        Mode::Refused("offline_device_scope_forbidden"),
    ),
    ("scheduling compile", Mode::Refused("validation_failed")),
    ("scheduling timeline", Mode::Refused("validation_failed")),
    // mixed
    ("capture", Mode::Mixed(CAPTURE_FORMS)),
    ("session capture", Mode::Mixed(CAPTURE_FORMS)),
    ("observe", Mode::Mixed(OBSERVE_FORMS)),
    ("stream", Mode::Mixed(STREAM_FORMS)),
    ("session monitor-policy", Mode::Mixed(MONITOR_POLICY_FORMS)),
    ("session instance", Mode::Mixed(SESSION_INSTANCE_FORMS)),
    ("record", Mode::Mixed(RECORD_FORMS)),
    ("session record", Mode::Mixed(RECORD_FORMS)),
    ("package fmt", Mode::Mixed(PACKAGE_FMT_FORMS)),
    ("package loading", Mode::Mixed(PACKAGE_LOADING_FORMS)),
    // Workflow #463 S3-10: `--plan` reads only and sends nothing; Workflow #463 S3-11: the run
    // and `--collect` are refused.
    ("standard-pack trial", Mode::Mixed(TRIAL_FORMS)),
    ("standard-pack catalog", Mode::Mixed(CATALOG_FORMS)),
    // #463 S2-2: `--no-preview` writes nothing; without it the previews are files written.
    ("record review", Mode::Mixed(REVIEW_FORMS)),
    ("session record review", Mode::Mixed(REVIEW_FORMS)),
    // no_effect
    ("version", Mode::NoEffect),
    ("doctor", Mode::NoEffect),
    ("paths", Mode::NoEffect),
    ("user-config get", Mode::NoEffect),
    ("schema", Mode::NoEffect),
    ("list", Mode::NoEffect),
    ("capabilities", Mode::NoEffect),
    ("resource validate", Mode::NoEffect),
    ("resource catalog", Mode::NoEffect),
    ("resource compile-maa", Mode::NoEffect),
    ("resource check-release", Mode::NoEffect),
    // #463 RC-1: it reads the checkout only.
    ("resource regression", Mode::NoEffect),
    ("standard-pack check", Mode::NoEffect),
    // Workflow #464 P3: it reads a game root only.
    ("standard-pack ready", Mode::NoEffect),
    // Workflow #463 S3-14: it reads a game root, its packs and the trial records only.
    ("standard-pack status", Mode::NoEffect),
    ("wait", Mode::NoEffect),
    ("package validate", Mode::NoEffect),
    ("package preflight", Mode::NoEffect),
    ("package check", Mode::NoEffect),
    ("package inspect", Mode::NoEffect),
    // Workflow #463 V3: it reads one package's control declaration only.
    ("package variables", Mode::NoEffect),
    ("operation validate", Mode::NoEffect),
    ("operation inspect", Mode::NoEffect),
    ("operation explain", Mode::NoEffect),
    ("run summary", Mode::NoEffect),
    ("session status", Mode::NoEffect),
    ("session throat-policy", Mode::NoEffect),
    ("session capture-policy", Mode::NoEffect),
    ("session record-policy", Mode::NoEffect),
    ("session self-heal-policy", Mode::NoEffect),
    ("session contract", Mode::NoEffect),
    ("session api", Mode::NoEffect),
    ("session transport", Mode::NoEffect),
    ("session transport plan", Mode::NoEffect),
    ("session transport check", Mode::NoEffect),
    ("session stream check", Mode::NoEffect),
    ("session instance list", Mode::NoEffect),
    ("session instance registry", Mode::NoEffect),
    ("session capture diagnose", Mode::NoEffect),
    ("session recover --stale-capture", Mode::NoEffect),
    ("record status", Mode::NoEffect),
    ("record candidates", Mode::NoEffect),
    ("session record status", Mode::NoEffect),
    ("session record candidates", Mode::NoEffect),
    // #463 S2-1: what a recording still lacks; it writes nothing.
    ("record ready", Mode::NoEffect),
    ("session record ready", Mode::NoEffect),
    // Workflow #434 LAB-5G4c: it changes nothing (its row's `writes` is false).
    ("record draft", Mode::NoEffect),
    // #463 S2-13: it reads the step table only.
    ("record frames", Mode::NoEffect),
    ("session record frames", Mode::NoEffect),
    ("current-page", Mode::NoEffect),
    ("is-visible", Mode::NoEffect),
    ("locate", Mode::NoEffect),
    // Workflow #392 DA-L0: it reads a package and a saved frame and writes nothing.
    ("layout probe", Mode::NoEffect),
    // Workflow #522 C.
    ("layout boxes", Mode::Mixed(BOXES_FORMS)),
    // The coordinator's rulings of 12-25 on the unknown screen: it reads a game root, its feature
    // package and a saved frame and writes nothing.
    ("unknown-screen probe", Mode::NoEffect),
    // It reads saved frames and writes nothing.
    ("color probe", Mode::NoEffect),
    ("lab validate", Mode::NoEffect),
    ("lab status", Mode::NoEffect),
    ("lab receipt", Mode::NoEffect),
    ("lab watch", Mode::NoEffect),
    ("lab replay-evidence", Mode::NoEffect),
    ("lab evidence", Mode::NoEffect),
    ("capture diagnose", Mode::NoEffect),
    ("env resolve", Mode::NoEffect),
    ("env status", Mode::NoEffect),
    ("detect-page", Mode::NoEffect),
    ("recognize", Mode::NoEffect),
    ("recognize-artifact", Mode::NoEffect),
];

/// Adds `dry_run_mode` and its conditional field (`dry_run_marker`, `dry_run_refusal_code` or
/// `dry_run_forms`) to one capability entry built by `command_cap`.
pub(crate) fn annotate_capability(capability: &mut Value) {
    let declared = capability["command"].as_str().and_then(|command| {
        DECLARATIONS
            .iter()
            .find(|(name, _)| *name == command)
            .map(|(_, mode)| *mode)
    });
    let mode = declared.or_else(|| {
        matches!(
            capability["status"].as_str(),
            Some("retired" | "reserved" | "unavailable")
        )
        .then_some(Mode::NoEffect)
    });
    let fields = match mode {
        Some(mode) => mode_fields(mode),
        None => Map::from_iter([("dry_run_mode".to_string(), json!("undeclared"))]),
    };
    if let Value::Object(capability) = capability {
        capability.extend(fields);
    }
}

fn mode_fields(mode: Mode) -> Map<String, Value> {
    let mut fields = Map::new();
    match mode {
        Mode::Preview(marker) => {
            fields.insert("dry_run_mode".to_string(), json!("preview"));
            fields.insert("dry_run_marker".to_string(), json!(marker));
        }
        Mode::Refused(code) => {
            fields.insert("dry_run_mode".to_string(), json!("refused"));
            fields.insert("dry_run_refusal_code".to_string(), json!(code));
        }
        Mode::NoEffect => {
            fields.insert("dry_run_mode".to_string(), json!("no_effect"));
        }
        Mode::Mixed(forms) => {
            fields.insert("dry_run_mode".to_string(), json!("mixed"));
            let forms = forms
                .iter()
                .map(|(form, mode)| {
                    let mut entry = mode_fields(*mode);
                    entry.insert("form".to_string(), json!(form));
                    Value::Object(entry)
                })
                .collect::<Vec<_>>();
            fields.insert("dry_run_forms".to_string(), Value::Array(forms));
        }
    }
    fields
}

// SPDX-License-Identifier: AGPL-3.0-only

#![allow(clippy::result_large_err)]

use actingcommand_contract::{
    CLI_SCHEMA_VERSION, LabError as CliError, LabErrorClass as ErrorKind,
};
#[cfg(test)]
use actingcommand_device::CaptureBackendName;
#[cfg(test)]
use actingcommand_device::{AdbPathSource, Frame, PixelFormat};
use actingcommand_device::{CaptureBackendChoice, TouchBackendChoice, combine_operation_and_close};
use actingcommand_lab::{
    InstanceConfig, LabInputPort, PackageValidationResponse, UserConfig,
    derive_absolute_coordinate_rect_from_match,
};
#[cfg(test)]
use actingcommand_ledger::{
    EvidenceStore, LabLedger, LedgerRead, LedgerRecord, LedgerRecordKind, LightEvent, SessionHeader,
};
use actingcommand_ledger::{IdIssuer, IdKind};
use actingcommand_page_detector::{PageDetector, PageEvaluation, load_page_set_from_json_str};
use actingcommand_recognition::{MatchMetric, Scene};
use actingcommand_recognition_pack::{
    PackRect, RecognitionEvaluator, TargetEvaluation, TargetKind, load_pack_from_json_str,
};
use actingcommand_resource_tooling::{canonical_game, canonical_server};
use actingcommand_runtime_client::{
    ChannelVia, RuntimeChannel, RuntimeClient, RuntimeClientConfig,
};
#[cfg(test)]
use cli_information::help_data;
use cli_information::{
    run_config, run_doctor, run_help, run_list, run_paths, run_schema, run_version,
};
use cli_module::own_line;
use cli_parse::parse_invocation;
#[cfg(test)]
use cli_result::CliErrorExitCode;
use cli_result::CliResult;
#[cfg(test)]
use commands::env_needs_detection_json;
use commands::run_session_transport;
#[cfg(test)]
use commands::session_layer_capability_contract;
#[cfg(test)]
use commands::stale_capture_recovery_json;
use commands::{
    CaptureFreshProbeReport, CaptureFreshProbeStatus, CaptureFreshnessExpectation,
    StreamInputRelayAction, capture_diagnosis_recovery_json, capture_for_command,
    capture_fresh_probe_report, capture_fresh_probe_report_json, open_cli_runtime_input_proxy,
    reject_legacy_session_routing, run_capture, run_direct_input, run_direct_touch,
    run_stream_input_relay, run_touch_probe,
};
use commands::{
    ControlPoint, DestructiveClick, NavigationClick, NavigationEdge, NavigationGraph,
    NavigationRow, PageDetectionOutcome, SemanticInput, canonical_navigation_page,
    destructive_frame_regions_over, detect_current_page_over, drawn_semantic_input,
    evaluate_target_over, find_navigation_route, navigation_edge_json, page_detection_json,
    parse_control_point, parse_navigation_click, parse_navigation_graph_value,
    parse_navigation_row, parse_navigation_tap_rect, parse_point_pair, point_json, rect_center,
    rect_json, rects_intersect, reject_dangerous_semantic_id, reject_destructive_overlap,
    reject_destructive_overlap_on_frame, required_string_field, required_value_field,
    run_current_page, run_detect_page, run_is_visible, run_locate, run_navigate, run_recognize,
    run_session_recover, run_tap_target, semantic_input_json, target_eval_json,
    target_evaluation_rect, target_offset_rect,
};
// #411 Lab L5c: the readers' tests detect one frame; production code decides on frame sets.
#[cfg(test)]
use commands::detect_current_page;
#[cfg(test)]
use commands::{
    DirectInputCommand, DirectTouchCommand, classify_capture_freshness, instance_health_status,
};
#[cfg(test)]
use commands::{JSON_TMP_SEQ, write_json_file};
// Workflow #390 LAB-2 item 7 and #411 Lab L2: the navigation input reader the readers' tests
// read clicks with; production code reads a navigation click whole (`parse_navigation_click`).
#[cfg(test)]
use commands::parse_navigation_input;
#[cfg(test)]
use commands::{
    SESSION_DAEMON_REQUEST_TIMEOUT_MS, SESSION_LEASE_STALE_MS, session_access_contract,
    session_api_contract, session_capture_policy_payload, session_self_heal_policy_payload,
};
#[cfg(test)]
use commands::{
    SessionRecordAnchorRegionResolution, SessionRecordContext, SessionRecordSourceFrame,
    find_drift_amend_step, materialize_anchor_artifact_from_source,
    parse_session_record_drift_diagnostics,
};
use commands::{SessionRecordRect, SessionRecordRegion, run_session_record};
use commands::{attach_env_resolved, record_env_needs_detection, record_env_resolved};
use commands::{command_capabilities, run_capabilities};
use commands::{ensure_path_within, read_json_file, write_json_file_atomic};
use commands::{finish_semantic_result_with_ledger, semantic_ledger_context};
use commands::{
    run_session_api, run_session_capture_policy, run_session_contract, run_session_record_policy,
    run_session_self_heal_policy, run_session_throat_policy,
};
use device_runtime_config::{DeviceRuntimeConfig, device_config, effective_capture_backend_choice};
use flag_args::FlagArgs;
use lab_package_control::{attach_package_event, run_control, run_lab, run_operation, run_package};
use monitor_stream::{stream_contract_json, stream_events_json};
#[rustfmt::skip] use flag_values::{
    parse_match_metric_flag, parse_optional_duration_ms, parse_optional_string_value,
    parse_optional_unit_f64, parse_optional_usize,
    parse_record_duration_ms, parse_session_record_region, parse_session_record_swipe_rects,
    parse_touch_backend_override, record_amend_step_id, record_candidates_step_id,
    required_non_empty_flag, session_record_drift_diagnostics_path, split_csv,
    stream_check_requested, stream_input_relay_action, target_argument, parse_session_record_candidate_index,
};
use instance_resolution::{resolve_instance_id, resolve_instance_id_for_flags};
use resource_runtime_support::{
    ResolvedResourceRoot, create_error_report_zip, create_package_blocked_result_zip,
    effective_adb_path_for_instance, effective_resource_root, effective_run_root,
    effective_runtime_endpoint, enforce_path_adb_target_boundary, exit_code_table, find_files,
    list_resource_kind, list_runs, match_metric_name, path_string, process_env_overrides,
    resolved_adb_json, resolved_adb_json_from, run_explain_run, run_resource, scene_from_frame,
    validate_json_file, validate_operation_dir,
};
#[cfg(test)]
use runtime_endpoint::RuntimeEndpointChannel;
#[cfg(test)]
use runtime_endpoint::runtime_endpoint_policy;
use safe_file_stem::safe_file_stem;
use serde_json::Value;
#[cfg(test)]
use serde_json::json;
use session_management::{
    monitor_policy_monitor_args, run_session_app_or_recorded, run_session_instance,
    run_session_monitor_policy, run_session_status,
};
#[cfg(test)]
use sha2::{Digest, Sha256};
use sha256::{file_sha256, hex_sha256};
use state_roots::{app_state_root, runtime_state_root, session_state_dir_from_flags};
#[cfg(test)]
use std::collections::BTreeSet;
use std::collections::VecDeque;
use std::env;
#[cfg(test)]
use std::ffi::OsString;
#[cfg(test)]
use std::fs::{self, File};
#[cfg(test)]
use std::io::Write;
use std::io::{self, IsTerminal};
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;
#[cfg(any(test, unix))]
use std::process::Command;
use std::process::ExitCode;
use std::sync::OnceLock;
#[cfg(test)]
use std::sync::atomic::Ordering;
use std::thread;
#[cfg(test)]
use std::time::Duration;
#[cfg(test)]
use std::time::Instant;
use unix_time::current_unix_ms;
use user_config_store::read_user_config;
#[cfg(test)]
use user_config_store::write_user_config;
#[cfg(test)]
use zip::{ZipWriter, write::FileOptions};

// Workflow #434 CLI-COMP: Tab completion, a script per shell and the callback it calls.
mod cli_completion;
// Workflow #434 CLI-HELP: `help` for people, and the lines that ask for it.
mod cli_help;
mod cli_information;
// Workflow #434 LAB-2: the CLI module (short words from the operation table, output for people,
// `--json`, `serve --stdio`).
mod cli_module;
mod cli_parse;
mod cli_result;
mod codes;
// `color probe`: the colors of one rectangle on saved frames, offline.
mod color_cli;
mod commands;
mod contained_resources;
mod scheduling_cli;
#[rustfmt::skip] mod device_runtime_config;
mod drive_cli;
mod dry_run_gate;
mod env_detection;
mod flag_args;
mod flag_values;
#[rustfmt::skip] mod instance_resolution;
mod lab2_cli;
// Workflow #406 T4: the Lab's seed and the touch keys it draws with.
mod lab_draw;
mod lab_package_control;
mod lab_run;
mod lab_tables;
// Workflow #392 DA-L0: `layout probe`, where each template mark of a page went on a saved frame of
// the base's ratio or wider. Workflow #522 C: `layout boxes`, where every box of a page lands on a
// display under a rule.
mod layout_cli;
// Workflow #503 LIST-A3: `package list-check`, the offline check of a list reading over saved
// frames.
mod list_check_cli;
// #517 LOOK: a press and the screen after it, with a small JPEG of the screen.
mod look;
mod maa_task_graph;
mod monitor_stream;
mod offline_ocr;
// Workflow #522 S2: the display rule an offline reading of a saved frame is given, and the layout
// probe's sweep of the factor.
mod offline_rule;
// Workflow #392 V5b: the template variants an offline reading of a saved frame reads its package
// for.
mod offline_variants;
mod package_build;
mod package_cli;
mod package_tool;
pub mod project_interface;
mod readonly_cli;
// Realtime S5: a realtime takeover's pause after every press, and `realtime pause|resume|step`.
mod realtime;
mod recognition_regression;
// Workflow #434 LAB-5G4c: `record draft`, the binding draft of a `record stop` answer.
mod record_draft;
pub mod recovery_exec;
mod replay_cli;
mod resource_restore;
mod resource_runtime_support;
mod resource_verify;
mod run_summary;
mod runtime_capture_backend;
mod runtime_debug;
mod runtime_endpoint;
mod runtime_input_backend;
// Workflow #392: the `runtime-client` revisions the installation's Runtime manifest declares.
mod runtime_revision;
mod runtime_session_adapter;
mod runtime_slice_cli;
mod runtime_stream_adapter;
mod safe_file_stem;
// #402 HS-L: an instance's touch and capture backends, set and read from the Runtime.
mod session_backend;
mod session_management;
mod sha256;
mod signature_cli;
mod standard_pack_cli;
mod state_roots;
mod unix_time;
// The coordinator's rulings of 12-25 on the unknown screen: `unknown-screen probe`, the offline trial
// of a saved frame by a game root's `unknown_screen`.
mod unknown_screen_cli;
mod user_config_keys;
mod user_config_store;
mod zip_error;

const SCHEMA_VERSION: &str = CLI_SCHEMA_VERSION;
const RUNTIME_VERSION: &str = "runtime-embedded-p1g";
const CONFIG_ENV: &str = "ACTINGLAB_CONFIG_PATH";
const RUNTIME_STATE_ROOT_ENV: &str = "ACTINGCOMMAND_RUNTIME_STATE_ROOT";
const SESSION_STATE_ENV: &str = "ACTINGLAB_SESSION_STATE_DIR";
const REQUIRE_SESSION_DAEMON_ENV: &str = "ACTINGLAB_REQUIRE_SESSION_DAEMON";
const ALLOW_PATH_ADB_FOR_MUMU_ENV: &str = "ACTINGCOMMAND_ALLOW_PATH_ADB_FOR_MUMU";
fn main() -> ExitCode {
    // Workflow #434 CLI-COMP: the completion scripts' callback answers before anything else reads
    // its line, and always exits 0 with nothing on stderr (register §1.318).
    if let Some(exit) = cli_completion::callback_line(env::args_os().skip(1)) {
        return exit;
    }
    // #398 DB-3 (register §1.475): before any child is started and before any thread that could
    // start one, this process's own stdin, stdout and stderr are made not inheritable, so that no
    // adb server or other long-lived process one of its children starts keeps its caller's pipes
    // open. The callback above starts nothing. A refusal is one developer line on stderr and the
    // command goes on, as actingd's start goes on.
    for refusal in actingcommand_host_metrics::standard_handles::clear_all_own_inheritance() {
        eprintln!(
            "{}",
            actingcommand_lab_ops::cli_line::developer_text(
                cli_module::PROGRAM,
                &refusal,
                Some(actingcommand_host_metrics::standard_handles::NOT_CLEARED_TEXT),
            )
        );
    }
    let arguments = env::args().skip(1).collect::<Vec<_>>();
    // Workflow #389 U-2 (model section 3.5): an actingd before U-2 leaves this process's
    // connections unbound; the runtime client reports it once, on stderr.
    actingcommand_runtime_client::set_channel_unsupported_reporter(|outcome| {
        eprintln!("WARN actinglab: {outcome}");
    });
    // Workflow #434 LAB-2b: a command line with `--via` (MCP's actinglab child) keeps the envelope
    // until LAB-5, printed without `--json` too when stdout is no terminal, as before; every other
    // own command line prints the CLI module's line, for people without `--json`.
    let via_line = own_line::via_line(&arguments);
    // PAUSE-EXPIRY fix round 2 (the review's G3; `contracts/scheduling-pause.md`, "Status"): a
    // process the console started (`--via ui`) prints no pause's deadline in its status rows, whose
    // reader may be a console of `runtime-client` 27 or lower; its Runtime connections still read
    // the deadline, so its own holds refuse a pause that has one.
    if arguments
        .windows(2)
        .any(|pair| pair[0] == "--via" && pair[1] == "ui")
    {
        actingcommand_lab_ops::overview::print_for_the_console();
    }
    let envelope_by_default =
        own_line::envelope_by_default(&arguments, !io::stdout().is_terminal());
    // Workflow #434 LAB-2 fix 1: the CLI module answers `serve` and the operations it serves
    // itself; every other command line is actinglab's own, answered below.
    let invocation = match entry(arguments, envelope_by_default) {
        Ok(invocation) => invocation,
        Err(arguments) => return cli_module::main(arguments),
    };
    if let Ok(invocation) = &invocation
        && let Some(via) = invocation.global.via
    {
        let _ = CHANNEL_VIA.set(via);
    }
    if via_line {
        return envelope_main(invocation);
    }
    // Workflow #434 CLI-HELP: `help` without `--json` prints its text for people.
    let help = cli_help::for_people(&invocation);
    // Workflow #434 CLI-COMP: `completion <shell>` without `--json` prints its script as it is.
    let script = cli_completion::for_people(&invocation);
    // Workflow #503 LIST-A3: `package list-check` without `--json` prints its text for people.
    let list_check = list_check_cli::for_people(&invocation);
    let (exit, json) = own_line::answer(invocation);
    if help && let Some(text) = cli_help::people(&exit) {
        return cli_module::print_text(&text, &exit);
    }
    if script && let Some(text) = cli_completion::script_text(&exit) {
        return cli_module::print_text(&text, &exit);
    }
    if list_check && let Some(text) = list_check_cli::people(&exit) {
        return cli_module::print_text(&text, &exit);
    }
    cli_module::print(&exit, json)
}

/// Workflow #434 LAB-2b: a command line with `--via` (MCP's actinglab child), printed as before
/// LAB-2b, byte for byte, until LAB-5: the installation's refusal as `FATAL actinglab: …` on
/// stderr with exit 1, else the envelope (`--json`, or stdout no terminal) or the output for
/// people, and the exit codes 0 and 2 to 6.
fn envelope_main(invocation: OwnInvocation) -> ExitCode {
    // Parsed admission refuses retired production before the installation is looked at. Since 0.12.200
    // an A/B installation is refused as the installer refuses it.
    if invocation.is_ok()
        && let Err(refused) = actingcommand_lab_ops::locate::refuse_ab_process(
            actingcommand_lab_ops::codes::InstallLocation::Status,
        )
    {
        eprintln!("FATAL actinglab: {refused}");
        return ExitCode::FAILURE;
    }
    let (text, exit_code) = enveloped(&run_invocation(invocation));
    println!("{text}");
    ExitCode::from(exit_code)
}

/// What a `--via` command line prints for `result` on stdout, and its exit code (2 to 6 for a
/// failure): the envelope when the line asked for JSON, else the output for people.
fn enveloped(result: &CliResult) -> (String, u8) {
    let text = if result.print_json {
        result.envelope_json()
    } else {
        result.human_text()
    };
    (text, result.exit_code() as u8)
}

/// actinglab's own command line, parsed (the parser's refusal included), which `main` runs and
/// prints: the CLI module's line ([`own_line`]), or the envelope for a line with `--via`.
type OwnInvocation = Result<Invocation, (String, bool, CliError)>;

/// What `main` runs for the command line `arguments` (Workflow #434 LAB-2 fix 1): actinglab's own
/// invocation, or `Err` with the command line of the CLI module (`serve`, or an operation it
/// serves itself; `cli_module::route`). `json_default` asks for the JSON output without `--json`
/// (Workflow #434 LAB-2b: only a `--via` line whose stdout is no terminal).
fn entry(arguments: Vec<String>, json_default: bool) -> Result<OwnInvocation, Vec<String>> {
    match cli_module::route(arguments) {
        cli_module::Route::Module(arguments) => Err(arguments),
        cli_module::Route::Own(arguments) => Ok(parse_invocation(arguments, json_default)),
        cli_module::Route::Refused {
            command,
            json,
            error,
        } => Ok(Err((command, json || json_default, error))),
    }
}

/// Workflow #434 LAB-2 fix 1: whether `arguments` are a command line of actinglab's own commands:
/// one the parser refuses (its refusal), or one whose command words name a command of [`execute`]
/// ([`own_command`]).
fn own_command_line(arguments: &[String]) -> bool {
    match parse_invocation(arguments.iter().cloned(), true) {
        Ok(invocation) => own_command(&invocation.command),
        Err(_) => true,
    }
}

/// actinglab's commands of one word, as [`execute`] dispatches them (keep the two in step;
/// `gate_434_lab2::consumer_command_lines_take_the_old_path_unchanged` checks every command of
/// `ratchet/actinglab_commands.json`, which the architecture guard keeps equal to [`execute`]).
/// Workflow #434 LAB-2b: `status` is the core row's (open point 10), not actinglab's own.
/// Workflow #434 CLI-COMP: `completion` and `__complete`, the completion scripts' callback.
/// #517 LOOK-2: `look`, the row `look`'s command under its own name.
const OWN_COMMANDS: [&str; 35] = [
    "help",
    "version",
    "paths",
    "capabilities",
    "doctor",
    "schema",
    "list",
    "touch-probe",
    "tap",
    "swipe",
    "long-tap",
    "look",
    "key",
    "text",
    "capture",
    "detect",
    "detect-page",
    "recognize",
    "recognize-artifact",
    "observe",
    "replay",
    "recognition-regression",
    "do",
    "ensure",
    "wait",
    "current-page",
    "is-visible",
    "locate",
    "tap-target",
    "navigate",
    "stream",
    "record",
    "explain",
    "completion",
    "__complete",
];

/// actinglab's command groups whose every subcommand word is theirs, as [`execute`] dispatches
/// them: the group answers a word it does not know with its own refusal, as before LAB-2.
/// Workflow #467 RPT-1: `report` is no group of its own any more; `report export` is the
/// operation table's row. Workflow #392 DA-L0: `layout`, whose one word is `probe` (Workflow #522
/// C: and `boxes`). Realtime S5:
/// `realtime`, whose words are `pause`, `resume` and `step`. The coordinator's rulings of 12-25 on
/// the unknown screen: `unknown-screen`, whose one word is `probe`. And `color`, whose one word is
/// `probe`.
const OWN_GROUPS: [&str; 14] = [
    "env",
    "lab",
    "package",
    "operation",
    "control",
    "scheduling",
    "resource",
    "standard-pack",
    "layout",
    "unknown-screen",
    "color",
    "realtime",
    "runtime",
    "session",
];

/// The groups whose other words the operation table holds: only these subcommands are
/// actinglab's own (`run evidence`, `run start`, `run stop` and `user-config <key>` are the
/// table's; Workflow #434 LAB-2b: `run show` too, open point 10).
const OWN_SUBCOMMANDS: [(&str, &[&str]); 2] = [
    ("run", &["list", "open", "summary", "export"]),
    ("user-config", &["get", "set"]),
];

/// Whether `command`, the command words the parser found, names a command of [`execute`].
fn own_command(command: &[String]) -> bool {
    match command {
        [word] => OWN_COMMANDS.contains(&word.as_str()),
        [group, sub] => {
            OWN_GROUPS.contains(&group.as_str())
                || OWN_SUBCOMMANDS
                    .iter()
                    .any(|(own, subs)| *own == group.as_str() && subs.contains(&sub.as_str()))
        }
        _ => false,
    }
}

type CliOutcome<T> = Result<T, CliError>;

/// `--via` of this process, set once from the command line (Workflow #389 U-2).
static CHANNEL_VIA: OnceLock<ChannelVia> = OnceLock::new();

/// The configuration of every Runtime connection actinglab opens (Workflow #389 U-2, model
/// section 3.2 rules 6 and 7): the Lab channel, with the `--via` of this process when a counter
/// forwarded the work, and the envelope (Lab, Lab). Workflow #434 LAB-6S2-B1: with the word of
/// this process in place of `via` (§4.2; [`lab_client_config_via`]).
fn lab_client_config(state_root: impl Into<PathBuf>) -> RuntimeClientConfig {
    lab_client_config_via(state_root, CHANNEL_VIA.get().copied())
}

/// [`lab_client_config`] with a given `via`. Workflow #434 LAB-6S2-B1
/// (`contracts/lab-two-entries.md` §2.4, §4.2; the coordinator's rulings of 2026-11-13 on board
/// #434, not the owner's words): the connection binds the Lab channel with the process's word and
/// keeps the envelope (Lab, Lab):
/// - `via` `mcp`, which MCP's actinglab child (`--via mcp`) and `serve --stdio --front mcp` give:
///   `Lab-MCP`, without `via`; the Runtime records its requests `lab` with `via` `mcp`, as on
///   0.12.58 (the map M of LAB-6S2-M);
/// - no `via`: the word `ACTINGCOMMAND_INITIATOR` names (`Lab-CLI` without it). A value the
///   variable may not take declares none: the connection binds as on 0.12.58, and the command
///   that checks the variable (an operation of the CLI module, a recording) refuses it there;
/// - `via` `ui`, which no word names: as on 0.12.58, `via` without a word.
fn lab_client_config_via(
    state_root: impl Into<PathBuf>,
    via: Option<ChannelVia>,
) -> RuntimeClientConfig {
    use actingcommand_lab_ops::initiator::Initiator;
    let config = RuntimeClientConfig::new(
        state_root,
        RuntimeChannel::Lab,
        actingcommand_contract::EventActor::Lab,
        actingcommand_contract::EventSource::Lab,
    );
    match via {
        Some(ChannelVia::Mcp) => config.with_initiator(Initiator::LabMcp.word()),
        Some(via @ ChannelVia::Ui) => config.with_via(via),
        None => match Initiator::of_this_lab_process() {
            Ok(word) => config.with_initiator(word.word()),
            Err(_) => config,
        },
    }
}

#[derive(Debug, Clone, Default)]
struct GlobalOptions {
    json: bool,
    run_root: Option<PathBuf>,
    instance: Option<String>,
    instances: Option<Vec<String>>,
    profile: Option<String>,
    resource_root: Option<PathBuf>,
    dry_run: bool,
    verbose: bool,
    quiet: bool,
    game: Option<String>,
    server: Option<String>,
    runtime_endpoint: Option<String>,
    capture_backend: Option<CaptureBackendChoice>,
    touch_backend: Option<TouchBackendChoice>,
    /// Workflow #389 U-2 (model section 3.2 rule 7): `--via`, the counter that forwarded this
    /// run's work to the Lab (`mcp` for the MCP option tools); absent when run from a shell.
    via: Option<ChannelVia>,
    version: bool,
}

#[derive(Debug, Clone)]
struct Invocation {
    global: GlobalOptions,
    command: Vec<String>,
    args: Vec<String>,
    command_name: String,
}

#[cfg(test)]
fn run_cli<I>(args: I, json_default: bool) -> CliResult
where
    I: IntoIterator,
    I::Item: Into<String>,
{
    run_invocation(parse_invocation(args, json_default))
}

fn run_invocation(invocation: Result<Invocation, (String, bool, CliError)>) -> CliResult {
    match invocation.and_then(execute_invocation) {
        Ok((invocation, data, human)) => {
            CliResult::ok(invocation.command_name, data, invocation.global.json, human)
        }
        Err((command, print_json, err)) => CliResult::err(command, err, print_json),
    }
}

fn execute_invocation(
    invocation: Invocation,
) -> Result<(Invocation, Value, String), (String, bool, CliError)> {
    let command_name = invocation.command_name.clone();
    let print_json = invocation.global.json;
    let result = execute(&invocation).map(|data| {
        let human = human_summary(&invocation.command_name, &data);
        (invocation, data, human)
    });
    result.map_err(|err| (command_name, print_json, err))
}

fn execute(invocation: &Invocation) -> CliOutcome<Value> {
    record_flag_gate(invocation)?;
    retired_digest_flag_gate(invocation)?;
    match invocation.command.as_slice() {
        // Workflow #434 LAB-5F (fix 2): the help lists the authoring module's commands only where
        // the authoring option lists them; they are served everywhere.
        // Workflow #434 LAB-5B5: the commands below that took no word but ignored any parse their
        // command line by their read list, which refuses one.
        [cmd] if cmd == "help" => run_help(&invocation.args),
        [cmd] if cmd == "version" => run_version(&invocation.global, &invocation.args),
        [cmd] if cmd == "paths" => run_paths(&invocation.global, &invocation.args),
        [cmd] if cmd == "capabilities" => run_capabilities(&invocation.global, &invocation.args),
        [cmd] if cmd == "doctor" => run_doctor(&invocation.global, &invocation.args),
        [cmd] if cmd == "schema" => run_schema(&invocation.args),
        [cmd] if cmd == "list" => run_list(&invocation.global, &invocation.args),
        [cmd] if cmd == "touch-probe" => run_touch_probe(&invocation.global, &invocation.args),
        [cmd] if cmd == "tap" => run_direct_touch(&invocation.global, cmd, &invocation.args),
        [cmd] if cmd == "swipe" => run_direct_touch(&invocation.global, cmd, &invocation.args),
        [cmd] if cmd == "long-tap" => run_direct_touch(&invocation.global, cmd, &invocation.args),
        // #517 LOOK-2: one frame of an instance, now or until still, with a small JPEG of it.
        [cmd] if cmd == "look" => look::run_look(&invocation.global, &invocation.args),
        [cmd] if cmd == "key" => run_direct_input(&invocation.global, cmd, &invocation.args),
        [cmd] if cmd == "text" => run_direct_input(&invocation.global, cmd, &invocation.args),
        [cmd] if cmd == "capture" => run_capture(&invocation.global, &invocation.args),
        [cmd] if cmd == "detect" => env_detection::run_detect(&invocation.global, &invocation.args),
        [cmd] if cmd == "detect-page" => run_detect_page(&invocation.global, &invocation.args),
        [cmd] if cmd == "recognize" => run_recognize(&invocation.global, &invocation.args),
        [cmd] if cmd == "recognize-artifact" => {
            readonly_cli::run_recognize_artifact(&invocation.args)
        }
        [cmd] if cmd == "observe" => lab2_cli::run_observe(&invocation.global, &invocation.args),
        [cmd] if cmd == "replay" => {
            // Since 0.12.199: its switch takes no value from the next word but `true` or `false`.
            replay_cli::run_replay(
                &invocation.global,
                &FlagArgs::parse_switches(&invocation.args, &replay_cli::REPLAY_SWITCHES),
            )
        }
        [cmd] if cmd == "recognition-regression" => {
            recognition_regression::run_recognition_regression(
                &invocation.global,
                &FlagArgs::parse(&invocation.args)?,
            )
        }
        [cmd] if cmd == "do" => lab2_cli::run_do(&invocation.global, &invocation.args),
        [cmd] if cmd == "ensure" => lab2_cli::run_ensure(&invocation.global, &invocation.args),
        [cmd] if cmd == "wait" => lab2_cli::run_wait(&invocation.global, &invocation.args),
        [cmd] if cmd == "current-page" => run_current_page(&invocation.global, &invocation.args),
        [cmd] if cmd == "is-visible" => run_is_visible(&invocation.global, &invocation.args),
        [cmd] if cmd == "locate" => run_locate(&invocation.global, &invocation.args),
        [cmd] if cmd == "tap-target" => run_tap_target(&invocation.global, &invocation.args),
        [cmd] if cmd == "navigate" => run_navigate(&invocation.global, &invocation.args),
        [cmd] if cmd == "stream" => {
            runtime_stream_adapter::run_stream(&invocation.global, &invocation.args)
        }
        // Workflow #434 LAB-5G4c: `record draft` beside `session record`'s actions.
        [cmd] if cmd == "record" => record_draft::run_record(&invocation.global, &invocation.args),
        [cmd] if cmd == "explain" => run_explain_run(&invocation.args),
        // Workflow #434 CLI-COMP: the completion script of a shell, and the scripts' callback,
        // which `main` answers first on a line that begins with it; on any other line that
        // reaches the dispatch it answers its candidates as data.
        [cmd] if cmd == "completion" => cli_completion::run_completion(&invocation.args),
        [cmd] if cmd == "__complete" => cli_completion::run_callback(&invocation.args),
        // Workflow #434 LAB-2 (open point 7, the coordinator's ruling): actinglab's own user
        // configuration file, `config get|set` before, renamed so as not to take the operation
        // table's `config` words.
        [group, sub] if group == "user-config" => {
            run_config(sub, &invocation.global, &invocation.args)
        }
        [group, sub] if group == "env" => {
            env_detection::run_env(sub, &invocation.global, &invocation.args)
        }
        [group, sub] if group == "lab" => run_lab(sub, &invocation.global, &invocation.args),
        [group, sub] if group == "package" => {
            run_package(sub, &invocation.global, &invocation.args)
        }
        [group, sub] if group == "operation" => {
            run_operation(sub, &invocation.global, &invocation.args)
        }
        [group, sub] if group == "control" => {
            run_control(sub, &invocation.global, &invocation.args)
        }
        [group, sub] if group == "scheduling" => {
            scheduling_cli::run_scheduling(sub, &invocation.global, &invocation.args)
        }
        [group, sub] if group == "resource" => {
            run_resource(sub, &invocation.global, &invocation.args)
        }
        // Workflow #373 NAV-T: `standard-pack check --root <game root>`; ROUT-L RL-1a:
        // `standard-pack compose`; Workflow #464 P1: `standard-pack adopt`.
        [group, sub] if group == "standard-pack" => {
            standard_pack_cli::run_standard_pack(sub, &invocation.global, &invocation.args)
        }
        // Workflow #392 DA-L0: `layout probe`, offline, the operation table's row of those words.
        // Workflow #522 C: and `layout boxes`, whose picture `--dry-run` refuses.
        [group, sub] if group == "layout" => {
            layout_cli::run_layout(sub, &invocation.global, &invocation.args)
        }
        // The coordinator's rulings of 12-25 on the unknown screen: `unknown-screen probe`, offline.
        [group, sub] if group == "unknown-screen" => {
            unknown_screen_cli::run_unknown_screen(sub, &invocation.global, &invocation.args)
        }
        // The colors of one rectangle on saved frames: `color probe`, offline.
        [group, sub] if group == "color" => color_cli::run_color(sub, &invocation.args),
        // Realtime S5: a realtime takeover's pause now, its resume and a step of it.
        [group, sub] if group == "realtime" => {
            realtime::run_realtime(sub, &invocation.global, &invocation.args)
        }
        [group, sub] if group == "runtime" => {
            runtime_slice_cli::run(sub, &invocation.global, &invocation.args)
        }
        [group, sub] if group == "session" => {
            run_session(sub, &invocation.global, &invocation.args)
        }
        [group, sub] if group == "run" => {
            run_summary::dispatch(sub, &invocation.global, &invocation.args)
        }
        // Workflow #467 RPT-1: the placeholder `report export --last-error` is gone; `report
        // export` is the operation table's row, which the CLI module serves.
        _ => Err(CliError::usage(format!(
            "unknown actinglab command: {}",
            invocation.command.join(" ")
        ))),
    }
}

/// Workflow #336 PKG-S4 (option 丙, M-PKG §4.5): a package is named by its path only. The
/// retired package digest flags are refused by name, never ignored (FlagArgs accepts unknown
/// flags). `lab replay-evidence --expected-sha256` names an evidence archive's own SHA-256,
/// not a package's (M-PKG §1.3), and stays.
fn retired_digest_flag_gate(invocation: &Invocation) -> CliOutcome<()> {
    const RETIRED: [&str; 4] = [
        "--expected-sha256",
        "--package-ref",
        "--recovery-expected-sha256",
        "--recovery-package-ref",
    ];
    let evidence_archive = invocation.command.as_slice() == ["lab", "replay-evidence"];
    match invocation.args.iter().find(|arg| {
        RETIRED.contains(&arg.as_str()) && !(evidence_archive && arg.as_str() == RETIRED[0])
    }) {
        Some(flag) => Err(CliError::usage(format!(
            "{flag} is retired: a package is named by its path only"
        ))),
        None => Ok(()),
    }
}

/// The flags `do --capture --record` takes that no command line without `--record` takes:
/// `--tap-rect` (Workflow #336) and, #463 L1, the one-call form's mark request (a file or JSON
/// text) and its next frame (the wait and the file).
const RECORD_ONLY_FLAGS: [&str; 5] = [
    "--tap-rect",
    "--mark-request",
    "--mark-request-json",
    "--next-frame-after-ms",
    "--next-frame-out",
];

/// #463 S1-1: the flags `tap`, `swipe` and `long-tap` take with `--record` only: the wait before
/// the screen after the press and (#463 S1-2) how its captures repeat until the screen is still.
/// `--interval-ms`, which other commands take for their own, is refused only on these three
/// ([`PRESS_COMMANDS`]) and (the train of stage one, #463 S1-3) on `session app`, which takes the
/// four with `--record` for the screen after an application operation.
const PRESS_RECORD_ONLY_FLAGS: [&str; 4] = [
    "--after-ms",
    "--interval-ms",
    "--still-ms",
    "--still-max-ms",
];

/// #463 S1-2: the device commands that record a press with `--record`.
const PRESS_COMMANDS: [&str; 3] = ["tap", "swipe", "long-tap"];

/// Workflow #336: `--record` takes no value, never comes with `--state-dir`, and is accepted
/// only on `capture`, `observe --capture`, `do --capture`, (R24) `session app` /
/// `session instance app` with one of its four actions and (#463 S1-1) `tap`, `swipe` and
/// `long-tap`; `observe`, `do`, `session app` and the three device commands refuse it with
/// `--dry-run`. `--tap-rect` exists only with it, and so (#463 L1) do the flags of the one-call
/// form, [`RECORD_ONLY_FLAGS`], and (#463 S1-1) the wait of a recorded press and (#463 S1-2) its
/// captures after it, [`PRESS_RECORD_ONLY_FLAGS`], which (the train of stage one) a recorded
/// `session app` takes too: refused without `--record`, the refusal names the command that takes
/// them. FlagArgs accepts unknown flags, so without this gate they would be silently ignored.
fn record_flag_gate(invocation: &Invocation) -> CliOutcome<()> {
    // #517 LOOK-2: `look` parses its command line by its own read list (`look::LOOK_READS`), which
    // takes `--interval-ms`, `--still-ms` and `--still-max-ms` as its own and refuses every other
    // flag, `--record` and `--after-ms` among them.
    if matches!(invocation.command.as_slice(), [cmd] if cmd == look::LOOK_COMMAND) {
        return Ok(());
    }
    let args = &invocation.args;
    // #517 LOOK: `tap`, `swipe` and `long-tap` take the four with `--look` too, for the screen
    // after a plain press; `--look` and `--record` together are refused, before anything else.
    let press = matches!(
        invocation.command.as_slice(),
        [cmd] if PRESS_COMMANDS.contains(&cmd.as_str())
    );
    let look = press && args.iter().any(|arg| arg == look::LOOK);
    if look && args.iter().any(|arg| arg == "--record") {
        return Err(CliError::usage(format!(
            "{} and --record are not given together: a recorded press keeps its screens in the \
             recording, a look answers its screen after the press",
            look::LOOK
        ))
        .with_details(serde_json::json!({
            "argument": "look",
            "reason": "conflicting"
        })));
    }
    if !args.iter().any(|arg| arg == "--record") {
        // #412 Lab B-3 S2 (design §1.2): with `--operation`, `do` refuses `--tap-rect` itself,
        // naming it as `conflicting`, so this gate leaves that line to it. #463 L1: so are the
        // one-call form's mark request and next frame.
        if let Some(flag) = RECORD_ONLY_FLAGS
            .iter()
            .find(|flag| args.iter().any(|arg| arg == **flag))
            && !args.iter().any(|arg| arg == "--operation")
        {
            return Err(CliError::usage(format!(
                "{flag} is accepted only with do --capture --record"
            )));
        }
        // #517 LOOK: with `--look` the four are the look's (`look::LookRequest::of_press`).
        if look {
            return Ok(());
        }
        // The train of stage one: `session app` (and `session instance app`) take the four with
        // `--record` too (#463 S1-3), and the refusal names that command.
        let application = match invocation.command.as_slice() {
            [group, sub] if group == "session" && sub == "app" => true,
            [group, sub] if group == "session" && sub == "instance" => {
                args.first().is_some_and(|word| word == "app")
            }
            _ => false,
        };
        if let Some(flag) = PRESS_RECORD_ONLY_FLAGS
            .iter()
            .filter(|flag| press || application || **flag != "--interval-ms")
            .find(|flag| args.iter().any(|arg| arg == **flag))
        {
            let commands = if application {
                "session app <launch|restart|stop|force-stop> --record"
            } else {
                // #517 LOOK: or with `--look`, which takes the screen after a plain press.
                "tap, swipe or long-tap --record or --look"
            };
            return Err(
                CliError::usage(format!("{flag} is accepted only with {commands}")).with_details(
                    serde_json::json!({
                        "argument": flag.trim_start_matches("--").replace('-', "_"),
                        "reason": "record_only"
                    }),
                ),
            );
        }
        return Ok(());
    }
    if args
        .windows(2)
        .any(|pair| pair[0] == "--record" && !pair[1].starts_with("--"))
    {
        return Err(CliError::new(
            ErrorKind::UsageValidation,
            "record_flag_takes_no_value",
            "--record takes no value",
            &[],
        ));
    }
    if args.iter().any(|arg| arg == "--state-dir") {
        return Err(CliError::new(
            ErrorKind::UsageValidation,
            "record_state_dir_unsupported",
            "--record uses ACTINGLAB_SESSION_STATE_DIR or the default state root; \
             --state-dir is not accepted with it",
            &[],
        ));
    }
    let flags = FlagArgs::parse(args)?;
    let dry_run = invocation.global.dry_run || flags.bool("--dry-run");
    let capture = !flags.bool("--diagnose") && flags.positionals.is_empty();
    // `session app --record` sends the operation; there is no dry run of it.
    let application = |positionals: &[String]| {
        !dry_run
            && matches!(positionals, [verb]
                if matches!(verb.as_str(), "launch" | "restart" | "stop" | "force-stop"))
    };
    let supported = match invocation.command.as_slice() {
        [cmd] if cmd == "capture" => capture,
        [group, sub] if group == "session" && sub == "capture" => capture,
        [cmd] if cmd == "observe" => {
            flags.bool("--capture") && !dry_run && flags.optional("--scene").is_none()
        }
        // Workflow #390 LAB-2: `--swipe` executes the step's declared drag.
        [cmd] if cmd == "do" => {
            flags.bool("--capture")
                && !dry_run
                && flags.optional("--scene").is_none()
                && flags.positionals.is_empty()
        }
        [group, sub] if group == "session" && sub == "app" => {
            application(flags.positionals.as_slice())
        }
        [group, sub] if group == "session" && sub == "instance" => {
            flags.positionals.first().is_some_and(|word| word == "app")
                && application(&flags.positionals[1..])
        }
        // #463 S1-1: a press recorded by the command that makes it; it has no dry run.
        [cmd] if matches!(cmd.as_str(), "tap" | "swipe" | "long-tap") => !dry_run,
        _ => false,
    };
    if !supported {
        return Err(CliError::new(
            ErrorKind::UsageValidation,
            "record_flag_unsupported",
            format!(
                "--record is accepted only on capture, observe --capture, do --capture with a \
                 point, rectangle or swipe input, session app|session instance app \
                 <launch|restart|stop|force-stop>, and tap, swipe and long-tap, never with \
                 --dry-run on observe, do, session app, tap, swipe or long-tap; not on {}",
                invocation.command_name
            ),
            &[],
        ));
    }
    Ok(())
}

use cli_result::human_summary;

#[cfg(test)]
#[allow(dead_code)]
#[path = "tests/legacy_local_ledger_reader.rs"]
mod legacy_local_ledger_reader;

fn run_session(sub: &str, global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    match sub {
        "status" => run_session_status(global, args),
        "throat-policy" => run_session_throat_policy(global, args),
        "capture-policy" => run_session_capture_policy(global, args),
        "record-policy" => run_session_record_policy(global, args),
        "self-heal-policy" => run_session_self_heal_policy(global, args),
        "contract" => run_session_contract(global, args),
        "api" => run_session_api(global, args),
        "transport" => run_session_transport(global, args),
        "monitor-policy" => run_session_monitor_policy(global, args),
        "instance" => run_session_instance(global, args),
        "app" => run_session_app_or_recorded(global, args),
        // #402 HS-L: one ConfigureSettings of the instance's backend keys, on the Lab channel.
        "backend" => session_backend::run_session_backend(global, args),
        "capture" => run_capture(global, args),
        "stream" => runtime_stream_adapter::run_stream(global, args),
        "recover" => run_session_recover(global, args),
        "record" => run_session_record(global, args),
        // Workflow #434 LAB-2: the retired session words (bootstrap, request, daemon, lease and
        // the rest) are gone; they are unknown session commands now.
        _ => Err(CliError::usage(format!("unknown session command: {sub}"))),
    }
}

#[cfg(test)]
mod tests;

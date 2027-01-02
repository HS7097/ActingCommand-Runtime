// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #434 LAB-5B2 (register §1.287, "Slice LAB-5B2"): the kinds of the planned rows of the
//! debugging and authoring modules, and, for each strict row, what its own command accepts, read
//! from the constants its check uses. Workflow #434 LAB-5B3 ("Slice LAB-5B3"): for each row whose
//! command reads its flags by name, what it reads, from its read list. Workflow #434 LAB-5B4
//! ("Slice LAB-5B4"): those commands parse their command line by their read list, so that every
//! own command of the two modules refuses a flag it does not read; none ignores one.
//!
//! - **Strict** ([`STRICT_ROWS`]): actinglab's own command checks the flags of its command line
//!   against lists in code, each list one named constant beside the command that its check uses.
//!   [`accepted`] gives the options, the switches and the positionals the code checks.
//! - **Strict by its read list** ([`READ_LIST_ROWS`], the rows that were lenient until LAB-5B4):
//!   the own command parses its command line by the read list it declares
//!   (`flag_args::FlagArgs::parse_reading`), which refuses a flag or a positional the list does
//!   not hold; [`reads`] gives its options, switches and refused flags and its positionals.
//! - **Table-driven** ([`TABLE_DRIVEN_ROWS`]): what reaches the code is the row's declared words.
//! - **No command** ([`NO_COMMAND_ROWS`]): no command of actinglab serves the row yet.
//!
//! Beside the four kinds (Workflow #434 LAB-5F fix 1), [`CORE_STRICT_ROWS`]: rows of the core
//! module that actinglab's own command serves, checked against lists in code as the strict rows
//! are (`standard-pack check`).
//!
//! The test `gate_434_lab5b2` holds each strict row and each row of [`CORE_STRICT_ROWS`] equal to
//! what its command accepts, in both directions, and every planned row of the two modules in
//! exactly one kind; `gate_434_lab5b3` holds each row of [`READ_LIST_ROWS`] equal to its command's
//! read list, in both directions. Only the tests and the test-only recording of `flag_args` read
//! this register, so it is built for the tests only.
//!
//! Workflow #434 LAB-5B5 ("Slice LAB-5B5"): the census of every command of the inventory, each in
//! one group ([`REFUSING_COMMANDS`], [`TABLE_COMMANDS`], [`WORK_LIST`], [`NO_WORD_COMMANDS`]), and
//! for each command of the work list the read lists its command line is parsed by since the
//! slice; `gate_434_lab5b5` holds the census to the inventory and the lists to their commands.
//!
//! Workflow #434 LAB-5B1 ("Slice LAB-5B1"): the table-driven rows. Those `lab_ops::core_ops`
//! serves have their constants in `lab_ops::core_reads`; the rows whose command line reaches an
//! own command as their declared words are [`DECLARED_ROWS`]. `gate_434_lab5b1` holds the latter to
//! their commands' read lists and every planned core row, and every table-driven row, in exactly
//! one list.

use crate::commands::{
    capabilities, device_commands, navigation_recovery, session_contracts, session_record,
    session_transport,
};
use crate::flag_args::reads::FlagReads;
use crate::resource_runtime_support::resource_declarations;
use crate::{
    cli_information, drive_cli, env_detection, lab_package_control, lab_run, lab2_cli, layout_cli,
    list_check_cli, maa_task_graph, package_build, package_cli, package_tool, readonly_cli,
    recognition_regression, replay_cli, resource_restore, resource_runtime_support,
    resource_verify, runtime_debug, runtime_session_adapter, runtime_stream_adapter,
    scheduling_cli, session_management, signature_cli, standard_pack_cli,
};

/// The strict rows: [`accepted`] answers for each of them and, beside them, for the rows of
/// [`CORE_STRICT_ROWS`] only. Workflow #464 P2: `standard-pack build`, checked against its list
/// as `resource verify` is. Workflow #463 S3-14: `standard-pack status`, against its list. #463
/// RC-1: `resource regression` the same. #463 SEL-F: `package fix-select`, as `package edit`.
/// Workflow #503 LIST-A3: `package list-check`, against its list as `replay` is.
pub(crate) const STRICT_ROWS: [&str; 38] = [
    "tap",
    "swipe",
    "long-tap",
    "key",
    "text",
    "do",
    "ensure",
    "wait",
    "watch",
    "signatures register",
    "signatures match",
    "signatures retire",
    "unpin",
    "observe",
    "record mark",
    "record stop",
    "package check",
    "package preflight",
    "package loading",
    "package fmt",
    "package edit",
    // #463 SEL-F.
    "package fix-select",
    // Workflow #503 LIST-A3.
    "package list-check",
    "resource catalog",
    "resource validate",
    "resource verify",
    // #463 RC-1.
    "resource regression",
    "resource restore",
    "standard-pack compose",
    "standard-pack build",
    // Workflow #464 P1.
    "standard-pack adopt",
    // Workflow #463 S3-10.
    "standard-pack trial",
    // Workflow #463 S3-14.
    "standard-pack status",
    // Workflow #477 PC-1.
    "standard-pack catalog",
    "scheduling compile",
    "scheduling timeline",
    "regression",
    "replay",
];

/// The rows whose own command reads its flags by name from the read list it declares (slice B3),
/// which `gate_434_lab5b3` holds equal to its row ([`reads`]). Until slice B4 they were the lenient
/// rows: their command ignored a flag it did not read. Since B4 each parses its command line by
/// its list (`FlagArgs::parse_reading`) and refuses a flag or a positional the list does not hold,
/// so they are strict too, by their list; no row of the two modules is lenient. Workflow #434
/// LAB-5G4c: `record draft`, whose command that slice built, parsed by its list from the start.
/// Workflow #449 REC-ARCH: `record archive` and `record reopen` the same. #463 S2-1: `record
/// ready` too. #463 S2-13: and `record frames`. #463 S2-2: and `record review`. Workflow #392
/// DA-L0: and `layout probe`, parsed by its list from the start. #517 LOOK-2: and `look`, the
/// same. Realtime S5: and `realtime pause`, `realtime resume` and `realtime step`, the same.
/// Workflow #522 C: and `layout boxes`, the same. The offline trial of an unknown screen: and
/// `unknown-screen probe`, the same. And `color probe`, the same.
pub(crate) const READ_LIST_ROWS: [&str; 38] = [
    "touch-probe",
    "recover",
    "tap-target",
    "navigate",
    "debug-package",
    "export-evidence",
    "recognize-artifact",
    "record start",
    "record status",
    "record candidates",
    "record amend",
    "record step",
    "record draft",
    "record archive",
    "record reopen",
    "record ready",
    "record frames",
    "record review",
    "package validate",
    "package inspect",
    "package bundle",
    "resource compile-maa",
    "operation validate",
    "operation inspect",
    "operation explain",
    "recognize",
    "detect-page",
    "current-page",
    "is-visible",
    "locate",
    "layout probe",
    "layout boxes",
    "unknown-screen probe",
    "color probe",
    "look",
    "realtime pause",
    "realtime resume",
    "realtime step",
];

/// The table-driven rows: the row's declared words are what reaches the code. The CLI module
/// serves `run start`, `run stop`, `reset`, `drill`, (#517 TAKEOVER) `takeover` and `handback`,
/// (Realtime S4) `takeover mode` and (the console's live view's probes) `live-view probe` and
/// `live-view control` itself (`core_ops`); `user-config` and `user-config set` reach actinglab's
/// own `user-config get|set` as the row's declared positionals only (`engine::Line::Declared`).
/// Slice B1 ties the names their code reads to their rows.
pub(crate) const TABLE_DRIVEN_ROWS: [&str; 11] = [
    "run start",
    "run stop",
    "reset",
    "drill",
    "takeover",
    "handback",
    "takeover mode",
    "live-view probe",
    "live-view control",
    "user-config",
    "user-config set",
];

/// The rows no command of actinglab serves yet: none since Workflow #434 LAB-5G4c, which built
/// `record draft`'s command (MCP's `ac_binding_draft` before; a row of [`READ_LIST_ROWS`] now).
pub(crate) const NO_COMMAND_ROWS: [&str; 0] = [];

/// Workflow #434 LAB-5F fix 1: the rows of the core module that actinglab's own command serves
/// and that are held equal to it as the strict rows are, [`accepted`] answering for them:
/// `standard-pack check`, a core row since the coordinator's ruling of 2026-11-11 (the rescue
/// module's `place` runs it as its post-check). Not one of the four kinds, which are the
/// debugging and authoring modules'. `app launch|restart|stop`, core rows actinglab's own
/// `session app` serves, are slice B1's ([`DECLARED_ROWS`]). Workflow #464 P3: and `standard-pack
/// ready`, a core row that reads a game root as `standard-pack check` does. Workflow #463 V3: and
/// `package variables`, a core row that reads one package's control declaration, which needs no
/// Runtime.
pub(crate) const CORE_STRICT_ROWS: [&str; 3] = [
    "standard-pack check",
    "standard-pack ready",
    "package variables",
];

/// Workflow #434 LAB-5B1 (register §1.287, "Slice LAB-5B1"): the rows whose command line reaches
/// actinglab's own command as the row's declared words only (`engine::Line::Declared`), each with
/// the read list that command's line is parsed by (Workflow #434 LAB-5B5): the core rows `app
/// launch|restart|stop` (`session app <action>`) and the table-driven rows `user-config` and
/// `user-config set` (`user-config get|set`). The other table-driven rows and the core rows
/// `lab_ops::core_ops` serves have their constants in `lab_ops::core_reads`. `gate_434_lab5b1`
/// holds each row here equal to its list, but [`DECLARED_EXCEPTIONS`].
pub(crate) const DECLARED_ROWS: [(&str, &FlagReads); 5] = [
    ("app launch", &session_management::SESSION_APP_READS),
    ("app restart", &session_management::SESSION_APP_READS),
    ("app stop", &session_management::SESSION_APP_READS),
    ("user-config", &cli_information::USER_CONFIG_GET_READS),
    ("user-config set", &cli_information::USER_CONFIG_SET_READS),
];

/// Workflow #434 LAB-5B1: the flags a list of [`DECLARED_ROWS`] reads that its rows do not declare,
/// by design, each with its reason (the list's row, the flag, why). #463 S1-3: none; the rows `app
/// launch|restart|stop` declare `record` and the waits of the screen after the operation, which
/// replaces the one exception, `session app`'s `--record` (Workflow #434 LAB-5C, L5C-7).
pub(crate) const DECLARED_EXCEPTIONS: [(&str, &str, &str); 0] = [];

/// How many positional words a command checks it is given: at least `least`, at most `most`
/// (`None`: it checks no most).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Positionals {
    pub(crate) least: usize,
    pub(crate) most: Option<usize>,
}

impl Positionals {
    /// Exactly `count` positional words.
    const fn exactly(count: usize) -> Self {
        Self {
            least: count,
            most: Some(count),
        }
    }

    /// Workflow #434 LAB-5B4: the positionals `names` (as `FlagReads::positionals` names them),
    /// each of which may be absent: none at least, at most as many as named.
    const fn of(names: &[&str]) -> Self {
        Self {
            least: 0,
            most: Some(names.len()),
        }
    }
}

/// What the own command of a strict row accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Accepted {
    /// The flags that take a value, as the command line writes them (`--name-with-dashes`).
    pub(crate) options: Vec<&'static str>,
    /// The flags that take none.
    pub(crate) switches: Vec<&'static str>,
    /// The flags the command also reads in place of a positional the row declares (`do --target`
    /// for `do <target>`).
    pub(crate) for_positionals: &'static [&'static str],
    /// Workflow #434 LAB-5B4: the option whose value the command also takes as its first
    /// positional word, which the row does not declare (`ensure <page>` and `wait <page>` for
    /// `--page`).
    pub(crate) first_positional: Option<&'static str>,
    /// The positional words the command checks.
    pub(crate) positionals: Positionals,
}

/// What a command accepts whose flags are `flags` (the union of the constants its check uses,
/// each flag once), of which those in `without_value` take no value.
fn from_lists(
    flags: impl IntoIterator<Item = &'static str>,
    without_value: &[&str],
    positionals: Positionals,
) -> Accepted {
    let mut options = Vec::new();
    let mut switches = Vec::new();
    for flag in flags {
        let list = if without_value.contains(&flag) {
            &mut switches
        } else {
            &mut options
        };
        if !list.contains(&flag) {
            list.push(flag);
        }
    }
    Accepted {
        options,
        switches,
        for_positionals: &[],
        first_positional: None,
        positionals,
    }
}

/// What the own command of the strict row `row` (or of a row of [`CORE_STRICT_ROWS`]) accepts,
/// from the constants its check uses; `None` for every other row. For `observe`, `do`, `ensure`
/// and `wait`, whose flags depend on the path the command line takes, the union of their paths'
/// lists. Workflow #434 LAB-5B4: the switches of the commands that have them are the code's
/// constants (`lab2_cli::LAB2_SWITCHES`, `session_record::RECORD_MARK_SWITCHES` and
/// `RECORD_STOP_SWITCHES`, `package_tool::FMT_SWITCHES`, `package_build::LOADING_SWITCHES`), which
/// their parse reads (`FlagArgs::parse_switches`); and the commands that checked no count of
/// positionals check the ones they read (`observe`, `do`, `ensure`, `wait`, `package preflight`,
/// `resource catalog`, `resource validate`).
pub(crate) fn accepted(row: &str) -> Option<Accepted> {
    let none = Positionals::exactly(0);
    Some(match row {
        // #463 S1-1: `--record` a switch, `--after-ms` an option.
        "tap" => from_lists(
            device_commands::DIRECT_TOUCH_FLAGS,
            &device_commands::DIRECT_TOUCH_SWITCHES,
            Positionals::exactly(2),
        ),
        "swipe" => from_lists(
            device_commands::DIRECT_TOUCH_FLAGS,
            &device_commands::DIRECT_TOUCH_SWITCHES,
            Positionals::exactly(5),
        ),
        "long-tap" => from_lists(
            device_commands::DIRECT_TOUCH_FLAGS,
            &device_commands::DIRECT_TOUCH_SWITCHES,
            Positionals::exactly(3),
        ),
        // Since 0.12.195: `--resume-first` a switch, `--run-ms` an option, as the three above.
        "key" => from_lists(
            device_commands::DIRECT_KEY_FLAGS,
            &device_commands::DIRECT_KEY_SWITCHES,
            Positionals::exactly(1),
        ),
        "text" => from_lists(
            device_commands::DIRECT_INPUT_FLAGS,
            &[],
            Positionals {
                least: 1,
                most: None,
            },
        ),
        // Workflow #434 LAB-5B4: each verb checks the positionals it reads (`*_POSITIONALS`).
        "observe" | "do" | "ensure" | "wait" => {
            let positionals: &[&str] = match row {
                "observe" => &lab2_cli::OBSERVE_POSITIONALS,
                "do" => &lab2_cli::DO_POSITIONALS,
                "ensure" => &lab2_cli::ENSURE_POSITIONALS,
                _ => &lab2_cli::WAIT_POSITIONALS,
            };
            let mut verb = from_lists(
                lab2_cli::verb_reads(row)?,
                &lab2_cli::LAB2_SWITCHES,
                Positionals::of(positionals),
            );
            match row {
                "do" => verb.for_positionals = &["--target"],
                "ensure" | "wait" => verb.first_positional = Some("--page"),
                _ => {}
            }
            verb
        }
        "watch" => from_lists(
            runtime_debug::WATCH_QUERY_FLAGS
                .iter()
                .map(|(flag, _)| *flag)
                .chain(runtime_debug::WATCH_CURSOR_FLAGS),
            &[],
            none,
        ),
        "signatures register" => from_lists(signature_cli::options("register"), &[], none),
        "signatures match" => from_lists(signature_cli::options("match"), &[], none),
        "signatures retire" => from_lists(signature_cli::options("retire"), &[], none),
        "unpin" => from_lists(runtime_debug::UNPIN_FLAGS, &[], none),
        "record mark" => from_lists(
            session_record::RECORD_MARK_SHORTCUT_FLAGS
                .iter()
                .copied()
                .chain(session_record::RECORD_MARK_REQUEST_FLAGS),
            &session_record::RECORD_MARK_SWITCHES,
            none,
        ),
        "record stop" => from_lists(
            session_record::RECORD_STOP_FLAGS.iter().copied(),
            &session_record::RECORD_STOP_SWITCHES,
            none,
        ),
        "package check" => from_lists(package_cli::CHECK_FLAGS, &[], none),
        // Workflow #434 LAB-5B4: these three check the positionals they read too: none.
        "package preflight" => from_lists(
            package_cli::PREFLIGHT_FLAGS,
            &[],
            Positionals::of(&package_cli::PREFLIGHT_POSITIONALS),
        ),
        "package loading" => from_lists(
            package_build::LOADING_FLAGS,
            &package_build::LOADING_SWITCHES,
            none,
        ),
        "package fmt" => from_lists(
            package_tool::FMT_FLAGS.iter().copied(),
            &package_tool::FMT_SWITCHES,
            none,
        ),
        "package edit" => from_lists(package_tool::EDIT_FLAGS.iter().copied(), &[], none),
        // #463 SEL-F.
        "package fix-select" => {
            from_lists(package_tool::FIX_SELECT_FLAGS.iter().copied(), &[], none)
        }
        // Workflow #503 LIST-A3.
        "package list-check" => from_lists(
            list_check_cli::LIST_CHECK_FLAGS,
            &list_check_cli::LIST_CHECK_SWITCHES,
            none,
        ),
        "resource catalog" => from_lists(
            resource_runtime_support::CATALOG_FLAGS,
            &[],
            Positionals::of(&resource_runtime_support::CATALOG_POSITIONALS),
        ),
        "resource validate" => from_lists(
            resource_declarations::VALIDATE_FLAGS,
            &[],
            Positionals::of(&resource_declarations::VALIDATE_POSITIONALS),
        ),
        "resource verify" => from_lists(resource_verify::FLAGS, &[], none),
        // #463 RC-1: its game is actinglab's global `--game`.
        "resource regression" => from_lists(
            resource_verify::regression::REGRESSION_FLAGS,
            &resource_verify::regression::REGRESSION_SWITCHES,
            none,
        ),
        "resource restore" => from_lists(resource_restore::RESTORE_FLAGS, &[], none),
        "standard-pack check" => from_lists(standard_pack_cli::CHECK_FLAGS, &[], none),
        // Workflow #463 V3.
        "package variables" => from_lists(package_cli::VARIABLES_FLAGS, &[], none),
        "standard-pack compose" => from_lists(standard_pack_cli::COMPOSE_FLAGS, &[], none),
        // Workflow #464 P2.
        "standard-pack build" => from_lists(resource_verify::BUILD_FLAGS, &[], none),
        "standard-pack adopt" => from_lists(
            standard_pack_cli::ADOPT_FLAGS,
            &standard_pack_cli::ADOPT_SWITCHES,
            none,
        ),
        // Workflow #464 P3.
        "standard-pack ready" => from_lists(standard_pack_cli::READY_FLAGS, &[], none),
        // Workflow #463 S3-10: its instance is actinglab's global `--instance`.
        "standard-pack trial" => from_lists(
            standard_pack_cli::TRIAL_FLAGS,
            &standard_pack_cli::TRIAL_SWITCHES,
            none,
        ),
        // Workflow #463 S3-14. Workflow #463 S3-15a: and its switch `--installation`.
        "standard-pack status" => from_lists(
            standard_pack_cli::STATUS_FLAGS,
            &standard_pack_cli::STATUS_SWITCHES,
            none,
        ),
        // Workflow #477 PC-1.
        "standard-pack catalog" => from_lists(
            standard_pack_cli::CATALOG_FLAGS,
            &standard_pack_cli::CATALOG_SWITCHES,
            none,
        ),
        "scheduling compile" => from_lists(scheduling_cli::COMPILE_FLAGS, &[], none),
        "scheduling timeline" => from_lists(scheduling_cli::TIMELINE_FLAGS, &[], none),
        "regression" => from_lists(recognition_regression::REGRESSION_FLAGS, &[], none),
        "replay" => from_lists(replay_cli::REPLAY_FLAGS, &replay_cli::REPLAY_SWITCHES, none),
        _ => return None,
    })
}

/// Workflow #434 LAB-5B3: what the own command of a row of [`READ_LIST_ROWS`] reads, from its
/// read list.
#[derive(Debug)]
pub(crate) struct Reads {
    /// The command's read list, which its command line is parsed by (since LAB-5B4) and its test
    /// builds hold its reads to.
    pub(crate) list: &'static FlagReads,
    /// The flags it reads for their value, as the command line writes them.
    pub(crate) options: Vec<&'static str>,
    /// The flags it reads as switches.
    pub(crate) switches: Vec<&'static str>,
    /// The flags it reads only to refuse them.
    pub(crate) refused: Vec<&'static str>,
    /// The option whose value the command also takes as its first positional word, when the
    /// option is not given (`tap-target <target>` for `--target`).
    pub(crate) first_positional: Option<&'static str>,
    /// The positional words the command checks it is given: since LAB-5B4 those its list names
    /// (`FlagReads::positionals`), each of which may be absent.
    pub(crate) positionals: Positionals,
}

/// What the own command of the row `row` of [`READ_LIST_ROWS`] reads, from its read list; `None`
/// for every other row. Beside the list: the option the first positional stands in for.
pub(crate) fn reads(row: &str) -> Option<Reads> {
    let (list, first_positional): (&'static FlagReads, _) = match row {
        "touch-probe" => (&device_commands::TOUCH_PROBE_READS, None),
        "recover" => (&navigation_recovery::RECOVER_READS, None),
        "tap-target" => (&drive_cli::TAP_TARGET_READS, Some("--target")),
        "navigate" => (&drive_cli::NAVIGATE_READS, None),
        "debug-package" => (&runtime_debug::DEBUG_PACKAGE_READS, None),
        "export-evidence" => (&runtime_debug::EXPORT_EVIDENCE_READS, None),
        "recognize-artifact" => (&readonly_cli::RECOGNIZE_ARTIFACT_READS, None),
        "record start" => (&session_record::RECORD_START_READS, None),
        "record status" => (&session_record::RECORD_STATUS_READS, None),
        "record candidates" => (&session_record::RECORD_CANDIDATES_READS, Some("--step-id")),
        "record amend" => (&session_record::RECORD_AMEND_READS, Some("--step-id")),
        "record step" => (&session_record::RECORD_STEP_READS, None),
        "record draft" => (&crate::record_draft::RECORD_DRAFT_READS, None),
        "record archive" => (&session_record::RECORD_ARCHIVE_READS, None),
        "record reopen" => (&session_record::RECORD_REOPEN_READS, None),
        "record ready" => (&session_record::RECORD_READY_READS, None),
        "record frames" => (&session_record::RECORD_FRAMES_READS, None),
        "record review" => (&session_record::RECORD_REVIEW_READS, None),
        "package validate" => (&package_cli::VALIDATE_READS, None),
        "package inspect" => (&lab_package_control::INSPECT_READS, None),
        "package bundle" => (&package_build::BUNDLE_READS, None),
        "resource compile-maa" => (&maa_task_graph::COMPILE_MAA_READS, None),
        "operation validate" => (&lab_package_control::OPERATION_VALIDATE_READS, None),
        "operation inspect" => (&lab_package_control::OPERATION_INSPECT_READS, None),
        "operation explain" => (&lab_package_control::OPERATION_EXPLAIN_READS, None),
        "recognize" => (&readonly_cli::RECOGNIZE_READS, None),
        "detect-page" => (&readonly_cli::DETECT_PAGE_READS, None),
        "current-page" => (&readonly_cli::CURRENT_PAGE_READS, None),
        "is-visible" => (&readonly_cli::IS_VISIBLE_READS, Some("--target")),
        "locate" => (&navigation_recovery::LOCATE_READS, Some("--template")),
        // Workflow #392 DA-L0.
        "layout probe" => (&layout_cli::LAYOUT_PROBE_READS, None),
        // Workflow #522 C.
        "layout boxes" => (&layout_cli::LAYOUT_BOXES_READS, None),
        // The offline trial of an unknown screen: its server is actinglab's global `--server`.
        "unknown-screen probe" => (&crate::unknown_screen_cli::UNKNOWN_SCREEN_PROBE_READS, None),
        "color probe" => (&crate::color_cli::COLOR_PROBE_READS, None),
        // #517 LOOK-2.
        "look" => (&crate::look::LOOK_READS, None),
        // Realtime S5.
        "realtime pause" => (&crate::realtime::REALTIME_PAUSE_READS, None),
        "realtime resume" => (&crate::realtime::REALTIME_RESUME_READS, None),
        "realtime step" => (&crate::realtime::REALTIME_STEP_READS, None),
        _ => return None,
    };
    Some(Reads {
        list,
        options: list.options(),
        switches: list.switches(),
        refused: list.refused(),
        first_positional,
        positionals: Positionals::of(list.positionals),
    })
}

/// Workflow #434 LAB-5B4: the read lists of actinglab's own commands that are no row of the
/// operation table and read their flags by name: `run list`, `capture` (`session capture` too),
/// `lab receipt` and `lab evidence`, each parsed by its list as the rows of [`READ_LIST_ROWS`].
pub(crate) const UNROWED_READS: [&FlagReads; 4] = [
    &crate::run_summary::RUN_LIST_READS,
    &device_commands::CAPTURE_READS,
    &lab2_cli::RECEIPT_READS,
    &lab2_cli::EVIDENCE_READS,
];

/// Workflow #434 LAB-5B5 (register §1.287, "Slice LAB-5B5"): the census of actinglab's own
/// commands, every word of the command inventory (`ratchet/actinglab_commands.json`, the commands
/// of `execute`) in exactly one of four groups, as main had them before the slice. Group (a): the
/// commands that already refused every flag and word they do not read: by a read list or a strict
/// list (LAB-5B2, LAB-5B4), or by their own check (`schema`, whose words are the kind it names;
/// `package dry-run`, `runtime reset|observe`, `run summary` and `session backend`, each against
/// its own list; `record` and `session record`, whose actions are LAB-5B4's). Workflow #434
/// CLI-COMP (register §1.318): `completion`, parsed by its read list, and `__complete`, the
/// completion scripts' callback, which reads every word of its line (its options, the index, the
/// typed words in their form) and answers a line it cannot read with no candidate, ignoring none.
/// Workflow #464 P2: `standard-pack build`, against its strict list. Workflow #463 S3-14:
/// `standard-pack status`, against its strict list. #463 RC-1: `resource regression` the same.
/// Workflow #392 DA-L0: `layout probe`, by its read list. #463 SEL-F: `package fix-select`, against
/// its strict list. Workflow #503 LIST-A3: `package list-check`, against its strict list. #517
/// LOOK-2: `look`, by its read list. Realtime S5: `realtime pause`, `realtime resume` and
/// `realtime step`, each by its read list. Workflow #522 C: `layout boxes`, by its read list. The
/// offline trial of an unknown screen: `unknown-screen probe`, by its read list. And `color probe`, by
/// its read list.
pub(crate) const REFUSING_COMMANDS: [&str; 79] = [
    "schema",
    "touch-probe",
    "tap",
    "swipe",
    "long-tap",
    "look",
    "key",
    "text",
    "capture",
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
    "record",
    "lab signatures",
    "lab debug-package",
    "lab watch",
    "lab unpin",
    "lab export-evidence",
    "lab receipt",
    "lab evidence",
    "package validate",
    "package preflight",
    "package check",
    "package dry-run",
    "package inspect",
    "package bundle",
    "package loading",
    "package fmt",
    "package edit",
    // Workflow #463 V3: refuses every flag but `--package` and any positional, as `check` does.
    "package variables",
    // #463 SEL-F: refuses every flag off its strict list and any positional, as `edit` does.
    "package fix-select",
    // Workflow #503 LIST-A3: refuses every flag off its strict list and any positional.
    "package list-check",
    "operation validate",
    "operation inspect",
    "operation explain",
    "scheduling compile",
    "scheduling timeline",
    "resource restore",
    "resource validate",
    "resource compile-maa",
    "resource catalog",
    "resource verify",
    // #463 RC-1: refuses every flag off its strict list and any positional.
    "resource regression",
    "standard-pack check",
    "standard-pack compose",
    "standard-pack build",
    "standard-pack adopt",
    // Workflow #464 P3: refuses every flag but `--root` and any positional, as `check` does.
    "standard-pack ready",
    // Workflow #463 S3-10: refuses every flag off its list and any positional.
    "standard-pack trial",
    // Workflow #463 S3-14: refuses every flag off its list and any positional.
    "standard-pack status",
    // Workflow #477 PC-1: refuses every flag but `--root` and `--plan` and any positional.
    "standard-pack catalog",
    // Workflow #392 DA-L0: refuses every flag off its read list and any positional.
    "layout probe",
    // Workflow #522 C: the same.
    "layout boxes",
    // The offline trial of an unknown screen: the same.
    "unknown-screen probe",
    "color probe",
    // Realtime S5: each refuses every flag off its read list and any positional.
    "realtime pause",
    "realtime resume",
    "realtime step",
    "runtime reset",
    "runtime observe",
    "session backend",
    "session capture",
    "session recover",
    "session record",
    "run list",
    "run summary",
    "completion",
    "__complete",
];

/// Workflow #434 LAB-5B5: group (b), the commands of the inventory the CLI module serves from the
/// table, whose words are the row's: none. The table-driven rows' commands (`run start`, `run
/// stop`, `reset`, `drill`) are no command of the inventory, and `user-config get|set`, which the
/// rows `user-config` and `user-config set` reach with their declared words, are reached in their
/// own words too, where they ignored a further word: group (c).
pub(crate) const TABLE_COMMANDS: [&str; 0] = [];

/// One command of [`WORK_LIST`]: its words in the inventory, and the read lists its command line
/// is parsed by (more than one where its first word chooses the list).
pub(crate) type CommandReads = (&'static str, &'static [&'static FlagReads]);

/// Workflow #434 LAB-5B5: group (c), this slice's work list: the commands that read their flags
/// by name (or their words by position) and ignored the rest, each with the read lists its command
/// line is parsed by since the slice (`FlagArgs::parse_reading`), which refuse a flag or a word
/// the list does not hold, as LAB-5B4's.
pub(crate) const WORK_LIST: [CommandReads; 37] = [
    ("help", &[&cli_information::HELP_READS]),
    ("version", &[&cli_information::VERSION_READS]),
    ("paths", &[&cli_information::PATHS_READS]),
    ("capabilities", &[&capabilities::CAPABILITIES_READS]),
    ("doctor", &[&cli_information::DOCTOR_READS]),
    ("list", &[&cli_information::LIST_READS]),
    ("detect", &[&env_detection::DETECT_READS]),
    ("stream", &[&runtime_stream_adapter::STREAM_READS]),
    ("explain", &[&resource_runtime_support::EXPLAIN_READS]),
    (
        "user-config get",
        &[&cli_information::USER_CONFIG_GET_READS],
    ),
    (
        "user-config set",
        &[&cli_information::USER_CONFIG_SET_READS],
    ),
    ("env resolve", &[&env_detection::ENV_RESOLVE_READS]),
    ("env status", &[&env_detection::ENV_STATUS_READS]),
    ("lab run", &[&lab_run::LAB_RUN_READS]),
    ("lab validate", &[&lab_run::LAB_VALIDATE_READS]),
    (
        "lab replay-evidence",
        &[&runtime_debug::REPLAY_EVIDENCE_READS],
    ),
    (
        "lab status",
        &[&runtime_session_adapter::SESSION_STATUS_READS],
    ),
    (
        "lab vendor-stdio-selftest",
        &[&lab_package_control::VENDOR_STDIO_SELFTEST_READS],
    ),
    ("package run", &[&lab_package_control::PACKAGE_RUN_READS]),
    (
        "control inspect",
        &[&lab_package_control::CONTROL_INSPECT_READS],
    ),
    (
        "control verify",
        &[&lab_package_control::CONTROL_VERIFY_READS],
    ),
    (
        "control probe-click",
        &[&lab_package_control::CONTROL_PROBE_CLICK_READS],
    ),
    ("control diff", &[&lab_package_control::CONTROL_DIFF_READS]),
    (
        "session status",
        &[&runtime_session_adapter::SESSION_STATUS_READS],
    ),
    (
        "session throat-policy",
        &[&session_contracts::SESSION_THROAT_POLICY_READS],
    ),
    (
        "session capture-policy",
        &[&session_contracts::SESSION_CAPTURE_POLICY_READS],
    ),
    (
        "session record-policy",
        &[&session_contracts::SESSION_RECORD_POLICY_READS],
    ),
    (
        "session self-heal-policy",
        &[&session_contracts::SESSION_SELF_HEAL_POLICY_READS],
    ),
    (
        "session contract",
        &[&session_contracts::SESSION_CONTRACT_READS],
    ),
    ("session api", &[&session_contracts::SESSION_API_READS]),
    (
        "session transport",
        &[&session_transport::SESSION_TRANSPORT_READS],
    ),
    (
        "session monitor-policy",
        &[
            &runtime_session_adapter::MONITOR_POLICY_STATUS_READS,
            &runtime_session_adapter::MONITOR_POLICY_SET_READS,
            &runtime_session_adapter::MONITOR_POLICY_CLEAR_READS,
        ],
    ),
    (
        "session instance",
        &[
            &session_management::SESSION_INSTANCE_READS,
            &session_management::SESSION_APP_READS,
        ],
    ),
    ("session app", &[&session_management::SESSION_APP_READS]),
    ("session stream", &[&runtime_stream_adapter::STREAM_READS]),
    ("run open", &[&crate::run_summary::RUN_OPEN_READS]),
    ("run export", &[&crate::run_summary::RUN_EXPORT_READS]),
    // Workflow #467 RPT-1: `report export`'s placeholder is gone; the words are the table's row.
];

/// Workflow #434 LAB-5B5: group (d), the commands that take no flag and no word (but the flags
/// they read only to refuse them) and refuse every command line, so that none ignores a word: `lab
/// arbitrator` (retired, `legacy_lab2_arbitrator_retired`), `control export` (reserved,
/// `not_implemented`) and `operation run` (`lab_lease_required`; the legacy routing flags
/// `legacy_session_authority_retired`). Left as they are.
pub(crate) const NO_WORD_COMMANDS: [&str; 3] =
    ["lab arbitrator", "control export", "operation run"];

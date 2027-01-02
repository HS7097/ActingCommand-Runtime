// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use actingcommand_host_metrics::console_interrupt;
use actingcommand_runtime_host::{
    LedgerMaintenanceFailure, LedgerMaintenanceOperation, LedgerMaintenanceRequest,
    LedgerReclaimBuildRequest, LedgerReclaimComparison, LedgerReclaimJudged, LedgerReclaimPass,
    LedgerReclaimPlanRequest, LedgerReclaimProgress, LedgerReclaimRestoreRequest,
    LedgerReclaimSwapRequest, LedgerReclaimUndoRequest, LedgerStructureProgress, RuntimeHostConfig,
};

/// Workflow #378 A6a (model section 7.4): the ledger-maintenance report, the receipt's members
/// with `outcome`; a failure is its outcome with `activated: false` (v1's `status: "failed"`
/// and `error`).
pub(super) const SCHEMA_VERSION: &str = "actingcommand.ledger-maintenance.v2";

/// `verify --structure` says how far it is at least this long after it last did.
const STRUCTURE_LINE_INTERVAL_MS: u64 = 30_000;

pub(super) fn run(arguments: Vec<std::ffi::OsString>) -> Result<Reported, ActingdError> {
    if arguments.len() < 4 || arguments.len() > 10 {
        return Err(ActingdError::config(ActingdCode::MaintenanceUsageInvalid));
    }
    let operation = match arguments.get(1).and_then(|value| value.to_str()) {
        Some("usage") => return usage(&arguments[2..]),
        Some("archive-plan") => return archive_plan(&arguments[2..]),
        Some("reclaim-plan") => return reclaim_plan(&arguments[2..]),
        Some("reclaim-build") => return reclaim_build(&arguments[2..]),
        Some("reclaim-swap") => return reclaim_swap(&arguments[2..]),
        Some("reclaim-undo") => return reclaim_undo(&arguments[2..]),
        Some("reclaim-restore") => return reclaim_restore(&arguments[2..]),
        Some("dry-run") => LedgerMaintenanceOperation::DryRun,
        Some("import") => LedgerMaintenanceOperation::Import,
        Some("verify") => LedgerMaintenanceOperation::Verify,
        Some("backup") => LedgerMaintenanceOperation::Backup,
        Some("restore") => LedgerMaintenanceOperation::Restore,
        _ => {
            return Err(ActingdError::config(
                ActingdCode::MaintenanceOperationInvalid,
            ));
        }
    };
    let mut config = None;
    let mut backup = None;
    let mut target = None;
    let mut artifact_root = None;
    // #422 LN-7c V: `--frame-query`, a flag without a value, at most once; the host refuses it
    // for an operation other than `verify` and on a root that is not formal.
    let mut frame_query = false;
    // #422 LN-VERIFY: `--full`, a flag without a value, at most once: `verify` of a formal root is
    // the complete read; the host refuses it for an operation other than `verify`.
    let mut full = false;
    // `--structure`, a flag without a value, at most once: `verify` is the whole-file structure
    // check alone, without a time limit; the host refuses it with another operation or flag.
    let mut structure = false;
    let mut options = arguments[2..].iter();
    while let Some(option) = options.next() {
        let slot = match option.to_str() {
            Some("--frame-query") if !frame_query => {
                frame_query = true;
                continue;
            }
            Some("--full") if !full => {
                full = true;
                continue;
            }
            Some("--structure") if !structure => {
                structure = true;
                continue;
            }
            Some("--config") => &mut config,
            Some("--backup") => &mut backup,
            Some("--target") => &mut target,
            Some("--artifact-root") => &mut artifact_root,
            _ => return Err(ActingdError::config(ActingdCode::MaintenanceOptionInvalid)),
        };
        match options.next() {
            Some(value) if slot.is_none() && !value.is_empty() => {
                *slot = Some(PathBuf::from(value))
            }
            _ => return Err(ActingdError::config(ActingdCode::MaintenanceOptionInvalid)),
        }
    }
    let config =
        config.ok_or_else(|| ActingdError::config(ActingdCode::MaintenanceConfigMissing))?;
    let config = load_config(
        &config,
        matches!(operation, LedgerMaintenanceOperation::Verify)
            && !full
            && !frame_query
            && !structure,
    )?;
    let request = LedgerMaintenanceRequest {
        operation,
        backup,
        target,
        artifact_root,
        limits: Default::default(),
        frame_query,
        full,
    };
    if structure {
        return verify_structure(config, &request);
    }
    let receipt = RuntimeHost::maintain_ledger(config, request).map_err(|error| {
        ActingdError::maintenance(error).with_report("activated", serde_json::Value::Bool(false))
    })?;
    // Workflow #375 R5a: the referenced material a restore copied or skipped, on the developer
    // line.
    if let Some(material) = receipt.restored_material {
        write_stderr(&format!(
            "INFO actingd: {} restore artifacts_copied={} artifacts_evicted={} artifacts_absent={}\n",
            ActingdCode::LedgerMaintenanceCompleted.as_str(),
            material.copied,
            material.evicted,
            material.absent
        ));
    }
    // #422 LN-7c V: what `verify --frame-query` compared of the frame cleaner's statements and
    // the full view; without the flag there is nothing to print.
    if let Some(checked) = receipt.frame_query {
        write_stderr(&format!(
            "INFO actingd: {} verify frame_query_live={} frame_query_kept={} frame_query_accounted={}\n",
            ActingdCode::LedgerMaintenanceCompleted.as_str(),
            checked.live_frames,
            checked.kept_frames,
            checked.accounted
        ));
    }
    completed(&receipt)
}

fn load_config(path: &Path, bounded_verify: bool) -> Result<RuntimeHostConfig, ActingdError> {
    // Workflow #453 S11: run from an installation root (the directory of `--config` holding the
    // installer's `install\state.json`), every pass, `verify` without flags included, takes the
    // owner and so checks the state root's installation record before it does; nothing is minted
    // or claimed.
    let installation_root =
        actingcommand_runtime_host::installation_root_of_config(path).map_err(|error| {
            ActingdError::runtime(error).with_report("activated", serde_json::Value::Bool(false))
        })?;
    let file = config::load(path).map_err(ActingdError::config)?;
    // #422 LN-VERIFY: the bounded `verify` reads how many records the start authenticates; every
    // other pass reads no key through the configuration mechanism, as before.
    let bounded_manifest = bounded_verify
        .then(|| file.maintenance_manifest())
        .transpose()
        .map_err(ActingdError::config)?;
    let mut config = file.maintenance_config().map_err(ActingdError::config)?;
    if let Some(manifest) = bounded_manifest {
        config = config.with_config_manifest(manifest);
    }
    if let Some(root) = installation_root {
        config = config.with_installation_root(root);
    }
    Ok(config)
}

fn measurement_config(path: &Path) -> Result<RuntimeHostConfig, ActingdError> {
    load_config(path, false).map_err(|error| {
        if error.runtime.is_some() {
            // The installation marker could not be inspected; do not disclose its path.
            ActingdError::refused(
                ActingdCode::LedgerMaintenanceFailed,
                error.outcome().codes_only(),
            )
            .with_report("activated", false.into())
        } else {
            error
        }
    })
}

fn usage(options: &[std::ffi::OsString]) -> Result<Reported, ActingdError> {
    let [flag, path] = options else {
        return Err(ActingdError::config(ActingdCode::MaintenanceOptionInvalid));
    };
    if flag != "--config" || path.is_empty() || path.to_string_lossy().starts_with("--") {
        return Err(ActingdError::config(ActingdCode::MaintenanceOptionInvalid));
    }
    let receipt = RuntimeHost::ledger_usage(measurement_config(Path::new(path))?)
        .map_err(|error| ActingdError::maintenance(error).with_report("activated", false.into()))?;
    completed(&receipt)
}

/// #285 D2c: no implicit endpoints or destination. Each of the three options occurs once.
fn archive_plan(options: &[std::ffi::OsString]) -> Result<Reported, ActingdError> {
    let invalid = || ActingdError::config(ActingdCode::MaintenanceOptionInvalid);
    let (pairs, remaining) = options.as_chunks::<2>();
    if pairs.len() != 3 || !remaining.is_empty() {
        return Err(invalid());
    }
    let number = |value: &std::ffi::OsStr| {
        value
            .to_str()
            .filter(|text| text.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|text| text.parse::<u64>().ok())
            .ok_or_else(invalid)
    };
    let (mut path, mut after, mut through) = (None, None, None);
    for pair in pairs {
        let value = &pair[1];
        match pair[0].to_str() {
            Some("--config")
                if path.is_none()
                    && !value.is_empty()
                    && !value.to_string_lossy().starts_with("--") =>
            {
                path = Some(Path::new(value));
            }
            Some("--after") if after.is_none() => after = Some(number(value)?),
            Some("--through") if through.is_none() => through = Some(number(value)?),
            _ => return Err(invalid()),
        }
    }
    let (Some(path), Some(after), Some(through)) = (path, after, through) else {
        return Err(invalid());
    };
    let receipt = RuntimeHost::ledger_archive_plan(measurement_config(path)?, after, through)
        .map_err(|error| ActingdError::maintenance(error).with_report("activated", false.into()))?;
    completed(&receipt)
}

/// Workflow #285 R1: which records a reclaim would let go. `--config` and `--request`, each once; what
/// the plan is made by is all in the request file. It has no time limit: it says on stderr how far it
/// is, and the first Ctrl+C stops it.
fn reclaim_plan(options: &[std::ffi::OsString]) -> Result<Reported, ActingdError> {
    let (config, request) = reclaim_files(options)?;
    let request = LedgerReclaimPlanRequest::read(request).map_err(reclaim_refused)?;
    let config = load_config(config, false)?;
    let look = reclaim_look("reclaim-plan", request.progress_interval_ms());
    let receipt =
        RuntimeHost::ledger_reclaim_plan(config, &request, look).map_err(reclaim_refused)?;
    completed(&receipt)
}

/// Workflow #285 R4: a new database beside the root's without the records of an approved plan, or with
/// the request's `compare` the two compared once more. Its options, its lines on stderr and Ctrl+C are
/// those of `reclaim-plan`.
fn reclaim_build(options: &[std::ffi::OsString]) -> Result<Reported, ActingdError> {
    let (config, request) = reclaim_files(options)?;
    let request = LedgerReclaimBuildRequest::read(request).map_err(reclaim_refused)?;
    let config = load_config(config, false)?;
    let look = reclaim_look("reclaim-build", request.progress_interval_ms());
    let judged = |judged: &LedgerReclaimJudged| write_stderr(&judged_line(judged));
    let compared = |comparison: &LedgerReclaimComparison| write_stderr(&compared_line(comparison));
    let receipt = RuntimeHost::ledger_reclaim_build(config, &request, look, judged, compared)
        .map_err(reclaim_refused)?;
    completed(&receipt)
}

/// Workflow #285 R5: puts a database that passed `reclaim-build` in the place of the root's own. Its
/// options, its lines on stderr and Ctrl+C are those of `reclaim-plan`, as of the two after it; once a
/// file was moved Ctrl+C no longer stops it.
fn reclaim_swap(options: &[std::ffi::OsString]) -> Result<Reported, ActingdError> {
    let (config, request) = reclaim_files(options)?;
    let request = LedgerReclaimSwapRequest::read(request).map_err(reclaim_refused)?;
    let config = load_config(config, false)?;
    let look = reclaim_look("reclaim-swap", request.progress_interval_ms());
    let receipt =
        RuntimeHost::ledger_reclaim_swap(config, &request, look).map_err(reclaim_refused)?;
    completed(&receipt)
}

/// Workflow #285 R5: puts the old database back. The report of a refusal lists the first records that
/// would be lost.
fn reclaim_undo(options: &[std::ffi::OsString]) -> Result<Reported, ActingdError> {
    let (config, request) = reclaim_files(options)?;
    let request = LedgerReclaimUndoRequest::read(request).map_err(reclaim_refused)?;
    let config = load_config(config, false)?;
    let look = reclaim_look("reclaim-undo", request.progress_interval_ms());
    let receipt = RuntimeHost::ledger_reclaim_undo(config, &request, look).map_err(|error| {
        let records = serde_json::to_value(error.records_not_to_be_lost())
            .ok()
            .filter(|records| {
                records
                    .as_array()
                    .is_some_and(|records| !records.is_empty())
            });
        let refused = reclaim_refused(error);
        match records {
            Some(records) => refused.with_report("records", records),
            None => refused,
        }
    })?;
    completed(&receipt)
}

/// Workflow #285 R5: writes reclaimed records back from the old database.
fn reclaim_restore(options: &[std::ffi::OsString]) -> Result<Reported, ActingdError> {
    let (config, request) = reclaim_files(options)?;
    let request = LedgerReclaimRestoreRequest::read(request).map_err(reclaim_refused)?;
    let config = load_config(config, false)?;
    let look = reclaim_look("reclaim-restore", request.progress_interval_ms());
    let receipt =
        RuntimeHost::ledger_reclaim_restore(config, &request, look).map_err(reclaim_refused)?;
    completed(&receipt)
}

/// How the comparison of the two databases came out, said once, while the check of the new file's
/// structure may still run: whoever sees that it did not pass need not wait for that.
pub(super) fn compared_line(comparison: &LedgerReclaimComparison) -> String {
    let failed = comparison
        .checks
        .iter()
        .filter(|check| !check.passed)
        .map(|check| check.check.as_str())
        .collect::<Vec<_>>();
    let failed = if failed.is_empty() {
        "none".to_owned()
    } else {
        failed.join(",")
    };
    format!(
        "INFO actingd: ledger-maintenance reclaim-build compared the two databases, no answer yet: passed={} checks_not_passed={failed}\n",
        comparison.passed()
    )
}

/// What of the plan goes now, said once, before the new database is begun: whoever sees that it is
/// little need not wait for the end to know it.
pub(super) fn judged_line(judged: &LedgerReclaimJudged) -> String {
    format!(
        "INFO actingd: ledger-maintenance reclaim-build judged the ledger as it is now: {}\n",
        judged.words()
    )
}

fn reclaim_refused(error: LedgerMaintenanceFailure) -> ActingdError {
    ActingdError::maintenance(error).with_report("activated", false.into())
}

/// The configuration and the request file of a reclaim command: `--config` and `--request`, each once.
fn reclaim_files(options: &[std::ffi::OsString]) -> Result<(&Path, &Path), ActingdError> {
    let invalid = || ActingdError::config(ActingdCode::MaintenanceOptionInvalid);
    let (pairs, remaining) = options.as_chunks::<2>();
    if pairs.len() != 2 || !remaining.is_empty() {
        return Err(invalid());
    }
    let (mut config, mut request) = (None, None);
    for pair in pairs {
        let slot = match pair[0].to_str() {
            Some("--config") => &mut config,
            Some("--request") => &mut request,
            _ => return Err(invalid()),
        };
        let value = Path::new(&pair[1]);
        if slot.is_some() || pair[1].is_empty() || pair[1].to_string_lossy().starts_with("--") {
            return Err(invalid());
        }
        *slot = Some(value);
    }
    match (config, request) {
        (Some(config), Some(request)) => Ok((config, request)),
        _ => Err(invalid()),
    }
}

/// Says on stderr how far `command` is, and stops it at the first Ctrl+C.
fn reclaim_look(
    command: &'static str,
    interval_ms: u64,
) -> impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static {
    if let Err(error) = console_interrupt::catch() {
        write_stderr(&format!(
            "{}; Ctrl+C ends this command without an answer\n",
            developer_line(&error, None).trim_end()
        ));
    }
    let started = Instant::now();
    let mut lines = ReclaimLines::of(command, interval_ms);
    move |progress| {
        let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        if let Some(line) = lines.due(elapsed_ms, progress) {
            write_stderr(&line);
        }
        console_interrupt::requested()
    }
}

/// When a reclaim command says how far it is, and the line: the first at once, each other one at least
/// the request's interval after the one before. The check of the new file's structure runs beside the
/// comparison and is counted apart, so that neither hides the other.
pub(super) struct ReclaimLines {
    command: &'static str,
    interval_ms: u64,
    next_ms: u64,
    next_of_structure_ms: u64,
}

impl ReclaimLines {
    pub(super) const fn of(command: &'static str, interval_ms: u64) -> Self {
        Self {
            command,
            interval_ms,
            next_ms: 0,
            next_of_structure_ms: 0,
        }
    }

    pub(super) fn due(
        &mut self,
        elapsed_ms: u64,
        progress: LedgerReclaimProgress,
    ) -> Option<String> {
        let next_ms = if progress.pass == LedgerReclaimPass::Structure {
            &mut self.next_of_structure_ms
        } else {
            &mut self.next_ms
        };
        if elapsed_ms < *next_ms {
            return None;
        }
        *next_ms = elapsed_ms.saturating_add(self.interval_ms);
        Some(format!(
            "INFO actingd: ledger-maintenance {} is running, no answer yet: elapsed_ms={elapsed_ms} pass={} sequence={} head_sequence={}\n",
            self.command,
            progress.pass.as_str(),
            progress.sequence,
            progress.head_sequence
        ))
    }
}

/// The report of a completed pass: the members of its receipt.
fn completed(receipt: &impl serde::Serialize) -> Result<Reported, ActingdError> {
    match serde_json::to_value(receipt) {
        Ok(serde_json::Value::Object(data)) => Ok(Reported {
            outcome: Outcome::new(ActingdCode::LedgerMaintenanceCompleted),
            data,
        }),
        _ => Err(ActingdError::process(
            ActingdCode::MaintenanceReceiptEncodeFailed,
        )),
    }
}

/// `verify --structure` (`contracts/ledger-maintenance.md`, "The structure of the whole file"): the
/// check says on stderr how far it is, and the first Ctrl+C stops it, so that it still answers that
/// it was interrupted and gives the state root back. The report of a file with damage lists it.
fn verify_structure(
    config: RuntimeHostConfig,
    request: &LedgerMaintenanceRequest,
) -> Result<Reported, ActingdError> {
    if let Err(refused) = console_interrupt::catch() {
        write_stderr(&format!(
            "{}; Ctrl+C ends this check without an answer\n",
            developer_line(&refused, None).trim_end()
        ));
    }
    let started = Instant::now();
    let mut lines = StructureLines::default();
    let look = move |progress: LedgerStructureProgress| {
        let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        if let Some(line) = lines.due(elapsed_ms, progress) {
            write_stderr(&line);
        }
        console_interrupt::requested()
    };
    match RuntimeHost::verify_ledger_structure(config, request, look) {
        Ok(receipt) => completed(&receipt),
        Err(error) => {
            let damage = error.structure_damage().cloned();
            let refused = ActingdError::maintenance(error)
                .with_report("activated", serde_json::Value::Bool(false));
            Err(match damage {
                Some(damage) => refused
                    .with_report("findings", damage.findings.into())
                    .with_report("findings_complete", damage.complete.into()),
                None => refused,
            })
        }
    }
}

/// When `verify --structure` says how far it is, and the line: the first at once, each other one
/// at least [`STRUCTURE_LINE_INTERVAL_MS`] after the one before.
#[derive(Default)]
pub(super) struct StructureLines {
    next_ms: u64,
}

impl StructureLines {
    pub(super) fn due(
        &mut self,
        elapsed_ms: u64,
        progress: LedgerStructureProgress,
    ) -> Option<String> {
        if elapsed_ms < self.next_ms {
            return None;
        }
        self.next_ms = elapsed_ms.saturating_add(STRUCTURE_LINE_INTERVAL_MS);
        Some(format!(
            "INFO actingd: ledger-maintenance verify --structure is running, no answer yet: elapsed_ms={elapsed_ms} steps={} file_pages={}\n",
            progress.steps, progress.file_pages
        ))
    }
}

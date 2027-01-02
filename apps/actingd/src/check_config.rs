// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use actingcommand_contract::codes::InstallationCode;
use actingcommand_contract::outcome::{FileState, Record, VocabularyToken};
use actingcommand_contract::{
    ConfigParameter, FactScalar, InstanceResourcePackage, RuntimeConfigManifest,
};
use actingcommand_device::{
    MumuInstallSource, MumuManagerReads, MumuManagerSource, SystemMumuManagerReads,
    resolve_mumu_manager_with,
};
use actingcommand_runtime_host::{
    CatalogGeneration, CatalogPreview, CatalogPreviewRequest, ExecutionBackendProvider,
    ExecutionBackendRegistry, ResolvedAdbEndpoint, ResolvedInstanceEndpoint, RuntimeHostConfig,
    inspect_standard_packs, preview_policy_catalog_transition, preview_standard_pack_schedule,
};
use actingcommand_vision_ffi::{
    DxgiAdapter, GpuFallback, GpuUnavailableReason, InvalidModelFolder, OnnxExecutionProvider,
    VisionListingCode,
};
use config::InstanceBindingKey;
use serde::Serialize;
use serde_json::json;

/// Workflow #378 A6a (model section 7.4): check-config v2, `{schema_version, outcome, report?}`.
pub(super) const SCHEMA_VERSION: &str = "actingcommand.actingd.check-config.v2";
/// Inputs this command cannot validate: vision model content is read and hashed only when a
/// model is first used (Workflow #360). Since Workflow #361 C3 the state root is read
/// read-only; `state_root_absent` is added when it does not exist. Workflow #387 D1b: the
/// instruction values a running Runtime holds are not read (only the files are); a running
/// Runtime reports them in `config.parameters.<section>` (`actingctl status --config`).
const NOT_CHECKED: [&str; 2] = ["vision_model_content", "instruction_values"];
/// Added to `not_checked` when the configured state root does not exist (Workflow #361 C3).
const STATE_ROOT_ABSENT_NOT_CHECKED: &str = "state_root_absent";
/// Added to `not_checked` when no MuMu install root could be resolved.
const MUMU_DISCOVERY_NOT_CHECKED: &str = "mumu_discovery";
/// The `device_paths` names the manifest reports (Workflow #318, cfg2), echoed in order.
const DEVICE_PATH_NAMES: [&str; 5] = [
    "nemu_folder",
    "nemu_ipc_dll",
    "droidcast_apk",
    "minitouch_path",
    "maatouch_path",
];

/// Loads, assembles and validates a configuration exactly as startup would, then previews
/// startup's catalog plan against the state root's ledger, read-only (Workflow #361 C3): the
/// database is never written, no lock is taken (no owner lock) and nothing is staged, and no
/// socket is bound. SQLite may leave the `-wal` / `-shm` sidecars of a cleanly stopped root.
///
/// Workflow #378 A6a (model section 7.4): a configuration that passes is `check_config_passed`
/// with the report (`report`); what the check noted (each ignored environment override, an
/// unresolved MuMu installation, since 0.12.205 a handset without a binding, an unused device
/// binding, a broken standard-pack root, a missing fact reader) is a `note` link of it. A refused
/// one is the refusal's code with the `stage` that refused it and the values that name what was
/// refused.
pub(super) fn run(arguments: Vec<std::ffi::OsString>) -> Result<Reported, ActingdError> {
    // Workflow #421 INST-1: `--config` and the optional `--install-root`, each once. Workflow #479
    // INST-H: and the optional `--device-bindings <file>`, once; fix round 1: and the optional
    // `--instructions <file>`, once.
    if arguments.len() > 9 {
        return Err(ActingdError::config(ActingdCode::CheckConfigUsageInvalid));
    }
    let mut config = None;
    let mut install_root = None;
    let mut device_bindings = None;
    let mut instructions = None;
    let (pairs, remaining) = arguments[1..].as_chunks::<2>();
    for pair in pairs {
        let slot = if pair[0] == "--config" {
            &mut config
        } else if pair[0] == "--install-root" {
            &mut install_root
        } else if pair[0] == "--device-bindings" {
            &mut device_bindings
        } else if pair[0] == "--instructions" {
            &mut instructions
        } else {
            return Err(ActingdError::config(ActingdCode::CheckConfigOptionInvalid));
        };
        if slot.is_some() || pair[1].is_empty() {
            return Err(ActingdError::config(ActingdCode::CheckConfigOptionInvalid));
        }
        *slot = Some(PathBuf::from(&pair[1]));
    }
    if !remaining.is_empty() {
        return Err(ActingdError::config(ActingdCode::CheckConfigOptionInvalid));
    }
    let config_path =
        config.ok_or_else(|| ActingdError::config(ActingdCode::CheckConfigConfigMissing))?;
    let install_root = install_root
        .map(|root| install_root_of(&root))
        .transpose()?;
    let file = config::load(&config_path)
        .map_err(|code| staged(ActingdError::config(code), ActingdLocation::ConfigLoad))?;
    // Workflow #453 S11: the installation root the state root's record is judged for: the root
    // `--install-root` names, else the directory of `--config`, each only when it holds the
    // installer's own `install\state.json` (the start's rule); none reads nothing.
    let installation_root = match &install_root {
        Some(root) => actingcommand_runtime_host::installation_root_at(root),
        None => actingcommand_runtime_host::installation_root_of_config(&config_path),
    };
    let file = match install_root {
        Some(root) => file.with_install_root(root),
        None => file,
    };
    // Workflow #479 INST-H: the binding file named in place of the state root's private file;
    // without the option nothing here changes.
    let file = match device_bindings {
        Some(bindings) => file.with_device_bindings(bindings),
        None => file,
    };
    // Workflow #398 RD-1b: the device refusal's outcome, when the assembly meets it.
    let device = file.device_refusal();
    // Workflow #369 S6a: the instance a `start_emulator` refusal names.
    let start_emulator = file.start_emulator_refusal();
    let RuntimeAssembly {
        host,
        provider,
        policy,
        manifest,
        config_selection,
        resource_packages,
        recognition_packages,
        adb_requirement,
        unbound_handsets,
        unused_device_bindings,
        mismatched_handsets,
        // Workflow #513 B1-1a: the rows the binding is judged by are the dry run's, not
        // check-config's.
        device_bindings: _,
        acib_missing,
        emulator_autostart,
        // RB-2: check-config checks the `host` section (its rows are in the manifest) and
        // applies nothing; only the start sets its own priorities.
        process_priority: _,
        // Since 0.12.195: nor any adb server; the port is in the manifest's row.
        adb_gate: _,
        device_groups,
        external_runners_unavailable,
        external_runners_unattached,
    } = file.assemble_or_refusal().map_err(|(code, refusal)| {
        let error = match device.as_ref().filter(|device| device.code() == code) {
            Some(device) => {
                ActingdError::refused(code, device.outcome()).with_detail(device.to_string())
            }
            None => start_emulator_refused(code, start_emulator)
                .unwrap_or_else(|| ActingdError::refused(code, refusal)),
        };
        staged(error, ActingdLocation::ConfigAssemble)
    })?;
    // Workflow #479 F-2 fix round 1: a private row of another device system than its handset's
    // configuration names, which a start ignores (that handset registered unbound, with one
    // warning), is refused here as before (`device_binding_file_invalid` `system_mismatch`).
    if !mismatched_handsets.is_empty()
        && let Some(refused) = device
    {
        return Err(staged(
            ActingdError::refused(refused.code(), refused.outcome())
                .with_detail(refused.to_string()),
            ActingdLocation::ConfigAssemble,
        ));
    }
    // Workflow #337: the install root's adb, checked exactly as at startup.
    let adb_default = config::ac_adb::require(&adb_requirement).map_err(|refused| {
        staged(
            ActingdError::refused(refused.code(), refused.outcome())
                .with_detail(refused.to_string()),
            ActingdLocation::ConfigAssemble,
        )
    })?;
    // Workflow #360: the vision root listed exactly as startup lists it; no model file is
    // read. A folder that breaks the folder rule fails this check, though startup would
    // only record it. Workflow #407 GPU-1 D: a `directml` section's adapters and runtime pin,
    // with a `vision_gpu_unavailable` note when DirectML cannot be used.
    let (vision, vision_notes) = match provider.vision() {
        None => (None, Vec::new()),
        Some(vision) => {
            let (report, notes) = check_vision(vision)?;
            (Some(report), notes)
        }
    };
    let modes = provider.modes();
    let deferred = provider.deferred_bindings();
    let mumu_root = provider.mumu_root().map(Path::to_path_buf);
    // Registered exactly as startup registers, short of discovery: the registry's own
    // refusals (duplicate aliases or instance ids) carry the code startup would report.
    let registry = provider.into_registry().map_err(|error| {
        staged(
            ActingdError::runtime(error),
            ActingdLocation::ConfigAssemble,
        )
    })?;
    host.validate().map_err(|error| {
        staged(
            ActingdError::runtime(error),
            ActingdLocation::ConfigValidate,
        )
    })?;
    let resource_packages =
        config::validate_resource_packages(&resource_packages).map_err(|refused| {
            staged(
                ActingdError::refused(refused.code, refused.outcome())
                    .with_detail(refused.to_string()),
                ActingdLocation::ResourcePackage,
            )
        })?;
    // Workflow #384 D2-S2 (D2 model §3.2): each recognition package binding is checked in
    // full (checks 1-2; check 3 is gone since Workflow #390 POOL-1) and a binding that is no
    // reader is refused, so `acsetup --commit-config` does not commit it. The realistic facts
    // the catalog reads that no reader marks are noted.
    let recognition = config::recognition_package::check_bindings(
        &recognition_packages,
        &host,
        config::recognition_package::BindingRead::Prepare,
    );
    if let Some(invalid) = recognition
        .iter()
        .find_map(|binding| binding.verdict.as_ref().err())
    {
        return Err(staged(
            ActingdError::refused(
                actingcommand_runtime_host::HostCode::FactReaderBindingInvalid,
                invalid.clone(),
            ),
            ActingdLocation::RecognitionBinding,
        ));
    }
    // ROUT-L RL-1c (#411; board 6432236193, 6435964241): in composer mode (a `policy` without
    // `catalog`) the missing fact readers, the task package admission and the remedy declarations
    // are computed over the composition the scheduler workbench makes for the configured
    // instances, as catalog mode computes them over `policy.catalog`. Its problems are the
    // `standard_pack_schedule` notes below.
    let composed = match policy.as_ref() {
        Some(policy) if policy.catalog.is_none() => Some(
            actingcommand_runtime_host::compose_configured_standard_packs(&host).map_err(
                |error| staged(ActingdError::runtime(error), ActingdLocation::PolicyState),
            )?,
        ),
        _ => None,
    };
    let missing_readers = config::recognition_package::missing_reader_warnings(
        policy.as_ref(),
        composed.as_ref(),
        &config::recognition_package::marked_keys(&recognition),
    )
    .map_err(|code| {
        staged(
            ActingdError::config(code),
            ActingdLocation::RecognitionBinding,
        )
    })?;
    let checked = CheckedAssembly {
        host,
        registry,
        modes,
        deferred,
        mumu_root,
        policy_configured: policy.is_some(),
        manifest,
        config_selection,
        adb_default,
        vision,
        unbound_handsets,
        unused_device_bindings,
        acib_missing,
        emulator_autostart,
        device_groups: device_groups.names(),
        external_runners_unavailable,
        external_runners_unattached,
    };
    let (mut report, mut notes) = summarize(&config_path, &checked, &resource_packages)
        .map_err(|(code, stage)| staged(ActingdError::config(code), stage))?;
    report["adb_usage"] = adb_requirement.usage();
    notes.extend(vision_notes);
    // Workflow #384 D2-S2: the bound recognition package of each instance that names one, and
    // the readers missing for the catalog's realistic facts.
    if let Some(instances) = report["instances"].as_array_mut() {
        for entry in instances {
            if let Some(binding) = recognition
                .iter()
                .find(|binding| entry["alias"].as_str() == Some(binding.alias.as_str()))
            {
                entry["recognition_package"] = json!({
                    "package": binding.path.to_string_lossy(),
                    "fact_keys": binding.verdict.as_ref().ok(),
                });
            }
        }
    }
    notes.extend(missing_readers);
    // Workflow #386 SR-3 (scheduling model §2.4 item 2): with
    // `scheduling.pack_admission.check_in_check_config` on, this Runtime's kernel admits every
    // package `policy.procedure_manifest` locates (ROUT-L RL-1c: in composer mode, every package
    // the composition's procedures locate); one refused with a suspend code is a
    // `pack_admission_suspended` note and the configuration stays valid. Nothing is written.
    let pack_admission =
        actingcommand_runtime_config::EffectiveConfig::from_manifest(&checked.manifest)
            .and_then(|config| config.pack_admission())
            .map_err(|failure| {
                staged(
                    ActingdError::refused(failure.failure_code(), failure.outcome()),
                    ActingdLocation::ConfigAssemble,
                )
            })?;
    if pack_admission.check_in_check_config {
        notes.extend(actingcommand_runtime_host::pack_admission_notes(
            composed
                .as_ref()
                .map_or(&checked.host, |composed| composed.host()),
            &pack_admission.suspend_codes,
            option_env!("ACTINGCOMMAND_RUNTIME_HEAD"),
        ));
    }
    // Workflow #411 B15 R7 (model-b15 §9.1, §13): the remedy table built offline over
    // `policy.procedure_manifest` (ROUT-L RL-1c: in composer mode over the composition's catalog
    // and procedures); each of its findings, and each configuration row whose names the bound
    // packages do not declare, is a `policy_remedy_declaration_unusable` note, a row's also a
    // developer line naming it; each package the table cannot read is the developer line the
    // running Runtime writes for it. The configuration stays valid. Nothing is written.
    if let Some(policy) = policy.as_ref() {
        let lists = remedy_choice_lists(&checked.manifest).map_err(|failure| {
            staged(
                ActingdError::refused(failure.failure_code(), failure.outcome()),
                ActingdLocation::ConfigAssemble,
            )
        })?;
        let remedies = match (policy.catalog.as_ref(), composed.as_ref()) {
            (Some(catalog), _) => Some(actingcommand_runtime_host::remedy_declaration_notes(
                &checked.host,
                catalog,
                &lists,
            )),
            // A composition refused as a whole gives no note, as a catalog that does not
            // compile gives none: its problem is a note of its own.
            (None, Some(composed)) => composed.compiled().map(|compiled| {
                actingcommand_runtime_host::remedy_declaration_notes_compiled(
                    composed.host(),
                    compiled,
                    &lists,
                )
            }),
            (None, None) => None,
        };
        for line in remedies.iter().flat_map(|remedies| &remedies.unreadable) {
            write_stderr(&format!("{line}\n"));
        }
        for note in remedies.into_iter().flat_map(|remedies| remedies.notes) {
            if let Some(detail) = &note.detail {
                write_stderr(&developer_line(&note.outcome, Some(detail)));
            }
            notes.push(note.outcome);
        }
    }
    // Workflow #453 S11 (`contracts/state-root-installation.md`): the state root's installation
    // record, read as the start reads it before anything is written; another installation's
    // record or a file that cannot be read refuses with the start's code. Nothing is minted or
    // written.
    let installation = installation_root
        .and_then(|installation_root| {
            actingcommand_runtime_host::check_state_root_installation(
                installation_root.as_deref(),
                checked.host.state_root(),
            )
        })
        .map_err(|error| staged(state_root_refusal(error), ActingdLocation::StateRoot))?;
    report["state_root_installation"] = json!(installation.as_str());
    // Workflow #361 C3: the plan startup would make, from the ledger read-only.
    let previewing = std::time::Instant::now();
    let preview = preview_policy_catalog_transition(&CatalogPreviewRequest {
        state_root: checked.host.state_root(),
        catalog: policy.as_ref().and_then(|policy| policy.catalog.as_ref()),
        transition: policy
            .as_ref()
            .and_then(|policy| policy.catalog_transition.as_ref()),
        approval_ids: policy
            .as_ref()
            .map_or(&[][..], |policy| policy.catalog_approval_ids.as_slice()),
    })
    .map_err(|refused| {
        // Review P4: the time the preview ran before it failed, on the developer line.
        let elapsed_ms = u64::try_from(previewing.elapsed().as_millis()).unwrap_or(u64::MAX);
        staged(
            ActingdError::runtime(refused).with_detail(format!("elapsed_ms={elapsed_ms}")),
            ActingdLocation::PolicyState,
        )
    })?;
    report["policy_plan"] = policy_plan_report(&preview, checked.policy_configured);
    // ROUT-L RL-1b (frozen model v1.0 §6.4 step 1, §7.2): the composition the scheduler
    // workbench would make for the configured instances, in either mode; each problem is a note.
    if policy.is_some() {
        let instances = checked
            .host
            .policy_inputs()
            .map(|inputs| {
                inputs
                    .facts()
                    .instances
                    .iter()
                    .map(|instance| {
                        (
                            instance.instance_id.clone(),
                            instance.game_id.clone(),
                            instance.server_id.clone(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let subsystems = checked
            .manifest
            .subsystems
            .iter()
            .filter(|subsystem| subsystem.enabled)
            .map(|subsystem| subsystem.name.clone())
            .collect::<BTreeSet<_>>();
        let schedule = preview_standard_pack_schedule(
            checked.host.standard_packs_root(),
            &instances,
            Some(&subsystems),
            checked.host.standard_pack_schedule(),
        );
        notes.extend(schedule.problems.iter().cloned());
        report["standard_pack_schedule"] = serde_json::to_value(&schedule).map_err(|_| {
            staged(
                ActingdError::process(ActingdCode::CheckConfigReportEncodeFailed),
                ActingdLocation::PolicyState,
            )
        })?;
    }
    if !preview.state_root_present()
        && let Some(not_checked) = report["not_checked"].as_array_mut()
    {
        not_checked.push(json!(STATE_ROOT_ABSENT_NOT_CHECKED));
    }
    // Workflow #479 INST-H fix round 1: with `--instructions <file>`, the running Runtime's
    // run-time instructions restored over this configuration as a start restores them; each one a
    // start would not restore as it was is in the report's `instructions` by its key and a note
    // of the code why with that key, never its value. Workflow #515 CONFIG-PREFLIGHT: and the
    // configuration in effect over them checked as a start checks what it records; a record the
    // start could not write refuses the configuration. Without the option the file's own
    // configuration is checked so, as a start that holds no instruction records it.
    if let Some(file) = &instructions {
        let (member, not_restored) = restored_instructions(file, &checked)?;
        report["instructions"] = member;
        notes.extend(not_restored);
        if let Some(not_checked) = report["not_checked"].as_array_mut() {
            not_checked.retain(|item| item != "instruction_values");
        }
    } else {
        refuse_start_records(&checked, None, &checked.manifest)?;
    }
    let passed = notes.into_iter().fold(
        Outcome::new(ActingdCode::CheckConfigPassed),
        |outcome, note| outcome.joined(CauseRelation::Note, note),
    );
    Ok(Reported::new(passed).with("report", report))
}

/// Workflow #421 INST-1: the root `--install-root` names, canonical; one that does not resolve or
/// holds no `runtime\BUILD-MANIFEST.json` is no install root (`check_config_install_root_invalid`,
/// `path` the given root, the OS's failure as its link). Workflow #453 S10: `actingd discover`'s
/// `--install-root` too. Since 0.12.200 a root of the A/B layout, which holds `install\active.json`,
/// is none either, whatever else it holds: its link is `install_process_slot_mismatch`, as a program
/// started from one is refused, or `install_selection_unavailable` when the file's presence cannot be
/// told.
pub(super) fn install_root_of(given: &Path) -> Result<PathBuf, ActingdError> {
    let refused = |cause: Option<Outcome>| {
        let outcome = Outcome::new(ActingdCode::CheckConfigInstallRootInvalid).path(given);
        let outcome = match cause {
            Some(cause) => outcome.caused_by(cause),
            None => outcome,
        };
        ActingdError::refused(ActingdCode::CheckConfigInstallRootInvalid, outcome)
    };
    let root = std::fs::canonicalize(given).map_err(|error| {
        refused(Some(Outcome::from_io_error(
            &error,
            actingcommand_contract::outcome::IoOp::Canonicalize,
        )))
    })?;
    match actingcommand_contract::install_selection_file(&root) {
        Ok(None) => {}
        Ok(Some(_)) => {
            return Err(refused(Some(Outcome::new(
                InstallationCode::InstallProcessSlotMismatch,
            ))));
        }
        Err(error) => return Err(refused(Some(Outcome::new(error.code())))),
    }
    if !root.join("runtime").join("BUILD-MANIFEST.json").is_file() {
        return Err(refused(None));
    }
    Ok(root)
}

/// Workflow #479 INST-H fix round 1: the `schema` of the file `--instructions` names.
const INSTRUCTIONS_SCHEMA: &str = "actingcommand.actingd.check-config.instructions.v1";

/// Workflow #479 INST-H fix round 1: the file `--instructions` names: the running Runtime's
/// `host.config_overrides` rows, each field its fact scalar, as a start reads them.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct InstructionsFile {
    schema: String,
    rows: Vec<BTreeMap<String, FactScalar>>,
}

/// Workflow #479 INST-H fix round 1 (`contracts/actingd-check-config.md`, "Invocation"): the rows
/// of the instructions file `file` restored over the checked configuration as a start restores
/// them (the file layer checked whole, then `EffectiveConfig::restore`), with the start's check
/// context but for the instances it binds by discovery, which only a start knows (check-config
/// leaves that rule unasked, as for the configuration itself). The report member `instructions`,
/// `{rows, not_restored: [{config_key}]}`, and a note per instruction a start would not restore as
/// it was (`config_override_dropped`, `config_override_superseded`, its `config_key`): the report
/// names the keys, the notes say why; never a value. A file that cannot be read, is not of this
/// shape, or holds a row a start would refuse is `check_config_instructions_invalid` naming it.
/// Workflow #515 CONFIG-PREFLIGHT: then the configuration in effect over the rows passes the
/// checks a start makes of what it records ([`start_records_refusal`]); otherwise the refusal's
/// code with its values at stage `config_validate` ([`refuse_start_records`]).
fn restored_instructions(
    file: &Path,
    checked: &CheckedAssembly,
) -> Result<(serde_json::Value, Vec<Outcome>), ActingdError> {
    let refused = |cause: Option<Outcome>| {
        let outcome = Outcome::new(ActingdCode::CheckConfigInstructionsInvalid).path(file);
        let outcome = match cause {
            Some(cause) => outcome.caused_by(cause),
            None => outcome,
        };
        staged(
            ActingdError::refused(ActingdCode::CheckConfigInstructionsInvalid, outcome),
            ActingdLocation::ConfigAssemble,
        )
    };
    let bytes = std::fs::read(file).map_err(|error| {
        refused(Some(Outcome::from_io_error(
            &error,
            actingcommand_contract::outcome::IoOp::Read,
        )))
    })?;
    let read = serde_json::from_slice::<InstructionsFile>(&bytes).map_err(|_| refused(None))?;
    if read.schema != INSTRUCTIONS_SCHEMA {
        return Err(refused(None));
    }
    let (effective, not_restored) = restored_over(&checked.host, &checked.manifest, &read.rows)
        .map_err(|refusal| match refusal {
            InstructionsRefused::Config(failure) => staged(
                ActingdError::refused(failure.failure_code(), failure.outcome()),
                ActingdLocation::ConfigAssemble,
            ),
            InstructionsRefused::Rows => refused(None),
        })?;
    // Workflow #515 CONFIG-PREFLIGHT: the configuration in effect over the instructions, as the
    // start records it, and the start's checks of what it records.
    let in_effect = effective.manifest();
    let overrides = (!read.rows.is_empty()).then(|| effective.override_rows());
    refuse_start_records(checked, overrides, &in_effect)?;
    let member = json!({
        "rows": read.rows.len(),
        "not_restored": not_restored
            .iter()
            .map(|note| json!({"config_key": note.value("config_key")}))
            .collect::<Vec<_>>(),
    });
    Ok((member, not_restored))
}

/// Workflow #479 INST-H fix round 1: why [`not_restored_instructions`] could not restore: the file
/// layer failed its check, or a row is not of the shape a start reads.
pub(super) enum InstructionsRefused {
    Config(Box<actingcommand_runtime_config::ConfigFailure>),
    Rows,
}

/// Workflow #479 INST-H fix round 1: `rows` (`host.config_overrides`) restored over the file layer
/// `manifest` of a configuration whose host is `host`, as a start restores them
/// (`EffectiveConfig::from_manifest`, its whole-section check, then `restore`), with the start's
/// check context but for the instances it binds by discovery, which a start alone knows (so a
/// `start_emulator` instruction is judged by nothing of that rule here); each instruction a start
/// would not restore as it was, as its note (`config_override_dropped`,
/// `config_override_superseded`, its `config_key`), in the order the start notes them. Workflow
/// #515 CONFIG-PREFLIGHT: check-config itself takes the configuration with the notes
/// ([`restored_over`]); this form is the tests'.
#[cfg(test)]
pub(super) fn not_restored_instructions(
    host: &RuntimeHostConfig,
    manifest: &RuntimeConfigManifest,
    rows: &[BTreeMap<String, FactScalar>],
) -> Result<Vec<Outcome>, InstructionsRefused> {
    restored_over(host, manifest, rows).map(|(_, not_restored)| not_restored)
}

/// Workflow #515 CONFIG-PREFLIGHT: the configuration in effect once the instructions are restored
/// over the file layer, the one a start of it records, and the notes of the instructions it would
/// not restore as they were ([`restored_over`]).
pub(super) type Restored = (actingcommand_runtime_config::EffectiveConfig, Vec<Outcome>);

/// Workflow #515 CONFIG-PREFLIGHT: [`not_restored_instructions`] with the configuration in effect
/// once `rows` are restored over `manifest`, the one a start of it records. Fix round 1: a test
/// compares the records of that configuration with those a start writes.
pub(super) fn restored_over(
    host: &RuntimeHostConfig,
    manifest: &RuntimeConfigManifest,
    rows: &[BTreeMap<String, FactScalar>],
) -> Result<Restored, InstructionsRefused> {
    let context = actingcommand_runtime_config::CheckContext::new(
        host.scheduler().maximum_client_heartbeat_interval_ms,
        actingcommand_runtime_host::recovery_ladder_device_bounds(),
    )
    .with_backends(actingcommand_runtime_host::backend_kind_rules());
    let mut effective = actingcommand_runtime_config::EffectiveConfig::from_manifest(manifest)
        .and_then(|effective| effective.check(&context).map(|()| effective))
        .map_err(|failure| InstructionsRefused::Config(Box::new(failure)))?;
    let notes = effective
        .restore(rows, &context)
        .map_err(|_| InstructionsRefused::Rows)?;
    let not_restored = notes
        .iter()
        .filter(|note| !note.restored())
        .map(actingcommand_runtime_config::RestoreNote::outcome)
        .collect();
    Ok((effective, not_restored))
}

/// Refuses, at stage `config_validate`, a configuration whose records a start could not write
/// ([`start_records_refusal`] of `checked`'s file layer and selection, the restored rows
/// `overrides` and `in_effect`), with the refusal's code and values.
fn refuse_start_records(
    checked: &CheckedAssembly,
    overrides: Option<Vec<BTreeMap<String, FactScalar>>>,
    in_effect: &RuntimeConfigManifest,
) -> Result<(), ActingdError> {
    match start_records_refusal(
        &checked.manifest,
        checked.config_selection.as_ref(),
        overrides,
        in_effect,
    ) {
        Some((code, refusal)) => Err(staged(
            ActingdError::refused(code, refusal),
            ActingdLocation::ConfigValidate,
        )),
        None => Ok(()),
    }
}

/// Workflow #515 CONFIG-PREFLIGHT (`contracts/actingd-check-config.md`, "Invocation"): the two
/// checks a start makes of the configuration in effect it records, made before anything is
/// recorded: each record it writes from it must pass `RuntimeFactRecord::validate_for_append` (the
/// `config.subsystems` of the file layer `file_layer`, the `config.selection` of `selection`, the
/// restored `host.config_overrides` rows `overrides` when the start held any, and each
/// `config.parameters.<fact section>` of `in_effect`, the manifest in effect over them, one per
/// instance for the per-instance rows), and `in_effect` must pass the manifest's own check. The
/// code and the outcome of the first refusal: for a record list past its bound
/// `runtime_fact_record_list_too_large` naming the record (`fact_key`) and the bound it passes
/// (`count` against `limit_count`), for a record no snapshot part could carry
/// `runtime_fact_snapshot_payload_too_large` naming it and its bytes (`actual_bytes` against
/// `limit_bytes`), the values the start's refusal carries; `None` when both pass. Pure.
pub(super) fn start_records_refusal(
    file_layer: &RuntimeConfigManifest,
    selection: Option<&actingcommand_contract::ConfigSelection>,
    overrides: Option<Vec<BTreeMap<String, FactScalar>>>,
    in_effect: &RuntimeConfigManifest,
) -> Option<(Code, Outcome)> {
    start_records(file_layer, selection, overrides, in_effect)
        .iter()
        .find_map(|record| {
            let refusal = record.refusal()?;
            let code = refusal.code().registered().unwrap_or_else(|| {
                actingcommand_contract::codes::ContractCode::OutcomeRelayUnregistered.code()
            });
            Some((code, refusal))
        })
        .or_else(|| {
            in_effect
                .validate()
                .err()
                .map(|error| (error.code(), Outcome::new(error.code())))
        })
}

/// Workflow #515 CONFIG-PREFLIGHT fix round 1: the records [`start_records_refusal`] checks, in
/// the start's order: `config.subsystems` of `file_layer`, `config.selection` of `selection`, the
/// restored `host.config_overrides` rows `overrides` when the start held any, and each
/// `config.parameters.<fact section>` of `in_effect`. A list of its own, written after the start's
/// (`start_runtime_config`), which a test holds to the records a start of the same configuration
/// and instructions writes. Pure.
pub(super) fn start_records(
    file_layer: &RuntimeConfigManifest,
    selection: Option<&actingcommand_contract::ConfigSelection>,
    overrides: Option<Vec<BTreeMap<String, FactScalar>>>,
    in_effect: &RuntimeConfigManifest,
) -> Vec<actingcommand_contract::RuntimeFactRecord> {
    let source = actingcommand_contract::OriginModule::Runtime;
    let mut records = vec![file_layer.subsystems_fact_record(0, source)];
    records.extend(selection.map(|selection| selection.to_fact_record(0, source)));
    records.extend(
        overrides.map(|rows| actingcommand_contract::RuntimeFactRecord {
            scope: actingcommand_contract::RuntimeFactScope::Runtime,
            key: actingcommand_contract::CONFIG_OVERRIDES_FACT_KEY.to_owned(),
            value: actingcommand_contract::FactValue::RecordList(rows),
            observed_at_unix_ms: 0,
            source,
            ttl_ms: None,
        }),
    );
    records.extend(in_effect.parameter_fact_records(0, source));
    records
}

/// The error with the check-config stage that refused (Workflow #378 A6a: its outcome's
/// `stage`).
fn staged(mut error: ActingdError, stage: ActingdLocation) -> ActingdError {
    error.stage = Some(stage.location());
    error
}

/// A check-config refusal of the summary: its code and the stage that refused.
type Refusal = (Code, ActingdLocation);

/// A refusal with a registered code.
fn registered(code: impl Into<Code>, stage: ActingdLocation) -> Refusal {
    (code.into(), stage)
}

/// Workflow #360: a vision root whose model folders break the folder rule, as
/// `vision_model_folder_invalid` with each folder in `invalid_models` (Workflow #378 A6a); each
/// folder's reason is developer text until B4 codes it.
fn vision_folders_refused(folders: &[InvalidModelFolder]) -> ActingdError {
    let code = VisionListingCode::VisionModelFolderInvalid;
    let records = folders.iter().map(|folder| {
        Record::new()
            .model_name(&folder.name)
            .path(&folder.path)
            .failure_code(code)
    });
    let text = folders
        .iter()
        .map(|folder| {
            format!(
                "vision model folder '{}' is invalid: {}",
                folder.name, folder.reason
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    ActingdError::refused(code, Outcome::new(code).invalid_models(records)).with_detail(text)
}

/// Everything `summarize` reports once every check passed: the registry as configured and
/// the declarations only startup can complete.
struct CheckedAssembly {
    host: RuntimeHostConfig,
    registry: ExecutionBackendRegistry,
    modes: BTreeMap<String, ScheduledExecutionMode>,
    deferred: BTreeMap<String, InstanceBindingKey>,
    mumu_root: Option<PathBuf>,
    policy_configured: bool,
    manifest: RuntimeConfigManifest,
    /// Workflow #387 D1b: the configuration layers read, as startup records `config.selection`.
    config_selection: Option<actingcommand_contract::ConfigSelection>,
    /// Workflow #337: the install root's adb and its state; `None` outside an install root.
    adb_default: Option<config::ac_adb::AdbDefault>,
    /// Workflow #360: the listed vision root; `None` when `vision` is absent.
    vision: Option<serde_json::Value>,
    /// Since 0.12.205: the handsets the private binding file binds no device to, in configuration
    /// order.
    unbound_handsets: Vec<String>,
    /// Workflow #398 RD-1b: the aliases the private binding file binds that no handset instance
    /// has, in file order.
    unused_device_bindings: Vec<String>,
    /// Workflow #479 F-3a: the iOS handsets when `acib` is not where their captures run it from.
    acib_missing: Option<config::AcibMissing>,
    /// Workflow #369 S6a: the instances whose `start_emulator` is `true`.
    emulator_autostart: Vec<String>,
    /// Workflow #437 MAPP-1: the device group of each entry that names one, by alias.
    device_groups: BTreeMap<String, String>,
    /// Workflow #501 S2 fix round 2: one `external_runner_unavailable` per external runner the
    /// assembly set aside, in identifier order.
    external_runners_unavailable: Vec<Outcome>,
    /// External runners R1: one `external_runner_not_attached` per external runner that names no
    /// application, in identifier order.
    external_runners_unattached: Vec<Outcome>,
}

/// Workflow #361 C3: `policy_plan`, startup's catalog plan as previewed from the ledger.
/// In composer mode the driver is on without an explicit catalog to preview.
fn policy_plan_report(preview: &CatalogPreview, policy_configured: bool) -> serde_json::Value {
    let phases = preview.phases();
    let generation = |generation: Option<&CatalogGeneration>| {
        generation.map_or(serde_json::Value::Null, |generation| {
            json!({
                "catalog_id": generation.catalog_id(),
                "catalog_version": generation.catalog_version(),
                "catalog_hash": generation.catalog_hash(),
            })
        })
    };
    let ids = |records: &[actingcommand_contract::ApprovalDecisionRecord]| {
        records
            .iter()
            .map(|record| record.approval_id().to_owned())
            .collect::<Vec<_>>()
    };
    json!({
        "state": if preview.state_root_present() { "read" } else { "state_root_absent" },
        "active": generation(preview.active()),
        "driver": if policy_configured { "on" } else { "off" },
        "configured": generation(preview.configured()),
        "plan": preview.plan().map(|plan| plan.as_str()),
        "approvals": preview.approvals().map(|approvals| json!({
            "record": ids(approvals.record()),
            "reapprove": ids(approvals.reapprove()),
            "revoke": ids(approvals.revoke()),
        })),
        // Review P4: the time of each phase, so a slow ledger read is measured, not guessed.
        "phase_ms": {
            "compile": phases.compile_ms,
            "ledger": phases.ledger_ms,
            "projection": phases.projection_ms,
            "approvals": phases.approvals_ms,
            "total": phases.total_ms,
        },
    })
}

/// The check-config stage `config_vision` (Workflow #360; Workflow #407 GPU-1 D): the vision
/// root inspected exactly as startup inspects it, its report, and what it notes. A refusal of
/// the root, or a model folder that breaks the folder rule, fails the check. For a `directml`
/// section the report's `directml` lists every DXGI adapter and the one the identity resolves
/// to, and a section DirectML cannot run (no single physical adapter with the identity, or
/// `ort\DirectML.dll` off the pin) is one `vision_gpu_unavailable` note at stage
/// `config_vision`, never a refusal (design §1.4).
pub(super) fn check_vision(
    vision: &config::ConfiguredVision,
) -> Result<(serde_json::Value, Vec<Outcome>), ActingdError> {
    let inventory = vision.inspect().map_err(|refused| {
        staged(
            ActingdError::refused(refused.code, refused.outcome())
                .with_detail(refused.message.clone()),
            ActingdLocation::ConfigVision,
        )
    })?;
    if !inventory.listing.invalid.is_empty() {
        return Err(staged(
            vision_folders_refused(&inventory.listing.invalid),
            ActingdLocation::ConfigVision,
        ));
    }
    let mut report = vision_report(vision, &inventory);
    let mut notes = Vec::new();
    if let (Some(directml), Some(library)) = (vision.directml(), &inventory.directml_library) {
        let finding = directml.find(library);
        report["directml"] = serde_json::to_value(directml_report(directml, library, &finding))
            .map_err(|_| {
                staged(
                    ActingdError::process(ActingdCode::CheckConfigReportEncodeFailed),
                    ActingdLocation::ConfigVision,
                )
            })?;
        notes.extend(finding.warning(ActingdLocation::ConfigVision));
    }
    Ok((report, notes))
}

/// A vocabulary token in a report, written as its token.
struct Token<T>(T);

impl<T: VocabularyToken> Serialize for Token<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.token())
    }
}

/// Workflow #407 GPU-1 D (design §6.3): `vision.directml`, what a `directml` section finds before
/// ONNX Runtime is initialised.
#[derive(Serialize)]
struct DirectmlReport {
    expected_identity: String,
    gpu_fallback: Token<GpuFallback>,
    /// Every DXGI adapter, in `EnumAdapters1` order.
    adapters: Vec<DirectmlAdapterReport>,
    /// The adapter the identity resolves to; `null` when none does.
    resolved: Option<DirectmlResolvedReport>,
    /// Why DirectML cannot be used; `null` when it can.
    unavailable_reason: Option<Token<GpuUnavailableReason>>,
    /// The three pinned runtime files; ONNX Runtime's two are always `ok` in a report (any
    /// other state refuses the root).
    runtime_pin: DirectmlRuntimePinReport,
    /// NN models run on the CPU under `directml` (design §9 Q7).
    nn_execution_provider: Token<OnnxExecutionProvider>,
}

/// One DXGI adapter as the listing observed it. Since 0.12.205 `vision manifest --adapters` lists
/// the adapters so too.
#[derive(Serialize)]
pub(super) struct DirectmlAdapterReport {
    dxgi_index: u32,
    identity: String,
    /// Valid until the next boot; an observation, never compared.
    luid: String,
    physical: bool,
    software: bool,
    indirect_display: bool,
    paravirtualized: bool,
    /// `bus:device.function`, `null` when the kernel did not give it.
    pci_address: Option<String>,
}

impl DirectmlAdapterReport {
    pub(super) fn of(adapter: &DxgiAdapter) -> Self {
        Self {
            dxgi_index: adapter.dxgi_index,
            identity: adapter.identity(),
            luid: adapter.luid.to_string(),
            physical: adapter.physical(),
            software: adapter.software(),
            indirect_display: adapter.indirect_display(),
            paravirtualized: adapter.paravirtualized(),
            pci_address: adapter.pci_address().map(|address| address.to_string()),
        }
    }
}

#[derive(Serialize)]
struct DirectmlResolvedReport {
    dxgi_index: u32,
    luid: String,
}

#[derive(Serialize)]
struct DirectmlRuntimePinReport {
    onnxruntime: Token<FileState>,
    providers_shared: Token<FileState>,
    directml: Token<FileState>,
}

fn directml_report(
    directml: &config::ConfiguredDirectml,
    library: &actingcommand_vision_ffi::PinnedFileCheck,
    finding: &config::DirectmlFinding,
) -> DirectmlReport {
    DirectmlReport {
        expected_identity: directml.device().expected_identity.clone(),
        gpu_fallback: Token(directml.gpu_fallback()),
        adapters: finding
            .resolution
            .adapters
            .iter()
            .map(DirectmlAdapterReport::of)
            .collect(),
        resolved: finding
            .resolution
            .decision
            .as_ref()
            .ok()
            .map(|adapter| DirectmlResolvedReport {
                dxgi_index: adapter.dxgi_index,
                luid: adapter.luid.to_string(),
            }),
        unavailable_reason: finding.unavailable().map(Token),
        runtime_pin: DirectmlRuntimePinReport {
            onnxruntime: Token(FileState::Ok),
            providers_shared: Token(FileState::Ok),
            directml: Token(library.state),
        },
        nn_execution_provider: Token(OnnxExecutionProvider::Cpu),
    }
}

/// The vision root as listed: its path, execution provider and every model folder.
fn vision_report(
    vision: &config::ConfiguredVision,
    inventory: &config::VisionInventory,
) -> serde_json::Value {
    json!({
        "root": inventory.root.to_string_lossy(),
        "execution_provider": vision.execution_provider().as_str(),
        "onnxruntime_library": inventory.runtime.onnxruntime_library.to_string_lossy(),
        "ocr_models": inventory
            .listing
            .ocr
            .iter()
            .map(|spec| json!({
                "model_ref": spec.model_ref,
                "layout": spec.layout.as_str(),
                "detector": spec.detector_path.is_some(),
                "description_sha256": spec.description_sha256,
                "languages": spec.description.languages,
            }))
            .collect::<Vec<_>>(),
        "nn_models": inventory
            .listing
            .nn
            .iter()
            .map(|spec| json!({
                "model_ref": spec.model_ref,
                "description_sha256": spec.description_sha256,
                "languages": spec.description.languages,
            }))
            .collect::<Vec<_>>(),
    })
}

/// The report of a configuration that passed, and what the check noted beside it (Workflow
/// #378 A6a: the `note` links of `check_config_passed`, which were v1's `warnings` and
/// `mumu_root_unresolved`).
fn summarize(
    config_path: &Path,
    checked: &CheckedAssembly,
    resource_packages: &BTreeMap<String, InstanceResourcePackage>,
) -> Result<(serde_json::Value, Vec<Outcome>), Refusal> {
    let registry = &checked.registry;
    let mut instances = registry
        .instance_aliases()
        .into_iter()
        .map(|alias| {
            let mode = match checked.modes.get(&alias) {
                Some(ScheduledExecutionMode::DeviceRegistry) => "device_registry",
                Some(ScheduledExecutionMode::FixtureSimulation) => "fixture_simulation",
                None => {
                    return Err(registered(
                        SharedCode::ExecutionBackendRegistryIncomplete,
                        ActingdLocation::ConfigValidate,
                    ));
                }
            };
            // The startup package as assembled: its locator, neither opened nor hashed
            // (Workflow #336 PKG-S4: no digest).
            let startup_package = checked
                .host
                .startup_packages()
                .get(&alias)
                .map(|request| json!({ "package": request.package_path() }));
            // The effective stuck-recovery ladder settings (slice #316-B4): the instance's own,
            // or the `recovery_ladder` section's (Workflow #387 D1c).
            let stuck_recovery = checked
                .host
                .stuck_recovery()
                .get(&alias)
                .copied()
                .ok_or_else(|| {
                    registered(
                        SharedCode::ExecutionBackendRegistryIncomplete,
                        ActingdLocation::ConfigValidate,
                    )
                })?;
            if let Some(key) = checked.deferred.get(&alias) {
                // Bound at startup by one MuMuManager discovery run; nothing is spawned here.
                return Ok(json!({
                    "alias": alias,
                    "mode": mode,
                    "binding": "discovery_pending",
                    "instance_index": key.index(),
                    "instance_name": key.name(),
                    "startup_package": startup_package,
                    "stuck_recovery": stuck_recovery.enabled,
                    "stuck_recovery_cooldown_secs": stuck_recovery.cooldown_secs,
                    // Workflow #369 S6a: started by the daemon when stopped at its start (S6c).
                    "start_emulator": checked.emulator_autostart.contains(&alias),
                }));
            }
            let resolved = registry.resolve(&alias).ok_or_else(|| {
                registered(
                    SharedCode::ExecutionBackendRegistryIncomplete,
                    ActingdLocation::ConfigValidate,
                )
            })?;
            // Workflow #398 RD-1b: a handset is addressed by its serial and has no host or port.
            let endpoint = resolved
                .adb_endpoint()
                .and_then(ResolvedInstanceEndpoint::bound)
                .filter(|endpoint| endpoint.handset().is_none());
            Ok(json!({
                "alias": alias,
                "mode": mode,
                "binding": "explicit",
                "adb_host": endpoint.map(ResolvedAdbEndpoint::host),
                "adb_port": endpoint.map(ResolvedAdbEndpoint::port),
                "startup_package": startup_package,
                "stuck_recovery": stuck_recovery.enabled,
                "stuck_recovery_cooldown_secs": stuck_recovery.cooldown_secs,
            }))
        })
        .collect::<Result<Vec<_>, _>>()?;
    // The admitted default resource package, only on an instance that declares one.
    for entry in &mut instances {
        if let Some(package) = entry["alias"]
            .as_str()
            .and_then(|alias| resource_packages.get(alias))
        {
            entry["resource_package"] = json!(package);
        }
        // Workflow #437 MAPP-1: the device group, only on an entry that names one.
        if let Some(group) = entry["alias"]
            .as_str()
            .and_then(|alias| checked.device_groups.get(alias))
        {
            entry["device_group"] = json!(group);
        }
    }
    // Workflow #336 PKG-S1: every `resource_package` directory is admitted in full by its path,
    // so none is left unchecked.
    let mut not_checked = NOT_CHECKED.to_vec();
    let mut notes = Vec::new();
    let (mumu_root, mumu_root_unresolved) =
        mumu_root_report(checked.mumu_root.as_deref(), &mut SystemMumuManagerReads);
    if let Some(unresolved) = mumu_root_unresolved {
        not_checked.push(MUMU_DISCOVERY_NOT_CHECKED);
        notes.push(unresolved);
    }
    // Since 0.12.205 (`contracts/device-binding.md`, "The private binding file"; before, the first
    // one refused the whole configuration): each handset the private binding file binds no device
    // to. A start registers it unbound, schedules nothing on it and runs every other instance, so
    // one phone's binding stops neither a start nor an update.
    notes.extend(
        checked
            .unbound_handsets
            .iter()
            .map(|alias| Outcome::new(ActingdCode::DeviceBindingMissing).alias(alias)),
    );
    // Workflow #398 RD-1b: each alias the private binding file binds that no handset has.
    notes.extend(
        checked
            .unused_device_bindings
            .iter()
            .map(|alias| Outcome::new(ActingdCode::DeviceBindingUnused).alias(alias)),
    );
    // Workflow #479 F-3a (`contracts/device-binding.md`, "An iOS handset"): `acib` missing is a
    // note, never a refusal: a configuration that names an iOS handset passes while the release
    // does not carry the program, and those handsets' captures answer `acib_missing`.
    notes.extend(checked.acib_missing.as_ref().map(config::AcibMissing::note));
    // Workflow #453 S2 (`contracts/scheduling-pause.md`, "Pauses held at a first start"): with an
    // entry that declares `start_paused`, a `ledger_observer.tag.workbench_patterns` in effect that
    // leaves out `host.start_pause_applied` leaves the fact unclassified. Today's start still
    // reads it (it replays the program facts from the snapshot and every later record whatever
    // the tags; the list decides only the index row and the synchronous write), but the rule for
    // program state is tagged records and a later ledger change is to load by tag, so the note
    // asks for the key. Read only for such a configuration: one without the member is reported
    // as before.
    if !checked.host.start_paused().is_empty() {
        let workbench_patterns =
            actingcommand_runtime_config::EffectiveConfig::from_manifest(&checked.manifest)
                .and_then(|effective| effective.ledger_observer())
                .map_err(|failure| {
                    registered(
                        failure.failure_code().code(),
                        ActingdLocation::ConfigAssemble,
                    )
                })?
                .tag_workbench_patterns;
        notes.extend(actingcommand_runtime_host::start_pause_tag_note(
            true,
            &workbench_patterns,
        ));
    }
    // Workflow #501 S2 fix round 2 (`contracts/runtime-config.md`, "External runners"): an
    // external runner one of whose files is not there, cannot be read or has another digest is a
    // note, never a refusal: a start sets it aside and goes on, and the host's recheck before each
    // start of its program keeps it from running while the file stays so.
    notes.extend(checked.external_runners_unavailable.iter().cloned());
    // External runners R1: so is one attached to no application.
    notes.extend(checked.external_runners_unattached.iter().cloned());
    notes.extend(live_view_stream_notes(checked)?);
    let bind_address = checked.host.bind_address();
    // The new tunables (Workflow #318, cfg2) echoed from the manifest, so this report and
    // `actingctl status --config` cannot disagree; since Workflow #385 P-c rows of the
    // `performance` section.
    let performance = json!({
        "pressure_start_samples": manifest_integer(
            &checked.manifest,
            actingcommand_runtime_config::performance::monitor::PRESSURE_START_SAMPLES,
        )?,
        "pressure_end_samples": manifest_integer(
            &checked.manifest,
            actingcommand_runtime_config::performance::monitor::PRESSURE_END_SAMPLES,
        )?,
    });
    let mut device_paths = serde_json::Map::new();
    for name in DEVICE_PATH_NAMES {
        let value = match manifest_parameter(&checked.manifest, &format!("device_paths.{name}")) {
            Some(ConfigParameter {
                value: FactScalar::String(path),
                source,
                ..
            }) => json!({ "path": path, "source": source.as_str() }),
            Some(_) => {
                return Err(registered(
                    ActingdCode::ConfigManifestIncomplete,
                    ActingdLocation::ConfigAssemble,
                ));
            }
            None => serde_json::Value::Null,
        };
        device_paths.insert(name.to_owned(), value);
    }
    let mut report = json!({
        "config_path": config_path.to_string_lossy(),
        "state_root": checked.host.state_root().to_string_lossy(),
        "bind_host": bind_address.ip().to_string(),
        "bind_port": bind_address.port(),
        "instance_count": instances.len(),
        "instances": instances,
        "policy_configured": checked.policy_configured,
        "performance": performance,
        "device_paths": device_paths,
        "config_manifest": checked.manifest,
        // Workflow #387 D1b: what startup records as `config.selection`; the build compares
        // `defaults_sha256` with the shipped defaults file.
        "config_selection": checked.config_selection,
        "not_checked": not_checked,
        "mumu_root": mumu_root,
        // Workflow #337: `null` outside an install root, else `{ path, state }`.
        "adb_default": checked
            .adb_default
            .as_ref()
            .map(config::ac_adb::AdbDefault::report),
        // Workflow #360: `null` when `vision` is absent, else the listed vision root.
        "vision": checked.vision,
    });
    // Workflow #373 NAV-6 (M-373 §7): the standard-pack root as startup reads it (root files
    // only, no package admitted). A broken game root is that game's problem and one note, its
    // problem's outcome; the configuration itself is not refused. Workflow #357 DB-1 (register
    // §1.65 TB3): each sound root lists its tables; a refused table and an expired column are
    // notes too, judged on the system clock.
    let now_unix_ms = system_unix_ms().map_err(|_| {
        registered(
            SharedCode::SystemClockInvalid,
            ActingdLocation::ConfigAssemble,
        )
    })?;
    let standard_packs = inspect_standard_packs(checked.host.standard_packs_root(), now_unix_ms);
    notes.extend(standard_packs.root_problem.iter().cloned());
    notes.extend(
        standard_packs
            .problems()
            .map(|(_, problem)| problem.clone()),
    );
    notes.extend(standard_packs.table_notes());
    report["standard_packs"] = serde_json::to_value(&standard_packs).map_err(|_| {
        registered(
            ActingdCode::CheckConfigReportEncodeFailed,
            ActingdLocation::ConfigAssemble,
        )
    })?;
    Ok((report, notes))
}

/// The console's live view, S6 (since 0.12.190; `contracts/live-view.md`, "The managed stream"):
/// the entries of the file's `live_view.display_stream.instances` that do nothing, one
/// `config_live_view_stream_instance_unusable` each, never a refusal, judged as the start judges
/// the list in effect: an application of the device registry that is no handset is on an emulator,
/// running or not.
fn live_view_stream_notes(checked: &CheckedAssembly) -> Result<Vec<Outcome>, Refusal> {
    let stream = actingcommand_runtime_config::EffectiveConfig::from_manifest(&checked.manifest)
        .and_then(|effective| effective.live_view())
        .map_err(|failure| {
            registered(
                failure.failure_code().code(),
                ActingdLocation::ConfigAssemble,
            )
        })?
        .display_stream;
    let aliases = checked.registry.instance_aliases();
    Ok(stream.unusable_instances(&|alias| {
        aliases.iter().any(|known| known == alias).then(|| {
            let simulated = matches!(
                checked.modes.get(alias),
                Some(ScheduledExecutionMode::FixtureSimulation)
            );
            let handset = checked.registry.resolve(alias).is_some_and(|resolved| {
                resolved
                    .adb_endpoint()
                    .and_then(ResolvedInstanceEndpoint::bound)
                    .and_then(ResolvedAdbEndpoint::handset)
                    .is_some()
            });
            !simulated && !handset
        })
    }))
}

/// Workflow #411 B15 R7: the remedy choice lists of the configuration: the section's
/// (`scheduling.remedy.choices`), then each instance's own list the file sets
/// (`instance.<instance id>.scheduling.remedy.choices`), in manifest order. An instance without
/// its own list takes the section's, which is checked once.
fn remedy_choice_lists(
    manifest: &RuntimeConfigManifest,
) -> Result<
    Vec<actingcommand_runtime_host::RemedyChoiceList>,
    actingcommand_runtime_config::ConfigFailure,
> {
    let effective = actingcommand_runtime_config::EffectiveConfig::from_manifest(manifest)?;
    let mut lists = vec![actingcommand_runtime_host::RemedyChoiceList {
        instance_id: None,
        rows: effective.scheduling()?.remedy.rows,
    }];
    for parameter in &manifest.parameters {
        if parameter.source != actingcommand_contract::ConfigParameterSource::Explicit {
            continue;
        }
        let Some((row, Some(instance_id))) = actingcommand_runtime_config::find_row(&parameter.key)
        else {
            continue;
        };
        if row.name
            != actingcommand_runtime_config::KeyName::PerInstance(
                actingcommand_runtime_config::scheduling::REMEDY_CHOICES,
            )
        {
            continue;
        }
        lists.push(actingcommand_runtime_host::RemedyChoiceList {
            instance_id: Some(instance_id.to_owned()),
            rows: effective.remedy(instance_id)?.rows,
        });
    }
    Ok(lists)
}

/// One manifest parameter by key; `None` when the manifest does not carry it.
fn manifest_parameter<'a>(
    manifest: &'a RuntimeConfigManifest,
    key: &str,
) -> Option<&'a ConfigParameter> {
    manifest
        .parameters
        .iter()
        .find(|parameter| parameter.key == key)
}

/// `{ "value": <integer>, "source": <source> }` of a parameter the manifest must carry as
/// an integer; anything else is an incomplete manifest, refused rather than filled in.
fn manifest_integer(
    manifest: &RuntimeConfigManifest,
    key: &str,
) -> Result<serde_json::Value, Refusal> {
    match manifest_parameter(manifest, key) {
        Some(ConfigParameter {
            value: FactScalar::Integer(value),
            source,
            ..
        }) => Ok(json!({ "value": value, "source": source.as_str() })),
        _ => Err(registered(
            ActingdCode::ConfigManifestIncomplete,
            ActingdLocation::ConfigAssemble,
        )),
    }
}

/// The MuMu install root the daemon would use: the configured `mumu_root`, else one
/// read-only `resolve_mumu_manager_with(None, reads)` run (running process, uninstall registry,
/// vendor folders). `MuMuManager.exe` is never run; no instance is started or stopped. A failed
/// resolution is reported as `null` plus its outcome, a note of the passed check, never
/// refused: the Nemu resolution reason, else `provider_native_failed` with the device failure's
/// category, as provider startup records it (Workflow #378 A6a: was v1's
/// `mumu_root_unresolved`). Workflow #503 NOISE-B: the resolver's process listing is `reads`'
/// (the program's [`SystemMumuManagerReads`], bounded at 60 s; a test injects its own), and a
/// listing past its bound is such a failed resolution.
pub(crate) fn mumu_root_report(
    configured: Option<&Path>,
    reads: &mut dyn MumuManagerReads,
) -> (serde_json::Value, Option<Outcome>) {
    if let Some(root) = configured {
        return (
            json!({ "path": root.to_string_lossy(), "source": "config" }),
            None,
        );
    }
    match resolve_mumu_manager_with(None, reads) {
        Ok(resolved) => (
            json!({
                "path": resolved.install_root.to_string_lossy(),
                "source": mumu_root_source(resolved.source),
            }),
            None,
        ),
        Err(error) => (
            serde_json::Value::Null,
            Some(config::device_failure_outcome(&error, None)),
        ),
    }
}

/// `ExplicitRoot` is the configured root; the resolver rungs reuse the install source words.
/// Workflow #453 S10: `actingd discover` reports its installation's source with these words.
pub(super) fn mumu_root_source(source: MumuManagerSource) -> &'static str {
    match source {
        MumuManagerSource::ExplicitRoot => "config",
        MumuManagerSource::RunningProcess => MumuInstallSource::RunningProcess.as_str(),
        MumuManagerSource::RegistryUninstall => MumuInstallSource::RegistryUninstall.as_str(),
        MumuManagerSource::VendorEnumeration => MumuInstallSource::VendorEnumeration.as_str(),
    }
}

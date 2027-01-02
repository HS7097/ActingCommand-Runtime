// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #336 L6 (§12.4-§12.6, R21, R22, R25; `contracts/policy-suspension.md`): the failure
//! identity a scheduled run's live settlement writes as its `policy.execution_recorded`
//! `failure.failure_identity`, beside the failure's `outcome` (Workflow #378 A2-P): a
//! `linear_steps` run's, and since Workflow #390 EXEC-3 (FCM E-02) a page-graph run's.
//!
//! The scheduled path records, by decision id, what preparation resolved: whether the main
//! package was admitted and is `linear_steps`, its game, and the prerequisite chain layer by
//! layer (§5.2.1 last item). The settlement reads it with the run's own task rows and error
//! frames, compares the error frame with the previous failure's only when the identity prefix
//! repeats, and writes the identity. Replay never compares: it reads the recorded identity.
//!
//! Workflow #336 PKG-S3 (M-PKG §3.3): the settlement is one of the two places a package's
//! content hash is measured. It measures the main package and each layer the run resolved, at
//! the paths the run used, and records their hash prefixes in the identity (`x` for a package
//! it could not measure, D18).
//!
//! Workflow #386 SR-3 (scheduling model §2.4 item 2): a scheduled run's preparation suspends its
//! task package at the first refusal with a suspend code, and the background admission after
//! start suspends the bound packages it refuses so (`crate::pack_admission`).

use super::contained_task::{PackageLoad, RefusedPackage, prepare_measured_naming_refusal};
use super::entry_blocks::{EntryMarks, EntrySettlement, display_refusal};
use super::policy_outcome::{SettlementRead, policy_dispatch_intent};
use super::*;
use crate::codes::{BreakInProblem, HostCode, HostLocation};
use crate::failure_identity::{
    FailureIdentity, IdentityFrame, IdentityLayer, IdentityPackage, MISSING_HASH,
    RERUN_ONLY_BACKEND_FAILURES, content_hash_prefix, encode_failure_base, entry_checked,
    entry_passed, failed_at_entry, failure_accumulates, failure_detail_fingerprint, failure_key,
    failure_rows, failure_step, identifier_text, in_restart_segment, locate_error_frame,
    navigation_failure_code, navigation_layer_failure,
};
use crate::suspension_lift::{
    LiftCheckTime, SuspensionLiftView, measure_package_hash, standard_pack_root_hash,
};
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_contract::scheduled_failure_code_str;
use actingcommand_execution_kernel::{FailureFrameVerdict, compare_failure_frames};
use actingcommand_ledger::LedgerArtifactReference;

/// One prerequisite layer a scheduled run resolved, outermost first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ResolvedLayer {
    pub(super) package_id: String,
    /// The game and server whose return-home package this layer is.
    pub(super) return_home: Option<(String, String)>,
    /// Workflow #373 NAV-3a: where the standard-pack registry put the package for the run;
    /// `None` when it did not bind it.
    pub(super) package_path: Option<PathBuf>,
}

/// What a scheduled run's preparation resolved, from the scheduled path's entry until its
/// execution record is written. Memory only.
#[derive(Debug, Clone, Default)]
pub(super) struct ScheduledResolution {
    /// `None` until the main package is admitted.
    main: Option<ScheduledMain>,
    /// Workflow #490 ENTRY-A: what the run's start knew of its instance's entry blocks and
    /// recoveries, which its settlement compares when the run failed at its entry.
    marks: EntryMarks,
}

/// Workflow #490 ENTRY-A: a failed scheduled run's input for its settlement and, when the run
/// failed at its entry (`failed_at_entry`), its failure does not accumulate and the instance's
/// recovery ladder takes it at the task stage, what its start knew of its instance (`entry`): the
/// settlement then settles it as a condition of the instance and blocks the instance (fix round 4,
/// ruling 1: always; it never counts against its rule); `entry` is
/// [`EntrySettlement::TargetStarted`] for a run whose main package started.
pub(super) struct ScheduledFailure {
    pub(super) input: PolicyExecutionInput,
    pub(super) entry: Option<EntrySettlement>,
}

impl ScheduledFailure {
    /// A failure settled as before ENTRY-A.
    fn ordinary(input: PolicyExecutionInput) -> Self {
        Self { input, entry: None }
    }
}

#[derive(Debug, Clone)]
struct ScheduledMain {
    linear: bool,
    /// The admitted package's `package_id` and the path the run read it from.
    package_id: String,
    package_path: String,
    game: String,
    layers: Vec<ResolvedLayer>,
    /// Whether the whole prerequisite chain was resolved and admitted.
    resolved: bool,
    /// Workflow #463 U1b: the first 12 hex digits of a `linear_steps` package's content hash,
    /// measured when the run was prepared, at the path the run read it from; `None` for a
    /// page-graph package. Fix round 3 (items 1 and 2): `Err` for a `linear_steps` package whose
    /// content was not measured, with why (`content_unmeasured`), which the host records before
    /// the run executes ([`HostShared::scheduled_run_past_break_in`]).
    content: Result<Option<String>, BreakInUnread>,
    /// Workflow #463 U1b fix round 2: the run's package began, its kernel run's
    /// `PackageAdmitted` recorded; false at the preparation. Only such a run counts in its pair's
    /// break-in.
    began: bool,
}

impl ScheduledMain {
    /// Workflow #463 U1b: the content its run was prepared with; `None` for a page-graph package
    /// and (fix round 3) for one whose content was not measured.
    fn measured_content(&self) -> Option<String> {
        match &self.content {
            Ok(content) => content.clone(),
            Err(_) => None,
        }
    }
}

/// Workflow #463 U1b fix round 3 (`contracts/policy-suspension.md`, "A break-in that cannot be
/// read"): what of a scheduled run's break-in could not be established, `policy_break_in_unread`'s
/// `break_in_problem`, with the failure behind it: its code (`failure_code`, when the catalog
/// registers it) and its outcome (`caused_by`).
#[derive(Debug, Clone)]
pub(super) struct BreakInUnread {
    problem: BreakInProblem,
    failure_code: Option<Code>,
    cause: Option<Outcome>,
}

impl BreakInUnread {
    /// The containment could not measure the package: `content_unmeasured`, with the
    /// containment's code when its refusal names one.
    fn unmeasured(code: Option<Code>) -> Self {
        Self {
            problem: BreakInProblem::ContentUnmeasured,
            failure_code: code,
            cause: code.map(Outcome::new),
        }
    }

    /// A read the content's measurement needs failed: `content_unmeasured`.
    fn content_unread(error: RuntimeHostError) -> Self {
        Self::failed(BreakInProblem::ContentUnmeasured, &error)
    }

    /// A read the verdict needs failed: `record_unread`.
    fn record_unread(error: RuntimeHostError) -> Self {
        Self::failed(BreakInProblem::RecordUnread, &error)
    }

    fn failed(problem: BreakInProblem, error: &RuntimeHostError) -> Self {
        Self {
            problem,
            failure_code: Code::relayed(error.code()),
            cause: Some(error.record_outcome()),
        }
    }

    /// `policy_break_in_unread` of the scheduled run of `context`.
    fn outcome(&self, context: &PolicyRunContext) -> Outcome {
        let outcome = Outcome::new(HostCode::PolicyBreakInUnread)
            .operation(HostLocation::RunScheduledContainedTask)
            .task_id(context.catalog_task_id())
            .instance_id(context.instance_alias())
            .break_in_problem(self.problem);
        let outcome = match self.failure_code {
            Some(code) => outcome.failure_code(code),
            None => outcome,
        };
        match &self.cause {
            Some(cause) => outcome.caused_by(cause.clone()),
            None => outcome,
        }
    }
}

/// A scheduled run's admitted package, its prerequisite chain, its load and (Workflow #373
/// NAV-6, NAV-5; Workflow #392 DA-2a) its standard-pack data.
pub(super) type PreparedScheduledPackage = (
    PreparedContainedTask,
    Vec<PreparedContainedTask>,
    PackageLoad,
    super::standard_pack::RunStandardPack,
);

/// Two error frames compared (§12.5); `Unavailable` names why they could not be.
enum FrameComparison {
    Similar,
    Different,
    Unavailable(&'static str),
}

impl HostShared {
    /// The configuration a paused pair's suspension is lifted against (§12.7), checked now:
    /// a package measured within `scheduling.suspension.lift_check_min_interval_ms` is not
    /// measured again (Workflow #336 PKG-S3).
    pub(super) fn suspension_lift_view<'a>(
        &'a self,
        manifest: &'a ProcedureManifest,
    ) -> RuntimeHostResult<SuspensionLiftView<'a>> {
        let time = LiftCheckTime {
            monotonic_ms: self.monotonic_ms()?,
            min_interval_ms: self.lift_check_min_interval_ms()?,
        };
        Ok(SuspensionLiftView::new(
            manifest,
            self.standard_packs.root(),
            &self.lift_checks,
            time,
        ))
    }

    /// Registers a scheduled run's decision as it enters the scheduled path, with what is known
    /// then of its instance's entry blocks (Workflow #490 ENTRY-A), marking the run `run_id` as
    /// one whose settlement is to come.
    pub(super) fn register_scheduled_resolution(
        &self,
        decision_id: &str,
        run_id: RunId,
        instance_id: InstanceId,
    ) -> Result<(), RequestFailure> {
        let marks = self.entry_settlement_pending(run_id, decision_id, instance_id)?;
        lock(
            &self.scheduled_resolutions,
            HostLocation::RegisterScheduledResolution,
        )?
        .insert(
            decision_id.to_owned(),
            ScheduledResolution { main: None, marks },
        );
        Ok(())
    }

    /// Admits a scheduled run's main package and resolves its prerequisite chain, recording
    /// both for the settlement, a refusal included. Workflow #373 NAV-6 and NAV-5: the run's
    /// standard-pack data are read first, so a run that navigates takes no return-home fallback.
    pub(super) fn prepare_scheduled_package(
        &self,
        decision_id: &str,
        instance_alias: &str,
        task_request: &ContainedTaskRequest,
        material_deadline: Instant,
        prerequisite_deadline: impl FnOnce() -> Result<Instant, RequestFailure>,
    ) -> Result<PreparedScheduledPackage, RequestFailure> {
        // Workflow #385 MEM-1: the main package's load, which the run's timing evidence carries.
        let templates = self.instance_templates(instance_alias)?;
        let (prepared, package_load) = match prepare_measured_naming_refusal(
            instance_alias,
            task_request,
            self.execution()?.vision_provider(),
            material_deadline,
            &templates,
        ) {
            Ok(prepared) => prepared,
            Err((failure, refused)) => {
                // Workflow #386 SR-3 (§2.4 item 2): the first refusal with a suspend code
                // suspends the task package.
                if let Some(refused) = refused {
                    self.suspend_refused_package(task_request.package_path(), &refused)?;
                }
                return Err(failure);
            }
        };
        // SCH-M ED-2: the package the expected duration of the tasks bound here reads. Workflow
        // #392: with its game and coordinate space, which a `DisplayRuleView` without a base reads.
        self.pack_admission.learn_prepared(
            task_request.package_path(),
            prepared.package_label(),
            crate::pack_admission::AdmittedPlace {
                game: prepared.game().to_owned(),
                resolution: prepared.resolution(),
            },
        )?;
        // A broken game root refuses the run as before, after its main package is recorded.
        // Workflow #392 DA-2b-B fix round 1 (review item 1): with the instance's own display rule
        // for a game that declares none, as a direct run's.
        let standard_pack = self.prepare_run_standard_pack(instance_alias, &prepared);
        let navigated = standard_pack.as_ref().is_ok_and(|standard_pack| {
            super::navigation::navigation_applies(standard_pack.interrupts.as_deref())
        });
        let mut layers = Vec::new();
        let chain = match &standard_pack {
            Ok(_) => self.resolve_prerequisite_chain_recorded(
                instance_alias,
                &prepared,
                navigated,
                prerequisite_deadline,
                &mut layers,
            ),
            Err(_) => Ok(Vec::new()),
        };
        let linear = prepared.execution_mode() == "linear_steps";
        // Workflow #463 U1b (`contracts/policy-suspension.md`, "Content hash"): a `linear_steps`
        // package's content, the one its pair's break-in counts, read-only, at the path the run
        // reads it from; a package that cannot be measured has none. Fix round 2 (review item
        // 1): through the lift checks' memory of each package location's content hash (PKG-S3),
        // so a location measured within `scheduling.suspension.lift_check_min_interval_ms`, by a
        // preparation or a lift check, is not measured again. Fix round 3 (items 1 and 2): a
        // content that is not measured fails no preparation; why is kept and recorded before the
        // run executes.
        let content = if linear {
            self.measure_break_in_content(task_request.package_path())
                .map(Some)
        } else {
            Ok(None)
        };
        let main = ScheduledMain {
            linear,
            package_id: prepared.package_label().to_owned(),
            package_path: task_request.package_path().to_owned(),
            game: prepared.game().to_owned(),
            layers,
            resolved: chain.is_ok(),
            content,
            began: false,
        };
        lock(
            &self.scheduled_resolutions,
            HostLocation::RecordScheduledResolution,
        )?
        .entry(decision_id.to_owned())
        .or_default()
        .main = Some(main);
        let mut standard_pack = standard_pack?;
        let chain = chain?;
        // Workflow #357 DB-2: the prerequisite layers' tables, as a direct run binds them.
        for layer in &chain {
            self.bind_run_tables(layer, &mut standard_pack.tables)?;
        }
        Ok((prepared, chain, package_load, standard_pack))
    }

    /// Workflow #386 SR-3 (§2.4 item 2): suspends the task package a scheduled run's preparation
    /// refused, when the refusal's code is a suspend code in effect.
    fn suspend_refused_package(
        &self,
        path: &str,
        refused: &RefusedPackage,
    ) -> RuntimeHostResult<()> {
        let settings = self.pack_admission_settings()?;
        if crate::pack_admission::suspends(&settings.suspend_codes, refused.code) {
            self.pack_admission
                .suspend(path, &refused.package_id, refused.code)?;
        }
        Ok(())
    }

    /// Workflow #386 SR-3 (§2.4 item 2): the task package admission after start, unless
    /// `scheduling.pack_admission.check_after_start` is off: each package location the procedure
    /// bindings name is admitted once; a refusal with a suspend code suspends its package. ROUT-L
    /// RL-1c: in composer mode it runs after the scheduler workbench's first check
    /// (`pack_admission_check`), against the composed bindings that check installed.
    pub(super) fn check_pack_admission(&self) -> RuntimeHostResult<()> {
        let settings = self.pack_admission_settings()?;
        if !settings.check_after_start {
            return Ok(());
        }
        let paths = match lock(&self.procedure_manifest, HostLocation::CheckPackAdmission)?.as_ref()
        {
            Some(manifest) => crate::pack_admission::bound_paths(manifest),
            None => return Ok(()),
        };
        self.admit_pack_locations(paths, &settings)
    }

    /// [`Self::check_pack_admission`] of the package locations `paths` (Workflow #513 B1-1b,
    /// the same admission of the packages of a game an instance added while the Runtime
    /// runs brought), unless `scheduling.pack_admission.check_after_start` is off.
    pub(super) fn check_pack_admission_of(&self, paths: BTreeSet<String>) -> RuntimeHostResult<()> {
        let settings = self.pack_admission_settings()?;
        if !settings.check_after_start {
            return Ok(());
        }
        self.admit_pack_locations(paths, &settings)
    }

    /// The admission of each package location of `paths` once under `settings`: a refusal with a
    /// suspend code suspends its package (Workflow #386 SR-3); it stops once a stop is requested.
    fn admit_pack_locations(
        &self,
        paths: BTreeSet<String>,
        settings: &actingcommand_runtime_config::PackAdmissionConfig,
    ) -> RuntimeHostResult<()> {
        for path in paths {
            if self.fatal.is_shutdown_requested() {
                break;
            }
            match crate::pack_admission::admit(&path, &settings.suspend_codes) {
                crate::pack_admission::Admission::Admitted { package_id, place } => {
                    self.pack_admission.learn(&path, &package_id, place)?;
                }
                crate::pack_admission::Admission::Suspend { package_id, code } => {
                    self.pack_admission.suspend(&path, &package_id, code)?;
                }
                crate::pack_admission::Admission::Refused => {}
            }
        }
        Ok(())
    }

    /// SCH-M ED-2 (§3.4 D-13): the `package_id` of the main package a scheduled run's
    /// preparation admitted, while its resolution is held (until its execution record is
    /// written); `None` for a run whose preparation admitted none, and for a dispatch no
    /// scheduled path ran.
    pub(super) fn scheduled_main_package(
        &self,
        decision_id: &str,
    ) -> RuntimeHostResult<Option<String>> {
        Ok(lock(
            &self.scheduled_resolutions,
            HostLocation::ReadScheduledResolution,
        )?
        .get(decision_id)
        .and_then(|resolution| resolution.main.as_ref())
        .map(|main| main.package_id.clone()))
    }

    /// Workflow #463 U1b (`contracts/policy-suspension.md`, "Content hash"): the content of the
    /// `linear_steps` package at `path` its pair's break-in counts, read-only, through the lift
    /// checks' memory (PKG-S3). Fix round 3 (items 1 and 2): no failure here fails the run's
    /// preparation; each is `content_unmeasured`: the containment's refusal (its code when it
    /// names one), and a failed read of the Runtime clock, of
    /// `scheduling.suspension.lift_check_min_interval_ms` or of the memory's lock.
    fn measure_break_in_content(&self, path: &str) -> Result<String, BreakInUnread> {
        // Test only: the containment cannot measure the package, as a package being replaced.
        #[cfg(test)]
        if self.take_break_in_failure_for_test(BreakInProblem::ContentUnmeasured) {
            return Err(BreakInUnread::unmeasured(None));
        }
        let time = LiftCheckTime {
            monotonic_ms: self.monotonic_ms().map_err(BreakInUnread::content_unread)?,
            min_interval_ms: self
                .lift_check_min_interval_ms()
                .map_err(BreakInUnread::content_unread)?,
        };
        self.lift_checks
            .current(path, time)
            .map_err(BreakInUnread::content_unread)?
            .map(|hash| content_hash_prefix(&hash))
            .map_err(BreakInUnread::unmeasured)
    }

    /// Workflow #463 U1b fix round 3, test only: whether a read of the break-in is armed to fail
    /// with `problem` ([`RuntimeHost::fail_next_break_in_read_for_test`]); taken once.
    #[cfg(test)]
    fn take_break_in_failure_for_test(&self, problem: BreakInProblem) -> bool {
        let mut armed = self
            .break_in_failure_for_test
            .lock()
            .expect("the break-in failure of the gate tests");
        if *armed == Some(problem) {
            *armed = None;
            true
        } else {
            false
        }
    }

    /// Workflow #463 U1b fix round 2 (review item 3; `contracts/policy-suspension.md`, "Only
    /// during a package's break-in"): the scheduled run of the dispatch `decision_id` began its
    /// package (its kernel run's `PackageAdmitted` is recorded), noted when its execution
    /// returns, before it is settled. A dispatch whose preparation admitted no main package
    /// notes nothing.
    pub(super) fn note_scheduled_package_began(&self, decision_id: &str) -> RuntimeHostResult<()> {
        if let Some(main) = lock(
            &self.scheduled_resolutions,
            HostLocation::RecordScheduledResolution,
        )?
        .get_mut(decision_id)
        .and_then(|resolution| resolution.main.as_mut())
        {
            main.began = true;
        }
        Ok(())
    }

    /// Workflow #463 U1b fix round 2 (review item 3): the content a settled run counts in its
    /// pair's break-in: the content its preparation measured
    /// ([`ScheduledMain::measured_content`]) of a run that began its package
    /// ([`Self::note_scheduled_package_began`]); `None` for a run that never began it (a refused
    /// preparation or outcome declaration, a failed switch, a refusal of the handset's start
    /// gate, a failed prerequisite layer, a stop before the run, an interruption), which is no
    /// run of the package, and (fix round 3) for a run whose content was not measured.
    pub(super) fn scheduled_begun_content(
        &self,
        decision_id: &str,
    ) -> RuntimeHostResult<Option<String>> {
        Ok(lock(
            &self.scheduled_resolutions,
            HostLocation::ReadScheduledResolution,
        )?
        .get(decision_id)
        .and_then(|resolution| resolution.main.as_ref())
        .filter(|main| main.began)
        .and_then(ScheduledMain::measured_content))
    }

    /// Workflow #463 U1b (`contracts/policy-suspension.md`, "A failure that pauses at its first
    /// occurrence"): whether the scheduled run of the dispatch `decision_id`, about to execute, is
    /// past its pair's break-in: its package content measured, the pair's break-in of that
    /// content holding at least `scheduling.suspension.break_in_runs` settled runs, and at least
    /// `scheduling.suspension.break_in_ms` passed on the Runtime clock since the first of them.
    /// A page-graph package, and a dispatch whose preparation admitted no main package, is not.
    ///
    /// Fix round 3 (item 3): what could not be established is the inner `Err`, the run's
    /// warning: the content its preparation did not measure (`content_unmeasured`), and a failed
    /// read of the two keys, of the pair's break-in in the decision memory or of the Runtime clock
    /// (`record_unread`). A lock of the host's own run state that another thread left broken (the
    /// scheduled runs' resolutions, the policy's state) is no read of the break-in: it is the outer
    /// `Err`, which every other read of that state sends up too.
    pub(super) fn scheduled_past_break_in(
        &self,
        decision_id: &str,
    ) -> RuntimeHostResult<Result<bool, BreakInUnread>> {
        let content = lock(
            &self.scheduled_resolutions,
            HostLocation::ReadScheduledResolution,
        )?
        .get(decision_id)
        .and_then(|resolution| resolution.main.as_ref())
        .map(|main| main.content.clone());
        let content = match content {
            Some(Ok(Some(content))) => content,
            Some(Err(unmeasured)) => return Ok(Err(unmeasured)),
            Some(Ok(None)) | None => return Ok(Ok(false)),
        };
        let settings = match self.break_in_settings() {
            Ok(settings) => settings,
            Err(error) => return Ok(Err(BreakInUnread::record_unread(error))),
        };
        let break_in = lock(self.policy()?, HostLocation::RunScheduledContainedTask)?
            .pair_break_in(decision_id);
        // Test only: the decision memory does not hold the run's dispatch.
        #[cfg(test)]
        let break_in = if self.take_break_in_failure_for_test(BreakInProblem::RecordUnread) {
            Err(RuntimeHostError::fatal(
                HostCode::PolicyDispatchUnknown,
                HostLocation::RunScheduledContainedTask,
                RuntimeErrorCode::RuntimeHalted,
            ))
        } else {
            break_in
        };
        let break_in = match break_in {
            Ok(break_in) => break_in,
            Err(error) => return Ok(Err(BreakInUnread::record_unread(error))),
        };
        let now_unix_ms = match self.runtime_clock_sample() {
            Ok(sample) => sample.unix_ms,
            Err(error) => return Ok(Err(BreakInUnread::record_unread(error))),
        };
        Ok(Ok(crate::policy_control::break_in_over(
            break_in.as_ref(),
            Some(content.as_str()),
            settings,
            now_unix_ms,
        )))
    }

    /// Workflow #463 U1b fix round 2 (review item 2; `contracts/policy-suspension.md`, "Only
    /// during a package's break-in"): whether the scheduled run of `context`, about to execute,
    /// ends a closing decision's unrecorded verdict with `page_confirmation_failed`
    /// ([`Self::scheduled_past_break_in`]). A break-in that cannot be established is no failure
    /// of the run: the run goes on as one outside its break-in (the ordinary code, no pause at its
    /// first occurrence), and one Warning `runtime.failed` with the run's links records
    /// `policy_break_in_unread` with its `break_in_problem` (fix round 3), the failure its
    /// `caused_by` link and, when registered, its code `failure_code`. What goes up instead, as
    /// it does from every other place that meets it, ends the run and poisons the Runtime: a
    /// broken lock of the host's run state (the outer `Err` of
    /// [`Self::scheduled_past_break_in`]) and a failure to build or write that record.
    pub(super) fn scheduled_run_past_break_in(
        &self,
        context: &PolicyRunContext,
    ) -> RuntimeHostResult<bool> {
        let unread = match self.scheduled_past_break_in(context.decision_id())? {
            Ok(past) => return Ok(past),
            Err(unread) => unread,
        };
        let outcome = unread.outcome(context);
        let links = self.policy_run_event_links(context)?;
        self.append_event_raw(
            EventSeverity::Warning,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                outcome.clone(),
                DiagnosticDetailDraft::new(
                    "policy_driver",
                    RuntimeLifecycleFailureStage::PolicyDriver.location(),
                    "runtime_host",
                    HostLocation::RunScheduledContainedTask.as_str(),
                ),
                AuditInput::new(),
            ),
        )?;
        self.fatal.report_warning(&outcome);
        Ok(true)
    }

    /// Drops a decision's resolution once its execution record is written.
    pub(super) fn forget_scheduled_resolution(&self, decision_id: &str) -> RuntimeHostResult<()> {
        lock(
            &self.scheduled_resolutions,
            HostLocation::ForgetScheduledResolution,
        )?
        .remove(decision_id);
        Ok(())
    }

    /// The policy execution input of a failed scheduled run (§12.4): the failure identity of a
    /// run whose main package was admitted (`linear_steps` or, Workflow #390 EXEC-3, page
    /// graph), or the original input for any other run; Workflow #490 ENTRY-A: with what its start
    /// knew of its instance when it failed at its entry ([`ScheduledFailure`]). A fatal error is
    /// marked.
    pub(super) fn scheduled_failure_identity(
        &self,
        context: &PolicyRunContext,
        failure: &RequestFailure,
        input: PolicyExecutionInput,
    ) -> RuntimeHostResult<ScheduledFailure> {
        let result = self.build_scheduled_failure_identity(context, failure, input);
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        }
        result
    }

    /// Workflow #490 ENTRY-A fix round 3 (ruling 6): at the failed lease end of the scheduled run
    /// `run_id`, before its settlement, whether its failure `code` is one the settlement will judge
    /// a failure at its entry, taken from what the host holds of the run in memory and reading no
    /// ledger: its chain was resolved (`ScheduledMain::resolved`), it checked its entry (a
    /// prerequisite chain, or `entry`'s `checked`: an `EntryRecoveryDecision` it recorded) and its
    /// main package never started (`entry`'s `started`: no `EntryTargetDisposition` `Started`
    /// recorded), and the code does not accumulate in the scope such a run fails in (the gate's or
    /// a layer's with a chain, `main` without one: `failure_accumulates`, outside the restart
    /// segment, which only lets more accumulate). So it never says "at the entry" for a run the
    /// settlement settles otherwise, and the settlement's own judgement stands. The code's class is
    /// the caller's to judge. A run whose settlement is not to come is no such run.
    pub(super) fn scheduled_run_at_entry(
        &self,
        run_id: RunId,
        code: &actingcommand_contract::outcome::CodeStr,
        entry: super::contained_task::RunEntry,
    ) -> RuntimeHostResult<bool> {
        Ok(self
            .scheduled_run_entry_checked(run_id, entry)?
            .is_some_and(|gated| {
                let scope = if gated { "gate" } else { "main" };
                !failure_accumulates(code, scope, false)
            }))
    }

    /// Workflow #490 ENTRY-A fix round 5 (CI on fix round 4's head: `gate_387_d1c`'s cell "the
    /// code excluded"): the first half of [`Self::scheduled_run_at_entry`], from what the host
    /// holds of the run `run_id` in memory: its chain was resolved, it checked its entry and its
    /// main package never started (`entry`). `Some(gated)` then (`gated`: a prerequisite chain or a
    /// page graph's own entry check), else `None`. The lease end of a failure the exclusion list
    /// keeps from starting a ladder stages the block's own recovery only for such a run: a run
    /// that started its main package never blocks its instance, so nothing is staged for it and
    /// nothing is let go at its settlement.
    pub(super) fn scheduled_run_entry_checked(
        &self,
        run_id: RunId,
        entry: super::contained_task::RunEntry,
    ) -> RuntimeHostResult<Option<bool>> {
        if entry.started {
            return Ok(None);
        }
        let Some(decision_id) = self.entry_settling_dispatch(run_id)? else {
            return Ok(None);
        };
        let shape = lock(
            &self.scheduled_resolutions,
            HostLocation::ReadScheduledResolution,
        )?
        .get(&decision_id)
        .and_then(|resolution| resolution.main.as_ref())
        .filter(|main| main.resolved)
        .map(|main| (!main.layers.is_empty(), main.linear));
        let Some((layered, linear)) = shape else {
            return Ok(None);
        };
        let gated = layered || (!linear && entry.checked);
        Ok((gated || entry.checked).then_some(gated))
    }

    fn build_scheduled_failure_identity(
        &self,
        context: &PolicyRunContext,
        failure: &RequestFailure,
        input: PolicyExecutionInput,
    ) -> RuntimeHostResult<ScheduledFailure> {
        let (outcome, class) = match input {
            PolicyExecutionInput::Failed { outcome, class, .. } => (outcome, class),
            PolicyExecutionInput::Succeeded => {
                return Ok(ScheduledFailure::ordinary(PolicyExecutionInput::Succeeded));
            }
            // Workflow #429 R-6b2 (register §1.314 R6B-4): a stop is no failure of its task: no
            // failure identity is computed for it.
            PolicyExecutionInput::Stopped { outcome } => {
                return Ok(ScheduledFailure::ordinary(PolicyExecutionInput::Stopped {
                    outcome,
                }));
            }
        };
        let code = scheduled_failure_code_str(&outcome);
        // Workflow #373 NAV-5 (M-373 §8.5): the package a navigation package refusal names.
        let invalid_package = (code.as_str()
            == HostCode::ContainedTaskNavigationPackageInvalid.as_str())
        .then(|| {
            outcome
                .value("package_id")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .flatten();
        let decision_id = context.decision_id();
        let (recorded, previous) = {
            let policy = lock(self.policy()?, HostLocation::ReadPolicyFailureIdentity)?;
            (
                policy.recorded_execution(decision_id).cloned(),
                policy
                    .latest_failure(context.catalog_task_id(), context.instance_alias())
                    .and_then(|(identity, decision)| {
                        identity.map(|identity| (identity.to_owned(), decision.to_owned()))
                    }),
            )
        };
        // §12.6 point 4: a dispatch that already has its execution record keeps its failure.
        if let Some(recorded) = recorded {
            return recorded_failure_input(recorded, outcome, class)
                .map(ScheduledFailure::ordinary);
        }
        // Workflow #378 A2-P: the failure's outcome is recorded as it is; only the identity
        // beside it is built here.
        let failed = |failure_identity: Option<String>| PolicyExecutionInput::Failed {
            outcome,
            failure_identity,
            class,
        };
        let resolution = lock(
            &self.scheduled_resolutions,
            HostLocation::ReadScheduledResolution,
        )?
        .get(decision_id)
        .cloned();
        let Some(resolution) = resolution else {
            // An internal miss records no identity and says so.
            self.record_scheduled_policy_diagnostic(
                context,
                &RuntimeHostError::request(
                    HostCode::PolicyFailureIdentityUnavailable,
                    HostLocation::BuildFailureIdentity,
                    RuntimeErrorCode::RuntimeUnavailable,
                )
                .with_native_detail(format!("decision_id={decision_id}")),
            )?;
            return Ok(ScheduledFailure::ordinary(failed(None)));
        };
        // A main package that was not admitted (its mode is unknown) records no identity.
        // Workflow #390 EXEC-3 (FCM E-02): a page-graph package records one as a `linear_steps`
        // package does, so its failure is rerun at once (R22) by the same rules.
        let Some(main) = resolution.main else {
            return Ok(ScheduledFailure::ordinary(failed(None)));
        };
        // LN-5 (#422, LEAN-L §3.3): each of the run's selections is read from the store page by
        // page at the head.
        // Incident 12-27 (`contracts/ledger-observer.md` §9.1): the settlement cannot go on without
        // them, so each waits for a busy writer.
        let query = |query: EventQuery| {
            let _waits = self.ledger.waive_reply_limit_on_this_thread();
            crate::recovery_read::read_through_head(&self.ledger, &query)
                .map_err(|_| ledger_error(HostLocation::ReadFailureIdentityRows))
        };
        let (rows, scope, operation, gated) = if main.resolved {
            let rows = failure_rows(context.run_id(), query)?;
            // A page-graph run's entry check is its gate, and its entry recovery package its
            // layer (EXEC-3).
            let gated = !main.layers.is_empty() || (!main.linear && entry_checked(&rows));
            let (scope, operation) = failure_step(&rows, gated);
            (rows, scope, operation, gated)
        } else {
            (
                Vec::new(),
                "prepare".to_owned(),
                "prepare".to_owned(),
                false,
            )
        };
        let restart_segment = scope == "main" && in_restart_segment(&rows, &main.game, main.linear);
        // Workflow #490 ENTRY-A: the run checked its entry and its main package never started. Any
        // other run whose chain was resolved started its main package, which starts its pair's
        // count from nothing (fix round 4); one that started it after an entry check it passed was
        // let in on its instance (fix round 3, kept for ruling 3 of fix round 4).
        let at_entry = main.resolved && failed_at_entry(&rows, gated);
        let started = (main.resolved && !at_entry).then(|| EntrySettlement::TargetStarted {
            entered: entry_passed(&rows),
        });
        // R25-2: an adb backend failure of a linear task that did not poison the run is rerun
        // only. Its class is already `Recoverable`: the terminal's `failure_severe` folds the
        // rule in where the failure arose, so the startup recovery and the ledger read the same
        // class (Workflow #378 A3 ruling 9).
        let rerun_only_backend = main.linear
            && RERUN_ONLY_BACKEND_FAILURES.contains(&code.as_str())
            && !failure.poison_runtime;
        let detail = failure_detail_fingerprint(
            failure
                .error
                .diagnostics()
                .native_detail()
                .map(|detail| detail.text()),
        );
        let (main_package, mut layers) = settled_packages(&main);
        // Workflow #373 NAV-5 (M-373 §8.5): a navigation or shared interrupt failure, or one in a
        // navigation, recovery chain or interrupt layer, also names that layer's package (`n`)
        // and the game root's data files (`g`), so a fix of either lifts its pause.
        let navigation_layer = navigation_layer_failure(&rows).or(invalid_package);
        if navigation_failure_code(&code) || navigation_layer.is_some() {
            layers.extend(self.settled_navigation(&main.game, navigation_layer.as_deref()));
        }
        let mut identity = FailureIdentity {
            base: encode_failure_base(&code),
            key: failure_key(&code, &scope, &operation, &detail),
            main: main_package,
            layers,
            frame: IdentityFrame::unique(decision_id),
        };
        if rerun_only_backend || !failure_accumulates(&code, &scope, restart_segment) {
            // Workflow #490 ENTRY-A (`contracts/policy-suspension.md`, "A failure at the entry"):
            // a failure that does not accumulate, of a run whose main package executed no step and
            // whose failure came from its entry (a prerequisite or return-home layer, the gate, the
            // home entry's check or its recovery package), is a condition of the instance when the
            // instance's block has a recovery for it: fix round 1, the trigger item that takes its
            // class whatever `exclude_codes` says; fix round 2 (ruling 1), only a failure of class
            // `pack_logic_mismatch` (raised by the entry's own layers) is one; any other (the
            // capture backend's, the device link's, a fence's) is settled as before ENTRY-A
            // (`entry_failure_recovered`). The settlement settles it so and blocks the instance.
            if !(at_entry
                && self.entry_failure_recovered(context.lease_token().instance_id(), &code)?)
            {
                return Ok(ScheduledFailure {
                    input: failed(Some(identity.encode())),
                    entry: started,
                });
            }
            // Fix round 4 (ruling 1): every such failure settles so; none counts against its rule.
            // The end of the activity window the run's admission was committed in is its pair's
            // window (rulings 2 and 3).
            let window_end = lock(self.policy()?, HostLocation::ReadPolicyFailureIdentity)?
                .dispatch_window_end(decision_id)?
                .unwrap_or_default();
            return Ok(ScheduledFailure {
                input: failed(Some(identity.encode())),
                entry: Some(EntrySettlement::AtEntry {
                    marks: resolution.marks,
                    window_end,
                    // Workflow #522 (since 0.12.205): of the terminal's whole outcome; the record
                    // `failed` makes holds its top node alone.
                    cause: failure
                        .task_failure
                        .as_ref()
                        .and_then(|evidence| display_refusal(&evidence.outcome)),
                }),
            });
        }
        let current = if scope == "prepare" {
            None
        } else {
            locate_error_frame(context.run_id(), query)?
        };
        identity.frame =
            IdentityFrame::of_artifact(current.as_ref().map(LedgerArtifactReference::sha256));
        let previous = previous.filter(|(previous, _)| {
            FailureIdentity::parse(previous).is_some_and(|previous| {
                previous.accumulates() && previous.prefix() == identity.prefix()
            })
        });
        let Some((previous_identity, previous_decision)) = previous else {
            return Ok(ScheduledFailure {
                input: failed(Some(identity.encode())),
                entry: started,
            });
        };
        let (comparison, previous_run) =
            self.compare_error_frames(&previous_decision, current.as_ref())?;
        let failure_identity = match comparison {
            FrameComparison::Different => identity.encode(),
            FrameComparison::Similar => previous_identity,
            // A comparison that cannot be made counts as the same problem: the prefix already
            // matched. Only the main scope has frames to miss (§12.4).
            FrameComparison::Unavailable(reason) => {
                if scope == "main" {
                    self.record_scheduled_policy_diagnostic(
                        context,
                        &RuntimeHostError::request(
                            HostCode::PolicyFailureFrameCompareUnavailable,
                            HostLocation::CompareFailureFrames,
                            RuntimeErrorCode::RecognitionFailed,
                        )
                        .with_native_detail(format!(
                            "reason={reason} previous_run={} current_run={}",
                            previous_run
                                .as_ref()
                                .map(identifier_text)
                                .unwrap_or_default(),
                            identifier_text(&context.run_id())
                        )),
                    )?;
                }
                previous_identity
            }
        };
        Ok(ScheduledFailure {
            input: failed(Some(failure_identity)),
            entry: started,
        })
    }

    /// Workflow #373 NAV-5 (M-373 §8.5): the navigation segments of a settled failure's
    /// identity: the layer package `package_id` (measured at the path the registry of `game`
    /// gives it now, `x` when it gives none or it cannot be measured) and the hash of the game
    /// root's data files (`x` when they cannot be read).
    fn settled_navigation(&self, game: &str, package_id: Option<&str>) -> Vec<IdentityLayer> {
        let mut layers = Vec::new();
        if let Some(package_id) = package_id {
            let hash = self
                .peek_game_registry(game)
                .ok()
                .and_then(|registry| registry.package_path(package_id).ok())
                .and_then(|path| measure_package_hash(&path.to_string_lossy()).ok());
            layers.push(IdentityLayer::Navigation(IdentityPackage::measured(
                package_id,
                hash.as_deref(),
            )));
        }
        let root_hash = self
            .standard_packs
            .root()
            .and_then(|root| standard_pack_root_hash(&root.join(game)));
        layers.push(IdentityLayer::StandardPackRoot(
            root_hash.unwrap_or_else(|| MISSING_HASH.to_owned()),
        ));
        layers
    }

    /// Compares the error frame of the previous failed dispatch's run with the current run's.
    fn compare_error_frames(
        &self,
        previous_decision: &str,
        current: Option<&LedgerArtifactReference>,
    ) -> RuntimeHostResult<(FrameComparison, Option<RunId>)> {
        // Incident 12-27 (`contracts/ledger-observer.md` §9.1): the previous run's records are read
        // as the current one's are: they wait for a busy writer.
        let waits = self.ledger.waive_reply_limit_on_this_thread();
        let through = self
            .ledger
            .latest_sequence()
            .map_err(|_| ledger_error(HostLocation::CompareFailureFrames))?;
        // #419 LN-WS-F (R2): the previous dispatch's intent from the sequence the dispatch
        // journal holds, while it holds that dispatch.
        let intent_sequence = lock(self.policy()?, HostLocation::CompareFailureFrames)?
            .dispatch_intent_sequence(previous_decision);
        // A failed read stays fatal here, as before: the failure settlement is not among the reads
        // #419 LN-WS-F makes tolerant. Its failure keeps the ledger's own code, values and operation
        // as its cause (fix round 1, review L2).
        let previous_run = policy_dispatch_intent(
            &self.ledger,
            SettlementRead::Fatal,
            previous_decision,
            intent_sequence,
            through,
            HostLocation::CompareFailureFrames,
        )?
        .links()
        .run_id()
        .copied();
        let previous = match previous_run {
            // LN-5 (#422, LEAN-L §3.3): the run's captures are read page by page at the head.
            Some(run_id) => locate_error_frame(run_id, |query: EventQuery| {
                crate::recovery_read::read_through_head(&self.ledger, &query)
                    .map_err(|_| ledger_error(HostLocation::CompareFailureFrames))
            })?,
            None => None,
        };
        drop(waits);
        let (Some(previous), Some(current)) = (previous, current) else {
            return Ok((FrameComparison::Unavailable("frame_missing"), previous_run));
        };
        let comparison = compare_frame_files(
            self.artifacts.root(),
            &previous.project(true),
            &current.project(true),
        );
        Ok((comparison, previous_run))
    }

    /// A Warning `runtime.failed` diagnostic of the settlement, written as a scheduled policy
    /// failure is, with its lifecycle record at the same severity.
    fn record_scheduled_policy_diagnostic(
        &self,
        context: &PolicyRunContext,
        error: &RuntimeHostError,
    ) -> RuntimeHostResult<()> {
        let links = self.policy_run_event_links(context)?;
        let diagnostic = self.append_event_raw(
            EventSeverity::Warning,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                error.record_outcome(),
                DiagnosticDetailDraft::new(
                    "policy_driver",
                    RuntimeLifecycleFailureStage::PolicyDriver.location(),
                    "runtime_host",
                    error.operation(),
                ),
                AuditInput::new(),
            ),
        )?;
        self.record_required_failure_with_severity(
            error,
            &diagnostic,
            links,
            Some(EventSeverity::Warning),
        )
    }
}

/// Workflow #336 PKG-S3 (M-PKG §3.3, D18): the packages of a settled failure's identity: the
/// main package and each layer the run resolved, with the content hash measured now at the path
/// the run used (the registry's, for a layer; Workflow #373 NAV-3a). A package that cannot be
/// measured (removed, being replaced, unreadable), or a layer the registry did not bind, is `x`,
/// and the failure is recorded as usual.
fn settled_packages(main: &ScheduledMain) -> (IdentityPackage, Vec<IdentityLayer>) {
    let measured = |path: Option<&str>| path.and_then(|path| measure_package_hash(path).ok());
    let main_package = IdentityPackage::measured(
        &main.package_id,
        measured(Some(main.package_path.as_str())).as_deref(),
    );
    let layers = main
        .layers
        .iter()
        .map(|layer| {
            IdentityLayer::measured(
                &layer.package_id,
                layer
                    .return_home
                    .as_ref()
                    .map(|(game, server)| (game.as_str(), server.as_str())),
                measured(
                    layer
                        .package_path
                        .as_deref()
                        .map(|path| path.to_string_lossy())
                        .as_deref(),
                )
                .as_deref(),
            )
        })
        .collect();
    (main_package, layers)
}

/// Reads both error frames, a frame the cleaner moved into `kept\` included (Workflow #375 R5d),
/// and compares them.
fn compare_frame_files(
    root: &std::path::Path,
    previous: &actingcommand_contract::ProjectedArtifactReference,
    current: &actingcommand_contract::ProjectedArtifactReference,
) -> FrameComparison {
    let (Ok(previous), Ok(current)) = (
        read_projected_verified(root, previous),
        read_projected_verified(root, current),
    ) else {
        return FrameComparison::Unavailable("artifact_unreadable");
    };
    match compare_failure_frames(&previous, &current) {
        Ok(compared) if compared.verdict == FailureFrameVerdict::Similar => {
            FrameComparison::Similar
        }
        Ok(_) => FrameComparison::Different,
        Err(error) => FrameComparison::Unavailable(error.reason().as_str()),
    }
}

/// §12.6 point 4: the recorded execution's own input, after its failure is checked against the
/// terminal's `outcome` (the same code, and an identity whose base segment is that code's); any
/// other record (a success, or Workflow #429 R-6b2's stop, whose own settlement computes no
/// failure identity and never reaches here) is left to the replay, which refuses it.
fn recorded_failure_input(
    recorded: PolicyExecutionEventData,
    outcome: Outcome,
    class: PolicyFailureClass,
) -> RuntimeHostResult<PolicyExecutionInput> {
    let failure = match recorded.outcome {
        PolicyExecutionOutcome::Failed { failure } => failure,
        PolicyExecutionOutcome::Succeeded { .. } | PolicyExecutionOutcome::Stopped { .. } => {
            return Ok(PolicyExecutionInput::Failed {
                outcome,
                failure_identity: None,
                class,
            });
        }
    };
    if failure.reported_success {
        return Ok(PolicyExecutionInput::Failed {
            outcome,
            failure_identity: None,
            class,
        });
    }
    let code = scheduled_failure_code_str(&outcome);
    let consistent = scheduled_failure_code_str(&failure.outcome) == code
        && failure.failure_identity.as_deref().is_none_or(|identity| {
            FailureIdentity::parse(identity)
                .is_some_and(|parsed| parsed.base == encode_failure_base(&code))
        });
    if !consistent {
        return Err(RuntimeHostError::fatal(
            HostCode::PolicyExecutionIdentityConflict,
            HostLocation::ReplayPolicyFailureIdentity,
            RuntimeErrorCode::RuntimeHalted,
        ));
    }
    Ok(PolicyExecutionInput::Failed {
        outcome: failure.outcome,
        failure_identity: failure.failure_identity,
        class: failure.original_class,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use actingcommand_contract::{
        ArtifactKind, ArtifactProducer, ArtifactRedactionState, IdentifierIssuer,
        ProjectedArtifactReference, RetentionClass,
    };
    use sha2::{Digest, Sha256};
    use std::path::Path;

    /// A capture frame published at its object key, as the store writes one.
    fn frame(root: &Path, png: &[u8]) -> ProjectedArtifactReference {
        let ids = IdentifierIssuer::new().expect("issuer");
        let artifact_id = *ids.mint_artifact_id().expect("artifact").transport();
        let sha256 = format!("sha256:{:x}", Sha256::digest(png));
        let object_key = format!(
            "artifacts/{}/{}.png",
            &sha256[7..9],
            identifier_text(&artifact_id)
        );
        let path = root.join(object_key.as_str());
        std::fs::create_dir_all(path.parent().expect("shard")).expect("shard folder");
        std::fs::write(path, png).expect("frame file");
        let reference = ProjectedArtifactReference {
            artifact_id,
            kind: ArtifactKind::CaptureFrame,
            run_id: None,
            frame_id: Some(*ids.mint_frame_id().expect("frame").transport()),
            correlation_id: None,
            object_key: Some(object_key),
            media_type: ArtifactKind::CaptureFrame.media_type(),
            byte_count: png.len() as u64,
            sha256,
            created_at_unix_ms: 1_791_753_302_117,
            producer: ArtifactProducer::CaptureStore,
            retention_class: RetentionClass::Adaptive,
            redaction_state: ArtifactRedactionState::NotRequired,
        };
        reference.validate().expect("valid reference");
        reference
    }

    // A package file the content hash reads as an assembled package (it holds
    // `resources/manifest.json`), so its hash is the SHA-256 of the whole file (M-PKG D3).
    fn assembled_package(path: &Path, marker: &str) -> String {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        zip.start_file("resources/manifest.json", options)
            .expect("manifest entry");
        zip.write_all(br#"{"schema_version":"0.3","entry_task_id":"task"}"#)
            .expect("manifest content");
        zip.start_file("control.json", options)
            .expect("control entry");
        zip.write_all(marker.as_bytes()).expect("control content");
        let bytes = zip.finish().expect("finish package").into_inner();
        std::fs::write(path, &bytes).expect("write package");
        format!("{:x}", Sha256::digest(&bytes))
    }

    fn hash12(value: &str) -> String {
        value.chars().take(12).collect()
    }

    fn id8(value: &str) -> String {
        format!("{:x}", Sha256::digest(value.as_bytes()))
            .chars()
            .take(8)
            .collect()
    }

    // Workflow #336 PKG-S3, M-PKG §4.4 S3-T2 and S3-T8 (settlement half): a settled failure's
    // identity names the main package and every layer its run went through by the id hash of
    // its `package_id` and the first twelve hex digits of the content hash measured at the
    // settlement; it reads back from its v2 string. A package that cannot be read then, and a
    // layer the mapping does not name, is `x`.
    #[test]
    fn s3_t2_a_settled_identity_names_each_package_by_its_content_hash() {
        let temp = tempfile::tempdir().expect("root");
        let main_path = temp.path().join("main.zip");
        let layer_path = temp.path().join("layer.zip");
        let home_path = temp.path().join("home.zip");
        let main_hash = assembled_package(&main_path, "main");
        let layer_hash = assembled_package(&layer_path, "layer");
        let home_hash = assembled_package(&home_path, "home");
        // Workflow #373 NAV-3a: each layer at the path the run's registry bound it to.
        let mut main = ScheduledMain {
            linear: true,
            package_id: "neutral.main".to_owned(),
            package_path: main_path.to_string_lossy().into_owned(),
            game: "neutral".to_owned(),
            layers: vec![
                ResolvedLayer {
                    package_id: "neutral.layer".to_owned(),
                    return_home: None,
                    package_path: Some(layer_path.clone()),
                },
                ResolvedLayer {
                    package_id: "neutral.home".to_owned(),
                    return_home: Some(("neutral".to_owned(), "test".to_owned())),
                    package_path: Some(home_path.clone()),
                },
            ],
            resolved: true,
            // Workflow #463 U1b: the settlement's identity does not read them.
            content: Ok(None),
            began: false,
        };
        let (main_package, layers) = settled_packages(&main);
        assert_eq!(
            main_package,
            IdentityPackage {
                id_hash: id8("neutral.main"),
                hash: hash12(&main_hash),
            }
        );
        assert_eq!(
            layers,
            vec![
                IdentityLayer::Declared(IdentityPackage {
                    id_hash: id8("neutral.layer"),
                    hash: hash12(&layer_hash),
                }),
                IdentityLayer::ReturnHome {
                    key_hash: id8("neutral\0test"),
                    package: IdentityPackage {
                        id_hash: id8("neutral.home"),
                        hash: hash12(&home_hash),
                    },
                },
            ]
        );
        let identity = FailureIdentity {
            base: "page_confirmation_failed".to_owned(),
            key: "0".repeat(12),
            main: main_package,
            layers,
            frame: IdentityFrame::None,
        };
        let encoded = identity.encode();
        assert_eq!(
            encoded,
            format!(
                "page_confirmation_failed~v2~k{}~m{}{}~p{}{}~r{}{}{}~fna",
                "0".repeat(12),
                id8("neutral.main"),
                hash12(&main_hash),
                id8("neutral.layer"),
                hash12(&layer_hash),
                id8("neutral\0test"),
                id8("neutral.home"),
                hash12(&home_hash),
            )
        );
        assert_eq!(FailureIdentity::parse(&encoded), Some(identity));

        // S3-T8: the main package is gone and the home layer is one the registry did not bind;
        // both are `x`, and the identity still reads back.
        std::fs::remove_file(&main_path).expect("remove the main package");
        main.layers[1].package_path = None;
        let (main_package, layers) = settled_packages(&main);
        assert_eq!(main_package.hash, "x");
        assert_eq!(layers[0].hash(), hash12(&layer_hash));
        assert_eq!(layers[1].hash(), "x");
        let unmeasured = FailureIdentity {
            base: "page_confirmation_failed".to_owned(),
            key: "0".repeat(12),
            main: main_package,
            layers,
            frame: IdentityFrame::None,
        };
        assert_eq!(
            FailureIdentity::parse(&unmeasured.encode()),
            Some(unmeasured)
        );
    }

    /// Workflow #375 R5d: the previous failure's error frame, moved by the cleaner into its
    /// kept folder, is still read and compared, not counted as unreadable.
    #[test]
    fn a_moved_previous_error_frame_is_compared() {
        let temp = tempfile::tempdir().expect("root");
        let root = temp.path().canonicalize().expect("canonical root");
        let pixels = vec![40_u8; 64 * 36 * 3];
        let png = actingcommand_device::encode_png_fast(
            64,
            36,
            &pixels,
            actingcommand_device::PixelFormat::Rgb8,
        )
        .expect("frame PNG");
        let previous = frame(&root, &png);
        let current = frame(&root, &png);
        let source = root.join(previous.object_key().expect("object key"));
        let leaf = root
            .join("kept")
            .join("2026-10-12")
            .join("node_a-151234-contained_task_page_unknown");
        std::fs::create_dir_all(&leaf).expect("kept leaf");
        std::fs::rename(
            &source,
            leaf.join(format!(
                "061502-117_{}.png",
                identifier_text(&previous.artifact_id)
            )),
        )
        .expect("move the frame as the cleaner does");
        assert!(matches!(
            compare_frame_files(&root, &previous, &current),
            FrameComparison::Similar
        ));
    }
}

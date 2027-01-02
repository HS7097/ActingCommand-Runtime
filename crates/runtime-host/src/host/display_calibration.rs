// SPDX-License-Identifier: AGPL-3.0-only

//! First-run display calibration (Workflow #522 C3). Only a run takes a second
//! frame and writes a measurement. No operation here has an input capability of
//! its own. Only a resolved factor can reach the run's geometry prerequisite.
//!
//! The entries that never measure (a Lab request, a recovery ladder's comparison and
//! `DisplayRuleView`; the coordinator's rulings of 12-20 on the first-run calibration, item 21)
//! read a stored row by the run's own load and lookup ([`HostShared::load_calibration`],
//! [`HostShared::stored_factor`]) and map by it as a run does, or answer `calibration_missing`.
//! They sweep nothing and store nothing.

use super::contained_task::{
    RuntimeContainedTask, task_geometry_error, task_geometry_request_failure,
};
use super::facts::FactPublicationPurpose;
use super::runtime_facts::{TASK_GAME_FACT_KEY, TASK_SERVER_FACT_KEY};
use super::standard_pack::{LabFrameRule, RegisteredPack, display_calibration_missing};
use super::*;
use crate::display_calibration::{CalibrationDefect, Calibrations, KEY, Measurement, Shape};
use actingcommand_contract::{
    CaptureGeometryObservation, CaptureInsets, CaptureRotation, CaptureRotationObservation,
    DisplayArea, DisplayCalibrationPage, DisplayScaleBy, FactObservation,
    StandardPackDisplayCalibration, StandardPackDisplayLayout, StandardPackPages,
    StandardPackRootIssue, check_standard_pack_display_calibration_references,
    parse_standard_pack_display_calibration,
};
use actingcommand_display_adapter::{DisplayCode, DisplayLocation, DisplayProblem};
use actingcommand_execution_kernel::{
    CalibrationDecision, CalibrationFirstFrame, CalibrationImage, CalibrationPlan,
    CalibrationPoint, CalibrationProbe, CalibrationRefinedPage, CalibrationRefusal,
    ContainedTaskError, RunTables,
};
use actingcommand_runtime_config::{InstanceCalibratedRule, InstanceDisplayRule};

pub(super) const VERIFY_GAP: Duration = Duration::from_millis(500);
const DETECTOR: &str = "runtime.display-calibration";
// Diagnostic detail tokens cannot contain the dot of the persisted detector name.
const DIAGNOSTIC_CATEGORY: &str = "calibration_record";
const ALGORITHM: &str = "first-run-v1";

pub(super) struct Declaration {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    pub pages: StandardPackPages,
    pub features: RegisteredPack,
}

pub(super) struct RunCalibration {
    pub rule: InstanceCalibratedRule,
    loaded: Option<Arc<Features>>,
    settled: Option<Shape>,
    warned: bool,
    /// What the run recorded of the factors the marks' places gave, each with 0 for the score of its
    /// marks and without that of the target that kept the page from being recognised.
    refinements: Vec<Outcome>,
}

impl RunCalibration {
    pub fn new(rule: InstanceCalibratedRule) -> Self {
        Self {
            rule,
            loaded: None,
            settled: None,
            warned: false,
            refinements: Vec::new(),
        }
    }
}

/// What crosses the admission boundary between two run captures. No lock
/// or live device handle is carried by this plan.
pub(super) struct PendingCalibration {
    features: Arc<Features>,
    shape: Shape,
    rule: InstanceCalibratedRule,
}

struct Features {
    digest: String,
    declarations: StandardPackDisplayCalibration,
    package: PreparedContainedTask,
    whole_pages: BTreeSet<String>,
}

fn refused(error: RuntimeHostError) -> RequestFailure {
    task_geometry_request_failure(error, None)
}

fn analysis_failed(error: ContainedTaskError) -> RequestFailure {
    let outcome = error.outcome();
    refused(
        RuntimeHostError::relayed_request(
            error.code().as_str(),
            HostLocation::ObserveTaskGeometry.as_str(),
            RuntimeErrorCode::CaptureFailed,
        )
        .with_outcome_values(|_| outcome.operation(HostLocation::ObserveTaskGeometry))
        .into_display_failure(),
    )
}

/// `size` is the frame's; `None` where nothing is captured yet.
fn unresolved(
    size: Option<(u32, u32)>,
    base: (u32, u32),
    problem: DisplayProblem,
) -> RuntimeHostError {
    RuntimeHostError::request(
        DisplayCode::MapUnresolved,
        HostLocation::ObserveTaskGeometry,
        RuntimeErrorCode::CaptureFailed,
    )
    .with_outcome_values(|outcome| {
        let outcome = outcome
            .display_problem(problem)
            .stage(DisplayLocation::Calibration);
        let outcome = match size {
            Some((width, height)) => outcome.frame_width(width).frame_height(height),
            None => outcome,
        };
        outcome.base_width(base.0).base_height(base.1)
    })
    .into_display_failure()
}

/// Why the calibration of an instance's game cannot be loaded.
enum LoadRefused {
    /// `calibration_undeclared`: no usable declaration, feature package or marks.
    Undeclared(RuntimeHostError),
    /// The game root's refusal, or the host's own failure.
    Failed(RequestFailure),
}

impl From<RequestFailure> for LoadRefused {
    fn from(failure: RequestFailure) -> Self {
        Self::Failed(failure)
    }
}

impl From<RuntimeHostError> for LoadRefused {
    fn from(error: RuntimeHostError) -> Self {
        Self::Failed(error.into())
    }
}

impl From<LoadRefused> for RequestFailure {
    fn from(refusal: LoadRefused) -> Self {
        match refusal {
            LoadRefused::Undeclared(error) => refused(error),
            LoadRefused::Failed(failure) => failure,
        }
    }
}

/// Only the transient calibration failures and the gate's ordinary turned frame
/// can become a miss in the launch/restart arrival window. Since 0.12.205 a run the
/// policy dispatched that ends on one of them at its first frame ends as on a page no
/// package knows (`RuntimeContainedTask::end_unmeasured_first_frame`).
pub(super) fn may_retry_at_arrival(error: &RequestFailure) -> bool {
    if error.poison_runtime
        || error.error.is_fatal()
        || error.error.code() != DisplayCode::MapUnresolved.as_str()
    {
        return false;
    }
    let outcome = error.error.outcome();
    let word = |key: &str| outcome.value(key).and_then(serde_json::Value::as_str);
    (word("stage") == Some(DisplayLocation::MapBuild.as_str())
        && word("display_problem") == Some(DisplayProblem::OrientationMismatch.as_str()))
        || word("stage") == Some(DisplayLocation::Calibration.as_str())
            && [
                DisplayProblem::CalibrationUnmatched,
                DisplayProblem::CalibrationMisplaced,
                DisplayProblem::CalibrationUnverified,
            ]
            .iter()
            .any(|problem| word("display_problem") == Some(problem.as_str()))
}

fn encode_error() -> RuntimeHostError {
    RuntimeHostError::fatal(
        HostCode::FactSnapshotEncodeFailed,
        DisplayLocation::Calibration,
        RuntimeErrorCode::RuntimeHalted,
    )
}

fn layout(game: &str, area: DisplayArea, factor: u32) -> StandardPackDisplayLayout {
    InstanceDisplayRule {
        scale_by: DisplayScaleBy::Factor,
        scale_area: None,
        anchor_area: area,
        factor_milli: Some(factor),
    }
    .layout(game)
}

/// The rotation and the insets a frame's producer recorded with it.
fn recorded(
    geometry: &CaptureGeometryObservation,
) -> (Option<CaptureRotation>, Option<CaptureInsets>) {
    match geometry {
        CaptureGeometryObservation::Observed(observed) => {
            let rotation = match observed.rotation {
                CaptureRotationObservation::Observed { rotation, .. } => Some(rotation),
                CaptureRotationObservation::NotProvidedBySource => None,
            };
            (rotation, observed.safe_insets)
        }
        CaptureGeometryObservation::Unknown(_) | CaptureGeometryObservation::NotApplicable(_) => {
            (None, None)
        }
    }
}

/// The exact key of a frame's stored row, a run's and a reading entry's alike.
fn shape(
    rule: InstanceCalibratedRule,
    digest: &str,
    (width, height): (u32, u32),
    (rotation, insets): (Option<CaptureRotation>, Option<CaptureInsets>),
) -> Shape {
    Shape {
        width,
        height,
        rotation,
        insets,
        anchor_area: rule.anchor_area,
        digest: digest.to_owned(),
        generation: rule.generation,
    }
}

impl Features {
    fn shape(&self, frame: &Frame, rule: InstanceCalibratedRule) -> Shape {
        shape(
            rule,
            &self.digest,
            (frame.width, frame.height),
            recorded(&frame.geometry),
        )
    }

    fn plan(&self, shape: &Shape) -> Result<CalibrationPlan, RequestFailure> {
        CalibrationPlan::first_frame(
            (shape.width, shape.height),
            self.package.resolution(),
            shape.anchor_area,
            shape.insets,
        )
        .map_err(|_| {
            refused(task_geometry_error(
                HostCode::ContainedTaskGeometryFrameExtentInvalid,
            ))
        })
    }

    fn probe<'a>(&'a self, frame: &'a Frame) -> CalibrationProbe<'a> {
        CalibrationProbe {
            package: &self.package,
            image: CalibrationImage::Captured(frame),
            whole_pages: &self.whole_pages,
        }
    }

    /// A measurement on `frame` that placed nothing to store: its word, the sizes and what was
    /// measured, the one writing of the three failures (`calibration_unmatched`,
    /// `calibration_misplaced`, `calibration_unverified`).
    fn failed(&self, frame: &Frame, refusal: &CalibrationRefusal<'_>) -> RequestFailure {
        refused(
            unresolved(
                Some((frame.width, frame.height)),
                self.package.resolution(),
                refusal.problem,
            )
            .with_more_outcome_values(|outcome| refusal.measured(outcome)),
        )
    }

    fn measure(
        &self,
        frame: &Frame,
        shape: &Shape,
        active: impl FnMut() -> Result<(), RequestFailure>,
    ) -> Result<CalibrationFirstFrame<'_>, RequestFailure> {
        let plan = self.plan(shape)?;
        let rule = layout(self.package.game(), shape.anchor_area, plan.range().0);
        self.probe(frame)
            .first_frame(&self.declarations, &rule, &plan, active, analysis_failed)
    }

    /// The page and the candidate a measurement on `frame` decided for, or its failure.
    fn decided<'a>(
        &self,
        frame: &Frame,
        decision: CalibrationDecision<'a>,
    ) -> Result<(&'a DisplayCalibrationPage, CalibrationPoint), RequestFailure> {
        match decision {
            CalibrationDecision::Candidate { page, point, .. } => Ok((page, point)),
            CalibrationDecision::Refused(refusal) => Err(self.failed(frame, &refusal)),
            CalibrationDecision::Unfinished => Err(refused(RuntimeHostError::request(
                RuntimeErrorCode::ContainedTaskDeadlineExceeded,
                HostLocation::ObserveTaskGeometry,
                RuntimeErrorCode::ContainedTaskDeadlineExceeded,
            ))),
        }
    }
}

impl HostShared {
    /// The calibration of `game`'s root for `server`'s frames on the instance `alias`, for
    /// packages of `base`. A run measures with it; every entry finds a stored row by its digest,
    /// so the digest has this one source. Only a run gives `tables` (its feature package then
    /// reads pages) and records what it read of them; without them nothing is recorded.
    fn load_calibration(
        &self,
        alias: &str,
        (game, server): (&str, &str),
        base: (u32, u32),
        size: Option<(u32, u32)>,
        deadline: Instant,
        tables: Option<&mut RunTables>,
    ) -> Result<Features, LoadRefused> {
        let undeclared = || unresolved(size, base, DisplayProblem::CalibrationUndeclared);
        let Some(declared) = self.calibration_declaration(game, server)? else {
            return Err(LoadRefused::Undeclared(undeclared()));
        };
        // Where the declaration breaks, added to the word and the sizes the refusal already names.
        let invalid = |issues: &[StandardPackRootIssue]| {
            LoadRefused::Undeclared(undeclared().with_more_outcome_values(|outcome| {
                let outcome = outcome.path(&declared.path);
                match issues.first() {
                    Some(issue) => outcome.json_pointer(issue.pointer.clone()),
                    None => outcome,
                }
            }))
        };
        let declarations = parse_standard_pack_display_calibration(&declared.bytes, game)
            .map_err(|issues| invalid(&issues))?;
        let templates = self.instance_templates(alias).map_err(refused)?;
        let (admitted, _, hash) = PreparedContainedTask::load_path_with_resident_bytes(
            alias,
            &declared.features.path,
            self.execution()?.vision_provider(),
            deadline,
        )
        .map_err(|error| LoadRefused::Undeclared(undeclared().with_caused_by(error.outcome())))?;
        let Some(hash) = hash else {
            return Err(LoadRefused::Undeclared(undeclared()));
        };
        let package = templates.task(admitted);
        let whole_pages = package
            .calibration_whole_pages(&declared.pages)
            .ok_or_else(|| LoadRefused::Undeclared(undeclared()))?;
        if package.game() != game || package.server() != server || package.resolution() != base {
            return Err(LoadRefused::Undeclared(undeclared()));
        }
        if let Some(tables) = tables {
            self.bind_run_tables(&package, tables)?;
        }
        let marks = package
            .declared_calibration_marks(&declarations)
            .map_err(|error| {
                LoadRefused::Undeclared(undeclared().with_caused_by(error.outcome()))
            })?;
        let issues = check_standard_pack_display_calibration_references(
            &declarations,
            Some(&declared.pages),
            &[marks],
        );
        if !issues.is_empty() {
            return Err(invalid(&issues));
        }
        let digest = digest(&(
            ALGORITHM,
            &declared.bytes,
            &declared.pages.pages,
            declared.features.package_id.as_str(),
            hash,
            &templates.variants,
            templates.allowance.milli(),
            templates.smoothed_retry,
        ))?;
        Ok(Features {
            digest,
            declarations,
            package,
            whole_pages,
        })
    }

    /// The factor stored on the instance `alias` for a frame of `shape`: the one lookup of a run
    /// and of every entry that only reads. The inner error is a record that cannot be read whole,
    /// which holds no row for its reader.
    fn stored_factor(
        &self,
        alias: &str,
        shape: &Shape,
    ) -> RuntimeHostResult<Result<Option<u32>, CalibrationDefect>> {
        let _gate = lock(&self.fact_write_gate, DisplayLocation::Calibration)?;
        Ok(self
            .read_calibration_under_gate(alias)?
            .map(|rows| rows.factor(shape)))
    }

    /// Records a stored record that cannot be read whole, in the daemon's log and the ledger.
    fn warn_unreadable_record(&self, warning: Outcome) -> Result<(), RequestFailure> {
        self.fatal.report_warning(&warning);
        self.append_event_raw(
            EventSeverity::Warning,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            self.events.system_links()?,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                warning,
                DiagnosticDetailDraft::new(
                    DIAGNOSTIC_CATEGORY,
                    HostLocation::CommitFact,
                    "runtime_host",
                    DisplayLocation::Calibration.as_str(),
                ),
                AuditInput::new(),
            ),
        )
        .map_err(refused)?;
        Ok(())
    }
}

fn unreadable_record(alias: &str, defect: CalibrationDefect) -> Outcome {
    Outcome::new(DisplayCode::CalibrationRecordUnreadable)
        .operation(DisplayLocation::Calibration)
        .alias(alias)
        .fact_key(KEY)
        .json_pointer(defect.pointer())
}

/// The calibrated rule of one instance as an entry that never measures reads it: what the rows of
/// its record are found by, loaded once for the request, and whether the request already warned of
/// a record it could not read.
pub(super) struct StoredCalibration {
    alias: String,
    game: String,
    base: (u32, u32),
    rule: InstanceCalibratedRule,
    digest: String,
    warned: AtomicBool,
}

/// The areas a calibrated `rule` measures on, for a reader of areas alone: its factor, 1, is no
/// measurement, and no frame is mapped under it.
pub(super) fn unmeasured(game: &str, rule: InstanceCalibratedRule) -> StandardPackDisplayLayout {
    layout(game, rule.anchor_area, 1_000)
}

impl HostShared {
    /// The calibrated `rule` of the instance `alias` as an entry that never measures reads it, for
    /// a package of `game` and `server` whose base is `base`; `size` is the frame's when the
    /// caller has one. The inner error is why no row can be found at all
    /// (`calibration_undeclared`); a game root that cannot be read refuses the entry with its own
    /// code, as it refuses a run.
    pub(super) fn stored_calibration(
        &self,
        alias: &str,
        (game, server): (&str, Option<&str>),
        base: (u32, u32),
        size: Option<(u32, u32)>,
        rule: InstanceCalibratedRule,
        deadline: Instant,
    ) -> RuntimeHostResult<Result<StoredCalibration, Outcome>> {
        let Some(server) = server else {
            let undeclared = unresolved(size, base, DisplayProblem::CalibrationUndeclared);
            return Ok(Err(undeclared.outcome()));
        };
        match self.load_calibration(alias, (game, server), base, size, deadline, None) {
            Ok(features) => Ok(Ok(StoredCalibration {
                alias: alias.to_owned(),
                game: game.to_owned(),
                base,
                rule,
                digest: features.digest,
                warned: AtomicBool::new(false),
            })),
            Err(LoadRefused::Undeclared(error)) => Ok(Err(error.outcome())),
            Err(LoadRefused::Failed(failure)) => Err(*failure.error),
        }
    }

    /// The rule and the insets a captured frame of `size`, with its producer's `geometry`, takes
    /// under `stored`: the row of its exact shape, as a rule that gives the factor. The insets are
    /// those the frame takes under a factor given ([`Self::lab_frame_safe_insets`]), and so is the
    /// refusal of a frame whose insets cannot be known (`safe_area_unavailable`, or the
    /// declaration's own). Without a row, `calibration_missing` with the frame's size.
    pub(super) fn stored_frame_rule(
        &self,
        instance_id: InstanceId,
        stored: &StoredCalibration,
        size: (u32, u32),
        geometry: &CaptureGeometryObservation,
    ) -> RuntimeHostResult<Result<LabFrameRule, RuntimeHostError>> {
        let rule = stored.rule;
        let areas = unmeasured(&stored.game, rule);
        let safe_insets =
            match self.lab_frame_safe_insets(instance_id, Some(&areas), size, geometry)? {
                Ok(insets) => insets,
                Err(refusal) => return Ok(Err(refusal)),
            };
        let (rotation, reported) = recorded(geometry);
        let insets = match rule.anchor_area {
            DisplayArea::Screen => reported,
            DisplayArea::SafeArea if safe_insets.is_none() => {
                return Ok(Err(safe_area_unavailable(size, stored.base)));
            }
            DisplayArea::SafeArea => safe_insets,
        };
        let shape = shape(rule, &stored.digest, size, (rotation, insets));
        match self.stored_factor(&stored.alias, &shape)? {
            Ok(Some(factor)) => Ok(Ok(LabFrameRule {
                layout: Some(layout(&stored.game, rule.anchor_area, factor)),
                safe_insets,
            })),
            Ok(None) => Ok(Err(display_calibration_missing(Some(size), None))),
            Err(defect) => {
                let unreadable = unreadable_record(&stored.alias, defect);
                if !stored.warned.swap(true, Ordering::Relaxed) {
                    self.warn_unreadable_record(unreadable.clone())
                        .map_err(|failure| *failure.error)?;
                }
                Ok(Err(display_calibration_missing(
                    Some(size),
                    Some(unreadable),
                )))
            }
        }
    }

    /// `DisplayRuleView` under a calibrated `rule`: the rule a frame of `size` that shows itself,
    /// with the display's rotation and the insets of `display`, maps under by its stored row. The
    /// inner error answers `calibration_missing`, with its cause when the row was not merely
    /// absent. The view records nothing, so a record that cannot be read whole is told to the
    /// daemon's log and, as that cause, to the caller.
    pub(super) fn viewed_calibration(
        &self,
        alias: &str,
        (game, base): (&str, (u32, u32)),
        rule: InstanceCalibratedRule,
        size: (u32, u32),
        display: (Option<CaptureRotation>, Option<CaptureInsets>),
    ) -> RuntimeHostResult<Result<StandardPackDisplayLayout, Option<Outcome>>> {
        let server = self.instance_server(alias, game)?;
        let deadline = Instant::now()
            + Duration::from_millis(ContainedTaskRequest::DEFAULT_RESPONSE_DEADLINE_MS);
        let stored = match self.stored_calibration(
            alias,
            (game, server.as_deref()),
            base,
            Some(size),
            rule,
            deadline,
        )? {
            Ok(stored) => stored,
            Err(undeclared) => return Ok(Err(Some(undeclared))),
        };
        let shape = shape(rule, &stored.digest, size, display);
        Ok(match self.stored_factor(alias, &shape)? {
            Ok(Some(factor)) => Ok(layout(game, rule.anchor_area, factor)),
            Ok(None) => Err(None),
            Err(defect) => {
                let unreadable = unreadable_record(alias, defect);
                self.fatal.report_warning(&unreadable);
                Err(Some(unreadable))
            }
        })
    }

    /// The server whose packages of `game` the instance `alias` runs: its configured identity's,
    /// else the one the last package admitted on it named. `None` when neither names `game`.
    fn instance_server(&self, alias: &str, game: &str) -> RuntimeHostResult<Option<String>> {
        let configured = lock(&self.policy_inputs, DisplayLocation::Calibration)?
            .as_ref()
            .and_then(|inputs| {
                inputs
                    .instance_identities()
                    .find(|identity| identity.instance_id == alias && identity.game_id == game)
                    .map(|identity| identity.server_id.to_owned())
            });
        if configured.is_some() {
            return Ok(configured);
        }
        let registered = lock(&self.registered_instances, DisplayLocation::Calibration)?
            .values()
            .find(|instance| instance.instance_alias == alias)
            .map(|instance| instance.instance_id);
        let Some(instance_id) = registered else {
            return Ok(None);
        };
        let scope = RuntimeFactScope::Instance { instance_id };
        let facts = lock(&self.runtime_facts, DisplayLocation::Calibration)?;
        let named = |key: &str| match facts.get(&scope, key).map(|record| &record.value) {
            Some(ContractFactValue::String(name)) => Some(name.clone()),
            _ => None,
        };
        Ok(named(TASK_SERVER_FACT_KEY)
            .filter(|_| named(TASK_GAME_FACT_KEY).as_deref() == Some(game)))
    }
}

/// The frame gate's refusal of a rule on the safe area for a frame with no insets, which a rule
/// that gives its factor gets there.
fn safe_area_unavailable((width, height): (u32, u32), base: (u32, u32)) -> RuntimeHostError {
    RuntimeHostError::request(
        DisplayCode::MapUnresolved,
        HostLocation::ObserveTaskGeometry,
        RuntimeErrorCode::CaptureFailed,
    )
    .with_outcome_values(|outcome| {
        outcome
            .display_problem(DisplayProblem::SafeAreaUnavailable)
            .stage(DisplayLocation::MapBuild)
            .frame_width(width)
            .frame_height(height)
            .base_width(base.0)
            .base_height(base.1)
    })
}

impl RuntimeContainedTask<'_> {
    fn load_calibration(&mut self, frame: &Frame) -> Result<Arc<Features>, RequestFailure> {
        let base = self
            .display_base
            .map(|extent| (extent.width(), extent.height()))
            .ok_or_else(|| {
                refused(task_geometry_error(
                    HostCode::ContainedTaskGeometryFrameExtentInvalid,
                ))
            })?;
        let deadline = self
            .host
            .package_material_deadline(self.control.deadline())?;
        let (game, server) = &self.declared_game_server;
        let features = self.host.load_calibration(
            self.instance_alias,
            (game.as_str(), server.as_str()),
            base,
            Some((frame.width, frame.height)),
            deadline,
            Some(&mut self.tables),
        )?;
        Ok(Arc::new(features))
    }

    fn check_calibration_time(&self) -> Result<(), RequestFailure> {
        #[cfg(test)]
        {
            let step = self
                .host
                .calibration_candidates
                .fetch_add(1, Ordering::Relaxed);
            if step == 2
                && let Some(tick) =
                    lock(&self.host.calibration_tick, DisplayLocation::Calibration)?.take()
            {
                tick(self.control.deadline());
            }
        }
        self.ensure_active()
    }

    /// Resolve a known factor now; otherwise return work to do after the
    /// measurement frame's guarded capture has finished.
    pub(super) fn prepare_display_calibration(
        &mut self,
        frame: &Frame,
    ) -> Result<Option<PendingCalibration>, RequestFailure> {
        let Some(state) = self.display_calibration.as_ref() else {
            return Ok(None);
        };
        let rule = state.rule;
        let features = match &state.loaded {
            Some(features) => Arc::clone(features),
            None => {
                self.ensure_active()?;
                let loaded = self.load_calibration(frame)?;
                if let Some(state) = &mut self.display_calibration {
                    state.loaded = Some(Arc::clone(&loaded));
                }
                loaded
            }
        };
        let shape = features.shape(frame, rule);
        if self
            .display_calibration
            .as_ref()
            .is_some_and(|c| c.settled.as_ref() == Some(&shape))
        {
            return Ok(None);
        }
        // Never use the previous shape's factor on an unverified frame.
        self.display_layout = None;
        if let Some(state) = &mut self.display_calibration {
            state.settled = None;
        }
        let previous = match self.host.stored_factor(self.instance_alias, &shape)? {
            Ok(previous) => previous,
            Err(defect) => {
                self.warn_bad_calibration(defect)?;
                None
            }
        };
        let Some(factor) = previous else {
            return Ok(Some(PendingCalibration {
                features,
                shape,
                rule,
            }));
        };
        self.set_display_factor(&features, shape, factor);
        Ok(None)
    }

    fn set_display_factor(&mut self, features: &Features, shape: Shape, factor: u32) {
        self.display_layout = Some(layout(features.package.game(), shape.anchor_area, factor));
        if let Some(state) = &mut self.display_calibration {
            state.settled = Some(shape);
        }
    }

    pub(super) fn measure_display<'a>(
        &mut self,
        pending: &'a PendingCalibration,
        frame: &Frame,
    ) -> Result<(&'a DisplayCalibrationPage, CalibrationPoint), RequestFailure> {
        let features: &'a Features = &pending.features;
        let first = features.measure(frame, &pending.shape, || self.check_calibration_time())?;
        for refined in &first.refinements {
            self.record_refinement(refined)?;
        }
        features.decided(frame, first.decision)
    }

    /// Since 0.12.198: one factor the marks' places gave, taken or not
    /// (`display_calibration_refined`, `display_calibration_refinement_refused`), as one
    /// `runtime.lifecycle_observed` record under the run's links, in the phase
    /// `device_state_observed`, which takes any outcome, its severity the code's category; a line
    /// of the daemon's log too, where its numbers stand whole. Neither is a failure, so it is no
    /// `runtime.failed`, which a list of failures counts. The stored row holds the factor alone.
    /// The arrival wait measures the same picture again and again, so what a run recorded once it
    /// does not record again: one alike in all but `unmet_target_score_milli` and (since 0.12.199)
    /// `refined_score_milli`, which a moving picture changes from frame to frame, is the same, and
    /// the record keeps the first frame's.
    fn record_refinement(
        &mut self,
        refined: &CalibrationRefinedPage<'_>,
    ) -> Result<(), RequestFailure> {
        if let Some(state) = &mut self.display_calibration {
            let mut unscored = refined.clone();
            unscored.refinement.refined.score = 0.0;
            if let Some(unmet) = &mut unscored.unmet {
                unmet.score_milli = None;
            }
            let unscored = unscored.outcome();
            if state.refinements.contains(&unscored) {
                return Ok(());
            }
            state.refinements.push(unscored);
        }
        let outcome = refined
            .outcome()
            .operation(HostLocation::ObserveTaskGeometry);
        self.host.append_event(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            self.links(),
            RuntimePayloadDraft::lifecycle_observed(
                self.host.owner_epoch,
                RuntimeLifecyclePhase::DeviceStateObserved {
                    outcome: outcome.clone(),
                },
                AuditInput::new(),
            ),
        )?;
        self.host.fatal.report_warning(&outcome);
        Ok(())
    }

    pub(super) fn verify_display(
        &mut self,
        pending: &PendingCalibration,
        verify: &Frame,
        page: &DisplayCalibrationPage,
        point: CalibrationPoint,
    ) -> Result<(), RequestFailure> {
        let PendingCalibration {
            features,
            shape,
            rule,
        } = pending;
        let mapped = layout(
            features.package.game(),
            shape.anchor_area,
            point.factor_milli,
        );
        let refusal = |problem, recognised, unmet| {
            features.failed(
                verify,
                &CalibrationRefusal {
                    problem,
                    page: Some(page),
                    point: Some(point),
                    recognised,
                    unmet,
                },
            )
        };
        // No page is judged on a frame of another shape, so none is named as recognised, and no
        // target.
        if features.shape(verify, *rule) != *shape {
            return Err(refusal(DisplayProblem::CalibrationUnverified, None, None));
        }
        let verified = features
            .probe(verify)
            .verify(&mapped, &page.page)
            .map_err(analysis_failed)?;
        if !verified.holds {
            return Err(refusal(
                DisplayProblem::CalibrationUnverified,
                Some(verified.recognised),
                verified.unmet,
            ));
        }
        self.ensure_active()?;
        let measurement = Measurement {
            shape: shape.clone(),
            factor_milli: point.factor_milli,
            score_milli: (point.score.clamp(0.0, 1.0) * 1_000.0).round() as u32,
            misplaced_px: point
                .misplaced_px
                .ok_or_else(|| refusal(DisplayProblem::CalibrationMisplaced, None, None))?,
            page: page.page.clone(),
            run: super::resource_book::book_identifier_text(self.run_id.transport())
                .ok_or_else(encode_error)?,
            measured_at_unix_ms: self.host.clock.sample()?.unix_ms,
        };
        self.store_measurement(measurement)?;
        self.set_display_factor(features, shape.clone(), point.factor_milli);
        Ok(())
    }

    fn warn_bad_calibration(&mut self, defect: CalibrationDefect) -> Result<(), RequestFailure> {
        if let Some(state) = &mut self.display_calibration {
            if state.warned {
                return Ok(());
            }
            state.warned = true;
        }
        self.host
            .warn_unreadable_record(unreadable_record(self.instance_alias, defect))
    }

    fn store_measurement(&self, measurement: Measurement) -> Result<(), RequestFailure> {
        let host = self.host;
        let _gate = lock(&host.fact_write_gate, DisplayLocation::Calibration)?;
        let mut rows = match host.read_calibration_under_gate(self.instance_alias)? {
            Ok(rows) => rows,
            // The previous read warned on this record before the sweep. No other
            // writer may publish this key on the instance while this run holds it.
            Err(_) if self.display_calibration.as_ref().is_some_and(|c| c.warned) => {
                Calibrations::default()
            }
            Err(defect) => {
                return Err(refused(
                    RuntimeHostError::request(
                        DisplayCode::CalibrationRecordUnreadable,
                        DisplayLocation::Calibration,
                        RuntimeErrorCode::InvalidRequest,
                    )
                    .with_outcome_values(|o| {
                        o.alias(self.instance_alias)
                            .fact_key(KEY)
                            .json_pointer(defect.pointer())
                    }),
                ));
            }
        };
        let now = measurement.measured_at_unix_ms;
        rows.add(measurement);
        let record = fact(self.instance_alias, rows.value(), now)?;
        self.ensure_active()?;
        host.publish_facts_under_gate(
            FactObservation {
                records: vec![record],
            },
            None,
            FactPublicationPurpose::DisplayCalibration,
            (EventSource::Runtime, EventActor::Runtime),
        )
        .map_err(refused)?;
        Ok(())
    }
}

fn digest(value: &impl serde::Serialize) -> RuntimeHostResult<String> {
    let bytes = serde_json::to_vec(value).map_err(|_| encode_error())?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

fn scope(alias: &str) -> FactScope {
    FactScope::Instance {
        instance_id: alias.into(),
    }
}

fn fact(
    alias: &str,
    value: ContractFactValue,
    observed_at_unix_ms: u64,
) -> RuntimeHostResult<FactRecord> {
    let hash = digest(&(alias, observed_at_unix_ms, &value))?;
    Ok(FactRecord {
        scope: scope(alias),
        key: KEY.into(),
        content: FactContent::Inline { value },
        observed_at_unix_ms,
        expires_at_unix_ms: None,
        ttl_policy: None,
        confidence_milli: 1_000,
        source_detector: DETECTOR.into(),
        source_snapshot_id: format!("calibration:{hash}"),
        schema_version: "fact.v1".into(),
        resource_bundle_hash: hash,
        invalidate_on: Vec::new(),
    })
}

impl HostShared {
    fn read_calibration_under_gate(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<Result<Calibrations, CalibrationDefect>> {
        self.synchronize_fact_store_under_gate()?;
        let facts = lock(&self.facts, DisplayLocation::Calibration)?;
        Ok(match facts.active_record(&scope(alias), KEY) {
            Some(record) if record.source_detector != DETECTOR => {
                Err(CalibrationDefect::WrongSource)
            }
            Some(record) => Calibrations::read(&record.content),
            None => Ok(Calibrations::default()),
        })
    }
}

#[cfg(test)]
impl RuntimeHost {
    pub(crate) fn calibration_checks_for_test(&self) -> RuntimeHostResult<u64> {
        Ok(self
            .shared_ref(DisplayLocation::Calibration)?
            .calibration_candidates
            .load(Ordering::Relaxed))
    }

    pub(crate) fn interrupt_calibration_for_test(
        &self,
        tick: CalibrationDeadlineHook,
    ) -> RuntimeHostResult<()> {
        let host = self.shared_ref(DisplayLocation::Calibration)?;
        *lock(&host.calibration_tick, DisplayLocation::Calibration)? = Some(tick);
        Ok(())
    }

    /// The instance's active record of the calibration, as its readers find it.
    pub(crate) fn calibration_record_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<Option<FactRecord>> {
        let host = self.shared_ref(DisplayLocation::Calibration)?;
        let _gate = lock(&host.fact_write_gate, DisplayLocation::Calibration)?;
        host.synchronize_fact_store_under_gate()?;
        let facts = lock(&host.facts, DisplayLocation::Calibration)?;
        Ok(facts.active_record(&scope(alias), KEY).cloned())
    }

    pub(crate) fn publish_calibration_for_test(
        &self,
        alias: &str,
        value: ContractFactValue,
    ) -> RuntimeHostResult<()> {
        let host = self.shared_ref(DisplayLocation::Calibration)?;
        host.publish_facts(
            FactObservation {
                records: vec![fact(alias, value, host.clock.sample()?.unix_ms)?],
            },
            None,
            FactPublicationPurpose::DisplayCalibration,
        )
        .map(|_| ())
    }
}

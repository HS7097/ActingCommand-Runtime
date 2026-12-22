// SPDX-License-Identifier: AGPL-3.0-only

//! First-run display calibration (Workflow #522 C3). Only a run takes a second
//! frame and writes a measurement. No operation here has an input capability of
//! its own. Only a resolved factor can reach the run's geometry prerequisite.

use super::contained_task::{RuntimeContainedTask, task_geometry_request_failure};
use super::facts::FactPublicationPurpose;
use super::standard_pack::RegisteredPack;
use super::*;
use crate::display_calibration::{CalibrationDefect, Calibrations, KEY, Measurement, Shape};
use actingcommand_contract::{
    CaptureGeometryObservation, CaptureRotationObservation, DisplayArea, DisplayScaleBy,
    FactObservation, StandardPackDisplayCalibration, StandardPackDisplayLayout,
    StandardPackPageKind, StandardPackPages, StandardPackRootIssue,
    check_standard_pack_display_calibration_references, parse_standard_pack_display_calibration,
};
use actingcommand_display_adapter::{DisplayCode, DisplayLocation, DisplayProblem};
use actingcommand_execution_kernel::{
    CALIBRATION_STEPS_MILLI, CALIBRATION_TOLERANCE_PX, CalibrationPlacement, CalibrationPlan,
    CalibrationPoint, ContainedTaskError, calibration_frame_range, canonical_page_anchor,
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
}

impl RunCalibration {
    pub fn new(rule: InstanceCalibratedRule) -> Self {
        Self {
            rule,
            loaded: None,
            settled: None,
            warned: false,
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
        .with_outcome_values(|_| outcome.operation(HostLocation::ObserveTaskGeometry)),
    )
}

fn unresolved(frame: &Frame, base: (u32, u32), problem: DisplayProblem) -> RuntimeHostError {
    RuntimeHostError::request(
        DisplayCode::MapUnresolved,
        HostLocation::ObserveTaskGeometry,
        RuntimeErrorCode::CaptureFailed,
    )
    .with_outcome_values(|outcome| {
        outcome
            .display_problem(problem)
            .stage(DisplayLocation::Calibration)
            .frame_width(frame.width)
            .frame_height(frame.height)
            .base_width(base.0)
            .base_height(base.1)
    })
}

/// Only the transient calibration failures and the gate's ordinary turned frame
/// can become a miss in the launch/restart arrival window.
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

impl Features {
    fn shape(&self, frame: &Frame, rule: InstanceCalibratedRule) -> Shape {
        let (rotation, insets) = match &frame.geometry {
            CaptureGeometryObservation::Observed(observed) => {
                let rotation = match observed.rotation {
                    CaptureRotationObservation::Observed { rotation, .. } => Some(rotation),
                    CaptureRotationObservation::NotProvidedBySource => None,
                };
                (rotation, observed.safe_insets)
            }
            CaptureGeometryObservation::Unknown(_)
            | CaptureGeometryObservation::NotApplicable(_) => (None, None),
        };
        Shape {
            width: frame.width,
            height: frame.height,
            rotation,
            insets,
            anchor_area: rule.anchor_area,
            digest: self.digest.clone(),
            generation: rule.generation,
        }
    }

    fn plan(&self, shape: &Shape) -> Result<CalibrationPlan, RequestFailure> {
        let base = self.package.resolution();
        // The same limits as an instance rule by factor. The safe area may bring
        // the lower bound down; the full frame still determines the upper bound.
        let bounds = (1_000, 8_000);
        let mut range = calibration_frame_range((shape.width, shape.height), base, bounds);
        if shape.anchor_area == DisplayArea::SafeArea
            && let Some(insets) = shape.insets
        {
            let safe = (
                shape
                    .width
                    .saturating_sub(insets.left)
                    .saturating_sub(insets.right),
                shape
                    .height
                    .saturating_sub(insets.top)
                    .saturating_sub(insets.bottom),
            );
            range.0 = range.0.min(calibration_frame_range(safe, base, bounds).0);
        }
        CalibrationPlan::new(range, Some(bounds), CALIBRATION_STEPS_MILLI.to_vec())
            .map(CalibrationPlan::follow_place)
            .map_err(|_| {
                refused(RuntimeHostError::request(
                    HostCode::ContainedTaskGeometryFrameExtentInvalid,
                    HostLocation::ObserveTaskGeometry,
                    RuntimeErrorCode::CaptureFailed,
                ))
            })
    }

    fn verify(
        &self,
        frame: &Frame,
        layout: &StandardPackDisplayLayout,
        page: &str,
    ) -> Result<bool, RequestFailure> {
        let pages = self.package.page_ids();
        let found = self
            .package
            .calibration_pages_on_frame(frame, layout, &pages)
            .map_err(analysis_failed)?;
        let mut recognised = false;
        for matched in found {
            let anchor = canonical_page_anchor(self.package.game(), &matched);
            if anchor == page {
                recognised = true;
            } else if self.whole_pages.contains(&anchor) {
                return Ok(false);
            }
        }
        Ok(recognised)
    }

    fn measure(
        &self,
        frame: &Frame,
        shape: &Shape,
        mut active: impl FnMut() -> Result<(), RequestFailure>,
    ) -> Result<(&str, CalibrationPoint), RequestFailure> {
        let plan = self.plan(shape)?;
        let mut problem = DisplayProblem::CalibrationUnmatched;
        let rule = layout(self.package.game(), shape.anchor_area, plan.range().0);
        for page in &self.declarations.pages {
            active()?;
            let sweep = self.package.sweep_display(
                frame,
                &rule,
                &page.marks,
                &plan,
                &mut active,
                analysis_failed,
            )?;
            active()?;
            match sweep.placement(CALIBRATION_TOLERANCE_PX) {
                CalibrationPlacement::Placed(point) => {
                    let mapped = layout(self.package.game(), shape.anchor_area, point.factor_milli);
                    if self.verify(frame, &mapped, &page.page)? {
                        return Ok((&page.page, point));
                    }
                    problem = DisplayProblem::CalibrationUnverified;
                }
                CalibrationPlacement::Misplaced(_) => {
                    if problem == DisplayProblem::CalibrationUnmatched {
                        problem = DisplayProblem::CalibrationMisplaced;
                    }
                }
                CalibrationPlacement::Unmatched => {}
                // The sweep never reports time up as a partial result: the
                // callback propagates cancellation as a run failure instead.
                CalibrationPlacement::Unfinished => {
                    return Err(refused(RuntimeHostError::request(
                        RuntimeErrorCode::ContainedTaskDeadlineExceeded,
                        HostLocation::ObserveTaskGeometry,
                        RuntimeErrorCode::ContainedTaskDeadlineExceeded,
                    )));
                }
            }
        }
        active()?;
        Err(refused(unresolved(
            frame,
            self.package.resolution(),
            problem,
        )))
    }
}

impl RuntimeContainedTask<'_> {
    fn load_calibration(&mut self, frame: &Frame) -> Result<Arc<Features>, RequestFailure> {
        let (game, server) = &self.declared_game_server;
        let base = self
            .display_base
            .map(|extent| (extent.width(), extent.height()))
            .ok_or_else(|| {
                refused(RuntimeHostError::request(
                    HostCode::ContainedTaskGeometryFrameExtentInvalid,
                    HostLocation::ObserveTaskGeometry,
                    RuntimeErrorCode::CaptureFailed,
                ))
            })?;
        let undeclared = || unresolved(frame, base, DisplayProblem::CalibrationUndeclared);
        let Some(declared) = self.host.calibration_declaration(game, server)? else {
            return Err(refused(undeclared()));
        };
        let invalid = |issues: &[StandardPackRootIssue]| {
            refused(undeclared().with_outcome_values(|outcome| {
                let outcome = outcome.path(&declared.path);
                match issues.first() {
                    Some(issue) => outcome.json_pointer(issue.pointer.clone()),
                    None => outcome,
                }
            }))
        };
        let declarations = parse_standard_pack_display_calibration(&declared.bytes, game)
            .map_err(|issues| invalid(&issues))?;
        let templates = self
            .host
            .instance_templates(self.instance_alias)
            .map_err(refused)?;
        let (admitted, _, hash) = PreparedContainedTask::load_path_with_resident_bytes(
            self.instance_alias,
            &declared.features.path,
            self.host.execution()?.vision_provider(),
            self.host
                .package_material_deadline(self.control.deadline())?,
        )
        .map_err(|error| refused(undeclared().with_caused_by(error.outcome())))?;
        let Some(hash) = hash else {
            return Err(refused(undeclared()));
        };
        let package = templates.task(admitted);
        let pages: BTreeSet<_> = package
            .page_ids()
            .into_iter()
            .map(|page| canonical_page_anchor(game, page))
            .collect();
        if package.execution_mode() != "recognize_only"
            || package.game() != game.as_str()
            || package.server() != server.as_str()
            || package.resolution() != base
            || pages
                != declared
                    .pages
                    .pages
                    .iter()
                    .map(|item| item.id.clone())
                    .collect::<BTreeSet<_>>()
        {
            return Err(refused(undeclared()));
        }
        self.host.bind_run_tables(&package, &mut self.tables)?;
        let marks = package
            .declared_calibration_marks(&declarations)
            .map_err(|error| refused(undeclared().with_caused_by(error.outcome())))?;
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
        let whole_pages = declared
            .pages
            .pages
            .into_iter()
            .filter(|p| p.kind == StandardPackPageKind::Page)
            .map(|p| p.id)
            .collect();
        Ok(Arc::new(Features {
            digest,
            declarations,
            package,
            whole_pages,
        }))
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
        let stored = {
            let _gate = lock(&self.host.fact_write_gate, DisplayLocation::Calibration)?;
            self.host.read_calibration_under_gate(self.instance_alias)?
        };
        let previous = match stored {
            Ok(rows) => rows.factor(&shape),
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
        &self,
        pending: &'a PendingCalibration,
        frame: &Frame,
    ) -> Result<(&'a str, CalibrationPoint), RequestFailure> {
        pending
            .features
            .measure(frame, &pending.shape, || self.check_calibration_time())
    }

    pub(super) fn verify_display(
        &mut self,
        pending: &PendingCalibration,
        verify: &Frame,
        page: &str,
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
        if features.shape(verify, *rule) != *shape || !features.verify(verify, &mapped, page)? {
            return Err(refused(unresolved(
                verify,
                features.package.resolution(),
                DisplayProblem::CalibrationUnverified,
            )));
        }
        self.ensure_active()?;
        let measurement = Measurement {
            shape: shape.clone(),
            factor_milli: point.factor_milli,
            score_milli: (point.score.clamp(0.0, 1.0) * 1_000.0).round() as u32,
            misplaced_px: point.misplaced_px.ok_or_else(|| {
                refused(unresolved(
                    verify,
                    features.package.resolution(),
                    DisplayProblem::CalibrationMisplaced,
                ))
            })?,
            page: page.into(),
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
        let warning = Outcome::new(DisplayCode::CalibrationRecordUnreadable)
            .operation(DisplayLocation::Calibration)
            .alias(self.instance_alias)
            .fact_key(KEY)
            .json_pointer(defect.pointer());
        self.host.fatal.report_warning(&warning);
        self.host
            .append_event_raw(
                EventSeverity::Warning,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                self.host.events.system_links()?,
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

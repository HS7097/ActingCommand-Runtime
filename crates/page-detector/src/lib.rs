// SPDX-License-Identifier: AGPL-3.0-only

mod codes;
// Workflow #396 REC-1.
#[cfg(test)]
mod text_read_tests;
// Workflow #396 REC-2.
#[cfg(test)]
mod unique_tests;
// Workflow #396 REC-6.
#[cfg(test)]
mod lazy_tests;
// An OCR region between two templates, never forbidden.
#[cfg(test)]
mod gate_ocr_between;

pub use codes::PageDetectorCode;

use actingcommand_contract::TaskDiagnosticTargetSkip;
use actingcommand_contract::outcome::Code;
use actingcommand_recognition::Scene;
use actingcommand_recognition_pack::{
    RecognitionEvaluator, RecognitionPackError, TargetEvaluation, TargetKind,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fmt;
use std::time::{Duration, Instant};

pub type PageDetectorResult<T> = Result<T, PageDetectorError>;
pub type PageBatchResult = Result<Vec<PageOutcome>, BatchLevelError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum PageDetectorErrorSeverity {
    Fatal,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PageDetectorError {
    severity: PageDetectorErrorSeverity,
    message: String,
    pub completed_targets: Vec<PageTargetEvaluation>,
    pub failed_target: Option<Box<PageTargetFailure>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    declaration_issue: Option<Box<actingcommand_contract::ResourceDeclarationIssue>>,
    #[serde(skip)]
    ppocr_diagnostics: actingcommand_contract::PpocrDiagnostics,
    /// Workflow #522 S4b (`contracts/display-adapter.md` section 8, "A declared anchor"): the page
    /// could match, but its match depends on `failed_target`, a target the scene's placed copy
    /// leaves unread ([`Self::unplaced_target`]); `false` for every other error.
    #[serde(skip)]
    undetermined: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PageTargetFailure {
    pub target_id: String,
    pub role: PageTargetRole,
    pub group_index: Option<usize>,
    pub target_index: usize,
    pub cause: RecognitionPackError,
}

impl PageDetectorError {
    pub fn fatal(message: impl Into<String>) -> Self {
        Self {
            severity: PageDetectorErrorSeverity::Fatal,
            message: message.into(),
            completed_targets: Vec::new(),
            failed_target: None,
            declaration_issue: None,
            ppocr_diagnostics: Vec::new(),
            undetermined: false,
        }
    }

    pub fn severity(&self) -> PageDetectorErrorSeverity {
        self.severity
    }

    /// Workflow #522 S4b (`contracts/display-adapter.md` section 8, "A declared anchor"): when the
    /// page could match but its match depends on a target the scene's placed copy leaves unread
    /// (its box, placed with the anchor its package declares, does not fit the scene), that target,
    /// whose `cause` is its refusal (`display_map_unresolved` naming it); `None` for every other
    /// error, an evaluation error of such a target that the page reads through a check included.
    pub fn unplaced_target(&self) -> Option<&PageTargetFailure> {
        self.failed_target.as_deref().filter(|_| self.undetermined)
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn ppocr_diagnostics(&self) -> actingcommand_contract::PpocrDiagnostics {
        self.completed_targets
            .iter()
            .flat_map(|target| target.evaluation.ppocr_diagnostics().iter().cloned())
            .chain(self.ppocr_diagnostics.iter().cloned())
            .collect()
    }

    pub fn with_ppocr_diagnostics(
        mut self,
        diagnostics: actingcommand_contract::PpocrDiagnostics,
    ) -> Self {
        self.ppocr_diagnostics.extend(diagnostics);
        self
    }

    pub fn declaration_issue(&self) -> Option<&actingcommand_contract::ResourceDeclarationIssue> {
        self.declaration_issue.as_deref()
    }

    fn after(mut self, earlier: impl IntoIterator<Item = PageTargetEvaluation>) -> Self {
        let mut completed = earlier.into_iter().collect::<Vec<_>>();
        completed.append(&mut self.completed_targets);
        self.completed_targets = completed;
        self
    }
}

impl fmt::Display for PageDetectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.severity {
            PageDetectorErrorSeverity::Fatal => {
                write!(f, "fatal page detector error: {}", self.message)
            }
        }
    }
}

impl Error for PageDetectorError {}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PageSet {
    pub schema_version: String,
    pub pages: Vec<PageDefinition>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PageDefinition {
    pub id: String,
    pub required: Vec<String>,
    #[serde(default)]
    pub any_of: Vec<Vec<String>>,
    #[serde(default)]
    pub optional: Vec<String>,
    #[serde(default)]
    pub forbidden: Vec<String>,
}

/// Workflow #407 LOAD-2 (register §1.258): the loading pages a pack compiled from its loading
/// copy, the member `loading` of its derived page set: pages beside the page set, never in it, and
/// the effective allowance `max_ms` of one confirmation.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoadingPageSet {
    pub max_ms: u64,
    pub pages: Vec<PageDefinition>,
}

#[derive(Debug, Clone)]
pub struct PageDetector {
    page_set: PageSet,
    page_indexes: HashMap<String, usize>,
    /// Workflow #407 LOAD-2: the loading pages, by id, outside `page_set`.
    loading: Option<LoadingPageSet>,
    loading_indexes: HashMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PageEvaluation {
    pub page_id: String,
    pub matched: bool,
    pub required_passed: usize,
    pub required_total: usize,
    pub any_of_passed: usize,
    pub any_of_total: usize,
    pub optional_passed: usize,
    pub optional_total: usize,
    pub forbidden_passed: usize,
    pub forbidden_total: usize,
    pub target_results: Vec<PageTargetEvaluation>,
    pub message: String,
}

impl PageEvaluation {
    pub fn ppocr_diagnostics(&self) -> actingcommand_contract::PpocrDiagnostics {
        self.target_results
            .iter()
            .flat_map(|target| target.evaluation.ppocr_diagnostics().iter().cloned())
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TimedPageEvaluation {
    pub evaluation: PageEvaluation,
    pub duration: Duration,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PageOutcome {
    pub index: usize,
    pub page_id: String,
    pub result: PageDetectorResult<PageEvaluation>,
}

/// Its serde spelling is the registered code it names (Workflow #378 A2-P).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PageUnexecutedReason {
    BatchValidationFailed,
    BatchTerminated,
}

impl PageUnexecutedReason {
    /// The registered code this reason names.
    pub const fn code(self) -> Code {
        match self {
            Self::BatchValidationFailed => PageDetectorCode::BatchValidationFailed.code(),
            Self::BatchTerminated => PageDetectorCode::BatchTerminated.code(),
        }
    }
}

impl fmt::Display for PageUnexecutedReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code().as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnexecutedPage {
    pub index: usize,
    pub page_id: String,
    pub reason: PageUnexecutedReason,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BatchLevelError {
    pub cause: Box<PageDetectorError>,
    pub completed: Vec<PageOutcome>,
    pub unexecuted: Vec<UnexecutedPage>,
}

impl BatchLevelError {
    pub fn ppocr_diagnostics(&self) -> actingcommand_contract::PpocrDiagnostics {
        let mut diagnostics: actingcommand_contract::PpocrDiagnostics = self
            .completed
            .iter()
            .flat_map(|outcome| match &outcome.result {
                Ok(page) => page.ppocr_diagnostics(),
                Err(error) => error.ppocr_diagnostics(),
            })
            .collect();
        // The batch can store the same terminal cause both in completed and as cause.
        for report in self.cause.ppocr_diagnostics() {
            if !diagnostics
                .iter()
                .any(|existing| std::sync::Arc::ptr_eq(existing, &report))
            {
                diagnostics.push(report);
            }
        }
        diagnostics
    }
}

impl fmt::Display for BatchLevelError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "page evaluation batch terminated after {} completed page(s), leaving {} unexecuted page(s): {}",
            self.completed.len(),
            self.unexecuted.len(),
            self.cause
        )
    }
}

impl Error for BatchLevelError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(self.cause.as_ref())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PageTargetEvaluation {
    pub target_id: String,
    pub role: PageTargetRole,
    pub passed: bool,
    pub message: String,
    pub group_index: Option<usize>,
    pub target_index: usize,
    pub evaluation: TargetEvaluation,
    /// Workflow #396 REC-6: a lazy target the page recognition did not evaluate because the
    /// page could no longer match; it did not pass and its `evaluation` carries no evidence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<TaskDiagnosticTargetSkip>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum PageTargetRole {
    Required,
    AnyOf,
    Optional,
    Forbidden,
}

pub fn load_page_set_from_json_str(json: &str) -> PageDetectorResult<PageSet> {
    let value: serde_json::Value = serde_json::from_str(json)
        .map_err(|err| PageDetectorError::fatal(format!("failed to parse page set JSON: {err}")))?;
    let schema = value
        .get("schema_version")
        .and_then(serde_json::Value::as_str);
    let check =
        |value: &serde_json::Value, pointer: &str, fields: &[&str]| -> PageDetectorResult<()> {
            if let Some(object) = value.as_object()
                && let Some(field) = object
                    .keys()
                    .find(|field| !fields.contains(&field.as_str()))
            {
                let (reason, description) = if pointer.is_empty()
                    && ["converter_schema_version", "generated", "generated_by"]
                        .contains(&field.as_str())
                {
                    (
                        actingcommand_contract::ResourceDeclarationReason::UnconsumedField,
                        "unconsumed",
                    )
                } else {
                    (
                        actingcommand_contract::ResourceDeclarationReason::UnknownField,
                        "unknown",
                    )
                };
                let mut error = PageDetectorError::fatal(format!(
                    "{pointer} contains {description} field '{field}'"
                ));
                error.declaration_issue =
                    Some(Box::new(actingcommand_contract::ResourceDeclarationIssue {
                        declaration_file: "recognition.pages.json".to_string(),
                        field_path: format!(
                            "{pointer}/{}",
                            field.replace('~', "~0").replace('/', "~1")
                        ),
                        schema_version: schema.map(str::to_owned),
                        reason,
                    }));
                return Err(error);
            }
            Ok(())
        };
    check(&value, "", &["schema_version", "pages", "loading"])?;
    if let Some(pages) = value.get("pages").and_then(serde_json::Value::as_array) {
        for (index, page) in pages.iter().enumerate() {
            check(
                page,
                &format!("/pages/{index}"),
                &["id", "required", "any_of", "optional", "forbidden"],
            )?;
        }
    }
    // Workflow #407 LOAD-2: the loading pages a source pack compiles beside its pages.
    if let Some(loading) = value.get("loading") {
        check(loading, "/loading", &["max_ms", "pages"])?;
        if let Some(pages) = loading.get("pages").and_then(serde_json::Value::as_array) {
            for (index, page) in pages.iter().enumerate() {
                check(
                    page,
                    &format!("/loading/pages/{index}"),
                    &["id", "required", "any_of", "optional", "forbidden"],
                )?;
            }
        }
    }
    serde_json::from_value(value)
        .map_err(|err| PageDetectorError::fatal(format!("failed to parse page set JSON: {err}")))
}

/// Workflow #407 LOAD-2 (register §1.258): the member `loading` of a derived page set, checked as
/// [`load_page_set_from_json_str`] checks the page set; `None` when the page set declares none.
pub fn load_loading_pages_from_json_str(json: &str) -> PageDetectorResult<Option<LoadingPageSet>> {
    let value: serde_json::Value = serde_json::from_str(json)
        .map_err(|err| PageDetectorError::fatal(format!("failed to parse page set JSON: {err}")))?;
    value
        .get("loading")
        .map(|loading| {
            serde_json::from_value(loading.clone()).map_err(|err| {
                PageDetectorError::fatal(format!("failed to parse the page set's loading: {err}"))
            })
        })
        .transpose()
}

pub fn require_all_page_evaluations(
    outcomes: Vec<PageOutcome>,
) -> PageDetectorResult<Vec<PageEvaluation>> {
    let mut evaluations = Vec::with_capacity(outcomes.len());
    let mut failures = Vec::new();
    let mut diagnostics = Vec::new();

    for outcome in outcomes {
        diagnostics.extend(match &outcome.result {
            Ok(page) => page.ppocr_diagnostics(),
            Err(error) => error.ppocr_diagnostics(),
        });
        match outcome.result {
            Ok(evaluation) => evaluations.push(evaluation),
            Err(error) => failures.push(format!(
                "[{}] '{}': {}",
                outcome.index, outcome.page_id, error
            )),
        }
    }

    if failures.is_empty() {
        Ok(evaluations)
    } else {
        Err(PageDetectorError::fatal(format!(
            "page evaluation batch completed with {} successful page(s) and {} failed page(s): {}",
            evaluations.len(),
            failures.len(),
            failures.join("; ")
        ))
        .with_ppocr_diagnostics(diagnostics))
    }
}

impl PageDetector {
    pub fn new(page_set: PageSet) -> PageDetectorResult<Self> {
        validate_page_set(&page_set)?;
        let page_indexes = page_set
            .pages
            .iter()
            .enumerate()
            .map(|(index, page)| (page.id.clone(), index))
            .collect();

        Ok(Self {
            page_set,
            page_indexes,
            loading: None,
            loading_indexes: HashMap::new(),
        })
    }

    /// Workflow #407 LOAD-2 (register §1.258): the detector with the pack's loading pages, kept
    /// outside the page set: [`Self::page_ids`], [`Self::contains_page`] and every
    /// `evaluate_all_*` leave them out, [`Self::evaluate_pages_outcomes_in_context`] evaluates them
    /// by id. Refused: no page or more than `MAX_LOADING_PAGES`, a `max_ms` outside
    /// 1..=`MAX_LOADING_MS`, a page that breaks the rules of a page definition, and a page id that
    /// is empty, repeated or a page of the page set.
    pub fn with_loading_pages(mut self, loading: LoadingPageSet) -> PageDetectorResult<Self> {
        use actingcommand_contract::{MAX_LOADING_MS, MAX_LOADING_PAGES};
        if !(1..=MAX_LOADING_PAGES).contains(&loading.pages.len()) {
            return Err(PageDetectorError::fatal(format!(
                "loading holds {} page(s), expected 1 to {MAX_LOADING_PAGES}",
                loading.pages.len()
            )));
        }
        if !(1..=MAX_LOADING_MS).contains(&loading.max_ms) {
            return Err(PageDetectorError::fatal(format!(
                "loading max_ms {} is outside 1..={MAX_LOADING_MS}",
                loading.max_ms
            )));
        }
        let mut indexes = HashMap::new();
        for (index, page) in loading.pages.iter().enumerate() {
            if page.id.is_empty() {
                return Err(PageDetectorError::fatal(format!(
                    "loading page[{index}] id is empty"
                )));
            }
            if self.page_indexes.contains_key(&page.id)
                || indexes.insert(page.id.clone(), index).is_some()
            {
                return Err(PageDetectorError::fatal(format!(
                    "loading page id '{}' is duplicated",
                    page.id
                )));
            }
            validate_page_definition(page)?;
        }
        self.loading = Some(loading);
        self.loading_indexes = indexes;
        Ok(self)
    }

    /// Workflow #407 LOAD-2: the ids of the loading pages, in their order; none without them.
    pub fn loading_page_ids(&self) -> impl Iterator<Item = &str> {
        self.loading
            .iter()
            .flat_map(|loading| loading.pages.iter().map(|page| page.id.as_str()))
    }

    /// Workflow #407 LOAD-2: the allowance of one confirmation the loading pages declare.
    pub fn loading_max_ms(&self) -> Option<u64> {
        self.loading.as_ref().map(|loading| loading.max_ms)
    }

    pub fn validate(&self, evaluator: &RecognitionEvaluator) -> PageDetectorResult<()> {
        self.validate_keeping(evaluator, HashSet::new())
    }

    /// [`Self::validate`] for a page recognition that keeps its observations of `kept`, the
    /// field, reading and collection targets of its task (Workflow #396 REC-8): a page that
    /// names one of them reads it as one more text read of the page recognition's budget.
    pub fn validate_keeping(
        &self,
        evaluator: &RecognitionEvaluator,
        kept: HashSet<String>,
    ) -> PageDetectorResult<()> {
        // Workflow #396 REC-1: one page recognition reads located text for every page of the
        // set, so the set's reads, each distinct request once, stay within one consumer's
        // budget; the page whose rule exceeds it is the refused declaration.
        let mut text_reads = actingcommand_recognition_pack::TextReadCount::keeping(kept);
        for (page_index, page) in self.page_set.pages.iter().enumerate() {
            for target_id in page_target_ids(page) {
                match evaluator.target_kind(target_id).map_err(pack_error)? {
                    TargetKind::Template
                    | TargetKind::Color
                    | TargetKind::Ocr
                    | TargetKind::Nn
                    | TargetKind::ColorDigest
                    | TargetKind::ColorShare
                    | TargetKind::Composite
                    | TargetKind::ValueTest => {}
                    TargetKind::ClickOnly => {
                        return Err(PageDetectorError::fatal(format!(
                            "page definition references click-only target: {target_id}"
                        )));
                    }
                }
                if let Err(overrun) = evaluator.count_text_reads(&mut text_reads, target_id) {
                    let mut error = PageDetectorError::fatal(format!(
                        "page '{}' exceeds the page recognition's text read budget: {}={} limit={}",
                        page.id, overrun.budget, overrun.used, overrun.limit
                    ));
                    error.declaration_issue =
                        Some(Box::new(actingcommand_contract::ResourceDeclarationIssue {
                            declaration_file: "recognition.pages.json".to_string(),
                            field_path: format!("/pages/{page_index}"),
                            schema_version: Some(self.page_set.schema_version.clone()),
                            reason: actingcommand_contract::ResourceDeclarationReason::InvalidValue,
                        }));
                    return Err(error);
                }
            }
            let refused = |forbidden_index: usize, message: String| {
                let mut error = PageDetectorError::fatal(message);
                error.declaration_issue =
                    Some(Box::new(actingcommand_contract::ResourceDeclarationIssue {
                        declaration_file: "recognition.pages.json".to_string(),
                        field_path: format!("/pages/{page_index}/forbidden/{forbidden_index}"),
                        schema_version: Some(self.page_set.schema_version.clone()),
                        reason: actingcommand_contract::ResourceDeclarationReason::InvalidValue,
                    }));
                error
            };
            for (forbidden_index, target_id) in page.forbidden.iter().enumerate() {
                // Workflow #396 REC-6: a value test that cannot read does not pass, which in
                // `forbidden` would let the page match unseen; it is refused there, directly or
                // as a member of a check.
                if evaluator.tests_values(target_id) {
                    return Err(refused(
                        forbidden_index,
                        format!(
                            "page '{}' forbids '{target_id}', which tests values",
                            page.id
                        ),
                    ));
                }
                // A region between two templates that cannot be placed (an anchor missing, the
                // bounds too close) does not pass, with both anchors required too, so in
                // `forbidden` it would let the page match unseen: it is refused there, directly or
                // as a member of a check.
                if evaluator.reads_between_templates(target_id) {
                    return Err(refused(
                        forbidden_index,
                        format!(
                            "page '{}' forbids '{target_id}', which reads between two templates",
                            page.id
                        ),
                    ));
                }
                // Workflow #390 R-10 (REC-M §8.6, option 2): an OCR target whose anchor did not
                // pass does not pass either. In `forbidden`, directly or as a member of a check,
                // it is admitted only when its anchor template is directly in the page's
                // `required`, so a missing anchor rules the page out before it can match unseen.
                if let Some(anchor) = evaluator
                    .ocr_anchors(target_id)
                    .map_err(pack_error)?
                    .into_iter()
                    .find(|anchor| !page.required.iter().any(|required| required == anchor))
                {
                    return Err(refused(
                        forbidden_index,
                        format!(
                            "page '{}' forbids '{target_id}', whose OCR anchor '{anchor}' is not required on the page",
                            page.id
                        ),
                    ));
                }
            }
        }
        // Workflow #407 LOAD-2: a loading page reads single-frame template and colour targets only.
        for page in self.loading.iter().flat_map(|loading| &loading.pages) {
            for target_id in page_target_ids(page) {
                if !matches!(
                    evaluator.target_kind(target_id).map_err(pack_error)?,
                    TargetKind::Template | TargetKind::Color
                ) {
                    return Err(PageDetectorError::fatal(format!(
                        "loading page '{}' reads '{target_id}', which is no template or colour target",
                        page.id
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn contains_page(&self, page_id: &str) -> bool {
        self.page_indexes.contains_key(page_id)
    }

    pub fn page_ids(&self) -> impl Iterator<Item = &str> {
        self.page_set.pages.iter().map(|page| page.id.as_str())
    }

    pub fn page_definitions(&self) -> &[PageDefinition] {
        &self.page_set.pages
    }

    pub fn page_uses_any_of(&self, page_id: &str) -> bool {
        self.page_indexes
            .get(page_id)
            .is_some_and(|index| !self.page_set.pages[*index].any_of.is_empty())
    }

    pub fn evaluate_page(
        &self,
        evaluator: &RecognitionEvaluator,
        scene: &Scene,
        page_id: &str,
    ) -> PageDetectorResult<PageEvaluation> {
        self.validate(evaluator)?;
        let page = self.page(page_id)?;
        self.evaluate_page_definition(evaluator, scene, page)
    }

    pub fn evaluate_all(
        &self,
        evaluator: &RecognitionEvaluator,
        scene: &Scene,
    ) -> PageDetectorResult<Vec<PageEvaluation>> {
        let outcomes = self
            .evaluate_all_outcomes(evaluator, scene)
            .map_err(|error| {
                PageDetectorError::fatal(error.to_string())
                    .with_ppocr_diagnostics(error.ppocr_diagnostics())
            })?;
        require_all_page_evaluations(outcomes)
    }

    pub fn evaluate_all_timed(
        &self,
        evaluator: &RecognitionEvaluator,
        scene: &Scene,
    ) -> PageDetectorResult<Vec<TimedPageEvaluation>> {
        self.evaluate_all_timed_with(
            evaluator,
            scene,
            |_index, _page| Instant::now(),
            |started| started.elapsed(),
        )
    }

    /// #411 Lab B-2: [`Self::evaluate_all_timed`] in `context`, whose frame set (a target
    /// consensus's frames, oldest first, the last the current frame) every page target reads.
    pub fn evaluate_all_timed_in_context(
        &self,
        context: &actingcommand_recognition_pack::SceneEvaluation<'_>,
    ) -> PageDetectorResult<Vec<TimedPageEvaluation>> {
        self.evaluate_all_timed_in_context_with(
            context,
            |_index, _page| Instant::now(),
            |started| started.elapsed(),
        )
    }

    fn evaluate_all_timed_with<M>(
        &self,
        evaluator: &RecognitionEvaluator,
        scene: &Scene,
        start: impl FnMut(usize, &PageDefinition) -> M,
        elapsed: impl FnMut(M) -> Duration,
    ) -> PageDetectorResult<Vec<TimedPageEvaluation>> {
        self.evaluate_all_timed_in_context_with(&evaluator.scene_context(scene), start, elapsed)
    }

    fn evaluate_all_timed_in_context_with<M>(
        &self,
        context: &actingcommand_recognition_pack::SceneEvaluation<'_>,
        mut start: impl FnMut(usize, &PageDefinition) -> M,
        mut elapsed: impl FnMut(M) -> Duration,
    ) -> PageDetectorResult<Vec<TimedPageEvaluation>> {
        let mut durations = Vec::with_capacity(self.page_set.pages.len());
        let outcomes = self
            .evaluate_all_outcomes_with(context.evaluator(), context.scene(), |index, page| {
                let started = start(index, page);
                let result = self.evaluate_page_in_context(context, page);
                durations.push(elapsed(started));
                result
            })
            .map_err(|error| {
                PageDetectorError::fatal(error.to_string())
                    .with_ppocr_diagnostics(error.ppocr_diagnostics())
            })?;
        let evaluations = require_all_page_evaluations(outcomes)?;
        if evaluations.len() != durations.len() {
            return Err(PageDetectorError::fatal(format!(
                "page duration invariant failed: {} evaluation(s), {} duration(s)",
                evaluations.len(),
                durations.len()
            ))
            .with_ppocr_diagnostics(
                evaluations
                    .iter()
                    .flat_map(PageEvaluation::ppocr_diagnostics)
                    .collect(),
            ));
        }
        Ok(evaluations
            .into_iter()
            .zip(durations)
            .map(|(evaluation, duration)| TimedPageEvaluation {
                evaluation,
                duration,
            })
            .collect())
    }

    pub fn evaluate_all_outcomes(
        &self,
        evaluator: &RecognitionEvaluator,
        scene: &Scene,
    ) -> PageBatchResult {
        self.evaluate_all_outcomes_in_context(&evaluator.scene_context(scene))
    }

    pub fn evaluate_all_in_context(
        &self,
        context: &actingcommand_recognition_pack::SceneEvaluation<'_>,
    ) -> PageDetectorResult<Vec<PageEvaluation>> {
        let outcomes = self
            .evaluate_all_outcomes_in_context(context)
            .map_err(|error| {
                PageDetectorError::fatal(error.to_string())
                    .with_ppocr_diagnostics(error.ppocr_diagnostics())
            })?;
        require_all_page_evaluations(outcomes)
    }

    pub fn evaluate_all_outcomes_in_context(
        &self,
        context: &actingcommand_recognition_pack::SceneEvaluation<'_>,
    ) -> PageBatchResult {
        self.evaluate_all_outcomes_with(context.evaluator(), context.scene(), |_, page| {
            self.evaluate_page_in_context(context, page)
        })
    }

    /// Workflow #336 (`linear_steps`): evaluates only the listed page ids, in list order, with
    /// the per-page outcomes of [`Self::evaluate_all_outcomes_in_context`]. Each outcome's
    /// `index` is the page's index in the page set. An id outside the page set fails the batch
    /// before any page is evaluated. Workflow #407 LOAD-2: a loading page is found by its id too,
    /// its `index` counted after the page set's pages.
    pub fn evaluate_pages_outcomes_in_context(
        &self,
        context: &actingcommand_recognition_pack::SceneEvaluation<'_>,
        page_ids: &[&str],
    ) -> PageBatchResult {
        let mut pages = Vec::with_capacity(page_ids.len());
        for page_id in page_ids {
            if let Some(index) = self.page_indexes.get(*page_id).copied() {
                pages.push((index, &self.page_set.pages[index]));
            } else if let (Some(index), Some(loading)) =
                (self.loading_indexes.get(*page_id).copied(), &self.loading)
            {
                pages.push((self.page_set.pages.len() + index, &loading.pages[index]));
            } else {
                return Err(BatchLevelError {
                    cause: Box::new(PageDetectorError::fatal(format!(
                        "page id not found: {page_id}"
                    ))),
                    completed: Vec::new(),
                    unexecuted: Vec::new(),
                });
            }
        }
        if let Err(cause) = validate_batch_request(context.evaluator(), context.scene()) {
            return Err(BatchLevelError {
                cause: Box::new(cause),
                completed: Vec::new(),
                unexecuted: unexecuted_pages(&pages, PageUnexecutedReason::BatchValidationFailed),
            });
        }
        let mut completed = Vec::with_capacity(pages.len());
        for (position, &(index, page)) in pages.iter().enumerate() {
            match self.evaluate_page_in_context(context, page) {
                Ok(evaluation) if evaluation.page_id == page.id => completed.push(PageOutcome {
                    index,
                    page_id: page.id.clone(),
                    result: Ok(evaluation),
                }),
                Ok(evaluation) => {
                    let cause = PageDetectorError::fatal(format!(
                        "page evaluation invariant failed at index {index}: expected page_id '{}', got '{}'",
                        page.id, evaluation.page_id
                    )).with_ppocr_diagnostics(evaluation.ppocr_diagnostics());
                    completed.push(PageOutcome {
                        index,
                        page_id: page.id.clone(),
                        result: Err(cause.clone()),
                    });
                    return Err(BatchLevelError {
                        cause: Box::new(cause),
                        completed,
                        unexecuted: unexecuted_pages(
                            &pages[position + 1..],
                            PageUnexecutedReason::BatchTerminated,
                        ),
                    });
                }
                Err(error) => completed.push(PageOutcome {
                    index,
                    page_id: page.id.clone(),
                    result: Err(error),
                }),
            }
        }
        Ok(completed)
    }

    fn evaluate_all_outcomes_with(
        &self,
        evaluator: &RecognitionEvaluator,
        scene: &Scene,
        mut evaluate: impl FnMut(usize, &PageDefinition) -> PageDetectorResult<PageEvaluation>,
    ) -> PageBatchResult {
        if let Err(cause) = validate_batch_request(evaluator, scene) {
            return Err(self.batch_error(
                cause,
                Vec::new(),
                0,
                PageUnexecutedReason::BatchValidationFailed,
            ));
        }

        let mut completed = Vec::with_capacity(self.page_set.pages.len());
        for (index, page) in self.page_set.pages.iter().enumerate() {
            match evaluate(index, page) {
                Ok(evaluation) if evaluation.page_id == page.id => completed.push(PageOutcome {
                    index,
                    page_id: page.id.clone(),
                    result: Ok(evaluation),
                }),
                Ok(evaluation) => {
                    let cause = PageDetectorError::fatal(format!(
                        "page evaluation invariant failed at index {index}: expected page_id '{}', got '{}'",
                        page.id, evaluation.page_id
                    )).with_ppocr_diagnostics(evaluation.ppocr_diagnostics());
                    completed.push(PageOutcome {
                        index,
                        page_id: page.id.clone(),
                        result: Err(cause.clone()),
                    });
                    return Err(self.batch_error(
                        cause,
                        completed,
                        index + 1,
                        PageUnexecutedReason::BatchTerminated,
                    ));
                }
                Err(error) => completed.push(PageOutcome {
                    index,
                    page_id: page.id.clone(),
                    result: Err(error),
                }),
            }
        }
        Ok(completed)
    }

    fn batch_error(
        &self,
        cause: PageDetectorError,
        completed: Vec<PageOutcome>,
        first_unexecuted: usize,
        reason: PageUnexecutedReason,
    ) -> BatchLevelError {
        let unexecuted = self
            .page_set
            .pages
            .iter()
            .enumerate()
            .skip(first_unexecuted)
            .map(|(index, page)| UnexecutedPage {
                index,
                page_id: page.id.clone(),
                reason,
            })
            .collect();
        BatchLevelError {
            cause: Box::new(cause),
            completed,
            unexecuted,
        }
    }

    fn page(&self, page_id: &str) -> PageDetectorResult<&PageDefinition> {
        let index = self
            .page_indexes
            .get(page_id)
            .ok_or_else(|| PageDetectorError::fatal(format!("page id not found: {page_id}")))?;
        Ok(&self.page_set.pages[*index])
    }

    fn evaluate_page_definition(
        &self,
        evaluator: &RecognitionEvaluator,
        scene: &Scene,
        page: &PageDefinition,
    ) -> PageDetectorResult<PageEvaluation> {
        self.evaluate_page_in_context(&evaluator.scene_context(scene), page)
    }

    /// Workflow #396 REC-6: the page's immediate targets are evaluated first, in the declared
    /// order `required`, `any_of`, `optional`, `forbidden`. Its lazy targets (located text, value
    /// tests and checks holding them) follow in the order `required`, `any_of`, `forbidden`,
    /// `optional`, and only while the page can still match: once an immediate `required` target
    /// failed, an `any_of` group of immediate targets all failed, an immediate `forbidden`
    /// target passed, or a lazy `required` target failed, every remaining lazy target is
    /// skipped (not passed, no provider call). The match is the one a full evaluation gives.
    ///
    /// Workflow #522 S4b (`contracts/display-adapter.md` section 8, "A declared anchor"): a target
    /// the scene's placed copy leaves unread (`RecognitionEvaluator::unplaced_refusal`) is not
    /// read, in either order, and does not rule the page out. The page is judged without it, and
    /// its results leave it out, unless its match depends on it: in `required`, or in an `any_of`
    /// group none of whose other targets passed, while no other target ruled the page out (a
    /// `required` target that failed, a `forbidden` one that passed, a group of read targets none
    /// of which passed); in `forbidden`, while every `required` target and every group passed. It
    /// never does in `optional`. Then the page is this error, naming the first such target in that
    /// order ([`PageDetectorError::unplaced_target`]). Every other target is read in the order and
    /// with the skips above, and a page without such a target is judged byte for byte as before.
    pub fn evaluate_page_in_context(
        &self,
        context: &actingcommand_recognition_pack::SceneEvaluation<'_>,
        page: &PageDefinition,
    ) -> PageDetectorResult<PageEvaluation> {
        let evaluator = context.evaluator();
        let required = target_slots(&page.required, PageTargetRole::Required, None);
        let any_of = page
            .any_of
            .iter()
            .enumerate()
            .flat_map(|(group_index, group)| {
                target_slots(group, PageTargetRole::AnyOf, Some(group_index))
            })
            .collect::<Vec<_>>();
        let optional = target_slots(&page.optional, PageTargetRole::Optional, None);
        let forbidden = target_slots(&page.forbidden, PageTargetRole::Forbidden, None);
        let lazy = |target_id: &str| evaluator.evaluates_lazily(target_id);

        let mut evaluation = PageTargets::default();
        let mut ruled_out = false;
        let mut passed_groups = HashSet::new();
        for &(slot, target_id) in required
            .iter()
            .chain(any_of.iter())
            .chain(optional.iter())
            .chain(forbidden.iter())
            .filter(|&&(_, target_id)| !lazy(target_id))
        {
            // Workflow #522 S4b: a target the placed copy leaves unread is not read.
            if evaluation.unplaced(evaluator, slot, target_id) {
                continue;
            }
            let passed = evaluation.evaluate(context, slot, target_id)?;
            ruled_out |= (slot.role == PageTargetRole::Required && !passed)
                || (slot.role == PageTargetRole::Forbidden && passed);
            if slot.role == PageTargetRole::AnyOf && passed {
                passed_groups.extend(slot.group_index);
            }
        }
        // Workflow #522 S4b: a group with an unread target is not ruled out by its read ones.
        ruled_out |= page.any_of.iter().enumerate().any(|(group_index, group)| {
            group.iter().all(|target_id| {
                !lazy(target_id) && evaluator.unplaced_refusal(target_id).is_none()
            }) && !passed_groups.contains(&group_index)
        });
        for &(slot, target_id) in required
            .iter()
            .chain(any_of.iter())
            .chain(forbidden.iter())
            .chain(optional.iter())
            .filter(|&&(_, target_id)| lazy(target_id))
        {
            // Workflow #522 S4b: a target the placed copy leaves unread is neither read nor
            // skipped.
            if evaluation.unplaced(evaluator, slot, target_id) {
                continue;
            }
            if ruled_out {
                evaluation.skip(evaluator, slot, target_id)?;
                continue;
            }
            let passed = evaluation.evaluate(context, slot, target_id)?;
            ruled_out |= slot.role == PageTargetRole::Required && !passed;
        }
        // Workflow #522 S4b: a page whose match depends on an unread target is undetermined.
        if let Some(undetermined) =
            evaluation.undetermined(&required, &any_of, page.any_of.len(), &forbidden)
        {
            return Err(undetermined);
        }
        let required_results = evaluation.in_order(&required);
        let any_of_results = (0..page.any_of.len())
            .map(|group_index| {
                evaluation.in_order(
                    &any_of
                        .iter()
                        .filter(|(slot, _)| slot.group_index == Some(group_index))
                        .copied()
                        .collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>();
        let optional_results = evaluation.in_order(&optional);
        let forbidden_results = evaluation.in_order(&forbidden);

        let required_passed = count_passed(&required_results);
        let any_of_passed = count_passed_groups(&any_of_results);
        let optional_passed = count_passed(&optional_results);
        let forbidden_passed = count_passed(&forbidden_results);
        let matched = required_passed == page.required.len()
            && any_of_passed == page.any_of.len()
            && forbidden_passed == 0;
        let message = page_message(
            matched,
            &required_results,
            &any_of_results,
            &forbidden_results,
        );

        let mut target_results = required_results;
        target_results.extend(any_of_results.iter().flatten().cloned());
        target_results.extend(optional_results);
        target_results.extend(forbidden_results);

        Ok(PageEvaluation {
            page_id: page.id.clone(),
            matched,
            required_passed,
            required_total: page.required.len(),
            any_of_passed,
            any_of_total: page.any_of.len(),
            optional_passed,
            optional_total: page.optional.len(),
            forbidden_passed,
            forbidden_total: page.forbidden.len(),
            target_results,
            message,
        })
    }
}

fn unexecuted_pages(
    pages: &[(usize, &PageDefinition)],
    reason: PageUnexecutedReason,
) -> Vec<UnexecutedPage> {
    pages
        .iter()
        .map(|(index, page)| UnexecutedPage {
            index: *index,
            page_id: page.id.clone(),
            reason,
        })
        .collect()
}

fn validate_batch_request(
    evaluator: &RecognitionEvaluator,
    scene: &Scene,
) -> PageDetectorResult<()> {
    let expected =
        evaluator.pack().coordinate_space.as_ref().ok_or_else(|| {
            PageDetectorError::fatal("recognition pack coordinate_space is required")
        })?;
    if scene.width() != expected.width || scene.height() != expected.height {
        return Err(PageDetectorError::fatal(format!(
            "scene dimensions {}x{} do not match pack coordinate_space {}x{}",
            scene.width(),
            scene.height(),
            expected.width,
            expected.height
        )));
    }
    Ok(())
}

fn validate_page_set(page_set: &PageSet) -> PageDetectorResult<()> {
    if !matches!(
        page_set.schema_version.as_str(),
        "0.1" | "0.3" | "0.4" | "0.5" | "0.6"
    ) {
        return Err(PageDetectorError::fatal(format!(
            "unsupported schema_version '{}', expected one of '0.1', '0.3', '0.4', '0.5', '0.6'",
            page_set.schema_version
        )));
    }

    let mut page_ids = HashSet::new();
    for (index, page) in page_set.pages.iter().enumerate() {
        if page.id.is_empty() {
            return Err(PageDetectorError::fatal(format!(
                "page[{index}] id is empty"
            )));
        }
        if !page_ids.insert(page.id.clone()) {
            return Err(PageDetectorError::fatal(format!(
                "page id '{}' is duplicated",
                page.id
            )));
        }
        validate_page_definition(page)?;
    }
    Ok(())
}

fn validate_page_definition(page: &PageDefinition) -> PageDetectorResult<()> {
    if page.required.is_empty() && page.any_of.is_empty() {
        return Err(PageDetectorError::fatal(format!(
            "page '{}' must have required targets or any_of groups",
            page.id
        )));
    }

    let mut seen = HashMap::<&str, PageTargetRole>::new();
    for (targets, role) in [
        (&page.required, PageTargetRole::Required),
        (&page.optional, PageTargetRole::Optional),
        (&page.forbidden, PageTargetRole::Forbidden),
    ] {
        for target_id in targets {
            if target_id.is_empty() {
                return Err(PageDetectorError::fatal(format!(
                    "page '{}' target id is empty",
                    page.id
                )));
            }
            match seen.insert(target_id, role) {
                None => {}
                Some(previous) if previous == role => {
                    return Err(PageDetectorError::fatal(format!(
                        "page '{}' target '{}' is duplicated",
                        page.id, target_id
                    )));
                }
                Some(previous) => {
                    return Err(PageDetectorError::fatal(format!(
                        "page '{}' target '{}' appears in both {} and {}",
                        page.id,
                        target_id,
                        role_name(previous),
                        role_name(role)
                    )));
                }
            }
        }
    }
    for (group_index, group) in page.any_of.iter().enumerate() {
        if group.is_empty() {
            return Err(PageDetectorError::fatal(format!(
                "page '{}' any_of[{group_index}] must not be empty",
                page.id
            )));
        }
        for target_id in group {
            if target_id.is_empty() {
                return Err(PageDetectorError::fatal(format!(
                    "page '{}' target id is empty",
                    page.id
                )));
            }
            match seen.insert(target_id, PageTargetRole::AnyOf) {
                None => {}
                Some(PageTargetRole::AnyOf) => {
                    return Err(PageDetectorError::fatal(format!(
                        "page '{}' target '{}' is duplicated",
                        page.id, target_id
                    )));
                }
                Some(previous) => {
                    return Err(PageDetectorError::fatal(format!(
                        "page '{}' target '{}' appears in both {} and any_of",
                        page.id,
                        target_id,
                        role_name(previous)
                    )));
                }
            }
        }
    }

    Ok(())
}

/// Where a target stands in its page definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct TargetSlot {
    role: PageTargetRole,
    group_index: Option<usize>,
    target_index: usize,
}

/// The slots of one role's targets (or of one `any_of` group), in declaration order.
fn target_slots(
    targets: &[String],
    role: PageTargetRole,
    group_index: Option<usize>,
) -> Vec<(TargetSlot, &str)> {
    targets
        .iter()
        .enumerate()
        .map(|(target_index, target_id)| {
            (
                TargetSlot {
                    role,
                    group_index,
                    target_index,
                },
                target_id.as_str(),
            )
        })
        .collect()
}

/// One page's target results by slot, and the results in evaluation order that a failed
/// evaluation reports as completed (Workflow #396 REC-6).
#[derive(Default)]
struct PageTargets {
    by_slot: HashMap<TargetSlot, PageTargetEvaluation>,
    completed: Vec<PageTargetEvaluation>,
    /// Workflow #522 S4b: the slots of the targets the scene's placed copy leaves unread, each
    /// with its refusal; they have no result.
    unplaced: HashMap<TargetSlot, RecognitionPackError>,
}

impl PageTargets {
    /// Workflow #522 S4b: whether `target_id` is a target the scene's placed copy leaves unread
    /// (`RecognitionEvaluator::unplaced_refusal`), its slot then keeping its refusal for the
    /// page's judgement ([`Self::undetermined`]); such a target is not read.
    fn unplaced(
        &mut self,
        evaluator: &RecognitionEvaluator,
        slot: TargetSlot,
        target_id: &str,
    ) -> bool {
        let Some(refused) = evaluator.unplaced_refusal(target_id) else {
            return false;
        };
        self.unplaced.insert(slot, refused.clone());
        true
    }

    /// Workflow #522 S4b: the page's error when its match depends on an unread target: the first
    /// in `required`, else in an `any_of` group (of `groups`) none of whose targets passed, else in
    /// `forbidden` once every `required` target and every group passed. `None` when the page has
    /// no unread target, or when the targets read rule it out: a `required` one that did not pass,
    /// a `forbidden` one that passed, or a group with no unread target none of whose targets
    /// passed.
    fn undetermined(
        &self,
        required: &[(TargetSlot, &str)],
        any_of: &[(TargetSlot, &str)],
        groups: usize,
        forbidden: &[(TargetSlot, &str)],
    ) -> Option<PageDetectorError> {
        if self.unplaced.is_empty() {
            return None;
        }
        let unread = |slot: &TargetSlot| self.unplaced.contains_key(slot);
        let passed = |slot: &TargetSlot| self.by_slot.get(slot).is_some_and(|result| result.passed);
        let group = move |group_index: usize| {
            any_of
                .iter()
                .filter(move |(slot, _)| slot.group_index == Some(group_index))
        };
        let failed_group = |group_index: usize| !group(group_index).any(|(slot, _)| passed(slot));
        let ruled_out = required
            .iter()
            .any(|(slot, _)| !unread(slot) && !passed(slot))
            || forbidden.iter().any(|(slot, _)| passed(slot))
            || (0..groups).any(|group_index| {
                failed_group(group_index) && !group(group_index).any(|(slot, _)| unread(slot))
            });
        if ruled_out {
            return None;
        }
        let &(slot, target_id) = required
            .iter()
            .find(|(slot, _)| unread(slot))
            .or_else(|| {
                (0..groups)
                    .filter(|&group_index| failed_group(group_index))
                    .find_map(|group_index| group(group_index).find(|(slot, _)| unread(slot)))
            })
            .or_else(|| forbidden.iter().find(|(slot, _)| unread(slot)))?;
        let cause = self.unplaced[&slot].clone();
        let mut error = pack_error(cause.clone());
        error.completed_targets = self.completed.clone();
        error.failed_target = Some(Box::new(PageTargetFailure {
            target_id: target_id.to_owned(),
            role: slot.role,
            group_index: slot.group_index,
            target_index: slot.target_index,
            cause,
        }));
        error.undetermined = true;
        Some(error)
    }

    /// Evaluates one target; whether it passed. An evaluation error is the page's error, with
    /// the targets evaluated before it.
    fn evaluate(
        &mut self,
        context: &actingcommand_recognition_pack::SceneEvaluation<'_>,
        slot: TargetSlot,
        target_id: &str,
    ) -> PageDetectorResult<bool> {
        let evaluation = match context.evaluate_target(target_id) {
            Ok(evaluation) => evaluation,
            Err(cause) => {
                let mut error = pack_error(cause.clone());
                error.completed_targets = self.completed.clone();
                error.failed_target = Some(Box::new(PageTargetFailure {
                    target_id: target_id.to_owned(),
                    role: slot.role,
                    group_index: slot.group_index,
                    target_index: slot.target_index,
                    cause,
                }));
                return Err(error);
            }
        };
        let result = PageTargetEvaluation {
            target_id: target_id.to_owned(),
            role: slot.role,
            passed: evaluation.passed,
            message: evaluation.message.clone(),
            group_index: slot.group_index,
            target_index: slot.target_index,
            evaluation,
            skipped: None,
        };
        let passed = result.passed;
        self.completed.push(result.clone());
        self.by_slot.insert(slot, result);
        Ok(passed)
    }

    /// Records a lazy target the page recognition leaves unevaluated: not passed, no evidence.
    fn skip(
        &mut self,
        evaluator: &RecognitionEvaluator,
        slot: TargetSlot,
        target_id: &str,
    ) -> PageDetectorResult<()> {
        let kind = evaluator
            .target_kind(target_id)
            .map_err(|cause| pack_error(cause).after(self.completed.iter().cloned()))?;
        self.by_slot.insert(
            slot,
            PageTargetEvaluation {
                target_id: target_id.to_owned(),
                role: slot.role,
                passed: false,
                message: "skipped: the page cannot match".to_string(),
                group_index: slot.group_index,
                target_index: slot.target_index,
                evaluation: TargetEvaluation::not_evaluated(target_id, kind),
                skipped: Some(TaskDiagnosticTargetSkip::PageUnmatched),
            },
        );
        Ok(())
    }

    /// The results of `slots`, in their order.
    fn in_order(&mut self, slots: &[(TargetSlot, &str)]) -> Vec<PageTargetEvaluation> {
        slots
            .iter()
            .filter_map(|(slot, _)| self.by_slot.remove(slot))
            .collect()
    }
}

/// One role's targets evaluated in order through `PageTargets` (the unit tests' view of one
/// page rule list).
#[cfg(test)]
fn evaluate_targets(
    context: &actingcommand_recognition_pack::SceneEvaluation<'_>,
    target_ids: &[String],
    role: PageTargetRole,
    group_index: Option<usize>,
) -> PageDetectorResult<Vec<PageTargetEvaluation>> {
    let slots = target_slots(target_ids, role, group_index);
    let mut targets = PageTargets::default();
    for &(slot, target_id) in &slots {
        targets.evaluate(context, slot, target_id)?;
    }
    Ok(targets.in_order(&slots))
}

/// Every `any_of` group evaluated in order, as `evaluate_targets`.
#[cfg(test)]
fn evaluate_any_of_groups(
    context: &actingcommand_recognition_pack::SceneEvaluation<'_>,
    groups: &[Vec<String>],
) -> PageDetectorResult<Vec<Vec<PageTargetEvaluation>>> {
    let mut results: Vec<Vec<PageTargetEvaluation>> = Vec::new();
    for (index, group) in groups.iter().enumerate() {
        let evaluated = evaluate_targets(context, group, PageTargetRole::AnyOf, Some(index))
            .map_err(|error| error.after(results.iter().flatten().cloned()))?;
        results.push(evaluated);
    }
    Ok(results)
}

fn page_target_ids(page: &PageDefinition) -> impl Iterator<Item = &str> {
    page.required
        .iter()
        .chain(page.any_of.iter().flatten())
        .chain(page.optional.iter())
        .chain(page.forbidden.iter())
        .map(String::as_str)
}

fn count_passed(results: &[PageTargetEvaluation]) -> usize {
    results.iter().filter(|result| result.passed).count()
}

fn count_passed_groups(groups: &[Vec<PageTargetEvaluation>]) -> usize {
    groups
        .iter()
        .filter(|group| group.iter().any(|result| result.passed))
        .count()
}

fn page_message(
    matched: bool,
    required_results: &[PageTargetEvaluation],
    any_of_results: &[Vec<PageTargetEvaluation>],
    forbidden_results: &[PageTargetEvaluation],
) -> String {
    if matched {
        return "page matched".to_string();
    }
    if let Some(result) = required_results.iter().find(|result| !result.passed) {
        return format!("required target failed: {}", result.target_id);
    }
    if let Some(result) = forbidden_results.iter().find(|result| result.passed) {
        return format!("forbidden target passed: {}", result.target_id);
    }
    if let Some(group) = any_of_results
        .iter()
        .find(|group| !group.iter().any(|result| result.passed))
    {
        let targets = group
            .iter()
            .map(|result| result.target_id.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return format!("any_of group failed: {targets}");
    }
    "page not matched".to_string()
}

fn role_name(role: PageTargetRole) -> &'static str {
    match role {
        PageTargetRole::Required => "required",
        PageTargetRole::AnyOf => "any_of",
        PageTargetRole::Optional => "optional",
        PageTargetRole::Forbidden => "forbidden",
    }
}

fn pack_error(err: actingcommand_recognition_pack::RecognitionPackError) -> PageDetectorError {
    PageDetectorError::fatal(err.to_string())
        .with_ppocr_diagnostics(err.ppocr_diagnostics().clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use actingcommand_recognition_pack::{
        ClickOnlyTarget, ColorTarget, FsAssetResolver, NnProviderLabel, NnProviderRequest,
        NnProviderResult, NnSelectionMode, NnTarget, OcrMatchMode, OcrProviderRequest,
        OcrProviderResult, OcrTarget, PackCoordinateSpace, PackRect, PackRegion,
        RecognitionDefaults, RecognitionPack, RecognitionTarget, TemplateTarget, VisionProvider,
        VisionProviderError, load_pack_from_json_str,
    };
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn online_page_results_preserve_native_values_groups_and_partial_uses() {
        let fixture = Fixture::new();
        let scene = scene_colors(true, true, false);
        let outcomes = fixture
            .detector
            .evaluate_all_outcomes(&fixture.evaluator, &scene)
            .unwrap();
        assert_eq!(
            outcomes
                .iter()
                .filter(|page| page.result.as_ref().unwrap().matched)
                .count(),
            2
        );
        for page in &outcomes {
            for target in &page.result.as_ref().unwrap().target_results {
                assert_eq!(
                    target.evaluation,
                    fixture
                        .evaluator
                        .evaluate_target(&scene, &target.target_id)
                        .unwrap()
                );
                assert_eq!(target.passed, target.evaluation.passed);
                assert_eq!(target.message, target.evaluation.message);
            }
        }
        let groups = vec![
            vec!["fixture/home_anchor".to_string()],
            vec!["fixture/settings_anchor".to_string()],
        ];
        let values =
            evaluate_any_of_groups(&fixture.evaluator.scene_context(&scene), &groups).unwrap();
        for (index, group) in values.iter().enumerate() {
            assert_eq!(group[0].group_index, Some(index));
            assert_eq!(group[0].target_index, 0);
            assert_eq!(group[0].role, PageTargetRole::AnyOf);
        }
        let error = evaluate_targets(
            &fixture.evaluator.scene_context(&scene),
            &["fixture/home_anchor".into(), "absent".into()],
            PageTargetRole::Required,
            None,
        )
        .unwrap_err();
        assert_eq!(error.completed_targets.len(), 1);
        assert_eq!(
            error.completed_targets[0].evaluation.color.unwrap().mean,
            [255, 0, 0]
        );
        let failed = error.failed_target.unwrap();
        assert_eq!(failed.target_id, "absent");
        assert_eq!(failed.target_index, 1);
        let unmatched = fixture
            .detector
            .evaluate_all_outcomes(&fixture.evaluator, &scene_colors(false, false, false))
            .unwrap();
        assert!(
            unmatched
                .iter()
                .all(|page| !page.result.as_ref().unwrap().matched)
        );
    }

    #[test]
    fn page_set_parses() {
        let page_set = load_page_set_from_json_str(
            r#"{
                "schema_version": "0.1",
                "pages": [
                    {
                        "id": "fixture/home_page",
                        "required": ["fixture/home_anchor"],
                        "optional": ["fixture/settings_anchor"],
                        "forbidden": ["fixture/forbidden_popup"]
                    }
                ]
            }"#,
        )
        .expect("page set");

        assert_eq!(page_set.schema_version, "0.1");
        assert_eq!(page_set.pages.len(), 1);
    }

    #[test]
    fn page_set_parse_failure_is_fatal() {
        let err = load_page_set_from_json_str("{").expect_err("invalid JSON should fail");

        assert_fatal_contains(err, "failed to parse page set JSON");
    }

    #[test]
    fn new_accepts_valid_page_set() {
        PageDetector::new(home_page_set()).expect("detector");
    }

    #[test]
    fn schema_0_3_page_set_is_supported() {
        PageDetector::new(PageSet {
            schema_version: "0.3".to_string(),
            pages: vec![home_page()],
        })
        .expect("schema 0.3 detector");
    }

    #[test]
    fn schema_0_6_page_required_ocr_and_forbidden_nn_use_unified_evaluator() {
        let pack = load_pack_from_json_str(
            r#"{
                "schema_version": "0.6",
                "coordinate_space": {"width": 2, "height": 1},
                "targets": [
                    {
                        "type": "ocr",
                        "id": "fixture/home_text",
                        "region": "full_frame",
                        "languages": ["en"],
                        "timeout_ms": 1000,
                        "match_mode": "exact",
                        "expected": ["home"],
                        "case_sensitive": false,
                        "minimum_confidence": 0.9,
                        "model_ref": "PP-OCRv6_medium",
                        "model_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                    },
                    {
                        "type": "nn",
                        "id": "fixture/popup",
                        "region": "full_frame",
                        "model_ref": "fixture-page-model",
                        "model_sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                        "candidate_labels": ["popup"],
                        "minimum_score": 0.9,
                        "selection": "label",
                        "expected_label": "popup",
                        "timeout_ms": 1000
                    }
                ]
            }"#,
        )
        .expect("vision pack");
        let evaluator = RecognitionEvaluator::with_vision_provider(
            pack,
            Arc::new(FsAssetResolver::new(PathBuf::new())),
            Arc::new(PageVisionProvider),
        )
        .expect("vision evaluator");
        let detector = PageDetector::new(PageSet {
            schema_version: "0.6".to_string(),
            pages: vec![PageDefinition {
                id: "fixture/vision_page".to_string(),
                required: vec!["fixture/home_text".to_string()],
                any_of: Vec::new(),
                optional: Vec::new(),
                forbidden: vec!["fixture/popup".to_string()],
            }],
        })
        .expect("schema 0.6 detector");
        detector.validate(&evaluator).expect("vision target kinds");

        let evaluation = detector
            .evaluate_page(
                &evaluator,
                &Scene::from_rgb8(2, 1, &[0; 6]).expect("scene"),
                "fixture/vision_page",
            )
            .expect("page evaluation");

        assert!(!evaluation.matched);
        assert_eq!(evaluation.required_passed, 1);
        assert_eq!(evaluation.forbidden_passed, 1);
        assert_eq!(
            evaluation
                .target_results
                .iter()
                .map(|result| (result.target_id.as_str(), result.role, result.passed))
                .collect::<Vec<_>>(),
            vec![
                ("fixture/home_text", PageTargetRole::Required, true),
                ("fixture/popup", PageTargetRole::Forbidden, true),
            ]
        );
        let ocr = evaluation.target_results[0]
            .evaluation
            .ocr
            .as_ref()
            .unwrap();
        assert_eq!(ocr.text, "home");
        assert_eq!(ocr.confidence, Some(0.99));
        assert!(ocr.blocks.is_empty());
        let nn = evaluation.target_results[1].evaluation.nn.as_ref().unwrap();
        assert!(serde_json::to_string(nn).unwrap().contains("popup"));
        assert!(serde_json::to_string(nn).unwrap().contains("0.99"));
    }

    #[test]
    fn template_only_page_in_mixed_vision_pack_does_not_require_provider() {
        let root = temp_fixture_dir("template-page-with-unselected-vision");
        fs::write(
            root.join("anchor.png"),
            encode_png(2, 2, |x, y| {
                [
                    (10 + x * 80) as u8,
                    (20 + y * 70) as u8,
                    (30 + (x + y) * 50) as u8,
                ]
            }),
        )
        .expect("write template");
        let pack = RecognitionPack {
            schema_version: "0.6".to_string(),
            game: None,
            server: None,
            locale: None,
            coordinate_space: Some(PackCoordinateSpace {
                width: 4,
                height: 4,
            }),
            defaults: RecognitionDefaults::default(),
            target_consensus: Default::default(),
            candidate_layouts: Vec::new(),
            targets: vec![
                RecognitionTarget::Template(TemplateTarget {
                    id: "fixture/template_anchor".to_string(),
                    template_path: "anchor.png".to_string(),
                    region: PackRegion::Rect(rect(0, 0, 2, 2)),
                    threshold: Some(0.99),
                    method: actingcommand_recognition_pack::RecognitionMethod::Ncc,
                    mask: None,
                    rect_move: None,
                    color_check: None,
                    click: None,
                    unique: None,
                    scales: None,
                    luma_floor: None,
                    display_anchor: None,
                }),
                RecognitionTarget::Ocr(OcrTarget {
                    id: "fixture/unselected_ocr".to_string(),
                    region: PackRegion::Keyword("full_frame".to_string()),
                    languages: vec!["en".to_string()],
                    timeout_ms: 1_000,
                    match_mode: OcrMatchMode::Exact,
                    expected: vec!["fixture".to_string()],
                    case_sensitive: false,
                    minimum_confidence: 0.9,
                    model_ref: "PP-OCRv6_medium".to_string(),
                    model_sha256: "a".repeat(64),
                    click: None,
                    locate: None,
                    unique: None,
                    preprocess: None,
                    display_anchor: None,
                    click_display_anchor: None,
                }),
                RecognitionTarget::Nn(NnTarget {
                    id: "fixture/unselected_nn".to_string(),
                    region: PackRegion::Keyword("full_frame".to_string()),
                    model_ref: "fixture-page-model".to_string(),
                    model_sha256: "b".repeat(64),
                    candidate_labels: vec!["fixture".to_string()],
                    minimum_score: 0.9,
                    selection: NnSelectionMode::Label,
                    expected_label: Some("fixture".to_string()),
                    timeout_ms: 1_000,
                    click: None,
                    display_anchor: None,
                    click_display_anchor: None,
                }),
            ],
        };
        let evaluator = RecognitionEvaluator::new(root.clone(), pack)
            .expect("mixed pack does not require provider at construction");
        let detector = PageDetector::new(PageSet {
            schema_version: "0.6".to_string(),
            pages: vec![
                PageDefinition {
                    id: "fixture/template_page".to_string(),
                    required: vec!["fixture/template_anchor".to_string()],
                    any_of: Vec::new(),
                    optional: Vec::new(),
                    forbidden: Vec::new(),
                },
                PageDefinition {
                    id: "fixture/ocr_page".to_string(),
                    required: vec!["fixture/unselected_ocr".to_string()],
                    any_of: Vec::new(),
                    optional: Vec::new(),
                    forbidden: Vec::new(),
                },
            ],
        })
        .expect("page detector");
        detector.validate(&evaluator).expect("page references");
        let scene = Scene::from_png(&encode_png(4, 4, |x, y| {
            if x < 2 && y < 2 {
                [
                    (10 + x * 80) as u8,
                    (20 + y * 70) as u8,
                    (30 + (x + y) * 50) as u8,
                ]
            } else {
                [1, 2, 3]
            }
        }))
        .expect("scene");

        assert!(
            detector
                .evaluate_page(&evaluator, &scene, "fixture/template_page")
                .expect("template-only page")
                .matched
        );
        let error = detector
            .evaluate_page(&evaluator, &scene, "fixture/ocr_page")
            .expect_err("selected OCR page requires provider");
        assert_fatal_contains(error, "fixture/unselected_ocr");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn contains_page_reports_known_pages() {
        let detector = PageDetector::new(home_page_set()).expect("detector");

        assert!(detector.contains_page("fixture/home_page"));
        assert!(!detector.contains_page("fixture/missing"));
    }

    #[test]
    fn unsupported_schema_is_fatal() {
        let err = PageDetector::new(PageSet {
            schema_version: "9.9".to_string(),
            pages: vec![home_page()],
        })
        .expect_err("unsupported schema");

        assert_fatal_contains(err, "unsupported schema_version");
    }

    #[test]
    fn empty_page_id_is_fatal() {
        let err = PageDetector::new(PageSet {
            pages: vec![PageDefinition {
                id: String::new(),
                required: vec!["fixture/home_anchor".to_string()],
                any_of: Vec::new(),
                optional: Vec::new(),
                forbidden: Vec::new(),
            }],
            ..base_page_set()
        })
        .expect_err("empty page id");

        assert_fatal_contains(err, "id is empty");
    }

    #[test]
    fn duplicate_page_id_is_fatal() {
        let err = PageDetector::new(PageSet {
            pages: vec![home_page(), home_page()],
            ..base_page_set()
        })
        .expect_err("duplicate page id");

        assert_fatal_contains(err, "duplicated");
    }

    #[test]
    fn required_empty_is_fatal() {
        let err = PageDetector::new(PageSet {
            pages: vec![PageDefinition {
                id: "fixture/home_page".to_string(),
                required: Vec::new(),
                any_of: Vec::new(),
                optional: Vec::new(),
                forbidden: Vec::new(),
            }],
            ..base_page_set()
        })
        .expect_err("required empty");

        assert_fatal_contains(err, "required");
    }

    #[test]
    fn any_of_group_can_satisfy_page_without_required_targets() {
        let fixture = Fixture::new();
        let detector = PageDetector::new(PageSet {
            pages: vec![PageDefinition {
                id: "fixture/menu_page".to_string(),
                required: Vec::new(),
                any_of: vec![vec![
                    "fixture/home_anchor".to_string(),
                    "fixture/settings_anchor".to_string(),
                ]],
                optional: Vec::new(),
                forbidden: vec!["fixture/forbidden_popup".to_string()],
            }],
            ..base_page_set()
        })
        .expect("detector");

        let evaluation = detector
            .evaluate_page(
                &fixture.evaluator,
                &scene_colors(false, true, false),
                "fixture/menu_page",
            )
            .expect("evaluate any_of page");

        assert!(evaluation.matched);
        assert_eq!(evaluation.required_total, 0);
        assert_eq!(evaluation.any_of_passed, 1);
        assert_eq!(evaluation.any_of_total, 1);
        assert!(evaluation.target_results.iter().any(|result| {
            result.role == PageTargetRole::AnyOf
                && result.target_id == "fixture/settings_anchor"
                && result.passed
        }));
    }

    #[test]
    fn any_of_group_failed_does_not_match() {
        let fixture = Fixture::new();
        let detector = PageDetector::new(PageSet {
            pages: vec![PageDefinition {
                id: "fixture/menu_page".to_string(),
                required: Vec::new(),
                any_of: vec![vec![
                    "fixture/home_anchor".to_string(),
                    "fixture/settings_anchor".to_string(),
                ]],
                optional: Vec::new(),
                forbidden: Vec::new(),
            }],
            ..base_page_set()
        })
        .expect("detector");

        let evaluation = detector
            .evaluate_page(
                &fixture.evaluator,
                &scene_colors(false, false, false),
                "fixture/menu_page",
            )
            .expect("evaluate any_of page");

        assert!(!evaluation.matched);
        assert_eq!(evaluation.any_of_passed, 0);
        assert_eq!(
            evaluation.message,
            "any_of group failed: fixture/home_anchor, fixture/settings_anchor"
        );
    }

    #[test]
    fn any_of_empty_group_is_fatal() {
        let err = PageDetector::new(PageSet {
            pages: vec![PageDefinition {
                id: "fixture/menu_page".to_string(),
                required: Vec::new(),
                any_of: vec![Vec::new()],
                optional: Vec::new(),
                forbidden: Vec::new(),
            }],
            ..base_page_set()
        })
        .expect_err("empty any_of group");

        assert_fatal_contains(err, "any_of[0]");
    }

    #[test]
    fn any_of_conflict_with_required_is_fatal() {
        let err = PageDetector::new(PageSet {
            pages: vec![PageDefinition {
                id: "fixture/menu_page".to_string(),
                required: vec!["fixture/home_anchor".to_string()],
                any_of: vec![vec!["fixture/home_anchor".to_string()]],
                optional: Vec::new(),
                forbidden: Vec::new(),
            }],
            ..base_page_set()
        })
        .expect_err("any_of conflict");

        assert_fatal_contains(err, "appears in both required and any_of");
    }

    #[test]
    fn duplicate_target_in_same_role_is_fatal() {
        let err = PageDetector::new(PageSet {
            pages: vec![PageDefinition {
                id: "fixture/home_page".to_string(),
                required: vec![
                    "fixture/home_anchor".to_string(),
                    "fixture/home_anchor".to_string(),
                ],
                any_of: Vec::new(),
                optional: Vec::new(),
                forbidden: Vec::new(),
            }],
            ..base_page_set()
        })
        .expect_err("duplicate target");

        assert_fatal_contains(err, "duplicated");
    }

    #[test]
    fn target_conflict_across_roles_is_fatal() {
        let err = PageDetector::new(PageSet {
            pages: vec![PageDefinition {
                id: "fixture/home_page".to_string(),
                required: vec!["fixture/home_anchor".to_string()],
                any_of: Vec::new(),
                optional: Vec::new(),
                forbidden: vec!["fixture/home_anchor".to_string()],
            }],
            ..base_page_set()
        })
        .expect_err("target conflict");

        assert_fatal_contains(err, "appears in both");
    }

    #[test]
    fn required_all_passed_matches() {
        let fixture = Fixture::new();
        let evaluation = fixture.evaluate_home_page(scene_colors(true, false, false));

        assert!(evaluation.matched);
        assert_eq!(evaluation.required_passed, 1);
        assert_eq!(evaluation.message, "page matched");
    }

    #[test]
    fn required_failed_does_not_match() {
        let fixture = Fixture::new();
        let evaluation = fixture.evaluate_home_page(scene_colors(false, false, false));

        assert!(!evaluation.matched);
        assert_eq!(evaluation.required_passed, 0);
        assert_eq!(
            evaluation.message,
            "required target failed: fixture/home_anchor"
        );
    }

    #[test]
    fn optional_failed_does_not_affect_match() {
        let fixture = Fixture::new();
        let evaluation = fixture.evaluate_home_page(scene_colors(true, false, false));

        assert!(evaluation.matched);
        assert_eq!(evaluation.optional_passed, 0);
    }

    #[test]
    fn optional_passed_is_reported() {
        let fixture = Fixture::new();
        let evaluation = fixture.evaluate_home_page(scene_colors(true, true, false));

        assert!(evaluation.matched);
        assert_eq!(evaluation.optional_passed, 1);
        assert!(evaluation.target_results.iter().any(|result| {
            result.role == PageTargetRole::Optional
                && result.target_id == "fixture/settings_anchor"
                && result.passed
        }));
    }

    #[test]
    fn forbidden_passed_does_not_match() {
        let fixture = Fixture::new();
        let evaluation = fixture.evaluate_home_page(scene_colors(true, false, true));

        assert!(!evaluation.matched);
        assert_eq!(evaluation.forbidden_passed, 1);
        assert_eq!(
            evaluation.message,
            "forbidden target passed: fixture/forbidden_popup"
        );
    }

    #[test]
    fn forbidden_failed_does_not_affect_match() {
        let fixture = Fixture::new();
        let evaluation = fixture.evaluate_home_page(scene_colors(true, true, false));

        assert!(evaluation.matched);
        assert_eq!(evaluation.forbidden_passed, 0);
    }

    #[test]
    fn missing_page_id_is_fatal() {
        let fixture = Fixture::new();
        let err = fixture
            .detector
            .evaluate_page(
                &fixture.evaluator,
                &scene_colors(true, false, false),
                "missing",
            )
            .expect_err("missing page");

        assert_fatal_contains(err, "page id not found");
    }

    #[test]
    fn missing_target_id_is_fatal() {
        let fixture = Fixture::new();
        let detector = PageDetector::new(PageSet {
            pages: vec![PageDefinition {
                id: "fixture/home_page".to_string(),
                required: vec!["fixture/missing".to_string()],
                any_of: Vec::new(),
                optional: Vec::new(),
                forbidden: Vec::new(),
            }],
            ..base_page_set()
        })
        .expect("detector");

        let err = detector
            .validate(&fixture.evaluator)
            .expect_err("missing target");

        assert_fatal_contains(err, "target id not found");
    }

    #[test]
    fn click_only_required_is_fatal() {
        assert_click_only_role_is_fatal(PageTargetRole::Required);
    }

    #[test]
    fn click_only_optional_is_fatal() {
        assert_click_only_role_is_fatal(PageTargetRole::Optional);
    }

    #[test]
    fn click_only_forbidden_is_fatal() {
        assert_click_only_role_is_fatal(PageTargetRole::Forbidden);
    }

    #[test]
    fn click_only_any_of_is_fatal() {
        assert_click_only_role_is_fatal(PageTargetRole::AnyOf);
    }

    #[test]
    fn evaluate_all_returns_all_pages() {
        let fixture = Fixture::new();
        let evaluations = fixture
            .detector
            .evaluate_all(&fixture.evaluator, &scene_colors(true, true, false))
            .expect("evaluate all");

        assert_eq!(evaluations.len(), 2);
        assert!(
            evaluations.iter().any(|evaluation| {
                evaluation.page_id == "fixture/home_page" && evaluation.matched
            })
        );
        assert!(evaluations.iter().any(|evaluation| {
            evaluation.page_id == "fixture/settings_page" && evaluation.matched
        }));
    }

    #[test]
    fn evaluate_all_timed_preserves_results_order_and_deterministic_durations() {
        let fixture = Fixture::new();
        let scene = scene_colors(true, true, false);
        let expected = fixture
            .detector
            .evaluate_all(&fixture.evaluator, &scene)
            .expect("untimed evaluation");
        let durations = [Duration::from_millis(7), Duration::from_millis(13)];

        let timed = fixture
            .detector
            .evaluate_all_timed_with(
                &fixture.evaluator,
                &scene,
                |index, _page| index,
                |index| durations[index],
            )
            .expect("timed evaluation");

        assert_eq!(
            timed
                .iter()
                .map(|evaluation| evaluation.evaluation.clone())
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(
            timed
                .iter()
                .map(|evaluation| evaluation.duration)
                .collect::<Vec<_>>(),
            durations
        );
    }

    #[test]
    fn evaluate_all_keeps_order_and_continues_after_page_error() {
        let fixture = Fixture::new();
        let detector = PageDetector::new(PageSet {
            pages: vec![
                home_page(),
                PageDefinition {
                    id: "fixture/broken_page".to_string(),
                    required: vec!["fixture/missing".to_string()],
                    any_of: Vec::new(),
                    optional: Vec::new(),
                    forbidden: Vec::new(),
                },
                settings_page(),
            ],
            ..base_page_set()
        })
        .expect("detector");

        let outcomes = detector
            .evaluate_all_outcomes(&fixture.evaluator, &scene_colors(true, true, false))
            .expect("page failures do not terminate the batch");

        assert_eq!(outcomes.len(), 3);
        assert_eq!(
            outcomes
                .iter()
                .map(|outcome| (outcome.index, outcome.page_id.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (0, "fixture/home_page"),
                (1, "fixture/broken_page"),
                (2, "fixture/settings_page"),
            ]
        );
        assert!(outcomes[0].result.as_ref().expect("home result").matched);
        assert!(outcomes[1].result.is_err());
        assert!(
            outcomes[2]
                .result
                .as_ref()
                .expect("settings result")
                .matched
        );

        let error = require_all_page_evaluations(outcomes).expect_err("partial batch");
        assert_fatal_contains(error, "1 failed page(s)");

        let compatibility_error = detector
            .evaluate_all(&fixture.evaluator, &scene_colors(true, true, false))
            .expect_err("compatibility entry point remains fail-loud");
        assert_fatal_contains(compatibility_error, "1 failed page(s)");

        let timed_error = detector
            .evaluate_all_timed(&fixture.evaluator, &scene_colors(true, true, false))
            .expect_err("timed entry point remains fail-loud");
        assert_fatal_contains(timed_error, "1 failed page(s)");
    }

    #[test]
    fn evaluate_all_reports_batch_validation_before_any_page_runs() {
        let fixture = Fixture::new();
        let error = fixture
            .detector
            .evaluate_all_outcomes(
                &fixture.evaluator,
                &scene_from_colors(12, 8, true, true, false),
            )
            .expect_err("coordinate mismatch terminates the batch");

        assert!(error.completed.is_empty());
        assert_eq!(
            error
                .unexecuted
                .iter()
                .map(|page| (page.index, page.page_id.as_str(), page.reason))
                .collect::<Vec<_>>(),
            vec![
                (
                    0,
                    "fixture/home_page",
                    PageUnexecutedReason::BatchValidationFailed,
                ),
                (
                    1,
                    "fixture/settings_page",
                    PageUnexecutedReason::BatchValidationFailed,
                ),
            ]
        );
        assert_fatal_contains(*error.cause, "coordinate_space");
    }

    #[test]
    fn evaluate_all_preserves_completed_and_unexecuted_on_mid_batch_invariant_failure() {
        let fixture = Fixture::new();
        let detector = PageDetector::new(PageSet {
            pages: vec![
                home_page(),
                settings_page(),
                PageDefinition {
                    id: "fixture/final_page".to_string(),
                    required: vec!["fixture/home_anchor".to_string()],
                    any_of: Vec::new(),
                    optional: Vec::new(),
                    forbidden: Vec::new(),
                },
            ],
            ..base_page_set()
        })
        .expect("detector");
        let scene = scene_colors(true, true, false);

        let error = detector
            .evaluate_all_outcomes_with(&fixture.evaluator, &scene, |index, page| {
                let mut evaluation =
                    detector.evaluate_page_definition(&fixture.evaluator, &scene, page)?;
                if index == 1 {
                    evaluation.page_id = "fixture/wrong_page".to_string();
                }
                Ok(evaluation)
            })
            .expect_err("invariant failure terminates the batch");

        assert_eq!(error.completed.len(), 2);
        assert_eq!(error.completed[0].index, 0);
        assert!(error.completed[0].result.is_ok());
        assert_eq!(error.completed[1].index, 1);
        assert_eq!(error.completed[1].page_id, "fixture/settings_page");
        let attempted_error = error.completed[1]
            .result
            .as_ref()
            .expect_err("attempted invariant failure is preserved");
        assert_fatal_contains(
            attempted_error.clone(),
            "expected page_id 'fixture/settings_page'",
        );
        assert_eq!(
            error
                .unexecuted
                .iter()
                .map(|page| (page.index, page.page_id.as_str(), page.reason))
                .collect::<Vec<_>>(),
            vec![(
                2,
                "fixture/final_page",
                PageUnexecutedReason::BatchTerminated,
            ),]
        );
        assert_fatal_contains(*error.cause, "invariant failed");
    }

    #[test]
    fn evaluate_page_does_not_evaluate_unrequested_page_targets() {
        let root = temp_fixture_dir("single-page-only");
        fs::write(
            root.join("too-large.png"),
            encode_png(32, 32, |_, _| [255, 255, 255]),
        )
        .expect("write template");
        let mut pack = fixture_pack();
        pack.targets
            .push(RecognitionTarget::Template(TemplateTarget {
                id: "fixture/too_large_template".to_string(),
                template_path: "too-large.png".to_string(),
                region: PackRegion::Keyword("full_frame".to_string()),
                threshold: Some(0.9),
                method: actingcommand_recognition_pack::RecognitionMethod::Ncc,
                mask: None,
                rect_move: None,
                color_check: None,
                click: None,
                unique: None,
                scales: None,
                luma_floor: None,
                display_anchor: None,
            }));
        let evaluator = RecognitionEvaluator::new(root.clone(), pack).expect("evaluator");
        let detector = PageDetector::new(PageSet {
            pages: vec![
                home_page(),
                PageDefinition {
                    id: "fixture/unrequested_page".to_string(),
                    required: vec!["fixture/too_large_template".to_string()],
                    any_of: Vec::new(),
                    optional: Vec::new(),
                    forbidden: Vec::new(),
                },
            ],
            ..base_page_set()
        })
        .expect("detector");

        let evaluation = detector
            .evaluate_page(
                &evaluator,
                &scene_colors(true, false, false),
                "fixture/home_page",
            )
            .expect("evaluate requested page only");

        assert!(evaluation.matched);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn coordinate_mismatch_is_fatal() {
        let fixture = Fixture::new();
        let err = fixture
            .detector
            .evaluate_page(
                &fixture.evaluator,
                &scene_from_colors(12, 8, true, false, false),
                "fixture/home_page",
            )
            .expect_err("coordinate mismatch");

        assert_fatal_contains(err, "coordinate_space");
    }

    fn assert_click_only_role_is_fatal(role: PageTargetRole) {
        let fixture = Fixture::new();
        let mut page = PageDefinition {
            id: "fixture/click_page".to_string(),
            required: vec!["fixture/home_anchor".to_string()],
            any_of: Vec::new(),
            optional: Vec::new(),
            forbidden: Vec::new(),
        };

        match role {
            PageTargetRole::Required => page.required = vec!["fixture/click_only".to_string()],
            PageTargetRole::AnyOf => page.any_of = vec![vec!["fixture/click_only".to_string()]],
            PageTargetRole::Optional => page.optional = vec!["fixture/click_only".to_string()],
            PageTargetRole::Forbidden => page.forbidden = vec!["fixture/click_only".to_string()],
        }

        let detector = PageDetector::new(PageSet {
            pages: vec![page],
            ..base_page_set()
        })
        .expect("detector");

        let err = detector
            .validate(&fixture.evaluator)
            .expect_err("click-only evidence");

        assert_fatal_contains(err, "click-only target");
    }

    struct Fixture {
        root: PathBuf,
        evaluator: RecognitionEvaluator,
        detector: PageDetector,
    }

    impl Fixture {
        fn new() -> Self {
            let root = temp_fixture_dir("page-detector");
            let evaluator = RecognitionEvaluator::new(root.clone(), fixture_pack()).expect("eval");
            let detector = PageDetector::new(PageSet {
                pages: vec![home_page(), settings_page()],
                ..base_page_set()
            })
            .expect("detector");

            Self {
                root,
                evaluator,
                detector,
            }
        }

        fn evaluate_home_page(&self, scene: Scene) -> PageEvaluation {
            self.detector
                .evaluate_page(&self.evaluator, &scene, "fixture/home_page")
                .expect("evaluate page")
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn base_page_set() -> PageSet {
        PageSet {
            schema_version: "0.1".to_string(),
            pages: Vec::new(),
        }
    }

    fn home_page_set() -> PageSet {
        PageSet {
            pages: vec![home_page()],
            ..base_page_set()
        }
    }

    fn home_page() -> PageDefinition {
        PageDefinition {
            id: "fixture/home_page".to_string(),
            required: vec!["fixture/home_anchor".to_string()],
            any_of: Vec::new(),
            optional: vec!["fixture/settings_anchor".to_string()],
            forbidden: vec!["fixture/forbidden_popup".to_string()],
        }
    }

    fn settings_page() -> PageDefinition {
        PageDefinition {
            id: "fixture/settings_page".to_string(),
            required: vec!["fixture/settings_anchor".to_string()],
            any_of: Vec::new(),
            optional: Vec::new(),
            forbidden: vec!["fixture/forbidden_popup".to_string()],
        }
    }

    fn fixture_pack() -> RecognitionPack {
        RecognitionPack {
            schema_version: "0.1".to_string(),
            game: Some("fixture".to_string()),
            server: Some("test".to_string()),
            locale: None,
            coordinate_space: Some(PackCoordinateSpace {
                width: 16,
                height: 16,
            }),
            defaults: RecognitionDefaults::default(),
            target_consensus: Default::default(),
            candidate_layouts: Vec::new(),
            targets: vec![
                RecognitionTarget::Color(ColorTarget {
                    id: "fixture/home_anchor".to_string(),
                    region: rect(0, 0, 4, 4),
                    expected: [255, 0, 0],
                    click: None,
                    max_distance: None,
                    alternatives: None,
                    display_anchor: None,
                    click_display_anchor: None,
                }),
                RecognitionTarget::Color(ColorTarget {
                    id: "fixture/settings_anchor".to_string(),
                    region: rect(4, 0, 4, 4),
                    expected: [0, 255, 0],
                    click: None,
                    max_distance: None,
                    alternatives: None,
                    display_anchor: None,
                    click_display_anchor: None,
                }),
                RecognitionTarget::Color(ColorTarget {
                    id: "fixture/forbidden_popup".to_string(),
                    region: rect(0, 4, 4, 4),
                    expected: [0, 0, 255],
                    click: None,
                    max_distance: None,
                    alternatives: None,
                    display_anchor: None,
                    click_display_anchor: None,
                }),
                RecognitionTarget::ClickOnly(ClickOnlyTarget {
                    id: "fixture/click_only".to_string(),
                    click: rect(1, 2, 3, 4),
                }),
            ],
        }
    }

    #[derive(Debug)]
    struct PageVisionProvider;

    impl VisionProvider for PageVisionProvider {
        fn require_ocr_model(
            &self,
            _model_ref: &str,
            _model_sha256: &str,
        ) -> Result<(), VisionProviderError> {
            Ok(())
        }

        fn require_nn_model(
            &self,
            _model_ref: &str,
            _model_sha256: &str,
        ) -> Result<(), VisionProviderError> {
            Ok(())
        }

        fn read_text(
            &self,
            _request: OcrProviderRequest<'_>,
        ) -> Result<OcrProviderResult, VisionProviderError> {
            Ok(OcrProviderResult {
                ppocr_diagnostics: Vec::new(),
                text: "home".to_string(),
                blocks: Vec::new(),
                confidence: Some(0.99),
                detection: None,
            })
        }

        fn classify(
            &self,
            _request: NnProviderRequest<'_>,
        ) -> Result<NnProviderResult, VisionProviderError> {
            Ok(NnProviderResult {
                labels: vec![NnProviderLabel {
                    label: "popup".to_string(),
                    score: 0.99,
                }],
            })
        }
    }

    fn rect(x: i32, y: i32, width: i32, height: i32) -> PackRect {
        PackRect {
            x,
            y,
            width,
            height,
        }
    }

    fn scene_colors(home: bool, settings: bool, forbidden: bool) -> Scene {
        scene_from_colors(16, 16, home, settings, forbidden)
    }

    fn scene_from_colors(
        width: u32,
        height: u32,
        home: bool,
        settings: bool,
        forbidden: bool,
    ) -> Scene {
        let png = encode_png(width, height, |x, y| {
            if home && x < 4 && y < 4 {
                [255, 0, 0]
            } else if settings && (4..8).contains(&x) && y < 4 {
                [0, 255, 0]
            } else if forbidden && x < 4 && (4..8).contains(&y) {
                [0, 0, 255]
            } else {
                [0, 0, 0]
            }
        });
        Scene::from_png(&png).expect("scene")
    }

    fn temp_fixture_dir(label: &str) -> PathBuf {
        let index = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "actingcommand-page-detector-{label}-{}-{index}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("fixture root");
        root
    }

    fn assert_fatal_contains(err: PageDetectorError, expected: &str) {
        assert_eq!(err.severity(), PageDetectorErrorSeverity::Fatal);
        assert!(
            err.message().contains(expected),
            "message was: {}",
            err.message()
        );
    }

    fn encode_png(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
        let mut scanlines = Vec::with_capacity(((width * 3 + 1) * height) as usize);
        for y in 0..height {
            scanlines.push(0);
            for x in 0..width {
                scanlines.extend_from_slice(&pixel(x, y));
            }
        }

        let len = u16::try_from(scanlines.len()).expect("test PNG fits one deflate block");
        let mut zlib = vec![0x78, 0x01, 0x01];
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(&scanlines);
        zlib.extend_from_slice(&adler32(&scanlines).to_be_bytes());

        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        append_chunk(&mut png, b"IHDR", &ihdr);
        append_chunk(&mut png, b"IDAT", &zlib);
        append_chunk(&mut png, b"IEND", &[]);
        png
    }

    fn append_chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        png.extend_from_slice(&(data.len() as u32).to_be_bytes());
        png.extend_from_slice(kind);
        png.extend_from_slice(data);
        let mut crc_data = Vec::with_capacity(kind.len() + data.len());
        crc_data.extend_from_slice(kind);
        crc_data.extend_from_slice(data);
        png.extend_from_slice(&crc32(&crc_data).to_be_bytes());
    }

    fn adler32(data: &[u8]) -> u32 {
        const MOD: u32 = 65_521;
        let mut a = 1_u32;
        let mut b = 0_u32;
        for byte in data {
            a = (a + u32::from(*byte)) % MOD;
            b = (b + a) % MOD;
        }
        (b << 16) | a
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffff_u32;
        for byte in data {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                let mask = 0_u32.wrapping_sub(crc & 1);
                crc = (crc >> 1) ^ (0xedb8_8320 & mask);
            }
        }
        !crc
    }
}

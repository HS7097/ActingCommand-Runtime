// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #411 B15 R1 (contracts/remedies.md section 2, model-b15 section 4): a package's
//! declared remedies (`remedy` on a mapping of `scheduling_outcome`) and the capabilities it
//! `provides` (`control.json`), with their parameters. Kernel admission refuses a `provides` that
//! breaks its rules (`contained_task_control_invalid` with `reason=provides_invalid` or
//! `reason=provides_parameters_invalid`) and a package that provides a capability one of its own
//! remedies names (`reason=provides_own_remedy`). The names are opaque: they are compared for
//! equality only. The host reads the declarations without preparing the package
//! ([`PreparedContainedTask::read_remedy_declarations`]); a prepared package answers the default
//! of every parameter it declares ([`PreparedContainedTask::declared_parameter_defaults`]).
//! Workflow #463 V1 (contracts/package-variables.md): kernel admission also reads a control
//! declaration's `variables` beside `provides` ([`parse_control_variables`]), and the metadata
//! reader answers them. Workflow #463 V2 (register §1.382): a run reads every variable its
//! package declares as `session.dispatch.parameter.<name>` with its kind's type: a policy run the
//! value its dispatch carries (`variable_values`), any other run the declared default
//! ([`PreparedContainedTask::default_run_values`]), the Lab's scan replay a given value
//! ([`PreparedContainedTask::given_variable_values`]). Workflow #455 TK-1 (register §1.532): a
//! variable only a rule gives has no default, so a run reads it only when it is handed a value,
//! and a run that holds none for it is refused before any input
//! ([`PreparedContainedTask::refuse_missing_variable`], `contained_task_variable_value_missing`).

use super::*;
use actingcommand_contract::{
    DeclaredCapabilities, PackageVariable, ProvidedCapability, ProvidesProblem, RemedyDeclaration,
    ResourceAdjustmentDirection, SchedulingEffectCondition, parse_package_variables,
    validate_provides,
};
// Workflow #411 B15 R5: a run's read-only parameters.
use actingcommand_contract::{FactContent, FactRecord, FactScope, FactValue, InstanceFactSnapshot};
use sha2::{Digest, Sha256};

/// Workflow #411 B15 R5 (contracts/remedies.md section 4; contracts/instance-fact-store.md, "Run
/// parameters"): the key prefix reserved for a run's read-only parameters, shared with Workflow
/// #411 B8. Nothing may publish a key under it; its records exist only as an overlay of the
/// instance fact snapshots of one run.
pub const RUN_PARAMETERS_KEY_PREFIX: &str = "session.dispatch.";
/// The key of one parameter's record is this prefix followed by the parameter's name.
const RUN_PARAMETER_KEY_PREFIX: &str = "session.dispatch.parameter.";
/// Workflow #411 B8 (contracts/remedies.md section 4): the key of one schedule value's record is
/// this prefix followed by the value's key in `policy_dispatch_parameters`.
const DISPATCH_SCHEDULE_KEY_PREFIX: &str = "session.dispatch.schedule.";
/// `source_detector`, `source_snapshot_id` and `schema_version` of an overlay record.
const RUN_PARAMETER_DETECTOR: &str = "runtime.run-parameters";
const RUN_PARAMETER_SNAPSHOT: &str = "run-parameters";
const RUN_PARAMETER_SCHEMA: &str = "fact.v1";

/// Workflow #411 B15 R5: the read-only parameters one run of a package reads as
/// `session.dispatch.parameter.<name>` = `<value>`. A policy run reads the values its dispatch
/// carries (`policy_dispatch_parameters`), observed at the dispatch's admission; a run without a
/// dispatch reads every parameter the package declares with its declared default, observed when
/// the snapshot is taken. Nothing is stored: [`Self::overlay`] adds them to one snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunParameters {
    package_id: String,
    values: Vec<(String, String)>,
    admitted_at_unix_ms: Option<u64>,
    /// Workflow #411 B8: the schedule values a policy dispatch carries, `(key, value)` each, with
    /// the dispatch's admission instant; `None` for a run without them.
    schedule: Option<(Vec<(String, FactValue)>, u64)>,
    /// Workflow #463 V2: each variable the package declares, `(name, value)` with its kind's
    /// type, in declaration order; empty for a package that declares none.
    variables: Vec<(String, FactValue)>,
}

impl RunParameters {
    /// Adds one record per parameter to `snapshot`, after the records it holds: the key
    /// `session.dispatch.parameter.<name>`, the value as a string, the snapshot's instance as its
    /// scope, confidence 1000, no expiry, observed at the dispatch's admission or, for a run
    /// without a dispatch, at `now_unix_ms`. Then, Workflow #463 V2, one record per variable of
    /// the package under the same prefix, with its kind's type (a string, a boolean, an integer or
    /// a record list of rows `{key, rank}`), the same scope, confidence, expiry and instant.
    /// Then, Workflow #411 B8, one record per schedule value of the dispatch: the key
    /// `session.dispatch.schedule.<key>`, the value typed, the same scope, confidence and expiry,
    /// observed at the dispatch's admission. The snapshot keeps its identity, the stored
    /// projection's; a select step's `input_sha256` covers the records added.
    pub fn overlay(&self, snapshot: &mut InstanceFactSnapshot, now_unix_ms: u64) {
        let schedule = self
            .schedule
            .iter()
            .flat_map(|(values, admitted_at_unix_ms)| {
                values.iter().map(move |(key, value)| {
                    (
                        format!("{DISPATCH_SCHEDULE_KEY_PREFIX}{key}"),
                        value.clone(),
                        *admitted_at_unix_ms,
                    )
                })
            });
        let parameters = self.values.iter().map(|(name, value)| {
            (
                format!("{RUN_PARAMETER_KEY_PREFIX}{name}"),
                FactValue::String(value.clone()),
                self.admitted_at_unix_ms.unwrap_or(now_unix_ms),
            )
        });
        let variables = self.variables.iter().map(|(name, value)| {
            (
                format!("{RUN_PARAMETER_KEY_PREFIX}{name}"),
                value.clone(),
                self.admitted_at_unix_ms.unwrap_or(now_unix_ms),
            )
        });
        let records = parameters
            .chain(variables)
            .chain(schedule)
            .collect::<Vec<_>>();
        if records.is_empty() {
            return;
        }
        let bundle_hash = format!(
            "{:x}",
            Sha256::digest(format!("package:{}", self.package_id).as_bytes())
        );
        let scope = FactScope::Instance {
            instance_id: snapshot.context.instance_id.clone(),
        };
        for (key, value, observed_at_unix_ms) in records {
            snapshot.records.push(FactRecord {
                scope: scope.clone(),
                key,
                content: FactContent::Inline { value },
                observed_at_unix_ms,
                expires_at_unix_ms: None,
                ttl_policy: None,
                confidence_milli: 1_000,
                source_detector: RUN_PARAMETER_DETECTOR.to_owned(),
                source_snapshot_id: RUN_PARAMETER_SNAPSHOT.to_owned(),
                schema_version: RUN_PARAMETER_SCHEMA.to_owned(),
                resource_bundle_hash: bundle_hash.clone(),
                invalidate_on: Vec::new(),
            });
        }
    }

    /// Workflow #411 B8 (contracts/remedies.md section 4): these parameters with the schedule
    /// values a policy dispatch carries, `(key, value)` each, observed at the dispatch's
    /// admission `admitted_at_unix_ms`; with none, the parameters are unchanged.
    #[must_use]
    pub fn with_dispatch_schedule(
        mut self,
        values: Vec<(String, FactValue)>,
        admitted_at_unix_ms: u64,
    ) -> Self {
        if !values.is_empty() {
            self.schedule = Some((values, admitted_at_unix_ms));
        }
        self
    }

    /// Workflow #463 V2 (contracts/package-variables.md, "The run"): these parameters with the
    /// package's variables, `(name, value)` each with its kind's type
    /// ([`PreparedContainedTask::default_variable_values`],
    /// [`PreparedContainedTask::dispatched_variable_values`],
    /// [`PreparedContainedTask::given_variable_values`]), overlaid at the parameters' instant.
    #[must_use]
    pub fn with_variables(mut self, variables: Vec<(String, FactValue)>) -> Self {
        self.variables = variables;
        self
    }

    /// Workflow #501 S4 (`contracts/linear-steps.md`, "External steps"): the value these
    /// parameters hold of the variable `name`, of its kind's type, which an external step's
    /// `{var:<name>}` argument is filled with; `None` when they hold none of it.
    pub fn variable(&self, name: &str) -> Option<&FactValue> {
        self.variables
            .iter()
            .find(|(variable, _)| variable == name)
            .map(|(_, value)| value)
    }
}

/// A package's remedy declarations, read from its declarations without preparing it as a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemedyDeclarations {
    pub package_id: String,
    /// Each remedy with the outcome key of its mapping, in mapping order.
    pub remedies: Vec<(String, RemedyDeclaration)>,
    /// The capabilities the package provides, in declaration order.
    pub provides: Vec<ProvidedCapability>,
    /// UPD-1 (design-upd1 §4.2): whether its control declaration declares `store_update`; the
    /// host's scheduling gate lets such a package's task run on an instance that waits for its
    /// client update.
    pub store_update: bool,
    /// Workflow #463 V1 (contracts/package-variables.md): the variables its control declaration
    /// declares beside `provides`, in declaration order; empty when it declares none. The root
    /// check of `standard-pack check` reads them; nothing resolves a value yet.
    pub variables: Vec<PackageVariable>,
    /// Workflow #463 V1: the fact keys its designated effects read their caps from
    /// (`scheduling_outcome.designated_effects[].max_repeats.fact_key`), in declaration order,
    /// which the root check holds a variable read as a cap to. Workflow #477 LR-1: then the keys
    /// its press steps read their counts from (`operations[].presses.fact_key`), in operation
    /// order, which a count reads as a cap is read.
    pub cap_fact_keys: Vec<String>,
    /// #503 SPC-1 (register §1.567): the outcome keys its `scheduling_outcome` mappings declare,
    /// in mapping order (`SchedulingOutcomeDeclaration::outcome_keys`); empty without the member.
    /// `standard-pack check` and the scheduler workbench hold the keys a rule names to them.
    pub outcome_keys: Vec<String>,
    /// Workflow #482 K1-C (`contracts/standard-pack-schedule.md`, "Outcome keys a rule names"): the
    /// keys among them of a mapping that declares `"uncertain": true`, in mapping order; empty
    /// without one. `standard-pack check` refuses a rule whose `feedback_stop` names one.
    pub uncertain_outcome_keys: Vec<String>,
    /// STOP-LINT (`contracts/standard-pack-schedule.md`, "A rule that runs again after nothing
    /// was done"): the keys among them of a normal end on which a run did nothing, in mapping
    /// order (of a `linear_steps` package by its pages); empty without the member. `standard-pack
    /// check`, `package bundle --schedule` and the scheduler workbench warn of a rule bounded by
    /// nothing of its own that does not stop on one.
    pub no_effect_end_keys: Vec<String>,
    /// Workflow #506 S4 (register §1.572): the id of the first operation of its entry task whose
    /// press step presses the dialog's maximum (`"presses": {"maximum": true}`); `None` without
    /// one. `standard-pack check` and the scheduler workbench warn of a rule of such a package
    /// that does not opt in to its dispatch's values, whose every scheduled run is refused.
    pub maximum_press: Option<String>,
    /// Workflow #482 P (`contracts/standard-pack-schedule.md`, "Classification"): the package its
    /// control declaration names in `prerequisite_package_id`, `None` when it names none. The
    /// standard-pack composer's classification reads it ([`DeclaredCapabilities::prerequisite`]).
    pub prerequisite_package_id: Option<String>,
    /// Workflow #522 BOOK-B4b, the chain's head (`contracts/resource-readings.md`, "Bookings", *In a
    /// chain*): the fact keys its entry task books (`resource_bookings[].fact_key`), each with the way
    /// it books it (`direction`), each pair once, in declaration order; empty for a package that books
    /// nothing. The host reads them of the steps after a chain's head at the end of the head's run.
    pub booked_fact_keys: Vec<(String, ResourceAdjustmentDirection)>,
    /// External runners R3 (`contracts/scheduling-blackout.md`, "Order of the deferrals", position
    /// 5b): the kinds of external runner its external steps name (`operations[].external.runner`),
    /// each once, in operation order, as [`PreparedContainedTask::external_steps`] gives them of a
    /// prepared package; empty for a package without an external step. The host dispatches no task
    /// of the package on an application none of whose runners is of such a kind.
    pub external_runners: Vec<String>,
}

impl RemedyDeclarations {
    /// Workflow #455 G-R2s fix round 3 (contracts/standard-pack-schedule.md, "The irreversible
    /// mark"): what the rule of irreversibility judges of this package ([`DeclaredCapabilities`]):
    /// each capability it provides, `true` when an entry marks it `irreversible`, and every
    /// capability a remedy of its mappings lists, the default or not. The one reading the
    /// Runtime's workbench, check-config and the resource tools give the rule. Workflow #500 SV-2
    /// (register §1.511): with the variables it declares, which the standard-pack composer holds a
    /// rule's values to. Workflow #482 P: and the package it names as its prerequisite, which the
    /// composer's classification reads.
    pub fn declared_capabilities(&self) -> DeclaredCapabilities {
        let mut provides = BTreeMap::new();
        for provided in &self.provides {
            *provides
                .entry(provided.capability().to_owned())
                .or_insert(false) |= provided.irreversible();
        }
        DeclaredCapabilities {
            provides,
            remedies: self
                .remedies
                .iter()
                .flat_map(|(_, remedy)| remedy.capabilities())
                .cloned()
                .collect(),
            variables: Some(self.variables.clone()),
            prerequisite: self.prerequisite_package_id.clone(),
        }
    }
}

/// Workflow #463 V2 (contracts/package-variables.md, "The run"): the value of `variable` a policy
/// run reads from its dispatch's `dispatched` values: the dispatched value when the package's own
/// declaration lets it through ([`PackageVariable::judge`], as the run reads it), `None` when the
/// dispatch names none for it or the declaration no longer takes it. Workflow #463 CH-1: the one
/// rule of both [`PreparedContainedTask::dispatched_variable_values`] and
/// [`PreparedContainedTask::dispatched_variables_read`].
fn dispatched_value(
    variable: &PackageVariable,
    dispatched: &[(String, serde_json::Value)],
) -> Option<serde_json::Value> {
    dispatched
        .iter()
        .find(|(name, _)| *name == variable.name)
        .and_then(|(_, value)| variable.judge(value).ok())
}

/// Workflow #477 LR-1 (`contracts/linear-steps.md`, "Pressing on one page"): the fact keys the
/// press steps of the task document `task` read their counts from (`operations[].presses`, the
/// kernel's own reader of the member, [`super::linear::TaskPresses`]), in operation order. A member
/// that does not read refuses the package, as the task's own reader refuses it at admission
/// (`contained_task_program_invalid`). Workflow #506 S4: with the id of the first operation whose
/// press step presses the dialog's maximum (`TaskPresses::asks_maximum`), `None` without one.
fn press_fact_keys(
    task: &serde_json::Value,
) -> Result<(Vec<String>, Option<String>), ContainedTaskError> {
    let mut keys = Vec::new();
    let mut maximum = None;
    let operations = task
        .get("operations")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten();
    for (operation, declared) in operations.filter_map(|operation| {
        operation
            .get(super::linear::PRESSES_MEMBER)
            .filter(|value| !value.is_null())
            .map(|declared| (operation, declared))
    }) {
        let presses: super::linear::TaskPresses = serde_json::from_value(declared.clone())
            .map_err(|_| {
                ContainedTaskError::new(ExecutionKernelCode::ContainedTaskProgramInvalid.code())
            })?;
        keys.extend(presses.fact_key().map(str::to_owned));
        if maximum.is_none() && presses.asks_maximum() {
            maximum = operation
                .get("id")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned);
        }
    }
    Ok((keys, maximum))
}

/// Workflow #522 BOOK-B4b, the chain's head: the fact keys the task document `task` books, each with the
/// way it books it, each pair once, in declaration order. A member that does not read refuses the
/// package, as the task's own reader refuses it at admission (`contained_task_program_invalid`).
fn booked_fact_keys(
    task: &serde_json::Value,
) -> Result<Vec<(String, ResourceAdjustmentDirection)>, ContainedTaskError> {
    let Some(declared) = task
        .get("resource_bookings")
        .filter(|value| !value.is_null())
    else {
        return Ok(Vec::new());
    };
    let bookings: Vec<actingcommand_contract::ResourceBookingDeclaration> =
        serde_json::from_value(declared.clone()).map_err(|_| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskProgramInvalid.code())
        })?;
    let mut keys = Vec::new();
    for booking in bookings {
        let booked = (booking.fact_key, booking.direction);
        if !keys.contains(&booked) {
            keys.push(booked);
        }
    }
    Ok(keys)
}

/// External runners R3: the kinds of external runner the task document `task` of a package of
/// `control` names in its external steps, read with the kernel's own type of the member
/// ([`super::external_step::TaskExternalEffect`]), each once, in operation order; none for a package
/// that is no `linear_steps` package, which admits no such step. A member that does not read refuses
/// the package, as the task's own reader refuses it at admission (`contained_task_program_invalid`);
/// a kind outside an identifier's form is left out, since admission refuses such a package over it.
fn external_runner_kinds(
    control: &TaskControl,
    task: &serde_json::Value,
) -> Result<Vec<String>, ContainedTaskError> {
    let mut kinds = Vec::<String>::new();
    if control.execution_mode != super::linear::LINEAR_STEPS {
        return Ok(kinds);
    }
    let operations = task
        .get("operations")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten();
    for declared in operations
        .filter_map(|operation| operation.get(super::external_step::EXTERNAL_MEMBER))
        .filter(|declared| !declared.is_null())
    {
        let external: super::external_step::TaskExternalEffect =
            serde_json::from_value(declared.clone()).map_err(|_| {
                ContainedTaskError::new(ExecutionKernelCode::ContainedTaskProgramInvalid.code())
            })?;
        let kind = external.runner();
        if super::external_step::runner_valid(kind) && !kinds.iter().any(|known| known == kind) {
            kinds.push(kind.to_owned());
        }
    }
    Ok(kinds)
}

/// STOP-LINT (`contracts/standard-pack-schedule.md`, "A rule that runs again after nothing was
/// done"): the keys of `declaration`'s mappings, of the entry task document `task` of a package of
/// `control`, of a normal end (`SchedulingOutcomeMapping::normal_end`, the one reading
/// `standard-pack adopt` derives a stop from) on which a run did nothing, in mapping order:
/// - of a page-graph package, each mapping of the effect `no_designated_effect`;
/// - of a `linear_steps` package, which declares no designated effect and so maps every end
///   `no_designated_effect`, by its pages instead: each mapping none of whose terminal pages is
///   the task's one `target_page` (an ending page, or the page of a select step's `on_empty`),
///   pages compared by their canonical anchors as admission compares them; none of a linear task
///   whose `target_page` is not one page, which admission refuses.
fn no_effect_end_keys(
    control: &TaskControl,
    task: &serde_json::Value,
    declaration: &SchedulingOutcomeDeclaration,
) -> Vec<String> {
    let game = control.game.as_str();
    let linear = control.execution_mode == super::linear::LINEAR_STEPS;
    let target = match task.get("target_page") {
        Some(serde_json::Value::String(page)) => Some(page.as_str()),
        Some(serde_json::Value::Array(pages)) => match pages.as_slice() {
            [serde_json::Value::String(page)] => Some(page.as_str()),
            _ => None,
        },
        _ => None,
    }
    .map(|page| crate::canonical_page_anchor(game, page));
    declaration
        .mappings()
        .iter()
        .filter(|mapping| mapping.normal_end())
        .filter(|mapping| match (linear, &target) {
            (false, _) => mapping.effect() == SchedulingEffectCondition::NoDesignatedEffect,
            (true, None) => false,
            (true, Some(target)) => !mapping
                .terminal_pages()
                .iter()
                .any(|page| crate::canonical_page_anchor(game, page) == *target),
        })
        .map(|mapping| mapping.outcome_key().to_owned())
        .collect()
}

impl PreparedContainedTask {
    /// The [`RemedyDeclarations`] of the package `locator` names, admitted by its path through
    /// the metadata-only containment as [`Self::read_reading_marks`] admits it, but without
    /// preparing the task: its control declaration and its `scheduling_outcome` are read and
    /// checked, and a package that provides a capability its own remedies name is refused.
    pub fn read_remedy_declarations(
        instance_label: &str,
        locator: &std::path::Path,
        deadline: Instant,
    ) -> Result<RemedyDeclarations, ContainedTaskError> {
        let bundle =
            ExternallyVerifiedBundle::load_metadata_path(instance_label, locator, deadline)
                .map_err(contained_task_admission_error)?;
        let bundle = bundle.loaded_bundle();
        let control = bundle.control().cloned().ok_or_else(|| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskControlMissing.code())
        })?;
        let control = parse_task_control_declaration(control)?;
        let scheduling = match bundle.operation().get("scheduling_outcome") {
            None | Some(serde_json::Value::Null) => None,
            Some(value) => {
                let invalid = || {
                    ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOutcomeDeclarationInvalid.code(),
                    )
                };
                let declaration: SchedulingOutcomeDeclaration =
                    serde_json::from_value(value.clone()).map_err(|_| invalid())?;
                declaration.validate().map_err(|_| invalid())?;
                Some(declaration)
            }
        };
        validate_own_remedies(&control, scheduling.as_ref())?;
        let mut cap_fact_keys = scheduling
            .iter()
            .filter_map(SchedulingOutcomeDeclaration::designated_effects)
            .flatten()
            .filter_map(|effect| effect.cap_fact_key())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        // Workflow #477 LR-1: a press count read from a dispatch parameter is read as a cap is.
        // Workflow #506 S4: and the step that presses the dialog's maximum, if any.
        let (press_keys, maximum_press) = press_fact_keys(bundle.operation())?;
        cap_fact_keys.extend(press_keys);
        // #503 SPC-1: the keys a catalogue may name of the outcome of the package's runs.
        let outcome_keys = scheduling
            .iter()
            .flat_map(|declaration| declaration.outcome_keys())
            .map(str::to_owned)
            .collect();
        // Workflow #482 K1-C: and those of an uncertain end, which no rule may stop on.
        let uncertain_outcome_keys = scheduling
            .iter()
            .flat_map(SchedulingOutcomeDeclaration::mappings)
            .filter(|mapping| mapping.uncertain())
            .map(|mapping| mapping.outcome_key().to_owned())
            .collect();
        // STOP-LINT: and those of a normal end on which a run did nothing.
        let no_effect_end_keys = scheduling
            .iter()
            .flat_map(|declaration| no_effect_end_keys(&control, bundle.operation(), declaration))
            .collect();
        // Workflow #522 BOOK-B4b, the chain's head: and the keys it books, each way it books them.
        let booked_fact_keys = booked_fact_keys(bundle.operation())?;
        // External runners R3: and the kinds of external runner its steps need.
        let external_runners = external_runner_kinds(&control, bundle.operation())?;
        Ok(RemedyDeclarations {
            store_update: control.store_update.is_some(),
            package_id: control.package_id,
            remedies: scheduling
                .iter()
                .flat_map(SchedulingOutcomeDeclaration::mappings)
                .filter_map(|mapping| {
                    mapping
                        .remedy()
                        .map(|remedy| (mapping.outcome_key().to_owned(), remedy.clone()))
                })
                .collect(),
            provides: control.provides,
            variables: control.variables,
            cap_fact_keys,
            outcome_keys,
            uncertain_outcome_keys,
            no_effect_end_keys,
            maximum_press,
            prerequisite_package_id: control.prerequisite_package_id,
            booked_fact_keys,
            external_runners,
        })
    }

    /// Every parameter the package's `provides` declares, by name, with its declared default, in
    /// declaration order; empty when it declares none. The values a run without a dispatch
    /// receives (contracts/remedies.md section 4).
    pub fn declared_parameter_defaults(&self) -> Vec<(String, String)> {
        self.control
            .provides
            .iter()
            .flat_map(ProvidedCapability::parameters)
            .map(|parameter| {
                (
                    parameter.name().to_owned(),
                    parameter.default_option().to_owned(),
                )
            })
            .collect()
    }

    /// Workflow #411 B15 R5: the parameters of `provides` a run of this package without a
    /// dispatch reads: every parameter it declares, with its declared default
    /// (contracts/remedies.md section 4). Workflow #463 V2: the parameters only; a run reads them
    /// with the package's variables, [`Self::default_run_values`].
    pub fn default_run_parameters(&self) -> RunParameters {
        RunParameters {
            package_id: self.control.package_id.clone(),
            values: self.declared_parameter_defaults(),
            admitted_at_unix_ms: None,
            schedule: None,
            variables: Vec::new(),
        }
    }

    /// Workflow #463 V2 (contracts/package-variables.md, "The run"): what a run of this package
    /// without a dispatch (a direct run, a run the host starts itself, a Lab run, an offline
    /// replay) reads: every parameter it declares with its declared default
    /// ([`Self::default_run_parameters`]) and every variable it declares with its declared
    /// default ([`Self::default_variable_values`]). A package that declares no variable reads
    /// exactly its parameters.
    pub fn default_run_values(&self) -> RunParameters {
        self.default_run_parameters()
            .with_variables(self.default_variable_values())
    }

    /// Workflow #463 S3-8: the variables the package declares, in declaration order; empty when it
    /// declares none. The host judges a direct run's given values against them before the run's
    /// admission.
    pub fn declared_variables(&self) -> &[PackageVariable] {
        &self.control.variables
    }

    /// Workflow #463 V2: every variable the package declares, `(name, default)` with its kind's
    /// type ([`PackageVariable::fact_value`]), in declaration order; empty when it declares none.
    /// Workflow #455 TK-1: a variable only a rule gives has no default and is not among them; a
    /// run that reads these values alone is refused ([`Self::refuse_missing_variable`]).
    pub fn default_variable_values(&self) -> Vec<(String, FactValue)> {
        self.control
            .variables
            .iter()
            .filter_map(|variable| {
                variable
                    .fact_value(&variable.default_value()?)
                    .map(|value| (variable.name.clone(), value))
            })
            .collect()
    }

    /// Workflow #455 TK-1 (`contracts/package-variables.md`, "A variable a rule gives"): the run
    /// of this package that reads `parameters` is refused, before any input, when they hold no
    /// value of a variable the package declares only a rule gives (`given_by`): it has no default
    /// to read. `contained_task_variable_value_missing` with the package and the first such
    /// variable in declaration order (its values, and the detail `variable_name=<name>`, which an
    /// offline run's refusal shows); `Ok` for every other run, a package without such a variable
    /// included. Every way this kernel is run calls it before the run's first capture: the host's
    /// runs (a policy run, a direct run, a run the host starts itself), the offline simulation
    /// and the offline replays.
    pub fn refuse_missing_variable(
        &self,
        parameters: &RunParameters,
    ) -> Result<(), ContainedTaskError> {
        let Some(missing) = self.control.variables.iter().find(|variable| {
            variable.rule_given()
                && !parameters
                    .variables
                    .iter()
                    .any(|(name, _)| *name == variable.name)
        }) else {
            return Ok(());
        };
        let code = ExecutionKernelCode::ContainedTaskVariableValueMissing.code();
        Err(
            ContainedTaskError::with_detail(code, format!("variable_name={}", missing.name))
                .with_values(
                    Outcome::new(code)
                        .package_id(self.control.package_id.as_str())
                        .variable_name(missing.name.as_str()),
                ),
        )
    }

    /// Workflow #463 V2 (contracts/package-variables.md, "The run"): every variable the package
    /// declares as a policy run reads it from its dispatch's `variable_values`, `dispatched` each
    /// `(variable_name, value)` as the reason carries it: the dispatched value when this
    /// package's own declaration lets it through ([`PackageVariable::judge`], the rule the
    /// dispatch was resolved by, so a package changed since its dispatch is judged as it is
    /// now), else the declared default. A variable the reason does not name (its default too
    /// long for a reason) reads its default; a name the package does not declare is not read.
    /// Workflow #455 TK-1: a variable only a rule gives reads the dispatched value or nothing (it
    /// has no default); a run without it is refused ([`Self::refuse_missing_variable`]).
    pub fn dispatched_variable_values(
        &self,
        dispatched: &[(String, serde_json::Value)],
    ) -> Vec<(String, FactValue)> {
        self.control
            .variables
            .iter()
            .filter_map(|variable| {
                let value =
                    dispatched_value(variable, dispatched).or_else(|| variable.default_value())?;
                variable
                    .fact_value(&value)
                    .map(|value| (variable.name.clone(), value))
            })
            .collect()
    }

    /// Workflow #463 CH-1 (contracts/package-variables.md, "The run's admission record"): the
    /// values of `dispatched` a policy run of this package reads, `(name, value)` each as the run
    /// reads it, in declaration order: those [`Self::dispatched_variable_values`] takes from the
    /// dispatch by the same rule, without the defaults it reads in their place (a variable the
    /// dispatch does not name, or whose value this package's declaration no longer takes). The
    /// run's admission record carries them.
    pub fn dispatched_variables_read(
        &self,
        dispatched: &[(String, serde_json::Value)],
    ) -> Vec<(String, serde_json::Value)> {
        self.control
            .variables
            .iter()
            .filter_map(|variable| {
                let value = dispatched_value(variable, dispatched)?;
                // The run reads no overlay of a value its kind cannot type, as above.
                variable.fact_value(&value)?;
                Some((variable.name.clone(), value))
            })
            .collect()
    }

    /// Workflow #463 V2 (contracts/package-variables.md, "Runs without a dispatch"): every
    /// variable the package declares as the Lab's scan replay reads it: its declared default,
    /// each `(name, value)` of `given` replacing it as a dispatched value does. A name the package
    /// does not declare (a package that declares none declares no name), a value its declaration
    /// does not take exactly as given ([`PackageVariable::judge`] refuses it or would leave keys
    /// out of it), and a name given twice are refused, never ignored. Workflow #455 TK-1: the one
    /// way every offline run of the Lab (the scan replay, the whole replay, the dry run) is given
    /// a value; the value is judged by the contract crate's one check of a value taken whole
    /// ([`PackageVariable::takes_whole`]), and a variable only a rule gives reads the given value
    /// or nothing (it has no default), its run then refused ([`Self::refuse_missing_variable`]).
    pub fn given_variable_values(
        &self,
        given: &[(String, serde_json::Value)],
    ) -> Result<Vec<(String, FactValue)>, GivenVariableRefusal> {
        let mut seen = BTreeSet::new();
        let mut values = Vec::with_capacity(given.len());
        for (name, value) in given {
            let refused = |problem| GivenVariableRefusal {
                name: name.clone(),
                problem,
            };
            if !seen.insert(name.as_str()) {
                return Err(refused(GivenVariableProblem::Repeated));
            }
            let variable = self
                .control
                .variables
                .iter()
                .find(|variable| variable.name == *name)
                .ok_or_else(|| refused(GivenVariableProblem::Undeclared))?;
            let taken = variable
                .takes_whole(value)
                .ok()
                .and_then(|judged| variable.fact_value(&judged))
                .ok_or_else(|| refused(GivenVariableProblem::Unfit))?;
            values.push((name.as_str(), taken));
        }
        Ok(self
            .control
            .variables
            .iter()
            .filter_map(|variable| {
                let value = match values.iter().find(|(given, _)| *given == variable.name) {
                    Some((_, value)) => value.clone(),
                    None => variable.fact_value(&variable.default_value()?)?,
                };
                Some((variable.name.clone(), value))
            })
            .collect())
    }

    /// Workflow #411 B15 R5: the parameters a policy dispatch of this package carries,
    /// `(parameter_name, parameter_value)` each, observed at the dispatch's admission
    /// `admitted_at_unix_ms`. Workflow #463 V2: with no variable; the host adds the dispatch's
    /// ([`RunParameters::with_variables`]).
    pub fn dispatched_run_parameters(
        &self,
        values: Vec<(String, String)>,
        admitted_at_unix_ms: u64,
    ) -> RunParameters {
        RunParameters {
            package_id: self.control.package_id.clone(),
            values,
            admitted_at_unix_ms: Some(admitted_at_unix_ms),
            schedule: None,
            variables: Vec::new(),
        }
    }

    /// #411 Lab RP (contracts/remedies.md section 4): the parameters a Lab evaluation of this
    /// package reads, without a dispatch: every parameter it declares with its declared default,
    /// each `(name, value)` of `given` replacing its parameter's default, as a dispatch's chosen
    /// value does; observed when the snapshot is taken. Without `given` it is
    /// [`Self::default_run_values`] (Workflow #463 V2: with every variable at its default). A
    /// name the package does not declare (a package that declares none declares no name), a
    /// value that is not one of its parameter's declared options, and a name given twice are
    /// refused, never ignored.
    pub fn given_run_parameters(
        &self,
        given: &[(String, String)],
    ) -> Result<RunParameters, GivenParameterRefusal> {
        let mut parameters = self.default_run_values();
        let mut seen = BTreeSet::new();
        for (name, value) in given {
            let refused = |problem| GivenParameterRefusal {
                name: name.clone(),
                problem,
            };
            if !seen.insert(name.as_str()) {
                return Err(refused(GivenParameterProblem::Repeated));
            }
            let declared = self
                .control
                .provides
                .iter()
                .flat_map(ProvidedCapability::parameters)
                .find(|parameter| parameter.name() == name)
                .ok_or_else(|| refused(GivenParameterProblem::Undeclared))?;
            if !declared.options().contains(value) {
                return Err(refused(GivenParameterProblem::NotAnOption));
            }
            let (_, default) = parameters
                .values
                .iter_mut()
                .find(|(declared, _)| declared == name)
                .ok_or_else(|| refused(GivenParameterProblem::Undeclared))?;
            default.clone_from(value);
        }
        Ok(parameters)
    }
}

/// #411 Lab RP: why a parameter given to a Lab evaluation is refused
/// ([`PreparedContainedTask::given_run_parameters`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GivenParameterProblem {
    /// The package declares no parameter of this name.
    Undeclared,
    /// The value is not one of the options the parameter declares.
    NotAnOption,
    /// The name is given more than once.
    Repeated,
}

/// #411 Lab RP: a refused given parameter, by its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GivenParameterRefusal {
    pub name: String,
    pub problem: GivenParameterProblem,
}

/// Workflow #463 V2: why a variable value given to the Lab's scan replay is refused
/// ([`PreparedContainedTask::given_variable_values`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GivenVariableProblem {
    /// The package declares no variable of this name.
    Undeclared,
    /// The variable's declaration does not take the value exactly as given.
    Unfit,
    /// The name is given more than once.
    Repeated,
}

/// Workflow #463 V2: a refused given variable value, by its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GivenVariableRefusal {
    pub name: String,
    pub problem: GivenVariableProblem,
}

/// The `provides` member of a control declaration, read and checked
/// ([`validate_provides`]); a refusal is `contained_task_control_invalid` with the rule as its
/// `reason`. An entry that does not read is its parameters' refusal when it reads without them,
/// else the list's.
pub(super) fn parse_control_provides(
    value: &serde_json::Value,
) -> Result<Vec<ProvidedCapability>, ContainedTaskError> {
    let refused = |problem: ProvidesProblem| {
        ContainedTaskError::with_detail(
            ExecutionKernelCode::ContainedTaskControlInvalid.code(),
            format!("reason={}", problem.as_str()),
        )
    };
    let entries = value
        .as_array()
        .ok_or_else(|| refused(ProvidesProblem::ProvidesInvalid))?;
    let mut provides = Vec::with_capacity(entries.len());
    for entry in entries {
        match serde_json::from_value::<ProvidedCapability>(entry.clone()) {
            Ok(provided) => provides.push(provided),
            Err(_) => {
                let mut without = entry.clone();
                let in_parameters = without
                    .as_object_mut()
                    .and_then(|entry| entry.remove("parameters"))
                    .is_some()
                    && serde_json::from_value::<ProvidedCapability>(without).is_ok();
                return Err(refused(if in_parameters {
                    ProvidesProblem::ProvidesParametersInvalid
                } else {
                    ProvidesProblem::ProvidesInvalid
                }));
            }
        }
    }
    validate_provides(&provides).map_err(|violation| refused(violation.problem))?;
    Ok(provides)
}

/// Workflow #463 V1 (contracts/package-variables.md): the `variables` member of a control
/// declaration whose `provides` is `provides`, read by the contract crate's one reader
/// ([`parse_package_variables`]); a refusal is `contained_task_control_invalid` with the rule as
/// its `reason` (`variables_invalid`, `variable_name_taken`; Workflow #455 G-SLx, register
/// §1.501: no longer `variables_on_irreversible`, a package with an irreversible capability
/// declaring variables as any other) and the pointer of what breaks it in `control.json` as its
/// `json_pointer`.
pub(super) fn parse_control_variables(
    value: &serde_json::Value,
    provides: &[ProvidedCapability],
) -> Result<Vec<PackageVariable>, ContainedTaskError> {
    parse_package_variables(value, provides).map_err(|violation| {
        ContainedTaskError::with_detail(
            ExecutionKernelCode::ContainedTaskControlInvalid.code(),
            format!(
                "reason={} json_pointer={}",
                violation.problem.as_str(),
                violation.pointer
            ),
        )
    })
}

/// Contracts/remedies.md section 2.4 rule 2: a package does not provide a capability one of its
/// own remedies names (a one-package cycle); refused as `contained_task_control_invalid`
/// `reason=provides_own_remedy`.
pub(super) fn validate_own_remedies(
    control: &TaskControl,
    scheduling: Option<&SchedulingOutcomeDeclaration>,
) -> Result<(), ContainedTaskError> {
    let named = scheduling
        .into_iter()
        .flat_map(SchedulingOutcomeDeclaration::mappings)
        .filter_map(|mapping| mapping.remedy())
        .flat_map(RemedyDeclaration::capabilities)
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    if control
        .provides
        .iter()
        .any(|provided| named.contains(provided.capability()))
    {
        return Err(ContainedTaskError::with_detail(
            ExecutionKernelCode::ContainedTaskControlInvalid.code(),
            "reason=provides_own_remedy",
        ));
    }
    Ok(())
}

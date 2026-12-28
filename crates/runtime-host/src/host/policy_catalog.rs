// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::catalog_plan::{
    CatalogTransitionPlan, CatalogTransitionPlanKind, CatalogTransitionRequest,
    decide_catalog_transition,
};
use crate::codes::{HostCode, HostLocation};
use crate::failure_pacing::PairChange;
use actingcommand_contract::codes::SharedCode;
use actingcommand_policy::CompiledCatalog;

impl HostShared {
    pub(super) fn active_policy_catalog(&self) -> RuntimeHostResult<Option<CatalogGeneration>> {
        if let Some(error) = self.fatal.answer()? {
            return Err(error);
        }
        Ok(lock(self.policy()?, HostLocation::ReadActivePolicyCatalog)?.active_generation())
    }

    pub(super) fn activate_policy_catalog(
        &self,
        sources: &CatalogSources,
    ) -> RuntimeHostResult<CatalogGeneration> {
        self.activate_policy_catalog_with_authorization(sources, None)
    }

    /// Workflow #503 FACT-R fix round 1 (`contracts/instance-fact-store.md`, "Expiry
    /// reclamations"; review F1): the facts the conditions of the active catalog read, as the start
    /// or the last catalog transition left them (empty without an active catalog). A publication
    /// that plans a reclamation reads it under `fact_write_gate`, without `policy`: one leaf lock
    /// and the shared value, never a walk of the catalog.
    pub(super) fn catalog_read_facts(
        &self,
    ) -> RuntimeHostResult<Arc<crate::fact_store::CatalogReadFacts>> {
        Ok(Arc::clone(&*lock(
            &self.catalog_read_facts,
            ContractLocation::PublishFacts,
        )?))
    }

    /// Workflow #361 C2, A: stages the configured catalog's generation, decides its transition
    /// against the active generation and the lineage (`catalog_plan::decide_catalog_transition`)
    /// and plans the approvals the policy driver records for it. Nothing is recorded in the
    /// ledger.
    pub(super) fn plan_policy_catalog_transition(
        &self,
        sources: &CatalogSources,
        request: Option<&CatalogTransitionRequest>,
        approval_ids: &[String],
    ) -> RuntimeHostResult<CatalogTransitionPlan> {
        let (generation, active, lineage) = {
            let policy = lock(self.policy()?, HostLocation::PlanPolicyCatalogTransition)?;
            if let Some(error) = self.fatal.answer()? {
                return Err(error);
            }
            let catalog = policy.stage(sources)?;
            (
                catalog.generation().clone(),
                policy.active_generation(),
                policy.lineage().clone(),
            )
        };
        let kind = decide_catalog_transition(active.as_ref(), &lineage, &generation, request)?;
        let approvals = self.plan_catalog_approvals(&lineage, &generation, approval_ids)?;
        Ok(CatalogTransitionPlan {
            kind,
            generation,
            active,
            approvals,
        })
    }

    /// Workflow #361 C2, A: records a planned transition. The generation active when the plan
    /// was made must still be active (`catalog_active_generation_changed` otherwise);
    /// `unchanged` records nothing, `rollback` records the existing `catalog.rolled_back`
    /// transaction and the others `catalog.activated`, each with that generation as its
    /// compare-and-swap expectation.
    pub(super) fn apply_policy_catalog_transition(
        &self,
        plan: &CatalogTransitionPlan,
    ) -> RuntimeHostResult<CatalogGeneration> {
        let (catalog, active) = {
            let policy = lock(self.policy()?, HostLocation::ApplyPolicyCatalogTransition)?;
            if let Some(error) = self.fatal.answer()? {
                return Err(error);
            }
            (
                policy.load_generation(plan.generation.catalog_hash())?,
                policy.active_generation(),
            )
        };
        if active != plan.active {
            return Err(RuntimeHostError::request(
                HostCode::CatalogActiveGenerationChanged,
                HostLocation::ApplyPolicyCatalogTransition,
                RuntimeErrorCode::InvalidRequest,
            ));
        }
        if *catalog.generation() != plan.generation {
            return Err(RuntimeHostError::fatal(
                HostCode::CatalogPlanGenerationMismatch,
                HostLocation::ApplyPolicyCatalogTransition,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        match plan.kind {
            CatalogTransitionPlanKind::Unchanged => Ok(plan.generation.clone()),
            CatalogTransitionPlanKind::First
            | CatalogTransitionPlanKind::Forward
            | CatalogTransitionPlanKind::Switch => self.switch_policy_catalog(
                catalog,
                active,
                EventAction::CatalogActivate,
                CatalogTransitionTarget::Activated,
                None,
            ),
            CatalogTransitionPlanKind::Rollback => self.switch_policy_catalog(
                catalog,
                active,
                EventAction::CatalogRollback,
                CatalogTransitionTarget::RolledBack,
                None,
            ),
        }
    }

    pub(super) fn activate_policy_catalog_with_authorization(
        &self,
        sources: &CatalogSources,
        promotion: Option<CatalogPromotionAuthorization>,
    ) -> RuntimeHostResult<CatalogGeneration> {
        let (catalog, previous) = {
            let policy = lock(self.policy()?, HostLocation::StagePolicyCatalog)?;
            if let Some(error) = self.fatal.answer()? {
                return Err(error);
            }
            let catalog = policy.stage(sources)?;
            let previous = policy.active_generation();
            (catalog, previous)
        };
        if previous
            .as_ref()
            .is_some_and(|current| current.catalog_hash() == catalog.generation().catalog_hash())
        {
            return Ok(catalog.generation().clone());
        }
        if let Some(current) = &previous
            && (current.catalog_id() != catalog.generation().catalog_id()
                || catalog.generation().catalog_version() <= current.catalog_version())
        {
            return Err(RuntimeHostError::request(
                HostCode::CatalogActivationNotNewer,
                HostLocation::ActivatePolicyCatalog,
                RuntimeErrorCode::InvalidRequest,
            ));
        }
        self.switch_policy_catalog(
            catalog,
            previous,
            EventAction::CatalogActivate,
            CatalogTransitionTarget::Activated,
            promotion,
        )
    }

    /// Workflow #361 A: rolls back to `catalog_hash`, a generation that was active before, on
    /// top of the transition plan (`replace` expecting the active generation). The active
    /// generation itself returns unchanged; any other plan than `rollback` is
    /// `catalog_rollback_not_older`. Records no approval.
    pub(super) fn rollback_policy_catalog(
        &self,
        catalog_hash: &str,
    ) -> RuntimeHostResult<CatalogGeneration> {
        let (catalog, previous, lineage) = {
            let policy = lock(self.policy()?, HostLocation::LoadPolicyCatalogRollback)?;
            if let Some(error) = self.fatal.answer()? {
                return Err(error);
            }
            let previous = policy.active_generation().ok_or_else(|| {
                RuntimeHostError::request(
                    SharedCode::PolicyCatalogUnavailable,
                    HostLocation::RollbackPolicyCatalog,
                    RuntimeErrorCode::InvalidRequest,
                )
            })?;
            let catalog = policy.load_generation(catalog_hash)?;
            (catalog, previous, policy.lineage().clone())
        };
        let request = CatalogTransitionRequest::replace(previous.catalog_hash());
        match decide_catalog_transition(
            Some(&previous),
            &lineage,
            catalog.generation(),
            Some(&request),
        )? {
            CatalogTransitionPlanKind::Unchanged => Ok(previous),
            CatalogTransitionPlanKind::Rollback => self.switch_policy_catalog(
                catalog,
                Some(previous),
                EventAction::CatalogRollback,
                CatalogTransitionTarget::RolledBack,
                None,
            ),
            CatalogTransitionPlanKind::First
            | CatalogTransitionPlanKind::Forward
            | CatalogTransitionPlanKind::Switch => Err(RuntimeHostError::request(
                HostCode::CatalogRollbackNotOlder,
                HostLocation::RollbackPolicyCatalog,
                RuntimeErrorCode::InvalidRequest,
            )),
        }
    }

    pub(super) fn switch_policy_catalog(
        &self,
        catalog: LoadedCatalog,
        previous: Option<CatalogGeneration>,
        action: EventAction,
        target: CatalogTransitionTarget,
        promotion: Option<CatalogPromotionAuthorization>,
    ) -> RuntimeHostResult<CatalogGeneration> {
        let result = (|| -> RuntimeHostResult<CatalogGeneration> {
            // Every task's settlement fact keys and settlement outcome keys must fit their key
            // bounds before the catalog can dispatch a run (Workflow #308 slice 5b, #313 f5).
            runtime_facts::validate_settlement_fact_keys(catalog.compiled())?;
            // Workflow #503 FACT-R fix round 1 (review F1): the facts its conditions read, made
            // once here, before `policy` is taken; they replace the set when it becomes active.
            let read_facts = Arc::new(crate::fact_store::CatalogReadFacts::of(catalog.compiled()));
            let generation = catalog.generation().clone();
            let expected_active_hash = previous
                .as_ref()
                .map(|value| value.catalog_hash().to_owned());
            let data = CatalogTransitionEventData {
                catalog_id: generation.catalog_id().to_owned(),
                catalog_version: generation.catalog_version(),
                catalog_hash: generation.catalog_hash().to_owned(),
                previous_catalog_hash: previous
                    .as_ref()
                    .map(|value| value.catalog_hash().to_owned()),
                promotion,
            };
            let links = self.events.system_links()?;
            let intent = self.events.draft(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::Policy,
                EventActor::Runtime,
                links.clone(),
                CatalogPayloadDraft::transition_intent(action, data.clone(), AuditInput::new()),
            )?;
            let intent = self.events.sanitize(intent)?;
            let plan = CriticalEventPlan::new(CriticalOperation::CatalogTransition(target), intent)
                .map_err(|_| critical_plan_error())?;
            let mut policy = lock(self.policy()?, HostLocation::SwitchActivePolicyCatalog)?;
            if let Some(error) = self.fatal.answer()? {
                return Err(error);
            }
            let intent = self
                .ledger
                .append(plan.intent().clone())
                .map_err(|error| crate::policy_host::catalog_ledger_error(&error))?;
            // Workflow #383 AO-7: each committed catalog transition record wakes the driver.
            self.policy_wakes.raise(intent.event_type());
            let work = policy.prepare_active_transaction(&catalog, expected_active_hash.as_deref());
            let success = self.events.draft(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::Policy,
                EventActor::Runtime,
                links.clone(),
                match target {
                    CatalogTransitionTarget::Activated => {
                        CatalogPayloadDraft::activated(data.clone(), AuditInput::new())
                    }
                    CatalogTransitionTarget::RolledBack => {
                        CatalogPayloadDraft::rolled_back(data.clone(), AuditInput::new())
                    }
                },
            )?;
            let success = self.events.sanitize(success)?;
            actingcommand_ledger::critical::validate_catalog_outcome(
                target, &intent, &success, true,
            )
            .map_err(|_| critical_plan_error())?;
            let outcome = match self.ledger.append_transaction(success, work) {
                Ok(outcome) => outcome,
                Err(error) => {
                    let Some(rejection) = error.rolled_back_work() else {
                        let error = crate::policy_host::catalog_ledger_error(&error);
                        self.fatal.mark(error.clone())?;
                        return Err(error);
                    };
                    let original = if rejection.fatal {
                        RuntimeHostError::relayed_fatal(
                            rejection.code,
                            rejection.operation,
                            RuntimeErrorCode::RuntimeHalted,
                        )
                    } else {
                        RuntimeHostError::relayed_request(
                            rejection.code,
                            rejection.operation,
                            RuntimeErrorCode::InvalidRequest,
                        )
                    }
                    .with_native_detail(rejection.detail.clone());
                    let failed = self
                        .events
                        .draft(
                            EventSeverity::Error,
                            EventSource::Runtime,
                            OriginModule::Policy,
                            EventActor::Runtime,
                            links,
                            CatalogPayloadDraft::transition_failed(
                                action,
                                data,
                                EffectDisposition::NotPerformed,
                                AuditInput::new(),
                            ),
                        )
                        .and_then(|draft| self.events.sanitize(draft));
                    let failed = match failed {
                        Ok(draft) => draft,
                        Err(error) => {
                            let error = RuntimeHostError::fatal(
                                HostCode::CatalogFailureFactUndurable,
                                HostLocation::BuildCatalogFailure,
                                RuntimeErrorCode::LedgerFailure,
                            )
                            .with_native_detail(format!(
                                "original={original:?}; failure={error:?}"
                            ));
                            self.fatal.mark(error.clone())?;
                            return Err(error);
                        }
                    };
                    actingcommand_ledger::critical::validate_catalog_outcome(
                        target, &intent, &failed, false,
                    )
                    .map_err(|error| {
                        RuntimeHostError::fatal(
                            HostCode::CatalogFailureFactUndurable,
                            HostLocation::ValidateCatalogFailure,
                            RuntimeErrorCode::LedgerFailure,
                        )
                        .with_native_detail(format!("original={original:?}; failure={error:?}"))
                    })?;
                    let failed = self.ledger.append(failed).map_err(|error| {
                        crate::policy_host::catalog_ledger_error(&error).with_native_detail(
                            format!(
                                "original={original:?}; failure={error}; detail={:?}",
                                error.detail()
                            ),
                        )
                    });
                    drop(policy);
                    match failed {
                        Ok(event) => {
                            self.policy_wakes.raise(event.event_type());
                            if original.is_fatal() {
                                self.fatal.mark(original.clone())?;
                            }
                            if let Err(error) = self
                                .synchronize_fact_store()
                                .and_then(|()| self.observe_pipeline_event(&event))
                            {
                                return Err(error.into_fatal().with_native_detail(format!(
                                    "original={original:?}; failed outcome was committed"
                                )));
                            }
                            return Err(original);
                        }
                        Err(error) => {
                            self.fatal.mark(error.clone())?;
                            return Err(error);
                        }
                    }
                }
            };
            // SETASIDE-KEEP: the catalogue active until now (none before the first), whose bindings
            // the pairs' tasks are compared with below, and the one becoming active.
            let before = policy.active_loaded();
            let after = catalog.clone();
            policy.publish_active(catalog);
            // Workflow #522 BOOK-B4b-4b (`contracts/resource-readings.md`, "Bookings"): in the same hold
            // of `policy`, no resource book row that stands now may stand for the runs before it any more:
            // it was judged by another catalog than the one now active.
            let stays = before.as_ref().is_some_and(|before| {
                before.generation().catalog_hash() == after.generation().catalog_hash()
            });
            if !stays {
                self.book_use.note_catalog_changed();
            }
            // Workflow #503 FACT-R fix round 1 (review F1): in the same hold of `policy` (a leaf
            // lock under it), the publications' reclamations read the new catalog's set.
            *lock(
                &self.catalog_read_facts,
                HostLocation::SwitchActivePolicyCatalog,
            )? = read_facts;
            drop(policy);
            // SETASIDE-KEEP (it replaces Workflow #490 ENTRY-A fix round 4's clearing of every
            // pair, the coordinator's addition, and #503 PACE's at the same event): the catalogue
            // now active may bind other packages to a pair's task. A pair whose task it binds as
            // the catalogue before did is kept as it is; one whose task it binds otherwise, or
            // whose binding before cannot be told, is released with its evidence; one whose task
            // it holds no more goes. ENTRY-A's pairs and PACE's alike. The transition is
            // committed, so a failure here stops the Runtime.
            let change = |_: InstanceId, task_id: &str| {
                pair_change_at_activation(
                    before.as_ref().map(LoadedCatalog::compiled),
                    after.compiled(),
                    task_id,
                )
            };
            if let Err(error) = self
                .change_entry_pairs(&change)
                .and_then(|()| self.change_failure_pairs(&change))
            {
                let error = error.into_fatal();
                self.fatal.mark(error.clone())?;
                return Err(error);
            }
            self.policy_wakes.raise(outcome.event_type());
            let post = self
                .synchronize_fact_store()
                .and_then(|()| self.observe_pipeline_event(&outcome));
            if let Err(error) = post {
                let error = error.into_fatal();
                self.fatal.mark(error.clone())?;
                return Err(error);
            }
            // Workflow #389 MCP-9a (register A5): the generation now active, as `config.catalog`.
            // The transition is committed, so a failure to record it stops the Runtime.
            if let Err(error) = self.record_config_catalog() {
                let error = error.into_fatal();
                self.fatal.mark(error.clone())?;
                return Err(error);
            }
            // #486 ASLEEP-3 fix round 2 (register §1.512, ruling 1): an activation answers no wake
            // the idle planner keeps as unanswered (ASLEEP-1's ruling 6 had it answer every one):
            // the hold expires by itself, and its streak survives the placements that activate a
            // catalog several times an hour.
            Ok(generation)
        })();
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        }
        result
    }
}

/// SETASIDE-KEEP: what a catalogue's activation does to a pair of the task `task_id`, by what the
/// task binds in `before`, the catalogue active until then (`None` before the first), and in
/// `after`, the one now active: gone when `after` holds no such task; kept when both bind it alike
/// (its entry point's operation and its procedure reference, which name the package its runs
/// take: the binding, not the package's content); released otherwise, a task `before` did not hold
/// included (its binding before cannot be told). The Runtime's fact refresh task, which no
/// catalogue declares, binds alike in both.
fn pair_change_at_activation(
    before: Option<&CompiledCatalog>,
    after: &CompiledCatalog,
    task_id: &str,
) -> PairChange {
    let Some(now) = after.dispatch_task(task_id) else {
        return PairChange::Gone;
    };
    match before.and_then(|catalog| catalog.dispatch_task(task_id)) {
        Some(then)
            if then.entrypoint == now.entrypoint && then.procedure_ref == now.procedure_ref =>
        {
            PairChange::Kept
        }
        Some(_) | None => PairChange::Released,
    }
}

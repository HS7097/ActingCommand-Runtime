// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 standby (since 0.12.192; `contracts/runtime-config.md`, "The standby package"):
//! whether a package may be an instance's standby package, the package an idle instance runs and is
//! left on the last screen of, in place of its game's return-home package. One judgement, pure, on
//! packages already read and the files of their game root: the host asks it when a person names the
//! package and again before each run of it, and the Lab for the packages a person may name.
//!
//! Nobody watches a standby package run, no line, budget or book bounds it, and an idle instance
//! runs it again after every piece of work. So the root must say what it is (its `bundle.json`
//! registers it with the use `standby`; what a package leaves out proves nothing of what it does),
//! and then everything that says otherwise refuses it: what every run the host starts itself is
//! refused for, a post-admission reading, a designated effect, an application effect, an
//! irreversible capability, a counted press, a select step, a consumption or a production the root
//! registers, a rule that runs it as business, each of the package and of every package that runs
//! before it; and a page it may end on that no work gets home from. A package that only walks may
//! be refused so: it is written another way, and nothing that spends or claims gets by.
//!
//! The Lab's list (since 0.12.193, its row `standby`) has no Runtime to ask and asks the same
//! judgement offline ([`PreparedContainedTask::judge_standby_offline`]), on the packages the host
//! would read, by the metadata reader.

use super::{ContainedTaskError, PreparedContainedTask, contained_task_admission_error, linear};
use crate::codes::StandbyProblem;
use crate::{ExternallyVerifiedBundle, PrerequisiteChain};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    CatalogSide, SchedulingOutcomeDeclaration, StandardPackCatalog, StandardPackNavigation,
    StandardPackPages, StandardPackRegistry, StandardPackSchedule, standard_pack_registered_pool,
    standard_pack_runs_as_business,
};
use std::collections::{BTreeSet, VecDeque};
use std::path::Path;
use std::time::Instant;

/// What [`PreparedContainedTask::standby_refusal`] reads of the package's game root beside the
/// package: the server its instance is of, the root's files as their one reader read them, and the
/// root's return-home package of that server as admission prepared it (none: the root registers
/// none, or it could not be read).
#[derive(Clone, Copy)]
pub struct StandbyRoot<'a> {
    pub server: &'a str,
    pub registry: &'a StandardPackRegistry,
    pub pages: Option<&'a StandardPackPages>,
    pub navigation: Option<&'a StandardPackNavigation>,
    pub schedule: Option<&'a StandardPackSchedule>,
    pub catalog: Option<&'a StandardPackCatalog>,
    pub return_home: Option<&'a PreparedContainedTask>,
}

/// Why a package may not be a standby package: the rule, the package it was found on (the package
/// itself, or one that runs before it), the page it may end on that no work gets home from, and the
/// pool it is registered to consume or produce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandbyRefusal {
    pub problem: StandbyProblem,
    pub package_id: String,
    pub page_id: Option<String>,
    pub pool_id: Option<String>,
}

impl StandbyRefusal {
    /// `problem` found on the package `package_id`.
    pub fn new(problem: StandbyProblem, package_id: &str) -> Self {
        Self {
            problem,
            package_id: package_id.to_owned(),
            page_id: None,
            pool_id: None,
        }
    }

    /// `outcome`, of the standby package `standby`, with this refusal's values: `standby_problem`,
    /// `page_id` and `pool_id` when there are, and `blocking_package_id`, the package that runs
    /// before the standby package and that the problem was found on.
    pub fn with_values(&self, outcome: Outcome, standby: &str) -> Outcome {
        let outcome = outcome.standby_problem(self.problem);
        let outcome = match &self.page_id {
            Some(page_id) => outcome.page_id(page_id.clone()),
            None => outcome,
        };
        let outcome = match &self.pool_id {
            Some(pool_id) => outcome.pool_id(pool_id.clone()),
            None => outcome,
        };
        if self.package_id == standby {
            outcome
        } else {
            outcome.blocking_package_id(self.package_id.clone())
        }
    }
}

/// Whether the game root of `registry` registers `package_id` as a standby package of `server`, the
/// first question asked of one, before anything of the package is read: `not_installed` when the
/// root lists no such package, `other_server` when it lists it for another server, `not_registered`
/// when its `maintenance` does not name it with the use `standby`; `None` when it does.
pub fn standby_registration_refusal(
    registry: &StandardPackRegistry,
    server: &str,
    package_id: &str,
) -> Option<StandbyRefusal> {
    let problem = match registry.get(package_id) {
        None => StandbyProblem::NotInstalled,
        Some(entry) if entry.server != server => StandbyProblem::OtherServer,
        Some(_)
            if !registry
                .standby_packages(server)
                .any(|registered| registered == package_id) =>
        {
            StandbyProblem::NotRegistered
        }
        Some(_) => return None,
    };
    Some(StandbyRefusal::new(problem, package_id))
}

/// What [`PreparedContainedTask::judge_standby_offline`] tells of one package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandbyJudged {
    /// Why it may not be a standby package; `None`: it may.
    pub refusal: Option<StandbyRefusal>,
    /// The time one run of it may take, in milliseconds, its control's `timeout_ms` or the default
    /// without one; `None` for a package that was not read.
    pub timeout_ms: Option<u64>,
    /// The failure beneath `package_unreadable`; `None` for every other refusal.
    pub cause: Option<Outcome>,
}

/// A package read for a judgement, or the failure of its admission (none: the root lists none of
/// that id).
type OfflineRead = Result<PreparedContainedTask, Option<Outcome>>;

impl PreparedContainedTask {
    /// [`Self::standby_refusal`] of the package `package_id` of the game root at `directory`, asked
    /// without a Runtime, as the host asks it when an instruction names the package: the
    /// registration first, then the package, the packages its prerequisite chain runs before it and
    /// the return-home package of `root.server` are read, each admitted by the metadata reader
    /// (`package check`'s, which opens no recognition model) by `deadline`; `root.return_home` is
    /// not asked. One that does not read is `package_unreadable` with its failure.
    pub fn judge_standby_offline(
        instance_label: &str,
        directory: &Path,
        package_id: &str,
        root: &StandbyRoot<'_>,
        deadline: Instant,
    ) -> StandbyJudged {
        let judged = |refusal, timeout_ms, cause| StandbyJudged {
            refusal,
            timeout_ms,
            cause,
        };
        let unreadable = |package_id: &str| {
            Some(StandbyRefusal::new(
                StandbyProblem::PackageUnreadable,
                package_id,
            ))
        };
        if let Some(refusal) = standby_registration_refusal(root.registry, root.server, package_id)
        {
            return judged(Some(refusal), None, None);
        }
        let read = |package_id: &str| -> OfflineRead {
            let Some(entry) = root.registry.get(package_id) else {
                return Err(None);
            };
            ExternallyVerifiedBundle::load_metadata_path(
                instance_label,
                &directory.join(&entry.directory),
                deadline,
            )
            .map_err(contained_task_admission_error)
            .and_then(Self::from_bundle)
            .map_err(|error| Some(error.outcome()))
        };
        let package = match read(package_id) {
            Ok(package) => package,
            Err(cause) => return judged(unreadable(package_id), None, cause),
        };
        let timeout_ms = Some(package.task_timeout_ms());
        let layers = match package.offline_layers(root.registry, &read) {
            Ok(layers) => layers,
            Err(cause) => return judged(unreadable(package_id), timeout_ms, cause),
        };
        let home_id = root.registry.return_home_package(root.server);
        let held = home_id.and_then(|home_id| {
            std::iter::once(&package)
                .chain(&layers)
                .find(|layer| layer.package_label() == home_id)
        });
        let home = match (held, home_id) {
            (None, Some(home_id)) => match read(home_id) {
                Ok(home) => Some(home),
                Err(cause) => return judged(unreadable(home_id), timeout_ms, cause),
            },
            _ => None,
        };
        let refusal = package.standby_refusal(
            &layers,
            &StandbyRoot {
                return_home: held.or(home.as_ref()),
                ..*root
            },
        );
        judged(refusal, timeout_ms, None)
    }

    /// The packages the prerequisite chain of this package runs before it, as the host resolves them
    /// for a run that no route brings to its entry, each read by `read`; why the chain does not
    /// resolve.
    fn offline_layers(
        &self,
        registry: &StandardPackRegistry,
        read: &dyn Fn(&str) -> OfflineRead,
    ) -> Result<Vec<Self>, Option<Outcome>> {
        let refused = |error: ContainedTaskError| Some(error.outcome());
        let mut chain = PrerequisiteChain::new(self.package_descriptor());
        let mut layers = Vec::new();
        while let Some(link) = chain.next(registry.return_home_package(chain.dependent().server()))
        {
            chain
                .begin(&link, registry.get(&link.package_id).is_some())
                .map_err(refused)?;
            let layer = read(&link.package_id)?;
            chain
                .admit(&link, layer.package_descriptor())
                .map_err(refused)?;
            layers.push(layer);
        }
        chain.finish().map_err(refused)?;
        Ok(layers)
    }
}

impl PreparedContainedTask {
    /// Whether this package may be the standby package of an instance of `root.server`: `None` when
    /// it may, else the first rule it breaks, in this order. The root registers it
    /// ([`standby_registration_refusal`]); neither it nor any package of `layers`, the packages its
    /// prerequisite chain runs before it (a return-home layer among them is passed over: it is what
    /// an idle instance runs today), breaks a rule of its own ([`Self::standby_incompatibility`]),
    /// is registered to consume a pool or to produce one, or is run as business
    /// ([`standard_pack_runs_as_business`]); and every page its run may end on is one work gets
    /// home from.
    pub fn standby_refusal(
        &self,
        layers: &[PreparedContainedTask],
        root: &StandbyRoot<'_>,
    ) -> Option<StandbyRefusal> {
        let own = self.package_label();
        if let Some(refusal) = standby_registration_refusal(root.registry, root.server, own) {
            return Some(refusal);
        }
        if self.server() != root.server {
            return Some(StandbyRefusal::new(StandbyProblem::OtherServer, own));
        }
        let home = root.registry.return_home_package(root.server);
        let run_before = layers
            .iter()
            .filter(|layer| home != Some(layer.package_label()));
        for package in std::iter::once(self).chain(run_before) {
            let label = package.package_label();
            if let Some(problem) = package.standby_incompatibility() {
                return Some(StandbyRefusal::new(problem, label));
            }
            for (side, problem) in [
                (CatalogSide::Consumes, StandbyProblem::ConsumesPool),
                (CatalogSide::Produces, StandbyProblem::ProducesPool),
            ] {
                if let Some(pool_id) =
                    standard_pack_registered_pool(root.schedule, root.catalog, label, side)
                {
                    return Some(StandbyRefusal {
                        pool_id: Some(pool_id),
                        ..StandbyRefusal::new(problem, label)
                    });
                }
            }
            if standard_pack_runs_as_business(root.schedule, root.catalog, label) {
                return Some(StandbyRefusal::new(StandbyProblem::BusinessRule, label));
            }
        }
        let Some(home) = root.return_home else {
            return Some(StandbyRefusal::new(
                StandbyProblem::ReturnHomeUndeclared,
                own,
            ));
        };
        let Some(ends) = self.standby_end_pages() else {
            return Some(StandbyRefusal::new(StandbyProblem::EndPageUnknown, own));
        };
        ends.into_iter().find_map(|page| {
            stuck_page(&page, home, root).map(|problem| StandbyRefusal {
                page_id: Some(page.clone()),
                ..StandbyRefusal::new(problem, own)
            })
        })
    }

    /// The rules a standby package keeps that its own declarations settle: it is a package the host
    /// may start itself ([`Self::startup_incompatibility`]), reads no fields after admission, names
    /// no designated effect, starts, restarts or stops no application, marks no capability
    /// `irreversible`, declares no counted press (`presses`, whatever its count is read from) and
    /// has no select step. The first broken one; `None` when it keeps them all. `package bundle`
    /// holds a package registered with the use `standby` to them
    /// ([`crate::TaskPackageDescriptor::use_incompatibility`]).
    pub fn standby_incompatibility(&self) -> Option<StandbyProblem> {
        if let Some(word) = self.startup_incompatibility() {
            // A declaration a later slice refuses a host run for is refused here at once, under the
            // general word until this list names it.
            return Some(
                StandbyProblem::ALL
                    .iter()
                    .copied()
                    .find(|problem| problem.as_str() == word)
                    .unwrap_or(StandbyProblem::HostRunRefused),
            );
        }
        if self.has_post_admission_ocr() {
            return Some(StandbyProblem::PostAdmissionOcr);
        }
        if self
            .scheduling_outcome
            .as_ref()
            .is_some_and(SchedulingOutcomeDeclaration::has_designated_effect)
        {
            return Some(StandbyProblem::DesignatedOperation);
        }
        if self.has_application_effect() {
            return Some(StandbyProblem::ApplicationEffect);
        }
        if self
            .control
            .provides
            .iter()
            .any(|provided| provided.irreversible())
        {
            return Some(StandbyProblem::Irreversible);
        }
        if self
            .program
            .operations
            .iter()
            .any(|operation| operation.presses.is_some())
        {
            return Some(StandbyProblem::Presses);
        }
        self.has_select_steps()
            .then_some(StandbyProblem::SelectStep)
    }

    /// Every page a run of the package may end on, without the game prefix, each once: its target
    /// pages, the terminal pages of its `scheduling_outcome`, its stages' end pages, and the page of
    /// each operation that may end the run there (an empty selection, a keyed cap, a keyed guard
    /// refusal). `None` when they cannot be told: it names none, or it ends wherever its screen
    /// stays the same (`stability_termination`).
    fn standby_end_pages(&self) -> Option<Vec<String>> {
        if self.control.stability_termination.is_some()
            || self.program.stability_termination.is_some()
        {
            return None;
        }
        let declared = self
            .scheduling_outcome
            .iter()
            .flat_map(|outcome| outcome.mappings())
            .flat_map(|mapping| mapping.terminal_pages());
        let staged = self
            .program
            .phases
            .iter()
            .flatten()
            .flat_map(|phase| phase.end_pages.iter().flatten());
        let ended_on = self
            .program
            .operations
            .iter()
            .filter(|operation| {
                operation.on_empty_key().is_some()
                    || operation.on_max_runs_key().is_some()
                    || operation.on_guard_refused_key().is_some()
            })
            .map(|operation| &operation.from);
        let mut seen = BTreeSet::new();
        let ends = self
            .terminal_page_anchors()
            .into_iter()
            .chain(
                declared
                    .chain(staged)
                    .chain(ended_on)
                    .map(|page| crate::canonical_page_anchor(&self.control.game, page)),
            )
            .filter(|page| seen.insert(page.clone()))
            .collect::<Vec<_>>();
        (!ends.is_empty() && ends.iter().all(|page| page.as_str() != linear::ANY_PAGE))
            .then_some(ends)
    }

    /// Whether the package, a return-home package, declares `page` (without the game prefix) as one
    /// it knows: a page of its page set, compared by its id alone, that is no error page of it.
    fn knows_page(&self, page: &str) -> bool {
        self.page_ids()
            .into_iter()
            .any(|known| crate::canonical_page_anchor(&self.control.game, known) == page)
            && !self.program.is_error_page(&self.control, page)
    }
}

/// Why no work gets home from `page` (without the game prefix), a page a standby package may end on;
/// `None` when it does. The return-home package `home` knows it, or the root's navigation leads from
/// it, over edges of the server's packages, to a page `home` ends on.
fn stuck_page(
    page: &str,
    home: &PreparedContainedTask,
    root: &StandbyRoot<'_>,
) -> Option<StandbyProblem> {
    if home.knows_page(page) {
        return None;
    }
    if !root
        .pages
        .is_some_and(|pages| pages.pages.iter().any(|listed| listed.id == page))
    {
        return Some(StandbyProblem::EndPageUnlisted);
    }
    let Some(navigation) = root.navigation else {
        return Some(StandbyProblem::NavigationMissing);
    };
    let homes = home.terminal_page_anchors();
    let mut seen = BTreeSet::from([page]);
    let mut next = VecDeque::from([page]);
    while let Some(at) = next.pop_front() {
        if homes.iter().any(|home| home == at) {
            return None;
        }
        for edge in &navigation.edges {
            let of_server = root
                .registry
                .get(&edge.package_id)
                .is_some_and(|entry| entry.server == root.server);
            if of_server && edge.from == at && seen.insert(edge.to.as_str()) {
                next.push_back(edge.to.as_str());
            }
        }
    }
    Some(StandbyProblem::RouteMissing)
}

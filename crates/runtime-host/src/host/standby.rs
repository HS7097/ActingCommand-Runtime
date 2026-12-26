// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 standby (since 0.12.192; `contracts/runtime-config.md`, "The standby package"): the
//! package an idle instance rests by in place of its game's return-home package
//! (`instance.<id>.idle.standby_package`), and whether it may.
//!
//! The rule is the kernel's (`PreparedContainedTask::standby_refusal`); here are the two times the
//! host asks it, each on what it read then:
//!
//! - **As an instruction names the package** ([`HostShared::standby_instructions`], before the
//!   instruction is applied): one that may not be a standby package is refused
//!   (`config_value_invalid`, `standby_package_unfit`, with `standby_problem`), and nothing changes.
//!   A start keeps a value it restores and the file's as they are.
//! - **Before each run of it** ([`HostShared::judge_standby_run`], in the run's own preparation, on
//!   the package it is about to run and the packages its chain runs before it): a placement may have
//!   put another package at its place, or the root may register it no longer. One that may not is
//!   not run: nothing is sent, and the idle check sets it aside (`idle.rs`).
//!
//! The run itself is the idle check's, on its rest's claim (`HostShared::carry_out_standby`).

use super::contained_task::prepare_contained_task;
use super::standard_pack::{GameRoot, RootFailure, read_game_root, read_root_file};
use super::*;
use crate::codes::{ConfigHostLocation, HostCode, HostLocation, IdleLocation};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigSettingChange, STANDARD_PACK_CATALOG_FILE, STANDARD_PACK_SCHEDULE_FILE,
    StandardPackCatalog, StandardPackRootIssue, StandardPackSchedule,
    parse_standard_pack_catalog_alone, parse_standard_pack_schedule,
};
use actingcommand_execution_kernel::{
    StandbyProblem, StandbyRefusal, StandbyRoot, standby_registration_refusal,
};
use actingcommand_runtime_config::KeyName;

/// How long reading the packages an instruction's judgement needs may take, as the admission check's
/// own budget for one package (`pack_admission.rs`).
const JUDGEMENT_BUDGET: Duration = Duration::from_secs(60);

/// One run of a standby package as its preparation judged it: the refusal, once there is one.
#[derive(Debug, Default)]
pub(super) struct StandbyJudgement(OnceLock<StandbyRefusal>);

impl StandbyJudgement {
    /// Notes why the package is not run.
    pub(super) fn refuse(&self, refusal: StandbyRefusal) {
        let _ = self.0.set(refusal);
    }

    /// Why the package was not run; `None` for one that qualified, or that failed before it was
    /// judged.
    pub(super) fn refusal(&self) -> Option<&StandbyRefusal> {
        self.0.get()
    }
}

/// Why an instruction's package may not be a standby package, and the failure beneath it, when a
/// file or a package could not be read.
pub(super) struct StandbyUnfit {
    refusal: StandbyRefusal,
    cause: Option<Outcome>,
}

impl StandbyUnfit {
    fn new(refusal: StandbyRefusal, cause: Option<Outcome>) -> Self {
        Self { refusal, cause }
    }

    /// `error`, the configuration's refusal of the value `package_id`, its own values kept, with the
    /// rule it breaks.
    pub(super) fn explain(self, error: RuntimeHostError, package_id: &str) -> RuntimeHostError {
        let Self { refusal, cause } = self;
        let error =
            error.with_more_outcome_values(|outcome| refusal.with_values(outcome, package_id));
        match cause {
            Some(cause) => error.with_caused_by(cause),
            None => error,
        }
    }
}

/// A game root as a standby package is judged by it: the files its readers read, `schedule.json` and
/// `pack-catalog.json` for what the root registers that a package consumes and produces and whether
/// it runs the package as business.
struct StandbyFiles {
    root: GameRoot,
    schedule: Option<StandardPackSchedule>,
    catalog: Option<StandardPackCatalog>,
}

/// A package read for a judgement, or why it could not be.
type StandbyRead = Result<PreparedContainedTask, StandbyUnfit>;

impl HostShared {
    /// The standby package in effect for the instance `instance_id`
    /// (`EffectiveConfig::standby_package`), read at every idle check; none: it rests at home.
    pub(super) fn standby_package_in_effect(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<String>> {
        let id = crate::failure_identity::identifier_text(&instance_id);
        lock(&self.runtime_config, ConfigHostLocation::ReadRuntimeConfig)?
            .standby_package(&id)
            .map_err(|failure| {
                RuntimeHostError::fatal(
                    failure.failure_code(),
                    ConfigHostLocation::ReadRuntimeConfig,
                    RuntimeErrorCode::RuntimeHalted,
                )
                .with_outcome_values(|outcome| failure.with_values(outcome))
            })
    }

    /// The `idle.standby_package` keys of the instruction `changes` whose package may not be that
    /// instance's standby package, each with why. A key the configuration refuses anyway (of an
    /// instance it does not hold, or with a value that is no text) is not judged here. Read before
    /// the configuration's gate is taken, since it reads packages.
    pub(super) fn standby_instructions(
        &self,
        changes: &[ConfigSettingChange],
    ) -> Result<BTreeMap<String, StandbyUnfit>, RequestFailure> {
        let mut unfit = BTreeMap::new();
        for change in changes {
            let Some(serde_json::Value::String(package_id)) = &change.value else {
                continue;
            };
            let Some((row, Some(instance))) = actingcommand_runtime_config::find_row(&change.key)
            else {
                continue;
            };
            if row.name != KeyName::PerInstance(actingcommand_runtime_config::idle::STANDBY_PACKAGE)
            {
                continue;
            }
            let alias = lock(
                &self.registered_instances,
                ConfigHostLocation::ConfigureSettings,
            )
            .map_err(RequestFailure::poison_without_terminal)?
            .values()
            .find(|registered| {
                crate::failure_identity::identifier_text(&registered.instance_id()) == instance
            })
            .map(|registered| registered.instance_alias.clone());
            let Some(alias) = alias else {
                continue;
            };
            if let Err(why) = self.standby_fit(&alias, package_id)? {
                unfit.insert(change.key.clone(), why);
            }
        }
        Ok(unfit)
    }

    /// Whether `package_id` may be the standby package of the instance `alias` now: the game root of
    /// the game and the server the policy names for it, then the package and the packages its
    /// chain runs before it, each read as a run reads it.
    fn standby_fit(
        &self,
        alias: &str,
        package_id: &str,
    ) -> Result<Result<(), StandbyUnfit>, RequestFailure> {
        let identity = self
            .standby_identity(alias)
            .map_err(RequestFailure::poison_without_terminal)?;
        let Some((game, server)) = identity else {
            return Ok(Err(StandbyUnfit::new(
                StandbyRefusal::new(StandbyProblem::GameUnknown, package_id),
                None,
            )));
        };
        let files = match self.read_standby_files(&game) {
            Ok(Some(files)) => files,
            read => {
                return Ok(Err(StandbyUnfit::new(
                    StandbyRefusal::new(StandbyProblem::RootUnreadable, package_id),
                    read.err().map(|failure| failure.outcome(Some(&game))),
                )));
            }
        };
        if let Some(refusal) =
            standby_registration_refusal(&files.root.registry, &server, package_id)
        {
            return Ok(Err(StandbyUnfit::new(refusal, None)));
        }
        let deadline = Instant::now() + JUDGEMENT_BUDGET;
        let prepared = match self.read_standby_layer(alias, &files.root, package_id, deadline)? {
            Ok(prepared) => prepared,
            Err(unfit) => return Ok(Err(unfit)),
        };
        let layers = match self.resolve_prerequisite_chain(alias, &prepared, false, || Ok(deadline))
        {
            Ok(layers) => layers,
            Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                return Err(failure);
            }
            Err(failure) => {
                return Ok(Err(StandbyUnfit::new(
                    StandbyRefusal::new(StandbyProblem::PackageUnreadable, package_id),
                    Some(failure.error.outcome()),
                )));
            }
        };
        self.judge_standby(alias, &server, &prepared, &layers, &files, deadline)
    }

    /// The kernel's rule on `prepared`, whose chain runs `layers` before it, with the game root
    /// `files` and its return-home package of `server`, which is read here unless the chain holds
    /// it.
    fn judge_standby(
        &self,
        alias: &str,
        server: &str,
        prepared: &PreparedContainedTask,
        layers: &[PreparedContainedTask],
        files: &StandbyFiles,
        deadline: Instant,
    ) -> Result<Result<(), StandbyUnfit>, RequestFailure> {
        let home_id = files.root.registry.return_home_package(server);
        let held = home_id.and_then(|home_id| {
            std::iter::once(prepared)
                .chain(layers)
                .find(|package| package.package_label() == home_id)
        });
        let read = match (held, home_id) {
            (None, Some(home_id)) => {
                match self.read_standby_layer(alias, &files.root, home_id, deadline)? {
                    Ok(home) => Some(home),
                    Err(unfit) => return Ok(Err(unfit)),
                }
            }
            _ => None,
        };
        let refusal = prepared.standby_refusal(
            layers,
            &StandbyRoot {
                server,
                registry: &files.root.registry,
                pages: files.root.pages.as_ref(),
                navigation: files.root.navigation.as_ref(),
                schedule: files.schedule.as_ref(),
                catalog: files.catalog.as_ref(),
                return_home: held.or(read.as_ref()),
            },
        );
        Ok(match refusal {
            Some(refusal) => Err(StandbyUnfit::new(refusal, None)),
            None => Ok(()),
        })
    }

    /// The second time the rule is asked: the run of `prepared`, the standby package of the instance
    /// `alias`, whose chain runs `layers` before it, in its preparation, before anything reaches the
    /// device. A package that may not be run now is refused, `judgement` holding why; the refusal is
    /// the idle action's to tell (`HostShared::carry_out_standby`), so the run records no failure
    /// of its own.
    pub(super) fn judge_standby_run(
        &self,
        alias: &str,
        prepared: &PreparedContainedTask,
        layers: &[PreparedContainedTask],
        judgement: &StandbyJudgement,
        deadline: Instant,
    ) -> Result<(), RequestFailure> {
        let refusal = match self.read_standby_files(prepared.game()) {
            Ok(Some(files)) => {
                match self.judge_standby(
                    alias,
                    prepared.server(),
                    prepared,
                    layers,
                    &files,
                    deadline,
                )? {
                    Ok(()) => return Ok(()),
                    Err(unfit) => unfit.refusal,
                }
            }
            Ok(None) => {
                StandbyRefusal::new(StandbyProblem::RootUnreadable, prepared.package_label())
            }
            Err(failure) => {
                self.record_standard_pack_read(failure.outcome(Some(prepared.game())))
                    .map_err(RequestFailure::poison_without_terminal)?;
                StandbyRefusal::new(StandbyProblem::RootUnreadable, prepared.package_label())
            }
        };
        judgement.refuse(refusal);
        Err(RequestFailure::request(
            RuntimeHostError::request(
                HostCode::StartupPackageAdmissionFailed,
                HostLocation::RunStartupPackage,
                RuntimeErrorCode::PackageInvalid,
            ),
            RuntimeReceiptState::Denied,
            None,
        ))
    }

    /// Where the standby package `package_id` of an instance of `identity` (its game and server)
    /// is, read as its rest runs it: the request of its run, whose response deadline is
    /// `response_deadline_ms`, or why it is not run: no game is known, the root does not read (its
    /// own outcome recorded, as the return-home package's is), or the root lists or registers it
    /// for the server no longer.
    pub(super) fn standby_request(
        &self,
        identity: Option<&(String, String)>,
        package_id: &str,
        response_deadline_ms: u64,
    ) -> RuntimeHostResult<Result<ContainedTaskRequest, StandbyRefusal>> {
        let refused = |problem| Ok(Err(StandbyRefusal::new(problem, package_id)));
        let Some((game, server)) = identity else {
            return refused(StandbyProblem::GameUnknown);
        };
        let root = match self.read_standby_files(game) {
            Ok(Some(files)) => files.root,
            Ok(None) => return refused(StandbyProblem::RootUnreadable),
            Err(failure) => {
                self.record_standard_pack_read(failure.outcome(Some(game)))?;
                return refused(StandbyProblem::RootUnreadable);
            }
        };
        if let Some(refusal) = standby_registration_refusal(&root.registry, server, package_id) {
            return Ok(Err(refusal));
        }
        let Some(entry) = root.registry.get(package_id) else {
            return refused(StandbyProblem::NotInstalled);
        };
        let path = root.directory.join(&entry.directory);
        ContainedTaskRequest::new(path.to_string_lossy())
            .and_then(|request| request.with_response_deadline_ms(response_deadline_ms))
            .map(Ok)
            .map_err(|error| {
                RuntimeHostError::relayed_request(
                    error.code().as_str(),
                    IdleLocation::Action.as_str(),
                    RuntimeErrorCode::InvalidRequest,
                )
            })
    }

    /// The game and the server the policy names for the instance `alias`, as the idle check reads
    /// them; none when it names none.
    fn standby_identity(&self, alias: &str) -> RuntimeHostResult<Option<(String, String)>> {
        #[cfg(test)]
        if let Some(given) = lock(
            &self.standby_identities_for_test,
            ConfigHostLocation::ConfigureSettings,
        )?
        .get(alias)
        {
            return Ok(Some(given.clone()));
        }
        Ok(
            lock(&self.policy_inputs, ConfigHostLocation::ConfigureSettings)?
                .as_ref()
                .and_then(|inputs| {
                    inputs
                        .instance_identities()
                        .find(|identity| identity.instance_id == alias)
                        .map(|identity| {
                            (identity.game_id.to_owned(), identity.server_id.to_owned())
                        })
                }),
        )
    }

    /// The game root of `game` with the two files that register what its packages consume and produce
    /// and which of them run as business, read now; `None` without a standard-pack root or a root of
    /// the game.
    fn read_standby_files(&self, game: &str) -> Result<Option<StandbyFiles>, RootFailure> {
        let Some(root) = self.standard_packs.root() else {
            return Ok(None);
        };
        let directory = root.join(game);
        let Some(root) = read_game_root(&directory, game)? else {
            return Ok(None);
        };
        let invalid = |file: &str, issue: StandardPackRootIssue| RootFailure::Invalid {
            path: directory.join(file),
            issue,
        };
        let schedule = read_root_file(&directory.join(STANDARD_PACK_SCHEDULE_FILE))?
            .map(|bytes| parse_standard_pack_schedule(&bytes))
            .transpose()
            .map_err(|issue| invalid(STANDARD_PACK_SCHEDULE_FILE, issue))?;
        let catalog = match read_root_file(&directory.join(STANDARD_PACK_CATALOG_FILE))? {
            None => None,
            Some(bytes) => match parse_standard_pack_catalog_alone(&bytes, game) {
                Ok(catalog) => Some(catalog),
                Err(issues) => match issues.into_iter().next() {
                    Some(issue) => return Err(invalid(STANDARD_PACK_CATALOG_FILE, issue)),
                    None => None,
                },
            },
        };
        Ok(Some(StandbyFiles {
            root,
            schedule,
            catalog,
        }))
    }

    /// The package `package_id` of the game root `root`, admitted as a run of the instance `alias`
    /// admits it; `package_unreadable` with its refusal when it is not.
    fn read_standby_layer(
        &self,
        alias: &str,
        root: &GameRoot,
        package_id: &str,
        deadline: Instant,
    ) -> Result<StandbyRead, RequestFailure> {
        let unreadable = |cause: Option<Outcome>| {
            StandbyUnfit::new(
                StandbyRefusal::new(StandbyProblem::PackageUnreadable, package_id),
                cause,
            )
        };
        let Some(entry) = root.registry.get(package_id) else {
            return Ok(Err(unreadable(None)));
        };
        let path = root.directory.join(&entry.directory);
        let Ok(request) = ContainedTaskRequest::new(path.to_string_lossy()) else {
            return Ok(Err(unreadable(None)));
        };
        let templates = self
            .instance_templates(alias)
            .map_err(RequestFailure::poison_without_terminal)?;
        match prepare_contained_task(
            alias,
            &request,
            self.execution()?.vision_provider(),
            deadline,
            &templates,
        ) {
            Ok(prepared) => Ok(Ok(prepared)),
            Err(failure) if failure.poison_runtime || failure.error.is_fatal() => Err(failure),
            Err(failure) => Ok(Err(unreadable(Some(failure.error.outcome())))),
        }
    }
}

#[cfg(test)]
impl RuntimeHost {
    /// Tests: the game and the server the policy names, by alias, for the judgement of a standby
    /// package an instruction names, on a host started without policy inputs.
    pub(crate) fn give_standby_identities_for_test(
        &self,
        identities: BTreeMap<String, (String, String)>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(IdleLocation::Check)?;
        *lock(&shared.standby_identities_for_test, IdleLocation::Check)? = identities;
        Ok(())
    }

    /// Tests: the standby package in effect for `alias`, and how often its device was acted on
    /// since the start.
    pub(crate) fn standby_for_test(&self, alias: &str) -> RuntimeHostResult<(Option<String>, u64)> {
        let shared = self.shared_ref(IdleLocation::Check)?;
        let instance_id = shared
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        Ok((
            shared.standby_package_in_effect(instance_id)?,
            shared.device_acts(instance_id)?,
        ))
    }
}

// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 standby (since 0.12.193; `contracts/runtime-config.md`, "The standby package"):
//! the packages a person may name as an application's standby package, as the Lab's row `standby`
//! lists them, read offline from the game root the Runtime reads. Only the packages the root
//! registers with the use `standby` for the application's server are read, never the others; each is
//! judged by the kernel's one judgement, the one the Runtime refuses a package by as an instruction
//! names it ([`PreparedContainedTask::judge_standby_offline`]). Nothing is written and no recognition
//! model is opened, so whether a model a package needs is installed is not told here.

use crate::package_directory::PACK_DEADLINE;
use crate::standard_pack_check::{CHECK_LABEL, root_issue_outcome};
use actingcommand_contract::outcome::{IoOp, Outcome};
use actingcommand_contract::{
    RuntimeErrorCode, STANDARD_PACK_BUNDLE_FILE, STANDARD_PACK_CATALOG_FILE,
    STANDARD_PACK_DISPLAY_LAYOUT_FILE, STANDARD_PACK_INTERRUPTS_FILE,
    STANDARD_PACK_NAVIGATION_FILE, STANDARD_PACK_PAGES_FILE, STANDARD_PACK_SCHEDULE_FILE,
    StandardPackCatalog, StandardPackRoot, StandardPackRootBytes, StandardPackRootIssue,
    StandardPackSchedule, parse_standard_pack_catalog_alone, parse_standard_pack_schedule,
    read_standard_pack_root,
};
use actingcommand_execution_kernel::{
    PreparedContainedTask, StandbyJudged, StandbyProblem, StandbyRoot,
};
use actingcommand_policy::StandardPackBinding;
use serde_json::{Map, Value};
use std::fs;
use std::io;
use std::path::Path;
use std::time::Instant;

/// The registered standby packages of one game root for one server, each judged.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StandbyPackages {
    /// Why none can be listed: the application's game is not known, or its game root does not read.
    pub problem: Option<StandbyProblem>,
    /// Those a person may name, in byte order: `{package_id, title?, timeout_ms}`, the title as the
    /// game's `pack-catalog.json` writes it, the time one run may take by the package's own control.
    pub fit: Vec<Value>,
    /// The others: the same members and `standby_problem`, with `page_id`, `pool_id` and
    /// `blocking_package_id` where the rule names them.
    pub unfit: Vec<Value>,
    /// The failures of the files and packages that did not read.
    pub warnings: Vec<Outcome>,
}

impl StandbyPackages {
    /// None can be listed: `problem`, with the failure beneath it.
    fn untold(problem: StandbyProblem, cause: Option<Outcome>) -> Self {
        Self {
            problem: Some(problem),
            warnings: cause.into_iter().collect(),
            ..Self::default()
        }
    }
}

/// The registered standby packages of the game and the server `binding` names, below the
/// standard-pack root `packs`.
pub fn standby_packages(
    packs: Option<&Path>,
    binding: Option<&StandardPackBinding>,
) -> StandbyPackages {
    let Some(binding) = binding else {
        return StandbyPackages::untold(StandbyProblem::GameUnknown, None);
    };
    let Some(packs) = packs else {
        return StandbyPackages::untold(StandbyProblem::RootUnreadable, None);
    };
    let directory = packs.join(&binding.game_id);
    let files = match StandbyFiles::read(&directory, &binding.game_id) {
        Ok(Some(files)) => files,
        read => return StandbyPackages::untold(StandbyProblem::RootUnreadable, read.err()),
    };
    let root = StandbyRoot {
        server: &binding.server_id,
        registry: &files.root.registry,
        pages: files.root.pages.as_ref(),
        navigation: files.root.navigation.as_ref(),
        schedule: files.schedule.as_ref(),
        catalog: files.catalog.as_ref(),
        return_home: None,
    };
    let mut listed = StandbyPackages::default();
    for package_id in root.registry.standby_packages(root.server) {
        let judged = PreparedContainedTask::judge_standby_offline(
            CHECK_LABEL,
            &directory,
            package_id,
            &root,
            Instant::now() + PACK_DEADLINE,
        );
        let row = row(package_id, &judged, files.catalog.as_ref());
        if judged.refusal.is_some() {
            listed.unfit.push(row);
        } else {
            listed.fit.push(row);
        }
        if let Some(cause) = judged.cause {
            // The package that did not read: this one, or one its judgement reads beside it.
            let unread = judged
                .refusal
                .as_ref()
                .and_then(|refusal| root.registry.get(&refusal.package_id));
            let failed = Outcome::new(RuntimeErrorCode::PackageInvalid).caused_by(cause);
            listed.warnings.push(match unread {
                Some(entry) => failed.path(directory.join(&entry.directory)),
                None => failed,
            });
        }
    }
    listed
}

/// One package's row.
fn row(package_id: &str, judged: &StandbyJudged, catalog: Option<&StandardPackCatalog>) -> Value {
    let mut row = Map::new();
    row.insert("package_id".to_owned(), Value::from(package_id));
    if let Some(title) = catalog
        .and_then(|catalog| catalog.entry(package_id))
        .and_then(|entry| entry.display.as_ref())
        .and_then(|display| display.get("title"))
    {
        row.insert("title".to_owned(), title.clone());
    }
    if let Some(timeout_ms) = judged.timeout_ms {
        row.insert("timeout_ms".to_owned(), Value::from(timeout_ms));
    }
    if let Some(refusal) = &judged.refusal {
        row.insert(
            "standby_problem".to_owned(),
            Value::from(refusal.problem.as_str()),
        );
        for (member, value) in [("page_id", &refusal.page_id), ("pool_id", &refusal.pool_id)] {
            if let Some(value) = value {
                row.insert(member.to_owned(), Value::from(value.as_str()));
            }
        }
        if refusal.package_id != package_id {
            row.insert(
                "blocking_package_id".to_owned(),
                Value::from(refusal.package_id.as_str()),
            );
        }
    }
    Value::Object(row)
}

/// What the judgement asks of a game root beside its packages, read as the Runtime reads it.
struct StandbyFiles {
    root: StandardPackRoot,
    schedule: Option<StandardPackSchedule>,
    catalog: Option<StandardPackCatalog>,
}

impl StandbyFiles {
    /// The files of the game root at `directory`; `None` where there is no root of the game.
    fn read(directory: &Path, game: &str) -> Result<Option<Self>, Outcome> {
        let invalid = |file: &str, issue: &StandardPackRootIssue| {
            root_issue_outcome(game, &directory.join(file), issue)
        };
        let bundle = root_file(directory, STANDARD_PACK_BUNDLE_FILE)?;
        let pages = root_file(directory, STANDARD_PACK_PAGES_FILE)?;
        let interrupts = root_file(directory, STANDARD_PACK_INTERRUPTS_FILE)?;
        let navigation = root_file(directory, STANDARD_PACK_NAVIGATION_FILE)?;
        let display_layout = root_file(directory, STANDARD_PACK_DISPLAY_LAYOUT_FILE)?;
        let read = read_standard_pack_root(
            StandardPackRootBytes {
                bundle: bundle.as_deref(),
                pages: pages.as_deref(),
                interrupts: interrupts.as_deref(),
                navigation: navigation.as_deref(),
                tables: false,
                display_layout: display_layout.as_deref(),
            },
            game,
        )
        .map_err(|issue| invalid(issue.file, &issue))?;
        let Some(root) = read else {
            return Ok(None);
        };
        let schedule = root_file(directory, STANDARD_PACK_SCHEDULE_FILE)?
            .map(|bytes| parse_standard_pack_schedule(&bytes))
            .transpose()
            .map_err(|issue| invalid(STANDARD_PACK_SCHEDULE_FILE, &issue))?;
        let catalog = match root_file(directory, STANDARD_PACK_CATALOG_FILE)? {
            None => None,
            Some(bytes) => match parse_standard_pack_catalog_alone(&bytes, game) {
                Ok(catalog) => Some(catalog),
                Err(issues) => match issues.first() {
                    Some(issue) => return Err(invalid(STANDARD_PACK_CATALOG_FILE, issue)),
                    None => None,
                },
            },
        };
        Ok(Some(Self {
            root,
            schedule,
            catalog,
        }))
    }
}

/// The bytes of the root file `file` in `directory`; `None` when it does not exist.
fn root_file(directory: &Path, file: &str) -> Result<Option<Vec<u8>>, Outcome> {
    let path = directory.join(file);
    match fs::read(&path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Outcome::new(RuntimeErrorCode::PackageInvalid)
            .path(&path)
            .caused_by(Outcome::from_io_error(&error, IoOp::Read))),
    }
}

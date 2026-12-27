// SPDX-License-Identifier: AGPL-3.0-only

//! External runners L2 (`contracts/install-cli.md`, "Knowing a program by its folder";
//! `contracts/external-runner-declaration.md`, "The second version"): which program is in a folder, by
//! the declarations there are, and the read-only rescue row `external-runner inspect <folder>`, which
//! says so before anything is registered. Nothing is written, fetched or run.
//!
//! - **Where a declaration is looked for** ([`Search`]). The one `--declaration` names, and then no
//!   other; without it every declaration on the shelves ([`shelves`], the one place that says which
//!   folders those are): a folder that holds hosts, each in a folder of its own with its declaration
//!   beside it ([`DECLARATION_FILE`]). There is one shelf now, [`HOSTS_FOLDER`] beside the program's own
//!   folder; a slice that installs hosts adds its own there and to [`Source`].
//! - **Which one it is** ([`Search::recognised`]): a declaration of the second version knows its program
//!   by the files of `detect`. None that does is `runner_not_recognised`, more than one
//!   `runner_kind_ambiguous`: no order says which was meant, so nothing is guessed. One of the first
//!   version does not say how to know its program (`no_detect`), and one that does not read is named
//!   with its failure, among the answer's `declarations` and linked to a refusal, since it may have been
//!   the one.
//! - **The row** answers what a person is asked to agree to: the kind and the version found, whether it
//!   is in the range its host serves, the declaration's answer about the adb server as it is written,
//!   the other folders the declaration uses, whether the folder is a copy another runner has already
//!   (`in_use`, beside a refusal too), and `registration`, the answer an `external-runner add --plan` of
//!   the same words gives of the entry. What that `add` would refuse of the entry is `add_refused` and
//!   refuses nothing here; check-config, and the Runtime, judge only the `add`.

use super::external_runner::{self, CONFIG};
use super::files;
use super::runner_declaration::{Declaration, not_recognised};
use super::runner_edit::{self, Asked};
use crate::cli_line::{self, Exit};
use crate::codes::{InstallLocation, InstallRefusal};
use crate::rescue::Context;
use actingcommand_contract::outcome::{CauseRelation, Detail, IoOp, Outcome};
use actingcommand_lab_ops::core_reads::Params;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// The row.
pub(crate) const ROW: &str = "external-runner inspect";
/// The folder beside a program's own that holds hosts, each in a folder of its own.
pub(crate) const HOSTS_FOLDER: &str = "runner-hosts";
/// The declaration's file name in the folder of its host.
pub(crate) const DECLARATION_FILE: &str = "external-runner.json";

/// How a declaration was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    /// The caller named it.
    Given,
    /// It is on the shelf beside the program's own folder.
    BesideProgram,
}

impl Source {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Given => "given",
            Self::BesideProgram => "beside_program",
        }
    }
}

/// A folder that holds hosts, and how a declaration found there was found.
struct Shelf {
    source: Source,
    folder: PathBuf,
}

/// The shelves looked through for the program in `home`, in their order (module documentation).
fn shelves(home: &Path) -> Vec<Shelf> {
    let beside = home.parent().map(|around| Shelf {
        source: Source::BesideProgram,
        folder: around.join(HOSTS_FOLDER),
    });
    beside.into_iter().collect()
}

/// The declarations on the shelf `folder`, by path: that of each folder in it that has one. None for a
/// shelf that is not there; one that cannot be listed is the operating system's failure.
fn declarations_on(folder: &Path) -> Result<Vec<PathBuf>, Outcome> {
    let unlisted = |error: &std::io::Error| files::os_failure(folder, error, IoOp::ReadDir);
    let hosts = match std::fs::read_dir(folder) {
        Ok(hosts) => hosts,
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(Vec::new());
        }
        Err(error) => return Err(unlisted(&error)),
    };
    let mut found = Vec::new();
    for host in hosts {
        let declaration = host
            .map_err(|error| unlisted(&error))?
            .path()
            .join(DECLARATION_FILE);
        if declaration.is_file() {
            found.push(declaration);
        }
    }
    found.sort();
    Ok(found)
}

/// One declaration looked at for a program.
struct Looked {
    source: Source,
    path: PathBuf,
    /// The declaration, or why it does not read.
    read: Result<Declaration, Outcome>,
    /// The place in its `detect` of the first file that is not there.
    missing: Option<usize>,
}

impl Looked {
    /// `declaration` for the program in `home`.
    fn at(source: Source, declaration: Declaration, home: &Path) -> Result<Self, Outcome> {
        let missing = match &declaration.second {
            Some(second) => second.missing_in(home)?,
            None => None,
        };
        Ok(Self {
            source,
            path: declaration.path.clone(),
            read: Ok(declaration),
            missing,
        })
    }

    /// The declaration, when it knows the program.
    fn recognises(&self) -> Option<&Declaration> {
        let declaration = self.read.as_ref().ok()?;
        (declaration.second.is_some() && self.missing.is_none()).then_some(declaration)
    }

    /// The row an answer has for it: `{path, source, id, state, missing?, cause?}`, `state`
    /// `recognised`, `file_missing` (`missing` the file of `detect` that is not there), `no_detect` or
    /// `unread` (`cause`).
    fn row(&self) -> Value {
        let mut row = json!({
            "path": files::plain(&self.path),
            "source": self.source.as_str(),
            "id": self.read.as_ref().ok().map(|declaration| declaration.id.as_str()),
        });
        let state = match (&self.read, self.missing) {
            (Err(unread), _) => {
                row["cause"] = cli_line::outcome_value(unread, detail());
                "unread"
            }
            (Ok(declaration), Some(at)) => {
                let second = declaration.second.as_ref();
                row["missing"] = json!(second.and_then(|second| second.detected(at)));
                "file_missing"
            }
            (Ok(declaration), None) if declaration.second.is_none() => "no_detect",
            (Ok(_), None) => "recognised",
        };
        row["state"] = json!(state);
        row
    }
}

/// The declarations looked at for the program in a folder (module documentation).
pub(crate) struct Search {
    command: InstallLocation,
    home: PathBuf,
    /// The shelves looked through; none when the caller named the declaration.
    shelves: Vec<PathBuf>,
    looked: Vec<Looked>,
}

impl Search {
    /// Looks for the row `command` at the declaration `given`, which must read, or without one at every
    /// one on the shelves of the folder `home`.
    pub(crate) fn of(
        command: InstallLocation,
        home: &Path,
        given: Option<&Path>,
    ) -> Result<Self, Outcome> {
        let mut search = Self {
            command,
            home: home.to_path_buf(),
            shelves: Vec::new(),
            looked: Vec::new(),
        };
        if let Some(path) = given {
            let declaration = Declaration::read(command, path)?;
            let looked = Looked::at(Source::Given, declaration, home)?;
            search.looked.push(looked);
            return Ok(search);
        }
        for shelf in shelves(home) {
            for path in declarations_on(&shelf.folder)? {
                search.looked.push(match Declaration::read(command, &path) {
                    Ok(declaration) => Looked::at(shelf.source, declaration, home)?,
                    Err(unread) => Looked {
                        source: shelf.source,
                        path,
                        read: Err(unread),
                        missing: None,
                    },
                });
            }
            search.shelves.push(shelf.folder);
        }
        Ok(search)
    }

    /// The one declaration that knows the program, and how it was found; refused `runner_not_recognised`
    /// (`path` the folder, `count` the declarations looked at, `json_pointer` the item of `detect` that
    /// is not there of one the caller named) or `runner_kind_ambiguous` (`path`, `count` how many do),
    /// each declaration that does not read linked to it.
    pub(crate) fn recognised(&self) -> Result<(&Declaration, Source), Outcome> {
        let knowing = self
            .looked
            .iter()
            .filter_map(|looked| Some((looked.recognises()?, looked.source)))
            .collect::<Vec<_>>();
        let refused = match knowing.as_slice() {
            [one] => return Ok(*one),
            [] => {
                let refused = not_recognised(self.command, &self.home, self.looked.len());
                let missing = self
                    .looked
                    .iter()
                    .find(|looked| looked.source == Source::Given)
                    .and_then(|looked| looked.missing);
                match missing {
                    Some(at) => refused.json_pointer(format!("/detect/{at}")),
                    None => refused,
                }
            }
            several => super::refusal(self.command, InstallRefusal::RunnerKindAmbiguous)
                .path(files::plain(&self.home))
                .count(several.len()),
        };
        Err(self
            .looked
            .iter()
            .filter_map(|looked| looked.read.as_ref().err())
            .fold(refused, |refused, unread| {
                refused.link(CauseRelation::Related, unread.clone())
            }))
    }

    /// What an answer says of the search: `declarations`, a row for each looked at ([`Looked::row`]),
    /// and `searched`, the shelves looked through.
    pub(crate) fn members(&self) -> Map<String, Value> {
        let shelves = self.shelves.iter().map(|shelf| files::plain(shelf));
        let mut members = Map::new();
        members.insert(
            "declarations".to_owned(),
            self.looked.iter().map(Looked::row).collect(),
        );
        members.insert("searched".to_owned(), shelves.collect());
        members
    }
}

/// How much of an outcome an answer shows.
fn detail() -> Detail {
    cli_line::detail().unwrap_or(Detail::Full)
}

/// What an answer says of the program in `home` that `declaration`, found as `source` says, knows:
/// `declaration` `{path, source}`, `version` ([`super::runner_version::Versions::of_program`], `null`
/// when the declaration names no versions) and `adb_server`. Nothing for a declaration of the first
/// version, which says none of it.
pub(crate) fn said_of(
    declaration: &Declaration,
    source: Source,
    home: &Path,
) -> Map<String, Value> {
    let Some(second) = &declaration.second else {
        return Map::new();
    };
    let versions = second.versions.as_ref();
    cli_line::members(
        json!({
            "declaration": {
                "path": files::plain(&declaration.path),
                "source": source.as_str(),
            },
            "version": versions.map(|versions| versions.of_program(home)),
            "adb_server": second.adb_server,
        }),
        "declaration",
    )
}

/// The row against the candidate configuration `file`: no root and no Runtime is read.
pub(crate) fn against_candidate(params: Params<'_>, file: &Path) -> Exit {
    answered(inspect(file, None, params))
}

/// The row on the root's configuration.
pub(crate) fn row(context: &Context<'_>, params: Params<'_>) -> Exit {
    answered(inspect(&context.location.config, Some(context), params))
}

fn answered(answer: Result<Exit, Outcome>) -> Exit {
    answer.unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// `external-runner inspect <folder>` (module documentation), beside the runners the configuration `file`
/// registers.
fn inspect(
    file: &Path,
    context: Option<&Context<'_>>,
    params: Params<'_>,
) -> Result<Exit, Outcome> {
    const INSPECT: InstallLocation = InstallLocation::ExternalRunnerInspect;
    let (asked, home) = Asked::to_inspect(params)?;
    let live = files::read_all(file).map_err(|cause| {
        super::refusal(INSPECT, InstallRefusal::ConfigUnreadable)
            .path(file)
            .caused_by(cause)
    })?;
    let (document, runners) = external_runner::decode(file, &live, INSPECT)?;
    asked.refuse_unknown_application(&document)?;
    let mut warnings = Vec::new();
    let sha256 = format!("sha256:{}", files::sha256_bytes(&live));
    let in_effect = external_runner::read_in_effect(context, &sha256, &mut warnings).file;

    // Said whether or not the program is recognised: whose copy the folder is, and what was looked at.
    let mut members = Map::new();
    members.insert("home".to_owned(), json!(files::plain(&home)));
    let in_use = runners.holder_of(&home).map(|copy| {
        json!({
            "path": copy.folder.to_string_lossy(),
            "external_runner": copy.runner.id,
            "alias": copy.runner.instance,
        })
    });
    members.insert("in_use".to_owned(), json!(in_use));
    let search = Search::of(INSPECT, &home, asked.declaration())?;
    members.extend(search.members());
    members.insert(
        CONFIG.to_owned(),
        external_runner::file_member(file, &sha256, in_effect),
    );
    external_runner::with_warnings(&mut members, &warnings);
    let (declaration, source) = match search.recognised() {
        Ok(recognised) => recognised,
        Err(refused) => return Ok(cli_line::receipt(members, &refused, true)),
    };

    members.insert("kind".to_owned(), json!(asked.kind_of(&declaration.id)));
    members.insert("label".to_owned(), json!(declaration.label()));
    let said = said_of(declaration, source, &home);
    members.extend(said.clone());
    members.insert(
        "folders".to_owned(),
        declaration.folder_rows(asked.folders())?,
    );
    let (registration, refused) =
        match runner_edit::registration(&asked, declaration, &said, &runners) {
            Ok(composed) => (Value::Object(composed.members), composed.refused),
            Err(refused) => (Value::Null, Some(refused)),
        };
    members.insert("registration".to_owned(), registration);
    let refused = refused.map(|refused| cli_line::outcome_value(&refused, detail()));
    members.insert("add_refused".to_owned(), json!(refused));
    Ok(cli_line::success(
        members,
        &super::done(INSPECT).path(file).installation_changed(false),
    ))
}

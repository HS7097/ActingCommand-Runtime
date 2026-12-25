// SPDX-License-Identifier: AGPL-3.0-only

//! The coordinator's rulings of 12-25 on the unknown screen, items 1, 15 and 20: the Tools' side of
//! the member `unknown_screen` of a game root's `interrupts.json`. The one structure check of the
//! root has already held it to its own rules; what is left needs the recognition pack's name
//! normalization and the packages themselves. `actinglab standard-pack check` (and so the checks
//! after the installer's `place`) and `package bundle` (and so `resource verify`, `standard-pack
//! build` and `standard-pack adopt`) run it after the cross-check, once every package of the root
//! was admitted.
//!
//! - Every word, normalized as the names OCR reads are ([`normalize_name`], without confusions, as
//!   a located text's names are), says something, stands once in its list and in one list only: a
//!   screen's text is compared with it so.
//! - Every feature package `pages.json` names has the targets the member names, of their kinds, and
//!   its base holds the positions ([`check_standard_pack_unknown_screen_references`]). Each is read
//!   once more by the Runtime's metadata reader
//!   ([`PreparedContainedTask::describe_unknown_screen_path`]).
//!
//! A problem refuses the root as every other problem of `interrupts.json` does
//! (`standard_pack_root_invalid`): the file is the Runtime's own, and a run that relied on a target
//! no package has would find it out on the device.
//!
//! The coordinator's rulings of 12-25 on the unknown screen, item 20, the offline trial
//! (`unknown-screen probe`, `actingcommand_lab`): [`read_unknown_screen_root`] reads the member of
//! one game root and [`UnknownScreenRoot::admit`] the feature package of one server, held to its part
//! as a run's admission holds it. Of the root it reads the registry, the page list and
//! `interrupts.json` alone.

use crate::package_directory::PACK_DEADLINE;
use crate::standard_pack_check::{
    CHECK_LABEL, RECOGNIZE_ONLY, navigation_package_invalid, read_bounded, root_invalid,
};
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{
    LabError, LabResult, NavigationProblem, NavigationRole, RuntimeErrorCode,
    STANDARD_PACK_BUNDLE_FILE, STANDARD_PACK_INTERRUPTS_FILE, STANDARD_PACK_PAGES_FILE,
    StandardPackProblem, StandardPackRoot, StandardPackRootBytes, StandardPackRootIssue,
    StandardPackUnknownScreen, check_standard_pack_unknown_screen_references,
    read_standard_pack_root,
};
use actingcommand_execution_kernel::{
    ExternallyVerifiedBundle, PreparedContainedTask, canonical_page_anchor,
};
use actingcommand_recognition_pack::{RecognitionTarget, VisionProvider, normalize_name};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// The problems of the member `unknown_screen` of the game root `root`, whose registry entry's
/// directory lies at `pack_directory`: its words' once normalized, then its references', each in
/// the member's order; empty for a root whose `interrupts.json` has no such member, of which
/// nothing is read.
pub(crate) fn unknown_screen_issues(
    root: &StandardPackRoot,
    pack_directory: &dyn Fn(&str) -> PathBuf,
) -> LabResult<Vec<StandardPackRootIssue>> {
    let Some(declared) = root
        .interrupts
        .as_ref()
        .and_then(|interrupts| interrupts.unknown_screen.as_ref())
    else {
        return Ok(Vec::new());
    };
    let mut issues = normalized_word_issues(declared);
    let mut features = Vec::new();
    for package_id in root.pages.iter().flat_map(|pages| pages.features.iter()) {
        // The root reader holds every feature package to the registry; one the registry does not
        // list is the caller's error, never a target left unjudged.
        let entry = root.registry.get(package_id).ok_or_else(|| {
            LabError::package_invalid(format!(
                "pages.json names the feature package {package_id}, which bundle.json does not \
                 list"
            ))
        })?;
        let path = pack_directory(&entry.directory);
        let package = PreparedContainedTask::describe_unknown_screen_path(
            CHECK_LABEL,
            &path,
            Instant::now() + PACK_DEADLINE,
        )
        .map_err(|error| LabError::package_invalid(format!("{}: {error}", path.display())))?;
        features.push(package);
    }
    issues.extend(check_standard_pack_unknown_screen_references(
        declared, &features,
    ));
    Ok(issues)
}

/// The problems of the words of `declared` once normalized, the close words' then the choice
/// words': one that normalizes to nothing (`unknown_screen_word_blank`), one equal to an earlier
/// word of its list (`unknown_screen_word_duplicate`) and a choice word equal to a close word
/// (`unknown_screen_word_conflict`), each at the word.
fn normalized_word_issues(declared: &StandardPackUnknownScreen) -> Vec<StandardPackRootIssue> {
    let confusions = BTreeMap::new();
    // Each normalized word with the list it was first met in.
    let mut met = BTreeMap::<String, &str>::new();
    let mut issues = Vec::new();
    for (list, words) in [
        ("close_words", &declared.close_words),
        ("choice_words", &declared.choice_words),
    ] {
        for (index, word) in words.iter().enumerate() {
            let problem = match normalize_name(word, &confusions) {
                None => StandardPackProblem::UnknownScreenWordBlank,
                Some(normalized) => match met.get(&normalized) {
                    None => {
                        met.insert(normalized, list);
                        continue;
                    }
                    Some(first) if *first == list => {
                        StandardPackProblem::UnknownScreenWordDuplicate
                    }
                    Some(_) => StandardPackProblem::UnknownScreenWordConflict,
                },
            };
            issues.push(StandardPackRootIssue {
                file: STANDARD_PACK_INTERRUPTS_FILE,
                problem,
                pointer: format!("/unknown_screen/{list}/{index}"),
            });
        }
    }
    issues
}

/// What the offline trial of a saved frame reads of a game root, for one of its servers.
#[derive(Debug, Clone)]
pub struct UnknownScreenRoot {
    pub game: String,
    pub server: String,
    /// The server's feature package, a package of `pages.json`'s `features`.
    pub package_id: String,
    pub declared: StandardPackUnknownScreen,
    /// The feature package's directory.
    directory: PathBuf,
    /// The root's `interrupts.json`.
    interrupts: PathBuf,
    /// The pages of `pages.json`.
    pages: BTreeSet<String>,
}

/// The feature package of an [`UnknownScreenRoot`], admitted for its part, and the
/// `minimum_confidence` of the target `text_target` names in it.
pub struct UnknownScreenFeatures {
    pub package: PreparedContainedTask,
    pub minimum_confidence: f32,
}

/// The member `unknown_screen` of the game root `root`, a directory named as its game, and the
/// feature package of `server`. A root file its reader refuses, or a word that is another once
/// normalized, is `standard_pack_root_invalid`; a root without the member `package_invalid` naming
/// its `interrupts.json`; a page list without a feature package of the server
/// `package_bundle_navigation_package_invalid` (`features`, `server_missing`), naming the first it
/// lists.
pub fn read_unknown_screen_root(root: &Path, server: &str) -> LabResult<UnknownScreenRoot> {
    let root = std::path::absolute(root)
        .map_err(|error| LabError::usage(format!("{}: {error}", root.display())))?;
    let game = root
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            LabError::usage(format!("--root {} names no game directory", root.display()))
        })?
        .to_owned();
    let refused =
        |issue: &StandardPackRootIssue| root_invalid(&game, &root.join(issue.file), issue);
    let bundle = read_bounded(&root.join(STANDARD_PACK_BUNDLE_FILE))?;
    let pages = read_bounded(&root.join(STANDARD_PACK_PAGES_FILE))?;
    let interrupts = read_bounded(&root.join(STANDARD_PACK_INTERRUPTS_FILE))?;
    let read = read_standard_pack_root(
        StandardPackRootBytes {
            bundle: bundle.as_deref(),
            pages: pages.as_deref(),
            interrupts: interrupts.as_deref(),
            ..StandardPackRootBytes::default()
        },
        &game,
    )
    .map_err(|issue| refused(&issue))?
    .ok_or_else(|| {
        refused(&StandardPackRootIssue {
            file: STANDARD_PACK_BUNDLE_FILE,
            problem: StandardPackProblem::BundleMissing,
            pointer: String::new(),
        })
    })?;
    let interrupts = root.join(STANDARD_PACK_INTERRUPTS_FILE);
    // The file's reader refuses `interrupts.json` without `pages.json`.
    let (Some(declared), Some(pages)) = (
        read.interrupts.and_then(|file| file.unknown_screen),
        read.pages,
    ) else {
        let outcome = Outcome::new(RuntimeErrorCode::PackageInvalid).path(&interrupts);
        return Err(LabError::package_invalid(format!(
            "{}: the game root declares no unknown_screen, so its runs do nothing by themselves \
             on a screen no page is recognised on",
            interrupts.display()
        ))
        .with_details(json!({"outcome": outcome.envelope(Detail::Full)})));
    };
    if let Some(issue) = normalized_word_issues(&declared).first() {
        return Err(refused(issue));
    }
    let entry = read
        .registry
        .for_server(&pages.features, server)
        .and_then(|package_id| Some((package_id, read.registry.get(package_id)?)));
    let Some((package_id, entry)) = entry else {
        return Err(navigation_package_invalid(
            pages.features.first().map_or("", String::as_str),
            NavigationRole::Features,
            NavigationProblem::ServerMissing,
            None,
        ));
    };
    Ok(UnknownScreenRoot {
        server: server.to_owned(),
        package_id: package_id.to_owned(),
        declared,
        directory: root.join(&entry.directory),
        interrupts,
        pages: pages.pages.iter().map(|page| page.id.clone()).collect(),
        game,
    })
}

impl UnknownScreenRoot {
    /// The server's feature package, its recognition reading by `vision_provider`, held to the
    /// targets the member names (`standard_pack_root_invalid`) and to its part as a run's admission
    /// holds it: a `recognize_only` package of the game and the server whose pages are exactly the
    /// listed pages (`package_bundle_navigation_package_invalid`, `features`, with the problem). The
    /// coordinator's rulings of 12-26 on the unknown screen, item 22: a `text_target` that is an OCR
    /// target but does not read the whole frame, not block by block, or merges the boxes of a line
    /// too far apart is not refused here. A run reads nothing by it
    /// ([`PreparedContainedTask::read_unknown_screen`]), and the trial's read answers the same.
    pub fn admit(
        &self,
        vision_provider: Arc<dyn VisionProvider>,
    ) -> LabResult<UnknownScreenFeatures> {
        let unfit = |problem, cause| {
            navigation_package_invalid(&self.package_id, NavigationRole::Features, problem, cause)
        };
        let targets = PreparedContainedTask::describe_unknown_screen_path(
            CHECK_LABEL,
            &self.directory,
            Instant::now() + PACK_DEADLINE,
        )
        .map_err(|error| unfit(NavigationProblem::AdmissionFailed, Some(error.outcome())))?;
        let issues = check_standard_pack_unknown_screen_references(&self.declared, &[targets]);
        let refused = issues.iter().find(|issue| {
            !matches!(
                issue.problem,
                StandardPackProblem::UnknownScreenTextNotFullFrame
                    | StandardPackProblem::UnknownScreenTextNotDetected
                    | StandardPackProblem::UnknownScreenTextMergeWide
            )
        });
        if let Some(issue) = refused {
            return Err(root_invalid(&self.game, &self.interrupts, issue));
        }
        let bundle = ExternallyVerifiedBundle::load_path(
            CHECK_LABEL,
            &self.directory,
            false,
            Some(vision_provider),
            Instant::now() + PACK_DEADLINE,
        )
        .map_err(|error| {
            LabError::package_invalid(format!("{}: {error}", self.directory.display()))
        })?;
        let minimum_confidence = bundle
            .loaded_bundle()
            .evaluator()
            .and_then(|evaluator| {
                evaluator
                    .pack()
                    .targets
                    .iter()
                    .find_map(|target| match target {
                        RecognitionTarget::Ocr(text) if text.id == self.declared.text_target => {
                            Some(text.minimum_confidence)
                        }
                        _ => None,
                    })
            })
            .ok_or_else(|| {
                LabError::package_invalid(format!(
                    "{}: the package reads no text by {}",
                    self.directory.display(),
                    self.declared.text_target
                ))
            })?;
        let package = PreparedContainedTask::from_bundle(bundle)
            .map_err(|error| unfit(NavigationProblem::AdmissionFailed, Some(error.outcome())))?;
        let known = package
            .page_ids()
            .into_iter()
            .map(|page| canonical_page_anchor(package.game(), page))
            .collect::<BTreeSet<_>>();
        let problem = if package.execution_mode() != RECOGNIZE_ONLY {
            Some(NavigationProblem::RoleIneligible)
        } else if (package.game(), package.server()) != (self.game.as_str(), self.server.as_str()) {
            Some(NavigationProblem::IdentityMismatch)
        } else if known != self.pages {
            Some(NavigationProblem::PageSetMismatch)
        } else {
            None
        };
        match problem {
            Some(problem) => Err(unfit(problem, None)),
            None => Ok(UnknownScreenFeatures {
                package,
                minimum_confidence,
            }),
        }
    }
}

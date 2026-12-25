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

use crate::package_directory::PACK_DEADLINE;
use crate::standard_pack_check::CHECK_LABEL;
use actingcommand_contract::{
    LabError, LabResult, STANDARD_PACK_INTERRUPTS_FILE, StandardPackProblem, StandardPackRoot,
    StandardPackRootIssue, StandardPackUnknownScreen,
    check_standard_pack_unknown_screen_references,
};
use actingcommand_execution_kernel::PreparedContainedTask;
use actingcommand_recognition_pack::normalize_name;
use std::collections::BTreeMap;
use std::path::PathBuf;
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

// SPDX-License-Identifier: AGPL-3.0-only

//! The coordinator's rulings of 12-25 on the unknown screen, items 1, 15 and 20, and of 12-26, items
//! 30 and 39: the Tools' side of the member `unknown_screen` of a game root's `interrupts.json`. The
//! one structure check of the root has already held it to its own rules; what is left needs the
//! recognition pack's name normalization and the packages themselves. `actinglab standard-pack
//! check` (and so the checks after the installer's `place`) and `package bundle` (and so `resource
//! verify`, `standard-pack build` and `standard-pack adopt`) run it after the cross-check, once
//! every package of the root was admitted.
//!
//! - Every word, normalized as the names OCR reads are ([`normalize_name`], without confusions, as
//!   a located text's names are), says something, stands once in its list and in one list only: a
//!   screen's text is compared with it so. Nor is it two or more of the words in a row
//!   ([`unknown_screen_word_is_joined`]), which a run takes for as many buttons in one box.
//! - Every feature package `pages.json` names has the targets the member names, of their kinds, and
//!   its base holds the positions ([`check_standard_pack_unknown_screen_references`]). Each is read
//!   once more by the Runtime's metadata reader
//!   ([`PreparedContainedTask::describe_unknown_screen_path`]).
//!
//! A problem refuses the root as every other problem of `interrupts.json` does
//! (`standard_pack_root_invalid`): the file is the Runtime's own, and a run that relied on a target
//! no package has would find it out on the device.
//!
//! `standard-pack check` alone also warns of each package that leads to the home page and whose own
//! time is too short for one press ([`time_short_warnings`]).

use crate::package_directory::PACK_DEADLINE;
use crate::standard_pack_check::{Admitted, CHECK_LABEL};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    LabError, LabResult, STANDARD_PACK_INTERRUPTS_FILE, StandardPackProblem, StandardPackRoot,
    StandardPackRootIssue, StandardPackUnknownScreen,
    check_standard_pack_unknown_screen_references, unknown_screen_first_press_ms,
};
use actingcommand_execution_kernel::{PreparedContainedTask, unknown_screen_word_is_joined};
use actingcommand_recognition_pack::normalize_name;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Instant;

/// What the check found of the member `unknown_screen` of one game root; nothing for a root whose
/// `interrupts.json` has no such member.
#[derive(Debug, Default)]
pub(crate) struct UnknownScreenFindings {
    /// Its problems: its words' once normalized, then its references', each in the member's order;
    /// empty for a member that keeps every rule.
    pub(crate) issues: Vec<StandardPackRootIssue>,
    /// The time one press may take from the start on a screen no page is recognised on, on an iOS
    /// handset ([`unknown_screen_first_press_ms`]), in milliseconds, by the server of each feature
    /// package that has the text target.
    first_press_ms: BTreeMap<String, u64>,
}

/// The findings of the member `unknown_screen` of the game root `root`, whose registry entry's
/// directory lies at `pack_directory`; of a root without the member nothing is read.
pub(crate) fn unknown_screen_findings(
    root: &StandardPackRoot,
    pack_directory: &dyn Fn(&str) -> PathBuf,
) -> LabResult<UnknownScreenFindings> {
    let Some(declared) = root
        .interrupts
        .as_ref()
        .and_then(|interrupts| interrupts.unknown_screen.as_ref())
    else {
        return Ok(UnknownScreenFindings::default());
    };
    let mut issues = normalized_word_issues(declared);
    let mut features = Vec::new();
    let mut first_press_ms = BTreeMap::new();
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
        if let Some(needed) = unknown_screen_first_press_ms(declared, &package) {
            first_press_ms.insert(entry.server.clone(), needed);
        }
        features.push(package);
    }
    issues.extend(check_standard_pack_unknown_screen_references(
        declared, &features,
    ));
    Ok(UnknownScreenFindings {
        issues,
        first_press_ms,
    })
}

/// The coordinator's rulings of 12-26 on the unknown screen, item 30: one
/// `standard_pack_unknown_screen_time_short` per package of the game root `root` of `game` that leads
/// to the home page by its place there (its server's startup or return-home package, or a step of the
/// recovery chain) and whose own time (`timeout_ms`) is shorter than one press may take on an iOS
/// handset (`required_ms`), in registry order. A game root does not know its devices, so the longer
/// time of an iOS handset counts. `findings` is what the check found of its member, `admitted` the
/// packages the cross-check admitted.
pub(crate) fn time_short_warnings(
    game: &str,
    root: &StandardPackRoot,
    findings: &UnknownScreenFindings,
    admitted: &Admitted,
) -> LabResult<Vec<Outcome>> {
    let chain = root
        .navigation
        .iter()
        .flat_map(|navigation| navigation.recovery_chain.iter())
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let mut warnings = Vec::new();
    for package_id in root.registry.package_ids() {
        let Some(entry) = root.registry.get(package_id) else {
            continue;
        };
        let leads_home = chain.contains(package_id)
            || root
                .registry
                .way_home_packages(&entry.server)
                .contains(package_id);
        let Some(needed) = findings
            .first_press_ms
            .get(&entry.server)
            .filter(|_| leads_home)
        else {
            continue;
        };
        let timeout_ms = admitted
            .get(package_id)
            .ok_or_else(|| LabError::package_invalid(format!("{package_id} was not admitted")))?
            .task_timeout_ms();
        if timeout_ms < *needed {
            warnings.push(
                Outcome::new(SharedCode::StandardPackUnknownScreenTimeShort)
                    .game(game)
                    .package_id(package_id)
                    .server(entry.server.as_str())
                    .timeout_ms(timeout_ms)
                    .required_ms(*needed),
            );
        }
    }
    Ok(warnings)
}

/// The problems of the words of `declared` once normalized, the close words' then the choice
/// words': one that normalizes to nothing (`unknown_screen_word_blank`), one equal to an earlier
/// word of its list (`unknown_screen_word_duplicate`), a choice word equal to a close word
/// (`unknown_screen_word_conflict`), and any other that is two or more words of either list in a row
/// (`unknown_screen_word_joined`; the coordinator's rulings of 12-26 on the unknown screen, item 39),
/// each at the word.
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
                        if !unknown_screen_word_is_joined(declared, word) {
                            continue;
                        }
                        StandardPackProblem::UnknownScreenWordJoined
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

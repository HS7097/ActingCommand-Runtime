// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 C2a (the coordinator's rulings of 12-20 on the first-run calibration, items 1, 3
//! and 8): the Tools' side of a game root's `display-calibration.json`. `actinglab standard-pack
//! check` and `package bundle --display-calibration` read it after the cross-check they already
//! run, with the contract crate's reader (`parse_standard_pack_display_calibration`), and hold an
//! accepted file to the root's page list and to every feature package of it
//! (`check_standard_pack_display_calibration_references`): each feature package `pages.json` names
//! is read once more by the Runtime's metadata reader
//! (`PreparedContainedTask::describe_display_calibration_path`), for its base and its recognition
//! targets as calibration marks read them. A package that cannot be read is the caller's error,
//! not a problem of the file.
//!
//! `standard-pack check` reports each problem as a `standard_pack_root_invalid` warning and never
//! fails the root for it; `package bundle` refuses a refused file as it refuses a refused
//! `goals.json`. No Runtime reader opens the file in this slice.

use crate::package_directory::PACK_DEADLINE;
use crate::standard_pack_check::CHECK_LABEL;
use crate::standard_pack_goals::read_bounded_file;
use actingcommand_contract::{
    LabError, LabResult, MAX_STANDARD_PACK_DISPLAY_CALIBRATION_BYTES, StandardPackRoot,
    StandardPackRootIssue, check_standard_pack_display_calibration_references,
    parse_standard_pack_display_calibration,
};
use actingcommand_execution_kernel::PreparedContainedTask;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The bytes of the game root's `display-calibration.json` at `path`, `None` when the root holds
/// none, read through the file's bound plus one byte: a file of any size is then the reader's
/// `display_calibration_out_of_limits`, never an error of `standard-pack check`. A file that
/// cannot be read is a usage error naming it.
pub(crate) fn read_display_calibration_file(path: &Path) -> LabResult<Option<Vec<u8>>> {
    read_bounded_file(path, MAX_STANDARD_PACK_DISPLAY_CALIBRATION_BYTES)
}

/// The problems of the bytes `bytes` of `display-calibration.json` of the game root `root` of
/// `game`, whose registry entry's directory lies at `pack_directory`, in file order: the reader's,
/// or for a file it accepts, its references' over the root's page list and every feature package
/// of it, each read once; empty for a file that keeps every rule.
pub(crate) fn display_calibration_issues(
    game: &str,
    root: &StandardPackRoot,
    bytes: &[u8],
    pack_directory: &dyn Fn(&str) -> PathBuf,
) -> LabResult<Vec<StandardPackRootIssue>> {
    let declared = match parse_standard_pack_display_calibration(bytes, game) {
        Ok(declared) => declared,
        Err(issues) => return Ok(issues),
    };
    let mut features = Vec::new();
    for package_id in root.pages.iter().flat_map(|pages| pages.features.iter()) {
        // The root reader holds every feature package to the registry; one the registry does not
        // list is the caller's error, never a mark left unjudged.
        let entry = root.registry.get(package_id).ok_or_else(|| {
            LabError::package_invalid(format!(
                "pages.json names the feature package {package_id}, which bundle.json does not \
                 list"
            ))
        })?;
        let path = pack_directory(&entry.directory);
        let package = PreparedContainedTask::describe_display_calibration_path(
            CHECK_LABEL,
            &path,
            Instant::now() + PACK_DEADLINE,
        )
        .map_err(|error| LabError::package_invalid(format!("{}: {error}", path.display())))?;
        features.push(package);
    }
    Ok(check_standard_pack_display_calibration_references(
        &declared,
        root.pages.as_ref(),
        &features,
    ))
}

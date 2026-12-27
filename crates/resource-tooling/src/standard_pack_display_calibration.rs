// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 C2a (the coordinator's rulings of 12-20 on the first-run calibration, items 1, 3
//! and 8): the Tools' side of a game root's `display-calibration.json`. `actinglab standard-pack
//! check` and `package bundle --display-calibration` read it after the cross-check they already
//! run, with the contract crate's reader (`parse_standard_pack_display_calibration`), and hold an
//! accepted file to the root's page list and to every feature package of it
//! (`check_standard_pack_display_calibration_references`): each feature package `pages.json` names
//! is read once more by the Runtime's metadata reader
//! (`PreparedContainedTask::load_display_calibration_path`), for its base and its recognition
//! targets as calibration marks read them. A package that cannot be read is the caller's error,
//! not a problem of the file. Since 0.12.198 both tools add, for a file that keeps every rule, one
//! `package_bundle_calibration_marks_near` hint per page whose marks lie too near their anchors for
//! their places to tell the factor of a display ([`near_marks`]); nothing is refused for it.
//!
//! `standard-pack check` reports each problem as a `standard_pack_root_invalid` warning and never
//! fails the root for it; `package bundle` refuses a refused file as it refuses a refused
//! `goals.json`. The offline calibration probe reads only the root's registry, page list and
//! calibration file, checking the one supplied feature package, not all servers' packages.

use crate::codes::ResourceToolingCode;
use crate::package_directory::PACK_DEADLINE;
use crate::standard_pack_check::{CHECK_LABEL, read_bounded, root_invalid};
use crate::standard_pack_goals::read_bounded_file;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    LabError, LabResult, MAX_STANDARD_PACK_DISPLAY_CALIBRATION_BYTES, STANDARD_PACK_BUNDLE_FILE,
    STANDARD_PACK_DISPLAY_CALIBRATION_FILE, STANDARD_PACK_PAGES_FILE,
    StandardPackDisplayCalibration, StandardPackRoot, StandardPackRootBytes, StandardPackRootIssue,
    check_standard_pack_display_calibration_references, parse_standard_pack_display_calibration,
    read_standard_pack_root,
};
use actingcommand_execution_kernel::{ContainedTaskError, PreparedContainedTask};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The bytes of the game root's `display-calibration.json` at `path`, `None` when the root holds
/// none, read through the file's bound plus one byte: a file of any size is then the reader's
/// `display_calibration_out_of_limits`, never an error of `standard-pack check`. A file that
/// cannot be read is a usage error naming it.
pub(crate) fn read_display_calibration_file(path: &Path) -> LabResult<Option<Vec<u8>>> {
    read_bounded_file(path, MAX_STANDARD_PACK_DISPLAY_CALIBRATION_BYTES)
}

/// Workflow #522 C4: bind the package admitted by the caller to the game's declaration.
/// Read no other package. The page kinds belong to this root, not to the saved picture.
pub fn read_probe_calibration(
    root: &Path,
    package: &PreparedContainedTask,
) -> LabResult<(StandardPackDisplayCalibration, BTreeSet<String>)> {
    let root = std::path::absolute(root)
        .map_err(|error| LabError::usage(format!("{}: {error}", root.display())))?;
    let game = package.game();
    if root.file_name().and_then(|name| name.to_str()) != Some(game) {
        return Err(LabError::package_invalid(format!(
            "--calibration-root {} must name the game directory {game}",
            root.display()
        )));
    }
    let invalid = |issue: &StandardPackRootIssue| root_invalid(game, &root.join(issue.file), issue);
    let missing = |file: &str| {
        LabError::package_invalid(format!(
            "missing calibration declaration file {}",
            root.join(file).display()
        ))
    };
    let bundle = read_bounded(&root.join(STANDARD_PACK_BUNDLE_FILE))?
        .ok_or_else(|| missing(STANDARD_PACK_BUNDLE_FILE))?;
    let pages = read_bounded(&root.join(STANDARD_PACK_PAGES_FILE))?
        .ok_or_else(|| missing(STANDARD_PACK_PAGES_FILE))?;
    let declared = read_standard_pack_root(
        StandardPackRootBytes {
            bundle: Some(&bundle),
            pages: Some(&pages),
            ..Default::default()
        },
        game,
    )
    .map_err(|issue| invalid(&issue))?
    .ok_or_else(|| missing(STANDARD_PACK_BUNDLE_FILE))?;
    let pages = declared
        .pages
        .ok_or_else(|| missing(STANDARD_PACK_PAGES_FILE))?;
    if declared
        .registry
        .for_server(&pages.features, package.server())
        != Some(package.package_label())
    {
        return Err(LabError::package_invalid(format!(
            "{} is not the declared feature package of {game} on {}",
            package.package_label(),
            package.server(),
        )));
    }
    let whole_pages = package.calibration_whole_pages(&pages).ok_or_else(|| {
        LabError::package_invalid(
            "calibration requires a recognize_only package with exactly the game's pages",
        )
    })?;
    let bytes = read_display_calibration_file(&root.join(STANDARD_PACK_DISPLAY_CALIBRATION_FILE))?
        .ok_or_else(|| missing(STANDARD_PACK_DISPLAY_CALIBRATION_FILE))?;
    let calibration = parse_standard_pack_display_calibration(&bytes, game).map_err(|issues| {
        match issues.first() {
            Some(issue) => invalid(issue),
            None => LabError::package_invalid("invalid display-calibration.json"),
        }
    })?;
    let marks = package
        .declared_calibration_marks(&calibration)
        .map_err(|error| LabError::package_invalid(error.to_string()))?;
    let issues =
        check_standard_pack_display_calibration_references(&calibration, Some(&pages), &[marks]);
    if let Some(issue) = issues.first() {
        return Err(invalid(issue));
    }
    Ok((calibration, whole_pages))
}

/// Below which factor, in thousandths, a page's marks are told of as too near their anchors: 2, a
/// display twice as high as the base. The tools see no display; the hint names how far the marks do
/// reach.
const NEAR_MARKS_FACTOR_MILLI: u32 = 2_000;

/// What the check found of one `display-calibration.json`.
#[derive(Debug, Default)]
pub(crate) struct DisplayCalibrationFindings {
    /// The file's problems, in file order: the reader's, or for a file it accepts, its references'
    /// over the root's page list and every feature package of it; empty for a file that keeps every
    /// rule.
    pub(crate) issues: Vec<StandardPackRootIssue>,
    /// For a file that keeps every rule, one `package_bundle_calibration_marks_near` per page and
    /// feature package whose marks lie too near their anchors to tell a factor of
    /// [`NEAR_MARKS_FACTOR_MILLI`], in file order, then `pages.json`'s; none otherwise.
    pub(crate) hints: Vec<Outcome>,
}

/// The findings of the bytes `bytes` of `display-calibration.json` of the game root `root` of
/// `game`, whose registry entry's directory lies at `pack_directory`; each feature package is read
/// once.
pub(crate) fn display_calibration_findings(
    game: &str,
    root: &StandardPackRoot,
    bytes: &[u8],
    pack_directory: &dyn Fn(&str) -> PathBuf,
) -> LabResult<DisplayCalibrationFindings> {
    let declared = match parse_standard_pack_display_calibration(bytes, game) {
        Ok(declared) => declared,
        Err(issues) => {
            return Ok(DisplayCalibrationFindings {
                issues,
                hints: Vec::new(),
            });
        }
    };
    let mut packages = Vec::new();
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
        let unread = |error: ContainedTaskError| {
            LabError::package_invalid(format!("{}: {error}", path.display()))
        };
        let package = PreparedContainedTask::load_display_calibration_path(
            CHECK_LABEL,
            &path,
            Instant::now() + PACK_DEADLINE,
        )
        .map_err(unread)?;
        features.push(package.display_calibration_package().map_err(unread)?);
        packages.push(package);
    }
    let issues = check_standard_pack_display_calibration_references(
        &declared,
        root.pages.as_ref(),
        &features,
    );
    // Only of a file that keeps every rule is each mark a template with a box in every package.
    let hints = if issues.is_empty() {
        near_marks(&declared, &packages)?
    } else {
        Vec::new()
    };
    Ok(DisplayCalibrationFindings { issues, hints })
}

/// One hint per page of `declared` and feature package of `packages` whose marks tell no factor of
/// [`NEAR_MARKS_FACTOR_MILLI`] by their places: a calibration on a display of a larger factor than
/// `factor_limit_milli` then keeps the factor its sweep placed. A mark whose box is not the one a
/// recording grows around its crop has no base place along that axis and tells nothing there.
fn near_marks(
    declared: &StandardPackDisplayCalibration,
    packages: &[PreparedContainedTask],
) -> LabResult<Vec<Outcome>> {
    let mut hints = Vec::new();
    for (index, page) in declared.pages.iter().enumerate() {
        for package in packages {
            let limit = package
                .calibration_factor_limit(&page.marks)
                .map_err(|error| LabError::package_invalid(error.to_string()))?;
            if limit < NEAR_MARKS_FACTOR_MILLI {
                hints.push(
                    Outcome::new(ResourceToolingCode::PackageBundleCalibrationMarksNear)
                        .package_id(package.package_label())
                        .page_id(page.page.as_str())
                        .json_pointer(format!("/pages/{index}/marks"))
                        .factor_limit_milli(limit),
                );
            }
        }
    }
    Ok(hints)
}

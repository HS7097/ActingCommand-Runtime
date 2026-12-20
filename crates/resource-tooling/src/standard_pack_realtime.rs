// SPDX-License-Identifier: AGPL-3.0-only

//! Realtime S1 (the coordinator's rulings of 12-20): the Tools' side of a game root's
//! `realtime.json`. `actinglab standard-pack check` and `package bundle --realtime` read it after
//! the cross-check they already run, with the contract crate's reader
//! (`parse_standard_pack_realtime`), and hold an accepted file to the packages it names
//! (`check_standard_pack_realtime_references`): each package `bundle.json` lists that a server
//! entry names is read once more by the Runtime's metadata reader
//! (`PreparedContainedTask::describe_navigation_path`), for its listing, its game and server, its
//! execution mode, its base, its pages, its recognition targets and the frames and models its
//! recognition takes ([`RealtimePackage`]). A package that cannot be read is the caller's error,
//! not a problem of the file.
//!
//! `standard-pack check` reports each problem as a `standard_pack_root_invalid` warning and never
//! fails the root for it; `package bundle` refuses a refused file as it refuses a refused
//! `goals.json`. For an accepted file both list one `package_bundle_realtime_consensus` per entry
//! whose package recognises over several frames and one `package_bundle_realtime_model` per entry
//! whose package reads with a model, and refuse nothing for them (the coordinator's rulings of
//! 12-20, item 11). No Runtime reader opens the file in this slice.

use crate::codes::ResourceToolingCode;
use crate::package_directory::PACK_DEADLINE;
use crate::standard_pack_check::CHECK_LABEL;
use crate::standard_pack_goals::read_bounded_file;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    LabError, LabResult, MAX_STANDARD_PACK_REALTIME_BYTES, RealtimeAdvice, RealtimePackage,
    StandardPackRoot, StandardPackRootIssue, check_standard_pack_realtime_references,
    parse_standard_pack_realtime, realtime_recognition_advice,
};
use actingcommand_execution_kernel::PreparedContainedTask;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The execution mode a server entry's package must have.
const RECOGNIZE_ONLY: &str = "recognize_only";

/// The bytes of the game root's `realtime.json` at `path`, `None` when the root holds none, read
/// through the file's bound plus one byte: a file of any size is then the reader's
/// `realtime_out_of_limits`, never an error of `standard-pack check`. A file that cannot be read is
/// a usage error naming it.
pub(crate) fn read_realtime_file(path: &Path) -> LabResult<Option<Vec<u8>>> {
    read_bounded_file(path, MAX_STANDARD_PACK_REALTIME_BYTES)
}

/// What the check found of one `realtime.json`.
#[derive(Debug, Default)]
pub(crate) struct RealtimeFindings {
    /// The file's problems, in file order: the reader's, or for a file it accepts, its
    /// references'; empty for a file that keeps every rule.
    pub(crate) issues: Vec<StandardPackRootIssue>,
    /// For a file that keeps every rule, one warning per entry and slowness of its package, in
    /// file order; none otherwise.
    pub(crate) warnings: Vec<Outcome>,
}

/// The findings of the bytes `bytes` of `realtime.json` of the game root `root` of `game`, whose
/// registry entry's directory lies at `pack_directory`: the reader's problems, or the references'
/// over every package `bundle.json` lists that an entry names, each read once; and, when there is
/// no problem, the warnings of the packages that recognise slowly.
pub(crate) fn realtime_findings(
    game: &str,
    root: &StandardPackRoot,
    bytes: &[u8],
    pack_directory: &dyn Fn(&str) -> PathBuf,
) -> LabResult<RealtimeFindings> {
    let declared = match parse_standard_pack_realtime(bytes, game) {
        Ok(declared) => declared,
        Err(issues) => {
            return Ok(RealtimeFindings {
                issues,
                warnings: Vec::new(),
            });
        }
    };
    let mut packages = BTreeMap::new();
    for server in &declared.servers {
        if packages.contains_key(&server.package_id) {
            continue;
        }
        // A package `bundle.json` does not list is the references' `package_not_listed`.
        let Some(entry) = root.registry.get(&server.package_id) else {
            continue;
        };
        let path = pack_directory(&entry.directory);
        let package = PreparedContainedTask::describe_navigation_path(
            CHECK_LABEL,
            &path,
            Instant::now() + PACK_DEADLINE,
        )
        .map_err(|error| LabError::package_invalid(format!("{}: {error}", path.display())))?;
        let descriptor = package.descriptor();
        packages.insert(
            server.package_id.clone(),
            RealtimePackage {
                listed_server: entry.server.clone(),
                game: descriptor.game().to_owned(),
                server: descriptor.server().to_owned(),
                recognize_only: descriptor.execution_mode() == RECOGNIZE_ONLY,
                base: descriptor.resolution(),
                pages: package.page_ids().clone(),
                targets: package.recognition_targets().clone(),
                sample_frames: package.target_sample_frames(),
                reads_models: !package.recognition_models().is_empty(),
            },
        );
    }
    let issues = check_standard_pack_realtime_references(&declared, &packages);
    if !issues.is_empty() {
        return Ok(RealtimeFindings {
            issues,
            warnings: Vec::new(),
        });
    }
    let warnings = realtime_recognition_advice(&declared, &packages)
        .into_iter()
        .map(|(index, advice)| {
            let server = &declared.servers[index];
            let warning = match advice {
                RealtimeAdvice::Consensus { frames } => {
                    Outcome::new(ResourceToolingCode::PackageBundleRealtimeConsensus).count(frames)
                }
                RealtimeAdvice::Models => {
                    Outcome::new(ResourceToolingCode::PackageBundleRealtimeModel)
                }
            };
            warning
                .package_id(server.package_id.as_str())
                .server(server.server.as_str())
                .json_pointer(format!("/servers/{index}/package_id"))
        })
        .collect();
    Ok(RealtimeFindings { issues, warnings })
}

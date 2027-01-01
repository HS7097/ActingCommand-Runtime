// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #513 B1-1a (the coordinator's shape for changing instances while the Runtime runs):
//! the daemon's reader of its own configuration file, which the host calls for an
//! `ApplyInstanceChange` (`actingcommand_runtime_host::InstanceReassembler`; the host does not know
//! the file's format). Workflow #513 B1-1b: and for its apply, which reads the configuration file
//! itself.
//!
//! - **The start's own reading.** A candidate is a file beside the configuration file the start
//!   read, named as the Lab writes its candidates: that file's name, `.new-`, 1 to 20 decimal
//!   digits and `.part` (`candidate_name_invalid` otherwise); the reader makes its path itself and
//!   takes no other. An apply (B1-1b) reads the configuration file itself, at the place the start
//!   read it. Either is read by the start's reader as a candidate check reads one
//!   (`candidate_unreadable`), its sha256 must be the request's (`config_changed`), and it is
//!   assembled by the start's own steps, in the start's order: the assembly with the start's
//!   refusals and the install root's adb (`candidate_invalid`, the start's refusal its cause);
//!   then, once the comparison found the one instance, the admission of that instance's resource
//!   package (B1-1b: no other instance's package is read again, so one broken on disk since the
//!   start is refused only by the next start) and the recognition bindings, every binding's marks
//!   read again for the file's row of `config.subsystems`. What a start does to its own
//!   process or tells its log (the process priority, the binding warnings) is not done. The
//!   reader hands the host the instances the file's assembly binds by discovery, with which the
//!   host answers every check of the file that asks for them.
//! - **The canonical form.** A file's canonical form is its bytes read as one JSON value: the
//!   members of an object compared as a set (their order and the file's spacing are not the
//!   configuration's), arrays in order, every value as written. Nothing is filled in: a member the
//!   file leaves out stays out and a member it names with its default value stays named, so two
//!   files have one canonical form exactly when they are one JSON document. The reader keeps the
//!   canonical form of the configuration in use, the start's, and (B1-1b) each applied file's
//!   once the host applied it (`adopt`).
//! - **One instance's change.** An instance's part of a file is its `instances[]` entry and its
//!   row of `policy.facts.instances` (the row whose `instance_id` is the alias). The instances
//!   whose parts differ are found by alias; when there is exactly one, the two canonical forms,
//!   each without that instance's entry and row, must be equal (the other entries' order
//!   included); then the change is that instance's: added, removed, or changed in the members
//!   that differ. Otherwise the candidate is no one instance's change (`not_single_instance`),
//!   and the key paths that differ are named, the entries and rows by alias.
//! - **Its place** (the coordinator's ruling: an instance's place in the file is only its
//!   configuration order). A changed instance's entry keeps its index in `instances` and its row
//!   its index in `policy.facts.instances`; an added instance's entry and row are the last of
//!   their lists; a removed instance's may be anywhere. Otherwise the candidate is no one
//!   instance's change either (`not_single_instance`, the key `instances` or
//!   `policy.facts.instances`): moved, or moved and changed.
//! - **What is not made** (`unsupported_change`): a changed `instance_id`, and a private binding row
//!   that differs. Workflow #513 B1-4: of a changed
//!   instance, any member a running Runtime does not take
//!   (`actingcommand_contract::instance_member_change`: its id, its device, its
//!   device group, its adb and tool settings, its policy row; until 0.12.197 its two backends, until
//!   0.12.200 which emulator it is), all of
//!   them named by path (`keys`), so the file takes the restart path. Since 0.12.196 (the coordinator's
//!   ruling of
//!   12-27, in place of his ruling 40 of 12-05 for a handset's change): of a handset's entry the same
//!   members are taken but its `application_id`
//!   (`actingcommand_contract::handset_member_change`), when both files name a handset of one device
//!   system and the row the start bound it by is in the private binding file as it was; a handset bound
//!   by no row in use, or by a row of the other device system, takes the restart path whatever of it
//!   changed. Workflow #513 B1-H1 (the coordinator's
//!   rulings of 12-05): a handset added is made (since 0.12.197 an iOS one's too, and the removal of
//!   one the start bound), and the rows are compared by alias, outside the one
//!   instance's alias: each other alias's row equal (a file not read, without a handset, binds
//!   nothing). The row of an instance added or removed is not compared (since 0.12.197; before, an
//!   added one's had to be the same or one more): nothing that runs is bound by it, so a handset
//!   removed may take its row with it or leave it, and one added again may be bound anew. A dry run
//!   reads the private binding file as it stands, which need not hold the added handset's row yet:
//!   its row is judged by check-config and by the apply (the host adds only a handset the file
//!   binds), so a dry run may pass where the apply is refused. A handset bound again after the start,
//!   or a row left of an alias no instance has when the first handset is added or the last one
//!   removed, still makes this refusal until the Runtime restarts (since 0.12.200 the first until it is
//!   taken in use by an apply of its own, below); fix round 1 (the coordinator's
//!   ruling 57): the refusal names the aliases whose rows differ (`aliases`). An apply's rows and
//!   handsets become those in use with its file (`adopt`), so the next dry run compares with them. A
//!   change that moves another instance's device key is refused too (`other_instances_affected`).
//! - **A handset bound anew** (Workflow #513 hot slice 6, since 0.12.200; `contracts/runtime-interface.md`,
//!   "A handset bound anew"). When the file's canonical form is the one in use and the private binding row
//!   of one handset of it alone is not (another phone, the same one bound again, a row where there was
//!   none, or none any more), the change is that handset's, its one member
//!   [`DEVICE_BINDING_MEMBER`]; an apply hands over its registration as the start's assembly of the two
//!   files makes it. The device groups are held to their rules by that assembly (`candidate_invalid`: a
//!   member of a group of several bound to another phone than the others, or to none). Any other
//!   difference beside it, a second row's among them, and a row of the other device system, are refused as
//!   before.
//! - **A guarded binding** additionally requires the exact configuration and private file in
//!   use, one ungrouped handset and the requested transition. Its dry run reads the private
//!   candidate; its apply reads only the live files. Only that apply can adopt its pending rows.
//!   For a named group, including a group of one, the request must cover every member and
//!   change exactly their rows in place. The ordinary one-instance comparison stays separate.
//! - **An emulator and a phone** (Workflow #513, since 0.12.201; `contracts/runtime-interface.md`, "An
//!   emulator and a phone"). One instance's entry that names an emulator by number or name in one file and
//!   is a phone's in the other is that instance's change, whatever of the entry differs with it
//!   (`actingcommand_contract::swap_member_change`: all but its id, its `device_group` and its policy row).
//!   A phone left is one the start bound; the phone taken is bound by the row the file's assembly read,
//!   which a dry run need not find yet, and the instance's own row is not compared on either way, as an
//!   added or a removed one's is not. An entry that names a `device_group` in either file is
//!   `unsupported_change` before the assembly ([`swaps_in_group`]), and so is, after it, an emulator an
//!   entry gives the address of, and one phone given up for another by its entry.
//! - **An instance added to a group that has members** (Workflow #437 AG-1, the coordinator's
//!   rulings of 12-05, 6a and 7): an added entry that names a `device_group` another entry of the
//!   file names too is `unsupported_change` (`alias` the added instance, `keys` its entry's
//!   `device_group`, `aliases` the group's other members), judged by the entries' declarations after
//!   the file's hash and its duplicates and before the assembly; whether the file is right is the
//!   restart path's check-config's. Since 0.12.197 a handset added to handsets of its own device
//!   system is not refused so ([`joining_members`]): it joins them. A dry run, whose private binding
//!   file does not bind it yet, then supposes it bound to the device of the member it joins
//!   ([`config::SupposedBindings`]; its assembly would answer `device_mismatch` otherwise); an apply
//!   supposes nothing. The group's device key is its smallest member id: a new id smaller than every
//!   other would key the others anew, which only a start does, so it is refused
//!   `other_instances_affected` with the others (`aliases`) and `keys` its own entry's
//!   `instance_id`: an add again under a new id, which is larger, is made. The first member of a
//!   group, alone in it, is an instance added as any other.
//!   Fix round 1 (the coordinator's ruling 16): an entry is added when the configuration in use
//!   has no entry of its alias, whatever else the file changes.
//! - **A member of a group removed** (Workflow #513 B1-3a, the coordinator's ruling 67): an entry
//!   in use that names a `device_group` and that the file no longer has is `unsupported_change`
//!   (`alias` it, `keys` its entry's `device_group`, `aliases` the group's other members in use),
//!   judged with the added member's rule above, before the assembly and whatever else the files
//!   differ in, so the removal takes the restart path rather than a refusal for the device key it
//!   leaves to another member. A removal of an entry in no group is a removal as any other. Since
//!   0.12.197 a handset is refused so only while its own id is the device key others are keyed by;
//!   any other member, and one alone in its group, is removed. A dry run supposes its row gone
//!   from the private binding file, where it would name a device the others share.
//! - **An apply** (B1-1b) hands the host, for an instance added, what a start of the file hands
//!   it and the instance's registration as the start registers it: an explicit or fixture entry's
//!   as it is (one bound to the endpoint of an instance the Runtime holds bound by discovery,
//!   outside one device group, is the start's refusal: `candidate_invalid`), or an entry bound by
//!   discovery to complete from the host's discovery by the start's own resolution. Workflow #513
//!   B1-4: for an instance changed, what a start of the file hands it and, when the entry's
//!   `application_id` differs, the one the file names. Since 0.12.200, when a member that says which
//!   emulator the entry is differs (`actingcommand_contract::EMULATOR_MEMBERS`), its registration too,
//!   as an added one's; the place the Runtime holds it at itself is no other entry's.
//! - **The external runners** (Workflow #501 E1; `contracts/runtime-config.md`, "External
//!   runners"). When no instance's part differs and the two canonical forms are equal without their
//!   section `external_runners`, the change is that section's (`InstanceChangeKind::ExternalRunners`),
//!   its members the runners that differ. With any other difference beside it, an instance's part
//!   or another top-level key, the file is `not_single_instance` as before: each change is judged
//!   by the checks of its own kind, never two at once. The private binding rows are not compared
//!   for it: no entry differs, so no handset's row can be part of the change, and a row bound since
//!   the start waits for the next start as it did. For that reason its apply takes in use the
//!   file's canonical form alone (`Taken::Canonical`): the rows and handsets in use stay those the
//!   Runtime runs with, so the next change of an instance is still judged against them and not
//!   against rows no start has read.

use crate::config::{self, ActingdConfigFile, BindingImage, DeviceGroups};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    APPLICATION_ID_MEMBER, DEVICE_BINDING_MEMBER, DeviceBinding, DeviceBindings, DeviceBoundVia,
    DeviceSystem, EMULATOR_MEMBERS, HandsetBindingExpectation, HandsetBindingFile,
    HandsetGroupBindingExpectation, InstanceChangeKind, InstanceId, RuntimeHandsetBinding,
    handset_member_change, instance_member_change, swap_member_change,
};
use actingcommand_runtime_config::{DEVICE_GROUP, EXTERNAL_RUNNERS};
use actingcommand_runtime_host::codes::InstanceChangeProblem;
use actingcommand_runtime_host::{
    AddedInstance, AppliedConfiguration, AppliedGroupBinding, DiscoveredPlace, HostCode,
    InstanceChangeRefusal, InstanceReassembler, ReassembledCandidate,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// An entry's members, the configuration's list of entries, and an entry's alias.
const INSTANCES: &str = "instances";
const ALIAS: &str = "alias";
const INSTANCE_ID: &str = "instance_id";
/// The rows of the policy's instances, each naming its instance's alias as `instance_id`.
const POLICY_ROWS: &str = "/policy/facts/instances";
const POLICY_ROWS_PATH: &str = "policy.facts.instances";
/// The most bytes a key path the refusal names may have (an outcome's `name` value).
const MAX_KEY_PATH_BYTES: usize = actingcommand_contract::outcome::NAME_MAX_BYTES;
/// How deep the comparison names a key path; below it, the path of the member that differs.
const MAX_KEY_PATH_DEPTH: usize = 8;
/// The most digits of a candidate's `<ms>`.
const MAX_CANDIDATE_DIGITS: usize = 20;

/// What a start keeps of the file it read before its assembly takes the file (module
/// documentation): the path the start read, its canonical form and its handsets.
pub(crate) struct ReadConfig {
    config_path: PathBuf,
    config_sha256: Option<String>,
    canonical: Option<Value>,
    handsets: BTreeMap<String, DeviceSystem>,
}

impl ReadConfig {
    pub(crate) fn of(file: &ActingdConfigFile) -> Self {
        Self {
            config_path: file.config_path().to_path_buf(),
            config_sha256: file.config_sha256().map(str::to_owned),
            canonical: file.canonical().cloned(),
            handsets: file.handset_systems(),
        }
    }

    /// The reader of the configuration the start read, once the start assembled it, with the
    /// private binding rows the assembly bound and its device groups; `None` for a file the
    /// start's reader did not read (no canonical form).
    pub(crate) fn reassembler(
        self,
        device_bindings: Option<Arc<BindingImage>>,
        device_groups: &DeviceGroups,
    ) -> Option<ConfigReassembler> {
        let Self {
            config_path,
            config_sha256,
            canonical,
            handsets,
        } = self;
        Some(ConfigReassembler {
            config_path,
            in_use: Mutex::new(ConfigInUse {
                config_sha256: config_sha256?,
                canonical: canonical?,
                handsets,
                device_bindings,
                device_keys: device_groups.device_keys_by_alias(),
            }),
            pending: Mutex::new(None),
        })
    }
}

/// What the reader keeps of the configuration in use (module documentation).
struct ConfigInUse {
    config_sha256: String,
    canonical: Value,
    /// The aliases of its handsets, each with its device system (Workflow #513 B1-H1).
    handsets: BTreeMap<String, DeviceSystem>,
    /// The private binding rows its assembly bound; `None` without a handset (the file is then
    /// not read).
    device_bindings: Option<Arc<BindingImage>>,
    /// Each entry's device key, by alias.
    device_keys: BTreeMap<String, InstanceId>,
}

impl ConfigInUse {
    /// Since 0.12.196: whether the private binding rows in use bind the handset `alias` of the device
    /// system `system`: a row of its alias and of that system, as the assembly binds one.
    fn binds(&self, alias: &str, system: DeviceSystem) -> bool {
        self.device_bindings
            .as_ref()
            .and_then(|image| image.rows.get(alias))
            .is_some_and(|row| row.system() == system)
    }

    /// Whether the device key of `member` is the id of `alias`'s entry, the smallest of their group.
    fn keys_device_of(&self, alias: &str, member: &str) -> bool {
        self.device_keys.get(member).is_some_and(|key| {
            entry_instance_id(&self.canonical, alias).is_ok_and(|instance_id| instance_id == *key)
        })
    }
}

/// The daemon's reader of its own configuration file (module documentation).
pub(crate) struct ConfigReassembler {
    /// The file the start read.
    config_path: PathBuf,
    /// The configuration in use. Every write replaces it whole, or (Workflow #501 E1) its
    /// canonical form alone, in one move, so a poisoned lock holds a consistent value.
    in_use: Mutex<ConfigInUse>,
    /// Workflow #513 B1-1b: the configuration file an apply last read, by its sha256, which
    /// becomes the configuration in use once the host applied it (`adopt`).
    pending: Mutex<Option<Pending>>,
}

struct Pending {
    config_sha256: String,
    for_change: PendingFor,
    next: Taken,
}

enum PendingFor {
    Configuration,
    Handset(Box<HandsetBindingExpectation>),
    Group(Box<HandsetGroupBindingExpectation>),
}

/// What an applied file changes of the configuration in use (`ConfigReassembler::adopt`).
enum Taken {
    /// A change of one instance: all of it, the file's binding rows, handsets and device keys too.
    Whole(ConfigInUse),
    /// Workflow #501 E1: a change of the external runners alone: the canonical form, and nothing the
    /// file's assembly read beside the file (module documentation).
    Canonical(Value),
}

fn refusal(problem: InstanceChangeProblem) -> InstanceChangeRefusal {
    InstanceChangeRefusal::new(problem)
}

/// A start's refusal of the candidate: `candidate_invalid` caused by it.
fn invalid(error: &crate::ActingdError) -> InstanceChangeRefusal {
    refusal(InstanceChangeProblem::CandidateInvalid).caused_by(error.outcome())
}

/// A lock of the reader, whose writers replace whole values (`ConfigReassembler`).
fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A file read and assembled by the start's steps before the comparison: its canonical form, its
/// handsets and its assembly.
struct Candidate {
    canonical: Value,
    handsets: BTreeMap<String, DeviceSystem>,
    assembly: config::RuntimeAssembly,
}

impl Candidate {
    /// Both forms of guarded binding leave the configuration and every scheduling key alone.
    fn keeps_selection(&self, in_use: &ConfigInUse) -> bool {
        let selection = actingcommand_contract::ConfigSelection {
            config_generation: None,
            config_sha256: in_use.config_sha256.clone(),
            defaults_sha256: actingcommand_runtime_config::shipped_defaults_sha256(),
        };
        self.assembly.config_selection.as_ref() == Some(&selection)
            && self.assembly.device_groups.device_keys_by_alias() == in_use.device_keys
    }

    fn into_whole(mut self, config_sha256: &str) -> (config::RuntimeAssembly, Taken) {
        let next = ConfigInUse {
            config_sha256: config_sha256.to_owned(),
            device_keys: self.assembly.device_groups.device_keys_by_alias(),
            device_bindings: self.assembly.device_bindings.take(),
            canonical: self.canonical,
            handsets: self.handsets,
        };
        (self.assembly, Taken::Whole(next))
    }
}

/// What the comparison of a file with the configuration in use found: the change, and the
/// instance (alias and id) it is of.
struct Judged {
    change: OneInstance,
    instance: Option<(String, InstanceId)>,
}

/// A judged file once the start's remaining steps took it: the manifest with the recognition
/// row, what a start hands the host, the instances it binds by discovery and its provider.
struct Finished {
    manifest: actingcommand_contract::RuntimeConfigManifest,
    host: actingcommand_runtime_host::RuntimeHostConfig,
    discovery_bound: BTreeSet<InstanceId>,
    provider: config::ConfiguredProvider,
}

impl ConfigReassembler {
    /// The path of the candidate `part`: beside the file the start read, when `part` is that
    /// file's name, `.new-`, 1 to [`MAX_CANDIDATE_DIGITS`] decimal digits and `.part`.
    fn candidate_path(&self, part: &str) -> Option<PathBuf> {
        let live = self.config_path.file_name()?.to_str()?;
        let digits = part
            .strip_prefix(live)?
            .strip_prefix(".new-")?
            .strip_suffix(".part")?;
        let well_formed = !digits.is_empty()
            && digits.len() <= MAX_CANDIDATE_DIGITS
            && digits.bytes().all(|byte| byte.is_ascii_digit());
        well_formed.then(|| self.config_path.with_file_name(part))
    }

    fn read_file(
        path: &Path,
        config_sha256: &str,
    ) -> Result<ActingdConfigFile, InstanceChangeRefusal> {
        let file = config::load(path).map_err(|code| {
            refusal(InstanceChangeProblem::CandidateUnreadable).caused_by(Outcome::new(code))
        })?;
        if file.config_sha256() != Some(config_sha256) {
            return Err(refusal(InstanceChangeProblem::ConfigChanged));
        }
        Ok(file)
    }

    /// A guarded binding reads only the configuration in use, byte for byte.
    fn current_file(
        &self,
        config_sha256: &str,
        in_use: &ConfigInUse,
    ) -> Result<ActingdConfigFile, InstanceChangeRefusal> {
        let file = Self::read_file(&self.config_path, config_sha256)?;
        if in_use.config_sha256 != config_sha256 || file.canonical() != Some(&in_use.canonical) {
            return Err(refusal(InstanceChangeProblem::ConfigChanged));
        }
        Ok(file)
    }

    /// Before the swap compare the live file with that start or apply too. After it the live
    /// file must be the candidate, even for an unbind: losing the whole file is never an unbind.
    fn binding_images<'a, S>(
        file: &ActingdConfigFile,
        in_use: &'a ConfigInUse,
        alias: &str,
        expected: &HandsetBindingExpectation<S>,
    ) -> Result<(&'a BindingImage, Arc<BindingImage>), InstanceChangeRefusal> {
        let disagree = || refusal(InstanceChangeProblem::ChecksDisagree).with_alias(alias);
        let read = |stage| {
            file.binding_image(stage).map_err(|problem| {
                refusal(InstanceChangeProblem::CandidateInvalid).caused_by(
                    Outcome::new(crate::codes::ActingdCode::DeviceBindingFileInvalid)
                        .device_binding_problem(problem),
                )
            })
        };
        let before = in_use.device_bindings.as_ref().ok_or_else(disagree)?;
        if before.version != expected.previous_file
            || expected.stage_ms.is_some() && read(None)?.version != before.version
        {
            return Err(disagree());
        }
        let after = read(expected.stage_ms)?;
        if !matches!(&after.version, HandsetBindingFile::Present { sha256 } if *sha256 == expected.candidate_sha256)
        {
            return Err(disagree());
        }
        // A start ignores an unused row or a row of the other system. Neither is proof of an
        // unbound phone. The host also checks both registrations against the installation keys.
        if before
            .rows
            .iter()
            .chain(after.rows.iter())
            .any(|row| in_use.handsets.get(&row.alias) != Some(&row.system()))
        {
            return Err(disagree());
        }
        Ok((before.as_ref(), after))
    }

    fn check_phones(
        file: &ActingdConfigFile,
        source: &RuntimeHandsetBinding,
        target: Option<&str>,
        old: Option<&DeviceBinding>,
        new: Option<&DeviceBinding>,
    ) -> Result<(), InstanceChangeRefusal> {
        let alias = &source.instance_alias;
        let matches_key = |row: Option<&DeviceBinding>, key: Option<&str>| match source.system {
            // The host fingerprints the registered and staged serials with the G0 fingerprinter.
            DeviceSystem::Android => row.is_some() == key.is_some(),
            DeviceSystem::Ios => row.and_then(DeviceBinding::device_key) == key,
        };
        if !matches_key(old, source.device_key.as_deref())
            || !matches_key(new, target)
            || old.map(DeviceBinding::bound_device) == new.map(DeviceBinding::bound_device)
        {
            return Err(refusal(InstanceChangeProblem::ChecksDisagree).with_alias(alias));
        }
        if source.system == DeviceSystem::Android {
            match file.explicit_adb_overlap(old, new) {
                Some(false) => {}
                Some(true) => {
                    return Err(
                        refusal(InstanceChangeProblem::OtherInstancesAffected).with_alias(alias)
                    );
                }
                None => {
                    return Err(refusal(InstanceChangeProblem::UnsupportedChange).with_alias(alias));
                }
            }
        }
        Ok(())
    }

    fn binding_file(
        &self,
        config_sha256: &str,
        in_use: &ConfigInUse,
        expected: &HandsetBindingExpectation,
        dry_run: bool,
    ) -> Result<ActingdConfigFile, InstanceChangeRefusal> {
        let source = &expected.source;
        let alias = &source.instance_alias;
        if !expected.is_well_formed(dry_run) {
            return Err(refusal(InstanceChangeProblem::UnsupportedChange));
        }
        let file = self.current_file(config_sha256, in_use)?;
        let entry = entries(&in_use.canonical)
            .iter()
            .find(|entry| entry_alias(entry) == Some(alias.as_str()))
            .ok_or_else(|| refusal(InstanceChangeProblem::ChecksDisagree).with_alias(alias))?;
        if entry.get(DEVICE_GROUP).is_some()
            || in_use.handsets.get(alias) != Some(&source.system)
            || entry_instance_id(&in_use.canonical, alias)? != source.instance_id
        {
            return Err(refusal(InstanceChangeProblem::UnsupportedChange).with_alias(alias));
        }
        let (before, after) = Self::binding_images(&file, in_use, alias, expected)?;
        let old = before.rows.get(alias);
        let new = after.rows.get(alias);
        Self::check_phones(&file, source, expected.target.device_key(), old, new)?;
        let other = |row: &&DeviceBinding| row.alias != *alias;
        let other_rows = after.rows.iter().filter(other);
        if before.rows.iter().filter(other).ne(other_rows)
            || new.is_some_and(|row| {
                let device = row.bound_device();
                after
                    .rows
                    .iter()
                    .filter(other)
                    .any(|other| other.bound_device() == device)
            })
        {
            return Err(refusal(InstanceChangeProblem::OtherInstancesAffected).with_alias(alias));
        }
        Ok(file.with_binding_image(after))
    }

    /// Compare the confirmed group with the declarations, not just the aliases whose rows
    /// differ: the scheduling key of a named group of one is also an ungrouped entry's key.
    fn group_binding_file(
        &self,
        config_sha256: &str,
        in_use: &ConfigInUse,
        expected: &HandsetGroupBindingExpectation,
        dry_run: bool,
    ) -> Result<ActingdConfigFile, InstanceChangeRefusal> {
        if !expected.is_well_formed(dry_run) {
            return Err(refusal(InstanceChangeProblem::UnsupportedChange));
        }
        let file = self.current_file(config_sha256, in_use)?;
        let source = &expected.source;
        let disagree = || refusal(InstanceChangeProblem::ChecksDisagree);
        let first = source.members.first().ok_or_else(disagree)?;
        let mut remaining = entries(&in_use.canonical)
            .iter()
            .filter(|entry| entry_group(entry) == Some(source.device_group.as_str()))
            .map(entry_alias)
            .collect::<Option<BTreeSet<_>>>()
            .ok_or_else(disagree)?;
        let confirmed = source
            .members
            .iter()
            .map(|member| member.instance_alias.as_str());
        if remaining.iter().copied().ne(confirmed) {
            return Err(disagree());
        }
        let anchor = source.anchor().ok_or_else(disagree)?;
        for member in &source.members {
            let alias = &member.instance_alias;
            if in_use.handsets.get(alias) != Some(&member.system)
                || entry_instance_id(&in_use.canonical, alias)? != member.instance_id
                || in_use.device_keys.get(alias) != Some(&anchor)
            {
                return Err(disagree().with_alias(alias));
            }
        }
        let (before, after) = Self::binding_images(&file, in_use, &first.instance_alias, expected)?;
        let old = before
            .rows
            .get(&first.instance_alias)
            .ok_or_else(disagree)?;
        let new = after.rows.get(&first.instance_alias).ok_or_else(disagree)?;
        // Every member must have this same pair of phones. Check it once against explicit
        // endpoints too, before the assembly can register a new device label.
        Self::check_phones(
            &file,
            first,
            expected.target.device_key(),
            Some(old),
            Some(new),
        )?;
        let (previous, target) = (old.bound_device(), new.bound_device());
        if before.rows.iter().count() != after.rows.iter().count() {
            return Err(disagree());
        }
        for (was, now) in before.rows.iter().zip(after.rows.iter()) {
            if was.alias != now.alias {
                return Err(disagree());
            }
            if remaining.remove(was.alias.as_str()) {
                if was.bound_device() != previous
                    || now.bound_device() != target
                    || now.bound_at_unix_ms != new.bound_at_unix_ms
                    || now.bound_via != DeviceBoundVia::Cli
                {
                    return Err(disagree().with_alias(&was.alias));
                }
            } else if was != now || was.bound_device() == target || was.bound_device() == previous {
                return Err(
                    refusal(InstanceChangeProblem::OtherInstancesAffected).with_alias(&was.alias)
                );
            }
        }
        if !remaining.is_empty() {
            return Err(disagree());
        }
        Ok(file.with_binding_image(after))
    }

    /// Assemble by the start's steps up to the comparison, including the group checks and adb
    /// requirement. Only a dry run of a configuration edit supposes rows. A guarded binding
    /// always carries the precise private image that was checked above.
    fn assemble_file(
        file: ActingdConfigFile,
        in_use: &ConfigInUse,
        suppose: bool,
    ) -> Result<Candidate, InstanceChangeRefusal> {
        let Some(canonical) = file.canonical().cloned() else {
            return Err(refusal(InstanceChangeProblem::CandidateUnreadable));
        };
        duplicates(&canonical)?;
        let handsets = file.handset_systems();
        let joining = joining_members(in_use, &canonical, &handsets)?;
        leaves_group(in_use, &canonical)?;
        swaps_in_group(in_use, &canonical, &handsets)?;
        let file = if suppose {
            let leaving = in_use
                .handsets
                .keys()
                .filter(|alias| !handsets.contains_key(*alias))
                .cloned()
                .collect();
            file.supposing(config::SupposedBindings { joining, leaving })
        } else {
            file
        };
        let assembly = crate::assemble_configuration(file).map_err(|error| invalid(&error))?;
        crate::require_adb(&assembly.adb_requirement).map_err(|error| invalid(&error))?;
        Ok(Candidate {
            canonical,
            handsets,
            assembly,
        })
    }
}

/// The comparison of `candidate` with the configuration in use (module documentation): the one
/// instance's change, or the refusal of what is no change this reader makes.
fn judge(in_use: &ConfigInUse, candidate: &Candidate) -> Result<Judged, InstanceChangeRefusal> {
    let change = single_instance_change(&in_use.canonical, &candidate.canonical)?;
    if change.kind == InstanceChangeKind::ExternalRunners {
        // Workflow #501 E1 (module documentation): no entry differs, so there is no instance to
        // name, no device key that could move, and no private binding row that is this change's: a
        // row bound since the start is not in use before the next start, whether this file is
        // applied or not.
        return Ok(Judged {
            change,
            instance: None,
        });
    }
    // Hot slice 6 (module documentation): the file is the one in use, and one handset's row alone is not.
    if change.kind == InstanceChangeKind::Unchanged
        && let Some(alias) = bound_anew(in_use, candidate)
    {
        let instance_id = entry_instance_id(&in_use.canonical, &alias)?;
        return Ok(Judged {
            change: OneInstance {
                kind: InstanceChangeKind::Change,
                alias: Some(alias.clone()),
                changed_members: vec![DEVICE_BINDING_MEMBER.to_owned()],
            },
            instance: Some((alias, instance_id)),
        });
    }
    let mut swapped = false;
    let instance = match &change.alias {
        None => None,
        Some(alias) => {
            // Workflow #513 B1-H1 (the coordinator's ruling 40): a handset added is made; since
            // 0.12.196 (module documentation) a change of the entry of one the start bound too, and
            // since 0.12.197 its removal. That the row of one changed is the same now is
            // `rows_differing`'s below.
            let handset = in_use.handsets.get(alias);
            let is_handset = candidate.handsets.get(alias);
            // Since 0.12.201 (module documentation, "An emulator and a phone").
            swapped = change.kind == InstanceChangeKind::Change
                && handset.is_some() != is_handset.is_some();
            let made = match (handset, is_handset) {
                (None, None) => true,
                (None, Some(_)) => {
                    change.kind == InstanceChangeKind::Add
                        || swapped && names_its_emulator(&in_use.canonical, alias)
                }
                (Some(was), None) => {
                    in_use.binds(alias, *was)
                        && (change.kind == InstanceChangeKind::Remove
                            || swapped && names_its_emulator(&candidate.canonical, alias))
                }
                (Some(was), Some(is)) => {
                    change.kind == InstanceChangeKind::Change
                        && was == is
                        && in_use.binds(alias, *was)
                }
            };
            if !made {
                return Err(refusal(InstanceChangeProblem::UnsupportedChange)
                    .with_alias(alias)
                    .with_keys(member_paths(alias, &change.changed_members)));
            }
            // Workflow #513 B1-4 (module documentation): the members only a restart takes, the
            // `instance_id` among them, and of a handset's entry its device and its application.
            let member_change = match handset {
                _ if swapped => swap_member_change,
                Some(_) => handset_member_change,
                None => instance_member_change,
            };
            let restart = change
                .changed_members
                .iter()
                .filter(|member| member_change(member).is_none())
                .cloned()
                .collect::<Vec<_>>();
            if !restart.is_empty() {
                return Err(refusal(InstanceChangeProblem::UnsupportedChange)
                    .with_alias(alias)
                    .with_keys(member_paths(alias, &restart)));
            }
            // The id of an added instance is the candidate's; of any other, the file's in use.
            let source = match change.kind {
                InstanceChangeKind::Add => &candidate.canonical,
                _ => &in_use.canonical,
            };
            Some((alias.clone(), entry_instance_id(source, alias)?))
        }
    };
    let rebound = rows_differing(
        in_use.device_bindings.as_ref().map(|image| &image.rows),
        candidate
            .assembly
            .device_bindings
            .as_ref()
            .map(|image| &image.rows),
        change.alias.as_deref().map(|alias| {
            let row_kept = change.kind == InstanceChangeKind::Change && !swapped;
            (alias, row_kept)
        }),
    );
    if !rebound.is_empty() {
        return Err(refusal(InstanceChangeProblem::UnsupportedChange).with_aliases(rebound));
    }
    let candidate_keys = candidate.assembly.device_groups.device_keys_by_alias();
    let moved = in_use
        .device_keys
        .keys()
        .chain(candidate_keys.keys())
        .filter(|alias| change.alias.as_ref() != Some(*alias))
        .filter(|alias| in_use.device_keys.get(*alias) != candidate_keys.get(*alias))
        .cloned()
        .collect::<BTreeSet<_>>();
    if !moved.is_empty() {
        let refused = refusal(InstanceChangeProblem::OtherInstancesAffected).with_aliases(moved);
        return Err(match (&change.alias, change.kind) {
            // Module documentation: the new id is smaller than every other of its group.
            (Some(alias), InstanceChangeKind::Add) => refused
                .with_alias(alias)
                .with_keys(key_path(&entry_path(alias), INSTANCE_ID)),
            (Some(alias), _) => refused.with_alias(alias),
            (None, _) => refused,
        });
    }
    Ok(Judged { change, instance })
}

/// Workflow #437 AG-1 (module documentation; the coordinator's rulings of 12-05, 6a, 7 and 16):
/// the entries of `candidate` of an alias `in_use` has no entry of, whose `device_group` another entry
/// of `candidate` names too. Since 0.12.197 a handset (`handsets`, those of `candidate`) whose group's
/// other members are all handsets of its own device system joins them: each such, by alias, with the
/// member whose device it joins (one the configuration in use binds before any other). The first other
/// one, in the file's order, is `unsupported_change` naming it (`alias`), its entry's `device_group`
/// (`keys`) and the group's other members (`aliases`). Judged by the entries' declarations, and (fix
/// round 1, ruling 16) whatever else the two differ in; an entry without a group, and the first member
/// of a group, alone in it, are left to the steps after it.
fn joining_members(
    in_use: &ConfigInUse,
    candidate: &Value,
    handsets: &BTreeMap<String, DeviceSystem>,
) -> Result<BTreeMap<String, String>, InstanceChangeRefusal> {
    let known = entries(&in_use.canonical)
        .iter()
        .filter_map(entry_alias)
        .collect::<BTreeSet<_>>();
    let mut joining = BTreeMap::new();
    let listed = entries(candidate);
    for entry in listed {
        let (Some(alias), Some(group)) = (entry_alias(entry), entry_group(entry)) else {
            continue;
        };
        if known.contains(alias) {
            continue;
        }
        let members = listed
            .iter()
            .filter(|other| entry_alias(other) != Some(alias))
            .filter(|other| entry_group(other) == Some(group))
            .filter_map(entry_alias)
            .map(str::to_owned)
            .collect::<BTreeSet<_>>();
        let Some(first) = members.first() else {
            continue;
        };
        let system = handsets.get(alias);
        if system.is_some() && members.iter().all(|member| handsets.get(member) == system) {
            let joined = members
                .iter()
                .find(|member| system.is_some_and(|system| in_use.binds(member, *system)))
                .unwrap_or(first);
            joining.insert(alias.to_owned(), joined.clone());
            continue;
        }
        return Err(refusal(InstanceChangeProblem::UnsupportedChange)
            .with_alias(alias)
            .with_keys(key_path(
                &entry_path(alias),
                actingcommand_runtime_config::DEVICE_GROUP,
            ))
            .with_aliases(members));
    }
    Ok(joining)
}

/// Workflow #513 B1-3a (module documentation; the coordinator's ruling 67): the first entry of
/// `in_use`, in its order, of an alias `candidate` has no entry of, that names a `device_group`:
/// `unsupported_change` naming it (`alias`), its entry's `device_group` (`keys`) and the group's
/// other members in use (`aliases`, none when it was alone in its group). Judged by the entries'
/// declarations alone, before the comparison, whatever else the two differ in, so a removed member
/// takes the restart path rather than a refusal for the device key it leaves to another member. Since
/// 0.12.197 a handset is refused so only while others of its group are keyed by its id, as only their
/// keys move with it.
fn leaves_group(in_use: &ConfigInUse, candidate: &Value) -> Result<(), InstanceChangeRefusal> {
    let kept = entries(candidate)
        .iter()
        .filter_map(entry_alias)
        .collect::<BTreeSet<_>>();
    let listed = entries(&in_use.canonical);
    for entry in listed {
        let (Some(alias), Some(group)) = (entry_alias(entry), entry_group(entry)) else {
            continue;
        };
        if kept.contains(alias) {
            continue;
        }
        let members = listed
            .iter()
            .filter(|other| entry_alias(other) != Some(alias))
            .filter(|other| entry_group(other) == Some(group))
            .filter_map(entry_alias)
            .map(str::to_owned)
            .collect::<BTreeSet<_>>();
        if in_use.handsets.contains_key(alias)
            && !members
                .iter()
                .any(|member| in_use.keys_device_of(alias, member))
        {
            continue;
        }
        return Err(refusal(InstanceChangeProblem::UnsupportedChange)
            .with_alias(alias)
            .with_keys(key_path(
                &entry_path(alias),
                actingcommand_runtime_config::DEVICE_GROUP,
            ))
            .with_aliases(members));
    }
    Ok(())
}

/// Since 0.12.201 (module documentation, "An emulator and a phone"): the first entry of `candidate`, in its
/// order, that is a phone's in one of the two files (`handsets`, those of `candidate`) and an emulator's in
/// the other, and that names a `device_group` in either: `unsupported_change` naming it (`alias`), its
/// entry's `device_group` (`keys`) and the other members of the groups it names (`aliases`, none when it is
/// alone). Judged by the entries' declarations alone, before the assembly, as [`leaves_group`].
fn swaps_in_group(
    in_use: &ConfigInUse,
    candidate: &Value,
    handsets: &BTreeMap<String, DeviceSystem>,
) -> Result<(), InstanceChangeRefusal> {
    let before = entries(&in_use.canonical);
    let after = entries(candidate);
    for entry in after {
        let Some(alias) = entry_alias(entry) else {
            continue;
        };
        let Some(was) = before
            .iter()
            .find(|other| entry_alias(other) == Some(alias))
        else {
            continue;
        };
        if in_use.handsets.contains_key(alias) == handsets.contains_key(alias) {
            continue;
        }
        let groups = [(before, entry_group(was)), (after, entry_group(entry))];
        if groups.iter().all(|(_, group)| group.is_none()) {
            continue;
        }
        let members = groups
            .iter()
            .filter(|(_, group)| group.is_some())
            .flat_map(|(listed, group)| {
                listed
                    .iter()
                    .filter(move |other| entry_group(other) == *group)
            })
            .filter_map(entry_alias)
            .filter(|other| *other != alias)
            .map(str::to_owned)
            .collect::<BTreeSet<_>>();
        return Err(refusal(InstanceChangeProblem::UnsupportedChange)
            .with_alias(alias)
            .with_keys(key_path(
                &entry_path(alias),
                actingcommand_runtime_config::DEVICE_GROUP,
            ))
            .with_aliases(members));
    }
    Ok(())
}

/// Workflow #513 B1-H1 (module documentation; the coordinator's ruling 44): the aliases whose
/// private binding rows the file's assembly bound (`candidate`) do not agree with those in use,
/// none when all do: by alias, every row of another alias than `target`'s equal (`None`, a file not
/// read, binds nothing). The row of `target`, the one instance of the change and whether it keeps its row:
/// of one changed on the device it is on, the same on both sides, or on the file's side alone; of one
/// added or removed (since 0.12.197), whatever it is, as nothing that runs is bound by it; and (since
/// 0.12.201) of one moved between an emulator and a phone, whatever it is, as the change registers it by
/// the row the file's assembly read. Fix round 1 (the coordinator's ruling 57): the refusal names them.
fn rows_differing(
    in_use: Option<&DeviceBindings>,
    candidate: Option<&DeviceBindings>,
    target: Option<(&str, bool)>,
) -> BTreeSet<String> {
    let by_alias = |rows: Option<&DeviceBindings>| -> BTreeMap<String, DeviceBinding> {
        rows.into_iter()
            .flat_map(DeviceBindings::iter)
            .map(|row| (row.alias.clone(), row.clone()))
            .collect()
    };
    let (was, is) = (by_alias(in_use), by_alias(candidate));
    was.keys()
        .chain(is.keys())
        .filter(|alias| {
            let (was_row, is_row) = (was.get(*alias), is.get(*alias));
            match target {
                Some((target, row_kept)) if target == alias.as_str() => {
                    row_kept && was_row.is_some() && was_row != is_row
                }
                _ => was_row != is_row,
            }
        })
        .cloned()
        .collect()
}

/// Hot slice 6 (module documentation): of two files of one canonical form, the one handset whose private
/// binding row differs, when it is the only alias whose row does and the row it has now, if any, is of
/// its own device system, as the assembly binds one.
fn bound_anew(in_use: &ConfigInUse, candidate: &Candidate) -> Option<String> {
    let rows = candidate
        .assembly
        .device_bindings
        .as_ref()
        .map(|image| &image.rows);
    let before = in_use.device_bindings.as_ref().map(|image| &image.rows);
    let mut differing = rows_differing(before, rows, None).into_iter();
    let (Some(alias), None) = (differing.next(), differing.next()) else {
        return None;
    };
    let system = in_use.handsets.get(&alias)?;
    rows.and_then(|rows| rows.get(&alias))
        .is_none_or(|row| row.system() == *system)
        .then_some(alias)
}

/// The start's remaining steps of a judged file (module documentation): the admission of the one
/// instance's resource package (`alias`; none for a change of no instance), then the recognition
/// bindings, whose row joins the manifest, as a start takes them.
fn finish(
    assembly: config::RuntimeAssembly,
    alias: Option<&str>,
) -> Result<Finished, InstanceChangeRefusal> {
    let config::RuntimeAssembly {
        host,
        provider,
        manifest,
        resource_packages,
        recognition_packages,
        emulator_autostart,
        ..
    } = assembly;
    let configured = resource_packages
        .into_iter()
        .filter(|(configured, _)| Some(configured.as_str()) == alias)
        .collect::<BTreeMap<_, _>>();
    let admitted = crate::admit_resource_packages(&configured).map_err(|error| invalid(&error))?;
    let host = host
        .with_resource_packages(admitted)
        .with_emulator_autostart(emulator_autostart);
    let (kept, recognition) =
        config::recognition_package::start_bindings(&recognition_packages, &host);
    let host = host.with_recognition_packages(kept);
    let mut manifest = manifest;
    let host = match recognition {
        Some(row) => {
            manifest.subsystems.push(row.clone());
            host.with_config_subsystem(row)
        }
        None => host,
    };
    Ok(Finished {
        manifest,
        host,
        discovery_bound: provider.discovery_bound(),
        provider,
    })
}

/// Workflow #515 CATALOG-PREFLIGHT: of the instance `alias` a change of `kind` adds, the game and
/// server the file's policy facts bind it to, as a start of the file hands them the host (`host`):
/// the host's dry run composes the scheduler workbench's rules with it bound. `None` for any other
/// change, and for an instance without a row in `policy.facts.instances`.
fn added_binding(
    kind: &InstanceChangeKind,
    alias: Option<&str>,
    host: &actingcommand_runtime_host::RuntimeHostConfig,
) -> Option<(String, String)> {
    if *kind != InstanceChangeKind::Add {
        return None;
    }
    let alias = alias?;
    host.policy_inputs()?
        .facts()
        .instances
        .iter()
        .find(|row| row.instance_id == alias)
        .map(|row| (row.game_id.clone(), row.server_id.clone()))
}

impl InstanceReassembler for ConfigReassembler {
    fn reassemble_candidate(
        &self,
        part: &str,
        config_sha256: &str,
    ) -> Result<ReassembledCandidate, InstanceChangeRefusal> {
        let path = self
            .candidate_path(part)
            .ok_or_else(|| refusal(InstanceChangeProblem::CandidateNameInvalid))?;
        let in_use = held(&self.in_use);
        let file = Self::read_file(&path, config_sha256)?;
        let candidate = Self::assemble_file(file, &in_use, true)?;
        let Judged { change, instance } = judge(&in_use, &candidate)?;
        drop(in_use);
        let finished = finish(candidate.assembly, change.entry_of())?;
        let added_binding = added_binding(&change.kind, change.alias.as_deref(), &finished.host);
        Ok(ReassembledCandidate {
            config_sha256: config_sha256.to_owned(),
            kind: change.kind,
            instance,
            changed_members: change.changed_members,
            manifest: finished.manifest,
            discovery_bound: finished.discovery_bound,
            added_binding,
        })
    }

    fn reassemble_configuration(
        &self,
        config_sha256: &str,
        discovered: &[DiscoveredPlace],
    ) -> Result<AppliedConfiguration, InstanceChangeRefusal> {
        self.application(config_sha256, discovered, None, false)
    }

    fn reassemble_binding(
        &self,
        config_sha256: &str,
        expected: &HandsetBindingExpectation,
        dry_run: bool,
        discovered: &[DiscoveredPlace],
    ) -> Result<AppliedConfiguration, InstanceChangeRefusal> {
        self.application(config_sha256, discovered, Some(expected), dry_run)
    }

    fn verify_binding(
        &self,
        config_sha256: &str,
        expected: &HandsetBindingExpectation,
        dry_run: bool,
    ) -> Result<(), InstanceChangeRefusal> {
        self.binding_file(config_sha256, &held(&self.in_use), expected, dry_run)
            .map(drop)
    }

    fn adopt(&self, config_sha256: &str) -> bool {
        self.take_pending(config_sha256, |for_change| {
            matches!(for_change, PendingFor::Configuration)
        })
    }

    fn adopt_binding(&self, config_sha256: &str, expected: &HandsetBindingExpectation) -> bool {
        self.take_pending(config_sha256, |for_change| {
            matches!(for_change, PendingFor::Handset(read) if read.as_ref() == expected)
        })
    }

    fn reassemble_group_binding(
        &self,
        config_sha256: &str,
        expected: &HandsetGroupBindingExpectation,
        dry_run: bool,
        discovered: &[DiscoveredPlace],
    ) -> Result<AppliedGroupBinding, InstanceChangeRefusal> {
        if !dry_run {
            *held(&self.pending) = None;
        }
        let in_use = held(&self.in_use);
        let file = self.group_binding_file(config_sha256, &in_use, expected, dry_run)?;
        let candidate = Self::assemble_file(file, &in_use, false)?;
        let source = &expected.source;
        if !candidate.keeps_selection(&in_use)
            || candidate.handsets != in_use.handsets
            || source.members.iter().any(|member| {
                candidate
                    .assembly
                    .unbound_handsets
                    .contains(&member.instance_alias)
            })
        {
            return Err(refusal(InstanceChangeProblem::ChecksDisagree));
        }
        drop(in_use);

        // Only the binding rows changed, so no entry's package is replaced. Build all
        // registrations from this one assembly, preserving the host's configuration order.
        let (assembly, next) = candidate.into_whole(config_sha256);
        let finished = finish(assembly, None)?;
        let members = finished
            .provider
            .into_handset_group(&source.device_group, discovered)
            .map_err(|cause| refusal(InstanceChangeProblem::CandidateInvalid).caused_by(cause))?;
        if members.len() != source.members.len()
            || members
                .iter()
                .zip(&source.members)
                .any(|(spec, confirmed)| {
                    spec.alias() != confirmed.instance_alias
                        || spec.instance_id() != confirmed.instance_id
                        || !matches!(
                            spec.mode(),
                            actingcommand_runtime_host::InstanceMode::Real(_)
                        )
                })
        {
            return Err(refusal(InstanceChangeProblem::ChecksDisagree));
        }
        let anchor = source
            .members
            .iter()
            .min_by_key(|member| member.instance_id)
            .ok_or_else(|| refusal(InstanceChangeProblem::ChecksDisagree))?;
        if !dry_run {
            *held(&self.pending) = Some(Pending {
                config_sha256: config_sha256.to_owned(),
                for_change: PendingFor::Group(Box::new(expected.clone())),
                next,
            });
        }
        Ok(AppliedGroupBinding {
            candidate: ReassembledCandidate {
                config_sha256: config_sha256.to_owned(),
                kind: InstanceChangeKind::Change,
                instance: Some((anchor.instance_alias.clone(), anchor.instance_id)),
                changed_members: vec![DEVICE_BINDING_MEMBER.to_owned()],
                manifest: finished.manifest,
                discovery_bound: finished.discovery_bound,
                added_binding: None,
            },
            host: finished.host,
            members,
        })
    }

    fn verify_group_binding(
        &self,
        config_sha256: &str,
        expected: &HandsetGroupBindingExpectation,
        dry_run: bool,
    ) -> Result<(), InstanceChangeRefusal> {
        self.group_binding_file(config_sha256, &held(&self.in_use), expected, dry_run)
            .map(drop)
    }

    fn adopt_group_binding(
        &self,
        config_sha256: &str,
        expected: &HandsetGroupBindingExpectation,
    ) -> bool {
        self.take_pending(
            config_sha256,
            |for_change| matches!(for_change, PendingFor::Group(read) if read.as_ref() == expected),
        )
    }
}

impl ConfigReassembler {
    /// A binding preflight builds the same replacement registration as the apply, but does
    /// not leave an adoptable change. Both must agree with the ordinary hot-change comparison.
    fn application(
        &self,
        config_sha256: &str,
        discovered: &[DiscoveredPlace],
        binding: Option<&HandsetBindingExpectation>,
        dry_run: bool,
    ) -> Result<AppliedConfiguration, InstanceChangeRefusal> {
        if !dry_run {
            *held(&self.pending) = None;
        }
        let in_use = held(&self.in_use);
        let file = match binding {
            Some(expected) => self.binding_file(config_sha256, &in_use, expected, dry_run)?,
            None => Self::read_file(&self.config_path, config_sha256)?,
        };
        let candidate = Self::assemble_file(file, &in_use, false)?;
        let Judged { change, instance } = judge(&in_use, &candidate)?;
        if let Some(expected) = binding {
            let source = &expected.source;
            let assembly = &candidate.assembly;
            let unbound = assembly.unbound_handsets.contains(&source.instance_alias);
            if !change.rebinds()
                || instance != Some((source.instance_alias.clone(), source.instance_id))
                || unbound != expected.target.device_key().is_none()
                || !candidate.keeps_selection(&in_use)
            {
                return Err(refusal(InstanceChangeProblem::ChecksDisagree)
                    .with_alias(&source.instance_alias));
            }
        }
        drop(in_use);
        // Workflow #513 B1-4: the application a changed entry names, when it differs.
        let application_id = match &change.alias {
            Some(alias)
                if change
                    .changed_members
                    .iter()
                    .any(|member| member == APPLICATION_ID_MEMBER) =>
            {
                entry_application_id(&candidate.canonical, alias)
            }
            _ => None,
        };
        let (assembly, next) = if change.kind == InstanceChangeKind::ExternalRunners {
            (candidate.assembly, Taken::Canonical(candidate.canonical))
        } else {
            candidate.into_whole(config_sha256)
        };
        let finished = finish(assembly, change.entry_of())?;
        let added_binding = added_binding(&change.kind, change.alias.as_deref(), &finished.host);
        // Since 0.12.200 (module documentation) the entry of a changed emulator is registered anew. Hot
        // slice 6: a handset bound anew takes the registration it has over the new row.
        let registers = match change.kind {
            InstanceChangeKind::Add => true,
            InstanceChangeKind::Change => {
                change.rebinds()
                    || change
                        .changed_members
                        .iter()
                        .any(|member| EMULATOR_MEMBERS.contains(&member.as_str()))
            }
            _ => false,
        };
        let added = match &change.alias {
            Some(alias) if registers => match finished.provider.into_added(alias, discovered) {
                Some(Ok(added)) => Some(added),
                Some(Err(cause)) => {
                    return Err(refusal(InstanceChangeProblem::CandidateInvalid)
                        .with_alias(alias)
                        .caused_by(cause));
                }
                None => None,
            },
            _ => None,
        };
        if binding.is_some() && !matches!(&added, Some(AddedInstance::Registered(_))) {
            return Err(refusal(InstanceChangeProblem::UnsupportedChange));
        }
        if !dry_run {
            *held(&self.pending) = Some(Pending {
                config_sha256: config_sha256.to_owned(),
                for_change: match binding {
                    Some(expected) => PendingFor::Handset(Box::new(expected.clone())),
                    None => PendingFor::Configuration,
                },
                next,
            });
        }
        Ok(AppliedConfiguration {
            candidate: ReassembledCandidate {
                config_sha256: config_sha256.to_owned(),
                kind: change.kind,
                instance,
                changed_members: change.changed_members,
                manifest: finished.manifest,
                discovery_bound: finished.discovery_bound,
                added_binding,
            },
            host: finished.host,
            added,
            application_id,
        })
    }

    fn take_pending(
        &self,
        config_sha256: &str,
        matches_change: impl FnOnce(&PendingFor) -> bool,
    ) -> bool {
        let Some(pending) = held(&self.pending).take_if(|pending| {
            pending.config_sha256 == config_sha256 && matches_change(&pending.for_change)
        }) else {
            return false;
        };
        let mut in_use = held(&self.in_use);
        match pending.next {
            Taken::Whole(next) => *in_use = next,
            Taken::Canonical(canonical) => {
                in_use.canonical = canonical;
                in_use.config_sha256 = pending.config_sha256;
            }
        }
        true
    }
}

/// The instance id of `alias`'s entry in `canonical`, as the entry names it.
fn entry_instance_id(canonical: &Value, alias: &str) -> Result<InstanceId, InstanceChangeRefusal> {
    entries(canonical)
        .iter()
        .find(|entry| entry_alias(entry) == Some(alias))
        .and_then(|entry| entry.get(INSTANCE_ID))
        .and_then(|id| serde_json::from_value::<InstanceId>(id.clone()).ok())
        .ok_or_else(|| refusal(InstanceChangeProblem::CandidateInvalid))
}

/// Workflow #513 B1-4: the `application_id` of `alias`'s entry in `canonical`, as the entry names
/// it; `None` for an entry that names none.
fn entry_application_id(canonical: &Value, alias: &str) -> Option<String> {
    entries(canonical)
        .iter()
        .find(|entry| entry_alias(entry) == Some(alias))
        .and_then(|entry| entry.get(APPLICATION_ID_MEMBER))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// Two entries of one alias or of one instance id, which a start's registry refuses
/// (`duplicate_instance_alias`, `duplicate_instance_id`): `candidate_invalid` caused by that code.
fn duplicates(canonical: &Value) -> Result<(), InstanceChangeRefusal> {
    let mut aliases = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for entry in entries(canonical) {
        if let Some(alias) = entry_alias(entry)
            && !aliases.insert(alias)
        {
            return Err(refusal(InstanceChangeProblem::CandidateInvalid)
                .caused_by(Outcome::new(HostCode::DuplicateInstanceAlias)));
        }
        if let Some(id) = entry.get(INSTANCE_ID)
            && !ids.insert(id.to_string())
        {
            return Err(refusal(InstanceChangeProblem::CandidateInvalid)
                .caused_by(Outcome::new(HostCode::DuplicateInstanceId)));
        }
    }
    Ok(())
}

/// The `instances[]` entries of a canonical form.
fn entries(canonical: &Value) -> &[Value] {
    canonical
        .get(INSTANCES)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// The rows of `policy.facts.instances` of a canonical form.
fn rows(canonical: &Value) -> &[Value] {
    canonical
        .pointer(POLICY_ROWS)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn entry_alias(entry: &Value) -> Option<&str> {
    entry.get(ALIAS).and_then(Value::as_str)
}

fn row_alias(row: &Value) -> Option<&str> {
    row.get(INSTANCE_ID).and_then(Value::as_str)
}

/// Workflow #437 AG-1: the `device_group` an entry names, if any.
fn entry_group(entry: &Value) -> Option<&str> {
    entry
        .get(actingcommand_runtime_config::DEVICE_GROUP)
        .and_then(Value::as_str)
}

/// Since 0.12.201: whether `alias`'s entry in `canonical` names its emulator by number or by name, as the
/// Runtime finds one (an entry that gives an address, or a fixture, names neither).
fn names_its_emulator(canonical: &Value, alias: &str) -> bool {
    let [by_index, by_name, _] = EMULATOR_MEMBERS;
    entries(canonical)
        .iter()
        .find(|entry| entry_alias(entry) == Some(alias))
        .is_some_and(|entry| {
            [by_index, by_name]
                .iter()
                .any(|member| entry.get(*member).is_some_and(|value| !value.is_null()))
        })
}

/// One instance's part of a canonical form: its entries and its rows (one each in a file a
/// start takes).
#[derive(Default, PartialEq)]
struct Part<'a> {
    entries: Vec<&'a Value>,
    rows: Vec<&'a Value>,
}

/// Every instance's part of a canonical form, by alias.
fn parts(canonical: &Value) -> BTreeMap<&str, Part<'_>> {
    let mut parts = BTreeMap::<&str, Part<'_>>::new();
    for entry in entries(canonical) {
        if let Some(alias) = entry_alias(entry) {
            parts.entry(alias).or_default().entries.push(entry);
        }
    }
    for row in rows(canonical) {
        if let Some(alias) = row_alias(row) {
            parts.entry(alias).or_default().rows.push(row);
        }
    }
    parts
}

/// A canonical form without `alias`'s entries and rows; every other member as it is.
fn without(canonical: &Value, alias: &str) -> Value {
    let mut canonical = canonical.clone();
    if let Some(Value::Array(entries)) = canonical.get_mut(INSTANCES) {
        entries.retain(|entry| entry_alias(entry) != Some(alias));
    }
    if let Some(Value::Array(rows)) = canonical.pointer_mut(POLICY_ROWS) {
        rows.retain(|row| row_alias(row) != Some(alias));
    }
    canonical
}

/// What [`single_instance_change`] found: the kind, the instance's alias (none for
/// `unchanged` and, Workflow #501 E1, for `external_runners`), and for `change` the members of its
/// part that differ (for `external_runners`, the runners that do).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct OneInstance {
    pub(crate) kind: InstanceChangeKind,
    pub(crate) alias: Option<String>,
    pub(crate) changed_members: Vec<String>,
}

impl OneInstance {
    /// Hot slice 6: whether the change is a handset's bound anew, its entry as it was.
    fn rebinds(&self) -> bool {
        self.changed_members == [DEVICE_BINDING_MEMBER]
    }

    /// The alias of the instance whose entry is added, removed or changed, whose resource package the
    /// start's steps admit again; none when no entry is ([`Self::rebinds`]).
    fn entry_of(&self) -> Option<&str> {
        self.alias.as_deref().filter(|_| !self.rebinds())
    }
}

/// The comparison of the canonical forms (module documentation): `in_use` and `candidate` differ
/// in one instance's part at most, or (Workflow #501 E1) in their section `external_runners` alone,
/// or `not_single_instance` with the key paths that differ.
pub(crate) fn single_instance_change(
    in_use: &Value,
    candidate: &Value,
) -> Result<OneInstance, InstanceChangeRefusal> {
    let before = parts(in_use);
    let after = parts(candidate);
    let differing = before
        .keys()
        .chain(after.keys())
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|alias| before.get(alias) != after.get(alias))
        .collect::<Vec<_>>();
    let not_single = |before: &Value, after: &Value| {
        refusal(InstanceChangeProblem::NotSingleInstance).with_keys(differing_paths(before, after))
    };
    let alias = match differing.as_slice() {
        [] if in_use == candidate => {
            return Ok(OneInstance {
                kind: InstanceChangeKind::Unchanged,
                alias: None,
                changed_members: Vec::new(),
            });
        }
        [] => {
            return match changed_runners(in_use, candidate) {
                Some(changed_members) => Ok(OneInstance {
                    kind: InstanceChangeKind::ExternalRunners,
                    alias: None,
                    changed_members,
                }),
                None => Err(not_single(in_use, candidate)),
            };
        }
        [alias] => *alias,
        _ => return Err(not_single(in_use, candidate)),
    };
    let (in_use_rest, candidate_rest) = (without(in_use, alias), without(candidate, alias));
    if in_use_rest != candidate_rest {
        return Err(not_single(&in_use_rest, &candidate_rest));
    }
    let empty = Part::default();
    let was = before.get(alias).unwrap_or(&empty);
    let is = after.get(alias).unwrap_or(&empty);
    let kind = match (was.entries.as_slice(), is.entries.as_slice()) {
        ([], [_]) => InstanceChangeKind::Add,
        ([_], []) => InstanceChangeKind::Remove,
        ([_], [_]) => InstanceChangeKind::Change,
        // A row without an entry, or two entries of one alias: no instance's change.
        _ => return Err(not_single(in_use, candidate)),
    };
    // Its place (module documentation): the entries' and the rows' lists named where it is not.
    let mut misplaced = Vec::new();
    if !in_place(entries(in_use), entries(candidate), entry_alias, alias) {
        misplaced.push(INSTANCES.to_owned());
    }
    if !in_place(rows(in_use), rows(candidate), row_alias, alias) {
        misplaced.push(POLICY_ROWS_PATH.to_owned());
    }
    if !misplaced.is_empty() {
        return Err(refusal(InstanceChangeProblem::NotSingleInstance).with_keys(misplaced));
    }
    let mut changed_members = Vec::new();
    if let ([Value::Object(was_entry)], [Value::Object(is_entry)]) =
        (was.entries.as_slice(), is.entries.as_slice())
    {
        changed_members.extend(
            was_entry
                .keys()
                .chain(is_entry.keys())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .filter(|member| was_entry.get(*member) != is_entry.get(*member))
                .cloned(),
        );
    }
    if kind == InstanceChangeKind::Change && was.rows != is.rows {
        changed_members.push(POLICY_ROWS_PATH.to_owned());
    }
    Ok(OneInstance {
        kind,
        alias: Some(alias.to_owned()),
        changed_members: if kind == InstanceChangeKind::Change {
            changed_members
        } else {
            Vec::new()
        },
    })
}

/// Workflow #501 E1 (module documentation): what differs when `in_use` and `candidate`, which
/// differ, are equal without their section `external_runners`: the path of each runner that one of
/// them alone has or that they write otherwise, in identifier order, or the section's own when no
/// runner differs (one file names it, even empty, and the other does not). `None` when anything else
/// differs too.
fn changed_runners(in_use: &Value, candidate: &Value) -> Option<Vec<String>> {
    let rest = |canonical: &Value| {
        let mut canonical = canonical.clone();
        if let Some(members) = canonical.as_object_mut() {
            members.remove(EXTERNAL_RUNNERS);
        }
        canonical
    };
    if rest(in_use) != rest(candidate) {
        return None;
    }
    let runners = |canonical: &Value| -> BTreeMap<String, Value> {
        canonical
            .get(EXTERNAL_RUNNERS)
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(id, entry)| (id.clone(), entry.clone()))
            .collect()
    };
    let (was, is) = (runners(in_use), runners(candidate));
    let changed = was
        .keys()
        .chain(is.keys())
        .filter(|id| was.get(*id) != is.get(*id))
        .collect::<BTreeSet<_>>()
        .into_iter()
        // An identifier is 1 to 32 bytes of `a-z`, `0-9` and `_`: the assembly of either file
        // refused any other, so its path is always one a refusal or an answer may name.
        .filter_map(|id| key_path(EXTERNAL_RUNNERS, id))
        .collect::<Vec<_>>();
    Some(if changed.is_empty() {
        vec![EXTERNAL_RUNNERS.to_owned()]
    } else {
        changed
    })
}

/// The indexes of `alias`'s items in `items`, in order.
fn places(items: &[Value], alias_of: AliasOf, alias: &str) -> Vec<usize> {
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| alias_of(item) == Some(alias))
        .map(|(place, _)| place)
        .collect()
}

/// Whether `alias`'s items keep their place from `was` to `is` (module documentation): at the
/// same indexes when both lists hold them, the last of `is` when only `is` does, anywhere in `was`
/// when only `was` does.
fn in_place(was: &[Value], is: &[Value], alias_of: AliasOf, alias: &str) -> bool {
    let (before, after) = (places(was, alias_of, alias), places(is, alias_of, alias));
    match (before.is_empty(), after.is_empty()) {
        (false, false) => before == after,
        (true, false) => {
            let first = is.len() - after.len();
            after.into_iter().eq(first..is.len())
        }
        _ => true,
    }
}

/// `path` with the member `key`: `None` when the key holds a control character or the path
/// would pass [`MAX_KEY_PATH_BYTES`] (the refusal then names `path`).
fn key_path(path: &str, key: &str) -> Option<String> {
    let joined = if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    };
    (!key.chars().any(char::is_control) && joined.len() <= MAX_KEY_PATH_BYTES).then_some(joined)
}

/// The path of `alias`'s entry.
fn entry_path(alias: &str) -> String {
    format!("{INSTANCES}[{alias}]")
}

/// Workflow #513 B1-4: the paths of `members`, changed members of `alias`'s part of the file: each
/// of its entry's below the entry, the row of the policy's instances by the list's own path.
fn member_paths(alias: &str, members: &[String]) -> Vec<String> {
    members
        .iter()
        .filter_map(|member| {
            if member == POLICY_ROWS_PATH {
                Some(member.clone())
            } else {
                key_path(&entry_path(alias), member)
            }
        })
        .collect()
}

/// The key paths where `before` and `after` differ, in order, each once: an object by its
/// members, an array of one length by its places, the entries and the policy's rows by alias
/// (and the list itself when their order differs); any other difference at its own path.
fn differing_paths(before: &Value, after: &Value) -> Vec<String> {
    let mut paths = Paths::default();
    paths.compare(Some(before), Some(after), "", 0);
    paths.list
}

#[derive(Default)]
struct Paths {
    list: Vec<String>,
    seen: BTreeSet<String>,
}

impl Paths {
    fn push(&mut self, path: &str) {
        if self.seen.insert(path.to_owned()) {
            self.list.push(path.to_owned());
        }
    }

    /// The child `path` of `at`, or `at` itself when the child's path cannot be named.
    fn compare_child(
        &mut self,
        before: Option<&Value>,
        after: Option<&Value>,
        at: &str,
        child: Option<String>,
        depth: usize,
    ) {
        match child {
            Some(child) => self.compare(before, after, &child, depth + 1),
            None => self.push(at),
        }
    }

    fn compare(&mut self, before: Option<&Value>, after: Option<&Value>, at: &str, depth: usize) {
        if before == after {
            return;
        }
        if depth >= MAX_KEY_PATH_DEPTH {
            self.push(at);
            return;
        }
        match (before, after) {
            (Some(Value::Object(before)), Some(Value::Object(after))) => {
                let members = before.keys().chain(after.keys()).collect::<BTreeSet<_>>();
                for member in members {
                    self.compare_child(
                        before.get(member),
                        after.get(member),
                        at,
                        key_path(at, member),
                        depth,
                    );
                }
            }
            (Some(Value::Array(before)), Some(Value::Array(after)))
                if at == INSTANCES || at == POLICY_ROWS_PATH =>
            {
                let alias_of: AliasOf = if at == INSTANCES {
                    entry_alias
                } else {
                    row_alias
                };
                self.compare_by_alias(before, after, at, alias_of, depth);
            }
            (Some(Value::Array(before)), Some(Value::Array(after)))
                if before.len() == after.len() =>
            {
                for (place, (before, after)) in before.iter().zip(after).enumerate() {
                    let child = format!("{at}[{place}]");
                    let child = (child.len() <= MAX_KEY_PATH_BYTES).then_some(child);
                    self.compare_child(Some(before), Some(after), at, child, depth);
                }
            }
            _ => self.push(at),
        }
    }

    /// The entries (or the rows) at `at`, matched by alias: each alias whose items differ, and
    /// `at` itself when the aliases both lists hold are in another order.
    fn compare_by_alias(
        &mut self,
        before: &[Value],
        after: &[Value],
        at: &str,
        alias_of: AliasOf,
        depth: usize,
    ) {
        let (was, is) = (by_alias(before, alias_of), by_alias(after, alias_of));
        let aliases = was
            .keys()
            .chain(is.keys())
            .copied()
            .collect::<BTreeSet<_>>();
        for alias in aliases {
            let (was_items, is_items) = (was.get(alias), is.get(alias));
            if was_items == is_items {
                continue;
            }
            let child = format!("{at}[{alias}]");
            let child = (!alias.is_empty()
                && !alias.chars().any(char::is_control)
                && child.len() <= MAX_KEY_PATH_BYTES)
                .then_some(child);
            match (was_items.map(Vec::as_slice), is_items.map(Vec::as_slice)) {
                (Some([was_item]), Some([is_item])) => {
                    self.compare_child(Some(*was_item), Some(*is_item), at, child, depth);
                }
                _ => match child {
                    Some(child) => self.push(&child),
                    None => self.push(at),
                },
            }
        }
        if shared_order(before, alias_of, &was, &is) != shared_order(after, alias_of, &was, &is) {
            self.push(at);
        }
    }
}

/// How an item of the entries or of the policy's rows names its instance's alias.
type AliasOf = fn(&Value) -> Option<&str>;

/// `items` by the alias each names (`""` for an item that names none), each alias's items in
/// order.
fn by_alias(items: &[Value], alias_of: AliasOf) -> BTreeMap<&str, Vec<&Value>> {
    let mut grouped = BTreeMap::<&str, Vec<&Value>>::new();
    for item in items {
        grouped
            .entry(alias_of(item).unwrap_or_default())
            .or_default()
            .push(item);
    }
    grouped
}

/// The aliases of `items` that both lists hold (`was`, `is`), in the order of `items`.
fn shared_order<'a>(
    items: &'a [Value],
    alias_of: AliasOf,
    was: &BTreeMap<&str, Vec<&Value>>,
    is: &BTreeMap<&str, Vec<&Value>>,
) -> Vec<&'a str> {
    items
        .iter()
        .filter_map(alias_of)
        .filter(|alias| was.contains_key(alias) && is.contains_key(alias))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(alias: &str, id: &str) -> Value {
        json!({"alias": alias, "instance_id": id, "start_paused": true})
    }

    fn file(entries: Vec<Value>) -> Value {
        json!({"schema_version": "v", "state_root": "s", "instances": entries})
    }

    // The comparison names the key paths of a top-level member and of the entries by alias, and
    // the list itself when only the entries' order differs.
    #[test]
    fn b1_1a_unit_the_comparison_names_paths_by_alias_and_the_order() {
        let in_use = file(vec![entry("a", "1"), entry("b", "2")]);
        let mut top = in_use.clone();
        top["state_root"] = json!("t");
        assert_eq!(
            single_instance_change(&in_use, &top)
                .expect_err("a top-level change")
                .keys(),
            ["state_root".to_owned()]
        );
        let reordered = file(vec![entry("b", "2"), entry("a", "1")]);
        let refused = single_instance_change(&in_use, &reordered).expect_err("the order");
        assert_eq!(refused.problem(), InstanceChangeProblem::NotSingleInstance);
        assert_eq!(refused.keys(), ["instances".to_owned()]);
        let mut both = in_use.clone();
        both["instances"][0]["start_paused"] = json!(false);
        both["instances"][1]["start_paused"] = json!(false);
        assert_eq!(
            single_instance_change(&in_use, &both)
                .expect_err("two instances")
                .keys(),
            [
                "instances[a].start_paused".to_owned(),
                "instances[b].start_paused".to_owned()
            ]
        );
    }

    /// `instances` with a `policy.facts.instances` row of each alias of `rows`, in that order.
    fn with_rows(instances: Vec<Value>, rows: &[&str]) -> Value {
        let mut value = file(instances);
        value["policy"] = json!({
            "facts": {
                "instances": rows
                    .iter()
                    .map(|alias| json!({"instance_id": alias, "server_id": "s"}))
                    .collect::<Vec<_>>()
            }
        });
        value
    }

    // An instance's row of `policy.facts.instances` is its part: a change of the row alone is
    // that instance's change, the row named among its members; the row keeps its index when the
    // instance changes and an added instance's row is the last; a row moved and changed, and an
    // added instance's row before another's, are no one instance's change, the rows' list named.
    #[test]
    fn b1_1a_unit_a_policy_row_is_the_instances_part_and_keeps_its_place() {
        let in_use = with_rows(vec![entry("a", "1"), entry("b", "2")], &["a", "b"]);
        let mut row_only = in_use.clone();
        row_only["policy"]["facts"]["instances"][1]["server_id"] = json!("t");
        let changed = single_instance_change(&in_use, &row_only).expect("the row alone");
        assert_eq!(changed.kind, InstanceChangeKind::Change);
        assert_eq!(changed.alias.as_deref(), Some("b"));
        assert_eq!(changed.changed_members, [POLICY_ROWS_PATH.to_owned()]);

        let mut moved = with_rows(vec![entry("a", "1"), entry("b", "2")], &["b", "a"]);
        moved["policy"]["facts"]["instances"][0]["server_id"] = json!("t");
        let refused = single_instance_change(&in_use, &moved).expect_err("a row moved and changed");
        assert_eq!(refused.problem(), InstanceChangeProblem::NotSingleInstance);
        assert_eq!(refused.keys(), [POLICY_ROWS_PATH.to_owned()]);

        let added = with_rows(
            vec![entry("a", "1"), entry("b", "2"), entry("c", "3")],
            &["a", "b", "c"],
        );
        let judged = single_instance_change(&in_use, &added).expect("an instance added last");
        assert_eq!(judged.kind, InstanceChangeKind::Add);
        let early = with_rows(
            vec![entry("a", "1"), entry("b", "2"), entry("c", "3")],
            &["a", "c", "b"],
        );
        let refused = single_instance_change(&in_use, &early).expect_err("a row added early");
        assert_eq!(refused.problem(), InstanceChangeProblem::NotSingleInstance);
        assert_eq!(refused.keys(), [POLICY_ROWS_PATH.to_owned()]);
    }

    /// The configuration in use of `canonical`, its entries `handsets` Android handsets, each entry
    /// keyed as `keys` says.
    fn used(canonical: &Value, handsets: &[&str], keys: &[(&str, InstanceId)]) -> ConfigInUse {
        ConfigInUse {
            config_sha256: String::new(),
            canonical: canonical.clone(),
            handsets: handsets
                .iter()
                .map(|alias| ((*alias).to_owned(), DeviceSystem::Android))
                .collect(),
            device_bindings: None,
            device_keys: keys
                .iter()
                .map(|(alias, key)| ((*alias).to_owned(), *key))
                .collect(),
        }
    }

    // Workflow #513 B1-3a (the coordinator's ruling 67): an entry removed that names a
    // `device_group` is `unsupported_change` naming it, its entry's `device_group` and the group's
    // other members, whatever else the files differ in; the last member of its group removed names
    // no other member; an entry removed that names no group passes. None of them a handset.
    #[test]
    fn b1_3a_unit_a_removed_group_member_takes_the_restart_path() {
        let grouped = |alias: &str, id: &str| {
            let mut member = entry(alias, id);
            member["device_group"] = json!("g");
            member
        };
        let in_use = used(
            &file(vec![entry("a", "1"), grouped("b", "2"), grouped("c", "3")]),
            &[],
            &[],
        );
        let without_b = file(vec![entry("a", "1"), grouped("c", "3")]);
        let refused = leaves_group(&in_use, &without_b).expect_err("a member removed");
        assert_eq!(refused.problem(), InstanceChangeProblem::UnsupportedChange);
        assert_eq!(refused.alias(), Some("b"));
        assert_eq!(refused.keys(), ["instances[b].device_group".to_owned()]);
        assert_eq!(refused.aliases(), ["c".to_owned()]);
        let mut changed_too = without_b.clone();
        changed_too["state_root"] = json!("t");
        let refused = leaves_group(&in_use, &changed_too).expect_err("beside another difference");
        assert_eq!(refused.alias(), Some("b"));
        let alone = used(&file(vec![entry("a", "1"), grouped("b", "2")]), &[], &[]);
        let refused = leaves_group(&alone, &file(vec![entry("a", "1")])).expect_err("the last one");
        assert_eq!(refused.alias(), Some("b"));
        assert!(refused.aliases().is_empty());
        let without_a = file(vec![grouped("b", "2"), grouped("c", "3")]);
        assert!(leaves_group(&in_use, &without_a).is_ok());
    }

    // Workflow #513 (a handset's applications changed while the Runtime runs): of the handsets B and C
    // of one phone, B's id the smaller and so the key of both: C removed passes, B removed is
    // `unsupported_change` naming C, whose key would move; B alone in its group removed passes.
    #[test]
    fn hot5_unit_only_the_handset_others_are_keyed_by_takes_the_restart_path() {
        let mut ids = [(); 2].map(|()| {
            *actingcommand_contract::IdentifierIssuer::new()
                .expect("issuer")
                .mint_instance_id()
                .expect("instance id")
                .transport()
        });
        ids.sort();
        let [small, large] = ids;
        let member = |alias: &str, id: InstanceId| json!({"alias": alias, "instance_id": id, "device_group": "g"});
        let (b, c) = (member("b", small), member("c", large));
        let pair = used(
            &file(vec![b.clone(), c.clone()]),
            &["b", "c"],
            &[("b", small), ("c", small)],
        );
        assert!(leaves_group(&pair, &file(vec![b.clone()])).is_ok());
        let refused = leaves_group(&pair, &file(vec![c])).expect_err("the key of the other");
        assert_eq!(refused.problem(), InstanceChangeProblem::UnsupportedChange);
        assert_eq!(refused.alias(), Some("b"));
        assert_eq!(refused.keys(), ["instances[b].device_group".to_owned()]);
        assert_eq!(refused.aliases(), ["c".to_owned()]);
        let alone = used(&file(vec![b]), &["b"], &[("b", small)]);
        assert!(leaves_group(&alone, &file(Vec::new())).is_ok());
    }
}

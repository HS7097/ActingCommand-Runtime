// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 (the coordinator's rulings of 12-05, item 6, and of 12-06;
//! `contracts/display-adapter.md` section 11, "The rule in effect"): which `runtime-client`
//! revisions the Runtime this program works with declares, read as the rescue module reads a
//! running Runtime's (`instance add` without a restart): from the Runtime manifest of the
//! installation the program runs from, `runtime\BUILD-MANIFEST.json` of its root (of the selected
//! slot's program root when the root has a selection), its `interfaces` by the parse rules of
//! `contracts/component-interfaces.md`. The Runtime itself carries no revision a client could read.
//!
//! - A program run from no installation (a build directory, an unpacked Tools package, a test)
//!   reads none: a form that would ask a newer request does as before.
//! - An installation whose place, manifest or declaration cannot be read is taken as one that
//!   declares less, as the rescue module takes it, and the form does as before; it is never taken
//!   silently: the developer line (stderr) says what could not be read, once per form.

use crate::cli_module::place;
use actingcommand_contract::outcome::Category;
use actingcommand_lab_ops::cli_line;
use actingcommand_lab_ops::locate::Location;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The `runtime-client` revision from which a Runtime answers `DisplayRuleView`.
pub(crate) const DISPLAY_RULE_VIEW_REVISION: u64 = 22;

/// The `runtime-client` revision from which a `DisplayRuleView` may name the frame it asks about
/// (`frame_id`, since 0.12.198), whose own recorded rotation the Runtime then judges it by.
pub(crate) const DISPLAY_RULE_VIEW_FRAME_REVISION: u64 = 45;

/// The Runtime member's folder of a root or of a slot, and its manifest there.
const RUNTIME_DIRECTORY: &str = "runtime";
const BUILD_MANIFEST: &str = "BUILD-MANIFEST.json";
/// The schema of a declaration (`contracts/component-interfaces.md`, "Parse rules").
const INTERFACES_SCHEMA: &str = "actingcommand.component-interfaces.v1";
/// The interface whose declaration says which requests a Runtime serves.
const CLIENT_INTERFACE: &str = "runtime-client";
/// The six v1 interfaces every Runtime declaration names (Parse rules).
const V1_INTERFACES: [&str; 6] = [
    "actingd-config",
    "install-selection",
    "install-control",
    "ledger",
    "runtime-client",
    "package",
];

/// What a Runtime manifest says of `runtime-client`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Declared {
    /// The highest revision its declaration names for `runtime-client`.
    Revision(u64),
    /// The manifest cannot be read, or its declaration breaks the parse rules: why.
    Unreadable(String),
}

/// Whether the Runtime this program works with answers `DisplayRuleView`: the Runtime manifest of
/// the installation it runs from declares `runtime-client` [`DISPLAY_RULE_VIEW_REVISION`] or later.
/// From no installation, no; from one whose place, manifest or declaration cannot be read, no, and
/// the developer line says why.
pub(crate) fn serves_display_rule_view() -> bool {
    declares(
        DISPLAY_RULE_VIEW_REVISION,
        "judges each frame by the instance's own display layout rule",
    )
}

/// Since 0.12.198: whether that Runtime takes a `DisplayRuleView` that names its frame, read the same
/// way: [`DISPLAY_RULE_VIEW_FRAME_REVISION`] or later. Where it does not, the frame is asked about
/// without its identity, its rotation unknown, as before.
pub(crate) fn takes_frame_of_display_rule_view() -> bool {
    declares(
        DISPLAY_RULE_VIEW_FRAME_REVISION,
        "asks the Runtime about each frame without its rotation",
    )
}

/// An explicit `record start --display-frame-id` cannot fall back to an unnamed frame.
pub(crate) fn can_check_record_start_frame() -> bool {
    declares(
        DISPLAY_RULE_VIEW_FRAME_REVISION,
        "refuses record start with --display-frame-id",
    )
}

/// Whether the Runtime this program works with declares `runtime-client` `revision` or later (see
/// [`serves_display_rule_view`]); `otherwise` is what the form does when that is not known.
fn declares(revision: u64, otherwise: &str) -> bool {
    let declared = match place::installation_location() {
        None => return false,
        Some(Err(outcome)) => {
            Declared::Unreadable(format!("the installation could not be located: {outcome}"))
        }
        Some(Ok(location)) => declared(&runtime_manifest_of(&location)),
    };
    match declared {
        Declared::Revision(max) => max >= revision,
        Declared::Unreadable(why) => {
            eprintln!(
                "{} {}: {why}; the Runtime's runtime-client revisions are not known, so the form \
                 {otherwise}, as with a Runtime before runtime-client {revision}",
                cli_line::level(Category::Warning),
                crate::cli_module::PROGRAM
            );
            false
        }
    }
}

/// The Runtime manifest of the installation `location`: the root's `runtime\BUILD-MANIFEST.json`.
fn runtime_manifest_of(location: &Location) -> PathBuf {
    location.root.join(RUNTIME_DIRECTORY).join(BUILD_MANIFEST)
}

/// What the Runtime manifest at `manifest` declares of `runtime-client`.
pub(crate) fn declared(manifest: &Path) -> Declared {
    let bytes = match std::fs::read(manifest) {
        Ok(bytes) => bytes,
        Err(error) => {
            return Declared::Unreadable(format!(
                "the Runtime manifest {} could not be read: {error}",
                manifest.display()
            ));
        }
    };
    let document = match serde_json::from_slice::<Value>(&bytes) {
        Ok(document) => document,
        Err(error) => {
            return Declared::Unreadable(format!(
                "the Runtime manifest {} is no JSON: {error}",
                manifest.display()
            ));
        }
    };
    match runtime_client_of(&document) {
        Some(max) => Declared::Revision(max),
        None => Declared::Unreadable(format!(
            "the Runtime manifest {} holds no declaration that names {CLIENT_INTERFACE} by the \
             parse rules",
            manifest.display()
        )),
    }
}

/// The highest `runtime-client` revision the declaration of `manifest` (its `interfaces`) names,
/// by the parse rules: the schema, every value under `speaks` a `[min, max]` integer pair with
/// `min <= max`, all six v1 interfaces named; `None` when it breaks them.
fn runtime_client_of(manifest: &Value) -> Option<u64> {
    let interfaces = manifest.get("interfaces")?.as_object()?;
    if interfaces.get("schema_version")?.as_str()? != INTERFACES_SCHEMA {
        return None;
    }
    let speaks = interfaces.get("speaks")?.as_object()?;
    let mut client = None;
    for (name, range) in speaks {
        let pair = range.as_array()?;
        let [min, max] = pair.as_slice() else {
            return None;
        };
        let (min, max) = (min.as_u64()?, max.as_u64()?);
        if min > max {
            return None;
        }
        if name == CLIENT_INTERFACE {
            client = Some(max);
        }
    }
    if V1_INTERFACES
        .iter()
        .any(|interface| !speaks.contains_key(*interface))
    {
        return None;
    }
    client
}

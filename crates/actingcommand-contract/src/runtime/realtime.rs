// SPDX-License-Identifier: AGPL-3.0-only

//! Realtime S2 (`runtime-client` 33; the owner's direction that a takeover is normal or realtime,
//! the agent declaring which; the coordinator's rulings of 12-20): the request `RealtimeControl`
//! and its answer `RealtimeControlled`.
//!
//! Whoever holds an application under a takeover (a tool's instance pause with a deadline) names
//! the application, the reason of that pause (`hold_reason`, compared by the Runtime as a string)
//! and one action ([`RealtimeAction`]): declare the takeover realtime or normal, or ask what a
//! realtime takeover does after a press, to resume, or to run `run_ms` milliseconds and pause
//! again. The answer ([`RealtimeControlAnswer`]) names the application's mode and, for a realtime
//! declaration, what the agent is told of it ([`RealtimeDeclarationView`]). The state is the
//! runtime fact [`REALTIME_HOLDS_FACT_KEY`], one row per application, which the Runtime alone
//! writes (`contracts/runtime-fact-store.md`). Why a declaration or its package does not serve is
//! the value `realtime_problem` of `realtime_declaration_invalid` ([`RealtimeProblem`]).
//!
//! S2 builds the shapes, the hold check, the declaration and the fact; what the Runtime does after
//! a press, on a resume and on a step under a realtime takeover is a later slice's (the Runtime
//! answers `not_implemented` until then). Ids are opaque strings; no game is named here.

use super::{RuntimeContractError, RuntimeContractResult, validate_instance_alias};
use crate::codes::RuntimeContractCode;
use crate::standard_pack::MAX_STANDARD_PACK_PAGE_ID_BYTES;
use crate::{
    MAX_REALTIME_REFERENCE_BYTES, MAX_REALTIME_RESUME_LEAD_MS, MAX_REALTIME_SERVER_BYTES,
    MAX_REALTIME_SETS,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The runtime fact of the realtime takeovers (scope Runtime, a record list, source `runtime`):
/// one row per application whose takeover was declared realtime, which counts only while the
/// application's pause is the one the row was written under.
pub const REALTIME_HOLDS_FACT_KEY: &str = "host.realtime_holds";

/// The longest `run_ms` of a `step` (the coordinator's rulings of 12-20, item 13: a contract
/// constant); the shortest is 1.
pub const MAX_REALTIME_STEP_MS: u64 = 10_000;

/// A takeover's mode: `normal` (the default, nothing after a press) or `realtime`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RealtimeMode {
    Normal,
    Realtime,
}

impl RealtimeMode {
    /// The mode's spelling on the wire and in the fact's rows.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Realtime => "realtime",
        }
    }
}

/// What a `RealtimeControl` asks (`kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RealtimeAction {
    /// Declares the takeover `realtime` (the game root's `realtime.json` read and held to the
    /// package it names, the fact's row written) or `normal` (the row dropped).
    Declare { mode: RealtimeMode },
    /// Asks what follows a press the agent just sent: under a normal takeover nothing (answered at
    /// once, no frame and no lease).
    AfterPress,
    /// Asks the Runtime to resume the paused battle.
    Resume,
    /// Asks the Runtime to resume the battle for `run_ms` milliseconds (1 to
    /// [`MAX_REALTIME_STEP_MS`]) and pause it again.
    Step { run_ms: u64 },
}

impl RealtimeAction {
    /// The action's own shape: a step's `run_ms` within 1 to [`MAX_REALTIME_STEP_MS`];
    /// `invalid_realtime_control` otherwise.
    pub fn validate(&self) -> RuntimeContractResult<()> {
        match self {
            Self::Step { run_ms } if !(1..=MAX_REALTIME_STEP_MS).contains(run_ms) => {
                Err(invalid_realtime_control())
            }
            _ => Ok(()),
        }
    }
}

/// One set of battle of a realtime declaration, as the agent is told of it: its id, whether the
/// battle takes presses while it is paused (only told, never enforced; the coordinator's rulings
/// of 12-20, item 4) and the countdown after a resume before the battle moves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealtimeSetView {
    pub id: String,
    pub operable_while_paused: bool,
    pub resume_lead_ms: u64,
}

/// What a realtime declaration declares for the application: its game and server (its policy
/// identity's), the package of the server's entry and the entry's sets, in file order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealtimeDeclarationView {
    pub game: String,
    pub server: String,
    pub package_id: String,
    pub sets: Vec<RealtimeSetView>,
}

impl RealtimeDeclarationView {
    /// Whether the view holds together: a game and a package id of 1 to
    /// [`MAX_REALTIME_REFERENCE_BYTES`] bytes and a server of 1 to [`MAX_REALTIME_SERVER_BYTES`],
    /// none with a control character; 1 to [`MAX_REALTIME_SETS`] sets, each id of 1 to the page
    /// id's bound and written once, each `resume_lead_ms` within [`MAX_REALTIME_RESUME_LEAD_MS`].
    pub fn is_well_formed(&self) -> bool {
        let mut ids = BTreeSet::new();
        realtime_text(&self.game, MAX_REALTIME_REFERENCE_BYTES)
            && realtime_text(&self.server, MAX_REALTIME_SERVER_BYTES)
            && realtime_text(&self.package_id, MAX_REALTIME_REFERENCE_BYTES)
            && (1..=MAX_REALTIME_SETS).contains(&self.sets.len())
            && self.sets.iter().all(|set| {
                realtime_text(&set.id, MAX_STANDARD_PACK_PAGE_ID_BYTES)
                    && set.resume_lead_ms <= MAX_REALTIME_RESUME_LEAD_MS
                    && ids.insert(set.id.as_str())
            })
    }
}

/// `RealtimeControl`'s answer (`RuntimeResult::RealtimeControlled`): the application, its mode
/// under the request's hold and, for a realtime mode, its declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealtimeControlAnswer {
    pub instance_alias: String,
    pub mode: RealtimeMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declaration: Option<RealtimeDeclarationView>,
}

impl RealtimeControlAnswer {
    /// The answer's own shape: a valid alias, a declaration with the mode `realtime` and none
    /// with `normal`, a declaration that holds together; `invalid_realtime_control` otherwise.
    pub fn validate(&self) -> RuntimeContractResult<()> {
        validate_instance_alias(&self.instance_alias)?;
        let holds = match (self.mode, &self.declaration) {
            (RealtimeMode::Normal, None) => true,
            (RealtimeMode::Realtime, Some(declaration)) => declaration.is_well_formed(),
            _ => false,
        };
        if holds {
            Ok(())
        } else {
            Err(invalid_realtime_control())
        }
    }
}

crate::outcome_vocabulary! {
    /// Realtime S2 (vocabulary `realtime_problem`; the coordinator's rulings of 12-20, item 9: one
    /// code, its causes told apart by a value): why a game root's `realtime.json`, or the package
    /// its entry of the application's server names, does not serve a realtime declaration
    /// (`realtime_declaration_invalid`). `json_pointer` names the place in the file; where the
    /// contract crate's reader or its check of the references named the problem,
    /// `standard_pack_problem` gives its own word too.
    pub enum RealtimeProblem: "realtime_problem" {
        /// The contract crate's reader refuses the file (its first problem).
        FileInvalid => "file_invalid",
        /// The entry's package is no package of the game root's `bundle.json`.
        PackageNotListed => "package_not_listed",
        /// The entry's package cannot be read as a package (the kernel's reader refused it).
        PackageUnreadable => "package_unreadable",
        /// `bundle.json` lists the package under another server, or its control declaration names
        /// another game or server.
        IdentityMismatch => "identity_mismatch",
        /// The package is not `recognize_only`.
        PackageIneligible => "package_ineligible",
        /// A page of a set is no page of the package.
        PageUnknown => "page_unknown",
        /// A click follows a target that is no recognition target of the package.
        TargetUnknown => "target_unknown",
        /// A click follows a target of the package that gives no box to press.
        TargetBoxless => "target_boxless",
        /// A click's box does not fit the package's base.
        ClickOutside => "click_outside",
    }
}

/// A text of the answer: 1 to `most` bytes without a control character.
fn realtime_text(text: &str, most: usize) -> bool {
    !text.is_empty() && text.len() <= most && !text.chars().any(char::is_control)
}

/// The refusal of a `RealtimeControl` request or answer of the wrong shape.
fn invalid_realtime_control() -> RuntimeContractError {
    RuntimeContractError::new(RuntimeContractCode::InvalidRealtimeControl)
}

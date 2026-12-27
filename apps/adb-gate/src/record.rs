// SPDX-License-Identifier: AGPL-3.0-only

//! What the gate judged, counted in memory: one row for each program, class of request, whether it
//! was for a device, and judgment, with how often and when first and last. The first refusal of
//! each program is kept beside the rows and said at once. No row holds a device's name or anything
//! of a request but its class.
//!
//! Nothing here is written anywhere: a gate that ends loses it. Handing it on is the next slice's.

use crate::judge::{Judgment, Refusal};
use crate::peer::Program;
use actingcommand_contract::adb_request::AdbRequestClass;
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fmt;

/// What one row counts.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Judged {
    pub(crate) program: Program,
    pub(crate) class: AdbRequestClass,
    /// Whether the request was for a device; never for which.
    pub(crate) for_a_device: bool,
    pub(crate) judgment: Judgment,
}

/// How often, and when first and last, in milliseconds of the Unix time.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Times {
    pub(crate) count: u64,
    pub(crate) first_ms: u64,
    pub(crate) last_ms: u64,
}

/// The first refusal of one program: who, what it asked and why it was refused. `advice` says what
/// lets it through, where something does.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FirstRefusal {
    pub(crate) program: Program,
    pub(crate) class: AdbRequestClass,
    pub(crate) refusal: Refusal,
    pub(crate) at_ms: u64,
    pub(crate) advice: String,
}

impl fmt::Display for FirstRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.program.path {
            Some(path) => write!(formatter, "refused {}", path.display())?,
            None => formatter.write_str("refused a program that could not be told")?,
        }
        if let Some(digest) = &self.program.digest {
            write!(formatter, " (SHA-256 {digest})")?;
        }
        write!(
            formatter,
            ", its request {}: {}",
            self.class.as_str(),
            self.advice
        )
    }
}

#[derive(Debug, Default)]
pub(crate) struct Records {
    rows: BTreeMap<Judged, Times>,
    refused: BTreeMap<Program, FirstRefusal>,
}

impl Records {
    /// Counts one judgment.
    pub(crate) fn count(&mut self, judged: Judged, at_ms: u64) {
        self.rows
            .entry(judged)
            .and_modify(|times| {
                times.count += 1;
                times.last_ms = at_ms;
            })
            .or_insert(Times {
                count: 1,
                first_ms: at_ms,
                last_ms: at_ms,
            });
    }

    /// Keeps `refused` when it is its program's first; whether it is.
    pub(crate) fn first(&mut self, refused: &FirstRefusal) -> bool {
        match self.refused.entry(refused.program.clone()) {
            Entry::Occupied(_) => false,
            Entry::Vacant(place) => {
                place.insert(refused.clone());
                true
            }
        }
    }

    /// Every row counted so far.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn rows(&self) -> Vec<(Judged, Times)> {
        self.rows
            .iter()
            .map(|(judged, times)| (judged.clone(), *times))
            .collect()
    }

    /// The first refusal of every program refused so far.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn refused(&self) -> Vec<FirstRefusal> {
        self.refused.values().cloned().collect()
    }
}

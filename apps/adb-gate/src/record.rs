// SPDX-License-Identifier: AGPL-3.0-only

//! What the gate judged, counted in memory: one row for each program, class of request, whether it
//! was for a device, and judgment, with how often and when first and last. The first refusal of
//! each program for each reason is kept beside the rows and said at once. No row holds a device's
//! name or anything of a request but its class.
//!
//! The adb servers the gate ends on other ports than its own (since 0.12.198; `elsewhere.rs`) are kept the
//! same way: something may start one again each time it is ended, a few seconds later and for days. The first
//! of each program is said and waits to be recorded, and the further ones are counted.
//!
//! No table grows for ever ([`KEPT`]): what is new to full rows is counted in one row for all of
//! it, a refusal or a server that is new to a full table of first ones is not said but counted among the
//! news that were lost, and that a table is full is said once.
//!
//! Nothing here is written anywhere: a gate that ends loses it. Who asks over the control channel is
//! given it (`control.rs`). The Runtime asks for it to record it: the first refusals and what the gate
//! itself did wait for that in a row, the news, each until it is told that it is recorded.

use crate::judge::{Judgment, Refusal};
use crate::peer::Program;
use actingcommand_adb_gate_link::{ClosedProgram, ClosedServer, News, Refused};
use actingcommand_contract::adb_request::AdbRequestClass;
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fmt;
use std::path::PathBuf;

/// How many entries a table of the gate's has at most where programs are told apart by their paths: a
/// program that unpacks itself to a new place at every start is another one each time.
pub(crate) const KEPT: usize = 1000;

/// What one row counts.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Judged {
    pub(crate) program: Program,
    pub(crate) class: AdbRequestClass,
    /// Whether the request was for a device; never for which.
    pub(crate) for_a_device: bool,
    pub(crate) judgment: Judgment,
}

/// How often, and when first and last, in milliseconds of the Unix time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Times {
    pub(crate) count: u64,
    pub(crate) first_ms: u64,
    pub(crate) last_ms: u64,
}

impl Times {
    fn again(&mut self, at_ms: u64) {
        self.count += 1;
        self.last_ms = at_ms;
    }
}

/// The first refusal of one program for one reason: who, what it asked and why it was refused.
/// `advice` says what lets it through, where something does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FirstRefusal {
    pub(crate) program: Program,
    pub(crate) class: AdbRequestClass,
    pub(crate) refusal: Refusal,
    pub(crate) at_ms: u64,
    pub(crate) advice: String,
}

impl FirstRefusal {
    fn news(&self) -> News {
        News::Refused(Refused {
            program: self.program.path.clone(),
            sha256: self.program.digest.map(|digest| digest.to_string()),
            class: self.class,
            refusal: self.refusal.word(),
            adb_refusal: self.refusal.not_lent(),
            at_ms: self.at_ms,
        })
    }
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

/// What the gate says of its judgments, and of the servers it ended on other ports, at once, each once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Said {
    /// A program was refused for a reason it was not refused for before.
    Refused(FirstRefusal),
    /// There are [`KEPT`] rows; what has none of its own is counted in one from here on.
    RowsFull,
    /// [`KEPT`] first refusals were said; no other is from here on.
    RefusalsFull,
    /// A program's adb server was ended on another port than the gate's, the first of that program.
    Closed(ClosedServer),
    /// The first one of [`KEPT`] programs was said; no other is from here on.
    ClosedFull,
}

impl fmt::Display for Said {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(refused) => fmt::Display::fmt(refused, formatter),
            Self::RowsFull => write!(
                formatter,
                "its table of what was judged is full with {KEPT} rows; whatever is new is counted \
                 in one row from here on"
            ),
            Self::RefusalsFull => write!(
                formatter,
                "it said the first refusals of programs {KEPT} times and says no other from here \
                 on; whoever is refused is still answered why"
            ),
            Self::Closed(server) => write!(
                formatter,
                "ended another program's adb server on port {}: process {}, {}; each further one of \
                 that program is ended too and counted alone",
                server.port,
                server.process_id,
                server.program.display()
            ),
            Self::ClosedFull => write!(
                formatter,
                "it ended adb servers of {KEPT} programs on other ports and says no other program's \
                 from here on; they are still ended"
            ),
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Records {
    /// At most [`KEPT`].
    rows: BTreeMap<Judged, Times>,
    /// What was judged and has no row of its own, all of it together.
    rest: Option<Times>,
    /// At most [`KEPT`].
    refused: BTreeMap<(Program, Refusal), FirstRefusal>,
    /// Whether a first refusal found no place in `refused`.
    refusals_full: bool,
    /// The servers ended on other ports than the gate's, by the file each ran, its place and its SHA-256;
    /// at most [`KEPT`].
    closed: BTreeMap<(PathBuf, Option<String>), ClosedProgram>,
    /// Whether the first server of a program found no place in `closed`.
    closed_full: bool,
    /// What waits to be recorded, the first come first; at most [`KEPT`].
    news: Vec<News>,
    /// How much more there was that found no place in `news`, and each refusal of a program that found
    /// none in `refused` and each server of one that found none in `closed`: nobody can say any more which
    /// is such a program's first.
    news_lost: u64,
}

impl Records {
    /// Counts one judgment, in a row of its own or, when there are [`KEPT`] others, with the rest.
    pub(crate) fn count(&mut self, judged: Judged, at_ms: u64) -> Option<Said> {
        let once = Times {
            count: 1,
            first_ms: at_ms,
            last_ms: at_ms,
        };
        let has_place = self.rows.len() < KEPT;
        match self.rows.entry(judged) {
            Entry::Occupied(mut row) => row.get_mut().again(at_ms),
            Entry::Vacant(place) if has_place => {
                place.insert(once);
            }
            Entry::Vacant(_) => match &mut self.rest {
                Some(rest) => rest.again(at_ms),
                rest => {
                    *rest = Some(once);
                    return Some(Said::RowsFull);
                }
            },
        }
        None
    }

    /// Keeps `refused` when it is its program's first for its reason, and says it; past [`KEPT`] of them it
    /// is lost, which is counted.
    pub(crate) fn first(&mut self, refused: FirstRefusal) -> Option<Said> {
        let has_place = self.refused.len() < KEPT;
        let said = match self
            .refused
            .entry((refused.program.clone(), refused.refusal))
        {
            Entry::Occupied(_) => None,
            Entry::Vacant(place) if has_place => {
                place.insert(refused.clone());
                Some(Said::Refused(refused))
            }
            Entry::Vacant(_) => {
                self.news_lost += 1;
                let known = std::mem::replace(&mut self.refusals_full, true);
                (!known).then_some(Said::RefusalsFull)
            }
        };
        if let Some(Said::Refused(refused)) = &said {
            self.note(refused.news());
        }
        said
    }

    /// Counts `server`, which was ended on another port than the gate's, the `ended`th of all it ended.
    /// The first of its program is said and kept until it is recorded; past [`KEPT`] programs one that is
    /// new is lost, which is counted.
    pub(crate) fn closed(&mut self, server: ClosedServer, ended: u64) -> Option<Said> {
        let has_place = self.closed.len() < KEPT;
        let program = (server.program.clone(), server.sha256.clone());
        let said = match self.closed.entry(program) {
            Entry::Occupied(mut row) => {
                let counted = row.get_mut();
                counted.count += 1;
                counted.last = server;
                None
            }
            Entry::Vacant(place) if has_place => {
                place.insert(ClosedProgram {
                    count: 1,
                    first_ms: server.at_ms,
                    last: server.clone(),
                });
                Some(Said::Closed(server))
            }
            Entry::Vacant(_) => {
                self.news_lost += 1;
                let known = std::mem::replace(&mut self.closed_full, true);
                (!known).then_some(Said::ClosedFull)
            }
        };
        if let Some(Said::Closed(server)) = &said {
            self.note(News::Closed {
                server: server.clone(),
                count: ended,
            });
        }
        said
    }

    /// The programs whose servers were ended on other ports so far.
    pub(crate) fn closed_programs(&self) -> Vec<ClosedProgram> {
        self.closed.values().cloned().collect()
    }

    /// Keeps `news` until it is recorded. What is new to a full row of them is counted alone: the ones
    /// there are first to be recorded, and which they are does not change meanwhile.
    pub(crate) fn note(&mut self, news: News) {
        if self.news.len() < KEPT {
            self.news.push(news);
        } else {
            self.news_lost += 1;
        }
    }

    /// What waits to be recorded, and how much was lost.
    pub(crate) fn news(&self) -> (Vec<News>, u64) {
        (self.news.clone(), self.news_lost)
    }

    /// The first `recorded` of the news are recorded, and that `lost` were lost.
    pub(crate) fn recorded(&mut self, recorded: usize, lost: u64) {
        self.news.drain(..recorded.min(self.news.len()));
        self.news_lost = self.news_lost.saturating_sub(lost);
    }

    /// Every row counted so far.
    pub(crate) fn rows(&self) -> Vec<(Judged, Times)> {
        self.rows
            .iter()
            .map(|(judged, times)| (judged.clone(), *times))
            .collect()
    }

    /// What was judged and has no row of its own; `None` while everything has one.
    pub(crate) fn rest(&self) -> Option<Times> {
        self.rest
    }

    /// The first refusal of every program for every reason so far.
    #[cfg(test)]
    pub(crate) fn refused(&self) -> Vec<FirstRefusal> {
        self.refused.values().cloned().collect()
    }
}

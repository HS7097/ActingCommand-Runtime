// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #455 G-R1 (register §1.356; `contracts/standard-pack-goals.md`): a game root's optional
//! goal declaration, `goals.json` (`actingcommand.goals.v2` since Workflow #463 V1 fix round 3;
//! release 0.12.60 read `actingcommand.goals.v1`), beside `bundle.json`: the goal entries
//! the game offers on one page, in file order, each with its stable name, its type, its block, its
//! texts and what it governs (a pool of `schedule.json` or rules of `schedule.json`), or (Workflow
//! #463 V1) the place on the page of a variable some package of the root declares.
//!
//! Two pure steps. [`parse_standard_pack_goals`] reads the file strictly into typed entries: its
//! shape and limits, the names, the five types and their members, the blocks, the ranges, the
//! defaults and the rates. [`check_standard_pack_goal_references`] then holds the typed entries
//! to what the game root offers ([`GoalReferences`]: the composed schedule's pools and rules, each
//! rule with the package it runs, the bundle's packages, and the variables its packages declare).
//! Every violation is one [`StandardPackRootIssue`] of [`STANDARD_PACK_GOALS_FILE`] at its JSON
//! pointer, in document order (a member repeated in one object first), at most
//! [`MAX_STANDARD_PACK_GOALS_ISSUES`]; the references are judged only for a file the reader
//! accepts.
//!
//! G-R1 fix round 1 (the independent review): a `tier` entry is held to the package each rule it
//! governs runs, which must be a package of the root; and [`GoalReferences`] is made only by
//! [`GoalReferences::new`], from every package of the root, so no reader can leave the packages
//! out by omission. Workflow #455 G-SLx (register §1.501): until 0.12.77 the check also refused
//! an entry that governed, reached or followed a package that can do something irreversible
//! (`goal_governs_irreversible`, by [`IrreversiblePackages`] over the whole root; a `tier` entry
//! held to the packages of the rules that follow its rules since G-R1 fix round 2); such an entry
//! is accepted as for any other package since, and nothing gives that word.
//!
//! Workflow #463 V1 (`contracts/package-variables.md`): the four types that governed packages
//! (`integer`, `choice`, `switch`, `ordered`) are replaced by the placement `variable`, and the
//! value-type code they had moved to [`crate::package_variables`], which reads a package's
//! `variables` with this module's [`Check`]. A placement is held to the variables the root's
//! packages declare (`goal_variable_unknown`) and to the packages that declare it, which must be
//! packages of the root (`goal_package_unknown`). V1 fix round 3 (the coordinator's ruling 2 on the
//! design's questions, release 0.12.60 having shipped version 1 with its eight types): the
//! document of the five types is version 2, [`STANDARD_PACK_GOALS_SCHEMA_VERSION`], which a bundle
//! declares with `package` [`GOALS_PACKAGE_REVISION`]; a version 1 document is
//! `goal_version_retired` at `/schema_version` and read no further, and a version this build does
//! not know yet stays `malformed` there.
//!
//! Workflow #455 RR1 (register §1.535; release 0.12.89 having shipped version 2): the document is
//! version 3, [`STANDARD_PACK_GOALS_SCHEMA_VERSION`], version 2 with one more type, `records`
//! (`{name, type, title, help?, block?, table, max_records}`: the records of whom to raise and to
//! which grade, read against a table of the root's `goal-tables.json`,
//! [`crate::standard_pack_goal_tables`]); a bundle declares it with `package` 28. A version 1 or
//! version 2 document is `goal_version_retired` at `/schema_version` and read no further
//! ([`STANDARD_PACK_GOALS_RETIRED_SCHEMA_VERSIONS`]); a version 3 document without a `records`
//! entry reads to what its version 2 form read to. The references hold a records entry's table to
//! the tables of the root's accepted `goal-tables.json` ([`GoalReferences::tables`],
//! `goal_table_unknown`).
//!
//! The file stores no value: a value is the installation's, set by a person or an agent (Workflow
//! #463 V3, `EditGoal`). The Runtime interprets no text here: titles, help texts, unit texts,
//! option titles and locales are opaque, measured in bytes only, and ids and option values are
//! compared for equality only. Its root reader, its startup and run preparation and the policy
//! crate open no `goals.json`; since Workflow #463 V2 fix round 1 (Runtime 0.12.61) the scheduler
//! workbench opens it with this reader, where it reads every package's declaration
//! (`read_declarations`), for the variables' judgement alone, and so do the offline readers that
//! read a root as the workbench does, check-config and `actingd suspended`. `actinglab
//! standard-pack check` reports a refused file without failing the root, and `package bundle
//! --goals` refuses one.

use crate::package_variables::PackageVariable;
use crate::standard_pack::{StandardPackProblem, StandardPackRootIssue};
use crate::standard_pack_catalog::{
    MAX_PACK_CATALOG_LOCALE_BYTES, MAX_PACK_CATALOG_LOCALES, MAX_PACK_CATALOG_SUMMARY_BYTES,
    MAX_PACK_CATALOG_TITLE_BYTES, at, read_document,
};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The game root's goal declaration (G-R1).
pub const STANDARD_PACK_GOALS_FILE: &str = "goals.json";
/// The one version of `goals.json` this build reads: version 3 (Workflow #455 RR1), version 2's
/// five types and `records`.
pub const STANDARD_PACK_GOALS_SCHEMA_VERSION: &str = "actingcommand.goals.v3";
/// The versions this build reads no more: version 1, the version release 0.12.60 read with its
/// eight types (Workflow #463 V1 fix round 3), and version 2, the version releases 0.12.61 to
/// 0.12.91 read with its five types (Workflow #455 RR1). A document of either is
/// `goal_version_retired` at `/schema_version` and is read no further.
pub const STANDARD_PACK_GOALS_RETIRED_SCHEMA_VERSIONS: [&str; 2] =
    ["actingcommand.goals.v1", "actingcommand.goals.v2"];
/// The `package` interface revision a bundle that carries `goals.json` declares: `[28, 28]` since
/// Workflow #455 RR1, the revision that brought version 3, the version this build reads
/// (`contracts/component-interfaces.md`, the `package` row 28, with `goal-tables.json`); revision
/// 14 (Workflow #463 V1 fix round 3) brought version 2 and revision 12 (Workflow #455 G-R1)
/// version 1.
pub const GOALS_PACKAGE_REVISION: u64 = 28;
/// Workflow #455 RR1: the largest `max_records` of a `records` entry (the smallest is 1).
pub const MAX_GOAL_RECORDS: u64 = 128;
/// The largest `goals.json`, in bytes (1 MiB).
pub const MAX_STANDARD_PACK_GOALS_BYTES: usize = 1_048_576;
/// The most violations one refused `goals.json` reports; the first ones in document order.
pub const MAX_STANDARD_PACK_GOALS_ISSUES: usize = 64;
/// The most entries of `entries`: the entry rows the application's goal record keeps beside its
/// targets and task rows within the scheduler's 256 rows.
pub const MAX_GOAL_ENTRIES: usize = 96;
/// The longest entry name, in bytes.
pub const MAX_GOAL_NAME_BYTES: usize = 64;
/// The longest id an entry names (a pool, a rule), in bytes.
pub const MAX_GOAL_REFERENCE_BYTES: usize = 128;
/// The most rules one `governs` names.
pub const MAX_GOAL_GOVERNED: usize = 32;
/// The fewest options of a `tier` entry, and (Workflow #463 V1) of a `choice` variable.
pub const MIN_GOAL_CHOICE_OPTIONS: usize = 2;
/// The most options of a `tier` entry, and (Workflow #463 V1) of a `choice` variable.
pub const MAX_GOAL_CHOICE_OPTIONS: usize = 32;
/// Workflow #463 V1: the most options of an `ordered` variable.
pub const MAX_GOAL_LIST_VALUES: usize = 1024;
/// Workflow #463 V1: the largest `max_count` of an `ordered` variable.
pub const MAX_GOAL_ORDERED_COUNT: u64 = 32;
/// The longest option value, in bytes.
pub const MAX_GOAL_VALUE_BYTES: usize = 64;
/// The largest `scale_milli` of a `tier` option (the smallest is 1).
pub const MAX_GOAL_SCALE_MILLI: i64 = 1_000_000;
/// The largest integer of the file, in magnitude: the safe integers of JSON, 2^53 - 1.
pub const MAX_GOAL_SAFE_INTEGER: i64 = 9_007_199_254_740_991;

/// The type of an entry (`type`), one of the six of version 3 (Workflow #463 V1, which replaced
/// version 1's four types that governed packages by `variable`; version 2 since its fix round 3;
/// Workflow #455 RR1: version 3, `records` added).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GoalType {
    /// A group title between entries; no value, governs nothing.
    Heading,
    /// The author's text; no value, governs nothing.
    Note,
    /// A goal on one pool: an amount to hold, later with a deadline.
    Resource,
    /// One of 2 to 32 tiers, each scaling the fixed value of the rules it governs.
    Tier,
    /// Workflow #463 V1: the place on the page of a variable a package of the root declares; its
    /// value, its texts and its block are the variable's.
    Variable,
    /// Workflow #455 RR1: the records of whom to raise and to which grade, each a key of a table
    /// of the root's `goal-tables.json`; their values are a later slice's.
    Records,
}

impl GoalType {
    /// The six types of version 3, in the contract's order.
    pub const ALL: [Self; 6] = [
        Self::Heading,
        Self::Note,
        Self::Resource,
        Self::Tier,
        Self::Variable,
        Self::Records,
    ];

    /// The type's word in the file.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Heading => "heading",
            Self::Note => "note",
            Self::Resource => "resource",
            Self::Tier => "tier",
            Self::Variable => "variable",
            Self::Records => "records",
        }
    }

    /// The type a word names; `None` for any other word (a later version's type, and the four
    /// types Workflow #463 V1 replaced, too).
    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|goal_type| goal_type.as_str() == word)
    }

    /// The block every reader shows the type with: the only block version 3 gives it. `None` for
    /// a `variable` placement, which a reader shows with the placed variable's block.
    pub const fn base_block(self) -> Option<GoalBlock> {
        match self {
            Self::Heading => Some(GoalBlock::Group),
            Self::Note => Some(GoalBlock::Text),
            Self::Resource => Some(GoalBlock::GoalRow),
            Self::Tier => Some(GoalBlock::Choice),
            Self::Variable => None,
            Self::Records => Some(GoalBlock::RecordList),
        }
    }

    /// The members an entry of the type must hold.
    const fn required(self) -> &'static [&'static str] {
        match self {
            Self::Heading | Self::Note => HEADING_REQUIRED,
            Self::Resource => RESOURCE_REQUIRED,
            Self::Tier => TIER_REQUIRED,
            Self::Variable => VARIABLE_REQUIRED,
            Self::Records => RECORDS_REQUIRED,
        }
    }

    /// The members an entry of the type may hold besides the required ones.
    const fn optional(self) -> &'static [&'static str] {
        match self {
            Self::Heading | Self::Note | Self::Tier | Self::Records => COMMON_OPTIONAL,
            Self::Resource => RESOURCE_OPTIONAL,
            Self::Variable => VARIABLE_OPTIONAL,
        }
    }
}

const HEADING_REQUIRED: &[&str] = &["name", "type", "title"];
const RESOURCE_REQUIRED: &[&str] = &["name", "type", "title", "governs"];
const TIER_REQUIRED: &[&str] = &["name", "type", "title", "governs", "options", "default"];
/// Workflow #463 V1: a placement writes no texts and no value of its own.
const VARIABLE_REQUIRED: &[&str] = &["name", "type"];
/// Workflow #455 RR1: a `records` entry names its table and the most records it keeps.
const RECORDS_REQUIRED: &[&str] = &["name", "type", "title", "table", "max_records"];
const COMMON_OPTIONAL: &[&str] = &["block", "help"];
const RESOURCE_OPTIONAL: &[&str] = &["block", "help", "rate"];
const VARIABLE_OPTIONAL: &[&str] = &["block"];

/// A block (`block`): how a reader shows an entry or (Workflow #463 V1) a variable. Version 2, as
/// version 1, gives each type one block, its base block; a reader that meets a block it does not
/// know shows the type's base block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GoalBlock {
    /// A heading between entries (`heading`).
    Group,
    /// Text to read, not to change (`note`).
    Text,
    /// An amount to hold on a pool, with its current reading (`resource`).
    GoalRow,
    /// A number typed in, with its unit and its limits (an `integer` variable).
    Number,
    /// One of a few options, side by side up to four, in a drop-down above (`tier`, a `choice`
    /// variable).
    Choice,
    /// On or off (a `switch` variable).
    Switch,
    /// Values in an order a person sets, with search when the list is long (an `ordered`
    /// variable).
    OrderedList,
    /// Workflow #455 RR1: the records of whom to raise and to which grade (`records`).
    RecordList,
}

impl GoalBlock {
    /// The eight blocks of version 3: version 2's seven (version 1's) and `record_list`.
    pub const ALL: [Self; 8] = [
        Self::Group,
        Self::Text,
        Self::GoalRow,
        Self::Number,
        Self::Choice,
        Self::Switch,
        Self::OrderedList,
        Self::RecordList,
    ];

    /// The block's word in the file.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Group => "group",
            Self::Text => "text",
            Self::GoalRow => "goal_row",
            Self::Number => "number",
            Self::Choice => "choice",
            Self::Switch => "switch",
            Self::OrderedList => "ordered_list",
            Self::RecordList => "record_list",
        }
    }

    /// The block a word names; `None` for any other word.
    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|block| block.as_str() == word)
    }

    /// Workflow #463 V1: whether the block is one a variable is shown with (`number`, `choice`,
    /// `switch`, `ordered_list`), the only blocks a placement may write.
    pub const fn shows_a_variable(self) -> bool {
        matches!(
            self,
            Self::Number | Self::Choice | Self::Switch | Self::OrderedList
        )
    }
}

/// A text per locale, in the file's order: opaque to the Runtime.
pub type GoalText = Vec<(String, String)>;

/// A `goals.json` that keeps every rule of the reader: its entries in file order, which is their
/// position on the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandardPackGoals {
    /// The game directory the file belongs to (its `game`).
    pub game: String,
    pub entries: Vec<DeclaredGoal>,
}

impl StandardPackGoals {
    /// The entry named `name`.
    pub fn entry(&self, name: &str) -> Option<&DeclaredGoal> {
        self.entries.iter().find(|entry| entry.name == name)
    }

    /// Workflow #463 V1: the names the entries use for anything but a `variable` placement, which
    /// no variable of the root may have (`variable_conflict` of the root check,
    /// [`crate::check_root_variables`]).
    pub fn names_besides_placements(&self) -> BTreeSet<&str> {
        self.entries
            .iter()
            .filter(|entry| entry.kind != DeclaredGoalKind::Variable)
            .map(|entry| entry.name.as_str())
            .collect()
    }
}

/// One entry of the page: its stable name (the Lab's name and, later, its fact name), the block it
/// is shown with, its texts and its type with the type's members.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredGoal {
    pub name: String,
    /// The block written, or the type's base block when the entry writes none. Workflow #463 V1:
    /// for a `variable` placement the block it writes, `None` when it writes none (a reader then
    /// shows the placed variable's block).
    pub block: Option<GoalBlock>,
    /// The entry's title. Workflow #463 V1: `None` for a `variable` placement, whose variable
    /// carries its own texts.
    pub title: Option<GoalText>,
    pub help: Option<GoalText>,
    pub kind: DeclaredGoalKind,
}

impl DeclaredGoal {
    pub const fn goal_type(&self) -> GoalType {
        self.kind.goal_type()
    }
}

/// An entry's type with its members.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeclaredGoalKind {
    Heading,
    Note,
    /// `governs.pool`, and the optional `rate` a deadline reads (a later slice). Its default is
    /// "no goal": the entry writes none.
    Resource {
        pool: String,
        rate: Option<GoalRate>,
    },
    /// `governs.rules` and its tiers (a later slice compiles them).
    Tier {
        rules: Vec<String>,
        options: Vec<GoalTierOption>,
        default: String,
    },
    /// Workflow #463 V1: the place of the variable the entry's name names.
    Variable,
    /// Workflow #455 RR1: the table of the root's `goal-tables.json` the records are keys of
    /// (`table`), and the most records the entry keeps (`max_records`, 1 to
    /// [`MAX_GOAL_RECORDS`]). Its default is "no record": the entry writes none.
    Records {
        table: String,
        max_records: u64,
    },
}

impl DeclaredGoalKind {
    pub const fn goal_type(&self) -> GoalType {
        match self {
            Self::Heading => GoalType::Heading,
            Self::Note => GoalType::Note,
            Self::Resource { .. } => GoalType::Resource,
            Self::Tier { .. } => GoalType::Tier,
            Self::Variable => GoalType::Variable,
            Self::Records { .. } => GoalType::Records,
        }
    }
}

/// A `resource` entry's `rate`: the pool's net income per day, times 1000, signed, at its low and
/// its high end, written by the resource side; read by a deadline (a later slice).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GoalRate {
    pub floor_milli_per_day: i64,
    pub ceiling_milli_per_day: i64,
}

/// An `integer` variable's `unit` (Workflow #463 V1; an `integer` entry's before it): a time word,
/// whose values are milliseconds a reader shows in that unit, or a text per locale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoalUnit {
    Time(GoalTimeUnit),
    Text(GoalText),
}

/// The time words of `unit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GoalTimeUnit {
    Second,
    Minute,
    Hour,
    Day,
}

impl GoalTimeUnit {
    pub const ALL: [Self; 4] = [Self::Second, Self::Minute, Self::Hour, Self::Day];

    /// The unit's word in the file.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Second => "second",
            Self::Minute => "minute",
            Self::Hour => "hour",
            Self::Day => "day",
        }
    }

    pub(crate) fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|unit| unit.as_str() == word)
    }
}

/// One option of a `choice` or `ordered` variable (Workflow #463 V1; of such an entry before it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalOption {
    pub value: String,
    pub title: GoalText,
}

/// One tier of a `tier` entry: its value, its title and the scale, times 1000, it gives the fixed
/// value of the rules the entry governs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalTierOption {
    pub value: String,
    pub title: GoalText,
    pub scale_milli: i64,
}

/// A rule of `schedule.json` as the references hold it (G-R1 fix round 1): the package it runs,
/// which a `tier` entry that governs the rule is held to, and whether it writes
/// `fixed_value_milli`. Workflow #455 G-SLx (register §1.501): the rules that follow it, which
/// G-R1 fix round 2 held the tier to for the rule of irreversibility, are no reference any more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalRule {
    /// The rule's `package_id`.
    pub package_id: String,
    /// The rule writes `fixed_value_milli`.
    pub fixed_value: bool,
}

/// Workflow #463 V1: a variable of the game root as the references hold it: the block its kind is
/// shown with (the first declaration's, in registry order) and every package that declares it, in
/// registry order. Workflow #455 TK-1: and whether only a rule gives its value (the first
/// declaration's `given_by`), which no placement may place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalVariable {
    pub block: GoalBlock,
    pub rule_given: bool,
    pub packages: Vec<String>,
}

/// #455 SL2 (register §1.547; contracts/standard-pack-goals.md, the row of `goal_pool_unvalued`;
/// contracts/standard-pack-goal-tables.md, the row of `table_pool_unvalued`): what a pool of the
/// composed schedule offers a goal, as [`GoalReferences::pools`] holds it: the one map the goal check
/// and the goal tables' check both read, each by its own rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoalPool {
    /// Its `valuation` holds both `scale` and `gap`, or (#455 B3-P) it writes no `valuation` and
    /// its `target_defaults` holds both `scale` and `importance_milli`: a `resource` entry may
    /// govern it, and a need may land on it.
    Valued,
    /// It writes `spend_line` (#455 SL1) and is not [`Self::Valued`]: a `resource` entry may govern
    /// it, the goal on it being the pool's line; no need may land on it (`table_pool_unvalued`), as
    /// a line gives no step and no importance.
    Line,
    /// Neither: `goal_pool_unvalued` for a `resource` entry, `table_pool_unvalued` for an item a
    /// need lands on.
    Unvalued,
}

/// What the references of a declaration are held to (`check_standard_pack_goal_references`): what
/// the game root offers. G-R1 fix round 1: made only by [`GoalReferences::new`], from every
/// package of the root; there is no default, so a reader cannot leave the packages out by
/// omission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalReferences {
    /// The pools of the composed schedule by id, each with what it offers a goal ([`GoalPool`]):
    /// [`GoalPool::Valued`] when its `valuation` holds both `scale` and `gap`, or (#455 B3-P) when
    /// it writes no `valuation` and its `target_defaults` holds both `scale` and
    /// `importance_milli`; else (#455 SL2) [`GoalPool::Line`] when it writes `spend_line`; else
    /// [`GoalPool::Unvalued`]. None without `schedule.json`.
    pub pools: BTreeMap<String, GoalPool>,
    /// The rules of `schedule.json` by id; none without `schedule.json`.
    pub rules: BTreeMap<String, GoalRule>,
    /// Workflow #463 V1: the variables the packages of the root declare, by name; none until a
    /// reader adds them, so that every placement is then `goal_variable_unknown`.
    pub variables: BTreeMap<String, GoalVariable>,
    /// Workflow #455 RR1: the tables of the root's `goal-tables.json` a `records` entry may name:
    /// `Some` of the tables of a file the reader and its references accept, `Some` empty (the
    /// default) for a root without the file, so that every records entry is then
    /// `goal_table_unknown`; `None` for a root whose file is refused: a records entry's table is
    /// then not judged (that file's problems are its own, and it applies no records entry).
    pub tables: Option<BTreeSet<String>>,
    /// The packages of the game root's `bundle.json` by id ([`GoalReferences::new`]). Workflow
    /// #455 G-SLx (register §1.501): only which packages the root has; until 0.12.77 each with
    /// whether it can do something irreversible.
    packages: BTreeSet<String>,
}

/// Workflow #455 G-R2s (register §1.369; contracts/standard-pack-schedule.md, "The irreversible
/// mark"): which packages of one game root can do something irreversible, by G-R1's rule over the
/// whole root ([`IrreversiblePackages::new`]), and which packages of the root could not be read.
/// The one copy of the rule. Its readers since Workflow #455 G-SLx (register §1.501), which took
/// it out of the goal check and out of the variables' judgement: the standard-pack composer, which
/// takes one per game root as a required input for its `standard_pack_package_unreadable`
/// warnings (the packages that could not be read), and the standard-pack trial's irreversible
/// mark. Made only by [`IrreversiblePackages::new`], from what a reader read of every package of
/// the root; there is no default, so no reader can answer "nothing is irreversible" by omission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrreversiblePackages {
    /// The packages whose declaration was read, by id, each with the capabilities it provides or
    /// its remedies list that a package of the root marks irreversible: it can do something
    /// irreversible when there is one. Workflow #463 V2 fix round 2: kept, so that a reader can
    /// name the capability that makes a package irreversible ([`Self::irreversible_capabilities`];
    /// since Workflow #455 G-SLx the standard-pack trial's basis alone).
    packages: BTreeMap<String, BTreeSet<String>>,
    /// The packages whose declaration could not be read, by id.
    unreadable: BTreeSet<String>,
    /// Workflow #500 SV-2 (register §1.511): what each package whose declaration was read declares
    /// of variables, by id, when its reader read them ([`DeclaredCapabilities::variables`]): the
    /// standard-pack composer holds a rule's values to it ([`Self::package_variables`]).
    variables: BTreeMap<String, Vec<PackageVariable>>,
    /// Workflow #482 P: the packages a package of the root whose declaration was read names as its
    /// prerequisite, by id ([`crate::standard_pack_prerequisite_packages`]), which the composer's
    /// classification reads ([`Self::prerequisite_packages`]).
    prerequisites: BTreeSet<String>,
}

/// Workflow #455 G-R2s fix round 3 (register §1.369; contracts/standard-pack-goals.md,
/// "Irreversibility"): what a reader read of one package's declarations that the rule
/// ([`IrreversiblePackages::new`]) judges. Both members are required, so no reader leaves the
/// remedies out by omission; there is no default. Workflow #500 SV-2 (register §1.511): and, a
/// third required member, the variables its control declaration declares, which the standard-pack
/// composer holds a rule's `variables` to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredCapabilities {
    /// The capabilities its control declaration provides (`provides[]`), every one `true` when
    /// its entry writes `irreversible: true`.
    pub provides: BTreeMap<String, bool>,
    /// Every capability a remedy declaration of its mappings lists (`remedy.capabilities`): every
    /// capability the mapping lists, its default or not, whatever an instance chooses.
    pub remedies: BTreeSet<String>,
    /// Workflow #500 SV-2: the variables its control declaration declares (`variables`, empty when
    /// it declares none), as the Runtime's metadata reader reads them; `None` where the reader
    /// reads no variables (the offline pack rows and `standard-pack catalog --cut`, which compose
    /// a root to show and to compare it): the composer then holds no rule's values of the package
    /// to its declaration, and the Runtime's own composition, which reads them, is the one that
    /// decides.
    pub variables: Option<Vec<PackageVariable>>,
    /// Workflow #482 P (`contracts/standard-pack-schedule.md`, "Classification"): the package its
    /// control declaration names in `prerequisite_package_id`; `None` when it names none, and where
    /// the reader reads no prerequisite (the offline pack rows and `standard-pack catalog --cut`,
    /// whose compositions answer no classification). The composer's classification reads it
    /// ([`IrreversiblePackages::prerequisite_packages`]).
    pub prerequisite: Option<String>,
}

impl IrreversiblePackages {
    /// The packages of a game root whose `bundle.json` lists exactly the packages of `declared`,
    /// each with what its declarations say ([`DeclaredCapabilities`]), or `None` when the reader
    /// could not read them. A capability is irreversible when any package of the root marks it so
    /// (contracts/remedies.md §2.3, "any provider"), and a package can do something irreversible
    /// when it provides such a capability, marked by itself or not (G-R1 fix round 1), or, fix
    /// round 3 (the coordinator's ruling of 11-14), when a remedy declaration of its mappings lists
    /// one: its blocked run can lead to that capability's provider.
    pub fn new(declared: BTreeMap<String, Option<DeclaredCapabilities>>) -> Self {
        let irreversible = declared
            .values()
            .flatten()
            .flat_map(|declaration| &declaration.provides)
            .filter(|(_, marked)| **marked)
            .map(|(capability, _)| capability.clone())
            .collect::<BTreeSet<_>>();
        let mut packages = BTreeMap::new();
        let mut unreadable = BTreeSet::new();
        let mut variables = BTreeMap::new();
        let mut named = Vec::new();
        for (package_id, declaration) in declared {
            match declaration {
                Some(declaration) => {
                    let reached = declaration
                        .provides
                        .keys()
                        .chain(&declaration.remedies)
                        .filter(|capability| irreversible.contains(*capability))
                        .cloned()
                        .collect::<BTreeSet<_>>();
                    // Workflow #500 SV-2: what it declares of variables, when its reader read it.
                    if let Some(declared_variables) = declaration.variables {
                        variables.insert(package_id.clone(), declared_variables);
                    }
                    // Workflow #482 P: the package it names as its prerequisite, if any.
                    if let Some(prerequisite) = declaration.prerequisite {
                        named.push((package_id.clone(), prerequisite));
                    }
                    packages.insert(package_id, reached);
                }
                None => {
                    unreadable.insert(package_id);
                }
            }
        }
        let prerequisites = crate::standard_pack_prerequisite_packages(
            named
                .iter()
                .map(|(package_id, prerequisite)| (package_id.as_str(), prerequisite.as_str())),
        );
        Self {
            packages,
            unreadable,
            variables,
            prerequisites,
        }
    }

    /// Workflow #482 P (`contracts/standard-pack-schedule.md`, "Classification"): the packages a
    /// package of the root whose declaration was read names as its prerequisite (its control
    /// declaration's `prerequisite_package_id`), a held or unclassified package's too, a package
    /// that names itself left out; the composer's classification sets apart those of them nothing
    /// else classifies (`classify_standard_pack_packages`).
    pub fn prerequisite_packages(&self) -> &BTreeSet<String> {
        &self.prerequisites
    }

    /// Workflow #500 SV-2 (register §1.511; contracts/standard-pack-schedule.md, "A rule's
    /// variable values"): the variables the package `package_id` declares, in declaration order;
    /// `None` when it is no package of the root, its declaration could not be read, or its reader
    /// read no variables ([`DeclaredCapabilities::variables`]).
    pub fn package_variables(&self, package_id: &str) -> Option<&[PackageVariable]> {
        self.variables.get(package_id).map(Vec::as_slice)
    }

    /// Whether the package `package_id`, whose declaration was read, can do something
    /// irreversible; `None` when it is no package of the root or its declaration could not be
    /// read.
    pub fn package(&self, package_id: &str) -> Option<bool> {
        self.packages
            .get(package_id)
            .map(|reached| !reached.is_empty())
    }

    /// Workflow #463 V2 fix round 2: the capabilities the package `package_id`, whose declaration
    /// was read, provides or its remedies list that a package of the root marks irreversible
    /// (empty when it can do nothing irreversible); `None` when it is no package of the root or
    /// its declaration could not be read.
    pub fn irreversible_capabilities(&self, package_id: &str) -> Option<&BTreeSet<String>> {
        self.packages.get(package_id)
    }

    /// The packages of the root whose declaration could not be read, by id.
    pub fn unreadable(&self) -> &BTreeSet<String> {
        &self.unreadable
    }

    /// G-R2s, the safe side: whether the package `package_id` counts as able to do something
    /// irreversible (since Workflow #455 G-SLx, register §1.501, the standard-pack trial's mark
    /// alone reads it). It does unless every package of the root was read and `package_id` is one
    /// of them that provides no irreversible capability: a package of the root that could not be
    /// read leaves every capability of the root unknown, and a package no reader read is no
    /// package the rule can clear.
    pub fn counts_irreversible(&self, package_id: &str) -> bool {
        !self.unreadable.is_empty() || self.package(package_id) != Some(false)
    }
}

impl GoalReferences {
    /// The references of a game root whose `bundle.json` lists exactly the packages `packages`,
    /// by id. A package `packages` does not name is no package of the root: a rule that runs it,
    /// or (Workflow #463 V1) a variable it declares, is never passed (`goal_package_unknown`). The
    /// pools, the rules and the variables start empty. Workflow #455 G-SLx (register §1.501):
    /// until 0.12.77 it took what each package's declarations provide and list, for the rule of
    /// irreversibility, which the check no longer applies.
    pub fn new(packages: BTreeSet<String>) -> Self {
        Self {
            pools: BTreeMap::new(),
            rules: BTreeMap::new(),
            variables: BTreeMap::new(),
            tables: Some(BTreeSet::new()),
            packages,
        }
    }

    /// Whether `package_id` is a package of the root.
    fn knows(&self, package_id: &str) -> bool {
        self.packages.contains(package_id)
    }
}

/// `goals.json`'s bytes, read for the game directory `game` (contract "The checks", the reader's
/// rows). Every violation is one issue at its JSON pointer, at most
/// [`MAX_STANDARD_PACK_GOALS_ISSUES`]: every member repeated in one object first, then the others
/// in document order:
///
/// - `goal_out_of_limits` (fix round 1): the file is larger than [`MAX_STANDARD_PACK_GOALS_BYTES`]
///   (the whole document); a list, a map, a text's locales, or the bytes of a name, an option
///   value, an id, a locale or a text outside its limit (at what exceeds); Workflow #455 RR1: a
///   `records` entry's `max_records` outside 1 to [`MAX_GOAL_RECORDS`];
/// - `malformed`: no JSON or no object (the whole document; a byte-order mark too); a member
///   repeated in one object, unknown, missing or not of its type (an integer outside the safe
///   integers too), a `schema_version` other than [`STANDARD_PACK_GOALS_SCHEMA_VERSION`] and
///   the [`STANDARD_PACK_GOALS_RETIRED_SCHEMA_VERSIONS`] (a version this build does not know yet),
///   a name, an option value or an id outside its form;
/// - `goal_version_retired` (Workflow #463 V1 fix round 3): `schema_version` is one of the
///   [`STANDARD_PACK_GOALS_RETIRED_SCHEMA_VERSIONS`], version 1 or (Workflow #455 RR1) version 2,
///   at `/schema_version`; the document is read no further;
/// - `game_mismatch`: `game` is not the directory's;
/// - `goal_name_duplicate`: a name an earlier entry has (at the later `name`);
/// - `goal_type_unknown`: a `type` that is none of the six of version 3 (Workflow #463 V1: the
///   four types version 1 governed packages with too);
/// - `goal_block_mismatch`: a `block` other than the type's base block, or (Workflow #463 V1) a
///   placement's `block` that is no block a variable is shown with;
/// - `goal_range_invalid`: an option value written twice, a tier's `scale_milli` outside 1 to
///   [`MAX_GOAL_SCALE_MILLI`];
/// - `goal_default_invalid`: a tier's `default` that is none of its option values;
/// - `goal_rate_invalid`: a `rate` whose ceiling is below its floor.
pub fn parse_standard_pack_goals(
    bytes: &[u8],
    game: &str,
) -> Result<StandardPackGoals, Vec<StandardPackRootIssue>> {
    let mut check = Check::new(STANDARD_PACK_GOALS_FILE);
    if bytes.len() > MAX_STANDARD_PACK_GOALS_BYTES {
        check.out_of_limits("");
        return Err(check.issues);
    }
    let mut repeated = Vec::new();
    let Some(document) = read_document(bytes, &mut repeated) else {
        check.malformed("");
        return Err(check.issues);
    };
    // The reader meets a repeated member while it reads the document, before any member is
    // judged: these come first (contract "The checks").
    for pointer in repeated {
        check.malformed(pointer);
    }
    let goals = check.document(&document, game);
    match goals {
        Some(goals) if check.issues.is_empty() => Ok(goals),
        // Every path that gives no declaration records why; an empty list would hide a refusal.
        _ if check.issues.is_empty() => {
            check.malformed("");
            Err(check.issues)
        }
        _ => Err(check.issues),
    }
}

/// The references of an accepted declaration, held to what the game root offers (contract "The
/// checks", the references' rows), entry by entry in file order:
///
/// - `goal_pool_unknown`: a `resource` entry's pool is not a pool of the composed schedule;
/// - `goal_pool_unvalued`: its pool gives a goal no step and importance: its `valuation` lacks
///   `scale` or `gap`, and (#455 B3-P) it writes no `target_defaults` in their place, nor (#455
///   SL2) `spend_line`, whose goal is the pool's line ([`GoalReferences::pools`],
///   [`GoalPool::Unvalued`]);
/// - `goal_package_unknown`: (fix round 1) the package a governed rule runs, or (Workflow #463 V1)
///   a package that declares a placed variable, is not a package of `bundle.json`;
/// - `goal_rule_unknown`: a `tier` entry's rule is not a rule of `schedule.json`;
/// - `goal_tier_without_fixed_value`: that rule, its package passed, writes no
///   `fixed_value_milli`;
/// - Workflow #463 V1: `goal_variable_unknown` (a placement names no variable a package of the
///   root declares, at its `name`) and `goal_block_mismatch` (a placement's `block` is not the
///   placed variable's, at its `block`);
/// - Workflow #455 TK-1: `goal_variable_rule_given` (a placement places a variable only a rule
///   gives, `given_by`, which is no person's to set, at its `name`);
/// - Workflow #455 RR1: `goal_table_unknown` (a `records` entry's table is no table of the root's
///   accepted `goal-tables.json`, [`GoalReferences::tables`], at its `table`; not judged while that
///   file is refused).
///
/// Workflow #455 G-SLx (register §1.501): `goal_governs_irreversible`, which until 0.12.77 an
/// entry got that governed, reached or followed a package that can do something irreversible, is
/// given here no more; such an entry is judged as for any other package.
pub fn check_standard_pack_goal_references(
    goals: &StandardPackGoals,
    references: &GoalReferences,
) -> Vec<StandardPackRootIssue> {
    let mut check = Check::new(STANDARD_PACK_GOALS_FILE);
    for (index, goal) in goals.entries.iter().enumerate() {
        let pointer = format!("/entries/{index}");
        let governs = at(&pointer, "governs");
        // G-R1 fix round 2, for whoever adds an entry kind: this match has no wildcard, so a new
        // kind needs an arm, and that arm must either judge everything the kind names (its
        // packages, its rules, its pools) against the references, or state why the kind names
        // nothing, as a heading and a note name nothing.
        match &goal.kind {
            DeclaredGoalKind::Heading | DeclaredGoalKind::Note => {}
            DeclaredGoalKind::Resource { pool, .. } => {
                let at_pool = at(&governs, "pool");
                // #455 SL2: a pool that writes `spend_line` takes its line from a resource entry.
                match references.pools.get(pool) {
                    None => check.issue(StandardPackProblem::GoalPoolUnknown, at_pool),
                    Some(GoalPool::Unvalued) => {
                        check.issue(StandardPackProblem::GoalPoolUnvalued, at_pool);
                    }
                    Some(GoalPool::Valued | GoalPool::Line) => {}
                }
            }
            DeclaredGoalKind::Tier { rules, .. } => {
                let at_rules = at(&governs, "rules");
                for (position, rule_id) in rules.iter().enumerate() {
                    let at_rule = format!("{at_rules}/{position}");
                    let Some(rule) = references.rules.get(rule_id) else {
                        check.issue(StandardPackProblem::GoalRuleUnknown, at_rule);
                        continue;
                    };
                    // Fix round 1: a rule names the package it runs, which is held to be a package
                    // of the root. Workflow #455 G-SLx: whether that package, or one a rule that
                    // follows it runs, can do something irreversible is not judged any more.
                    if !references.knows(&rule.package_id) {
                        check.issue(StandardPackProblem::GoalPackageUnknown, at_rule);
                    } else if !rule.fixed_value {
                        check.issue(StandardPackProblem::GoalTierWithoutFixedValue, at_rule);
                    }
                }
            }
            // Workflow #463 V1: a placement names the packages that declare the variable it
            // places, each held to be a package of the root. Workflow #455 G-SLx: whether one of
            // them can do something irreversible is not judged any more.
            DeclaredGoalKind::Variable => {
                let at_name = at(&pointer, "name");
                let Some(variable) = references.variables.get(&goal.name) else {
                    check.issue(StandardPackProblem::GoalVariableUnknown, at_name);
                    continue;
                };
                if variable.rule_given {
                    check.issue(StandardPackProblem::GoalVariableRuleGiven, at_name);
                } else if !variable
                    .packages
                    .iter()
                    .all(|package_id| references.knows(package_id))
                {
                    check.issue(StandardPackProblem::GoalPackageUnknown, at_name);
                } else if goal.block.is_some_and(|block| block != variable.block) {
                    check.issue(
                        StandardPackProblem::GoalBlockMismatch,
                        at(&pointer, "block"),
                    );
                }
            }
            // Workflow #455 RR1: a records entry names a table of the root's `goal-tables.json`,
            // judged against an accepted file only: while that file is refused its own problems
            // say why, and it applies no records entry.
            DeclaredGoalKind::Records { table, .. } => {
                if references
                    .tables
                    .as_ref()
                    .is_some_and(|tables| !tables.contains(table))
                {
                    check.issue(StandardPackProblem::GoalTableUnknown, at(&pointer, "table"));
                }
            }
        }
    }
    check.issues
}

/// An entry's name: 1 to [`MAX_GOAL_NAME_BYTES`] bytes of `[a-z0-9][a-z0-9_]*`.
pub fn goal_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= MAX_GOAL_NAME_BYTES
        && bytes
            .next()
            .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// A tier's option value: 1 to [`MAX_GOAL_VALUE_BYTES`] bytes of `[a-z0-9][a-z0-9_.:-]*`.
fn option_value(value: &str) -> bool {
    let mut bytes = value.bytes();
    value.len() <= MAX_GOAL_VALUE_BYTES
        && bytes
            .next()
            .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
        && bytes.all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_.:-".contains(&byte)
        })
}

/// An id an entry names: 1 to [`MAX_GOAL_REFERENCE_BYTES`] bytes without a control character.
fn opaque_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_GOAL_REFERENCE_BYTES && !id.chars().any(char::is_control)
}

/// Fix round 1: what is wrong with `text`, a name, an option value or an id of the form `form`:
/// `goal_out_of_limits` when it is empty or longer than `max` bytes, else `malformed` when it
/// breaks its form; `None` when it keeps both. Workflow #463 V1: shared with the reader of a
/// package's `variables`.
pub(crate) fn bounded(
    text: &str,
    max: usize,
    form: fn(&str) -> bool,
) -> Option<StandardPackProblem> {
    if text.is_empty() || text.len() > max {
        Some(StandardPackProblem::GoalOutOfLimits)
    } else if form(text) {
        None
    } else {
        Some(StandardPackProblem::Malformed)
    }
}

/// The checks of one document: the issues found so far. Workflow #463 V1: shared with the reader
/// of a package's `variables` ([`crate::package_variables`]), which reads the value types this
/// reader read before it, with the file it reports in.
pub(crate) struct Check {
    file: &'static str,
    /// Workflow #455 RR1: the word of a bound of the shape broken: `goal_out_of_limits`, or the
    /// word of the file [`Check::with_limits`] names (`goal-tables.json`'s `table_out_of_limits`).
    limits: StandardPackProblem,
    issues: Vec<StandardPackRootIssue>,
}

impl Check {
    /// The checks of a document of `file`, with no issue yet.
    pub(crate) const fn new(file: &'static str) -> Self {
        Self::with_limits(file, StandardPackProblem::GoalOutOfLimits)
    }

    /// Workflow #455 RR1: the checks of a document of `file` whose broken bounds are `limits`.
    pub(crate) const fn with_limits(file: &'static str, limits: StandardPackProblem) -> Self {
        Self {
            file,
            limits,
            issues: Vec::new(),
        }
    }

    /// The issues found so far, in the order they were found.
    pub(crate) fn issues(&self) -> &[StandardPackRootIssue] {
        &self.issues
    }

    /// Workflow #455 RR1: the issues found, in the order they were found.
    pub(crate) fn into_issues(self) -> Vec<StandardPackRootIssue> {
        self.issues
    }

    pub(crate) fn issue(&mut self, problem: StandardPackProblem, pointer: impl Into<String>) {
        if self.issues.len() < MAX_STANDARD_PACK_GOALS_ISSUES {
            self.issues
                .push(StandardPackRootIssue::new(self.file, problem, pointer));
        }
    }

    pub(crate) fn malformed(&mut self, pointer: impl Into<String>) {
        self.issue(StandardPackProblem::Malformed, pointer);
    }

    /// Fix round 1: a bound of the shape broken, at what exceeds it (Workflow #455 RR1: with the
    /// file's own word).
    pub(crate) fn out_of_limits(&mut self, pointer: impl Into<String>) {
        self.issue(self.limits, pointer);
    }

    /// An object of the members `required` and `optional`: an unknown member and a missing one
    /// are `malformed` at its pointer, a value that is no object at the value's.
    pub(crate) fn object<'v>(
        &mut self,
        value: &'v Value,
        pointer: &str,
        required: &[&str],
        optional: &[&str],
    ) -> Option<&'v Map<String, Value>> {
        let Some(object) = value.as_object() else {
            self.malformed(pointer);
            return None;
        };
        self.members(object, pointer, required, optional);
        Some(object)
    }

    pub(crate) fn members(
        &mut self,
        object: &Map<String, Value>,
        pointer: &str,
        required: &[&str],
        optional: &[&str],
    ) {
        for name in object.keys() {
            if !required.contains(&name.as_str()) && !optional.contains(&name.as_str()) {
                self.malformed(at(pointer, name));
            }
        }
        for name in required {
            if !object.contains_key(*name) {
                self.malformed(at(pointer, name));
            }
        }
    }

    /// A list of `min..=max` items; a count outside is `goal_out_of_limits` at the list.
    pub(crate) fn list<'v>(
        &mut self,
        value: &'v Value,
        pointer: &str,
        (min, max): (usize, usize),
    ) -> Option<&'v [Value]> {
        let Some(items) = value.as_array() else {
            self.malformed(pointer);
            return None;
        };
        if !(min..=max).contains(&items.len()) {
            self.out_of_limits(pointer);
        }
        Some(items.as_slice())
    }

    /// A string of 1 to `max` bytes, never read further: no string is `malformed`, one of another
    /// length `goal_out_of_limits`.
    pub(crate) fn string(&mut self, value: &Value, pointer: &str, max: usize) -> Option<String> {
        match value.as_str() {
            Some(text) if !text.is_empty() && text.len() <= max => Some(text.to_owned()),
            Some(_) => {
                self.out_of_limits(pointer);
                None
            }
            None => {
                self.malformed(pointer);
                None
            }
        }
    }

    /// A text: 1 to 16 locales of 1 to 35 bytes each, each text 1 to `max` bytes, as the display
    /// texts of `pack-catalog.json` (`ui.json`'s before Workflow #477 PC-1); a count or a length
    /// outside is `goal_out_of_limits` at what exceeds.
    pub(crate) fn text(&mut self, value: &Value, pointer: &str, max: usize) -> Option<GoalText> {
        let Some(locales) = value.as_object() else {
            self.malformed(pointer);
            return None;
        };
        let mut complete = (1..=MAX_PACK_CATALOG_LOCALES).contains(&locales.len());
        if !complete {
            self.out_of_limits(pointer);
        }
        let mut text = Vec::new();
        for (locale, value) in locales {
            let at_locale = at(pointer, locale);
            if locale.is_empty() || locale.len() > MAX_PACK_CATALOG_LOCALE_BYTES {
                self.out_of_limits(at_locale);
                complete = false;
                continue;
            }
            match self.string(value, &at_locale, max) {
                Some(written) => text.push((locale.clone(), written)),
                None => complete = false,
            }
        }
        complete.then_some(text)
    }

    /// Workflow #463 V1: an entry's `title` (required, reported missing with its members) and its
    /// optional `help`, as texts; `None` when either breaks its rules.
    pub(crate) fn texts(
        &mut self,
        object: &Map<String, Value>,
        pointer: &str,
    ) -> Option<(GoalText, Option<GoalText>)> {
        let title = object.get("title").and_then(|title| {
            self.text(title, &at(pointer, "title"), MAX_PACK_CATALOG_TITLE_BYTES)
        });
        let help = match object.get("help") {
            None => Some(None),
            Some(help) => self
                .text(help, &at(pointer, "help"), MAX_PACK_CATALOG_SUMMARY_BYTES)
                .map(Some),
        };
        Some((title?, help?))
    }

    /// An integer within the safe integers of JSON.
    pub(crate) fn integer(&mut self, value: &Value, pointer: &str) -> Option<i64> {
        match value.as_i64() {
            Some(integer)
                if (-MAX_GOAL_SAFE_INTEGER..=MAX_GOAL_SAFE_INTEGER).contains(&integer) =>
            {
                Some(integer)
            }
            _ => {
                self.malformed(pointer);
                None
            }
        }
    }

    /// A whole number from 0 within the safe integers of JSON.
    pub(crate) fn count(&mut self, value: &Value, pointer: &str) -> Option<u64> {
        match value.as_u64() {
            Some(count) if count <= MAX_GOAL_SAFE_INTEGER.unsigned_abs() => Some(count),
            _ => {
                self.malformed(pointer);
                None
            }
        }
    }

    /// An id an entry names ([`opaque_id`]; its length [`bounded`]).
    fn reference(&mut self, value: &Value, pointer: &str) -> Option<String> {
        let Some(id) = value.as_str() else {
            self.malformed(pointer);
            return None;
        };
        match bounded(id, MAX_GOAL_REFERENCE_BYTES, opaque_id) {
            None => Some(id.to_owned()),
            Some(problem) => {
                self.issue(problem, pointer);
                None
            }
        }
    }

    fn document(&mut self, value: &Value, game: &str) -> Option<StandardPackGoals> {
        let document = self.object(value, "", &["schema_version", "game", "entries"], &[])?;
        match document.get("schema_version").map(Value::as_str) {
            None | Some(Some(STANDARD_PACK_GOALS_SCHEMA_VERSION)) => {}
            // Workflow #463 V1 fix round 3: version 1, which release 0.12.60 read, is read no
            // more and says so with a word of its own; the document is read no further, as an
            // entry of an unknown type is not. Workflow #455 RR1: so is version 2, which releases
            // 0.12.61 to 0.12.91 read.
            Some(Some(retired))
                if STANDARD_PACK_GOALS_RETIRED_SCHEMA_VERSIONS.contains(&retired) =>
            {
                self.issue(StandardPackProblem::GoalVersionRetired, "/schema_version");
                return None;
            }
            // Any other version, a later one included, is `malformed` there, as before.
            Some(_) => self.malformed("/schema_version"),
        }
        match document.get("game").map(Value::as_str) {
            Some(None) => self.malformed("/game"),
            Some(Some(declared)) if declared != game => {
                self.issue(StandardPackProblem::GameMismatch, "/game");
            }
            _ => {}
        }
        let entries = self.list(document.get("entries")?, "/entries", (0, MAX_GOAL_ENTRIES))?;
        let mut names = BTreeSet::new();
        let mut typed = Vec::new();
        let mut complete = true;
        for (index, entry) in entries.iter().enumerate() {
            match self.entry(entry, index, &mut names) {
                Some(goal) => typed.push(goal),
                None => complete = false,
            }
        }
        complete.then(|| StandardPackGoals {
            game: game.to_owned(),
            entries: typed,
        })
    }

    /// One entry: its name, its type, its members, its block, its texts and its type's members.
    /// An entry whose type is unknown is not read further.
    fn entry(
        &mut self,
        value: &Value,
        index: usize,
        names: &mut BTreeSet<String>,
    ) -> Option<DeclaredGoal> {
        let pointer = format!("/entries/{index}");
        let Some(object) = value.as_object() else {
            self.malformed(&pointer);
            return None;
        };
        let name = self.name(object.get("name"), &pointer, names);
        let at_type = at(&pointer, "type");
        let goal_type = match object.get("type") {
            None => {
                self.malformed(at_type);
                return None;
            }
            Some(Value::String(word)) => match GoalType::from_word(word) {
                Some(goal_type) => goal_type,
                None => {
                    self.issue(StandardPackProblem::GoalTypeUnknown, at_type);
                    return None;
                }
            },
            Some(_) => {
                self.malformed(at_type);
                return None;
            }
        };
        self.members(object, &pointer, goal_type.required(), goal_type.optional());
        let block = self.block(object.get("block"), &pointer, goal_type.base_block());
        // Workflow #463 V1: a placement writes no texts; the placed variable carries its own.
        let texts = match goal_type {
            GoalType::Variable => Some((None, None)),
            _ => self
                .texts(object, &pointer)
                .map(|(title, help)| (Some(title), help)),
        };
        let kind = self.kind(goal_type, object, &pointer);
        let (title, help) = texts?;
        Some(DeclaredGoal {
            name: name?,
            block: block?,
            title,
            help,
            kind: kind?,
        })
    }

    /// The `block` an entry writes, judged against its type's base block `base`: left out, the
    /// base block; written, the base block. Workflow #463 V1: a placement (no base block) may
    /// leave it out (`None`) or write a block a variable is shown with, which the references hold
    /// to the placed variable's. Any other word is `goal_block_mismatch`. Shared with the reader
    /// of a package's `variables`, which gives its type's base block.
    pub(crate) fn block(
        &mut self,
        value: Option<&Value>,
        pointer: &str,
        base: Option<GoalBlock>,
    ) -> Option<Option<GoalBlock>> {
        let at_block = at(pointer, "block");
        match (value, base) {
            (None, base) => Some(base),
            (Some(Value::String(word)), Some(base)) if word == base.as_str() => Some(Some(base)),
            (Some(Value::String(word)), None) => match GoalBlock::from_word(word) {
                Some(block) if block.shows_a_variable() => Some(Some(block)),
                _ => {
                    self.issue(StandardPackProblem::GoalBlockMismatch, at_block);
                    None
                }
            },
            (Some(Value::String(_)), Some(_)) => {
                self.issue(StandardPackProblem::GoalBlockMismatch, at_block);
                None
            }
            (Some(_), _) => {
                self.malformed(at_block);
                None
            }
        }
    }

    /// The entry's name ([`goal_name`]; its length [`bounded`]), once in the file. A missing name
    /// is reported with the entry's members.
    fn name(
        &mut self,
        value: Option<&Value>,
        pointer: &str,
        names: &mut BTreeSet<String>,
    ) -> Option<String> {
        let at_name = at(pointer, "name");
        let Value::String(name) = value? else {
            self.malformed(at_name);
            return None;
        };
        if let Some(problem) = bounded(name, MAX_GOAL_NAME_BYTES, goal_name) {
            self.issue(problem, at_name);
            return None;
        }
        if names.insert(name.clone()) {
            Some(name.clone())
        } else {
            self.issue(StandardPackProblem::GoalNameDuplicate, at_name);
            None
        }
    }

    fn kind(
        &mut self,
        goal_type: GoalType,
        object: &Map<String, Value>,
        pointer: &str,
    ) -> Option<DeclaredGoalKind> {
        match goal_type {
            GoalType::Heading => Some(DeclaredGoalKind::Heading),
            GoalType::Note => Some(DeclaredGoalKind::Note),
            GoalType::Resource => {
                let pool = self.governs_pool(object, pointer);
                let rate = match object.get("rate") {
                    None => Some(None),
                    Some(rate) => self.rate(rate, &at(pointer, "rate")).map(Some),
                };
                Some(DeclaredGoalKind::Resource {
                    pool: pool?,
                    rate: rate?,
                })
            }
            GoalType::Tier => {
                let rules = self.governs_list(object, pointer, "rules");
                let options = object
                    .get("options")
                    .and_then(|options| self.tier_options(options, &at(pointer, "options")));
                let values = options.as_ref().map(|options| {
                    options
                        .iter()
                        .map(|option| option.value.clone())
                        .collect::<Vec<_>>()
                });
                let default = self.one_of(object, pointer, values.as_deref());
                Some(DeclaredGoalKind::Tier {
                    rules: rules?,
                    options: options?,
                    default: default?,
                })
            }
            GoalType::Variable => Some(DeclaredGoalKind::Variable),
            // Workflow #455 RR1: the table's name, of an entry name's form, and the most records.
            GoalType::Records => {
                let table = object
                    .get("table")
                    .and_then(|table| self.table_name(table, &at(pointer, "table")));
                let max_records = object
                    .get("max_records")
                    .and_then(|count| self.max_records(count, &at(pointer, "max_records")));
                Some(DeclaredGoalKind::Records {
                    table: table?,
                    max_records: max_records?,
                })
            }
        }
    }

    /// Workflow #455 RR1: a `records` entry's `table`, the name of a table of `goal-tables.json`,
    /// of an entry name's form ([`goal_name`]; its length [`bounded`]).
    fn table_name(&mut self, value: &Value, pointer: &str) -> Option<String> {
        let Some(name) = value.as_str() else {
            self.malformed(pointer);
            return None;
        };
        match bounded(name, MAX_GOAL_NAME_BYTES, goal_name) {
            None => Some(name.to_owned()),
            Some(problem) => {
                self.issue(problem, pointer);
                None
            }
        }
    }

    /// Workflow #455 RR1: a `records` entry's `max_records`, a whole number ([`Check::count`]:
    /// `malformed` otherwise) from 1 to [`MAX_GOAL_RECORDS`] (`goal_out_of_limits` otherwise).
    fn max_records(&mut self, value: &Value, pointer: &str) -> Option<u64> {
        let count = self.count(value, pointer)?;
        if (1..=MAX_GOAL_RECORDS).contains(&count) {
            Some(count)
        } else {
            self.out_of_limits(pointer);
            None
        }
    }

    /// `governs` as `{pool}`: one id.
    fn governs_pool(&mut self, object: &Map<String, Value>, pointer: &str) -> Option<String> {
        let at_governs = at(pointer, "governs");
        let governs = self.object(object.get("governs")?, &at_governs, &["pool"], &[])?;
        self.reference(governs.get("pool")?, &at(&at_governs, "pool"))
    }

    /// `governs` as `{<member>: [ids]}` (`rules`): 1 to [`MAX_GOAL_GOVERNED`] ids, each named
    /// once.
    fn governs_list(
        &mut self,
        object: &Map<String, Value>,
        pointer: &str,
        member: &str,
    ) -> Option<Vec<String>> {
        let at_governs = at(pointer, "governs");
        let governs = self.object(object.get("governs")?, &at_governs, &[member], &[])?;
        let at_list = at(&at_governs, member);
        let items = self.list(governs.get(member)?, &at_list, (1, MAX_GOAL_GOVERNED))?;
        let mut seen = BTreeSet::new();
        let mut ids = Vec::new();
        let mut complete = true;
        for (index, item) in items.iter().enumerate() {
            let at_item = format!("{at_list}/{index}");
            match self.reference(item, &at_item) {
                Some(id) if seen.insert(id.clone()) => ids.push(id),
                Some(_) => {
                    self.malformed(at_item);
                    complete = false;
                }
                None => complete = false,
            }
        }
        complete.then_some(ids)
    }

    /// A `rate`: `{floor_milli_per_day, ceiling_milli_per_day}`, the ceiling not below the floor.
    fn rate(&mut self, value: &Value, pointer: &str) -> Option<GoalRate> {
        let rate = self.object(
            value,
            pointer,
            &["floor_milli_per_day", "ceiling_milli_per_day"],
            &[],
        )?;
        let floor = rate
            .get("floor_milli_per_day")
            .and_then(|floor| self.integer(floor, &at(pointer, "floor_milli_per_day")));
        let ceiling = rate
            .get("ceiling_milli_per_day")
            .and_then(|ceiling| self.integer(ceiling, &at(pointer, "ceiling_milli_per_day")));
        let (floor, ceiling) = (floor?, ceiling?);
        if ceiling < floor {
            self.issue(
                StandardPackProblem::GoalRateInvalid,
                at(pointer, "ceiling_milli_per_day"),
            );
            return None;
        }
        Some(GoalRate {
            floor_milli_per_day: floor,
            ceiling_milli_per_day: ceiling,
        })
    }

    /// A `tier` entry's `options`: 2 to 32 tiers `{value, title, scale_milli}`, each value written
    /// once, each scale from 1 to [`MAX_GOAL_SCALE_MILLI`].
    fn tier_options(&mut self, value: &Value, pointer: &str) -> Option<Vec<GoalTierOption>> {
        let items = self.list(
            value,
            pointer,
            (MIN_GOAL_CHOICE_OPTIONS, MAX_GOAL_CHOICE_OPTIONS),
        )?;
        let mut seen = BTreeSet::new();
        let mut options = Vec::new();
        let mut complete = true;
        for (index, item) in items.iter().enumerate() {
            let at_option = format!("{pointer}/{index}");
            let Some(option) =
                self.object(item, &at_option, &["value", "title", "scale_milli"], &[])
            else {
                complete = false;
                continue;
            };
            let value = option.get("value").and_then(|value| {
                self.option_value(value, &at(&at_option, "value"), &mut seen, option_value)
            });
            let title = option.get("title").and_then(|title| {
                self.text(
                    title,
                    &at(&at_option, "title"),
                    MAX_PACK_CATALOG_TITLE_BYTES,
                )
            });
            let scale_milli = option
                .get("scale_milli")
                .and_then(|scale| self.scale(scale, &at(&at_option, "scale_milli")));
            match (value, title, scale_milli) {
                (Some(value), Some(title), Some(scale_milli)) => options.push(GoalTierOption {
                    value,
                    title,
                    scale_milli,
                }),
                _ => complete = false,
            }
        }
        complete.then_some(options)
    }

    /// An option value of the form `form` (its length [`bounded`]) not written before in its
    /// list (`goal_range_invalid`). Workflow #463 V1: a tier's of [`option_value`], a variable's
    /// of the token form.
    pub(crate) fn option_value(
        &mut self,
        value: &Value,
        pointer: &str,
        seen: &mut BTreeSet<String>,
        form: fn(&str) -> bool,
    ) -> Option<String> {
        let Some(word) = value.as_str() else {
            self.malformed(pointer);
            return None;
        };
        if let Some(problem) = bounded(word, MAX_GOAL_VALUE_BYTES, form) {
            self.issue(problem, pointer);
            return None;
        }
        if seen.insert(word.to_owned()) {
            Some(word.to_owned())
        } else {
            self.issue(StandardPackProblem::GoalRangeInvalid, pointer);
            None
        }
    }

    /// A tier's `scale_milli`: a safe integer ([`Check::integer`]: `malformed` otherwise, fix
    /// round 1, as every integer member of the file) from 1 to [`MAX_GOAL_SCALE_MILLI`]
    /// (`goal_range_invalid` otherwise).
    fn scale(&mut self, value: &Value, pointer: &str) -> Option<i64> {
        let scale = self.integer(value, pointer)?;
        if (1..=MAX_GOAL_SCALE_MILLI).contains(&scale) {
            Some(scale)
        } else {
            self.issue(StandardPackProblem::GoalRangeInvalid, pointer);
            None
        }
    }

    /// A `tier` entry's or (Workflow #463 V1) a `choice` variable's `default`: one of `values`,
    /// judged once the options hold.
    pub(crate) fn one_of(
        &mut self,
        object: &Map<String, Value>,
        pointer: &str,
        values: Option<&[String]>,
    ) -> Option<String> {
        let (Some(values), Some(default)) = (values, object.get("default")) else {
            return None;
        };
        match default.as_str() {
            Some(default) if values.iter().any(|value| value == default) => {
                Some(default.to_owned())
            }
            _ => {
                self.issue(
                    StandardPackProblem::GoalDefaultInvalid,
                    at(pointer, "default"),
                );
                None
            }
        }
    }
}

#[cfg(test)]
#[path = "standard_pack_goals_tests.rs"]
mod tests;

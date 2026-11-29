// SPDX-License-Identifier: AGPL-3.0-only

//! The selection-policy document: the declared half of one selection decision.
//!
//! A document names the candidate layout it applies to, declares every candidate field and
//! every instance fact it is allowed to read, then states the hard gates, the weighted
//! scoring terms, how many candidates are required, and how ties are broken. Nothing in the
//! document is optional-by-omission: a term or gate that can meet an unknown input must say
//! what happens then.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{
    MAX_STANDARD_PACK_TABLE_COLUMNS, MAX_STANDARD_PACK_TABLE_ROW_KEY,
    STANDARD_PACK_TABLES_DIRECTORY, ValueTestOp, standard_pack_table_id,
};
use serde::{Deserialize, Serialize};

use crate::codes::SelectionPolicyCode;
use crate::facts::ScalarValue;

/// Schema version accepted by this crate.
pub const SELECTION_POLICY_SCHEMA_VERSION: &str = "actingcommand.selection-policy.v1";

/// Upper bound on one evaluated candidate set.
pub const MAX_CANDIDATES: usize = 4_096;
/// Upper bound on declared candidate fields.
pub const MAX_FIELDS: usize = 128;
/// Upper bound on declared fact references.
pub const MAX_FACTS: usize = 128;
/// Upper bound on hard gates.
pub const MAX_GATES: usize = 128;
/// Upper bound on scoring terms.
pub const MAX_SCORING_TERMS: usize = 512;
/// Upper bound on tie-break keys.
pub const MAX_TIE_BREAK_KEYS: usize = 16;
/// Upper bound on entries in one lookup transform.
pub const MAX_LOOKUP_ENTRIES: usize = 512;
/// Upper bound on nested predicate depth, matching the scheduling predicate limit.
pub const MAX_PREDICATE_DEPTH: usize = 16;
/// Upper bound on predicate nodes in one gate, matching the scheduling predicate limit.
pub const MAX_PREDICATE_NODES: usize = 512;
/// Upper bound on one identifier, fact key, or outcome key.
pub const MAX_ID_BYTES: usize = 128;
/// Upper bound on the members of one enumerated string type. It equals the largest business
/// identity domain a pack may declare, because an identity field's enum must equal its domain.
pub const MAX_ENUM_VALUES: usize = 1_024;
/// Upper bound on the declared value columns of one record list: the fact contract's 64 fields
/// per row, less the key column.
pub const MAX_RECORD_LIST_COLUMNS: usize = 63;
/// Workflow #357 DB-2 (M-357a v1.1 §2.2): the most shared tables one document declares.
pub const MAX_TABLES: usize = 8;
/// Workflow #357 DB-2 (§3.2): the most pins of one `table` read, the row key's other columns.
pub const MAX_TABLE_PINS: usize = 7;
/// The largest `mul` of an `integer_compare` predicate, as a value test's (Workflow #411 B2).
pub const MAX_INTEGER_COMPARE_MUL: u64 = 1_000_000;
/// The largest `add` magnitude of an `integer_compare` predicate, 2^53 - 1, as a value test's
/// (Workflow #411 B2).
pub const MAX_INTEGER_COMPARE_ADD: u64 = (1 << 53) - 1;
/// Workflow #428 S168-5a: the most distinct list maxima one document reads, the same reference
/// counted once however often it occurs.
pub const MAX_LIST_MAXIMA: usize = 32;
/// Workflow #428 S168-5a: the most record lists one list maximum reads.
pub const MAX_LISTS_PER_MAXIMUM: usize = 16;
/// Workflow #428 S168-5a: the largest magnitude of a list maximum's `empty`, 2^53 - 1.
const MAX_LIST_MAXIMUM_EMPTY: u64 = (1 << 53) - 1;

/// Whether `id` can name a hard gate or a scoring term. A selection reason carries the id as
/// its outcome value `rule_id` (Workflow #378 A2-P), whose key type is `token`: lowercase ASCII
/// letters, digits, `_`, `.`, `:` and `-`, never empty, and here at most [`MAX_ID_BYTES`]
/// bytes. Pack admission refuses a document whose gate or term id is not one (coordinator
/// ruling 5 on A2-P).
pub fn is_rule_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_BYTES
        && id.bytes().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(byte, b'_' | b'.' | b':' | b'-')
        })
}

/// Closed set of failure codes reported by this crate. Each variant names one registered code
/// (the crate's [`SelectionPolicyCode`] or the contract's `SharedCode`); its serde spelling is
/// that code's spelling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectionErrorCode {
    ArithmeticOverflow,
    DanglingReference,
    DocumentTooLarge,
    DuplicateId,
    DuplicateKey,
    FloatRejected,
    IntegerOutOfRange,
    InvalidArguments,
    InvalidJson,
    LimitExceeded,
    MissingRequiredField,
    ReadFailed,
    TypeMismatch,
    UnsupportedSchemaVersion,
}

impl SelectionErrorCode {
    /// The registered code this variant names.
    pub const fn code(self) -> Code {
        match self {
            Self::ArithmeticOverflow => SelectionPolicyCode::ArithmeticOverflow.code(),
            Self::DanglingReference => SharedCode::DanglingReference.code(),
            Self::DocumentTooLarge => SharedCode::DocumentTooLarge.code(),
            Self::DuplicateId => SharedCode::DuplicateId.code(),
            Self::DuplicateKey => SharedCode::DuplicateKey.code(),
            Self::FloatRejected => SelectionPolicyCode::FloatRejected.code(),
            Self::IntegerOutOfRange => SelectionPolicyCode::IntegerOutOfRange.code(),
            Self::InvalidArguments => SharedCode::InvalidArguments.code(),
            Self::InvalidJson => SharedCode::InvalidJson.code(),
            Self::LimitExceeded => SharedCode::LimitExceeded.code(),
            Self::MissingRequiredField => SharedCode::MissingRequiredField.code(),
            Self::ReadFailed => SelectionPolicyCode::ReadFailed.code(),
            Self::TypeMismatch => SharedCode::TypeMismatch.code(),
            Self::UnsupportedSchemaVersion => SharedCode::UnsupportedSchemaVersion.code(),
        }
    }

    /// The registered spelling, which is also the serde spelling.
    pub const fn as_str(self) -> &'static str {
        self.code().as_str()
    }
}

/// One typed failure with a human-readable detail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectionError {
    pub code: SelectionErrorCode,
    pub detail: String,
}

impl SelectionError {
    pub fn new(code: SelectionErrorCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }

    pub fn code(&self) -> SelectionErrorCode {
        self.code
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for SelectionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl std::error::Error for SelectionError {}

/// Closed value model shared by candidate fields, facts, and lookup keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ValueType {
    Integer,
    Boolean,
    EnumString {
        allowed: Vec<String>,
    },
    /// A record-list fact, read one row at a time through [`ValueRef::KeyedFact`]. Legal only
    /// in `facts[]`: each row holds the string `key_column` and every declared column with its
    /// scalar type; columns a document does not declare are not read.
    RecordList {
        key_column: String,
        columns: BTreeMap<String, ValueType>,
    },
}

/// The candidate layout and the resource-declared outcome keys this document may emit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppliesTo {
    pub candidate_layout_id: String,
    pub outcome_keys: OutcomeKeys,
}

/// One resource-declared string per decision outcome; Runtime never invents these.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutcomeKeys {
    pub selected: String,
    pub empty: String,
    pub insufficient: String,
    pub ambiguous: String,
    pub unknown: String,
}

impl OutcomeKeys {
    pub(crate) fn each(&self) -> [&str; 5] {
        [
            &self.selected,
            &self.empty,
            &self.insufficient,
            &self.ambiguous,
            &self.unknown,
        ]
    }
}

/// One candidate field the document is allowed to read, with its declared type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldDeclaration {
    pub name: String,
    pub value_type: ValueType,
}

/// One instance fact the document is allowed to read, with its declared type and freshness.
///
/// `max_age_ms` is the document's own freshness bound. A fact published longer ago than this
/// is unknown to this document even when its own TTL has not run out yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactDeclaration {
    pub fact_key: String,
    pub value_type: ValueType,
    pub max_age_ms: u64,
    pub minimum_confidence_milli: u16,
}

/// Where one term or predicate reads its value from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case", deny_unknown_fields)]
pub enum ValueRef {
    Field {
        field: String,
    },
    Fact {
        fact_key: String,
    },
    /// The `value_column` of the row of the record list `fact_key` whose key column equals the
    /// candidate's `key_field`, among the rows `where` selects. With no such row the value is
    /// `absent`, a known value of the column's type.
    KeyedFact {
        fact_key: String,
        key_field: String,
        value_column: String,
        #[serde(rename = "where", default, skip_serializing_if = "Option::is_none")]
        row_filter: Option<RowFilter>,
        absent: ScalarValue,
    },
    /// Workflow #357 DB-2 (M-357a v1.1 §3.2; register §1.65 TB6): the `value_column` of the row
    /// of the shared table `table_id` whose key equals the candidate's `key_field` and whose
    /// other row-key columns hold `pins`. A key no row holds, or a null cell, is unknown
    /// (`lookup_miss`); a key with rows but none of this class reads the declared `absent`, a
    /// known value, on a gate. A structure later members can extend (§9): a member added here
    /// leaves every written document as it is.
    Table {
        table_id: String,
        key_field: String,
        pins: Vec<TablePin>,
        value_column: String,
        /// In a scoring term only: the same row's column to read when `value_column` is null.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fallback_column: Option<String>,
        /// On a gate only: the value read for a key that has rows, none of this class.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        absent: Option<ScalarValue>,
    },
    /// Workflow #428 S168-5a (contracts/selection-policy.md, "Table maximum over a list"): the
    /// largest integer of the shared table `table_id`'s `value_column`, under `pins`, over the
    /// union of the keys the record lists `lists` hold. It is the same for every candidate, so an
    /// evaluation reads each distinct reference once, before any candidate. With every list
    /// usable and no key of the union of the class, it reads the document's `empty`; a key the
    /// table has no row for, or a null cell of the class, is unknown (`lookup_miss`), never 0.
    TableMaxOverList {
        table_id: String,
        value_column: String,
        pins: Vec<TablePin>,
        lists: Vec<ListSource>,
        empty: ScalarValue,
        /// Never valid: a list maximum has no fallback. The member decodes so that validation
        /// refuses it as the contract says (`type_mismatch`), not the decoder.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fallback_column: Option<String>,
        /// Workflow #428 S168-LB1b (contracts/selection-policy.md, "Lower bound of a list
        /// maximum"): a declared `integer` column of the same table, other than `value_column`,
        /// the bound the table's maker gives a key whose value is not known. With it the read is
        /// exact M, at least L, or Unknown only when nothing is known of the class. Left out, it
        /// is not written, so a document without it keeps its canonical bytes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lower_bound_column: Option<String>,
    },
}

/// One record list a list maximum reads (Workflow #428 S168-5a): a list the document declares
/// in `facts[]` and, as a `keyed_fact` read's, an optional `where` that keeps only its rows of
/// one kind. The values of the list's `key_column` are the keys looked up in the table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListSource {
    pub fact_key: String,
    #[serde(rename = "where", default, skip_serializing_if = "Option::is_none")]
    pub row_filter: Option<RowFilter>,
}

/// One pin of a `table` read (M-357a v1.1 §3.2): the row-key column `column` holds the literal
/// `equals` or the scalar fact `equals_fact`, which may name one `otherwise`. The members are
/// separate so the document's refusal can name a pin that holds neither or both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TablePin {
    pub column: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equals: Option<ScalarValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equals_fact: Option<String>,
    /// Used when `equals_fact` is unavailable. One level: it has no `otherwise` of its own, so a
    /// nested one does not decode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub otherwise: Option<TablePinOtherwise>,
}

/// A pin's `otherwise`: a literal or another scalar fact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TablePinOtherwise {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equals: Option<ScalarValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equals_fact: Option<String>,
}

/// One shared table the document reads (M-357a v1.1 §3.1). `path` is exactly
/// `tables/<table_id>.json`, relative to the game root of the package that declares the step;
/// `table_id` equals the file's. `row_key` copies the file's; `columns` holds every column the
/// document reads and every row-key column but the key, each with its type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableDeclaration {
    pub table_id: String,
    pub path: String,
    pub row_key: Vec<String>,
    pub columns: BTreeMap<String, ValueType>,
}

/// Selects the rows of one kind: those whose enumerated `column` equals `equals`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowFilter {
    pub column: String,
    pub equals: String,
}

impl ValueRef {
    pub(crate) fn is_keyed_fact(&self) -> bool {
        matches!(self, Self::KeyedFact { .. })
    }

    pub(crate) fn is_table(&self) -> bool {
        matches!(self, Self::Table { .. })
    }

    /// Whether the reference is a list maximum (Workflow #428 S168-5a).
    pub(crate) fn is_list_max(&self) -> bool {
        matches!(self, Self::TableMaxOverList { .. })
    }

    /// Whether two `table` reads read one row of one table: the same table, key field and pins.
    fn same_table_row(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Table {
                    table_id: left_table,
                    key_field: left_key,
                    pins: left_pins,
                    ..
                },
                Self::Table {
                    table_id: right_table,
                    key_field: right_key,
                    pins: right_pins,
                    ..
                },
            ) => {
                left_table == right_table
                    && left_key == right_key
                    && left_pins.len() == right_pins.len()
                    && left_pins.iter().all(|pin| right_pins.contains(pin))
            }
            _ => false,
        }
    }
}

/// One lookup key paired with the integer milli value it maps to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LookupEntry {
    pub key: LookupKey,
    pub value_milli: i64,
}

/// Closed key model for lookup transforms.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum LookupKey {
    Integer(i64),
    Boolean(bool),
    String(String),
}

/// How one resolved value becomes an integer milli term input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Transform {
    /// Passes an integer value through unchanged.
    Identity,
    /// Maps an integer value to one of two declared milli values.
    Threshold {
        at_least: i64,
        then_milli: i64,
        otherwise_milli: i64,
    },
    /// Maps a value to a declared milli value through an integer table.
    Lookup {
        entries: Vec<LookupEntry>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default_milli: Option<i64>,
    },
}

/// What a scoring term does when its input is unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TermUnknownHandling {
    /// Removes the candidate from ranking and records the unknown reason.
    DropCandidate,
    /// Ends the whole evaluation with an unknown outcome.
    AbortEvaluation,
    /// Uses a value the document states in the open, recorded as a substitution.
    SubstituteMilli { value_milli: i64 },
}

/// What a hard gate does when its predicate cannot be decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GateUnknownHandling {
    /// Removes the candidate from ranking and records the unknown reason.
    DropCandidate,
    /// Ends the whole evaluation with an unknown outcome.
    AbortEvaluation,
    /// Uses a verdict the document states in the open, recorded as a substitution.
    SubstituteVerdict { passes: bool },
}

/// The comparison of an `integer_compare` predicate (Workflow #411 B2): a value test's
/// comparisons, without `parses`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegerCompareOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl IntegerCompareOp {
    /// Whether `left op right` holds, decided as a value test decides it.
    pub fn holds(self, left: i128, right: i128) -> bool {
        let op = match self {
            Self::Eq => ValueTestOp::Eq,
            Self::Ne => ValueTestOp::Ne,
            Self::Lt => ValueTestOp::Lt,
            Self::Le => ValueTestOp::Le,
            Self::Gt => ValueTestOp::Gt,
            Self::Ge => ValueTestOp::Ge,
        };
        op.holds(left, right)
    }
}

/// Three-valued predicate vocabulary over declared fields and facts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Predicate {
    IntegerAtLeast {
        value: ValueRef,
        threshold: i64,
    },
    IntegerAtMost {
        value: ValueRef,
        threshold: i64,
    },
    IntegerEquals {
        value: ValueRef,
        expected: i64,
    },
    BooleanEquals {
        value: ValueRef,
        expected: bool,
    },
    StringIn {
        value: ValueRef,
        allowed: Vec<String>,
    },
    /// Workflow #411 B2: `left op right × mul + add` over two integer values, compared in 128
    /// bits as a value test compares. A side that is unknown leaves the predicate unknown. `mul`
    /// (1 to 1,000,000) defaults to 1 and `add` (within ±(2^53 - 1)) to 0; neither is written
    /// when the document leaves it out.
    IntegerCompare {
        left: ValueRef,
        op: IntegerCompareOp,
        right: ValueRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mul: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        add: Option<i64>,
    },
    All {
        of: Vec<Predicate>,
    },
    Any {
        of: Vec<Predicate>,
    },
    Not {
        of: Box<Predicate>,
    },
}

impl Predicate {
    /// Every value the predicate reads, in document order.
    pub(crate) fn collect_values<'a>(&'a self, values: &mut Vec<&'a ValueRef>) {
        match self {
            Self::IntegerAtLeast { value, .. }
            | Self::IntegerAtMost { value, .. }
            | Self::IntegerEquals { value, .. }
            | Self::BooleanEquals { value, .. }
            | Self::StringIn { value, .. } => values.push(value),
            Self::IntegerCompare { left, right, .. } => {
                values.push(left);
                values.push(right);
            }
            Self::All { of } | Self::Any { of } => {
                for inner in of {
                    inner.collect_values(values);
                }
            }
            Self::Not { of } => of.collect_values(values),
        }
    }

    fn reads_keyed_fact(&self) -> bool {
        let mut values = Vec::new();
        self.collect_values(&mut values);
        values.into_iter().any(ValueRef::is_keyed_fact)
    }

    /// Whether the predicate reads a shared table (Workflow #357 DB-2).
    pub(crate) fn reads_table(&self) -> bool {
        let mut values = Vec::new();
        self.collect_values(&mut values);
        values.into_iter().any(ValueRef::is_table)
    }

    /// Whether the predicate reads a list maximum (Workflow #428 S168-5a).
    pub(crate) fn reads_list_max(&self) -> bool {
        let mut values = Vec::new();
        self.collect_values(&mut values);
        values.into_iter().any(ValueRef::is_list_max)
    }

    /// Whether a list maximum is read anywhere but as a side of an `integer_compare`, the only
    /// place a gate may read one (Workflow #428 S168-5a).
    fn reads_list_max_outside_compare(&self) -> bool {
        match self {
            Self::IntegerAtLeast { value, .. }
            | Self::IntegerAtMost { value, .. }
            | Self::IntegerEquals { value, .. }
            | Self::BooleanEquals { value, .. }
            | Self::StringIn { value, .. } => value.is_list_max(),
            Self::IntegerCompare { .. } => false,
            Self::All { of } | Self::Any { of } => {
                of.iter().any(Self::reads_list_max_outside_compare)
            }
            Self::Not { of } => of.reads_list_max_outside_compare(),
        }
    }
}

/// One hard gate: a candidate whose predicate does not hold is rejected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HardGate {
    pub gate_id: String,
    pub predicate: Predicate,
    pub on_unknown: GateUnknownHandling,
}

/// One weighted scoring term.
///
/// The contribution is `transform_output * weight_milli / 1000`, truncated toward zero.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScoringTerm {
    pub term_id: String,
    pub value: ValueRef,
    pub transform: Transform,
    pub weight_milli: i64,
    pub on_unknown: TermUnknownHandling,
}

/// How many candidates the document requires and what an empty answer means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectionMode {
    /// Requires exactly `required_count` survivors; fewer is an insufficient outcome.
    TopK,
    /// Requires exactly one survivor; `required_count` must be one.
    ExactlyOne,
    /// Takes up to `required_count` survivors and accepts an empty answer.
    NoneAllowed,
}

/// The selection mode paired with its required count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectionRequirement {
    pub mode: SelectionMode,
    pub required_count: u32,
}

/// Sort direction for one tie-break key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortDirection {
    HighestFirst,
    LowestFirst,
}

/// One ordered tie-break key applied after the score.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TieBreakKey {
    Value {
        value: ValueRef,
        direction: SortDirection,
    },
    CandidateId {
        direction: SortDirection,
    },
}

/// One selection-policy document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectionPolicy {
    pub schema_version: String,
    pub policy_id: String,
    pub applies_to: AppliesTo,
    pub fields: Vec<FieldDeclaration>,
    pub facts: Vec<FactDeclaration>,
    /// Workflow #357 DB-2 (register §1.65 TB6): the shared tables the document reads. Empty is
    /// not written, so a document without tables keeps its canonical bytes and `policy_sha256`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<TableDeclaration>,
    pub gates: Vec<HardGate>,
    pub scoring: Vec<ScoringTerm>,
    pub selection: SelectionRequirement,
    pub tie_break: Vec<TieBreakKey>,
}

impl SelectionPolicy {
    /// Checks the document against the schema version, the declared limits, and the rule that
    /// every referenced field and fact is declared with a type the transform can consume.
    pub fn validate(&self) -> Result<(), SelectionError> {
        if self.schema_version != SELECTION_POLICY_SCHEMA_VERSION {
            return Err(SelectionError::new(
                SelectionErrorCode::UnsupportedSchemaVersion,
                format!(
                    "`{}` is not `{SELECTION_POLICY_SCHEMA_VERSION}`",
                    self.schema_version
                ),
            ));
        }
        check_id(&self.policy_id, "policy_id")?;
        check_id(&self.applies_to.candidate_layout_id, "candidate_layout_id")?;
        for key in self.applies_to.outcome_keys.each() {
            check_id(key, "outcome_key")?;
        }
        check_limit(self.fields.len(), MAX_FIELDS, "fields")?;
        check_limit(self.facts.len(), MAX_FACTS, "facts")?;
        check_limit(self.gates.len(), MAX_GATES, "gates")?;
        check_limit(self.scoring.len(), MAX_SCORING_TERMS, "scoring")?;
        check_limit(self.tie_break.len(), MAX_TIE_BREAK_KEYS, "tie_break")?;

        let mut fields = BTreeMap::new();
        for declaration in &self.fields {
            check_id(&declaration.name, "field name")?;
            if let ValueType::RecordList { .. } = declaration.value_type {
                return Err(SelectionError::new(
                    SelectionErrorCode::TypeMismatch,
                    format!("field={} value_type=record_list", declaration.name),
                ));
            }
            check_value_type(&declaration.value_type, &declaration.name)?;
            if fields
                .insert(declaration.name.as_str(), &declaration.value_type)
                .is_some()
            {
                return Err(SelectionError::new(
                    SelectionErrorCode::DuplicateId,
                    format!("field `{}` is declared twice", declaration.name),
                ));
            }
        }
        let mut facts = BTreeMap::new();
        for declaration in &self.facts {
            check_id(&declaration.fact_key, "fact_key")?;
            check_value_type(&declaration.value_type, &declaration.fact_key)?;
            if declaration.max_age_ms == 0 {
                return Err(SelectionError::new(
                    SelectionErrorCode::MissingRequiredField,
                    format!("fact `{}` declares a zero max_age_ms", declaration.fact_key),
                ));
            }
            if declaration.minimum_confidence_milli > 1_000 {
                return Err(SelectionError::new(
                    SelectionErrorCode::IntegerOutOfRange,
                    format!(
                        "fact `{}` declares a confidence above one thousand milli",
                        declaration.fact_key
                    ),
                ));
            }
            if facts
                .insert(declaration.fact_key.as_str(), &declaration.value_type)
                .is_some()
            {
                return Err(SelectionError::new(
                    SelectionErrorCode::DuplicateId,
                    format!("fact `{}` is declared twice", declaration.fact_key),
                ));
            }
        }
        check_limit(self.tables.len(), MAX_TABLES, "tables")?;
        let mut tables = BTreeMap::new();
        for declaration in &self.tables {
            check_table_declaration(declaration)?;
            if tables
                .insert(declaration.table_id.as_str(), declaration)
                .is_some()
            {
                return Err(SelectionError::new(
                    SelectionErrorCode::DuplicateId,
                    format!("table `{}` is declared twice", declaration.table_id),
                ));
            }
        }
        let scope = Scope {
            fields,
            facts,
            tables,
        };

        let mut gate_ids = BTreeSet::new();
        for (gate_index, gate) in self.gates.iter().enumerate() {
            check_id(&gate.gate_id, "gate_id")?;
            if !gate_ids.insert(gate.gate_id.as_str()) {
                return Err(SelectionError::new(
                    SelectionErrorCode::DuplicateId,
                    format!("gate `{}` is declared twice", gate.gate_id),
                ));
            }
            let mut nodes = 0usize;
            check_predicate(&gate.predicate, &scope, 1, &mut nodes, &gate.gate_id)?;
            // A list that cannot be read ends the evaluation; a rule never stands in for it.
            if gate.predicate.reads_keyed_fact()
                && gate.on_unknown != GateUnknownHandling::AbortEvaluation
            {
                return Err(SelectionError::new(
                    SelectionErrorCode::TypeMismatch,
                    format!("gate={} reads=keyed_fact on_unknown", gate.gate_id),
                ));
            }
            // Workflow #357 DB-2 (§3.4): missing table data never stands in for a verdict; a
            // gate has no `fallback_column`, and a pinned read follows a class gate.
            if gate.predicate.reads_table()
                && matches!(
                    gate.on_unknown,
                    GateUnknownHandling::SubstituteVerdict { .. }
                )
            {
                return Err(SelectionError::new(
                    SelectionErrorCode::TypeMismatch,
                    format!("gate={} reads=table on_unknown", gate.gate_id),
                ));
            }
            // Workflow #428 S168-5a: a gate reads a list maximum only as a side of an
            // `integer_compare`, and missing data never stands in for its verdict.
            if gate.predicate.reads_list_max() {
                if matches!(
                    gate.on_unknown,
                    GateUnknownHandling::SubstituteVerdict { .. }
                ) {
                    return Err(SelectionError::new(
                        SelectionErrorCode::TypeMismatch,
                        format!("gate={} reads=table_max_over_list on_unknown", gate.gate_id),
                    ));
                }
                if gate.predicate.reads_list_max_outside_compare() {
                    return Err(SelectionError::new(
                        SelectionErrorCode::TypeMismatch,
                        format!("gate={} table_max_over_list=predicate", gate.gate_id),
                    ));
                }
            }
            let mut values = Vec::new();
            gate.predicate.collect_values(&mut values);
            for value in values {
                if matches!(
                    value,
                    ValueRef::Table {
                        fallback_column: Some(_),
                        ..
                    }
                ) {
                    return Err(SelectionError::new(
                        SelectionErrorCode::TypeMismatch,
                        format!("gate={} table_read=fallback_column", gate.gate_id),
                    ));
                }
                check_class_gate(value, &self.gates[..gate_index], &gate.gate_id)?;
            }
        }

        let mut term_ids = BTreeSet::new();
        for term in &self.scoring {
            check_id(&term.term_id, "term_id")?;
            if !term_ids.insert(term.term_id.as_str()) {
                return Err(SelectionError::new(
                    SelectionErrorCode::DuplicateId,
                    format!("term `{}` is declared twice", term.term_id),
                ));
            }
            let value_type = scope.resolve(&term.value, &term.term_id)?;
            check_transform(&term.transform, value_type, &term.term_id)?;
            if term.value.is_keyed_fact() && term.on_unknown != TermUnknownHandling::AbortEvaluation
            {
                return Err(SelectionError::new(
                    SelectionErrorCode::TypeMismatch,
                    format!("term={} reads=keyed_fact on_unknown", term.term_id),
                ));
            }
            // Workflow #357 DB-2 (§3.4): as for a gate; a term has no `absent`.
            if term.value.is_table() {
                if matches!(term.on_unknown, TermUnknownHandling::SubstituteMilli { .. }) {
                    return Err(SelectionError::new(
                        SelectionErrorCode::TypeMismatch,
                        format!("term={} reads=table on_unknown", term.term_id),
                    ));
                }
                if matches!(
                    term.value,
                    ValueRef::Table {
                        absent: Some(_),
                        ..
                    }
                ) {
                    return Err(SelectionError::new(
                        SelectionErrorCode::TypeMismatch,
                        format!("term={} table_read=absent", term.term_id),
                    ));
                }
                check_class_gate(&term.value, &self.gates, &term.term_id)?;
            }
            // Workflow #428 S168-5a: a term reads a list maximum through `identity` or
            // `threshold`, and missing data never stands in for its value.
            if term.value.is_list_max() {
                if matches!(term.on_unknown, TermUnknownHandling::SubstituteMilli { .. }) {
                    return Err(SelectionError::new(
                        SelectionErrorCode::TypeMismatch,
                        format!("term={} reads=table_max_over_list on_unknown", term.term_id),
                    ));
                }
                if matches!(term.transform, Transform::Lookup { .. }) {
                    return Err(SelectionError::new(
                        SelectionErrorCode::TypeMismatch,
                        format!("term={} table_max_over_list=transform", term.term_id),
                    ));
                }
            }
        }

        // Workflow #428 S168-5a: each distinct list maximum is read once and adds one reason.
        let list_maxima = self.list_maxima().len();
        if list_maxima > MAX_LIST_MAXIMA {
            return Err(SelectionError::new(
                SelectionErrorCode::LimitExceeded,
                format!(
                    "table_max_over_list holds {list_maxima} distinct references above the \
                     {MAX_LIST_MAXIMA} limit"
                ),
            ));
        }

        for key in &self.tie_break {
            if let TieBreakKey::Value { value, .. } = key {
                // Workflow #428 S168-5a: a list maximum is the same for every candidate, so it
                // orders nothing.
                if value.is_list_max() {
                    return Err(SelectionError::new(
                        SelectionErrorCode::TypeMismatch,
                        "tie_break table_max_over_list".to_owned(),
                    ));
                }
                // Workflow #357 DB-2 (§3.4): a tie-break may read a table only where a gate or a
                // term reads the same row, so every ranked candidate has that row.
                if value.is_table() {
                    self.check_table_tie_break(value)?;
                }
                // An enumerated string has no declared order, only a declared member list, so
                // ordering one would fall back to its bytes. Score it through a lookup instead.
                if let ValueType::EnumString { .. } = scope.resolve(value, "tie_break")? {
                    return Err(SelectionError::new(
                        SelectionErrorCode::TypeMismatch,
                        "a tie-break key cannot order an enum_string value".to_owned(),
                    ));
                }
            }
        }

        match self.selection.mode {
            SelectionMode::TopK => {
                if self.selection.required_count == 0 {
                    return Err(SelectionError::new(
                        SelectionErrorCode::MissingRequiredField,
                        "top_k requires a required_count of at least one".to_owned(),
                    ));
                }
            }
            SelectionMode::ExactlyOne => {
                if self.selection.required_count != 1 {
                    return Err(SelectionError::new(
                        SelectionErrorCode::TypeMismatch,
                        "exactly_one requires a required_count of one".to_owned(),
                    ));
                }
            }
            SelectionMode::NoneAllowed => {}
        }
        if self.selection.required_count as usize > MAX_CANDIDATES {
            return Err(SelectionError::new(
                SelectionErrorCode::LimitExceeded,
                format!("required_count exceeds the {MAX_CANDIDATES} candidate limit"),
            ));
        }
        Ok(())
    }

    /// The fact keys this document declares as record lists, which only `keyed_fact` reads.
    pub fn record_list_keys(&self) -> BTreeSet<&str> {
        self.facts
            .iter()
            .filter(|declaration| matches!(declaration.value_type, ValueType::RecordList { .. }))
            .map(|declaration| declaration.fact_key.as_str())
            .collect()
    }

    /// Whether this document declares a record list. Only an in-task consumer reads one; the
    /// scheduling consumer refuses such a document.
    pub fn uses_record_lists(&self) -> bool {
        !self.record_list_keys().is_empty()
    }

    /// Whether this document declares a shared table (Workflow #357 DB-2). Only an in-task
    /// consumer reads one; the scheduling consumer refuses such a document (register §1.65 TB10).
    pub fn uses_tables(&self) -> bool {
        !self.tables.is_empty()
    }

    /// Whether this document reads a list maximum (Workflow #428 S168-5a). Only an in-task
    /// consumer reads one; the scheduling consumer refuses such a document.
    pub fn uses_list_maxima(&self) -> bool {
        self.value_refs().into_iter().any(ValueRef::is_list_max)
    }

    /// The distinct list maxima the gates and the terms read, each once, in the order of their
    /// first read: the gates in order, each predicate depth first and its left side before its
    /// right, then the terms in order (Workflow #428 S168-5a, "One read"). Each comes with the
    /// gate or term that reads it first. Two references are one when they are equal, which is
    /// when their canonical forms are.
    pub(crate) fn list_maxima(&self) -> Vec<(&ValueRef, &str)> {
        let mut reads: Vec<(&ValueRef, &str)> = Vec::new();
        for gate in &self.gates {
            let mut values = Vec::new();
            gate.predicate.collect_values(&mut values);
            reads.extend(
                values
                    .into_iter()
                    .map(|value| (value, gate.gate_id.as_str())),
            );
        }
        reads.extend(
            self.scoring
                .iter()
                .map(|term| (&term.value, term.term_id.as_str())),
        );
        let mut maxima: Vec<(&ValueRef, &str)> = Vec::new();
        for (value, rule_id) in reads {
            if value.is_list_max() && !maxima.iter().any(|(seen, _)| *seen == value) {
                maxima.push((value, rule_id));
            }
        }
        maxima
    }

    /// The candidate fields the document's `table` reads key their rows by (K3: each must be the
    /// layout's identity field).
    pub fn table_key_fields(&self) -> BTreeSet<&str> {
        self.value_refs()
            .into_iter()
            .filter_map(|value| match value {
                ValueRef::Table { key_field, .. } => Some(key_field.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Workflow #506 S2, fix round 1 (the coordinator's ruling 3; `contracts/linear-steps.md`,
    /// "What a round reads"): the id of the first rule, the gates in order and then the terms, that
    /// reads a fact `reads` names (a `{"source": "fact"}` read of its key) and stands in for it
    /// with a pass when it is unknown: a gate whose `on_unknown` is `substitute_verdict` with
    /// `passes` true, or a term whose `on_unknown` is `substitute_milli`. `None` where no rule
    /// does. A loop's select step reads the keys its round reads under no such rule.
    pub fn unknown_fact_passed_by(&self, reads: impl Fn(&str) -> bool) -> Option<&str> {
        let reads_fact = |value: &ValueRef| match value {
            ValueRef::Fact { fact_key } => reads(fact_key.as_str()),
            _ => false,
        };
        self.gates
            .iter()
            .find(|gate| {
                let mut values = Vec::new();
                gate.predicate.collect_values(&mut values);
                gate.on_unknown == GateUnknownHandling::SubstituteVerdict { passes: true }
                    && values.into_iter().any(&reads_fact)
            })
            .map(|gate| gate.gate_id.as_str())
            .or_else(|| {
                self.scoring
                    .iter()
                    .find(|term| {
                        matches!(term.on_unknown, TermUnknownHandling::SubstituteMilli { .. })
                            && reads_fact(&term.value)
                    })
                    .map(|term| term.term_id.as_str())
            })
    }

    /// Whether some gate or term reads `table` under `abort_evaluation` (the resource tools'
    /// coverage check: then one missing identity is an error, not a warning, §3.4).
    pub fn table_read_aborts(&self, table_id: &str) -> bool {
        let reads = |value: &ValueRef| matches!(value, ValueRef::Table { table_id: read, .. } if read == table_id);
        self.gates.iter().any(|gate| {
            let mut values = Vec::new();
            gate.predicate.collect_values(&mut values);
            gate.on_unknown == GateUnknownHandling::AbortEvaluation
                && values.into_iter().any(&reads)
        }) || self.scoring.iter().any(|term| {
            term.on_unknown == TermUnknownHandling::AbortEvaluation && reads(&term.value)
        })
    }

    fn check_table_tie_break(&self, value: &ValueRef) -> Result<(), SelectionError> {
        if matches!(
            value,
            ValueRef::Table {
                absent: Some(_),
                ..
            } | ValueRef::Table {
                fallback_column: Some(_),
                ..
            }
        ) {
            return Err(SelectionError::new(
                SelectionErrorCode::TypeMismatch,
                "tie_break table_read=absent_or_fallback".to_owned(),
            ));
        }
        check_class_gate(value, &self.gates, "tie_break")?;
        let read_by_gate = self.gates.iter().any(|gate| {
            let mut values = Vec::new();
            gate.predicate.collect_values(&mut values);
            values.into_iter().any(|read| read.same_table_row(value))
        });
        if read_by_gate
            || self
                .scoring
                .iter()
                .any(|term| term.value.same_table_row(value))
        {
            Ok(())
        } else {
            Err(SelectionError::new(
                SelectionErrorCode::TypeMismatch,
                "tie_break table_read=row_unread".to_owned(),
            ))
        }
    }

    /// Every value the gates, the terms and the tie-break keys read, in document order.
    pub(crate) fn value_refs(&self) -> Vec<&ValueRef> {
        let mut values = Vec::new();
        for gate in &self.gates {
            gate.predicate.collect_values(&mut values);
        }
        values.extend(self.scoring.iter().map(|term| &term.value));
        values.extend(self.tie_break.iter().filter_map(|key| match key {
            TieBreakKey::Value { value, .. } => Some(value),
            TieBreakKey::CandidateId { .. } => None,
        }));
        values
    }
}

pub(crate) struct Scope<'a> {
    pub(crate) fields: BTreeMap<&'a str, &'a ValueType>,
    pub(crate) facts: BTreeMap<&'a str, &'a ValueType>,
    pub(crate) tables: BTreeMap<&'a str, &'a TableDeclaration>,
}

impl<'a> Scope<'a> {
    /// The declared type of the value `reference` reads. A record list is read only through
    /// `keyed_fact`, whose value has the type of its `value_column`.
    pub(crate) fn resolve(
        &self,
        reference: &ValueRef,
        owner: &str,
    ) -> Result<&'a ValueType, SelectionError> {
        match reference {
            ValueRef::Field { field } => self.field(field, owner),
            ValueRef::Fact { fact_key } => match self.fact(fact_key, owner)? {
                ValueType::RecordList { .. } => Err(SelectionError::new(
                    SelectionErrorCode::TypeMismatch,
                    format!("owner={owner} fact={fact_key} value_type=record_list"),
                )),
                value_type => Ok(value_type),
            },
            ValueRef::KeyedFact {
                fact_key,
                key_field,
                value_column,
                row_filter,
                absent,
            } => {
                let mismatch = |member: &str| {
                    SelectionError::new(
                        SelectionErrorCode::TypeMismatch,
                        format!("owner={owner} fact={fact_key} keyed_fact={member}"),
                    )
                };
                let dangling = |member: &str| {
                    SelectionError::new(
                        SelectionErrorCode::DanglingReference,
                        format!("owner={owner} fact={fact_key} keyed_fact={member}"),
                    )
                };
                let ValueType::RecordList { columns, .. } = self.fact(fact_key, owner)? else {
                    return Err(mismatch("fact_key"));
                };
                if !matches!(self.field(key_field, owner)?, ValueType::EnumString { .. }) {
                    return Err(mismatch("key_field"));
                }
                let column = columns
                    .get(value_column)
                    .ok_or_else(|| dangling("value_column"))?;
                if let Some(filter) = row_filter {
                    match columns.get(&filter.column) {
                        None => return Err(dangling("where")),
                        Some(ValueType::EnumString { allowed })
                            if allowed.iter().any(|member| member == &filter.equals) => {}
                        Some(_) => return Err(mismatch("where")),
                    }
                }
                if !absent.matches(column) {
                    return Err(mismatch("absent"));
                }
                Ok(column)
            }
            ValueRef::Table {
                table_id,
                key_field,
                pins,
                value_column,
                fallback_column,
                absent,
            } => {
                let mismatch = |member: &str| {
                    SelectionError::new(
                        SelectionErrorCode::TypeMismatch,
                        format!("owner={owner} table={table_id} table_read={member}"),
                    )
                };
                let dangling = |member: &str| {
                    SelectionError::new(
                        SelectionErrorCode::DanglingReference,
                        format!("owner={owner} table={table_id} table_read={member}"),
                    )
                };
                let table = self
                    .tables
                    .get(table_id.as_str())
                    .copied()
                    .ok_or_else(|| dangling("table_id"))?;
                if !matches!(self.field(key_field, owner)?, ValueType::EnumString { .. }) {
                    return Err(mismatch("key_field"));
                }
                self.check_pins(table, pins, owner)?;
                let column = table
                    .columns
                    .get(value_column)
                    .ok_or_else(|| dangling("value_column"))?;
                if let Some(fallback) = fallback_column {
                    let other = table
                        .columns
                        .get(fallback)
                        .ok_or_else(|| dangling("fallback_column"))?;
                    if fallback == value_column || !same_scalar_kind(other, column) {
                        return Err(mismatch("fallback_column"));
                    }
                }
                if let Some(absent) = absent
                    && !absent.matches(column)
                {
                    return Err(mismatch("absent"));
                }
                Ok(column)
            }
            ValueRef::TableMaxOverList {
                table_id,
                value_column,
                pins,
                lists,
                empty,
                fallback_column,
                lower_bound_column,
            } => {
                let mismatch = |member: &str| {
                    SelectionError::new(
                        SelectionErrorCode::TypeMismatch,
                        format!("owner={owner} table={table_id} table_max_over_list={member}"),
                    )
                };
                let dangling = |member: &str| {
                    SelectionError::new(
                        SelectionErrorCode::DanglingReference,
                        format!("owner={owner} table={table_id} table_max_over_list={member}"),
                    )
                };
                let table = self
                    .tables
                    .get(table_id.as_str())
                    .copied()
                    .ok_or_else(|| dangling("table_id"))?;
                if fallback_column.is_some() {
                    return Err(mismatch("fallback_column"));
                }
                let column = table
                    .columns
                    .get(value_column)
                    .ok_or_else(|| dangling("value_column"))?;
                if !matches!(column, ValueType::Integer) {
                    return Err(mismatch("value_column"));
                }
                // Workflow #428 S168-LB1b: the bound is another declared integer column of the
                // same table.
                if let Some(bound_column) = lower_bound_column {
                    let bound = table
                        .columns
                        .get(bound_column)
                        .ok_or_else(|| dangling("lower_bound_column"))?;
                    if bound_column == value_column || !matches!(bound, ValueType::Integer) {
                        return Err(mismatch("lower_bound_column"));
                    }
                }
                self.check_pins(table, pins, owner)?;
                self.check_lists(lists, owner)?;
                match empty {
                    ScalarValue::Integer(value)
                        if value.unsigned_abs() <= MAX_LIST_MAXIMUM_EMPTY => {}
                    ScalarValue::Integer(_) => {
                        return Err(SelectionError::new(
                            SelectionErrorCode::IntegerOutOfRange,
                            format!("owner={owner} table={table_id} table_max_over_list=empty"),
                        ));
                    }
                    _ => return Err(mismatch("empty")),
                }
                Ok(column)
            }
        }
    }

    /// A list maximum's `lists` (Workflow #428 S168-5a): 1 to 16 entries with distinct fact
    /// keys, each a record list the document declares, each `where` over an enumerated column
    /// of that list and one of its members, as a `keyed_fact` read's.
    fn check_lists(&self, lists: &[ListSource], owner: &str) -> Result<(), SelectionError> {
        if lists.is_empty() {
            return Err(SelectionError::new(
                SelectionErrorCode::MissingRequiredField,
                format!("owner={owner} table_max_over_list=lists"),
            ));
        }
        check_limit(lists.len(), MAX_LISTS_PER_MAXIMUM, owner)?;
        let mut seen = BTreeSet::new();
        for list in lists {
            let fact_key = &list.fact_key;
            let refuse = |code: SelectionErrorCode, member: &str| {
                SelectionError::new(
                    code,
                    format!("owner={owner} fact={fact_key} table_max_over_list={member}"),
                )
            };
            if !seen.insert(fact_key.as_str()) {
                return Err(refuse(SelectionErrorCode::DuplicateId, "lists"));
            }
            let ValueType::RecordList { columns, .. } = self.fact(fact_key, owner)? else {
                return Err(refuse(SelectionErrorCode::TypeMismatch, "fact_key"));
            };
            if let Some(filter) = &list.row_filter {
                match columns.get(&filter.column) {
                    None => return Err(refuse(SelectionErrorCode::DanglingReference, "where")),
                    Some(ValueType::EnumString { allowed })
                        if allowed.iter().any(|member| member == &filter.equals) => {}
                    Some(_) => return Err(refuse(SelectionErrorCode::TypeMismatch, "where")),
                }
            }
        }
        Ok(())
    }

    /// A read's pins (§3.2): at most 7, each a literal of its column's type or a scalar fact of
    /// that type with its `allowed` inside the column's, and together exactly the row key's
    /// columns but the key, so a key names at most one row.
    fn check_pins(
        &self,
        table: &TableDeclaration,
        pins: &[TablePin],
        owner: &str,
    ) -> Result<(), SelectionError> {
        check_limit(pins.len(), MAX_TABLE_PINS, owner)?;
        let refuse = |code: SelectionErrorCode, member: &str| {
            SelectionError::new(
                code,
                format!("owner={owner} table={} table_read={member}", table.table_id),
            )
        };
        let wanted: BTreeSet<&str> = table.row_key.iter().skip(1).map(String::as_str).collect();
        let mut seen = BTreeSet::new();
        for pin in pins {
            if !wanted.contains(pin.column.as_str()) {
                return Err(refuse(SelectionErrorCode::TypeMismatch, "pin_column"));
            }
            if !seen.insert(pin.column.as_str()) {
                return Err(refuse(SelectionErrorCode::DuplicateId, "pin_column"));
            }
            let column = table
                .columns
                .get(&pin.column)
                .ok_or_else(|| refuse(SelectionErrorCode::DanglingReference, "pin_column"))?;
            match (&pin.equals, &pin.equals_fact, &pin.otherwise) {
                (Some(literal), None, None) => {
                    if !literal.matches(column) {
                        return Err(refuse(SelectionErrorCode::TypeMismatch, "pin_equals"));
                    }
                }
                (None, Some(fact_key), otherwise) => {
                    self.check_pin_fact(fact_key, column, owner)?;
                    match otherwise {
                        None => {}
                        Some(TablePinOtherwise {
                            equals: Some(literal),
                            equals_fact: None,
                        }) => {
                            if !literal.matches(column) {
                                return Err(refuse(SelectionErrorCode::TypeMismatch, "otherwise"));
                            }
                        }
                        Some(TablePinOtherwise {
                            equals: None,
                            equals_fact: Some(fact_key),
                        }) => self.check_pin_fact(fact_key, column, owner)?,
                        Some(_) => {
                            return Err(refuse(SelectionErrorCode::InvalidArguments, "otherwise"));
                        }
                    }
                }
                _ => return Err(refuse(SelectionErrorCode::InvalidArguments, "pin")),
            }
        }
        if seen.len() != wanted.len() {
            return Err(refuse(SelectionErrorCode::TypeMismatch, "pins_incomplete"));
        }
        Ok(())
    }

    fn check_pin_fact(
        &self,
        fact_key: &str,
        column: &ValueType,
        owner: &str,
    ) -> Result<(), SelectionError> {
        let holds = match (self.fact(fact_key, owner)?, column) {
            (ValueType::Integer, ValueType::Integer) | (ValueType::Boolean, ValueType::Boolean) => {
                true
            }
            (ValueType::EnumString { allowed: fact }, ValueType::EnumString { allowed }) => {
                fact.iter().all(|member| allowed.contains(member))
            }
            _ => false,
        };
        if holds {
            Ok(())
        } else {
            Err(SelectionError::new(
                SelectionErrorCode::TypeMismatch,
                format!("owner={owner} fact={fact_key} table_read=pin_fact"),
            ))
        }
    }

    fn field(&self, field: &str, owner: &str) -> Result<&'a ValueType, SelectionError> {
        self.fields.get(field).copied().ok_or_else(|| {
            SelectionError::new(
                SelectionErrorCode::DanglingReference,
                format!("`{owner}` reads undeclared field `{field}`"),
            )
        })
    }

    fn fact(&self, fact_key: &str, owner: &str) -> Result<&'a ValueType, SelectionError> {
        self.facts.get(fact_key).copied().ok_or_else(|| {
            SelectionError::new(
                SelectionErrorCode::DanglingReference,
                format!("`{owner}` reads undeclared fact `{fact_key}`"),
            )
        })
    }
}

fn check_id(value: &str, label: &str) -> Result<(), SelectionError> {
    if value.is_empty() {
        return Err(SelectionError::new(
            SelectionErrorCode::MissingRequiredField,
            format!("{label} is empty"),
        ));
    }
    if value.len() > MAX_ID_BYTES {
        return Err(SelectionError::new(
            SelectionErrorCode::LimitExceeded,
            format!("{label} exceeds {MAX_ID_BYTES} bytes"),
        ));
    }
    Ok(())
}

/// Whether two value types are the same scalar kind: enumerated types need not list one set.
fn same_scalar_kind(left: &ValueType, right: &ValueType) -> bool {
    matches!(
        (left, right),
        (ValueType::Integer, ValueType::Integer)
            | (ValueType::Boolean, ValueType::Boolean)
            | (ValueType::EnumString { .. }, ValueType::EnumString { .. })
    )
}

/// A `tables[]` entry on its own (§3.1): the table id's grammar, the exact path, the row key and
/// the columns. What the file holds is K2's, at the run's preparation.
fn check_table_declaration(declaration: &TableDeclaration) -> Result<(), SelectionError> {
    let table_id = &declaration.table_id;
    let refuse = |code: SelectionErrorCode, member: &str| {
        SelectionError::new(code, format!("table={table_id} declaration={member}"))
    };
    if !standard_pack_table_id(table_id) {
        return Err(refuse(SelectionErrorCode::InvalidArguments, "table_id"));
    }
    if declaration.path != format!("{STANDARD_PACK_TABLES_DIRECTORY}/{table_id}.json") {
        return Err(refuse(SelectionErrorCode::InvalidArguments, "path"));
    }
    if declaration.row_key.is_empty() {
        return Err(refuse(SelectionErrorCode::InvalidArguments, "row_key"));
    }
    check_limit(
        declaration.row_key.len(),
        MAX_STANDARD_PACK_TABLE_ROW_KEY,
        "row_key",
    )?;
    check_limit(
        declaration.columns.len(),
        MAX_STANDARD_PACK_TABLE_COLUMNS,
        "columns",
    )?;
    let mut row_key = BTreeSet::new();
    for column in &declaration.row_key {
        if !standard_pack_table_id(column) {
            return Err(refuse(SelectionErrorCode::InvalidArguments, "row_key"));
        }
        if !row_key.insert(column.as_str()) {
            return Err(refuse(SelectionErrorCode::DuplicateId, "row_key"));
        }
    }
    for (column, value_type) in &declaration.columns {
        if !standard_pack_table_id(column) {
            return Err(refuse(SelectionErrorCode::InvalidArguments, "column"));
        }
        // The key is the candidate's identity; no read takes it as a value.
        if declaration.row_key.first() == Some(column) {
            return Err(refuse(SelectionErrorCode::DuplicateId, "key_column"));
        }
        if let ValueType::RecordList { .. } = value_type {
            return Err(refuse(SelectionErrorCode::TypeMismatch, "column"));
        }
        check_value_type(value_type, table_id)?;
    }
    if declaration
        .row_key
        .iter()
        .skip(1)
        .any(|column| !declaration.columns.contains_key(column))
    {
        return Err(refuse(SelectionErrorCode::DanglingReference, "row_key"));
    }
    Ok(())
}

/// The class gate (§3.4): a pinned `table` read is itself a gate's read that declares `absent`,
/// or follows a gate of `earlier` that reads the same row with one. The evaluator ends a
/// candidate at its first failed gate, so a candidate not of this class never reaches the read.
fn check_class_gate(
    value: &ValueRef,
    earlier: &[HardGate],
    owner: &str,
) -> Result<(), SelectionError> {
    let ValueRef::Table { pins, absent, .. } = value else {
        return Ok(());
    };
    if pins.is_empty() || absent.is_some() {
        return Ok(());
    }
    let guarded = earlier.iter().any(|gate| {
        let mut values = Vec::new();
        gate.predicate.collect_values(&mut values);
        values.into_iter().any(|read| {
            read.same_table_row(value)
                && matches!(
                    read,
                    ValueRef::Table {
                        absent: Some(_),
                        ..
                    }
                )
        })
    });
    if guarded {
        Ok(())
    } else {
        Err(SelectionError::new(
            SelectionErrorCode::TypeMismatch,
            format!("owner={owner} table_read=class_gate"),
        ))
    }
}

fn check_limit(actual: usize, limit: usize, label: &str) -> Result<(), SelectionError> {
    if actual > limit {
        return Err(SelectionError::new(
            SelectionErrorCode::LimitExceeded,
            format!("{label} holds {actual} entries above the {limit} limit"),
        ));
    }
    Ok(())
}

fn check_value_type(value_type: &ValueType, owner: &str) -> Result<(), SelectionError> {
    match value_type {
        ValueType::Integer | ValueType::Boolean => {}
        ValueType::EnumString { allowed } => {
            check_limit(allowed.len(), MAX_ENUM_VALUES, owner)?;
            if allowed.is_empty() {
                return Err(SelectionError::new(
                    SelectionErrorCode::MissingRequiredField,
                    format!("`{owner}` declares an empty enum_string"),
                ));
            }
            let mut seen = BTreeSet::new();
            for member in allowed {
                check_id(member, "enum_string member")?;
                if !seen.insert(member.as_str()) {
                    return Err(SelectionError::new(
                        SelectionErrorCode::DuplicateId,
                        format!("`{owner}` repeats enum_string member `{member}`"),
                    ));
                }
            }
        }
        ValueType::RecordList {
            key_column,
            columns,
        } => {
            check_id(key_column, "key_column")?;
            check_limit(columns.len(), MAX_RECORD_LIST_COLUMNS, owner)?;
            for (column, column_type) in columns {
                check_id(column, "column name")?;
                if column == key_column {
                    return Err(SelectionError::new(
                        SelectionErrorCode::DuplicateId,
                        format!("fact={owner} column={column} key_column"),
                    ));
                }
                if let ValueType::RecordList { .. } = column_type {
                    return Err(SelectionError::new(
                        SelectionErrorCode::TypeMismatch,
                        format!("fact={owner} column={column} value_type=record_list"),
                    ));
                }
                check_value_type(column_type, owner)?;
            }
        }
    }
    Ok(())
}

fn check_predicate(
    predicate: &Predicate,
    scope: &Scope<'_>,
    depth: usize,
    nodes: &mut usize,
    owner: &str,
) -> Result<(), SelectionError> {
    *nodes += 1;
    if depth > MAX_PREDICATE_DEPTH {
        return Err(SelectionError::new(
            SelectionErrorCode::LimitExceeded,
            format!("gate `{owner}` nests deeper than {MAX_PREDICATE_DEPTH}"),
        ));
    }
    if *nodes > MAX_PREDICATE_NODES {
        return Err(SelectionError::new(
            SelectionErrorCode::LimitExceeded,
            format!("gate `{owner}` holds more than {MAX_PREDICATE_NODES} nodes"),
        ));
    }
    let expect = |value: &ValueRef, wanted: &str| -> Result<(), SelectionError> {
        let value_type = scope.resolve(value, owner)?;
        let matches = matches!(
            (wanted, value_type),
            ("integer", ValueType::Integer)
                | ("boolean", ValueType::Boolean)
                | ("string", ValueType::EnumString { .. })
        );
        if matches {
            Ok(())
        } else {
            Err(SelectionError::new(
                SelectionErrorCode::TypeMismatch,
                format!("gate `{owner}` compares a non-{wanted} value"),
            ))
        }
    };
    match predicate {
        Predicate::IntegerAtLeast { value, .. }
        | Predicate::IntegerAtMost { value, .. }
        | Predicate::IntegerEquals { value, .. } => expect(value, "integer")?,
        Predicate::BooleanEquals { value, .. } => expect(value, "boolean")?,
        Predicate::IntegerCompare {
            left,
            right,
            mul,
            add,
            ..
        } => {
            expect(left, "integer")?;
            expect(right, "integer")?;
            if mul.is_some_and(|mul| !(1..=MAX_INTEGER_COMPARE_MUL).contains(&mul)) {
                return Err(SelectionError::new(
                    SelectionErrorCode::IntegerOutOfRange,
                    format!("gate={owner} integer_compare=mul"),
                ));
            }
            if add.is_some_and(|add| add.unsigned_abs() > MAX_INTEGER_COMPARE_ADD) {
                return Err(SelectionError::new(
                    SelectionErrorCode::IntegerOutOfRange,
                    format!("gate={owner} integer_compare=add"),
                ));
            }
        }
        Predicate::StringIn { value, allowed } => {
            expect(value, "string")?;
            check_limit(allowed.len(), MAX_ENUM_VALUES, owner)?;
            if let ValueType::EnumString { allowed: declared } = scope.resolve(value, owner)? {
                for member in allowed {
                    if !declared.iter().any(|value| value == member) {
                        return Err(SelectionError::new(
                            SelectionErrorCode::TypeMismatch,
                            format!("gate `{owner}` lists `{member}` outside the value type"),
                        ));
                    }
                }
            }
        }
        Predicate::All { of } | Predicate::Any { of } => {
            if of.is_empty() {
                return Err(SelectionError::new(
                    SelectionErrorCode::MissingRequiredField,
                    format!("gate `{owner}` holds an empty predicate list"),
                ));
            }
            for inner in of {
                check_predicate(inner, scope, depth + 1, nodes, owner)?;
            }
        }
        Predicate::Not { of } => check_predicate(of, scope, depth + 1, nodes, owner)?,
    }
    Ok(())
}

fn check_transform(
    transform: &Transform,
    value_type: &ValueType,
    owner: &str,
) -> Result<(), SelectionError> {
    match transform {
        Transform::Identity | Transform::Threshold { .. } => {
            if !matches!(value_type, ValueType::Integer) {
                return Err(SelectionError::new(
                    SelectionErrorCode::TypeMismatch,
                    format!("term `{owner}` needs a lookup for a non-integer value"),
                ));
            }
        }
        Transform::Lookup { entries, .. } => {
            check_limit(entries.len(), MAX_LOOKUP_ENTRIES, owner)?;
            if entries.is_empty() {
                return Err(SelectionError::new(
                    SelectionErrorCode::MissingRequiredField,
                    format!("term `{owner}` declares an empty lookup"),
                ));
            }
            let mut seen = BTreeSet::new();
            for entry in entries {
                if !seen.insert(&entry.key) {
                    return Err(SelectionError::new(
                        SelectionErrorCode::DuplicateId,
                        format!("term `{owner}` repeats a lookup key"),
                    ));
                }
                let matches = match (&entry.key, value_type) {
                    (LookupKey::Integer(_), ValueType::Integer) => true,
                    (LookupKey::Boolean(_), ValueType::Boolean) => true,
                    (LookupKey::String(member), ValueType::EnumString { allowed }) => {
                        allowed.iter().any(|value| value == member)
                    }
                    _ => false,
                };
                if !matches {
                    return Err(SelectionError::new(
                        SelectionErrorCode::TypeMismatch,
                        format!("term `{owner}` declares a lookup key outside the value type"),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// A neutral in-task document that reads one record list through `keyed_fact`: a gate that
/// the member is listed (`rank` at least one, `absent` zero) and a term that scores its rank.
#[cfg(test)]
pub(crate) fn keyed_policy() -> SelectionPolicy {
    let list = serde_json::json!({
        "source": "keyed_fact", "fact_key": "session.example.list.targets",
        "key_field": "member", "value_column": "rank",
        "absent": {"type": "integer", "value": 0}
    });
    serde_json::from_value(serde_json::json!({
        "schema_version": SELECTION_POLICY_SCHEMA_VERSION,
        "policy_id": "policy-list",
        "applies_to": {
            "candidate_layout_id": "layout-list",
            "outcome_keys": {
                "selected": "list-selected", "empty": "list-empty",
                "insufficient": "list-insufficient", "ambiguous": "list-ambiguous",
                "unknown": "list-unknown"
            }
        },
        "fields": [{
            "name": "member",
            "value_type": {"type": "enum_string", "allowed": ["member-a", "member-b", "member-c"]}
        }],
        "facts": [{
            "fact_key": "session.example.list.targets",
            "value_type": {
                "type": "record_list", "key_column": "id",
                "columns": {"rank": {"type": "integer"}}
            },
            "max_age_ms": 3_600_000,
            "minimum_confidence_milli": 1_000
        }],
        "gates": [{
            "gate_id": "gate-listed",
            "predicate": {"kind": "integer_at_least", "value": list.clone(), "threshold": 1},
            "on_unknown": {"kind": "abort_evaluation"}
        }],
        "scoring": [{
            "term_id": "term-rank", "value": list, "transform": {"kind": "identity"},
            "weight_milli": 1_000, "on_unknown": {"kind": "abort_evaluation"}
        }],
        "selection": {"mode": "none_allowed", "required_count": 1},
        "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
    }))
    .expect("keyed policy decodes")
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn fixture() -> SelectionPolicy {
        serde_json::from_str(include_str!("../tests/fixtures/policy.json"))
            .expect("fixture policy decodes")
    }

    /// The `keyed_fact` reference of the keyed document's term.
    fn list_reference(policy: &mut SelectionPolicy) -> &mut ValueRef {
        &mut policy.scoring[0].value
    }

    #[test]
    fn a_keyed_fact_document_validates_only_when_every_reader_is_fail_closed() {
        let policy = keyed_policy();
        policy.validate().expect("keyed policy validates");
        assert_eq!(
            policy.record_list_keys(),
            BTreeSet::from(["session.example.list.targets"])
        );
        assert!(policy.uses_record_lists());
        assert!(!fixture().uses_record_lists());

        // A tie-break key may read a list: the up-front check already guarantees it.
        let mut tie_break = keyed_policy();
        tie_break.tie_break.insert(
            0,
            TieBreakKey::Value {
                value: tie_break.scoring[0].value.clone(),
                direction: SortDirection::HighestFirst,
            },
        );
        tie_break.validate().expect("keyed tie-break validates");

        type Mutation = fn(&mut SelectionPolicy);
        let cases: [(&str, Mutation, SelectionErrorCode); 10] = [
            (
                "record_list as a field",
                |policy| policy.fields[0].value_type = policy.facts[0].value_type.clone(),
                SelectionErrorCode::TypeMismatch,
            ),
            (
                "plain fact reference to a list",
                |policy| {
                    policy.scoring[0].value = ValueRef::Fact {
                        fact_key: "session.example.list.targets".to_owned(),
                    }
                },
                SelectionErrorCode::TypeMismatch,
            ),
            (
                "term that drops on an unreadable list",
                |policy| policy.scoring[0].on_unknown = TermUnknownHandling::DropCandidate,
                SelectionErrorCode::TypeMismatch,
            ),
            (
                "gate that substitutes for an unreadable list",
                |policy| {
                    policy.gates[0].on_unknown =
                        GateUnknownHandling::SubstituteVerdict { passes: false }
                },
                SelectionErrorCode::TypeMismatch,
            ),
            (
                "key field of another type",
                |policy| {
                    policy.fields.push(FieldDeclaration {
                        name: "level".to_owned(),
                        value_type: ValueType::Integer,
                    });
                    if let ValueRef::KeyedFact { key_field, .. } = list_reference(policy) {
                        *key_field = "level".to_owned();
                    }
                },
                SelectionErrorCode::TypeMismatch,
            ),
            (
                "undeclared value column",
                |policy| {
                    if let ValueRef::KeyedFact { value_column, .. } = list_reference(policy) {
                        *value_column = "count".to_owned();
                    }
                },
                SelectionErrorCode::DanglingReference,
            ),
            (
                "where over a non-enumerated column",
                |policy| {
                    if let ValueRef::KeyedFact { row_filter, .. } = list_reference(policy) {
                        *row_filter = Some(RowFilter {
                            column: "rank".to_owned(),
                            equals: "kind-x".to_owned(),
                        });
                    }
                },
                SelectionErrorCode::TypeMismatch,
            ),
            (
                "absent of another type",
                |policy| {
                    if let ValueRef::KeyedFact { absent, .. } = list_reference(policy) {
                        *absent = ScalarValue::Boolean(false);
                    }
                },
                SelectionErrorCode::TypeMismatch,
            ),
            (
                "key column among the columns",
                |policy| {
                    if let ValueType::RecordList { columns, .. } = &mut policy.facts[0].value_type {
                        columns.insert(
                            "id".to_owned(),
                            ValueType::EnumString {
                                allowed: vec!["member-a".to_owned()],
                            },
                        );
                    }
                },
                SelectionErrorCode::DuplicateId,
            ),
            (
                "nested record list column",
                |policy| {
                    let nested = policy.facts[0].value_type.clone();
                    if let ValueType::RecordList { columns, .. } = &mut policy.facts[0].value_type {
                        columns.insert("nested".to_owned(), nested);
                    }
                },
                SelectionErrorCode::TypeMismatch,
            ),
        ];
        for (label, mutate, code) in cases {
            let mut policy = keyed_policy();
            mutate(&mut policy);
            let error = policy.validate().expect_err(label);
            assert_eq!(error.code(), code, "{label}: {error}");
        }
    }

    #[test]
    fn an_identity_domain_of_1024_members_is_declarable_and_1025_is_not() {
        let domain = |size: usize| ValueType::EnumString {
            allowed: (0..size)
                .map(|index| format!("member-{index:04}"))
                .collect(),
        };
        let mut policy = keyed_policy();
        policy.fields[0].value_type = domain(MAX_ENUM_VALUES);
        assert_eq!(MAX_ENUM_VALUES, 1_024);
        policy.validate().expect("a 1024-member domain validates");

        policy.fields[0].value_type = domain(MAX_ENUM_VALUES + 1);
        let error = policy.validate().expect_err("a 1025-member domain");
        assert_eq!(error.code(), SelectionErrorCode::LimitExceeded);
    }

    #[test]
    fn the_fixture_document_validates() {
        fixture().validate().expect("fixture policy validates");
    }

    #[test]
    fn a_foreign_schema_version_is_refused() {
        let mut policy = fixture();
        policy.schema_version = "actingcommand.selection-policy.v2".to_owned();
        let error = policy.validate().expect_err("foreign schema version");
        assert_eq!(error.code(), SelectionErrorCode::UnsupportedSchemaVersion);
    }

    #[test]
    fn an_undeclared_reference_is_a_dangling_reference() {
        let mut policy = fixture();
        policy.scoring[0].value = ValueRef::Field {
            field: "absent".to_owned(),
        };
        let error = policy.validate().expect_err("undeclared field");
        assert_eq!(error.code(), SelectionErrorCode::DanglingReference);

        let mut policy = fixture();
        policy.scoring[2].value = ValueRef::Fact {
            fact_key: "absent".to_owned(),
        };
        let error = policy.validate().expect_err("undeclared fact");
        assert_eq!(error.code(), SelectionErrorCode::DanglingReference);
    }

    #[test]
    fn a_non_integer_value_needs_a_lookup() {
        let mut policy = fixture();
        policy.scoring[1].transform = Transform::Identity;
        let error = policy.validate().expect_err("identity over a string");
        assert_eq!(error.code(), SelectionErrorCode::TypeMismatch);
    }

    #[test]
    fn a_lookup_key_outside_the_value_type_is_refused() {
        let mut policy = fixture();
        policy.scoring[1].transform = Transform::Lookup {
            entries: vec![LookupEntry {
                key: LookupKey::String("grade-absent".to_owned()),
                value_milli: 1,
            }],
            default_milli: None,
        };
        let error = policy.validate().expect_err("key outside the enum");
        assert_eq!(error.code(), SelectionErrorCode::TypeMismatch);
    }

    #[test]
    fn a_string_in_member_outside_the_value_type_is_refused() {
        let mut policy = fixture();
        let value = ValueRef::Field {
            field: "grade".to_owned(),
        };
        policy.gates[0].predicate = Predicate::StringIn {
            value: value.clone(),
            allowed: vec!["grade-hgih".to_owned()],
        };
        let error = policy.validate().expect_err("member outside the enum");
        assert_eq!(error.code(), SelectionErrorCode::TypeMismatch);

        policy.gates[0].predicate = Predicate::StringIn {
            value,
            allowed: vec!["grade-high".to_owned()],
        };
        policy.validate().expect("a declared member validates");
    }

    #[test]
    fn a_tie_break_key_over_an_enum_string_is_refused() {
        let mut policy = fixture();
        policy.tie_break[0] = TieBreakKey::Value {
            value: ValueRef::Field {
                field: "grade".to_owned(),
            },
            direction: SortDirection::HighestFirst,
        };
        let error = policy.validate().expect_err("enum_string tie-break");
        assert_eq!(error.code(), SelectionErrorCode::TypeMismatch);
    }

    #[test]
    fn repeated_identifiers_are_refused() {
        let mut policy = fixture();
        policy.scoring[1].term_id = policy.scoring[0].term_id.clone();
        let error = policy.validate().expect_err("repeated term_id");
        assert_eq!(error.code(), SelectionErrorCode::DuplicateId);

        let mut policy = fixture();
        policy.fields[1].name = policy.fields[0].name.clone();
        let error = policy.validate().expect_err("repeated field name");
        assert_eq!(error.code(), SelectionErrorCode::DuplicateId);
    }

    #[test]
    fn exactly_one_pins_its_required_count_and_top_k_needs_one() {
        let mut policy = fixture();
        policy.selection = SelectionRequirement {
            mode: SelectionMode::ExactlyOne,
            required_count: 2,
        };
        let error = policy.validate().expect_err("exactly_one with two");
        assert_eq!(error.code(), SelectionErrorCode::TypeMismatch);

        let mut policy = fixture();
        policy.selection = SelectionRequirement {
            mode: SelectionMode::TopK,
            required_count: 0,
        };
        let error = policy.validate().expect_err("top_k with zero");
        assert_eq!(error.code(), SelectionErrorCode::MissingRequiredField);
    }

    #[test]
    fn declared_limits_are_enforced() {
        let mut policy = fixture();
        let term = policy.scoring[0].clone();
        policy.scoring = (0..=MAX_SCORING_TERMS)
            .map(|index| {
                let mut term = term.clone();
                term.term_id = format!("term-{index}");
                term
            })
            .collect();
        let error = policy.validate().expect_err("too many terms");
        assert_eq!(error.code(), SelectionErrorCode::LimitExceeded);

        let mut policy = fixture();
        let mut nested = policy.gates[0].predicate.clone();
        for _ in 0..MAX_PREDICATE_DEPTH {
            nested = Predicate::Not {
                of: Box::new(nested),
            };
        }
        policy.gates[0].predicate = nested;
        let error = policy.validate().expect_err("predicate too deep");
        assert_eq!(error.code(), SelectionErrorCode::LimitExceeded);
    }

    #[test]
    fn a_zero_freshness_bound_is_refused() {
        let mut policy = fixture();
        policy.facts[0].max_age_ms = 0;
        let error = policy.validate().expect_err("zero max_age_ms");
        assert_eq!(error.code(), SelectionErrorCode::MissingRequiredField);
    }

    #[test]
    fn an_unknown_document_field_is_refused_on_decode() {
        let source = include_str!("../tests/fixtures/policy.json").replacen(
            "\"policy_id\"",
            "\"unexpected\": 1,\n  \"policy_id\"",
            1,
        );
        serde_json::from_str::<SelectionPolicy>(&source).expect_err("unknown field");
    }
}

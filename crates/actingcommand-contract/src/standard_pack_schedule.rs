// SPDX-License-Identifier: AGPL-3.0-only

//! ROUT-L RL-1a (frozen model v1.0 §3.1; `contracts/standard-pack-schedule.md`): a game root's
//! `schedule.json` (`actingcommand.schedule.v1`), the schedule rules a standard package carries
//! beside `bundle.json`. It holds the game's V2 tasks ("rules"), pools, activity profiles and
//! timeline events, and names no instance, no scope, no package path and no approval: a rule
//! names its `package_id`, and the game root's registry says where that package is and which
//! server it belongs to.
//!
//! This module reads the file's envelope and its own rules (no `scope` member anywhere, no
//! instance override, no entrypoint or procedure reference on a rule, ids unique in the file),
//! checks it against the game root's registry, and classifies the registry's packages. The V2
//! members of each rule and item stay opaque here: the policy crate's composer
//! (`actingcommand_policy::compose_standard_pack_rules`) places them per bound instance and the
//! catalog compiler checks them. The Runtime, check-config, `package bundle` and `actinglab
//! standard-pack check|compose` all read the file through this module, so no reader accepts what
//! another refuses. Every refusal is a [`StandardPackRootIssue`] of [`STANDARD_PACK_SCHEDULE_FILE`]
//! with its `standard_pack_problem` and JSON pointer. The Runtime names no game here.

use crate::BundleMaintenance;
use crate::package::bundle_identifier;
use crate::standard_pack::{
    InterruptThen, StandardPackProblem, StandardPackRegistry, StandardPackRoot,
    StandardPackRootIssue,
};
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// The game root's schedule rules (§3.1).
pub const STANDARD_PACK_SCHEDULE_FILE: &str = "schedule.json";
/// The one version of `schedule.json` this build reads.
pub const STANDARD_PACK_SCHEDULE_VERSION: &str = "actingcommand.schedule.v1";
/// The largest `schedule.json`: one scheduling catalog document's bound (§3.1, "Size"), the policy
/// crate's `MAX_DOCUMENT_BYTES`. Workflow #515 CATALOG-BOUND: 4 MiB (1 MiB before).
pub const MAX_STANDARD_PACK_SCHEDULE_BYTES: usize = 4_194_304;
/// The most subsystems one `requires` names.
pub const MAX_SCHEDULE_REQUIRES: usize = 32;
/// The longest subsystem name `requires` holds.
pub const MAX_SCHEDULE_REQUIREMENT_BYTES: usize = 64;
/// The most `held` entries.
pub const MAX_SCHEDULE_HELD: usize = 4_096;
/// The longest package id a rule or a `held` entry names.
pub const MAX_SCHEDULE_PACKAGE_ID_BYTES: usize = 128;
/// The longest `held` reason or reference.
pub const MAX_SCHEDULE_TEXT_BYTES: usize = 1_024;
/// Workflow #453 S5b fix round 1 (register §1.474): the Runtime's catalog store below its state
/// root (`policy\catalogs`). The runtime host's catalog store keeps its generations there; the
/// rescue module's check after a placement reads a composed generation's record from there, by
/// this one layout.
pub const CATALOG_STORE_PATH: [&str; 2] = ["policy", "catalogs"];
/// Workflow #453 S5b fix round 1: the catalog store's directory of generations, each published
/// once in a directory named by the 64 hex digits of its catalog hash after `sha256:` and never
/// written again.
pub const CATALOG_GENERATIONS_DIRECTORY: &str = "generations";
/// Workflow #453 S5b fix round 1: a composed generation's composition record in its directory,
/// whose `rules_digest` is the digest by which the scheduler workbench decides whether a check
/// activates a new generation.
pub const STANDARD_PACK_COMPOSITION_RECORD_FILE: &str = "standard-packs.json";
/// Workflow #453 S5b fix round 1: the schema the scheduler workbench writes that record with and
/// reads it back by.
pub const STANDARD_PACK_COMPOSITION_RECORD_SCHEMA: &str =
    "actingcommand.standard-pack-composition.v1";

/// The members of `schedule.json`.
const DOCUMENT_MEMBERS: [&str; 7] = [
    "schema_version",
    "requires",
    "rules",
    "pools",
    "activity",
    "timeline",
    "held",
];
/// The members of one `held` entry.
const HELD_MEMBERS: [&str; 3] = ["package_id", "reason", "reference"];
/// SS-2c (register §1.227): the optional rule member by which a rule declares itself
/// maintenance, `"maintenance": true`. It is `schedule.json`'s, not a V2 task member: the reader
/// takes it out of the rule ([`ScheduleRule::maintenance`]), and the composer then does not mark
/// the rule `benefit_judged`.
pub const SCHEDULE_RULE_MAINTENANCE_MEMBER: &str = "maintenance";
/// SS-2d (register §1.235): the optional rule member `"realization": true`, which only `acmodel
/// bindings apply` writes from the model's verdict (a realization or conversion with a real
/// downstream use, one more run wasting nothing). It is `schedule.json`'s, not a V2 task member:
/// the reader takes it out of the rule ([`ScheduleRule::realization`]), and the composer writes
/// the task member `benefit_realization: true` on the judged rule instead.
pub const SCHEDULE_RULE_REALIZATION_MEMBER: &str = "realization";
/// SCHED-C1a (register §1.299): the optional rule member `fixed_value_milli`, the value of one run
/// of a business rule without the cost of the pools it consumes, which the pack writes when the
/// value is settled. It is `schedule.json`'s, not a V2 task member: the reader takes it out of the
/// rule ([`ScheduleRule::fixed_value_milli`]), and the composer writes the task member
/// `benefit_fixed_value_milli` on the judged rule instead.
pub const SCHEDULE_RULE_FIXED_VALUE_MEMBER: &str = "fixed_value_milli";
/// SCHED-C1a (register §1.299): the optional rule member `fixed_value_origin`, `"model"` when the
/// model's export wrote the rule's fixed value. Taken out of the rule by the reader
/// ([`ScheduleRule::fixed_value_origin`]); it decides nothing.
pub const SCHEDULE_RULE_FIXED_VALUE_ORIGIN_MEMBER: &str = "fixed_value_origin";
/// SCHED-C1a (register §1.299): the optional pool member `valuation_origin`, `"model"` when the
/// model's export wrote the pool's valuation block. Taken out of the pool by the reader
/// ([`ScheduleItem::valuation_origin`]), as `server` is; it decides nothing.
pub const SCHEDULE_POOL_VALUATION_ORIGIN_MEMBER: &str = "valuation_origin";
/// SCHED-C1a: the one value of an origin member.
pub const SCHEDULE_VALUE_ORIGIN_MODEL: &str = "model";
/// Workflow #500 SV-2 (register §1.511; `contracts/standard-pack-schedule.md`, "A rule's variable
/// values"): the optional rule member `variables`, an object from the name of a variable the
/// rule's package declares to the value the rule's runs are handed for it. It passes through to
/// the composed task as a V2 task member; the policy crate's composer holds it to `requires` and to
/// the package's declaration. The reader leaves it out of its search for `scope` members only: its
/// members are variables' names, and a package may name a variable `scope`.
pub const SCHEDULE_RULE_VARIABLES_MEMBER: &str = "variables";

/// SCHED-C1a (register §1.299; `contracts/standard-pack-schedule.md`, "Provenance"): who wrote a
/// value of `schedule.json`, a rule's fixed value or a pool's valuation block. Only the reports
/// read it: a value decides the same whoever wrote it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScheduleValueOrigin {
    /// No origin member: the pack's own hand wrote it (or the value is absent).
    #[default]
    Pack,
    /// The origin member is `"model"`: the model's export wrote it.
    Model,
}

/// The four lists of rules and items, by their member name in `schedule.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScheduleMember {
    Rules,
    Pools,
    Activity,
    Timeline,
}

impl ScheduleMember {
    pub const ALL: [Self; 4] = [Self::Rules, Self::Pools, Self::Activity, Self::Timeline];

    /// The member's name in `schedule.json`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rules => "rules",
            Self::Pools => "pools",
            Self::Activity => "activity",
            Self::Timeline => "timeline",
        }
    }
}

/// One rule: a V2 task without `scope`, `entrypoint` and `procedure_ref`, and the package it
/// runs.
#[derive(Debug, Clone, PartialEq)]
pub struct ScheduleRule {
    pub id: String,
    pub package_id: String,
    /// SS-2c (register §1.227): the rule declares itself maintenance (`"maintenance": true`,
    /// [`SCHEDULE_RULE_MAINTENANCE_MEMBER`]); `false` when it does not write the member.
    pub maintenance: bool,
    /// SS-2d (register §1.235): the rule carries the model's realization mark (`"realization":
    /// true`, [`SCHEDULE_RULE_REALIZATION_MEMBER`]); `false` when it does not write the member.
    pub realization: bool,
    /// SCHED-C1a (register §1.299): the rule's `fixed_value_milli` as written
    /// ([`SCHEDULE_RULE_FIXED_VALUE_MEMBER`]); `None` when it writes none. The catalog compiler
    /// checks it on the composed task.
    pub fixed_value_milli: Option<Value>,
    /// SCHED-C1a: who wrote the fixed value: [`ScheduleValueOrigin::Model`] for
    /// `"fixed_value_origin": "model"` ([`SCHEDULE_RULE_FIXED_VALUE_ORIGIN_MEMBER`]), else
    /// [`ScheduleValueOrigin::Pack`].
    pub fixed_value_origin: ScheduleValueOrigin,
    /// Every other member as written, in file order (without `id`, `package_id`, `maintenance`,
    /// `realization`, `fixed_value_milli` and `fixed_value_origin`).
    pub body: Map<String, Value>,
}

/// One pool, activity profile or timeline event: a V2 item without `scope`, for every server of
/// the game, or for `server` alone.
#[derive(Debug, Clone, PartialEq)]
pub struct ScheduleItem {
    pub id: String,
    pub server: Option<String>,
    /// SCHED-C1a (register §1.299): of a pool, who wrote its valuation block:
    /// [`ScheduleValueOrigin::Model`] for `"valuation_origin": "model"`
    /// ([`SCHEDULE_POOL_VALUATION_ORIGIN_MEMBER`]), else [`ScheduleValueOrigin::Pack`]; always
    /// `Pack` for a profile or an event, which keep such a member in `body`.
    pub valuation_origin: ScheduleValueOrigin,
    /// Every other member as written, in file order (without `id`, `server` and, of a pool,
    /// `valuation_origin`).
    pub body: Map<String, Value>,
}

/// A package kept from scheduling on purpose: the entry's `reason` (text for people) and an
/// optional board `reference`. Nothing evaluates either by machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleHeld {
    pub package_id: String,
    /// The entry's `reason` member.
    pub rationale: String,
    pub reference: Option<String>,
}

/// `schedule.json`, read by [`parse_standard_pack_schedule`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StandardPackSchedule {
    /// The configuration manifest subsystems these rules need (default none).
    pub requires: Vec<String>,
    pub rules: Vec<ScheduleRule>,
    pub pools: Vec<ScheduleItem>,
    pub activity: Vec<ScheduleItem>,
    pub timeline: Vec<ScheduleItem>,
    pub held: Vec<ScheduleHeld>,
}

impl StandardPackSchedule {
    /// The items of one of the lists `pools`, `activity` and `timeline` (none for `rules`).
    pub fn items(&self, member: ScheduleMember) -> &[ScheduleItem] {
        match member {
            ScheduleMember::Rules => &[],
            ScheduleMember::Pools => &self.pools,
            ScheduleMember::Activity => &self.activity,
            ScheduleMember::Timeline => &self.timeline,
        }
    }

    /// Whether `package_id` is held.
    pub fn holds(&self, package_id: &str) -> bool {
        self.held.iter().any(|held| held.package_id == package_id)
    }
}

/// How the packages of one game root's registry are classified (§3.1, R6, R7). A package may be
/// maintenance-role and scheduled at once; `unclassified` holds the packages in none of the other
/// four sets, which are not scheduled (`standard_pack_package_unclassified`, a warning).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StandardPackClassification {
    /// Maintenance-role by the root files ([`standard_pack_maintenance_packages`]).
    pub maintenance: BTreeSet<String>,
    /// Named by a rule and not held.
    pub scheduled: BTreeSet<String>,
    /// Held, with a reason.
    pub held: BTreeSet<String>,
    /// Workflow #482 P (`contracts/standard-pack-schedule.md`, "Classification"): in none of the
    /// three sets above, and named by another package of the root as its prerequisite
    /// ([`standard_pack_prerequisite_packages`]): other packages' runs use it, and it is not
    /// scheduled; no warning.
    pub prerequisite: BTreeSet<String>,
    pub unclassified: BTreeSet<String>,
}

fn issue(problem: StandardPackProblem, pointer: impl Into<String>) -> StandardPackRootIssue {
    StandardPackRootIssue {
        file: STANDARD_PACK_SCHEDULE_FILE,
        problem,
        pointer: pointer.into(),
    }
}

fn invalid(pointer: impl Into<String>) -> StandardPackRootIssue {
    issue(StandardPackProblem::ScheduleInvalid, pointer)
}

/// One JSON pointer segment (RFC 6901).
fn segment(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

/// Reads `schedule.json`'s bytes on their own (§3.1): at most 4 MiB of UTF-8 JSON without a
/// duplicate key, `schema_version` `actingcommand.schedule.v1`, only the members `requires`,
/// `rules`, `pools`, `activity`, `timeline` and `held` besides it (each absent means empty), and:
///
/// - no member named `scope` at any depth of a rule or an item (no instance names), a rule's
///   `variables` left out (Workflow #500 SV-2: its members name variables);
/// - every rule and item is an object with a string `id`, unique within its list
///   (`rule_id_conflict` at the second one);
/// - every rule names a string `package_id` (1–128 bytes, no control character), and holds no
///   `entrypoint` and no `procedure_ref` (the composer fills both), and its `instance_overrides`
///   is absent or empty;
/// - SS-2c: a rule's `maintenance`, if written, is `true` (`false` and every other value are
///   refused: the absent member is the one way to say "not declared");
/// - SS-2d: a rule's `realization`, if written, is `true` (every other value is refused, as
///   `maintenance`'s), and a rule that declares itself maintenance does not write it (a
///   maintenance rule is never judged, so it is refused at `realization`);
/// - SCHED-C1a (register §1.299): a rule that declares itself maintenance writes no
///   `fixed_value_milli` (it is never judged), and a rule's `fixed_value_origin`, if written, is
///   `"model"`, beside a `fixed_value_milli`; a pool's `valuation_origin`, if written, is
///   `"model"`, beside a `valuation` that is a block (not the pending marker); each refused at
///   the member;
/// - a pool, profile or event names its `server`, if at all, as a game-root identifier;
/// - `requires` lists at most 32 distinct subsystem names of 1–64 bytes of `[a-z][a-z0-9_]*`;
/// - `held` lists at most 4096 entries `{package_id, reason, reference?}` with distinct package
///   ids and a non-empty `reason`.
///
/// Anything else is `schedule_invalid` at its pointer (empty for the whole document).
pub fn parse_standard_pack_schedule(
    bytes: &[u8],
) -> Result<StandardPackSchedule, StandardPackRootIssue> {
    if bytes.len() > MAX_STANDARD_PACK_SCHEDULE_BYTES {
        return Err(invalid(""));
    }
    let Value::Object(document) = strict_json(bytes).map_err(|_| invalid(""))? else {
        return Err(invalid(""));
    };
    if let Some(unknown) = document
        .keys()
        .find(|key| !DOCUMENT_MEMBERS.contains(&key.as_str()))
    {
        return Err(invalid(format!("/{}", segment(unknown))));
    }
    if document.get("schema_version").and_then(Value::as_str)
        != Some(STANDARD_PACK_SCHEDULE_VERSION)
    {
        return Err(invalid("/schema_version"));
    }
    let list = |name: &str| -> Result<Vec<Value>, StandardPackRootIssue> {
        match document.get(name) {
            None => Ok(Vec::new()),
            Some(Value::Array(values)) => Ok(values.clone()),
            Some(_) => Err(invalid(format!("/{name}"))),
        }
    };
    let requires = parse_requires(list("requires")?)?;
    let mut rules = Vec::new();
    let mut rule_ids = BTreeSet::new();
    for (index, value) in list("rules")?.into_iter().enumerate() {
        let pointer = format!("/rules/{index}");
        let (id, mut body) = item_object(
            value,
            &pointer,
            &mut rule_ids,
            Some(SCHEDULE_RULE_VARIABLES_MEMBER),
        )?;
        let package_id = match body.shift_remove("package_id") {
            Some(Value::String(package_id)) if package_id_text(&package_id) => package_id,
            _ => return Err(invalid(format!("{pointer}/package_id"))),
        };
        for filled in ["entrypoint", "procedure_ref"] {
            if body.contains_key(filled) {
                return Err(invalid(format!("{pointer}/{filled}")));
            }
        }
        match body.get("instance_overrides") {
            None => {}
            Some(Value::Array(overrides)) if overrides.is_empty() => {}
            Some(_) => return Err(invalid(format!("{pointer}/instance_overrides"))),
        }
        // SS-2c (register §1.227): the declaration is taken out of the rule, so the composed task
        // never carries it; only `true` declares. `false` is refused: on a rule whose package is
        // maintenance-role it would read as "business" and change nothing, and one spelling for
        // "not declared" (no member) keeps the files uniform.
        let maintenance = match body.shift_remove(SCHEDULE_RULE_MAINTENANCE_MEMBER) {
            None => false,
            Some(Value::Bool(true)) => true,
            Some(_) => {
                return Err(invalid(format!(
                    "{pointer}/{SCHEDULE_RULE_MAINTENANCE_MEMBER}"
                )));
            }
        };
        // SS-2d (register §1.235): the realization mark is taken out of the rule the same way;
        // the composer writes `benefit_realization` from it. Only `true` marks, and only a rule
        // that does not declare itself maintenance: a maintenance rule is never judged.
        let realization = match body.shift_remove(SCHEDULE_RULE_REALIZATION_MEMBER) {
            None => false,
            Some(Value::Bool(true)) if !maintenance => true,
            Some(_) => {
                return Err(invalid(format!(
                    "{pointer}/{SCHEDULE_RULE_REALIZATION_MEMBER}"
                )));
            }
        };
        // SCHED-C1a (register §1.299): the fixed value and its origin are taken out of the rule
        // the same way; the composer writes `benefit_fixed_value_milli` from the value, and the
        // compiler checks it there. A rule that declares itself maintenance is never judged, so
        // it carries none; only `"model"` is an origin, and only beside a value.
        let fixed_value_milli = match body.shift_remove(SCHEDULE_RULE_FIXED_VALUE_MEMBER) {
            Some(_) if maintenance => {
                return Err(invalid(format!(
                    "{pointer}/{SCHEDULE_RULE_FIXED_VALUE_MEMBER}"
                )));
            }
            value => value,
        };
        let fixed_value_origin = match body.shift_remove(SCHEDULE_RULE_FIXED_VALUE_ORIGIN_MEMBER) {
            None => ScheduleValueOrigin::Pack,
            Some(Value::String(origin))
                if origin == SCHEDULE_VALUE_ORIGIN_MODEL && fixed_value_milli.is_some() =>
            {
                ScheduleValueOrigin::Model
            }
            Some(_) => {
                return Err(invalid(format!(
                    "{pointer}/{SCHEDULE_RULE_FIXED_VALUE_ORIGIN_MEMBER}"
                )));
            }
        };
        rules.push(ScheduleRule {
            id,
            package_id,
            maintenance,
            realization,
            fixed_value_milli,
            fixed_value_origin,
            body,
        });
    }
    let mut lists = BTreeMap::new();
    for member in [
        ScheduleMember::Pools,
        ScheduleMember::Activity,
        ScheduleMember::Timeline,
    ] {
        let mut ids = BTreeSet::new();
        let mut items = Vec::new();
        for (index, value) in list(member.as_str())?.into_iter().enumerate() {
            let pointer = format!("/{}/{index}", member.as_str());
            let (id, mut body) = item_object(value, &pointer, &mut ids, None)?;
            let server = match body.shift_remove("server") {
                None => None,
                Some(Value::String(server)) if bundle_identifier(&server) && !server.is_empty() => {
                    Some(server)
                }
                Some(_) => return Err(invalid(format!("{pointer}/server"))),
            };
            // SCHED-C1a (register §1.299): a pool's valuation origin is taken out as `server`
            // is; only `"model"` is one, and only beside a valuation block.
            let valuation_origin = match member {
                ScheduleMember::Pools => {
                    match body.shift_remove(SCHEDULE_POOL_VALUATION_ORIGIN_MEMBER) {
                        None => ScheduleValueOrigin::Pack,
                        Some(Value::String(origin))
                            if origin == SCHEDULE_VALUE_ORIGIN_MODEL
                                && matches!(body.get("valuation"), Some(Value::Object(_))) =>
                        {
                            ScheduleValueOrigin::Model
                        }
                        Some(_) => {
                            return Err(invalid(format!(
                                "{pointer}/{SCHEDULE_POOL_VALUATION_ORIGIN_MEMBER}"
                            )));
                        }
                    }
                }
                _ => ScheduleValueOrigin::Pack,
            };
            items.push(ScheduleItem {
                id,
                server,
                valuation_origin,
                body,
            });
        }
        lists.insert(member, items);
    }
    let held = parse_held(list("held")?)?;
    let mut take = |member: ScheduleMember| lists.remove(&member).unwrap_or_default();
    Ok(StandardPackSchedule {
        requires,
        rules,
        pools: take(ScheduleMember::Pools),
        activity: take(ScheduleMember::Activity),
        timeline: take(ScheduleMember::Timeline),
        held,
    })
}

/// One rule or item: an object with no `scope` member at any depth (Workflow #500 SV-2: but in its
/// own member `opaque`, a rule's `variables`, whose members name variables) and a string `id` not
/// yet in `ids` (`rule_id_conflict` otherwise); its members without `id`.
fn item_object(
    value: Value,
    pointer: &str,
    ids: &mut BTreeSet<String>,
    opaque: Option<&str>,
) -> Result<(String, Map<String, Value>), StandardPackRootIssue> {
    let scope = match &value {
        Value::Object(members) => members
            .iter()
            .filter(|(name, _)| Some(name.as_str()) != opaque)
            .find_map(|(name, child)| member_scope(name, child, pointer)),
        other => scope_member(other, pointer),
    };
    if let Some(scope) = scope {
        return Err(invalid(scope));
    }
    let Value::Object(mut body) = value else {
        return Err(invalid(pointer));
    };
    let Some(Value::String(id)) = body.shift_remove("id") else {
        return Err(invalid(format!("{pointer}/id")));
    };
    if !ids.insert(id.clone()) {
        return Err(issue(
            StandardPackProblem::RuleIdConflict,
            format!("{pointer}/id"),
        ));
    }
    Ok((id, body))
}

/// The pointer of the first member named `scope` at any depth of `value`, in document order.
fn scope_member(value: &Value, pointer: &str) -> Option<String> {
    match value {
        Value::Object(members) => members
            .iter()
            .find_map(|(name, child)| member_scope(name, child, pointer)),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .find_map(|(index, child)| scope_member(child, &format!("{pointer}/{index}"))),
        _ => None,
    }
}

/// The pointer of the member `name` of the object at `pointer` when it is named `scope`, else of
/// the first member named `scope` at any depth of its value `child`, in document order.
fn member_scope(name: &str, child: &Value, pointer: &str) -> Option<String> {
    let child_pointer = format!("{pointer}/{}", segment(name));
    if name == "scope" {
        Some(child_pointer)
    } else {
        scope_member(child, &child_pointer)
    }
}

fn parse_requires(values: Vec<Value>) -> Result<Vec<String>, StandardPackRootIssue> {
    if values.len() > MAX_SCHEDULE_REQUIRES {
        return Err(invalid("/requires"));
    }
    let mut requires = Vec::new();
    for (index, value) in values.into_iter().enumerate() {
        match value {
            Value::String(name) if subsystem_name(&name) && !requires.contains(&name) => {
                requires.push(name);
            }
            _ => return Err(invalid(format!("/requires/{index}"))),
        }
    }
    Ok(requires)
}

fn parse_held(values: Vec<Value>) -> Result<Vec<ScheduleHeld>, StandardPackRootIssue> {
    if values.len() > MAX_SCHEDULE_HELD {
        return Err(invalid("/held"));
    }
    let mut held = Vec::new();
    let mut packages = BTreeSet::new();
    for (index, value) in values.into_iter().enumerate() {
        let pointer = format!("/held/{index}");
        let Value::Object(entry) = value else {
            return Err(invalid(pointer));
        };
        if let Some(unknown) = entry
            .keys()
            .find(|key| !HELD_MEMBERS.contains(&key.as_str()))
        {
            return Err(invalid(format!("{pointer}/{}", segment(unknown))));
        }
        let text = |name: &str, required: bool| -> Result<Option<String>, StandardPackRootIssue> {
            match entry.get(name) {
                None if !required => Ok(None),
                Some(Value::String(text)) if bounded_text(text) => Ok(Some(text.clone())),
                _ => Err(invalid(format!("{pointer}/{name}"))),
            }
        };
        let package_id = match entry.get("package_id") {
            Some(Value::String(package_id)) if package_id_text(package_id) => package_id.clone(),
            _ => return Err(invalid(format!("{pointer}/package_id"))),
        };
        if !packages.insert(package_id.clone()) {
            return Err(invalid(format!("{pointer}/package_id")));
        }
        let rationale = text("reason", true)?.unwrap_or_default();
        let reference = text("reference", false)?;
        held.push(ScheduleHeld {
            package_id,
            rationale,
            reference,
        });
    }
    Ok(held)
}

/// A configuration manifest subsystem name: 1–64 bytes of `[a-z][a-z0-9_]*`.
fn subsystem_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= MAX_SCHEDULE_REQUIREMENT_BYTES
        && bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn package_id_text(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_SCHEDULE_PACKAGE_ID_BYTES
        && !value.chars().any(char::is_control)
}

fn bounded_text(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= MAX_SCHEDULE_TEXT_BYTES
        && !value.chars().any(char::is_control)
}

/// The references `schedule` makes into the game root's `registry` (§3.1): every rule's and every
/// `held` entry's package is a package of the registry (`rule_package_unregistered` at its
/// `package_id`), and every `server` a pool, profile or event names is a server of a registry
/// package (`schedule_invalid` at its `server`).
pub fn validate_standard_pack_schedule_references(
    registry: &StandardPackRegistry,
    schedule: &StandardPackSchedule,
) -> Result<(), StandardPackRootIssue> {
    let unregistered =
        |pointer: String| issue(StandardPackProblem::RulePackageUnregistered, pointer);
    for (index, rule) in schedule.rules.iter().enumerate() {
        if registry.get(&rule.package_id).is_none() {
            return Err(unregistered(format!("/rules/{index}/package_id")));
        }
    }
    for (index, held) in schedule.held.iter().enumerate() {
        if registry.get(&held.package_id).is_none() {
            return Err(unregistered(format!("/held/{index}/package_id")));
        }
    }
    let servers = registry
        .listed()
        .into_iter()
        .map(|(_, server)| server)
        .collect::<BTreeSet<_>>();
    for member in [
        ScheduleMember::Pools,
        ScheduleMember::Activity,
        ScheduleMember::Timeline,
    ] {
        for (index, item) in schedule.items(member).iter().enumerate() {
            if item
                .server
                .as_ref()
                .is_some_and(|server| !servers.contains(server))
            {
                return Err(invalid(format!("/{}/{index}/server", member.as_str())));
            }
        }
    }
    Ok(())
}

/// The maintenance-role packages of one game root (§3.1 (a)): the bundle's `maintenance[]`
/// entries (startup, return home, recognition, standby), every `navigation.json` edge and recovery chain
/// package, every `interrupts.json` handler and `then.run` package, and the `pages.json` feature
/// packages.
pub fn standard_pack_maintenance_packages(
    maintenance: &[BundleMaintenance],
    root: &StandardPackRoot,
) -> BTreeSet<String> {
    let mut packages = maintenance
        .iter()
        .map(|entry| entry.package_id.clone())
        .collect::<BTreeSet<_>>();
    if let Some(pages) = &root.pages {
        packages.extend(pages.features.iter().cloned());
    }
    if let Some(navigation) = &root.navigation {
        packages.extend(navigation.edges.iter().map(|edge| edge.package_id.clone()));
        packages.extend(navigation.recovery_chain.iter().cloned());
    }
    if let Some(interrupts) = &root.interrupts {
        for interrupt in &interrupts.interrupts {
            packages.extend(interrupt.handlers.iter().cloned());
            if let InterruptThen::Run(run) = &interrupt.then {
                packages.extend(run.iter().cloned());
            }
        }
    }
    packages
}

/// Workflow #482 P (`contracts/standard-pack-schedule.md`, "Classification"): the packages the
/// packages of one game root name as their prerequisite, from each package's id and the package its
/// `control.json` names in `prerequisite_package_id` (`declared`, as the caller's reader read it):
/// every package another package names, whether that package is scheduled, held or neither. A
/// package that names itself names no other package, and is left out for it.
pub fn standard_pack_prerequisite_packages<'a>(
    declared: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> BTreeSet<String> {
    declared
        .into_iter()
        .filter(|(package_id, prerequisite)| package_id != prerequisite)
        .map(|(_, prerequisite)| prerequisite.to_owned())
        .collect()
}

/// Classifies every package of `registry` (§3.1, R6, R7): maintenance-role (`maintenance`, from
/// [`standard_pack_maintenance_packages`]), held, named by a rule that is not held (scheduled), or
/// none of these (unclassified, not scheduled). Workflow #482 P: a package of none of these that
/// another package of the root names as its prerequisite (`prerequisites`, from
/// [`standard_pack_prerequisite_packages`]) is classified `prerequisite` instead of unclassified;
/// nothing else changes: a package a rule names, a hold lists or a root file gives a role keeps
/// its class, whoever names it as a prerequisite.
pub fn classify_standard_pack_packages(
    registry: &StandardPackRegistry,
    maintenance: &BTreeSet<String>,
    prerequisites: &BTreeSet<String>,
    schedule: &StandardPackSchedule,
) -> StandardPackClassification {
    let mut classification = StandardPackClassification::default();
    for package_id in registry.package_ids() {
        let held = schedule.holds(package_id);
        let named = schedule
            .rules
            .iter()
            .any(|rule| rule.package_id == package_id);
        let maintained = maintenance.contains(package_id);
        if maintained {
            classification.maintenance.insert(package_id.to_owned());
        }
        if held {
            classification.held.insert(package_id.to_owned());
        } else if named {
            classification.scheduled.insert(package_id.to_owned());
        }
        if !maintained && !held && !named {
            if prerequisites.contains(package_id) {
                classification.prerequisite.insert(package_id.to_owned());
            } else {
                classification.unclassified.insert(package_id.to_owned());
            }
        }
    }
    classification
}

/// Workflow #464 P1 (`contracts/standard-pack-authoring.md`, "The canonical form"): `value` in the
/// serialization `actinglab package fmt` writes a package's JSON files in: two-space indentation,
/// one member or element per line, `": "` after a member name, members in their document order,
/// text as UTF-8 with only what JSON requires escaped, every line ending in LF (the last one too),
/// no byte-order mark. `actinglab standard-pack adopt` writes `schedule.json` and
/// `maintenance.json` in it only when the file it reads already is in it: such a file read and
/// written again is the same bytes, so a rule it appends changes no other byte.
pub fn canonical_json_bytes(value: &Value) -> Result<Vec<u8>, serde_json::Error> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// The document as a JSON value, refusing a duplicate object key at any depth and trailing data.
fn strict_json(bytes: &[u8]) -> Result<Value, serde_json::Error> {
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    let value = StrictValue.deserialize(&mut deserializer)?;
    deserializer.end()?;
    Ok(value)
}

/// A JSON value whose objects hold each key once.
struct StrictValue;

impl<'de> DeserializeSeed<'de> for StrictValue {
    type Value = Value;

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for StrictValue {
    type Value = Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value without duplicate object keys")
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Value, E> {
        Ok(Value::Bool(value))
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Value, E> {
        Ok(Value::Number(value.into()))
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Value, E> {
        Ok(Value::Number(value.into()))
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Value, E> {
        Number::from_f64(value)
            .map(Value::Number)
            .ok_or_else(|| E::custom("a number that is not finite"))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Value, E> {
        Ok(Value::String(value.to_owned()))
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Value, E> {
        Ok(Value::String(value))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_none<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = sequence.next_element_seed(StrictValue)? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut members = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if members.contains_key(&key) {
                return Err(de::Error::custom(format!("duplicate object key `{key}`")));
            }
            let value = map.next_value_seed(StrictValue)?;
            members.insert(key, value);
        }
        Ok(Value::Object(members))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The smallest `schedule.json` (its version alone), padded with trailing whitespace, which
    /// the reader skips, to `length` bytes.
    fn padded(length: usize) -> Vec<u8> {
        let mut bytes =
            format!("{{\"schema_version\":\"{STANDARD_PACK_SCHEDULE_VERSION}\"}}").into_bytes();
        assert!(bytes.len() <= length, "{length}");
        bytes.resize(length, b' ');
        bytes
    }

    /// Workflow #515 CATALOG-BOUND: the reader's bound is 4 MiB. A file one byte past the 1 MiB
    /// of before reads, one of exactly 4 MiB reads, and one byte more is `schedule_invalid` with
    /// an empty pointer.
    #[test]
    fn catalog_bound_a_schedule_past_one_mib_reads_and_one_past_four_mib_is_refused() {
        assert_eq!(MAX_STANDARD_PACK_SCHEDULE_BYTES, 4_194_304);
        for length in [1_048_577, 4_194_304] {
            assert_eq!(
                parse_standard_pack_schedule(&padded(length)),
                Ok(StandardPackSchedule::default()),
                "{length} bytes"
            );
        }
        assert_eq!(
            parse_standard_pack_schedule(&padded(4_194_305)),
            Err(StandardPackRootIssue {
                file: STANDARD_PACK_SCHEDULE_FILE,
                problem: StandardPackProblem::ScheduleInvalid,
                pointer: String::new(),
            })
        );
    }
}

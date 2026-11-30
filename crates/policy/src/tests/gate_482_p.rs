// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 P (0.12.110; contracts/standard-pack-schedule.md, "Classification"): a package that
// no rule names, no hold lists and no root file gives a role, and that another package of the root
// names in its `control.json` `prerequisite_package_id`, is classified `prerequisite`: no
// `standard_pack_package_unclassified`, and no hand-written hold. Nothing composed moves.
// - t1: a package only the business package names as its prerequisite is in the game's
//   `prerequisite` and not warned; read as no package naming it (as every reader read the root
//   before), it is unclassified and warned; the composed catalog, its digest and the manifest are
//   the same either way;
// - t2: a package a rule names keeps its rule and its class when another package names it as its
//   prerequisite (the same composed catalog); a held package's prerequisite counts too; a package
//   that names only itself stays unclassified;
// - t3: a root where every package named as a prerequisite is classified otherwise composes and
//   answers byte for byte as read without any prerequisite: the same catalog, digest, manifest,
//   games' bytes and warnings, and the game's answer has no member it lacked before.
// A made-up game; every package is a placeholder. No clock is read.

use std::collections::{BTreeMap, BTreeSet};

use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::{
    DeclaredCapabilities, IrreversiblePackages, StandardPackRootBytes, read_standard_pack_root,
};
use serde_json::{Value, json};

use crate::{
    ComposedGame, StandardPackBinding, StandardPackComposeInput, StandardPackComposition,
    StandardPackGameFiles, compose_standard_pack_rules,
};

const GAME: &str = "game-a";
const SERVER: &str = "server-a";
const INSTANCE: &str = "fixture-instance-a";
/// The business package and its rule.
const BUSINESS: &str = "pack.business";
const BUSINESS_RULE: &str = "pack.business.run";
/// A package only the business package names as its prerequisite.
const LEAD: &str = "pack.lead";
/// A held package, and a package only it names as its prerequisite.
const HELD: &str = "pack.held";
const HELD_LEAD: &str = "pack.held_lead";
/// A package a rule names, which another package names as its prerequisite too, and its rule.
const RULED_LEAD: &str = "pack.ruled_lead";
const RULED_RULE: &str = "pack.ruled_lead.run";
/// A package that names itself as its prerequisite, and that nothing else names.
const SELF_NAMED: &str = "pack.self_named";
/// A package nothing names.
const UNUSED: &str = "pack.unused";

/// A `schedule.json` rule `id` of `package_id` on an hourly clock.
fn rule(id: &str, package_id: &str) -> Value {
    json!({
        "id": id,
        "package_id": package_id,
        "priority": 100,
        "trigger": {
            "kind": "clock",
            "schedule": {
                "kind": "interval",
                "clock_source": {"kind": "local"},
                "every_ms": 3_600_000,
                "anchor_ms": 0
            }
        },
        "feedback_stop": {
            "kind": "outcome",
            "task_id": id,
            "outcome_key": "completed",
            "comparison": "eq",
            "value": {"type": "boolean", "value": true}
        },
        "consumes": [],
        "produces": [],
        "on_failure": {
            "action": "continue",
            "retry_limit": 2,
            "retry_backoff_ms": 30000,
            "escalation_threshold": 3
        },
        "sensitive": false,
        "next_run_clamp_ms": 86_400_000,
        "yield_points": [],
        "expected_duration_ms": 60000,
        "cooldown_ms": 1000,
        "load_profile": {"kind": "light"},
        "strategic_weight_milli": 1000
    })
}

/// Composes, for one instance of the game, the root whose registry holds `packages`, whose
/// `schedule.json` holds `rules` (rule id, package) and holds `held`, each package read naming the
/// prerequisite `named` gives it (package, its prerequisite), none for a package it leaves out.
fn compose(
    packages: &[&str],
    rules: &[(&str, &str)],
    held: &[&str],
    named: &[(&str, &str)],
) -> StandardPackComposition {
    let packs = packages
        .iter()
        .map(|package_id| {
            json!({
                "package_id": package_id,
                "server": SERVER,
                "entry_task_id": "task",
                "path": format!("packs/{package_id}"),
                "file_count": 1,
                "byte_count": 64
            })
        })
        .collect::<Vec<_>>();
    let bundle = json!({
        "schema_version": "actingcommand.bundle.v4",
        "game": GAME,
        "packs": packs
    });
    let bundle = serde_json::to_vec(&bundle).expect("bundle bytes");
    let root = read_standard_pack_root(
        StandardPackRootBytes {
            bundle: Some(bundle.as_slice()),
            ..StandardPackRootBytes::default()
        },
        GAME,
    )
    .unwrap_or_else(|issue| panic!("the root reads: {issue}"))
    .expect("the root holds bundle.json");
    let irreversible = IrreversiblePackages::new(
        root.registry
            .package_ids()
            .map(|package_id| {
                let prerequisite = named
                    .iter()
                    .find(|(owner, _)| *owner == package_id)
                    .map(|(_, lead)| (*lead).to_owned());
                (
                    package_id.to_owned(),
                    Some(DeclaredCapabilities {
                        provides: BTreeMap::new(),
                        remedies: BTreeSet::new(),
                        variables: Some(Vec::new()),
                        prerequisite,
                    }),
                )
            })
            .collect(),
    );
    let written_rules = rules
        .iter()
        .map(|(id, package_id)| rule(id, package_id))
        .collect::<Vec<_>>();
    let written_held = held
        .iter()
        .map(|package_id| json!({"package_id": package_id, "reason": "fixture: kept out"}))
        .collect::<Vec<_>>();
    let document = json!({
        "schema_version": "actingcommand.schedule.v1",
        "rules": written_rules,
        "held": written_held
    });
    let bytes = serde_json::to_vec(&document).expect("schedule bytes");
    let games = BTreeMap::from([(
        GAME.to_owned(),
        StandardPackGameFiles {
            schedule: &bytes,
            root: &root,
            maintenance: &[],
            irreversible: &irreversible,
            catalog: None,
        },
    )]);
    let instances = BTreeMap::from([(
        INSTANCE.to_owned(),
        StandardPackBinding {
            game_id: GAME.to_owned(),
            server_id: SERVER.to_owned(),
        },
    )]);
    compose_standard_pack_rules(&StandardPackComposeInput {
        instances: &instances,
        games: &games,
        subsystems: None,
        catalog_version: 1,
    })
    .unwrap_or_else(|failure| panic!("the rules compose: {failure}"))
}

/// The one game of `composition`.
fn only_game(composition: &StandardPackComposition) -> &ComposedGame {
    match composition.games() {
        [game] => game,
        games => panic!("one game: {games:?}"),
    }
}

/// The package of each `standard_pack_package_unclassified` among `composition`'s warnings, in
/// their order.
fn unclassified_warnings(composition: &StandardPackComposition) -> Vec<String> {
    composition
        .warnings()
        .iter()
        .filter(|warning| warning.is(SharedCode::StandardPackPackageUnclassified))
        .map(|warning| {
            warning
                .value("package_id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

/// Holds that `left` and `right` compose the same: the catalog's hash, the rules digest and the
/// procedure manifest.
fn same_composed(left: &StandardPackComposition, right: &StandardPackComposition) {
    assert_eq!(
        left.compiled().catalog_hash(),
        right.compiled().catalog_hash()
    );
    assert_eq!(left.rules_digest(), right.rules_digest());
    assert_eq!(left.manifest(), right.manifest());
}

#[test]
fn p_t1_a_package_only_another_names_as_its_prerequisite_is_classified_prerequisite() {
    let packages = [BUSINESS, LEAD];
    let rules = [(BUSINESS_RULE, BUSINESS)];
    let before = compose(&packages, &rules, &[], &[]);
    let after = compose(&packages, &rules, &[], &[(BUSINESS, LEAD)]);

    let game = only_game(&after);
    assert_eq!(game.scheduled, [BUSINESS], "{game:?}");
    assert_eq!(game.prerequisite, [LEAD], "{game:?}");
    assert!(game.unclassified.is_empty(), "{game:?}");
    assert!(
        unclassified_warnings(&after).is_empty(),
        "{:?}",
        after.warnings()
    );
    let serialized = serde_json::to_value(game).expect("the game");
    assert_eq!(serialized["prerequisite"], json!([LEAD]), "{serialized}");

    // Read as no package naming it, as every reader read the root before: unclassified, warned.
    let game = only_game(&before);
    assert_eq!(game.unclassified, [LEAD], "{game:?}");
    assert!(game.prerequisite.is_empty(), "{game:?}");
    assert_eq!(unclassified_warnings(&before), [LEAD]);

    // Only the classification moves.
    same_composed(&before, &after);
}

#[test]
fn p_t2_a_ruled_package_keeps_its_rule_a_held_one_names_and_one_naming_itself_does_not() {
    let packages = [BUSINESS, HELD, HELD_LEAD, RULED_LEAD, SELF_NAMED];
    let rules = [(BUSINESS_RULE, BUSINESS), (RULED_RULE, RULED_LEAD)];
    let held = [HELD];
    let named = [
        (BUSINESS, RULED_LEAD),
        (HELD, HELD_LEAD),
        (SELF_NAMED, SELF_NAMED),
    ];
    let before = compose(&packages, &rules, &held, &[]);
    let after = compose(&packages, &rules, &held, &named);

    let game = only_game(&after);
    assert_eq!(game.scheduled, [BUSINESS, RULED_LEAD], "{game:?}");
    assert_eq!(game.held, [HELD], "{game:?}");
    assert_eq!(game.prerequisite, [HELD_LEAD], "{game:?}");
    assert_eq!(game.unclassified, [SELF_NAMED], "{game:?}");
    assert_eq!(unclassified_warnings(&after), [SELF_NAMED]);
    assert_eq!(
        unclassified_warnings(&before),
        [HELD_LEAD, SELF_NAMED],
        "read without the prerequisites"
    );
    // The ruled package runs by its rule as it did: the same composed catalog.
    same_composed(&before, &after);
    assert!(
        after
            .compiled()
            .catalog()
            .tasks
            .tasks
            .iter()
            .any(|task| task.id == RULED_RULE),
        "the ruled package's rule is composed"
    );
}

#[test]
fn p_t3_a_root_without_such_a_package_composes_and_answers_byte_for_byte_as_before() {
    let packages = [BUSINESS, RULED_LEAD, UNUSED];
    let rules = [(BUSINESS_RULE, BUSINESS), (RULED_RULE, RULED_LEAD)];
    let before = compose(&packages, &rules, &[], &[]);
    let after = compose(&packages, &rules, &[], &[(BUSINESS, RULED_LEAD)]);

    same_composed(&before, &after);
    let games = |composition: &StandardPackComposition| {
        serde_json::to_vec(composition.games()).expect("the games' bytes")
    };
    assert_eq!(games(&before), games(&after));
    assert_eq!(before.warnings(), after.warnings());
    assert_eq!(unclassified_warnings(&after), [UNUSED]);
    let serialized = serde_json::to_value(only_game(&after)).expect("the game");
    let members = serialized
        .as_object()
        .expect("the game is an object")
        .keys()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    assert_eq!(
        members,
        BTreeSet::from([
            "game_id",
            "instances",
            "schedule_sha256",
            "requires",
            "tasks",
            "maintenance",
            "scheduled",
            "held",
            "unclassified",
        ]),
        "{serialized}"
    );
}

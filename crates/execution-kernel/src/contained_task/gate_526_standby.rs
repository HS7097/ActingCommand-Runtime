// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #526 standby (contracts/runtime-config.md, "The standby package"): the one judgement of
// whether a package may be an instance's standby package. The game root registers it with the
// maintenance use `standby`, else it may not be one however little it does; then each rule that
// says it does more than walk refuses it with its own word, on it and on a package that runs before
// it; and each page it may end on is one the return-home package knows, or one `navigation.json`
// leads home from.
//
// A synthetic `neutral` game, server `test`, 16x9: page `home` is told by a blue first pixel,
// `rest` by a red one, `side` by a green one, `lost` by a yellow one. The standby package goes from
// `home` to `rest`; the return-home package from `rest` to `home`. Every name is made up.

use super::tests::admission_deadline;
use super::*;
use crate::codes::StandbyProblem;
use actingcommand_contract::{
    MaintenanceUse, StandardPackCatalog, StandardPackNavigation, StandardPackPages,
    StandardPackRegistry, StandardPackSchedule, parse_standard_pack_catalog_alone,
    parse_standard_pack_schedule,
};
use serde_json::{Value, json};

const LABEL: &str = "standby-test";
const STANDBY: &str = "neutral.test.standby";
const HOME: &str = "neutral.test.return_home";
const LAYER: &str = "neutral.test.layer";
const OTHER: &str = "neutral.test.other";

/// The package `package_id` whose one step goes from `from` to `to`, with `edit` made to its control
/// and its task before it is admitted.
fn package(
    package_id: &str,
    from: &str,
    to: &str,
    edit: impl FnOnce(&mut Value, &mut Value),
) -> PreparedContainedTask {
    let probe = |page: &str, expected: [u8; 3]| {
        json!({
            "id": format!("{page}_colour"),
            "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
            "expected": expected
        })
    };
    let colours = [
        ("home", [0, 0, 255]),
        ("rest", [255, 0, 0]),
        ("side", [0, 255, 0]),
        ("lost", [255, 255, 0]),
    ];
    let mut control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": package_id,
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": 16, "height": 9},
        "entry_task_id": "task",
        "capture_interval_ms": 10,
        "step_timeout_ms": 600,
        "timeout_ms": 8000,
        "max_steps": 2
    });
    let named = [from, to];
    let mut task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "locale": "en-US",
        "goal": "standby fixture",
        "coordinate_space": {"width": 16, "height": 9},
        "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
        "color_probes": colours
            .iter()
            .filter(|(page, _)| named.contains(page))
            .map(|(page, colour)| probe(page, *colour))
            .collect::<Vec<_>>(),
        "page_rules": named
            .iter()
            .map(|page| ((*page).to_owned(), json!({"required": [format!("{page}_colour")]})))
            .collect::<serde_json::Map<_, _>>(),
        "entry_page": from,
        "target_page": to,
        "operations": [{
            "id": "go",
            "from": from,
            "to": to,
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true,
            "retryable": false
        }]
    });
    edit(&mut control, &mut task);
    let entries = [
        ("control.json", control),
        (
            "resources/operations/resources.json",
            json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
        ),
        ("resources/operations/task/task.json", task),
    ]
    .into_iter()
    .map(|(path, value)| {
        (
            path.to_owned(),
            serde_json::to_vec_pretty(&value).expect("package JSON"),
        )
    })
    .collect();
    PreparedContainedTask::load_content_entries(LABEL, entries, None, admission_deadline())
        .unwrap_or_else(|error| panic!("{package_id}: admission refused the package: {error}"))
}

fn walking() -> PreparedContainedTask {
    package(STANDBY, "home", "rest", |_, _| {})
}

fn return_home() -> PreparedContainedTask {
    package(HOME, "rest", "home", |_, _| {})
}

/// The registry of a root that lists the four packages for `test`, `standby` registered with the use
/// `standby`, and the return-home package.
fn registry(standby: &[&str]) -> StandardPackRegistry {
    let mut maintenance = vec![json!({
        "package_id": HOME, "server": "test", "uses": ["return_home"]
    })];
    maintenance.extend(standby.iter().map(
        |package_id| json!({"package_id": package_id, "server": "test", "uses": ["standby"]}),
    ));
    let packs = [STANDBY, HOME, LAYER, OTHER]
        .iter()
        .map(|package_id| {
            json!({
                "package_id": package_id,
                "server": "test",
                "entry_task_id": "task",
                "path": format!("packs/{package_id}"),
                "file_count": 3,
                "byte_count": 64
            })
        })
        .collect::<Vec<_>>();
    let bundle = json!({
        "schema_version": "actingcommand.bundle.v4",
        "game": "neutral",
        "packs": packs,
        "maintenance": maintenance
    });
    StandardPackRegistry::from_bundle_bytes(
        &serde_json::to_vec(&bundle).expect("bundle JSON"),
        "neutral",
    )
    .expect("the bundle reads")
}

/// A refusal's word, the package it is about, its page and its pool.
type Judged = Option<(StandbyProblem, String, Option<String>, Option<String>)>;

/// A change made to an admitted package.
type Change<'a> = &'a dyn Fn(&mut PreparedContainedTask);

/// What a root holds beside its registry.
#[derive(Default)]
struct Files {
    pages: Option<StandardPackPages>,
    navigation: Option<StandardPackNavigation>,
    schedule: Option<StandardPackSchedule>,
    catalog: Option<StandardPackCatalog>,
}

/// A root whose `pack-catalog.json`, of the version `version`, holds the entries `packs`.
fn cataloged(version: &str, packs: Value) -> Files {
    let document = json!({
        "schema_version": format!("actingcommand.pack-catalog.{version}"),
        "game": "neutral",
        "packs": packs
    });
    Files {
        catalog: Some(
            parse_standard_pack_catalog_alone(
                &serde_json::to_vec(&document).expect("catalog JSON"),
                "neutral",
            )
            .expect("the catalog reads"),
        ),
        ..Files::default()
    }
}

/// A root whose `schedule.json` holds the rules `rules`.
fn scheduled(rules: Value) -> Files {
    let document = json!({
        "schema_version": "actingcommand.schedule.v1",
        "rules": rules,
        "pools": [{"id": "neutral.pool"}]
    });
    Files {
        schedule: Some(
            parse_standard_pack_schedule(&serde_json::to_vec(&document).expect("schedule JSON"))
                .expect("the schedule reads"),
        ),
        ..Files::default()
    }
}

/// The judgement of `package` behind `layers`, in a root that registers it and holds `files`.
fn judged(
    package: &PreparedContainedTask,
    layers: &[PreparedContainedTask],
    files: &Files,
) -> Judged {
    let home = return_home();
    let registry = registry(&[STANDBY]);
    package
        .standby_refusal(
            layers,
            &StandbyRoot {
                server: "test",
                registry: &registry,
                pages: files.pages.as_ref(),
                navigation: files.navigation.as_ref(),
                schedule: files.schedule.as_ref(),
                catalog: files.catalog.as_ref(),
                return_home: Some(&home),
            },
        )
        .map(|refusal| {
            (
                refusal.problem,
                refusal.package_id,
                refusal.page_id,
                refusal.pool_id,
            )
        })
}

fn word(problem: StandbyProblem) -> Judged {
    Some((problem, STANDBY.to_owned(), None, None))
}

// The registration comes first: a package that only walks and is not registered may not be one, nor
// one the root lists for no server of the instance; registered, the same package may, and so may
// several of one server. A registered package that breaks a rule of its own is refused by the
// bundle's own check too (`use_incompatibility`).
#[test]
fn sb_k1_only_a_registered_package_that_only_walks_may_be_one() {
    let walking = walking();
    assert_eq!(judged(&walking, &[], &Files::default()), None);

    let home = return_home();
    let unregistered = registry(&[]);
    let root = StandbyRoot {
        server: "test",
        registry: &unregistered,
        pages: None,
        navigation: None,
        schedule: None,
        catalog: None,
        return_home: Some(&home),
    };
    assert_eq!(
        walking
            .standby_refusal(&[], &root)
            .map(|refusal| refusal.problem),
        Some(StandbyProblem::NotRegistered),
        "a package that only walks, not registered"
    );
    let several = registry(&[STANDBY, OTHER]);
    assert_eq!(
        several.standby_packages("test").collect::<Vec<_>>(),
        [OTHER, STANDBY],
        "a server may have several"
    );
    let asked = |server: &str, package_id: &str| {
        standby_registration_refusal(&several, server, package_id).map(|refusal| refusal.problem)
    };
    assert_eq!(asked("test", STANDBY), None);
    assert_eq!(
        asked("elsewhere", STANDBY),
        Some(StandbyProblem::OtherServer)
    );
    assert_eq!(
        asked("test", "neutral.test.absent"),
        Some(StandbyProblem::NotInstalled)
    );
    assert_eq!(
        walking
            .package_descriptor()
            .use_incompatibility(MaintenanceUse::Standby),
        None
    );
}

// Each rule of the package's own refuses with a word of its own, a counted press whatever its count
// is read from. What a run the host starts itself is refused for keeps its word here, each in the
// vocabulary.
#[test]
fn sb_k1_each_rule_a_package_breaks_has_its_own_word() {
    let operation = |member: &str, value: Value| {
        let mut operation = json!({"id": "go", "from": "home", "to": "rest"});
        operation[member] = value;
        vec![serde_json::from_value::<TaskOperation>(operation).expect("an operation")]
    };
    let changed = |change: Change<'_>| {
        let mut package = walking();
        change(&mut package);
        judged(&package, &[], &Files::default())
    };
    let cases: [(StandbyProblem, Change<'_>); 16] = [
        (StandbyProblem::StoreUpdate, &|package| {
            package.control.store_update = Some(actingcommand_contract::StoreUpdateDeclaration {
                store_application_id: "neutral.store".to_owned(),
                store_operations: Vec::new(),
            });
        }),
        (StandbyProblem::ResourceReadings, &|package| {
            package.program.resource_readings = Some(Vec::new());
        }),
        (StandbyProblem::ResourceAdjustments, &|package| {
            package.program.resource_adjustments = Some(Vec::new());
        }),
        (StandbyProblem::ResourceBookings, &|package| {
            package.program.resource_bookings = Some(Vec::new());
        }),
        (StandbyProblem::LinearLoop, &|package| {
            package.program.linear_loop = Some(
                serde_json::from_value(json!({
                    "first": "go", "last": "go", "rounds": {"at_most": 2}, "round_ms": 1000
                }))
                .expect("a loop"),
            );
        }),
        (StandbyProblem::LinearAgain, &|package| {
            package.program.again = Some(
                serde_json::from_value(json!({
                    "first": "go", "last": "go", "at_most": 2, "settle_ms": 100
                }))
                .expect("a block gone through again"),
            );
        }),
        (StandbyProblem::PressesMaximum, &|package| {
            package.program.operations = operation("presses", json!({"maximum": true}));
        }),
        (StandbyProblem::ExternalStep, &|package| {
            package.program.operations =
                operation("external", json!({"runner": "neutral", "max_ms": 1000}));
        }),
        (StandbyProblem::FieldLists, &|package| {
            package.program.field_lists = serde_json::from_value(json!([])).expect("field lists");
        }),
        (StandbyProblem::PostAdmissionOcr, &|package| {
            package.post_admission_fields = Some(PreparedOcrFields {
                declaration: serde_json::from_value(json!({
                    "mode": "fields_v1", "page_ids": ["rest"], "fields": [],
                    "limits": {"max_frames": 1, "max_items": 1, "max_string_bytes": 1,
                               "max_total_bytes": 1, "max_truth_entries": 1},
                    "outcome_key": "read"
                }))
                .expect("a fields declaration"),
                dictionaries: BTreeMap::new(),
            });
        }),
        (StandbyProblem::DesignatedOperation, &|package| {
            package.scheduling_outcome = Some(
                serde_json::from_value(json!({
                    "designated_operation": "go",
                    "mappings": [{"outcome_key": "done",
                                  "effect": "designated_effect_completed",
                                  "terminal_pages": ["rest"]}]
                }))
                .expect("a scheduling outcome"),
            );
        }),
        (StandbyProblem::ApplicationEffect, &|package| {
            package.program.operations = operation("application", json!({"action": "restart"}));
        }),
        (StandbyProblem::Irreversible, &|package| {
            package.control.provides = serde_json::from_value(json!([{
                "capability": "cap_x", "irreversible": true,
                "parameters": [{"name": "param_p", "options": ["opt_1"], "default": "opt_1"}]
            }]))
            .expect("provides");
        }),
        (StandbyProblem::Presses, &|package| {
            package.program.operations = operation("presses", json!(3));
        }),
        // A count read from a variable, whose default a run the host starts itself presses.
        (StandbyProblem::Presses, &|package| {
            package.program.operations = operation(
                "presses",
                json!({"fact_key": "session.dispatch.parameter.times", "minus": 1}),
            );
        }),
        (StandbyProblem::SelectStep, &|package| {
            package.program.operations = operation(
                "select",
                json!({"layout_id": "choices", "policy": {"path": "policies/choices.json"}}),
            );
        }),
    ];
    for (problem, change) in cases {
        assert_eq!(changed(change), word(problem), "{problem}");
    }
    // The words a host run is refused by are this vocabulary's too, so none falls to the general
    // one; the list reading's step is not built here.
    for refused in [
        STORE_UPDATE,
        list_reading::READ_LIST_MEMBER,
        linear_loop::LINEAR_LOOP,
        linear_again::LINEAR_AGAIN,
        linear::PRESSES_MAXIMUM,
        external_step::EXTERNAL_STEP,
        field_list::FIELD_LISTS_MEMBER,
    ] {
        assert!(
            StandbyProblem::ALL
                .iter()
                .any(|problem| problem.as_str() == refused),
            "{refused}"
        );
    }
    // Its run may begin on `rest`, so admission asks a mapping of that end without the effect too.
    let doing = package(STANDBY, "home", "rest", |_, task| {
        task["scheduling_outcome"] = json!({
            "designated_operation": "go",
            "mappings": [
                {"outcome_key": "done", "effect": "designated_effect_completed",
                 "terminal_pages": ["rest"]},
                {"outcome_key": "there_already", "effect": "no_designated_effect",
                 "terminal_pages": ["rest"]}
            ]
        });
    });
    assert_eq!(
        doing
            .package_descriptor()
            .use_incompatibility(MaintenanceUse::Standby),
        Some("designated_operation"),
        "the bundle's check refuses a registered package that does something"
    );
}

// What the root registers a run consumes refuses the package, from a rule of `schedule.json` or an
// entry of `pack-catalog.json`, naming the pool; and a package that runs before it is held to the
// same rules, the refusal naming that package. The return-home package among the layers is not.
#[test]
fn sb_k1_a_registered_consumption_and_a_layer_that_does_something_are_refused() {
    let consuming = |package_id: &str| {
        cataloged(
            "v1",
            json!([{"package_id": package_id, "consumes": [{"pool_id": "neutral.pool"}],
                    "produces": []}]),
        )
    };
    let by_rule = scheduled(json!([
        {"id": "rule.one", "package_id": STANDBY,
         "consumes": [{"pool_id": "neutral.pool", "amount": 1}]}
    ]));
    let pool = Some("neutral.pool".to_owned());
    let expected = |package_id: &str| {
        Some((
            StandbyProblem::ConsumesPool,
            package_id.to_owned(),
            None,
            pool.clone(),
        ))
    };
    let walking = walking();
    assert_eq!(
        judged(&walking, &[], &consuming(STANDBY)),
        expected(STANDBY)
    );
    assert_eq!(judged(&walking, &[], &by_rule), expected(STANDBY));
    assert_eq!(judged(&walking, &[], &consuming(OTHER)), None);

    let layer = package(LAYER, "side", "home", |_, _| {});
    assert_eq!(
        judged(&walking, std::slice::from_ref(&layer), &consuming(LAYER)),
        expected(LAYER)
    );
    let mut launching = layer;
    launching.program.operations = vec![
        serde_json::from_value(json!({
            "id": "launch", "from": "side", "to": "home", "application": {"action": "launch"}
        }))
        .expect("an operation"),
    ];
    assert_eq!(
        judged(&walking, &[launching], &Files::default()),
        Some((
            StandbyProblem::ApplicationEffect,
            LAYER.to_owned(),
            None,
            None
        ))
    );
    assert_eq!(
        judged(&walking, &[return_home()], &consuming(HOME)),
        None,
        "the return-home package is what an idle instance runs today"
    );
}

// A business package registered as a standby package by mistake is refused although nothing it
// declares itself says so. What the root registers a run produces, a claim that consumes nothing,
// refuses it from either file, naming the pool. So does every rule that runs it as business: one
// with a value, a later step of a chain, whose consumption stands at its head alone, and a value
// its entry of a version 2 `pack-catalog.json` gives it. A rule that declares itself maintenance
// and one of another package do not. A package that runs before it is held to both.
#[test]
fn sb_k1_a_registered_production_and_a_business_rule_are_refused() {
    let walking = walking();
    let pool = Some("neutral.pool".to_owned());
    for (files, from) in [
        (
            cataloged(
                "v1",
                json!([{"package_id": STANDBY, "consumes": [],
                        "produces": [{"pool_id": "neutral.pool"}]}]),
            ),
            "pack-catalog.json",
        ),
        (
            scheduled(json!([
                {"id": "rule.one", "package_id": STANDBY,
                 "produces": [{"pool_id": "neutral.pool", "amount": 1}]}
            ])),
            "schedule.json",
        ),
    ] {
        assert_eq!(
            judged(&walking, &[], &files),
            Some((
                StandbyProblem::ProducesPool,
                STANDBY.to_owned(),
                None,
                pool.clone()
            )),
            "{from}"
        );
    }

    let valued = scheduled(json!([
        {"id": "rule.one", "package_id": STANDBY, "fixed_value_milli": 1000}
    ]));
    let later_step = scheduled(json!([
        {"id": "rule.head", "package_id": OTHER, "fixed_value_milli": 1000,
         "consumes": [{"pool_id": "neutral.pool", "amount": 1}]},
        {"id": "rule.step", "package_id": STANDBY,
         "trigger": {"kind": "dependency_completed", "task_id": "rule.head",
                     "terminal_states": ["succeeded"], "since_own_run": true}}
    ]));
    let valued_entry = cataloged(
        "v2",
        json!([{"package_id": STANDBY, "consumes": [], "produces": [],
                "value": {"milli": 1000}}]),
    );
    for (files, what) in [
        (valued, "a rule with a value"),
        (later_step, "a later step of a chain"),
        (valued_entry, "an entry with a value"),
    ] {
        assert_eq!(
            judged(&walking, &[], &files),
            word(StandbyProblem::BusinessRule),
            "{what}"
        );
    }
    for (rules, what) in [
        (
            json!([{"id": "rule.one", "package_id": STANDBY, "maintenance": true}]),
            "a maintenance rule",
        ),
        (
            json!([{"id": "rule.one", "package_id": OTHER, "fixed_value_milli": 1000}]),
            "another package's rule",
        ),
    ] {
        assert_eq!(judged(&walking, &[], &scheduled(rules)), None, "{what}");
    }

    let layer = package(LAYER, "side", "home", |_, _| {});
    let layer_rule = scheduled(json!([{"id": "rule.one", "package_id": LAYER}]));
    assert_eq!(
        judged(&walking, &[layer], &layer_rule),
        Some((StandbyProblem::BusinessRule, LAYER.to_owned(), None, None))
    );
}

// Every page the package may end on: with several ends each is asked, and the first no work gets
// home from is named with what is missing: a page neither the return-home package nor `pages.json`
// knows, no `navigation.json`, no route in it. A route over the server's packages leads home. A
// package that ends wherever its screen stays the same has no end to judge.
#[test]
fn sb_k1_every_page_it_may_end_on_leads_home() {
    let ends = |pages: &[&str]| {
        let mut package = walking();
        package.scheduling_outcome = Some(
            serde_json::from_value(json!({"mappings": [{
                "outcome_key": "left", "effect": "no_designated_effect", "terminal_pages": pages
            }]}))
            .expect("a scheduling outcome"),
        );
        package
    };
    let pages = serde_json::from_value::<StandardPackPages>(json!({
        "schema_version": "actingcommand.pages.v1",
        "game": "neutral",
        "features": [OTHER],
        "pages": [{"id": "home", "kind": "page"}, {"id": "side", "kind": "page"}]
    }))
    .expect("a page list");
    let navigation = |edges: Value| {
        serde_json::from_value::<StandardPackNavigation>(json!({
            "schema_version": "actingcommand.navigation.v1",
            "game": "neutral",
            "edges": edges,
            "recovery_chain": []
        }))
        .expect("navigation data")
    };
    let stuck = |problem, page: &str| {
        Some((
            problem,
            STANDBY.to_owned(),
            Some(page.to_owned()),
            None::<String>,
        ))
    };
    let known = ends(&["rest", "home"]);
    assert_eq!(
        judged(&known, &[], &Files::default()),
        None,
        "two ends, both pages of the return-home package"
    );
    let side = ends(&["rest", "side"]);
    assert_eq!(
        judged(&side, &[], &Files::default()),
        stuck(StandbyProblem::EndPageUnlisted, "side")
    );
    let mut files = Files {
        pages: Some(pages),
        ..Files::default()
    };
    assert_eq!(
        judged(&side, &[], &files),
        stuck(StandbyProblem::NavigationMissing, "side")
    );
    files.navigation = Some(navigation(json!([
        {"from": "home", "to": "side", "package_id": OTHER}
    ])));
    assert_eq!(
        judged(&side, &[], &files),
        stuck(StandbyProblem::RouteMissing, "side"),
        "an edge the other way"
    );
    files.navigation = Some(navigation(json!([
        {"from": "side", "to": "home", "package_id": OTHER}
    ])));
    assert_eq!(judged(&side, &[], &files), None, "a route home");

    let mut endless = walking();
    endless.program.target_page = None;
    assert_eq!(
        judged(&endless, &[], &Files::default()),
        word(StandbyProblem::EndPageUnknown)
    );

    let registry = registry(&[STANDBY]);
    assert_eq!(
        walking()
            .standby_refusal(
                &[],
                &StandbyRoot {
                    server: "test",
                    registry: &registry,
                    pages: None,
                    navigation: None,
                    schedule: None,
                    catalog: None,
                    return_home: None,
                },
            )
            .map(|refusal| refusal.problem),
        Some(StandbyProblem::ReturnHomeUndeclared)
    );
}

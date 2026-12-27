// SPDX-License-Identifier: AGPL-3.0-only

//! ROUT-L RL-1c (#411): neutral standard-pack game root fixtures shared by actingd's and
//! actingctl's composer-mode tests: rules, a `schedule.json` and a bundle index v4, built from the
//! scheduling examples' catalog-a as runtime-host's `gate_rl1b` builds them. And for the tests that
//! dispatch what they compose: a valued pool, rules that produce into it, and a package that runs.

// Each test target that includes this file uses its own part of it.
#![allow(dead_code)]

use serde_json::{Value, json};
use std::fs;
use std::path::Path;

fn parse(text: &str) -> Value {
    serde_json::from_str(text).expect("fixture JSON")
}

/// Removes every `scope` member at any depth: `schedule.json` names no instance.
fn strip_scopes(value: &mut Value) {
    match value {
        Value::Object(members) => {
            members.shift_remove("scope");
            for (_, member) in members.iter_mut() {
                strip_scopes(member);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(strip_scopes),
        _ => {}
    }
}

/// catalog-a's task as the rule `id` of `package_id`: no scope, entrypoint, procedure or instance
/// override, no yield point, no product, and a feedback stop at a far clock time. Its trigger
/// reads the clock and the realistic fact `resource.primary` in its instance's scope, or the
/// clock only when `clock_only`.
pub fn rule(id: &str, package_id: &str, clock_only: bool) -> Value {
    let tasks = parse(include_str!(
        "../../contracts/scheduling/examples/catalog-a/tasks.json"
    ));
    let mut rule = tasks["tasks"][0].clone();
    strip_scopes(&mut rule);
    let fields = rule.as_object_mut().expect("a task object");
    for member in ["entrypoint", "procedure_ref", "instance_overrides"] {
        fields.shift_remove(member);
    }
    fields.insert("id".to_owned(), json!(id));
    fields.insert("package_id".to_owned(), json!(package_id));
    fields.insert("priority".to_owned(), json!(100));
    fields.insert("yield_points".to_owned(), json!([]));
    fields.insert("produces".to_owned(), json!([]));
    fields.insert(
        "feedback_stop".to_owned(),
        json!({
            "kind": "clock",
            "schedule": {
                "kind": "at",
                "clock_source": {
                    "kind": "server",
                    "timezone_id": "etc/utc",
                    "utc_offset_minutes": 0,
                    "dst_offset_minutes": 0,
                    "maintenance_drift_ms": 0
                },
                "at_ms": 4_102_444_800_000_u64
            }
        }),
    );
    if clock_only {
        let clock = rule["trigger"]["predicates"][0].clone();
        assert_eq!(clock["kind"], json!("clock"), "catalog-a's first predicate");
        rule["trigger"] = clock;
    }
    rule
}

/// A game's `schedule.json`: `rules`, no pool, catalog-a's profiles without goals, no event.
pub fn schedule(rules: &[Value]) -> Value {
    let activity = parse(include_str!(
        "../../contracts/scheduling/examples/catalog-a/activity.json"
    ));
    let profiles = activity["profiles"]
        .as_array()
        .expect("profiles")
        .iter()
        .map(|profile| {
            let mut profile = profile.clone();
            strip_scopes(&mut profile);
            profile["goals"] = json!([]);
            profile
        })
        .collect::<Vec<_>>();
    json!({
        "schema_version": "actingcommand.schedule.v1",
        "requires": [],
        "rules": rules,
        "pools": [],
        "activity": profiles,
        "timeline": [],
        "held": []
    })
}

/// catalog-a's pool as the pool `id` of `server`, with a valuation (as `gate_rl1b` gives its own):
/// a composed rule is dispatched only for a known positive net benefit, which a rule that produces
/// into this pool has.
pub fn pool(id: &str, server: &str) -> Value {
    let pools = parse(include_str!(
        "../../contracts/scheduling/examples/catalog-a/pools.json"
    ));
    let mut pool = pools["pools"][0].clone();
    strip_scopes(&mut pool);
    pool["id"] = json!(id);
    pool["server"] = json!(server);
    pool["valuation"] =
        json!({"name": "Fixture", "unit": "unit", "scale": 1, "base_weight_milli": 1000});
    pool
}

/// `rule` with catalog-a's product: one unit of `pool` a run.
pub fn producing(mut rule: Value, pool: &str) -> Value {
    let tasks = parse(include_str!(
        "../../contracts/scheduling/examples/catalog-a/tasks.json"
    ));
    let mut produces = tasks["tasks"][0]["produces"].clone();
    produces[0]["pool_id"] = json!(pool);
    rule["produces"] = produces;
    rule
}

/// [`schedule`] of `rules` with `pools` and one activity profile, catalog-a's first (its window
/// 08:00 to 22:00 UTC).
pub fn schedule_with_pools(rules: &[Value], pools: &[Value]) -> Value {
    let mut document = schedule(rules);
    document["pools"] = json!(pools);
    document["activity"] = json!([document["activity"][0].clone()]);
    document
}

/// Writes a package that runs, at `directory` as the standard packs place one (a source package
/// directory, compiled as it is read): one click from the page `home` (the screen's first pixel
/// red) to `terminal` (blue), on a screen of `resolution`, for `game` and `server`.
pub fn write_route_package(
    directory: &Path,
    package_id: &str,
    (game, server): (&str, &str),
    (width, height): (u32, u32),
) {
    let probe = |page: &str, expected: [u8; 3]| {
        json!({
            "id": format!("first_{page}"),
            "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
            "expected": expected
        })
    };
    write_json(
        &directory.join("control.json"),
        &json!({
            "schema_version": "Lab-1y.control.v2",
            "package_id": package_id,
            "execution_mode": "navigable_route",
            "game": game,
            "server": server,
            "resolution": {"width": width, "height": height},
            "entry_task_id": "task",
            "capture_interval_ms": 50,
            "step_timeout_ms": 50,
            "timeout_ms": 10_000,
            "max_steps": 2
        }),
    );
    write_json(
        &directory.join("resources/operations/resources.json"),
        &json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
    );
    write_json(
        &directory.join("resources/operations/task/task.json"),
        &json!({
            "schema_version": "0.9",
            "task_id": "task",
            "game": game,
            "server_scope": [server],
            "locale": "en-US",
            "goal": "composed rule fixture",
            "coordinate_space": {"width": width, "height": height},
            "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
            "color_probes": [probe("home", [255, 0, 0]), probe("terminal", [0, 0, 255])],
            "page_rules": {
                "home": {"required": ["first_home"]},
                "terminal": {"required": ["first_terminal"]}
            },
            "entry_page": "home",
            "target_page": "terminal",
            "operations": [{
                "id": "open_terminal",
                "from": "home",
                "to": "terminal",
                "click": {"kind": "point", "x": 1, "y": 0},
                "unguarded_trusted_coordinate": true,
                "retryable": false
            }]
        }),
    );
}

/// A bundle index v4 of `game` registering `packages` on `server`.
pub fn bundle(game: &str, server: &str, packages: &[&str]) -> Value {
    json!({
        "schema_version": "actingcommand.bundle.v4",
        "game": game,
        "packs": packages
            .iter()
            .map(|package_id| json!({
                "package_id": package_id,
                "server": server,
                "entry_task_id": "task",
                "path": format!("packs/{package_id}"),
                "file_count": 1,
                "byte_count": 64
            }))
            .collect::<Vec<_>>()
    })
}

/// Writes `value` at `path`, its folders first.
pub fn write_json(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().expect("a parent folder")).expect("create the folder");
    fs::write(path, serde_json::to_vec_pretty(value).expect("JSON bytes")).expect("write a file");
}

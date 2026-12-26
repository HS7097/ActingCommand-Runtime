// SPDX-License-Identifier: AGPL-3.0-only

//! POOL-VIEW (the coordinator's ruling P7, its test T5): the Lab's row `pools` answers the view
//! the Runtime answered, as it is; within a caller's budget (MCP's) the answer is cut, its last
//! pools first, the fewest that make it fit, and marked `pools_truncated: true` with `pools_total`
//! still every pool; nothing goes to the caller's export, so the export directory holds no new
//! file, where a read that exports would have written one. Made-up pools and numbers; no Runtime,
//! no device.
//!
//! Workflow #522 BOOK-B5-1 (the coordinator's rulings of 12-26 on B5): the row asks what the
//! application's resource book says only of a Runtime whose manifest declares `runtime-client` 39, on
//! the runtime client's scripted Runtime. BOOK-B5-2 (the same rulings): the rows `goals`, `goals
//! get` and `targets` put what it says of the pools their answers name beside those answers.

use crate::budget::{self, Budget};
use crate::codes::ActingctlCode;
use crate::core_ops;
use crate::core_reads::Params;
use crate::front;
use crate::pools::{self, PoolsRead, TRUNCATED};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    GoalDeclarationRead, GoalDeclarationState, GoalEntryType, GoalResourceState, GoalView,
    GoalViewEntry, IdentifierIssuer, NotTargetableResource, OwnerEpoch, PoolBookState,
    PoolCapacitySource, PoolReadingSource, PoolView, PoolViewBook, PoolViewCapacity, PoolViewRow,
    ResourceTargetObservation, ResourceTargetView, ResourceTargetsRejectionReason,
    RuntimeControlPlaneStatus, RuntimeErrorCode, RuntimeErrorProjection, RuntimeInstanceStatus,
    RuntimeOperation, RuntimeReceiptState, RuntimeResult, TargetableResource,
};
use actingcommand_runtime_client::RuntimeClient;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedRuntime,
};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

/// The pool `pool.fixture_<index>`, read from its fact, of constant capacity 100.
fn row(index: usize) -> PoolViewRow {
    PoolViewRow {
        pool: format!("pool.fixture_{index:02}"),
        source: PoolReadingSource::Fact,
        fact_key: Some(format!("resource.fixture_{index:02}")),
        current: Some(i64::try_from(index).expect("a small index")),
        observed_at_unix_ms: Some(1_000),
        fresh_until_unix_ms: Some(61_000),
        pending: None,
        capacity: PoolViewCapacity {
            source: PoolCapacitySource::Constant,
            fact_key: None,
            value: Some(100),
            pending: None,
        },
        regenerating: None,
        valuation_name: None,
        valuation_unit: None,
        names: None,
        book: None,
    }
}

/// A view of `count` pools, as the Runtime answers it.
fn view(count: usize) -> PoolView {
    PoolView {
        instance_alias: "fixture-instance-a".to_owned(),
        read_at_unix_ms: 1_000_000,
        as_of_ledger_position: 42,
        catalog_hash: Some(format!("sha256:{}", "c".repeat(64))),
        pools: (0..count).map(row).collect(),
        pools_total: u32::try_from(count).expect("a small count"),
        book_in_use: None,
    }
}

/// A read of `view` that has nothing to warn of.
fn read_of(view: PoolView) -> PoolsRead {
    PoolsRead {
        view,
        unlearnt: None,
    }
}

/// The number of entries in `directory`.
fn files_in(directory: &TempDir) -> usize {
    fs::read_dir(directory.path())
        .expect("the export directory")
        .count()
}

// T5. A view of 40 pools: without a budget (the command line, `serve --stdio`) and within one it
// fits, the answer is the view as answered, member for member. Within a budget of a fifth of it,
// the answer is cut: it fits; it is marked `pools_truncated: true`; `pools_total` is still 40; its
// pools are the view's first ones in their order, the fewest cut (one more would not fit); every
// other member is the view's. The writer the caller gave was never called: its directory holds no
// file, where the reads that export (`budget::exported`) write the same answer there through it.
#[test]
fn pool_view_t5_the_lab_answers_the_view_cuts_it_to_a_budget_and_writes_no_file() {
    let read = read_of(view(40));
    let whole = serde_json::to_value(&read.view).expect("the view encodes");
    assert_eq!(
        pools::within_budget(&read, None).expect("the answer"),
        whole
    );

    let exports = TempDir::new().expect("tempdir");
    let write = |sha256: &str, extension: &str, bytes: &[u8]| -> Result<Value, Outcome> {
        let name = format!("{}.{extension}", sha256.trim_start_matches("sha256:"));
        let path = exports.path().join(name);
        fs::write(&path, bytes).expect("write an export");
        Ok(json!({"path": path.display().to_string(), "sha256": sha256, "size": bytes.len()}))
    };
    let roomy = |answer: &Value| answer.to_string().len() <= 1_000_000;
    let budget = Budget::new(&roomy).with_export(&write);
    assert_eq!(
        pools::within_budget(&read, Some(&budget)).expect("the answer"),
        whole
    );

    let limit = whole.to_string().len() / 5;
    let tight = |answer: &Value| answer.to_string().len() <= limit;
    let budget = Budget::new(&tight).with_export(&write);
    let cut = pools::within_budget(&read, Some(&budget)).expect("the answer");
    assert!(tight(&cut), "{} > {limit}", cut.to_string().len());
    assert_eq!(cut[TRUNCATED], json!(true));
    assert_eq!(cut["pools_total"], json!(40));
    let every = whole["pools"].as_array().expect("the view's pools");
    let kept = cut["pools"].as_array().expect("the answer's pools");
    assert!(
        !kept.is_empty() && kept.len() < every.len(),
        "{}",
        kept.len()
    );
    assert_eq!(kept.as_slice(), &every[..kept.len()]);
    let mut one_more = cut.clone();
    one_more["pools"] = Value::Array(every[..=kept.len()].to_vec());
    assert!(!tight(&one_more), "the fewest pools are cut");
    for member in [
        "instance_alias",
        "read_at_unix_ms",
        "as_of_ledger_position",
        "catalog_hash",
    ] {
        assert_eq!(cut[member], whole[member], "{member}");
    }
    assert_eq!(files_in(&exports), 0, "nothing is written to the export");

    let exported = budget::exported(whole.clone(), &["instance_alias"], Some(&budget))
        .expect("the export a read that exports makes");
    assert!(exported.exported.is_some());
    assert_eq!(files_in(&exports), 1, "the writer writes when it is called");
}

/// The view of two pools a Runtime answers, with the book it was asked for (`asked`) or without.
fn answered(asked: bool) -> PoolView {
    let mut view = view(2);
    if asked {
        view.book_in_use = Some(true);
        view.pools[1].book = Some(PoolViewBook {
            state: PoolBookState::InForce,
            current: Some(4),
            unconfirmed_gain: true,
            base_observed_at_unix_ms: Some(1_000),
            as_of_unix_ms: 2_000,
            runs: Some(3),
            stopped_by: None,
        });
    }
    view
}

// pools_b1. The program root decides how the view is asked. A manifest that declares `runtime-client`
// up to 39: the request carries `with_book`, and the answer is the Runtime's, `book_in_use` and the
// pool's `book` in it. One that declares up to 38, and no manifest in the root: the request is the one
// of before, member for member, and so is the answer, nothing warned of. A manifest that is no JSON,
// and no root found: the request and the view of before too, and the answer says why the book was not
// asked for as its one warning, which a cut to a budget keeps.
#[test]
fn pools_b1_the_book_is_asked_only_of_a_runtime_that_answers_it() {
    let temp = TempDir::new().expect("tempdir");
    let declaring = |max: u64| {
        json!({"interfaces": {
            "schema_version": "actingcommand.component-interfaces.v1",
            "speaks": {"runtime-client": [18, max]}
        }})
        .to_string()
    };
    let root = |name: &str, manifest: Option<String>| {
        let root = temp.path().join(name);
        fs::create_dir_all(root.join("runtime")).expect("the runtime folder");
        if let Some(manifest) = manifest {
            fs::write(root.join("runtime").join("BUILD-MANIFEST.json"), manifest)
                .expect("a manifest");
        }
        root
    };
    for (case, root, asks, warned) in [
        ("39", Ok(root("up-to-39", Some(declaring(39)))), true, None),
        ("38", Ok(root("up-to-38", Some(declaring(38)))), false, None),
        ("no manifest", Ok(root("bare", None)), false, None),
        (
            "no JSON",
            Ok(root("no-json", Some("{".to_owned()))),
            false,
            Some("install_build_manifest_unreadable"),
        ),
        (
            "no root",
            Err(Outcome::new(ActingctlCode::InstallRootUnresolved)),
            false,
            Some("install_root_unresolved"),
        ),
    ] {
        let state = TempDir::new().expect("tempdir");
        let runtime = ScriptedRuntime::start(state.path(), move |_| {
            vec![ScriptedConnection::new().request(move |request| {
                ScriptedAnswer::completed(
                    request,
                    RuntimeResult::PoolViewed {
                        view: Box::new(answered(asks)),
                    },
                )
            })]
        });
        let client = RuntimeClient::connect(front::client_config(state.path()))
            .expect("connect to the scripted Runtime");
        let read = pools::read(&client, "fixture-instance-a", root)
            .unwrap_or_else(|error| panic!("{case}: the view: {error:?}"));
        drop(client);

        let record = runtime.finish();
        assert!(record.unscripted.is_empty(), "{case}");
        let sent = record.connections[0]
            .requests
            .iter()
            .map(|request| request.operation())
            .filter(|operation| matches!(operation, RuntimeOperation::PoolView { .. }))
            .map(|operation| serde_json::to_value(operation).expect("the request encodes"))
            .collect::<Vec<_>>();
        let mut expected =
            json!({"operation": "pool_view", "instance_alias": "fixture-instance-a"});
        if asks {
            expected["with_book"] = json!(true);
        }
        assert_eq!(sent, [expected], "{case}");

        let answer = pools::within_budget(&read, None).expect("the answer");
        let mut view = answer.clone();
        let warnings = view
            .as_object_mut()
            .and_then(|members| members.remove("warnings"));
        assert_eq!(
            view,
            serde_json::to_value(answered(asks)).expect("the view encodes"),
            "{case}"
        );
        let codes = warnings.as_ref().map(|warnings| {
            warnings
                .as_array()
                .expect("a list of warnings")
                .iter()
                .map(|warning| warning["outcome"]["code"].clone())
                .collect::<Vec<_>>()
        });
        assert_eq!(codes, warned.map(|code| vec![json!(code)]), "{case}");

        let limit = answer.to_string().len() - 1;
        let tight = |answer: &Value| answer.to_string().len() <= limit;
        let cut = pools::within_budget(&read, Some(&Budget::new(&tight))).expect("the answer");
        assert!(tight(&cut), "{case}");
        assert_eq!(cut[TRUNCATED], json!(true), "{case}");
        assert_eq!(cut.get("warnings"), warnings.as_ref(), "{case}");
        assert_eq!(cut.get("book_in_use"), answer.get("book_in_use"), "{case}");
    }
}

// ---- BOOK-B5-2: `goals`, `goals get` and `targets` ----

/// The instance of the answers below.
const ALIAS: &str = "fixture-instance-a";

/// The Runtime's status, listing [`ALIAS`] alone.
fn status_of(owner_epoch: OwnerEpoch) -> RuntimeControlPlaneStatus {
    let instance_id = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_instance_id()
        .expect("an instance id")
        .transport();
    let instance = RuntimeInstanceStatus::new(ALIAS, instance_id, false, 0, false, false, false)
        .expect("an instance's status");
    RuntimeControlPlaneStatus::new(owner_epoch, vec![instance]).expect("the scripted status")
}

/// What an answer shows of a pool: `current`, read when [`row`]'s reading was.
fn observed(current: i64) -> ResourceTargetObservation {
    ResourceTargetObservation {
        current: Some(current),
        observed_at_unix_ms: Some(1_000),
        pending: None,
    }
}

/// The target view of an instance that can target the pools 0 and 1 and not the pool 2. The pool 1
/// read 2 when it was answered, one more than the pool view reads after it.
fn target_view() -> ResourceTargetView {
    let targetable = [0, 2]
        .into_iter()
        .enumerate()
        .map(|(index, current)| TargetableResource {
            resource: row(index).pool,
            fact_key: format!("resource.fixture_{index:02}"),
            producing_tasks: vec!["fixture.task".to_owned()],
            default_scale: Some(1),
            default_importance_milli: Some(1_000),
            scale_required: false,
            importance_required: false,
            observation: observed(current),
        })
        .collect();
    ResourceTargetView {
        instance_alias: ALIAS.to_owned(),
        policy_instance: ALIAS.to_owned(),
        evaluated_at_unix_ms: 900_000,
        as_of_ledger_position: 41,
        catalog_hash: Some(format!("sha256:{}", "c".repeat(64))),
        targetable,
        not_targetable: vec![NotTargetableResource {
            resource: row(2).pool,
            reason: ResourceTargetsRejectionReason::UnmappedTask,
        }],
        active: None,
        stale_schema: None,
    }
}

/// The goal page beside [`target_view`]: the resource entries `coins` on the pool 0 and `stock` on
/// the pool 1, and the variable `pick`, which names no pool.
fn goal_page() -> GoalView {
    let entry = |name: &str, index: usize, current: i64| {
        let mut entry = GoalViewEntry::new(name, GoalEntryType::Resource, true);
        entry.resource = Some(GoalResourceState {
            pool: row(index).pool,
            target_id: None,
            observation: Some(observed(current)),
            gap: None,
        });
        entry
    };
    GoalView {
        instance_alias: ALIAS.to_owned(),
        game_id: "neutral".to_owned(),
        version: 0,
        declaration: GoalDeclarationState {
            state: GoalDeclarationRead::Accepted,
            sha256: None,
            standard_pack_problem: None,
            json_pointer: None,
            path: None,
            io_kind: None,
        },
        entries: vec![
            entry("coins", 0, 0),
            entry("stock", 1, 2),
            GoalViewEntry::new("pick", GoalEntryType::Variable, false),
        ],
        orphans: Vec::new(),
        remedy_parameters: Vec::new(),
        other_targets: Vec::new(),
        targets: Box::new(target_view()),
    }
}

/// What the scripted Runtime does with the read after the answer.
#[derive(Clone)]
enum Second {
    /// None may come.
    Unasked,
    /// The pool view with the book.
    View(PoolView),
    /// A refusal.
    Refused,
}

/// What stands beside the answer the row gave before.
enum Beside {
    Nothing,
    /// This member, for an answer that names the pool 1.
    Member(&'static str, Value),
    /// This code as the one warning.
    Warning(&'static str),
}

/// The line of the row `name` with `params` over a Runtime scripted to answer the status, the
/// row's own read and `second`, `root` the program root as it was located; and the pool views the
/// Runtime was asked.
fn row_line(
    (name, params): (&str, &Value),
    root: Result<PathBuf, Outcome>,
    second: Second,
) -> (Value, Vec<Value>) {
    let state = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(state.path(), |owner_epoch| {
        let connection = ScriptedConnection::new()
            .request(move |request| {
                let status = status_of(owner_epoch);
                ScriptedAnswer::completed(request, RuntimeResult::Status { status })
            })
            .request(|request| {
                let result = match request.operation() {
                    RuntimeOperation::ResourceTargetView { .. } => {
                        RuntimeResult::ResourceTargetView {
                            view: Box::new(target_view()),
                        }
                    }
                    RuntimeOperation::GoalView { .. } => RuntimeResult::GoalViewed {
                        view: Box::new(goal_page()),
                    },
                    other => panic!("the row's own read, not {other:?}"),
                };
                ScriptedAnswer::completed(request, result)
            });
        vec![match second {
            Second::Unasked => connection,
            Second::View(view) => connection.request(move |request| {
                ScriptedAnswer::completed(
                    request,
                    RuntimeResult::PoolViewed {
                        view: Box::new(view),
                    },
                )
            }),
            Second::Refused => connection.request(|request| {
                let refusal = RuntimeErrorProjection::new(RuntimeErrorCode::LeaseBusy, false);
                ScriptedAnswer::failed(
                    request,
                    RuntimeReceiptState::Denied,
                    refusal.receipt_outcome(None, None),
                )
            }),
        }]
    });
    let client = RuntimeClient::connect(front::client_config(state.path()))
        .expect("connect to the scripted Runtime");
    let params = params.as_object().expect("parameters are an object");
    let params = Params::of(name, params);
    let answered = match name {
        "targets" => core_ops::targets_view(params, &client, root),
        "goals" => core_ops::goals_view(params, &client, root),
        _ => core_ops::goals_get(params, &client, root),
    };
    let exit = answered.unwrap_or_else(|refused| panic!("{name}: {:?}", refused.line));
    assert_eq!(exit.code, 0, "{name}");
    drop(client);
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "{name}");
    let views = record.connections[0]
        .requests
        .iter()
        .map(|request| request.operation())
        .filter(|operation| matches!(operation, RuntimeOperation::PoolView { .. }))
        .map(|operation| serde_json::to_value(operation).expect("the request encodes"))
        .collect();
    (exit.line.expect("the line encodes"), views)
}

// goals_b1. `targets`, `goals` and `goals get` answer as they did, and beside the answer what the
// resource book says of the pools it names. A Runtime of 38 is read once, and its answer is the view,
// the page or the entry alone. Of one of 39 the pool view is read after it, with the book. The pool 1,
// which the answers name, has a book: it stands beside them by its name, with that second read's own
// reading and times, though the answer's reading was another; the pool 3, which has one too and which
// no answer names, does not. `goals get` of an entry on another pool, a book in use without a row and
// the switch off (over a view that left pools out) give the line of 38, byte for byte; an entry that
// names no pool is not followed by a read. While the book is in use a named pool the view left out is
// said. When the second read is refused, and when no program root says which Runtime it is, the answer
// is whole and its one warning is why.
#[test]
fn goals_b1_the_books_of_the_pools_named_stand_beside_the_answer() {
    let temp = TempDir::new().expect("tempdir");
    let root = |max: u64| {
        let root = temp.path().join(format!("up-to-{max}"));
        fs::create_dir_all(root.join("runtime")).expect("the runtime folder");
        let manifest = json!({"interfaces": {
            "schema_version": "actingcommand.component-interfaces.v1",
            "speaks": {"runtime-client": [18, max]}
        }});
        fs::write(
            root.join("runtime").join("BUILD-MANIFEST.json"),
            manifest.to_string(),
        )
        .expect("a manifest");
        root
    };
    let (old, new) = (root(38), root(39));
    let viewed = |count: usize, in_use: bool| {
        let mut view = view(count);
        view.pools_total = 4;
        view.book_in_use = Some(in_use);
        view
    };
    let mut booked = viewed(4, true);
    let book = answered(true).pools[1].book;
    (booked.pools[1].book, booked.pools[3].book) = (book, book);
    let mut books = json!({});
    books[row(1).pool] = json!({
        "state": "in_force",
        "current": 4,
        "unconfirmed_gain": true,
        "base_observed_at_unix_ms": 1_000,
        "as_of_unix_ms": 2_000,
        "runs": 3,
        "reading": {
            "current": 1,
            "observed_at_unix_ms": 1_000,
            "read_at_unix_ms": 1_000_000
        }
    });
    let unlocated = Outcome::new(ActingctlCode::InstallRootUnresolved);
    let cases = [
        (
            "a book in use without a row",
            Ok(new.clone()),
            Second::View(viewed(4, true)),
            Beside::Nothing,
        ),
        (
            "the switch off",
            Ok(new.clone()),
            Second::View(viewed(1, false)),
            Beside::Nothing,
        ),
        (
            "a book",
            Ok(new.clone()),
            Second::View(booked),
            Beside::Member("pool_books", books),
        ),
        (
            "a view cut",
            Ok(new.clone()),
            Second::View(viewed(1, true)),
            Beside::Member("pool_books_truncated", json!(true)),
        ),
        (
            "a refusal",
            Ok(new),
            Second::Refused,
            Beside::Warning("lease_busy"),
        ),
        (
            "no root",
            Err(unlocated),
            Second::Unasked,
            Beside::Warning("install_root_unresolved"),
        ),
    ];

    let page = goal_page();
    let got = |index: usize| {
        json!({
            "instance_alias": ALIAS,
            "version": 0,
            "declaration": page.declaration,
            "entry": page.entries[index]
        })
    };
    let whole = json!({"instance": ALIAS});
    let get = |name: &str| json!({"instance": ALIAS, "name": name});
    // The row, its parameters, the answer it gave before, and whether it names a pool and the pool 1.
    for (name, params, before, names, names_booked) in [
        ("targets", whole.clone(), json!(target_view()), true, true),
        ("goals", whole, json!(page), true, true),
        ("goals get", get("stock"), got(1), true, true),
        ("goals get", get("coins"), got(0), true, false),
        ("goals get", get("pick"), got(2), false, false),
    ] {
        let (line, views) = row_line((name, &params), Ok(old.clone()), Second::Unasked);
        assert!(views.is_empty(), "{params}: a Runtime of 38 is read once");
        let mut plain = before;
        plain["outcome"] = line["outcome"].clone();
        assert_eq!(line, plain, "{name} {params}");
        let plain = line;

        for (case, root, second, beside) in &cases {
            let case = format!("{name} {params}: {case}");
            let second = if names {
                second.clone()
            } else {
                Second::Unasked
            };
            let asked = match &second {
                Second::Unasked => Vec::new(),
                _ => vec![json!({
                    "operation": "pool_view",
                    "instance_alias": ALIAS,
                    "with_book": true
                })],
            };
            let (line, views) = row_line((name, &params), root.clone(), second);
            assert_eq!(views, asked, "{case}");
            let mut expected = plain.clone();
            match beside {
                Beside::Member(member, value) if names_booked => {
                    expected[*member] = value.clone();
                }
                Beside::Warning(code) if names => {
                    let warnings = line["warnings"].as_array().expect("a list of warnings");
                    assert_eq!(warnings.len(), 1, "{case}");
                    assert_eq!(warnings[0]["outcome"]["code"], *code, "{case}");
                    expected["warnings"] = line["warnings"].clone();
                }
                _ => assert_eq!(line.to_string(), plain.to_string(), "{case}"),
            }
            assert_eq!(line, expected, "{case}");
        }
    }
}

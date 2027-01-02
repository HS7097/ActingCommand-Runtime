// SPDX-License-Identifier: AGPL-3.0-only

// #285 R3 (since 0.12.206; `contracts/instance-fact-store.md`, "History without some records";
// `contracts/ledger-observer.md` §11.12): the facts at an earlier ledger position, told from the fact
// records, the inputs and the types the facts list alone, and told the same when the ledger is without
// its reclaimed records.
// - (a) Every record there: at every position of a history with each way a fact ends, a candidate's and
//   a formal ledger tell what a replay of every record tells.
// - (b) The triggers reclaimed, each `fact.invalidated` kept: every position tells what it told with
//   them, the ones between a trigger and its `fact.invalidated` too, and so does a start's load.
// - (c) Publications and triggers reclaimed through a position, of each key's fact records only the
//   latest kept: from that position on every one tells what it told, a key whose `fact.invalidated`
//   has lost its publication having no reading; an earlier one is refused, not fatal, with that
//   position; and a start's load is the same.
// - (d) Reclaimed records on both sides of a position, one of them the trigger: where publications
//   after the position tell that it came later the position is told, where nothing tells it is refused.
// - (e) A Runtime whose ledger is without a trigger starts, projects its policy inputs at the positions
//   around it as it did before, denies an earlier position in both of its projections and goes on.
//
// (a) to (d) write a ledger as the host does, on the fixture of `gate_422_ln2` and its own times; (e)
// runs Runtimes, and the trigger it loses is the first one's, before every place a start reads back to.

use super::gate_422_ln2::Fixture;
use super::*;
use crate::fact_store::{FactStoreView, InstanceFactStore};
use actingcommand_contract::{IssuedInstanceId, ProjectDecisionPageCursor};
use actingcommand_ledger::{ReclaimForTest, reclaim_facts_through_for_test, reclaim_for_test};
use actingcommand_runtime_database::RuntimeDatabase;

const ONE: &str = "alias-one";
const TWO: &str = "alias-two";
const REFUSED: &str = "fact_history_reclaimed";

/// What ends the facts of these histories: a step's end, whose records may be reclaimed, and a
/// takeover, whose records never are.
fn ends() -> Vec<EventType> {
    vec![EventType::TaskStepFinished, EventType::RuntimeTakeover]
}

fn head(fixture: &Fixture) -> u64 {
    fixture.ledger.latest_sequence().expect("the head")
}

/// The facts at `position` as a project view reads them, which a policy projection reads the same.
fn told(fixture: &Fixture, position: u64) -> RuntimeHostResult<Vec<FactRecord>> {
    let records = InstanceFactStore::active_records_at(&fixture.ledger, &fixture.state, position);
    let store = fixture.live.at_position(&fixture.ledger, position);
    match (&records, &store) {
        (Ok(records), Ok(store)) => assert_eq!(
            store.active_records_if_at(position).as_ref(),
            Some(records),
            "at {position}"
        ),
        (Err(one), Err(other)) => assert_eq!(one.code(), other.code(), "at {position}"),
        _ => panic!("the two projections part at {position}"),
    }
    records
}

/// [`told`] at every position from `from` on, each with its position.
fn told_from(fixture: &Fixture, from: u64) -> Vec<(u64, Vec<FactRecord>)> {
    (from..=head(fixture))
        .map(|position| {
            let records = told(fixture, position)
                .unwrap_or_else(|error| panic!("the facts at {position}: {error:?}"));
            (position, records)
        })
        .collect()
}

/// The snapshots active at `position`, by key.
fn snapshots(fixture: &Fixture, position: u64) -> Vec<String> {
    told(fixture, position)
        .expect("the facts at the position")
        .into_iter()
        .map(|record| record.source_snapshot_id)
        .collect()
}

/// `position` is refused, not fatal, with `ask_from` to ask from instead.
fn assert_refused(fixture: &Fixture, position: u64, ask_from: u64) {
    let refused = told(fixture, position).expect_err("nothing tells the facts there");
    assert_eq!(refused.code(), REFUSED, "at {position}: {refused:?}");
    assert!(!refused.is_fatal(), "at {position}: {refused:?}");
    assert_eq!(
        refused.outcome().value("ledger_sequence"),
        Some(&serde_json::Value::from(ask_from)),
        "at {position}"
    );
}

/// The store as a start loads it.
fn loaded(fixture: &Fixture) -> FactStoreView {
    InstanceFactStore::recover(&fixture.ledger, Arc::clone(&fixture.state))
        .expect("the start's load")
        .view_for_test()
}

fn reclaim(fixture: &Fixture, sequences: &[u64]) {
    reclaim_for_test(&fixture.database, sequences, ReclaimForTest::Reclaimed)
        .expect("reclaim the records");
}

/// Publishes `keys` of the application `alias`, which `instance` is, under `snapshot`, observed ten
/// milliseconds before, and answers the publication's sequence.
fn published(
    fixture: &Fixture,
    at_ms: u64,
    (alias, instance): (&str, IssuedInstanceId),
    keys: &[&str],
    snapshot: &str,
    invalidate_on: Vec<EventType>,
) -> u64 {
    fixture
        .publish(
            at_ms,
            alias,
            keys,
            snapshot,
            at_ms - 10,
            invalidate_on,
            &[instance],
        )
        .sequence()
}

/// A history with each way a fact ends, and the sequences of the triggers in it that may be reclaimed:
/// - `alpha-1` ends by a step of its application;
/// - `alpha-2` and `beta-1` end by one step, a takeover follows that would have ended them too, and
///   `alpha-3` is published before their `fact.invalidated` are written;
/// - `gamma-1` ends by an input;
/// - a step of another application ends nothing;
/// - one step ends `alpha-3`, and by its own record the one key of a pair it adjusted.
fn history(fixture: &mut Fixture) -> Vec<u64> {
    let (one, two) = ((ONE, fixture.instance()), (TWO, fixture.instance()));
    let inputs = vec![EventType::InputCommitted, EventType::InputFailed];
    let mut triggers = Vec::new();

    published(fixture, 20, one, &["env.alpha"], "alpha-1", ends());
    published(fixture, 40, one, &["env.plain"], "plain", Vec::new());
    triggers.push(fixture.step_finished(100, one.1).sequence());
    fixture.persist_pending(110, &["env.alpha"]);

    published(fixture, 160, one, &["env.alpha"], "alpha-2", ends());
    published(fixture, 180, one, &["env.beta"], "beta-1", ends());
    triggers.push(fixture.step_finished(200, one.1).sequence());
    fixture.takeover(210);
    published(fixture, 230, one, &["env.alpha"], "alpha-3", ends());
    fixture.persist_pending(240, &["env.alpha", "env.beta"]);

    published(fixture, 310, one, &["env.gamma"], "gamma-1", inputs);
    fixture.input(400, one.1, false);
    fixture.persist_pending(410, &["env.gamma"]);

    fixture.step_finished(420, two.1);
    let pair = published(
        fixture,
        510,
        one,
        &["resource.delta", "env.epsilon"],
        "pair",
        Vec::new(),
    );
    let step = fixture.step_finished(600, one.1).sequence();
    triggers.push(step);
    fixture.persist_pending(610, &["env.alpha"]);
    fixture.invalidate_adjusted(620, ONE, "resource.delta", pair, step);

    published(fixture, 710, one, &["env.alpha"], "alpha-4", ends());
    triggers
}

#[test]
fn r3_a_a_ledger_with_every_record_tells_what_a_replay_of_them_all_tells() {
    for mut fixture in [Fixture::new(), Fixture::formal()] {
        let triggers = history(&mut fixture);
        for (position, records) in told_from(&fixture, 1) {
            assert_eq!(
                records,
                InstanceFactStore::active_records_by_every_record_for_test(
                    &fixture.ledger,
                    position
                )
                .expect("the replay of every record"),
                "at {position}"
            );
        }
        // The history is the one it sets out to be: before and at its triggers, and at its end.
        let at = |position| snapshots(&fixture, position);
        assert_eq!(at(triggers[0] - 1), ["alpha-1", "plain"]);
        assert_eq!(at(triggers[0]), ["plain"]);
        assert_eq!(at(triggers[1] - 1), ["alpha-2", "beta-1", "plain"]);
        assert_eq!(at(triggers[1]), ["plain"]);
        assert_eq!(at(triggers[1] + 2), ["alpha-3", "plain"]);
        assert_eq!(at(triggers[2]), ["pair", "plain", "pair"]);
        assert_eq!(at(head(&fixture)), ["alpha-4", "pair", "plain"]);
        fixture.ledger.close().expect("close the ledger");
    }
}

#[test]
fn r3_b_a_fact_ends_where_its_reclaimed_trigger_ended_it() {
    let mut fixture = Fixture::formal();
    let triggers = history(&mut fixture);
    let (before, load) = (told_from(&fixture, 1), loaded(&fixture));

    reclaim(&fixture, &triggers);
    assert_eq!(told_from(&fixture, 1), before);
    assert_eq!(loaded(&fixture), load);

    // The record after the first trigger is the `fact.invalidated` it left: it ends the fact alone.
    assert_eq!(snapshots(&fixture, triggers[0] + 1), ["plain"]);
    // A store that follows the ledger goes on over the next record.
    let one = (ONE, fixture.instance());
    published(&fixture, 810, one, &["env.alpha"], "alpha-5", Vec::new());
    fixture
        .live
        .synchronize(&fixture.ledger)
        .expect("the live store follows");
    assert_eq!(
        fixture.live.active_records_if_at(head(&fixture)),
        Some(told(&fixture, head(&fixture)).expect("the facts at the head"))
    );
    fixture.ledger.close().expect("close the ledger");
}

#[test]
fn r3_c_from_the_kept_position_on_the_facts_are_told_without_the_records_before_it() {
    let mut fixture = Fixture::formal();
    let (one, two) = ((ONE, fixture.instance()), (TWO, fixture.instance()));
    let mut gone = Vec::new();

    // One key of a pair is adjusted, and its next reading ends: the pair stays for its other key
    // alone, and of the adjusted key only the last `fact.invalidated`.
    let keys = ["resource.alpha", "env.beta"];
    let pair = published(&fixture, 20, one, &keys, "pair", Vec::new());
    let step = fixture.step_finished(50, one.1).sequence();
    fixture.invalidate_adjusted(60, ONE, keys[0], pair, step);
    gone.extend([step, head(&fixture)]);
    gone.push(published(&fixture, 80, one, &keys[..1], "alpha-2", ends()));
    gone.push(fixture.step_finished(100, one.1).sequence());
    fixture.persist_pending(110, &keys[..1]);
    // One reading replaced by another.
    gone.push(published(
        &fixture,
        130,
        one,
        &["env.gamma"],
        "gamma-1",
        ends(),
    ));
    published(&fixture, 150, one, &["env.gamma"], "gamma-2", ends());
    // One ended, and replaced before its `fact.invalidated` is written, which comes after the
    // position.
    gone.push(published(
        &fixture,
        170,
        two,
        &["env.delta"],
        "delta-1",
        ends(),
    ));
    gone.push(fixture.step_finished(180, two.1).sequence());
    let kept_from = published(&fixture, 200, two, &["env.delta"], "delta-2", ends());
    fixture.persist_pending(210, &["env.delta"]);

    // After it: an end whose trigger is there, and one whose trigger is not.
    fixture.takeover(230);
    fixture.persist_pending(240, &["env.gamma", "env.delta"]);
    published(&fixture, 260, one, &["env.gamma"], "gamma-3", ends());
    gone.push(fixture.step_finished(270, one.1).sequence());
    fixture.persist_pending(280, &["env.gamma"]);

    let (before, load) = (told_from(&fixture, kept_from), loaded(&fixture));
    assert_eq!(
        snapshots(&fixture, kept_from),
        ["pair", "gamma-2", "delta-2"],
        "the adjusted key has no reading there"
    );

    reclaim(&fixture, &gone);
    reclaim_facts_through_for_test(&fixture.database, kept_from).expect("name the position");
    assert_eq!(told_from(&fixture, kept_from), before);
    for position in 1..kept_from {
        assert_refused(&fixture, position, kept_from);
    }
    assert_eq!(loaded(&fixture), load);
    fixture.ledger.close().expect("close the ledger");
}

#[test]
fn r3_d_a_position_nothing_tells_the_side_of_a_reclaimed_trigger_for_is_refused() {
    let mut fixture = Fixture::formal();
    let (one, two) = ((ONE, fixture.instance()), (TWO, fixture.instance()));
    let alpha = published(&fixture, 20, one, &["env.alpha"], "alpha-1", ends());
    let other = fixture.step_finished(30, two.1).sequence();
    let first = published(&fixture, 50, one, &["env.plain"], "plain-1", Vec::new());
    let second = published(&fixture, 70, one, &["env.plain"], "plain-2", Vec::new());
    let trigger = fixture.step_finished(100, one.1).sequence();
    fixture.persist_pending(110, &["env.alpha"]);
    let ended = head(&fixture);
    assert_eq!(
        [other, first, second, trigger, ended],
        [1, 2, 3, 4, 5].map(|after| alpha + after)
    );
    let before = told_from(&fixture, alpha);

    reclaim(&fixture, &[other, trigger]);
    for (position, records) in before {
        if [first, second].contains(&position) {
            assert_refused(&fixture, position, ended);
        } else {
            assert_eq!(
                told(&fixture, position).expect("the facts at the position"),
                records,
                "at {position}"
            );
        }
    }
    fixture.ledger.close().expect("close the ledger");
}

fn started(root: &TempDir, instance: InstanceId) -> RuntimeHost {
    RuntimeHost::start(
        config(root),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host")
}

/// The sequence of the only record of `event_type` on `host`, or of the one that publishes `snapshot`.
fn sequence_of(host: &RuntimeHost, event_type: EventType, snapshot: Option<&str>) -> u64 {
    let records = host
        .query_persisted_events_for_test(EventQuery {
            event_type: Some(event_type),
            ..EventQuery::default()
        })
        .expect("the records of the type");
    let records = records
        .iter()
        .filter(|event| {
            snapshot.is_none_or(|snapshot| {
                matches!(
                    event.payload(),
                    EventPayload::Fact(actingcommand_contract::FactPayload::Published(published))
                        if published.record().source_snapshot_id == snapshot
                )
            })
        })
        .collect::<Vec<_>>();
    let [record] = records.as_slice() else {
        panic!("one {event_type:?}, {} found", records.len());
    };
    record.sequence()
}

/// What `host` answers a client that asks the identity of the policy inputs at `position`.
fn inputs_at(host: &RuntimeHost, position: u64) -> RuntimeReceipt {
    let mut client = TestClient::connect(host);
    let request = client.agent_request(RuntimeOperation::ProjectPolicyInputIdentity {
        as_of_ledger_position: position,
    });
    client.send(&request)
}

/// The identities of the policy inputs at `positions`.
fn identities(host: &RuntimeHost, positions: &[u64]) -> Vec<String> {
    positions
        .iter()
        .map(|position| {
            let receipt = inputs_at(host, *position);
            let Some(RuntimeResult::PolicyInputIdentityProjected { identity }) = receipt.result()
            else {
                panic!("the policy inputs at {position}: {receipt:?}");
            };
            identity.fact_snapshot_id().to_owned()
        })
        .collect()
}

#[test]
fn r3_e_a_runtime_starts_without_a_trigger_and_denies_only_what_it_cannot_tell() {
    const SNAPSHOT: &str = "snapshot:r3-theme";
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let host = started(&root, instance);
    host.activate_policy_catalog(&policy_sources(1))
        .expect("activate the catalog");
    host.publish_fact(stored_fact(
        FactScope::Instance {
            instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
        },
        "env.theme",
        ContractFactValue::String("Neutral".to_owned()),
        SNAPSHOT,
        vec![EventType::LeaseRequested],
    ))
    .expect("publish the fact");
    let mut holder = TestClient::connect(&host);
    let _ = holder.acquire(POLICY_INSTANCE_ALIAS);
    drop(holder);
    // The next read of the facts writes what the lease's request ended.
    host.instance_fact_snapshot(InstanceFactContext {
        instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
        server_id: "fixture-server-a".to_owned(),
        game_id: "fixture-game-a".to_owned(),
    })
    .expect("the instance's facts");
    let published = sequence_of(&host, EventType::FactPublished, Some(SNAPSHOT));
    let trigger = sequence_of(&host, EventType::LeaseRequested, None);
    let ended = sequence_of(&host, EventType::FactInvalidated, None);
    assert!(published < trigger && trigger < ended);
    host.close().expect("close the first Runtime");

    // A start still reads back into the two Runtimes before it: the trigger lies before them all.
    for _ in 0..2 {
        started(&root, instance)
            .close()
            .expect("close a Runtime between");
    }
    let positions = [published, trigger, ended, ended + 1];
    let host = started(&root, instance);
    let before = identities(&host, &positions);
    assert_ne!(before[0], before[1], "the trigger ends the fact");
    assert_eq!(
        before[1], before[2],
        "its `fact.invalidated` changes nothing"
    );
    host.close()
        .expect("close the Runtime that has the trigger");

    let database =
        RuntimeDatabase::open_existing(root.path(), false).expect("the closed root's database");
    reclaim_for_test(&database, &[trigger], ReclaimForTest::Reclaimed).expect("reclaim it");
    reclaim_facts_through_for_test(&database, published).expect("name the position");
    drop(database);

    let host = started(&root, instance);
    assert_eq!(identities(&host, &positions), before);
    let earlier = published - 1;
    let page = ProjectDecisionPageCursor::new(earlier, 1, "decision:r3")
        .and_then(|cursor| ProjectDecisionPageRequest::new(1, Some(cursor)))
        .and_then(|page| ProjectInterfaceRequest::current().with_decision_page(page))
        .expect("a page of an earlier position");
    let mut client = TestClient::connect(&host);
    let view = client.request(RuntimeOperation::ProjectInterface { request: page });
    for denied in [inputs_at(&host, earlier), client.send(&view)] {
        assert_eq!(denied.state(), RuntimeReceiptState::Denied, "{denied:?}");
        assert_eq!(denied.outcome().code().as_str(), REFUSED, "{denied:?}");
        assert_eq!(
            denied.outcome().value("ledger_sequence"),
            Some(&serde_json::Value::from(published)),
            "{denied:?}"
        );
    }
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    assert_eq!(identities(&host, &positions), before, "the Runtime goes on");
    host.close().expect("close the Runtime without the trigger");
}

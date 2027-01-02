// SPDX-License-Identifier: AGPL-3.0-only

// #285 R3 (since 0.12.206; `contracts/instance-fact-store.md`, "History without some records";
// `contracts/ledger-observer.md` §11.12): the facts at an earlier ledger position, told from the fact
// records, the inputs and the types the facts list alone, and told the same when the ledger is without
// its reclaimed records.
// - (a) Every record there: at every position of a history with each way a fact ends, a candidate's and
//   a formal ledger tell what a replay of every record tells.
// - (b) The triggers reclaimed, each `fact.invalidated` kept: every position tells what it told with
//   them, the ones between a trigger and its `fact.invalidated` too, and so does a start's load.
// - (c) Publications and triggers reclaimed through a position, of each key's publications only the
//   last kept: from that position on every one tells what it told, a key whose `fact.invalidated` has
//   lost its publication keeping the later reading; an earlier one is refused, not fatal, with that
//   position; and a start's load is the same.
// - (d) Reclaimed records on both sides of a position, one of them the trigger: where publications
//   after the position tell that it came later the position is told, where nothing tells it is refused.
// - (e) A Runtime whose ledger is without a trigger starts, projects its policy inputs at the positions
//   around it as it did before, denies an earlier position in both of its projections and goes on.
// - (f) to (i) Older records of a key left beside the last ones, as a hold leaves them. From the kept
//   position on every one tells what it told, in each of the three scopes where the scope can matter:
//   (f) a snapshot published, replaced and published again, the one between gone; two publications of
//   one snapshot after the kept position with nothing between them are fatal still. (g) The one between
//   ended by a trigger that is there, which the earlier publication lists too; the snapshot ends later
//   by a trigger of its own. (h) The second publication gone as well, and its `fact.invalidated` naming
//   a trigger the first does not list, which is no damage. (i) The `fact.invalidated` of a snapshot with
//   another reading active: that one stays, be the trigger there or gone; where it is the older of the
//   two, the last publication of the key has replaced it by the kept position.
// - (j) A trigger of a type no reclaiming takes today, gone all the same: every position tells what it
//   told.
// - (k) A trigger that is neither there nor reclaimed: damage, by its own code, and not fatal.
// - (l) The trigger of an old reading is gone, and so is a record between the new reading and the old
//   one's `fact.invalidated`, in each of the three scopes and on both sides of the kept position: the
//   new reading stays. This is what the last publication of each key being there is needed for, and a
//   start's load finds it there too.
// - (m) While no fact record is gone, a reading whose trigger is gone ends by its own
//   `fact.invalidated` also where a newer one replaced it first; a `fact.invalidated` whose publication
//   was lost is fatal, with another reading active or none, with the code of a ledger of format 2.
// - (n) After the kept position what does not fit the active reading is damage, also where that one was
//   published before it: its snapshot published again with nothing between, or after its trigger.
//
// Of the fact records through the kept position, each key's last `fact.published` and its last
// `fact.invalidated` are left in every one of them, and the `fact.invalidated` of each State tombstone:
// no reclaiming takes those (`contracts/ledger-observer.md` §11.12).
//
// All but (e) write a ledger as the host does, on the fixture of `gate_422_ln2` and its own times; (e)
// runs Runtimes, and the trigger it loses is the first one's, before every place a start reads back to.

use super::gate_422_ln2::Fixture;
use super::*;
use crate::fact_store::{FactStoreView, InstanceFactStore};
use actingcommand_contract::{IssuedInstanceId, ProjectDecisionPageCursor};
use actingcommand_ledger::{ReclaimForTest, reclaim_facts_through_for_test, reclaim_for_test};
use actingcommand_runtime_database::RuntimeDatabase;

pub(super) const ONE: &str = "alias-one";
pub(super) const TWO: &str = "alias-two";
const REFUSED: &str = "fact_history_reclaimed";

/// What ends the facts of these histories: a step's end, whose records may be reclaimed, and a
/// takeover, whose records never are.
pub(super) fn ends() -> Vec<EventType> {
    vec![EventType::TaskStepFinished, EventType::RuntimeTakeover]
}

fn head(fixture: &Fixture) -> u64 {
    fixture.ledger.latest_sequence().expect("the head")
}

/// The facts at `position` as a project view reads them, which a policy projection reads the same.
pub(super) fn told(fixture: &Fixture, position: u64) -> RuntimeHostResult<Vec<FactRecord>> {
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
pub(super) fn snapshots(fixture: &Fixture, position: u64) -> Vec<String> {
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
pub(super) fn loaded(fixture: &Fixture) -> FactStoreView {
    InstanceFactStore::recover(&fixture.ledger, Arc::clone(&fixture.state))
        .expect("the start's load")
        .view_for_test()
}

fn reclaim(fixture: &Fixture, sequences: &[u64]) {
    reclaim_for_test(&fixture.database, sequences, ReclaimForTest::Reclaimed)
        .expect("reclaim the records");
}

/// Every position of a ledger with all its records tells what a replay of them all tells.
fn assert_as_every_record(fixture: &Fixture) {
    for (position, records) in told_from(fixture, 1) {
        assert_eq!(
            records,
            InstanceFactStore::active_records_by_every_record_for_test(&fixture.ledger, position)
                .expect("the replay of every record"),
            "at {position}"
        );
    }
}

/// [`assert_as_every_record`]; then `gone` are reclaimed, facts through `kept_from` among them, and
/// every position from there on and a start's load tell what they told.
fn assert_told_without(fixture: &Fixture, gone: &[u64], kept_from: u64) {
    assert_as_every_record(fixture);
    let (before, load) = (told_from(fixture, kept_from), loaded(fixture));
    reclaim(fixture, gone);
    reclaim_facts_through_for_test(&fixture.database, kept_from).expect("name the position");
    assert_eq!(told_from(fixture, kept_from), before);
    assert_eq!(loaded(fixture), load);
}

/// Publishes `keys` of the application `alias`, which `instance` is, under `snapshot`, observed ten
/// milliseconds before, and answers the publication's sequence.
pub(super) fn published(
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

/// A scope of each kind, in the order a store has them.
pub(super) fn scopes() -> [FactScope; 3] {
    [
        FactScope::Instance {
            instance_id: ONE.to_owned(),
        },
        FactScope::Server {
            server_id: "server-one".to_owned(),
        },
        FactScope::Game {
            game_id: "game-one".to_owned(),
        },
    ]
}

/// Publishes `env.alpha` under `snapshot` for the application `instance` in a scope of each kind, one
/// after the other from `at_ms` on, and answers the publications' sequences.
fn published_everywhere(
    fixture: &Fixture,
    at_ms: u64,
    instance: IssuedInstanceId,
    snapshot: &str,
    invalidate_on: &[EventType],
) -> Vec<u64> {
    scopes()
        .into_iter()
        .zip(at_ms..)
        .map(|(scope, at_ms)| {
            fixture
                .publish_in(
                    scope,
                    at_ms,
                    &["env.alpha"],
                    snapshot,
                    at_ms - 10,
                    invalidate_on.to_vec(),
                    &[instance],
                )
                .sequence()
        })
        .collect()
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
        assert_as_every_record(&fixture);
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

    // One key of a pair is adjusted, its next reading ends and a last one follows: the pair stays for
    // its other key alone, and of the adjusted key the last reading and each `fact.invalidated`, of
    // which the second has lost its publication.
    let keys = ["resource.alpha", "env.beta"];
    let pair = published(&fixture, 20, one, &keys, "pair", Vec::new());
    let step = fixture.step_finished(50, one.1).sequence();
    fixture.invalidate_adjusted(60, ONE, keys[0], pair, step);
    gone.push(step);
    gone.push(published(&fixture, 80, one, &keys[..1], "alpha-2", ends()));
    gone.push(fixture.step_finished(100, one.1).sequence());
    fixture.persist_pending(110, &keys[..1]);
    published(&fixture, 120, one, &keys[..1], "alpha-3", Vec::new());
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
        ["pair", "gamma-2", "alpha-3", "delta-2"],
        "the last reading of each key"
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

#[test]
fn r3_f_a_snapshot_published_again_replaces_its_earlier_publication() {
    let fixture = Fixture::formal();
    let one = fixture.instance();
    published_everywhere(&fixture, 20, one, "seed", &[]);
    let gone = published_everywhere(&fixture, 40, one, "other-1", &[]);
    published_everywhere(&fixture, 60, one, "seed", &[]);
    let kept_from = head(&fixture);
    // After the kept position every record is there, the one between two such publications too.
    published_everywhere(&fixture, 80, one, "other-2", &[]);
    published_everywhere(&fixture, 100, one, "seed", &[]);

    assert_told_without(&fixture, &gone, kept_from);
    assert_eq!(snapshots(&fixture, kept_from), ["seed"; 3]);

    for at_ms in [120, 140] {
        published(
            &fixture,
            at_ms,
            (ONE, one),
            &["env.alpha"],
            "twice",
            Vec::new(),
        );
    }
    let damaged = told(&fixture, head(&fixture)).expect_err("nothing is gone between the two");
    assert_eq!(
        damaged.code(),
        "fact_source_snapshot_identity_conflict",
        "{damaged:?}"
    );
    assert!(damaged.is_fatal(), "{damaged:?}");
    fixture.ledger.close().expect("close the ledger");
}

#[test]
fn r3_g_a_trigger_that_ended_a_reclaimed_reading_does_not_end_the_one_before_it() {
    let mut fixture = Fixture::formal();
    let one = fixture.instance();
    published_everywhere(&fixture, 20, one, "seed", &ends());
    let gone = published_everywhere(&fixture, 40, one, "other", &ends());
    fixture.takeover(60);
    fixture.persist_pending(70, &["env.alpha"]);
    published_everywhere(&fixture, 90, one, "seed", &ends());
    let kept_from = head(&fixture);
    let ended = fixture.takeover(110).sequence();
    fixture.persist_pending(120, &["env.alpha"]);
    published_everywhere(&fixture, 140, one, "last", &[]);

    assert_told_without(&fixture, &gone, kept_from);
    assert_eq!(snapshots(&fixture, kept_from), ["seed"; 3]);
    assert!(snapshots(&fixture, ended).is_empty());
    fixture.ledger.close().expect("close the ledger");
}

#[test]
fn r3_h_the_end_of_a_reclaimed_publication_ends_the_earlier_one_of_its_snapshot() {
    let mut fixture = Fixture::formal();
    let one = (ONE, fixture.instance());
    // Only the second publication of the snapshot lists what ended it: to the first, which alone is left
    // of the two, its `fact.invalidated` does not fit.
    published(&fixture, 20, one, &["env.alpha"], "seed", Vec::new());
    let gone = [
        published(&fixture, 40, one, &["env.alpha"], "other", Vec::new()),
        published(&fixture, 60, one, &["env.alpha"], "seed", ends()),
        fixture.step_finished(80, one.1).sequence(),
    ];
    fixture.persist_pending(90, &["env.alpha"]);
    published(&fixture, 100, one, &["env.alpha"], "last", Vec::new());
    let kept_from = published(&fixture, 110, one, &["env.plain"], "plain", Vec::new());

    assert_told_without(&fixture, &gone, kept_from);
    assert_eq!(snapshots(&fixture, kept_from), ["last", "plain"]);
    fixture.ledger.close().expect("close the ledger");
}

#[test]
fn r3_i_the_end_of_another_snapshot_leaves_the_last_reading_of_the_key() {
    let mut fixture = Fixture::formal();
    let (one, two) = ((ONE, fixture.instance()), (TWO, fixture.instance()));
    let mut gone = vec![fixture.step_finished(10, two.1).sequence()];

    // `alpha-1` is published again after `alpha-2` and ended: `alpha-2` is the older of the two. Of the
    // second publication and its trigger nothing is left; `alpha-3`, the last, is there.
    published(&fixture, 20, one, &["env.alpha"], "alpha-1", ends());
    published(&fixture, 40, one, &["env.alpha"], "alpha-2", Vec::new());
    gone.push(published(
        &fixture,
        60,
        one,
        &["env.alpha"],
        "alpha-1",
        ends(),
    ));
    gone.push(fixture.step_finished(80, one.1).sequence());
    fixture.persist_pending(90, &["env.alpha"]);
    published(&fixture, 100, one, &["env.alpha"], "alpha-3", Vec::new());

    // `beta-2` is published after the trigger of `beta-1` and before its `fact.invalidated`, which
    // follows at once: it is the newer although the trigger is gone.
    gone.push(published(
        &fixture,
        110,
        one,
        &["env.beta"],
        "beta-1",
        ends(),
    ));
    gone.push(fixture.step_finished(130, one.1).sequence());
    published(&fixture, 150, one, &["env.beta"], "beta-2", Vec::new());
    fixture.persist_pending(160, &["env.beta"]);

    // So is `gamma-2`, whose trigger is there, although a record between the two is gone.
    gone.push(published(
        &fixture,
        180,
        one,
        &["env.gamma"],
        "gamma-1",
        ends(),
    ));
    fixture.takeover(200);
    published(&fixture, 220, one, &["env.gamma"], "gamma-2", Vec::new());
    gone.push(fixture.step_finished(230, two.1).sequence());
    fixture.persist_pending(240, &["env.gamma"]);
    let kept_from = published(&fixture, 260, one, &["env.plain"], "plain", Vec::new());

    assert_told_without(&fixture, &gone, kept_from);
    assert_eq!(
        snapshots(&fixture, kept_from),
        ["alpha-3", "beta-2", "gamma-2", "plain"]
    );
    fixture.ledger.close().expect("close the ledger");
}

#[test]
fn r3_j_a_fact_ends_where_its_trigger_ended_it_whatever_the_type_of_that() {
    let mut fixture = Fixture::formal();
    let (one, two) = ((ONE, fixture.instance()), (TWO, fixture.instance()));
    let listed = vec![EventType::RuntimeTakeover];
    published(&fixture, 20, one, &["env.alpha"], "alpha-1", listed);
    let trigger = fixture.takeover(40).sequence();
    fixture.step_finished(50, two.1);
    fixture.persist_pending(60, &["env.alpha"]);
    let before = told_from(&fixture, 1);

    reclaim(&fixture, &[trigger]);
    assert_eq!(told_from(&fixture, 1), before);
    assert_eq!(snapshots(&fixture, trigger - 1), ["alpha-1"]);
    assert!(snapshots(&fixture, trigger).is_empty());
    fixture.ledger.close().expect("close the ledger");
}

#[test]
fn r3_k_a_lost_trigger_is_told_as_damage_not_as_reclaimed_and_stops_nothing() {
    let mut fixture = Fixture::formal();
    let (one, two) = ((ONE, fixture.instance()), (TWO, fixture.instance()));
    published(&fixture, 20, one, &["env.alpha"], "alpha-1", ends());
    let trigger = fixture.step_finished(40, one.1).sequence();
    // What is read here does not follow the lost record directly, which would tell of it first.
    fixture.step_finished(50, two.1);
    fixture.persist_pending(60, &["env.alpha"]);

    // A ledger of the format that tells of its reclaimed records, without one.
    reclaim(&fixture, &[]);
    reclaim_for_test(&fixture.database, &[trigger], ReclaimForTest::Lost)
        .expect("lose the trigger");
    // The reading's own position and the trigger's: its tombstone names the trigger at both.
    for position in [trigger - 1, trigger] {
        let damaged = told(&fixture, position).expect_err("nothing was reclaimed");
        assert_eq!(
            damaged.code(),
            "sequence_discontinuity",
            "at {position}: {damaged:?}"
        );
        assert!(!damaged.is_fatal(), "at {position}: {damaged:?}");
    }
    fixture.ledger.close().expect("close the ledger");
}

#[test]
fn r3_l_a_new_reading_stays_when_nothing_tells_where_the_trigger_of_the_old_one_lay() {
    let mut fixture = Fixture::formal();
    let (one, two) = (fixture.instance(), fixture.instance());
    // A step ends the old reading, the new one is published before the `fact.invalidated` of the old,
    // and a step of another application lies between those two: in one scope after the other.
    let mut gone = Vec::new();
    for (scope, from_ms) in scopes().into_iter().zip([0_u64, 100, 200]) {
        let publish = |fixture: &Fixture, at_ms: u64, snapshot: &str, listed: Vec<EventType>| {
            fixture
                .publish_in(
                    scope.clone(),
                    at_ms,
                    &["env.alpha"],
                    snapshot,
                    at_ms - 10,
                    listed,
                    &[one],
                )
                .sequence()
        };
        gone.push(publish(&fixture, from_ms + 20, "alpha-1", ends()));
        gone.push(fixture.step_finished(from_ms + 40, one).sequence());
        publish(&fixture, from_ms + 50, "alpha-2", Vec::new());
        gone.push(fixture.step_finished(from_ms + 60, two).sequence());
        fixture.persist_pending(from_ms + 70, &["env.alpha"]);
    }
    // Of another key the `fact.invalidated` comes after the kept position.
    let beta = |fixture: &Fixture, at_ms: u64, snapshot: &str, listed: Vec<EventType>| {
        published(fixture, at_ms, (ONE, one), &["env.beta"], snapshot, listed)
    };
    gone.push(beta(&fixture, 320, "beta-1", ends()));
    gone.push(fixture.step_finished(340, one).sequence());
    let kept_from = beta(&fixture, 350, "beta-2", Vec::new());
    gone.push(fixture.step_finished(360, two).sequence());
    fixture.persist_pending(370, &["env.beta"]);

    assert_told_without(&fixture, &gone, kept_from);
    let readings = ["alpha-2", "beta-2", "alpha-2", "alpha-2"];
    for position in [kept_from, head(&fixture)] {
        assert_eq!(snapshots(&fixture, position), readings, "at {position}");
    }
    // A start has them too, each found before the `fact.invalidated` that is its key's last record.
    let loaded = loaded(&fixture)
        .active
        .into_iter()
        .map(|active| active.record.source_snapshot_id)
        .collect::<Vec<_>>();
    assert_eq!(loaded, readings);
    fixture.ledger.close().expect("close the ledger");
}

#[test]
fn r3_m_while_no_fact_is_reclaimed_an_end_nothing_accounts_for_is_damage() {
    // A trigger is gone, and the new reading took the old one away before its `fact.invalidated`.
    let mut fixture = Fixture::formal();
    let (one, two) = ((ONE, fixture.instance()), (TWO, fixture.instance()));
    published(&fixture, 20, one, &["env.alpha"], "alpha-1", ends());
    let trigger = fixture.step_finished(40, one.1).sequence();
    published(&fixture, 50, one, &["env.alpha"], "alpha-2", Vec::new());
    fixture.step_finished(60, two.1);
    fixture.persist_pending(70, &["env.alpha"]);
    let before = told_from(&fixture, 1);
    reclaim(&fixture, &[trigger]);
    assert_eq!(told_from(&fixture, 1), before);
    assert_eq!(snapshots(&fixture, head(&fixture)), ["alpha-2"]);
    fixture.ledger.close().expect("close the ledger");

    // A publication is lost: a ledger that tells of its reclaimed records, none of them a fact, answers
    // as one of format 2, which has every record.
    for (reclaiming, older) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut fixture = Fixture::formal();
        let (one, two) = ((ONE, fixture.instance()), (TWO, fixture.instance()));
        if older {
            published(&fixture, 10, one, &["env.alpha"], "alpha-0", Vec::new());
        }
        let lost = published(&fixture, 20, one, &["env.alpha"], "alpha-1", ends());
        // What is read here does not follow the lost record directly, which would tell of it first.
        fixture.step_finished(30, two.1);
        fixture.step_finished(40, one.1);
        fixture.persist_pending(50, &["env.alpha"]);
        if reclaiming {
            reclaim(&fixture, &[]);
        }
        reclaim_for_test(&fixture.database, &[lost], ReclaimForTest::Lost)
            .expect("lose the publication");
        let damaged = told(&fixture, head(&fixture)).expect_err("nothing was published to end");
        assert_eq!(
            damaged.code(),
            "fact_invalidation_source_mismatch",
            "{reclaiming} {older}: {damaged:?}"
        );
        assert!(damaged.is_fatal(), "{reclaiming} {older}: {damaged:?}");
        fixture.ledger.close().expect("close the ledger");
    }
}

#[test]
fn r3_n_after_the_kept_position_what_does_not_fit_an_old_reading_is_damage() {
    for (ended, code) in [
        (false, "fact_source_snapshot_identity_conflict"),
        (true, "fact_source_snapshot_republished"),
    ] {
        let fixture = Fixture::formal();
        let one = (ONE, fixture.instance());
        let gone = published(&fixture, 20, one, &["env.alpha"], "other", Vec::new());
        let kept_from = published(&fixture, 40, one, &["env.alpha"], "seed", ends());
        if ended {
            fixture.takeover(60);
        }
        // No record of the key is gone between this one and the one at the kept position.
        published(&fixture, 80, one, &["env.alpha"], "seed", ends());
        reclaim(&fixture, &[gone]);
        reclaim_facts_through_for_test(&fixture.database, kept_from).expect("name the position");

        assert_eq!(snapshots(&fixture, kept_from), ["seed"]);
        let damaged = told(&fixture, head(&fixture)).expect_err("the snapshot is published again");
        assert_eq!(damaged.code(), code, "{damaged:?}");
        assert!(damaged.is_fatal(), "{damaged:?}");
        fixture.ledger.close().expect("close the ledger");
    }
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

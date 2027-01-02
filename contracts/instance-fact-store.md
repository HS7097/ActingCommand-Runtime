# Instance fact store

The instance fact store (`InstanceFactStore`, private to `runtime-host`) is the
fact projection rebuilt from the ledger: observations of the game or application
under automation, scoped to one instance, one server or one game. The contract
half lives in `crates/actingcommand-contract/src/fact.rs` (`FactRecord`,
`FactScope`, `FactValue`, `InstanceFactContext`, `InstanceFactSnapshot`); a key
belongs to exactly one of the eight families `identity.`, `display.`,
`session.`, `resource.`, `inventory.`, `timeline.`, `health.`, `env.`. The
Runtime's facts about itself live in the separate runtime fact store
(`contracts/runtime-fact-store.md`); the two key families are disjoint.

Every change is one ledger event under the `fact_write_gate`: `fact.published`
carries one observation (1–256 records of one scope and one
`source_snapshot_id`; the rows of a `record_list` record are bounded apart, "List reading
facts", "Row bound"), `fact.invalidated` drops one record. The store loads
at startup from the ledger's tagged state (Workflow #422 LN-2; "Start load" below),
afterwards synchronizes incrementally from
`last_sequence + 1`, and can replay history at an exact ledger position
(`at_position`; position 0 or one beyond the latest sequence is refused, and so is one whose facts can
no longer be told, "History without some records").
`docs/live-fact-pools.md` describes the adapter publication path and the
store's acceptance rules (idempotent identical retries, `not newer`, capacity,
invalidated snapshots, incomplete refreshes).

The official input path holds `fact_write_gate` from outcome construction through the durable
`input.committed` or `input.failed` append and synchronization of its declared invalidations.
Policy admission holds the same gate from its authoritative fact projection through the
dispatch intent append. Thus an input result that precedes a later intent also precedes that
intent's fact validation, including shared game/server facts across instances. An already
committed intent retains its existing execution semantics. Device execution, lifecycle
cleanup and pipeline observation run outside this hold; the lock order remains
`policy_outcome_gate` → `policy` → `fact_write_gate` → facts. Lock, append or synchronization
failure propagates as a fatal host failure.

> **Superseded by Workflow #383** (the two paragraphs above): the store stops being a projection
> rebuilt from the ledger. See "Accept first, revisions and tagged load" below; AO-3 (single
> entry, revisions, gate order) and AO-6 (start load) delete those paragraphs when they merge.

This document freezes the store's role as the source of the policy input
instance set (Workflow #313, item 4).

## Accept first, revisions and tagged load (Workflow #383 target)

The target of [Ledger observer](ledger-observer.md) for this store (LEDG §3.2–§3.5, §8). Slice
AO-3 implements the entry, the revisions and the gate order; AO-6 the start load.

- **One entry.** `InstanceFactStore::apply(change)` takes every change: publication, invalidation,
  seed, derived invalidation, add or subtract. The store applies an accepted change first; the gate
  G2 then copies it into the capture queue. The acceptance rules stay exactly as above (identical
  records are idempotent, same-millisecond or older observations are refused, a full store refuses
  without eviction; since #503 FACT-R, 0.12.103, a full scope takes a publication's new keys in the
  room of facts expired for more than seven days, each removed by its own record, "Expiry
  reclamations", and refuses as before when they do not cover it). A refused change keeps the
  revision, returns to the caller as a request error and produces no `fact.*` record.
- **Revision and lineage.** The store has a monotonic `revision` (+1 per accepted change) and a
  `lineage` that is new at every process start, whether the store starts empty or loads tagged
  records. The ledger therefore never holds the same (lineage, revision) twice; the base record
  `tagged_state_loaded` says from which previous (lineage, revision) the new lineage continues.
- **Fact snapshot id** = hash(context, instance store (lineage, revision), workbench (lineage,
  revision), records), no longer the ledger position. Admission compares it as before
  (`policy_facts_stale`).
- **Order guarantees** (the three of today, held by in-memory order): an input's result and its
  invalidations are applied under `fact_write_gate` before any later intent's fact check (shared
  game and server facts included); the store commit and the gate's copy are one ordered step, so
  ledger order equals business order; the workbench shares the gate. Nothing waits for the ledger
  inside the gate or the `policy` lock.
- **`observe_trigger` invariant.** Every recorded event passes `observe_trigger` at capture, in
  capture order, through the host's single `capture` function, so `invalidate_on` keeps working for
  any event type except those [refused as triggers](ledger-observer.md#3-the-fan-out-point-and-the-observe_trigger-invariant-ao-3).
- **Add or subtract.** A record of an add or subtract change carries the value after the change
  (it may also carry the delta). Amounts come only from live recognition (D2 Q-D2).
- **Start load.** Every key of this store is tagged. At start the store is loaded from the index
  table's `state` rows and the records they point to (ledger-observer.md §11.5), not by replaying
  the ledger; `latest_observed`, tombstones and the input boundary are derived from the same
  records. Tombstones stay in the store (at most 256; since Workflow #498, 0.12.76, at most 256 of
  each scope, "Capacity ledger"). History at a ledger position
  (`at_position`) remains for forensics only.
  - **As built by LN-2** (Workflow #422, register §1.183): the load equals the replay of every
    event in its active records (with their sequence, event id, scope instances and
    publisher), `latest_observed`, input boundaries, the latest tombstone of each key without an
    active record, pending invalidations (a fact whose trigger came before the stop but whose
    `fact.invalidated` was not written) and position. A tombstone older than its key's latest
    record is no longer in memory; the State document's tombstone still refuses the snapshot.
  - **A reading its forerunner's end was written after** (Workflow #285, since 0.12.206). The last record
    of a key can be the `fact.invalidated` of an older reading, written after the publication of the
    newer one (ledger-observer.md §11.5 step 2). The load finds that publication and has the newer
    reading, as the replay does; before 0.12.206 a start lost it. In every other order the load gives
    what it gave.
- The projection below reads the store at the evaluation's revision pair instead of a
  `ledger_position` (AO-4; the `input_ledger_position` member of the dispatch intent follows
  [the v0.12.0 plan](v012-register.md)).

## Adjustment invalidations (Workflow #384 D2-S3)

A run's confirmed resource adjustment that reads no new value of its key drops the key's record
(D2 model §3.6; [resource-readings.md](resource-readings.md), "Adjustments"). The drop is one
`fact.invalidated` (no new event type or member) whose trigger is the confirmed step's
`task.step_finished`, on the run's instance. It is the one invalidation a record need not list
in `invalidate_on`: `fact.invalidated` of an instance-scoped `resource.*` or `inventory.*` key
whose `invalidated_by_event_type` is `task.step_finished` (`is_adjustment_invalidation`). Every
other rule holds: the record was published before the trigger, the trigger precedes the
invalidation and its timestamp is `invalidated_at_unix_ms`, the trigger's instance is in the
record's scope, and the tombstone projection is written in the same transaction. The live store
(`HostShared::invalidate_adjusted_fact`, under `fact_write_gate`), its replay, the history at a
ledger position and the state projection's verification apply the rule alike; no invalidation
of this kind is derived from an event.

## Expiry reclamations (#503 FACT-R, since 0.12.103)

A scope at its bound refused every key it did not hold, and an expired fact stayed active and
counted until a newer observation of its key or an invalidation replaced it, so a key that is
written no more (a package unloaded, a key a package's new version renamed, a reading retired)
held its room for ever ([v012-register.md](v012-register.md) §1.555; the owner's decisions on board
#503: the protocol's size limits stay, a full scope reclaims facts that expired long ago, and the
change ships in one release, one way). Since 0.12.103 a publication reclaims that room itself:

- **When.** Only inside a publication, under the fact write gate, after every other check of the
  publication passed, when its observation brings keys its scope does not hold and the scope's
  active facts with them would pass its bound ("Capacity ledger"). Never at a start, on a timer, by
  a reducer, or for an observation that brings no new key.
- **Which.** The facts stored under exactly that scope whose `expires_at_unix_ms` lies more than
  seven days (`FACT_RECLAIM_AFTER_EXPIRY_MS`, a contract constant of
  `crates/actingcommand-contract/src/fact.rs`, not a setting) before the time of the
  reclamation's warning, except: the observation's own keys; a fact without an expiry; a fact that
  lists `runtime.failed` in `invalidate_on` (the warning drops it by the ordinary rule, and it
  counts as freed); the four keys whose writers read an expired record back
  (`session.pack.schedule`, `session.remedy.choices`, `session.resource_targets`,
  `session.goal_records`); and every key of the scope that a condition of the active catalog
  reads: the fact of a `fact`, `record_deadline` or `fact_time_reached` predicate of a task's
  trigger or feedback stop, with `on_unknown` or without, the fact a `fact` predicate compares
  with, and the fact a `resource_projection` compares with, in its pool's scope (`CatalogReadFacts`
  of `crates/runtime-host/src/fact_store.rs`). A task whose package is closed for longer than the
  margin keeps its key expired, so its probe's unknown period still starts at the expiry and the task is
  admitted again when it can run; a key renamed or retired is read by no condition any more and is
  a candidate as before. The host makes that set from the compiled catalog when a catalog becomes
  active (at the start and at each transition, under the policy's lock) and keeps it beside the
  catalog; a publication reads it, without the policy's lock and without walking the catalog, only
  when its plan needs room. Without an active catalog the set is empty. No record carries the set:
  the decision is in the records, and no reader computes it again. The longest expired first, then
  the earlier publication (its ledger sequence), then the key: a total order.
- **How many.** Exactly what the publication needs: the scope's active facts and its new keys less
  the bound, less the facts the warning drops. When the candidates are fewer, or the warning would
  drop the fact of one of the observation's own keys, nothing is reclaimed or written, and the
  publication is refused `fact_store_capacity_exceeded` as before. A scope a build before 0.12.76
  filled past its bound reclaims what takes it back to its bound with the new keys.
- **The records, in one hold of the gate.** The plan is made at the publication's time and the
  check counts the room it frees. Then one Warning `runtime.failed`
  `fact_store_expired_facts_reclaimed` is drafted under the system links (a trigger under an
  instance's links would have to lie in each reclaimed fact's scope instances), `instance_id` the
  alias for an instance's scope, `server` or `game` the scope's id for theirs, `count` the facts the
  plan reclaims and `limit_count` the scope's bound; nothing is written yet. The plan is made again
  at the warning's own time: only when it is the same plan, so that every fact of it lies more than
  the margin before the warning, is anything written; otherwise (the wall clock stepped back
  between the two) nothing is, and the publication is refused `fact_store_capacity_exceeded` as one
  whose candidates are too few. The warning is appended; the store follows it and the
  invalidations it derives by the ordinary rule are written. Then, in the order above, one
  `fact.invalidated` of the existing shape per fact, with its State tombstone in one transaction:
  its trigger is the warning (`invalidated_by_event_id`, `invalidated_by_event_type`
  `runtime.failed`), its `invalidated_at_unix_ms` the fact's own expiry. The store follows each.
  The daemon's log line of the reclamation follows the invalidations, with the code and how many
  were written. The publication is checked again, without the room, and appended as before. Its
  answer is unchanged, and no decision reads the new code.
- **The third accepted form** of the invalidation rule, beside the trigger rule and the adjustment
  rule (`is_expiry_reclamation`): the trigger's type is `runtime.failed`, which the fact does not
  list, the fact has an expiry and `invalidated_at_unix_ms` is that expiry. The live store and its
  replay (`apply_invalidation`), the history at a ledger position
  (`HistoricalFactProjection::replay` and `::invalidate`, where it applies where it stands, as an
  adjustment's) and the state projection's verification (`verify_sources`) accept it. The
  verification also requires that the expiry lay more than seven days before the trigger, compares
  that margin instead of the trigger's time with `invalidated_at_unix_ms`, and accepts a published
  event of any source and actor of the fact store's module (a priority offset or a pack schedule
  keeps its request's origin); every other rule holds (the fact was published before the trigger,
  the trigger precedes the invalidation, the trigger's scope, the tombstone).
- **The same store on every path.** The invalidation's time is the fact's expiry, computed from
  the fact alone, so a key's "not newer" floor after a reclamation is that expiry on the live
  store, its replay and the start's tagged load (whose row of the key names the invalidation, so
  its publication is not loaded for it). A run that read the key before the reclamation and
  publishes it after is therefore accepted, as a new key; the reclaimed snapshot is refused
  (`fact_source_snapshot_invalidated`), as any invalidated one.
- **A failure half way.** Each record stands alone: the warning, then each invalidation with its
  tombstone, each one transaction. The warning's `count` is the facts the plan reclaims; the facts
  removed are those whose `fact.invalidated` names the warning. When the publication's
  `fact.published` is not in the ledger after them, a stop or a failure came between: the facts
  reclaimed so far stay reclaimed, the others stay active, a start loads exactly that, and the next
  publication that needs the room plans again (under a warning of its own). A clock that steps
  between the plan and the warning leaves no partial reclamation: nothing is written (above).
- **What it replaces.** "Refuse, never evict" kept a live reading from being dropped silently and
  kept the store a pure function of the ledger, every change one record. It stays for every
  unexpired fact and every fact without an expiry. Only facts that no condition of the active
  catalog reads and that every reader already takes as unknown (expired), and has for at least
  seven days, are reclaimed, and each one is a record.
- **Known limits.** *A wall clock set far ahead* (more than the margin and a fact's lifetime)
  reclaims facts that are live in real time; after the clock is corrected, a reading of such a key
  observed before its old expiry is refused `fact_observation_not_newer` until real time passes
  that expiry, the same hazard the "not newer" rule already has for facts published while the
  clock was ahead. *Every key ever reclaimed stays* in the tagged load (its latest record is its
  invalidation) and in `latest_observed`, as any key invalidated and written no more does, so a
  start's cost grows with the reclamations ever made. *A key no condition of the active catalog
  reads but a person still wants* is a candidate once expired for the margin (a priority offset
  with an expiry, a list reading only a selection reads, a client key with an expiry); of the
  records a person or an agent sets, the four keys above are never candidates (the goal records
  and a v3 resource target also have no expiry), and neither is any fact without an expiry.
- **Builds before it.** A Runtime of 0.12.76 to 0.12.102 decodes the records and loads the same
  store at its start, but stops at the first reclamation in range wherever it reads history at a
  position (`fact_invalidation_source_mismatch`); so `ledger` rises to 11, one way
  ([component-interfaces.md](component-interfaces.md)).

## History without some records (Workflow #285 R3, since 0.12.206)

The facts at a ledger position are replayed from the records that change one: the fact records, the
input results and the records of each type a published fact lists in `invalidate_on`, each read by its
type. In a ledger that has every record the answer is the one a replay of all of them gives, and a
`fact.invalidated` no earlier record accounts for stops the Runtime as before. A ledger with reclaimed
records ([ledger-observer.md](ledger-observer.md) §11.12) may be without a trigger or a publication, but
of the fact records through `facts_before_sequence` each key's last `fact.published` and its last
`fact.invalidated` are always there, and every one after it is:

- A `fact.invalidated` stands for itself: it drops the record it names, whether its trigger is there
  or not. Through `facts_before_sequence` the publication it names may be gone. Another record of its
  key stays active: the key's last `fact.published` is there, so from `facts_before_sequence` on the
  active one is the newer reading, whatever else was reclaimed. While `facts_before_sequence` is NULL no
  publication is gone, and a `fact.invalidated` of a record that was neither active nor dropped or
  replaced before stops the Runtime as in a ledger with every record.
- A snapshot that was replaced can be published again. Where the later of two publications of one
  snapshot lies through `facts_before_sequence`, the record between them may be gone: the later one
  replaces the earlier, also one that a trigger has dropped meanwhile, and a `fact.invalidated` of the
  later one, when that is gone too, drops the earlier. After it such a pair stops the Runtime as
  before, however old the earlier of the two is, and so does a snapshot published after the trigger
  that dropped it.
- A record still active at the position is looked up by its State tombstone when it lists any type but
  the two input results, whether that type can be reclaimed today or not. Had its trigger come by then,
  and only the `fact.invalidated` later, it is dropped. That is told by the trigger where it is there,
  by two publications between the position and the `fact.invalidated` (a publication first writes what
  was dropped before it, so the trigger came after them), or by the reclaimed sequences lying on one
  side of the position alone.
- A position whose facts cannot be told is refused `fact_history_reclaimed`, which names in
  `ledger_sequence` a position to ask from: one before `facts_before_sequence`, and one where the
  trigger of such a record is gone and nothing says on which side of the position it lay. A trigger
  that is neither there nor reclaimed was lost: that is damage, and the position is refused
  `sequence_discontinuity`. Only what asked is refused; no reading is guessed, and the Runtime goes on.
  A record lost right before one that is read here, as a trigger before its own `fact.invalidated`,
  is found by that read first, which stops the Runtime as it does in every ledger.

The start's load needs nothing that is reclaimed: each key's last `fact.published` and its last
`fact.invalidated` are always there, and so is the `fact.invalidated` of every State tombstone.

## Policy instance facts

Three keys of the `session.` family describe one instance to the scheduling
evaluator. The configuration seeds them; the store owns them.

| Key | Value | Meaning |
| --- | --- | --- |
| `session.instance.available` | `boolean` | `InstanceSnapshot.available` |
| `session.instance.capabilities` | `record_list`, one row `{ "operation_id": <string> }` per entry | `InstanceSnapshot.capability_operation_ids` |
| `session.instance.preferred_tasks` | `record_list`, one row `{ "task_id": <string> }` per entry | `InstanceSnapshot.preferred_task_ids` |

The evaluation consumes these keys through the instance projection below; they
are never overlaid as ordinary `facts` of an evaluation or of a forward
projection, and a catalog predicate cannot observe them as facts.

## Seeding at startup

`start_with_provider` seeds the store right after the instance fact store is
synchronized from the ledger, before the configuration manifest is recorded,
before any thread is spawned and before the host is announced ready. A host
without configured policy inputs (`RuntimeHostConfig::with_policy_inputs`
absent: tests without a policy section, `actinglab` goldens,
`ledger-maintenance`) seeds nothing.

For every configured policy instance — the `policy.facts.instances` entries of
the `actingd` configuration, as `PolicyInputSnapshot` carries them — the host
publishes the three records above with scope `instance { instance_id: <alias>
}`, each through the internal publish path (`publish_fact`: system links,
source `runtime`, origin module `fact-store`, actor `runtime`), one
`fact.published` event per key. The records share:

- `observed_at_unix_ms` — the host clock when the seed is published;
- no `expires_at_unix_ms`, no `ttl_policy`; `confidence_milli` 1000;
- `source_detector` `runtime.policy-configuration`, `schema_version` `fact.v1`;
- `source_snapshot_id` `snapshot:policy-config:<digest>` and
  `resource_bundle_hash` `<digest>`, where `<digest>` is the lowercase hex
  SHA-256 of the canonical JSON array `[<alias>, <key>, <value>]`: a stable hash
  of the configured value, one per instance and key;
- no `invalidate_on` events.

**Idempotency.** Before publishing a key, the host reads the active record
stored under that scope and key. When it carries the same `source_snapshot_id`,
the key is already published: the stored content is verified against the
configured value (`policy_instance_seed_identity_conflict`, fatal, on any
difference) and nothing is appended, so a restart with the same configuration
leaves the ledger unchanged whatever the clock now says. Otherwise — no record,
or a record of another snapshot id because the configured value changed or
another producer overwrote the key — the seed is a new observation at the host
clock and replaces the stored record; it must be strictly newer than the stored
observation. A configuration change that leaves an instance's three values
unchanged appends nothing for that instance.

**Failure.** Every refusal fails startup through the normal abort path (Fail
Loud); only the idempotent path is success. The refusals are the store's own:
`fact_record_invalid` (for example more capability or preferred-task identifiers than the
`record_list` row bound: 1024 since S168-LB1a (0.12.55), 256 before it; "List reading facts", "Row
bound"), `fact_observation_not_newer`,
`fact_store_capacity_exceeded`, `fact_source_snapshot_invalidated` (a seed of
this snapshot id was invalidated), `policy_fact_authority_conflict` (the
configured static `facts` declare the same key for the same instance), and the
ledger's append errors. `policy_instance_seed_encode_failed` (a seed that cannot
be serialized for hashing) and `policy_instance_seed_identity_conflict` are the
fatal codes of the seeding itself.

The test hook `evaluate_policy_cycle_with_test_inputs` replaces the
configuration and seeds the store the same way before it evaluates.

**Device self-checked instances** (Workflow #317 sc3, "Backend self-check
availability" below): for a policy instance on a physical device the host does
not seed `session.instance.available`; its startup connection preparation
phase publishes that key instead (`false` first, the seed's own record once the
self-check passes). Its two other keys are seeded as above.

## Backend self-check availability

Workflow #317 slice sc3 (the strict reading of #316 goal 5, replacing sc2's
bounded one): a policy instance on a physical device is available only while
its configured seed says so **and** its latest backend self-check passed.

**Which instances.** The rule, and the connection preparation phase that
drives it (`runtime-fact-store.md`, "Connection preparation phase"), apply to a
*device self-checked* instance: a registered instance with physical-device
provenance and a device endpoint (a bound or pending ADB endpoint), which is
every physical instance the device registry assembles. A fixture simulation,
and a provider that resolves physical provenance without any endpoint (the
test fakes), has no device connection to check: its `session.instance.available`
stays the configured seed, whatever its opens report. Only a configured policy
instance is gated: without policy inputs, or for an instance that is not a
policy instance, nothing is published.

**The self-check passes** when no `backend.selfcheck.<entry>.status` of the
instance (`runtime-fact-store.md`, "Producers") holds `failed` and either
`nemu` holds `passed` (a Nemu pair covers input and capture) or both `input`
and `capture` hold `passed`. `unknown`, a missing entry and `failed` all fail
it.

**Decisions.** The host re-decides after every recorded open (right after its
four facts and its `device.self_check` event) and after emulator control
invalidated the facts; the recording, the decision and its publication hold
one host-wide self-check availability gate (taken before the
`fact_write_gate`), so concurrent opens and invalidations cannot interleave.
It reads the instance's active record of scope `instance { instance_id:
<alias> }`:

- A failing self-check publishes `session.instance.available = false` unless
  that record already holds `false`. The record goes through the seed's publish
  path and scope (`publish_fact`: system links, source `runtime`, origin module
  `fact-store`, actor `runtime`, one `fact.published` event) and has the seed's
  form except `source_detector` `runtime.backend-selfcheck` and
  `source_snapshot_id` `backend_selfcheck:<cause>`: `<entry>:<generation>` of
  the open just recorded (`<entry>` is `input`, `capture` or `nemu`,
  `<generation>` its session generation), or `unchecked` when no recorded open
  caused it (startup before the preparation phase, an invalidation, a failed
  preparation step); `resource_bundle_hash` is the seed digest of the value
  `false`, and the observation time is the host clock, or later ("The
  observation time" below).
- A passing self-check, when the active record is such a `backend_selfcheck:`
  record, republishes the configured seed — the seed's own record (detector,
  snapshot id and digest of the configured value) as a new observation at the
  host clock. An instance configured `available = false` therefore stays
  `false`.
- Workflow #398 RD-1b: a handset the private binding file binds no device to
  ([device-binding.md](device-binding.md), "Unbound handset") is unavailable
  whatever its self-check says: the startup withdrawal and every decision
  publish `false` with `source_detector` `runtime.device-link` and
  `source_snapshot_id` `device_link:unbound` (the device link's state, beside
  `backend_selfcheck:`), unless that record is already in effect; a passing
  self-check never restores it.
- Workflow #398 RD-2 (model-398 v1.1 §4.2, §4.3): a bound handset whose wired
  device link is not `device` is unavailable whatever its self-check says,
  under `source_snapshot_id` `device_link:<state>` (`absent`, `offline`,
  `unauthorized`, `no_permissions`, `other`, `unwatched`; same detector),
  unless that record is already in effect. Leaving `device` for a state adb
  reports also drops the handset's self-check facts, so it becomes available
  again only when the link is `device` again and the restore preparation (or a
  person's self-check) records passing opens; that restores the seed as a
  `backend_selfcheck:` withdrawal is restored. Since 0.12.198 the record names no
  state the link left: such a withdrawal gives way to
  `backend_selfcheck:unchecked` when the link is back at `device`, and at a
  start, which finds the last Runtime's (one under a device-state hold too,
  which also gives way when its last hold lifts and no self-check passes); a
  passed self-check still stored from before is dropped at that return, so it
  restores nothing.
- Workflow #398 RD-5b (model-398 v1.1 §7.3-§7.6): a bound handset under a
  device-state hold is unavailable whatever its self-check says, with
  `source_detector` `runtime.device-state` and `source_snapshot_id`
  `device_state:<hold>` (`locked`, `thermal`, `battery_low`, `in_use`, and since
  Workflow #515 NO-WAKE `asleep`, the first of them in that order), unless that
  record is already in effect. A device-link
  withdrawal comes first. When the last hold lifts (`device_hold_lifted`), a
  passing self-check restores the seed as a `backend_selfcheck:` withdrawal is
  restored.
- Since 0.12.200 an instance whose entry the start's discovery did not resolve
  ([provider-startup.md](provider-startup.md), "An entry the discovery does not
  resolve") is unavailable until a later start, or a change of the entry the
  running Runtime takes, resolves it, with
  `source_detector` `runtime.emulator-discovery` and `source_snapshot_id`
  `emulator_discovery:<code>`, the code its entry was refused with, unless that
  record is already in effect. What resolves the entry replaces the
  record with `backend_selfcheck:unchecked`. So is one under whose number
  another emulator than its own is ("The emulator under a number"), the code
  `emulator_name_mismatch`, until that hold ends.

**Lifecycle.** At startup every device self-checked policy instance starts
unavailable (`backend_selfcheck:unchecked`, published right before its
preparation phase) and becomes available when that phase's opens pass; a
self-check fact a clean restart kept never makes an instance available before
this start's preparation recorded new opens. Emulator `stop`, `start` and
`restart` invalidate the self-check facts and withdraw availability until the
preparation phase that follows a successful `start` / `restart` passes; an
owner takeover drops the facts with the `backend.` family and the startup
withdrawal applies. A lease release, a task end or a retained-session close
keeps the facts and the availability. A preparation step other than an open
that fails (its lease was refused, the session close failed) withdraws
availability with `backend_selfcheck:unchecked`; the next recorded self-check
decides again.

**The observation time** (#503 ISO-A, Runtime 0.12.102). Every one of the
Runtime's own `session.instance.available` records (the self-check gate's
withdrawals and restores, a fence's withdrawal, and the device link's, device
state's and device system's) is stamped the later of the host clock and one
millisecond after the latest observation the store holds for the key (its
active record's, else the key's latest, which an invalidation keeps), read and
written in one hold of `fact_write_gate`, which every writer of a fact takes, so
no other write of the key comes between. So two writes in one millisecond (a
withdrawal and its restore inside one preparation), and a write after a
wall-clock step back, are taken, one millisecond apart, and never refused
`fact_observation_not_newer`. Such a record is judged at its own observation,
which can be ahead of the clock: by a millisecond in one millisecond's writes,
by what the clock stepped back otherwise; an evaluation sampled before it is
skipped once (`observed_after_evaluation`) and tried again, as an evaluation
after a step back already is. A record of the active record's own source
snapshot is not raised: the store replays or refuses it as before. The store's
rules and every fact a client publishes (`PublishFact`, `PublishFacts`) are
unchanged: a client's record at or before the stored one is refused
`fact_observation_not_newer`, one after the clock `fact_observation_in_future`.

The evaluator is unchanged; it excludes an instance projected
`available = false`, so the policy does not dispatch to it until the seed value
returns. A refusal of the publication is returned to the open's observation
consumer, whose existing failure path poisons the Runtime (at startup it fails
the start); a fatal refusal marks the Runtime fatal as every `publish_fact`
does, and an instance the registry does not hold fails
`backend_selfcheck_instance_unregistered` (fatal).

## Projection into the evaluation

`project_authoritative_policy_inputs_under_gate` (every evaluation, dispatch
admission, policy input identity and strategic report) builds the evaluation's
`instances` from two sources:

1. the configured **static identity** of each policy instance — alias,
   `host_id`, `server_id`, `game_id`, taken from the configuration as before;
2. the fact-store projection at the evaluation's `ledger_position` — the live
   store at the latest sequence, or the `at_position` replay for an earlier
   position — resolved per instance for the three keys.

For each identity the host resolves each key among the active records that
apply to the instance's context (`InstanceFactContext { instance_id, server_id,
game_id }`), the most specific scope first (instance over server over game).
`available` is the `boolean` value; `capability_operation_ids` and
`preferred_task_ids` are the row field values of the `record_list`, every row
exactly one string field of the documented name. The projected lists are sorted
as before.

**Fail-closed.** A key with no applicable active record, or whose record is
artifact-backed or of another shape, is *missing*. An instance missing any of
the three is projected `available = false` (its lists are what was found,
empty for a missing key); it is never silently available and the projection
never panics. Expiry and confidence of these records are not evaluated — the
seeds carry neither — so the projection stays a pure function of the
configuration and the ledger position.

**Explanation.** For a cycle evaluated by `evaluate_policy_cycle`, every
`TaskDecision` made for such an instance carries, after the evaluator's own
reasons (`instance_unavailable`, …), one `DecisionReason` per missing key whose
outcome is `policy_instance_fact_missing` (warning) with the key as `fact_key`, and
a detail naming the instance and the ledger position. No decision on such an instance can be selected, so no
dispatch intent, reason chain or `policy.dispatch_intent` event carries the
reason; the other projections use the same instance set without it.

**Who withdrew it (Workflow #469 H1, since 0.12.62; [v012-register.md](v012-register.md)
§1.397).** For every instance an evaluated cycle's projection found unavailable, the host reads
who withdrew the availability from the active `session.instance.available` record it resolved
for the instance and from the instance's configured seed, and sets the word on the evaluator's
own `instance_unavailable` reasons of that instance's decisions, before the not-run explanation
reads them: `availability_source` `configured` when the record holds `false` and the configured
seed is `false`, whichever publisher wrote the record (the start publishes no seed for an
instance the backend self-check gates, and the gate withdraws it under its own source), and when
the record is the configured seed holding `false`; otherwise `self_check` when it is the backend
self-check gate's withdrawal (`backend_selfcheck:`): a self-check that failed, one not recorded
yet or invalidated, a preparation step that failed, and a resource fence, which the gate
withdraws under the same source, so these read the same word;
`device_link` with the state the record's `device_link:<state>` names as `device_link_state`;
`device_state` with the hold its `device_state:<hold>` names as `device_hold`;
`emulator_unresolved` (since 0.12.200) with the code its `emulator_discovery:<code>` names as
`failure_code`; `other_publisher` for a record holding `false` from any other publisher; and
`facts_missing` when no record holds `false` (one of the three keys is missing or unreadable, which the
`policy_instance_fact_missing` reasons above name). The word is a value of the reason only: no
reason is added or removed, the detail text and every other value stay, and nothing decides by
it; the explanation's `since_unix_ms` and the held records keep comparing the code. The words
come from the record and the configured seed alone (the ledger keeps the record whole and the
store reloads it at a start; the configuration gives the seed again), so the same record gives
the same word after a restart. The cycle's decisions, the explanation's rows
(the read of `ac_schedule`, the diagnosis's not-run rows) and a held record's `caused_by` carry
it; the explanation is built before the host adds its notes, so its rows show
`instance_unavailable` with the word and not the `policy_instance_fact_missing` notes.

**Identity.** The projected `instances` are hashed into `fact_snapshot_id` as
before, so a changed availability, capability list or preferred-task list
changes the identity and an already evaluated dispatch is refused as
`policy_facts_stale`. Because the three keys are not overlaid as `facts`, the
evaluation's `facts` list and the `fact_snapshot_id` of an unchanged
configuration are the same as before the seeds existed: the first evaluation
after a startup with unchanged configuration produces the same inputs and
outputs as when `instances` came from the configuration directly.

**Admission staleness per instance (Workflow #369 W-1).** A cycle admits its
intents one after another, and an earlier intent's dispatch on another instance
(its task state, its settlement records, its device facts) changes
`fact_snapshot_id` before a later intent is admitted; model-369 v3.1 §3.3 has
the other instances' intents run in the same cycle. So admission refuses an
intent as `policy_facts_stale` only when `fact_snapshot_id` changed and so did
the intent's instance view, which the evaluation and the admission each project:
that instance's snapshot, the facts and catalog pools whose scope selects it
(its instance, server or game; a pool the catalog does not declare selects every
instance), the priority offsets for it or for every instance, its own task
states and outcomes, and every host. A change this contract describes for the
intent's own instance, server or game still refuses it.

**Left out of the projection (Workflow #428 S168-LB1a, since 0.12.55;
[v012-register.md](v012-register.md) §1.309; the coordinator's ruling 2 of 11-11, not Alice's
words; #419: one long list never stops the scheduler for every instance).** The projection of the
evaluation's `facts`, authoritative and forward alike, already leaves out three classes, each
consumed by a projection of its own: the policy instance keys, the priority offsets and the
run-duration samples. It leaves out two more:

1. **Every record under `inventory.list.`**, whatever its rows. A list reading is a selection's
   input, read by a select or judge step through its own snapshot ("List reading facts"), never
   the scheduler's; its one other reader is the host, from #455 P2 on (0.12.79, register §1.505),
   for a pool whose observation is of the kind `list_rows` (#455 P1, 0.12.78;
   [scheduling/README.md](scheduling/README.md), "A pool read from rows of a list"): before each
   evaluation, under the fact write gate, it reads the pool's instance's list at the evaluation's
   ledger position and hands the evaluation the number it computes from the rows, the pool's
   snapshot with the list's observation time, never the list; the list's key is left out for the
   instance (no fact refresh demand). No decision changes: no catalog predicate reads such a key,
   and a record list is unusable to the scheduler's selection document. The evaluation's `facts`,
   its `fact_snapshot_id` and an intent's instance view (above) no longer hold the lists, so a
   list's publication no longer makes an evaluated intent `policy_facts_stale`; from #455 P2 on a
   list that a pool reads changes that pool's number, which is in the identity and the view, so its
   new reading does. The catalog compile
   refuses a catalog that names a key under the prefix to read
   ([scheduling/README.md](scheduling/README.md), "Record lists and the projection"), so no
   predicate meets the gap at evaluation.
2. **Every other inline `record_list` record of more than 256 rows**, the policy's own bound,
   which stays: the evaluator's input check (`observed_fact_value_is_bounded`, which refuses the
   whole input that holds one) and the catalog schema's `maxItems` do not move. The store holds
   such a record since S168-LB1a (its row bound is 1024, "List reading facts", "Row bound").
   The projection leaves it out for every instance its scope applies to (an instance record for
   its instance, a server or game record for every instance of that server or game), so the
   evaluation never refuses its whole input for it. The host records one warning
   `policy_fact_rows_exceeded` (registered by S168-LB1a, a Warning `runtime.failed` record
   under the system links; `fact_key`, and `count` the record's rows) for each such record, the first time after a start that the projection
   leaves it out, and no more in that start: the warning is not carried on every decision (the
   coordinator's answer to question 3 of §1.309). A predicate that reads the key is Unknown for
   that instance, and the key raises no fact refresh demand: a reading cannot shorten a list, so a
   refresh would be asked for at every evaluation and never served. The predicate reads the key
   as missing (`fact_missing`): the record is not in its input. The host hands the evaluation
   the keys it left out, per instance they apply to (`LeftOutFacts`), and the fact refresh's
   demand skips them, from a catalog predicate, a pool and a selection document alike: the
   candidate keeps the reason its unknown read gives (`trigger_unknown`, `feedback_stop_unknown`,
   `selection_input_unknown`) and gets no `fact_refresh_*` reason, and the instance's reader is
   not asked for the key (S168-LB1a, [v012-register.md](v012-register.md) §1.311). What was
   warned of is kept in memory only, per record (the event that published it): a later
   publication of the key is another record, and a restart warns once more. Every other instance
   and every other key evaluate as before.

A ledger that holds no record under `inventory.list.` and no record list over 256 rows projects
byte for byte as before. Since 0.12.181 (Workflow #522 BOOK-B1) the projection also leaves out every
`session.book` record ("Resource book facts"), so its facts and their `fact_snapshot_id` are the same
with a book and without it.

**The resource books (Workflow #522 BOOK-B4a-3, since 0.12.190; the coordinator's rulings of 12-26).**
For each instance whose `scheduling.resource_book.enabled` is on ([runtime-config.md](runtime-config.md),
"Resource books"; off by default), the host reads `session.book` in the hold of the fact write gate the
facts are projected in, and hands the evaluation what each row says of its key's current record,
beside the facts and never among them ("Resource book facts", "What a row says to an evaluation";
[scheduling/README.md](scheduling/README.md), "Fact Refresh"). Two callers are given them, the
evaluation and the admission of its intents. Every other reader of these inputs (the pools' view, the
goal page, the targetable pools, the input identity of a position, the forward projection, the
strategy report) is given the records alone. The pools' view, when it is asked for the book (Workflow
#522 BOOK-B5-1, since 0.12.192; [runtime-interface.md](runtime-interface.md), "The pools of an
application"), also says beside each record what an evaluation then would be given of its key. It
reads the book in the hold its facts were projected in and notes nothing: what a key still waits for
("What a row cannot be trusted for") is forgotten by an evaluation alone.

- *Identity.* With a book given, the inputs' `fact_snapshot_id` is hashed once more with what each
  such instance's book gives, and an intent's instance view holds that of its own instance. So a run
  booked, a row stopped or the switch turned between an evaluation and an admission refuses that
  instance's intent `policy_facts_stale`; another instance's view holds nothing of that book, and its
  intent is admitted.
- *Marked rows* (Workflow #522 BOOK-B4b-4b, since 0.12.198). Where `scheduling.resource_book.spending` is
  on too, each row that may stand for the runs before it is handed over marked so, by the run that set it
  last ([resource-readings.md](resource-readings.md), "Bookings", *A row that stands for the runs before
  it*). It is judged in the same hold of the gate, by the catalog in force the caller holds, the memory of
  what readings matched, and whether every run that goes on on the instance has its lease; nothing is
  noted or written for it. With a row marked, what the instance's identity hashes holds each marked key
  and that run besides, so a mark given or taken back (the switch turned, a match, a drift, another
  catalog, a lease gone) refuses that instance's intent alone too. With `spending` off nothing of this is
  looked at, and the inputs and their identity are byte for byte those of `enabled` alone. No view is
  given a mark.
- *Off.* No book is read, nothing is handed over and nothing more is hashed: the inputs, their
  identity, every decision and every record are those without a book, byte for byte, whatever the
  books hold.

## Policy input authority

`validate_policy_input_authority` compares the registered alias set with the
configured static identity set (`policy_instance_metadata_untrusted` on any
difference) and requires every configured `host_id` to exist in
`resources.hosts` (`policy_resource_metadata_untrusted`). The configured
`available`, `capability_operation_ids` and `preferred_task_ids` are seeds, not
authority, and are not compared.

## Unchanged

The `facts` and `outcomes` sources of the configuration and their conflict
checks (`policy_fact_authority_conflict`, `policy_outcome_authority_conflict`),
the `ObservedOutcome` projection, the wire format, the eight key families and
the ledger event types are as before this slice.

## Priority offset facts

Workflow #308 slice 4a-2 adds manual priority offsets — a person's or an
agent's adjustment of a task's score (`EvaluationFacts.priority_offsets`,
`contracts/scheduling/README.md` "Score-Assisted Priority") — as ordinary
records of the `session.` family.

| Key | Value | Scope |
| --- | --- | --- |
| `session.task.<task_id>.priority_offset` | `integer`, the offset in milli | `instance` (that instance only), or `server` / `game` (a task-level offset for every instance of that server or game) |

**Publication.** Offsets travel through `PublishFact` / `PublishFacts` and the
normal fact rules (one scope and snapshot per observation, idempotent identical
retries, strictly newer observations, the store's bound of the offset's scope: 224 an instance,
16 a server or a game since Workflow #498, "Capacity ledger"; 256 for the host before it). The
publisher chooses the lifetime: an absent `expires_at_unix_ms` never expires;
a present one follows the usual TTL policy validation. On top of the ordinary
record validation the Runtime refuses, as the non-fatal request error
`priority_offset_invalid`, any offset record whose `<task_id>` breaks the
scheduling identifier charset (`^[a-z0-9][a-z0-9._:-]*$`, 1–128 bytes), whose
value is not an inline integer within ±1,000,000, or which declares
`invalidate_on` events (an offset ends by its TTL or by a newer offset, never by
an event). `FactRecord::priority_offset(scope, task_id, offset_milli,
observed_at_unix_ms, source_detector)` builds a record without expiry whose
snapshot id and bundle hash are the SHA-256 of that content.

**Origin exception.** Until Workflow #434 LAB-6S1b (0.12.58) the request origin
gate of `PublishFact` / `PublishFacts` accepted an observation whose every key is
a priority offset key from `(agent, adapter)`, `(user, ui)` and `(cli, cli)`, and
any other observation from `(agent, adapter)` only (`invalid_agent_dispatcher_origin`,
retired). Since then `RuntimeRequest::validate()` judges no origin
([lab-two-entries.md](lab-two-entries.md) §2.4): every client envelope publishes
either. An observation that mixes offset keys with other keys is still refused
from every origin as `fact_origin_mixed`.

**Ledger.** An offset-only observation published by a request keeps that
request's source and actor on its `fact.published` event (origin module
`fact-store`), so the ledger shows who set the offset; its links carry the
request and correlation identities as for every request publication. Every
other `fact.published` event keeps source `runtime` and actor `runtime`. No
event type is added.

**Projection.** `project_authoritative_policy_inputs_with_gaps_under_gate` reads
the active offset records at the projected ledger position whose scope applies
to at least one projected instance. An instance-scoped record becomes the entry
`{task_id, instance_id: <alias>}`; a task's single server- or game-scoped record
that applies to every projected instance becomes the task-level entry
`{task_id, instance_id: null}`, which the evaluator overrides per instance with
an instance-level entry. When a task's server/game records apply to only part of
the projected instances, or several apply, a task-level entry cannot express
them, and every projected instance instead gets its own entry from its most
specific record (instance over server over game). `origin` is `user` when the
publishing event's actor is `user` or `cli`, `agent` otherwise; `observed_at_unix_ms`
is the record's. For a cycle evaluated by `evaluate_policy_cycle` an offset
whose `expires_at_unix_ms` lies before the evaluation instant is not passed; its
expiry does not by itself wake the evaluator. The other projections (admission,
policy input identity, strategic report) pass every active offset. An entry that
collides with a statically configured `priority_offsets` entry of the same task
and instance is refused as `policy_fact_authority_conflict`. A record whose task
identifier or value breaks the publication rules (only possible for a record
published before those rules) fails the projection as `priority_offset_invalid`.

Offset keys are never overlaid as ordinary `facts` of an evaluation or of a
forward projection, and a catalog predicate or a selection document cannot
observe them as facts. The forward projection receives no store offsets.

**Unknown tasks.** An offset whose task the active catalog does not declare is
still passed (the evaluator ignores it). A cycle evaluated by
`evaluate_policy_cycle` reports each such task once: one extra `TaskDecision`
of that task with no instance, eligibility `unknown`, state `blocked`, no rank
and the single reason `priority_offset_unknown_task` (warning; value `task_id`). It is not an error,
selects nothing and reaches no dispatch intent or ledger event.

**Identity.** `combined_policy_snapshot_id` hashes, next to its previous
inputs, the `(scope, task_id, offset_milli, observed_at_unix_ms)` tuple of every
offset record the projection consumed, so a changed offset changes the
`fact_snapshot_id` and an already evaluated dispatch is refused as
`policy_facts_stale`. Without offsets the hashed input is exactly the previous
one, so identities of offset-free inputs are unchanged. This is not a wire
change.

**Configured game.** For the default scope of the Lab's `offset`, the control
plane status (`RuntimeInstanceStatus.game_id`) names the game of each
instance's configured policy identity; it is absent when the host runs without
policy inputs.

## Resource target policy facts

Workflow #308 RT-S1a stores an instance's resource target policy as the instance fact
`session.resource_targets` (`contracts/resource-targets.md`).

| Key | Value | Scope |
| --- | --- | --- |
| `session.resource_targets` | `record_list`: a `policy` header, `target` rows and `task` rows; for an `actingcommand.resource-targets.v3` record (Workflow #455 G-R2a, since 0.12.60) also `entry` rows | `instance` only |

**Rows and bounds** ([resource-targets.md](resource-targets.md), "Storage"). A v1 or v2 record
holds at most 1 + 16 + 128 = 145 rows. A v3 record, the goal document's value store, holds at
most 1 header, 16 `target` rows, 128 `task` rows and 96 `entry` rows, 241 rows, inside the 256
rows of a record list the scheduler's input takes ("Projection into the evaluation": a longer list
is left out of the evaluation), and at most 14 fields a row; an `entry` row's `value_json` is a
canonical text of at most 1024 bytes, the fact string bound. Its `target` and `entry` rows name
who set them (`set_unix_ms`, `channel`, `initiator`), which the Runtime writes from the request,
never from the document. A v3 record is stored without expiry; no key and no file is added.

**Formal entry.** Only `ApplyResourceTargets` and, since Workflow #463 V3 (0.12.61), `EditGoal`
write it, through `publish_facts` with the request's origin on the `fact.published` event (for
`ApplyResourceTargets`, as before, source `adapter`, actor `agent`; `EditGoal` compares its `expected_version` with the record's own sequence, `0` without a record,
the version `GoalView` answers; [resource-targets.md](resource-targets.md), "One value by name").
An ordinary
`PublishFact` / `PublishFacts` record of this key is refused before the fact write gate as the
non-fatal `resource_targets_formal_entry_required`. A configured policy input fact or a
forward projection caller's fact of this key is refused as `resource_targets_key_reserved`:
configured, it fails every authoritative projection (and so the daemon's first evaluation).

**Replay.** Under the fact write gate, after the store is synchronized, a policy whose
`resource_bundle_hash` (the policy's SHA-256 hex) equals the active, unexpired record's appends
nothing and answers the active revision (`FactPublication { replayed: true }`); otherwise the
active record's sequence is the new policy's `previous_version`.
`InstanceFactStore::active_revision(scope, key)` reads the active record with the sequence and
id of its event. Workflow #455 T1-R (since 0.12.60): in the same hold, before the replay, an
`ApplyResourceTargets` that names `expected_version` has it compared with the active record's
sequence (`0` without a record; since Workflow #455 G-R2a, the version `ResourceTargetView`
answers in every state: `0` whenever it shows no `active`, a withdrawal and a v3 record of
entries alone included; before G-R2a a withdrawal compared with its own sequence); another is `fact_observation_version_conflict` with `fact_key`
and `current_version`, nothing appended, as `EditPackSchedule` compares its list ("Pack schedule
facts"); without the member nothing is compared. Workflow #455 G-R2a (since 0.12.60): in the same
hold, before the comparison, the active record is read and the record the document writes is
composed over it (resource-targets.md, "Applying a document"): a v1 or v2 document over a record
that is not v3 writes exactly what it wrote before; over a v3 record a v2 document's targets
replace the stored ones and the stored entries are kept, and a v1 document is refused at
`/schema_version`.

**Projection.** The key is not excluded from the overlay: an unexpired or expired policy is an
ordinary overlaid fact, so it reaches `EvaluationFacts.facts`, the combined
`fact_snapshot_id`, admission staleness and forward projections. It takes one of the instance's
own active facts (224 an instance since Workflow #498, "Capacity ledger"; one of the host's 256
before it). The evaluator scores it as `contracts/resource-targets.md`
("Evaluation") states; a server- or game-scoped record of the key, which only an ordinary
publication before RT-S1a could write, is never a policy: it is ignored with the reason
`resource_target_policy_ignored` on the candidates of every instance it covers.

## Goal records facts

Workflow #455 RR2 (since 0.12.94; [v012-register.md](v012-register.md) §1.537;
[standard-pack-goals.md](standard-pack-goals.md), "The records entry"). A `records` entry of a
game root's `goals.json` takes records, each whom to raise (a key of the entry's table in the
root's `goal-tables.json`) and to where (a position of each of the key's ladders it names). An
instance's records of all its records entries are one instance fact. Since Workflow #455 RR3
(0.12.95, §1.538) the host computes from them, before every evaluation, what the recorded
characters still need, and gives it to the evaluator in memory
([standard-pack-goal-tables.md](standard-pack-goal-tables.md), "What is computed"); no evaluator
reads the record itself ("Projection", below).

| Key | Value | Scope |
| --- | --- | --- |
| `session.goal_records` | `record_list`: one `header` row, then one `record` row for each record | `instance` only |

**Rows**, in this order:

```text
{row: "header", schema_version: "actingcommand.goal-records.v1", instance}       one header
{row: "record", entry, key, to, set_unix_ms, channel [, initiator]}               one per record
```

- `instance` is the fact's instance; `entry` the records entry's name (an entry name's form); `key`
  a key of its table (1 to 128 bytes without a control character); `to` the record's target in its
  canonical text: compact JSON, the members of every object in ascending byte order of their
  names, each position an array of whole numbers, at most 1024 bytes (the fact string bound), for
  example `{"grade":[2],"mastery":{"1":[1]},"skill":[3]}`. `set_unix_ms` (an integer), `channel`
  and `initiator` say who set the record and when, written by the Runtime from the request and
  never from the value, as a v3 `entry` row's are ([resource-targets.md](resource-targets.md),
  "Storage").
- At most 128 `record` rows over all the instance's records entries (with the header 129 rows,
  inside the 256 rows of a record list the scheduler's input takes), 6 or 7 fields a row. An
  entry's records stand in the order the value gave them; a set of an entry replaces its records
  where the first of them stood, else adds them after the others; every other record is kept as it
  is stored, with who set it.
- The reader is strict: exactly one leading header of this version naming the fact's instance,
  then rows of exactly their fields and forms, no key twice under one entry; anything else is
  unreadable, which only a fault of the Runtime writes (a set of a records entry is then refused
  `goal_value_invalid` with `record_unreadable`; fix round 1: a clear of a records entry the page
  declares rewrites the record as the header alone, the way out of it,
  [runtime-interface.md](runtime-interface.md), "Goal request kinds"). It holds the rows to their form only, never to
  the root in force: a record whose entry, key, column or position the root no longer declares is
  read back as it is (the computation of needs applies no such record and says why,
  `goal_records_not_applied`).

The record: `scope` the instance and `key` `session.goal_records`; inline content; observed at
the Runtime's clock at the request; no expiry and no TTL policy; `confidence_milli` 1000;
`source_detector` `runtime.goal-records`; `source_snapshot_id`
`snapshot:goal-records:<sha256 hex of JSON (scope, key, identity, observed_at)>`; `schema_version`
`fact.v1`; `resource_bundle_hash` the record's identity, the lowercase hex SHA-256 of the JSON
`[schema_version, instance, [[entry, key, to], …]]` of its records in their order (who set them is
not part of it); `invalidate_on` empty.

**Formal entry.** Only `EditGoal` writes it ([runtime-interface.md](runtime-interface.md), "Goal
request kinds"), in one hold of the fact write gate, through `publish_facts` with the request's
origin on the `fact.published` event, as it writes `session.resource_targets`. An ordinary
`PublishFact` / `PublishFacts` record of this key is refused before the fact write gate as the
non-fatal `goal_records_formal_entry_required`. A configured policy input fact or a forward
projection caller's fact of this key is refused as `goal_records_key_reserved`: configured, it
fails every authoritative projection. A record the edit composed that does not read back is the
refusal of that request alone, `goal_records_record_invalid`, nothing appended and nothing
latched; a record the Runtime cannot encode is that code, fatal.

**Replay and version.** A record whose `resource_bundle_hash` equals the active one's appends
nothing and answers the active revision, as a resource target policy's does. The record's own
version is the sequence of the `fact.published` that holds it, `0` without one; the goal page's
version is the greater of it and the `session.resource_targets` record's
([resource-targets.md](resource-targets.md), "One value by name").

**Projection.** As `session.resource_targets`, the key is not excluded from the overlay: the
record is an ordinary overlaid instance fact, so it reaches `EvaluationFacts.facts`, the combined
`fact_snapshot_id`, the instance's view in admission staleness (`policy_facts_stale`), the
`FactsChanged` trigger and forward projections, and is loaded at the start as every tagged
instance record. No policy code reads the record itself: the key names nothing the evaluator
reads. Since Workflow #455 RR3 (0.12.95) the host reads it from the store with its own reader,
before every evaluation and at an admission, and the needs it computes from it weigh the
producers of what the recorded characters lack ([resource-targets.md](resource-targets.md),
"Needs computed from the records"); their identity is in the instance's decision identities and
its view. A change of an instance's records between an evaluation and an admission makes that
instance's evaluated intents `policy_facts_stale` and wakes a cycle, as a change of its resource
targets does. As for `session.resource_targets`, the catalog compile does not refuse a predicate
that names the key. An instance without the record projects, hashes and decides exactly as before.

**Where the two keys differ.** The goal records record has no expiry and no withdrawal: its
version is always its own sequence (`EditGoal`'s, not `ResourceTargetView`'s judgement); it has
one writer, not two; no evaluator reads it; and a server- or game-scoped record of the key
cannot be written, so it has no counterpart of `resource_target_policy_ignored`. Its codes are its
own because those of `session.resource_targets` name that key.

**A fact reader** (`InstanceFactSnapshot`, `InstanceFactView`, the Lab's `facts`) shows the record
as the instance's fact, its rows as stored: that is how a client reads the records back in this
release, since the goal page lists no records entry.

## Resource reading facts

Workflow #335 S5b. A package's resource readings (`contracts/resource-readings.md`) are
written by the host, through `publish_facts`, after a run that succeeds with a confirmed
settlement. Each reading is one observation with one instance-scoped `resource.` or
`inventory.` record. Its origin is the Runtime's own (source and actor `runtime`, origin module
`fact-store`), with system links. The observation time is the capture time of the frame the
reading was taken on (Workflow #384 D2-S2: a mark may stand on any page of the task), the TTL is
the declared `valid_for_ms` and `invalidate_on` is empty. The store
accepts or refuses it like any other observation. No write site is added: the host terminal
calls the existing `publish_facts`.

## List reading facts (Workflow #428 S168-4)

Written ahead of its code by S168-0 and built by S168-4 (Runtime 0.12.50;
[v012-register.md](v012-register.md) §1.291). A package's list readings and field lists
([resource-readings.md](resource-readings.md), "List readings" and, from Workflow #450, "Lists
from fields") are written by the host, through
`publish_facts` with the publication purpose of a list reading, the prefix's one entry, after a
run that succeeds: one observation per list with one
instance-scoped record, its origin the Runtime's own (source and actor `runtime`, origin module
`fact-store`), with system links. The observation time is the capture time of the viewport the
list's end check passed on (for a field list, of the frame its end was read on), the TTL the
declared `valid_for_ms`, and `invalidate_on` is empty.
The store accepts or refuses it like any other observation.

| Key | Value | Scope |
| --- | --- | --- |
| `inventory.list.<name>` | `record_list`, one row `{<key_column>: <string>, <column>: <boolean, integer or string>, …}` per position of the list, at most 1024 rows (since S168-LB1a, 0.12.55; 256 before it), in ascending byte order of the key | `instance` only |

- **Family.** The keys are of the `inventory.` family; no family is added. They are the only
  `record_list` records a package's reading writes, by a list reading or a field list.
- **Row bound (S168-LB1a, since 0.12.55; [v012-register.md](v012-register.md) §1.309, §1.311).**
  The rows of any `record_list` record of this store are bounded by a constant of their own, 1024
  (`MAX_FACT_RECORD_LIST_ROWS`, in `crates/actingcommand-contract/src/fact.rs`), no
  longer by `MAX_FACT_RECORDS`. `MAX_FACT_RECORDS` stays 256 and keeps bounding what it bounds
  besides: the records of one observation, of an `InstanceFactSnapshot` and of an
  `InstanceFactView`. The byte bounds do not move: 512 KiB an observation, 64 fields a row,
  1024 bytes a string, the 1 MiB frame. Since S168-LB1a each reader checks:

  | Reader | Rows of a record list | Records |
  | --- | --- | --- |
  | the record's own check (`FactValue::validate`): every write and publication, a client's publication (`fact_record_invalid`), the host's check of a list before it publishes (`contained_task_resource_reading_rejected`), the decode of a `fact.published` ledger record (`validate_fact_observation`), a snapshot's and a view's check of each record, the client's check of an `InstanceFactSnapshot` answer | the new constant, 1024 | — |
  | an observation (`validate_fact_observation`) | — | `MAX_FACT_RECORDS`, 256 |
  | `InstanceFactSnapshot::validate`, `InstanceFactView::validate` | — | `MAX_FACT_RECORDS`, 256 (since Workflow #498 the store's bounds of an instance, its server and its game add up to it, "Capacity ledger") |
  | the kernel's list reading (`MAX_LIST_READING_ROWS`) | 1024, equal to the new constant | — |
  | the scheduler's input (`observed_fact_value_is_bounded`) and the catalog's predicate value (`maxItems`) | 256, the policy's own (the projection leaves a longer list out, "Projection into the evaluation") | — |
  | a key whose own contract bounds its rows (`session.remedy.choices`, `health.run_duration`) and the runtime fact store, a store of its own (`MAX_RUNTIME_FACT_RECORD_ROWS`, [runtime-fact-store.md](runtime-fact-store.md)) | its own bound, 256 | — |

  A key whose contract states only "the `record_list` bound" takes 1024 with it, unless its own
  write rule says otherwise ("Pack schedule facts").
- **Whole or not at all.** A record holds every position the list showed. A list that could not
  be read whole (an unread position, a repeated key, more than 1024 positions, before S168-LB1a
  more than 256; from Workflow #450, a field list's unresolved or repeated row, or a start or end
  not seen) is never written,
  in part or as an empty list: the previous record, or none, stays. So in a usable record a key
  without a row is not present, and a record that is missing, expired, stale or below a reader's
  floor is unknown, never an empty list ([selection-policy.md](selection-policy.md), "Facts and
  unknown", "Record lists"). An empty record is a list read whole that showed no position.
- **Reserved prefix.** Only the host writes under `inventory.list.`, and only the `record_list`
  of a list reading or of a field list. `PublishFact` and `PublishFacts` of such a key are refused as
  `list_reading_key_reserved` (non-fatal, `fact_key`), before the fact write gate, with nothing
  appended, from every client envelope (since Workflow #434 LAB-6S1b every one may publish
  facts: the agent dispatcher's (Agent, Adapter), the CLI's (Cli, Cli), the console's
  (User, Ui) and the Lab's (Lab, Lab); before it only the first reached the Runtime with such a
  key, the others being refused when the request was formed, `invalid_agent_dispatcher_origin`)
  and on the Runtime's own ordinary publication path. A mark's `fact_key` or `capacity_fact_key` under the prefix is refused at the
  declaration gate and at admission (`resource_reading_fact_key_invalid`,
  `resource_reading_capacity_fact_key_invalid`; [resource-readings.md](resource-readings.md),
  "Capacity and reserved keys"), so no reading writes an integer there.
- **Projection.** An ordinary instance fact: visible to `InstanceFactSnapshot` and `ac_facts`,
  carried with its rows in the snapshot of a select or judge step whose document declares it,
  and loaded at the start as every tagged instance record. No catalog predicate and no
  scheduling consumer reads it: record lists stay unusable to the scheduler (a pool read from rows
  of a list, #455 P1, gets a number the host computes from them before each evaluation, from #455
  P2 on, 0.12.79). Since S168-LB1a
  (0.12.55) the scheduler's projection leaves the prefix out altogether ("Projection into the
  evaluation", "Left out of the projection").
- **Capacity.** One active fact identity per list per instance, however many rows and however
  often they change; booked in the capacity ledger below.
- **Account data.** The rows say what the instance's account holds. They stay in this store and
  the ledger; no Runtime path writes them to a repository, a report file or any other surface.

## Display facts

Workflow #392 DA-A (model 392 v1.1, sections 8.1 and 12.1): a device instance's display is
recorded, never checked. No frame is refused for its aspect ratio; its aspect ratio must still
match the logical display it was captured from (`contained_task_geometry_frame_display_mismatch`),
and (Workflow #392 DA-2a) the display adapter must be able to map it onto its package
([display-adapter.md](display-adapter.md) section 8; `display_map_unresolved`).

| Key | Value |
| --- | --- |
| `display.frame_extent` | `record_list`, one row `{ "width": <integer>, "height": <integer> }`: the device frame |
| `display.rotation` | `string`: `r0`, `r90`, `r180`, `r270`, or `unknown` when the capture source does not provide the rotation |
| `display.orientation` | `string`: `landscape` (width greater than height), `portrait` or `square` |
| `display.aspect` | `record_list`, one row `{ "width": <integer>, "height": <integer> }`: the frame reduced by the greatest common divisor of its width and height (2340x1080 is 13:6) |

**When.** The host writes the four keys when a contained task's first frame passes its task
geometry (`task.geometry_observed` with conclusion `pass`), and (Workflow #392 DA-2a) again when a
later frame of the run changed its size, rotation or insets and its geometry, read again
(`changed`), passes, for an instance bound to a device:
physical provenance and a device endpoint, the instances whose connection is self-checked
("Backend self-check availability" above). A fixture simulation and a provider without a device
endpoint record nothing.

**Record.** Scope `instance { instance_id: <alias> }`; one observation of the four records
through the internal publish path (`publish_facts`: system links, source and actor `runtime`,
origin module `fact-store`); the host clock as `observed_at_unix_ms`; no expiry, no TTL policy,
no `invalidate_on`; `confidence_milli` 1000; `source_detector` `runtime.display-adapter`;
`schema_version` `fact.v1`; `source_snapshot_id` `display:<digest>` and `resource_bundle_hash`
`<digest>`, the lowercase hex SHA-256 of the alias and the four values. The record carries
dimensions and rotation only, never a device identifier.

**Idempotency.** When the instance's active records of the four keys already hold these values,
nothing is appended, so the same display at the next run or after a restart leaves the ledger
unchanged; any changed value publishes all four again.

**Failure.** A refusal of the publication (for example `fact_observation_not_newer` after a
wall-clock step back) fails the run under its `task.geometry_observed` record, before any input;
a fatal refusal marks the Runtime fatal as every `publish_facts` does.

**No reader.** `display.aspect` is recorded only: no Runtime code reads it to decide anything
(architecture guard `da_a_t3_display_aspect_has_no_reader`).

## Display calibration (Workflow #522 C3, since 0.12.184)

The only state of a [first-run calibration](display-adapter.md#15-first-run-calibration)
is the instance's `display.calibration`, one inline `record_list` from
`runtime.display-calibration`, with full confidence and no expiry or invalidation.
The Runtime is its only writer. Any other publication is refused before the fact write
gate (`display_calibration_key_reserved`, `fact_key`), the whole publication unwritten.
The fact is excluded from the policy projection, as the resource book is.

The first row is `{row: "header", schema_version: "actingcommand.display-calibration-record.v1"}`.
One to sixteen rows follow, oldest first. Each carries:

- The frame's integer `width`, `height`, its `rotation` (`unknown`, `r0`, `r90`, `r180`, `r270`),
  and the four pixel insets (`left`, `top`, `right`, `bottom`) together when observed.
- The rule's `anchor_area` (`screen` or `safe_area`), `generation` and the declaration's
  `digest`. These and the frame fields are the exact key of one stored measurement.
- `factor_milli`, `score_milli` (the weakest mark), `misplaced_px` (the worst residual),
  `page`, `run` and the timestamp `measured_at_unix_ms`. No picture is stored here.

A malformed header, row or duplicate shape invalidates the entire record: one warning
`display_calibration_record_unreadable` per run, with the alias, key and JSON pointer.
The entries that only read the record (a Lab request, a recovery ladder's comparison,
`DisplayRuleView`; [display-adapter.md](display-adapter.md#15-first-run-calibration)) take
it as holding no row too, and never write the key.
The next successful measurement writes a fresh record. Under the fact write gate a
successful run measurement replaces the matching row, or appends one and drops the oldest
if needed. Its observation advances beyond the prior revision even if the clock has not
moved. A refused publication fails the capture; no input is made on the measurement.

## Reading the seeds

The seeds are visible as `fact.published` events of origin module `fact-store`
and source `runtime` in the ledger, through `RuntimeHost::instance_fact_snapshot`
for one instance context, and through the general read below.

**The instance fact read** (Workflow #389 MCP-4, [v0.12.0 register](v012-register.md) W2).
`RuntimeOperation::InstanceFactSnapshot { instance }` names a registered instance alias
(another is refused `instance_unknown`) and answers `RuntimeResult::InstanceFactSnapshot
{ snapshot, source }`. `snapshot` is an `InstanceFactView {instance_alias, server_id?,
game_id?, records}`: every active record of the instance's own scope and of the server and
game its policy identity binds it to (`policy.facts.instances`), read under the
`fact_write_gate` after the store caught up with the ledger, ordered by key, then scope. A
Runtime without a policy section binds no server and no game: both are absent and only the
instance's own records apply. The view carries no ledger position and no snapshot id
([ledger-observer.md](ledger-observer.md) §13); `source` is the read's
`RuntimeStateSource` (register W1, [runtime-state-observation.md](runtime-state-observation.md)).
The read appends nothing; a reply larger than the host's `maximum_frame_bytes` is refused
`instance_fact_snapshot_too_large_for_frame` (receipt state `denied`, not fatal).

The Lab's `facts <alias|instance_id|ADB port> [--prefix <prefix>]` and MCP `ac_facts` with
`instance` resolve the selector with
one status read and print `{scope, read_at_unix_ms, snapshot, records_total, records_kept}`:
`read_at_unix_ms` is the source's `sampled_completed_at_unix_ms`, against which each record's
`observed_at_unix_ms` and `expires_at_unix_ms` tell its freshness; `--key-prefix` keeps only
the records whose key starts with it.

**The frame bound with long lists (Workflow #428 S168-LB1a, since 0.12.55;
[v012-register.md](v012-register.md) §1.309; the coordinator's ruling 3 of 11-11, not Alice's
words).** A read without the request member `page` answers one instance whole in one frame, and
keeps its explicit refusal past it (`instance_fact_snapshot_too_large_for_frame`); since Workflow
#503 FACT-P (0.12.105) the read also answers in pages, below. What fits, by the read-only
survey's measurement of the serialized records (register §1.309): all of an instance's records
together hold about 6,000 list rows of the key and 3 short columns (about 5 lists of 1024 rows) or
about 2,900 of the key and 8 (about 2 such lists), less what its other records take; a row of the
key and 63 columns takes about 2.6 KB, and one such list stops at the observation's 512 KiB near
200 rows ([resource-readings.md](resource-readings.md), "List readings", "Rows").

A read by key prefix must be filtered before the frame is built. **Before S168-LB1a it was
not:** the request named only the instance (`InstanceFactSnapshot{instance}`), the host builds and measures the whole
view, and actingctl's `facts --key-prefix` and its `ac_facts` with `key_prefix` dropped the other records
only after the answer arrived, so a prefix read of an instance whose whole view is over the frame
is refused as the whole read is. S168-LB1a (since 0.12.55) adds the optional request member
`key_prefix` (an
instance fact key prefix, the CLI's and the MCP tool's value): the host keeps only the records
whose key starts with it, then builds and measures the view, and the answer carries the optional
`records_total`, the instance's records before the filter, so `records_total` and
`records_kept` print as before; the Lab's `facts <instance> --prefix` and `ac_facts` with
`prefix` send it. A request without the member answers and serializes as before, and its
answer carries no `records_total`. Both are `runtime-client` 7 shapes
([component-interfaces.md](component-interfaces.md), the `runtime-client` row 7). `actinglab replay --facts` still needs the answer read
without a prefix; since FACT-P the answer `facts --instance` prints is read in pages, so it holds
an instance over the frame too.

**Pages (Workflow #503 FACT-P, since 0.12.105, `runtime-client` 16;
[v012-register.md](v012-register.md) §1.563; [component-interfaces.md](component-interfaces.md),
the `runtime-client` row 16; the coordinator's rulings, not the owner's words).** The request member
`page: {after?: {key, scope}}` asks for one page of the view, the records after `key_prefix` kept
them: those of the view's order (key, then scope: instance, server, game) after the cursor
`after` (absent: from the first record), up to the record that would make their serialized bytes,
each with its separator, pass 768 KiB (`MAX_INSTANCE_FACT_PAGE_BYTES`; three quarters of the host's
frame where that is less, never with the frame of 1 MiB), and at least one record while any remain
(a record is at most an observation's 512 KiB, so a page fits the frame). The answer then carries
`page: {view_records, next?}`: how many records the view held when the page was read, and the
place of the page's last record when records are left after it, the next page's `after`; `next`
is absent on the last page, and a cursor at or after the view's last record answers no record.
`records_total` keeps its meaning (the instance's records before the prefix, with a prefix only).
A page past the frame all the same (one record and the answer's own members) is refused
`instance_fact_snapshot_too_large_for_frame`, as the whole read is.

- **Keyset, no snapshot.** Each page reads the store as it is when that page is read, under the
  fact write gate, after the store caught up with the ledger; each record keeps its own
  `observed_at_unix_ms` and expiry. A record that stays in the store while a reader reads the
  pages comes exactly once; one changed meanwhile comes as the page that covered its place read it
  (a change at a place already read is not seen again); one added at a place already read, or
  removed after its page, is answered as the store was at that page. No record comes twice: the
  places strictly increase and the view names a place once. **A reader that needs one instant
  reads without `page`.**
- **Without the member** the request serializes and is answered byte for byte as before, its
  refusal included: a client of 15 neither sends nor receives anything new.
- **A cursor** names an instance fact key and a scope; one of another form is refused at the
  request's validation (`invalid_fact_key`, `invalid_fact_token`). A cursor is a place, not a
  version: a record removed or added at it does not refuse it.
- **The order** (fix round 1) is one comparison, `fact_view_order` of the contract (key, then
  scope): the store sorts an instance's view and its snapshot by it, and a cursor's `precedes`, by
  which the host cuts a page and the client checks one, calls it. The host keeps a page's records
  among the store's own and clones only those it answers.
- **Readers.** The Lab's `facts` of an instance (CLI and MCP `ac_facts` with scope instance; fix
  round 1, the coordinator's ruling) reads the view without `page` first, the request of a client
  of 15: an answer that fits one frame is answered as it is, one instant's view. Only when that read
  is refused with its own refusal past the frame (`instance_fact_snapshot_too_large_for_frame`)
  does it read every page and answer the whole view as before, its time the last page's; when the
  pages disagree (a page's `view_records` or `records_total` differs from the first page's, or a
  record was observed after the first page was read), the answer carries the warning
  `instance_facts_view_changed`, which names the read without pages, narrowed by `key_prefix` until
  it fits, as the way to one instant. `remedy get` and `remedy lift` (CLI, `ac_remedy_get`,
  `ac_remedy_set` with `lift`) ask the prefix `session.remedy.choices` and keep the key's records,
  so an instance whose other facts pass the frame is answered; record hold's display read asks its
  one key already.
- **An older Runtime** (before 0.12.105) cannot decode the member: it ends the connection. It sees
  the member only from a reader whose read without pages it has already refused past the frame:
  every read that fits its frame is answered as before. The page it drops is answered by the
  read's own refusal, with the drop (`runtime_operation_unsupported` once the same owner answers
  the reconnect) as its related failure; the reader is never told `runtime_operation_unsupported`
  on top.

## Capacity ledger (Workflow #383 AO-0; a bound per scope since Workflow #498 FACT-CAP, 0.12.76)

**The bound follows the scopes** (Workflow #498, [v012-register.md](v012-register.md) §1.496; the
coordinator's ruling on board #498, not the owner's words). Before 0.12.76 the store held at most
256 active facts for the whole host, one constant shared by every instance. Since then no number is
shared by the host: the facts stored under exactly one scope are counted against that scope's own
bound (`crates/runtime-host/src/fact_store.rs`), contract constants, not settings:

| Scope | Its facts are | Bound | Constant |
|---|---|---|---|
| one instance (`instance { instance_id }`) | the instance's own facts | 224 | `MAX_INSTANCE_FACTS` |
| one server (`server { server_id }`) | the server's facts, whatever instances they apply to; written only by clients, under the scope their request names: priority offsets, pack schedules, any key a client publishes (the families below); the Runtime publishes nothing under a server | 16 | `MAX_SERVER_FACTS` |
| one game (`game { game_id }`) | the game's facts, whatever instances they apply to; written only by clients, as a server's, and remedy choices besides; the Runtime publishes nothing under a game | 16 | `MAX_GAME_FACTS` |

- **Counted once.** A server- or game-scoped fact counts once, against its server's or its game's
  bound, never against the instances it applies to. The host's bound is what follows: 224 for each
  instance with facts, and 16 for each server and each game with facts. An instance added brings
  its own 224 and takes no room from another; an instance at its bound is refused its own new keys
  only (`fact_store_capacity_exceeded`, a request's refusal, nothing evicted; since 0.12.103 only
  when its facts expired for more than seven days do not cover them, "Expiry reclamations"), and
  every other instance's readings go on. A key already active in its scope is always replaced in place.
- **Why 224 and 16.** The three add up to 256 (`MAX_FACT_RECORDS`,
  `crates/actingcommand-contract/src/fact.rs`), the records one `InstanceFactSnapshot` (the fact
  projection of a run and of an admission) and one `InstanceFactView` (the general `facts` read)
  may hold. An instance's snapshot holds its own facts and those of its server and its game, so
  with every scope at its bound it holds exactly 256 and stays valid. An instance's own bound of
  256 or more would let a full instance with any shared fact outgrow its snapshot
  (`fact_snapshot_invalid`, which halts the Runtime) unless the snapshot's bound moved, which a
  reader of 0.12.75 checks. So the 256 that bounded a host now bounds what one instance holds, its
  shared facts included, and its own facts take 224 of it.
- **What counts.** Active facts. An invalidated fact holds no room (its latest observation time is
  still kept for "not newer"); an expired one stays active and counts until a newer observation of
  its key or an invalidation replaces it, or (since #503 FACT-R, 0.12.103) until a publication that
  needs its scope's room reclaims it, seven days after its expiry at the earliest and never while a
  condition of the active catalog reads its key ("Expiry reclamations"). Before 0.12.76 a publication's check counted every identity the store had ever
  seen, never reclaimed.
- **Where it is checked.** A publication's check (`preview_observation`, `preview_publish`) refuses
  an observation whose scope's active facts and its keys not yet active there would pass the
  scope's bound, before the fact write gate appends anything; since 0.12.103 it first counts the
  room a reclamation planned for the publication frees (`plan_expiry_reclamation`), and refuses as
  before when there is none ("Expiry reclamations"). The start's load, the replay and the
  history at a ledger position take what the ledger holds up to 256 facts of one scope, the most
  one snapshot holds, and stop past it as before (fatal `fact_store_capacity_exceeded`). Every one
  of these checks compares the count with the bound only for a key the scope does not hold: an
  observation that brings none is never compared, and an invalidation compares nothing. A store
  written before 0.12.76 held at most 256 facts in all, so it loads whole, a scope past its new
  bound included (an instance past 224, a server or a game past 16); such a scope takes no new key
  until it is under its bound again, while every key it holds is still replaced in place and
  invalidated.
- **Tombstones** follow the same rule: at most 256 of each scope in memory
  (`MAX_RECENT_FACT_TOMBSTONES`), the scope's oldest written one dropped first; the State
  document's tombstone still refuses a dropped one's snapshot, as before. A scope's pending
  invalidations never outnumber its active facts, so dropping is never blocked (with one bound for
  the host, a trigger shared by more than 256 facts would have blocked it,
  `fact_tombstone_compaction_blocked`).
- **It says so before it refuses.** An instance whose own active facts reach 80% of its bound
  (`FACT_CAPACITY_WARNING_FACTS`, 180 of 224) is reported once: one Warning `runtime.failed`
  `fact_store_capacity_share_reached` under the instance's links (system links alone for an alias
  no registered instance has), `instance_id` the alias, `count` its own active facts, `limit_count`
  its bound, also handed to the daemon's log. The publication that reaches the share writes it
  after its own record; every publication, under the fact write gate and before its check, first
  writes what is due, so an instance found at or past the share by a start is reported before the
  store can refuse it anything. None more until its count falls back under the share (an
  invalidation); its next rise is reported again. The episodes are kept in memory, so a start
  reports an instance at or past the share once more. Nothing is refused for the warning. A server
  or a game at its bound is refused without a warning of its own: their facts are written by
  persons and agents, who get the refusal as their answer.
- **What a larger store meets.** The scheduler's projection takes up to 16,384 facts
  (`MAX_EVALUATION_FACTS`), room for about seventy instances at their bounds. The console's project
  read (`ProjectInterface`) answers every active fact of the host in one response of at most
  768 KiB and refuses past it (`project_interface_response_too_large`, Denied, as it already did
  for long lists): at about 600 bytes an ordinary record, some 1,200 records fill it, so a host with
  many instances near their bounds needs that read paged, a later slice's work. The `facts` read of
  one instance and a run's snapshot are bounded as above.
- **Booking.** Every slice that adds keys to this store books them here first (LEDG §3.1, AO-0 row),
  in its family's row, against the bound of the scope it writes: an instance's rows against 224, a
  server's or a game's against 16. A slice that would push one instance's booked rows past 224, or
  one server's or game's past 16, stops and reports instead of merging; the store keeps refusing,
  not evicting (a reclamation takes only facts expired for more than seven days, each by its own
  record, and is no room to book against).

**An instance's own facts** (instance *i*, against 224):

| Family | Keys | Rows | Slice |
|---|---|---|---|
| policy instance seeds | `session.instance.available`, `.capabilities`, `.preferred_tasks` | 3 | existing (#313) |
| resource target policy | `session.resource_targets` | 1 | existing (#308 RT-S1a) |
| goal records | `session.goal_records` | ≤ 1 ("Goal records facts" above) | #455 RR2 |
| priority offsets | `session.task.<task_id>.priority_offset` | *O_i*: one per task with an offset set on the instance | existing (#308 4a-2) |
| readings (D2 reality keys) | `resource.*`, `inventory.*` | *R_i*: the distinct reading keys of the packages bound to the instance | existing (#335 S5b); refreshed by D2 |
| pack schedule | `session.pack.schedule` | ≤ 1 | SR-11 |
| remedy choices | `session.remedy.choices` | ≤ 1 | #411 B15 R6 |
| run parameters (overlay) | `session.dispatch.parameter.<name>` | 0: an overlay of a run's snapshots, never stored ("Run parameters" below) | #411 B15 R5 |
| feature locks | `session.feature.<feature_key>` | *F_i*: the distinct feature keys the bound packages declare | SR-5a, SR-5b |
| instance performance baseline | `health.perf_baseline.<signal>.<backend>` | 2 (two signals × backends in use, usually one) | P-m |
| run-duration samples | `health.run_duration` | 1 (one record of at most 256 package rows; "Run duration facts" below) | SCH-M ED-2 |
| resource book | `session.book` | ≤ 1 (one record of at most 256 key rows; "Resource book facts" below) | #522 BOOK-B1 |
| application update | `health.application.update_required` | 1 ("Application update facts" below; seeded at the start) | UPD-1 (0.12.30) |
| person required | `health.application.person_required` | ≤ 1 ("Person required facts" below; not seeded) | #479 PERSON (0.12.116) |
| maintenance | `health.application.maintenance` | 1 ("Maintenance facts" below; seeded at the start) | MAINT-HOLD (0.12.153) |
| instruction lines (reserved) | `session.instructions` | ≤ 1 | GOAL-1 |
| display facts | `display.frame_extent`, `.rotation`, `.orientation`, `.aspect` | 4 for an instance bound to a device ("Display facts" above); 0 otherwise | DA-A (#392) |
| selector identities (#308 SEL-L2) | — | 0: the business identity domain is package data, not a fact | — |
| list readings | `inventory.list.<name>` | *L_i*: the distinct list keys of the packages bound to the instance, a list reading's or a field list's, one each whatever its rows ("List reading facts" above) | #428 S168-4, #450 FL-1 |
| a client's own keys | any key a client publishes under the instance | *C_i* | — |

The fixed rows of an instance bound to a device come to 19 at most (3 + 1 + 1 + 1 + 1 + 2 + 1 + 1 +
1 + 1 + 1 + 1 + 4; Workflow #455 RR2 added the goal records' 1, #479 PERSON the person required's 1,
MAINT-HOLD the maintenance count's 1 and Workflow #522 BOOK-B1 the resource book's 1);
*O_i* + *R_i* + *F_i* + *L_i* + *C_i* may take the other 205.

**A server's or a game's facts** (server *s* or game *g*, each against 16):

| Family | Keys | Rows | Slice |
|---|---|---|---|
| priority offsets | `session.task.<task_id>.priority_offset` | one per task with an offset set on the server or the game (the default scope of the Lab's `offset`, as of `actingctl task-offset` before Workflow #434 LAB-7, is the game) | existing (#308 4a-2) |
| pack schedule | `session.pack.schedule` | ≤ 1 each | SR-11 |
| remedy choices | `session.remedy.choices` | ≤ 1, a game's only (never a server's: "Remedy choice facts" below) | #411 B15 R6 |
| instruction lines (reserved) | `session.instructions` | ≤ 1 each | GOAL-1 |
| a client's own keys | any key a client publishes under the server or the game | what it publishes | — |

**The six-instance deployment, an example** (read on 11-21, before 0.12.76; no instance, game or
account named). Six instances bound to devices held 45, 30, 39, 16, 30 and 45 records each as the
`facts` read answers them, their server's and game's records counted with each (about 205 in all,
under the host's bound of 256 then, and filling it within days as packages that read material
stocks and shops were placed). Under the bounds by scope, the largest holds fewer than 45 own facts
of its 224 (20%), far under the warning at 180; the host's bound is 6 × 224 = 1,344 own facts plus
16 for each server and each game in use (with three of each, 1,440). A package placed on one instance moves only that instance's row: its
readings and lists (*R_i*, *L_i*) are booked against that instance's 224, and every other instance
keeps its room.

- DA-4's display keys (`display.logical_extent`, `display.safe_area.reported`,
  `display.safe_area.declared`, `display.map`; register §1.25 X10) have no writer on main and are
  not counted; DA-4 books them here when it adds them.
- **Outside the Runtime**: today's deployment generator publishes one-shot request facts
  (`session.w2.manual_request`, predicates over up to 200 such keys, D2M research B §3.3); each
  published request holds one active fact of its scope until a newer observation or an
  invalidation replaces it. The task request of MCP-17 (a `run_once` row in `session.instructions`)
  replaces them; until it does, the deployment must keep the number of live requests small.
- **List readings** (#428 S168-4): each instance adds its *L_i*, the lists its bound packages read.
  A package that splits one list into several (one per kind of member, as the coordinator's
  answer Q-5 to the 168 design does) costs one identity per list on every instance that runs it,
  for example 8 lists on one instance: 8 of that instance's 224. The slice that places the first
  such package books its *L_i* in this table. A field list (#450 FL-1) is one more such identity on
  each instance whose package declares it; the slice that places the first one books it here.

## Pack schedule facts

Workflow #386 slice SR-11 (scheduling model v1.4.2 §6.1). A person or an agent states, as a
state and not as a one-off command, during which periods a task package may be scheduled on an
instance. The state is stored in this store as one record of the `session.` family per scope.

**Status.** Built by Workflow #429 R-8 (register §1.308, since 0.12.55), which implements
SR-11 with #429 A.7.1: the key's family and origins, the rows' rule, the per-package layering,
the deferral at position 5, `EditPackSchedule` and `PackScheduleView`. Left for later slices:
the standard package's default layer (item 2 below; Workflow #429 R-9, until which that layer
decides nothing and no `source` is `pack_default`); a package's parameters (R-10) are superseded
by Workflow #463 L4's variables, whose values are entry rows of `session.resource_targets`;
`session.pack.parameters` is not built ([package-variables.md](package-variables.md)). Before
0.12.55 a `session.pack.schedule` record was an ordinary `session.` record that nothing read.

| Key | Value | Scope |
| --- | --- | --- |
| `session.pack.schedule` | `record_list`, one row `{ "package_id": <string>, "from_unix_ms": <timestamp_ms>, "until_unix_ms"?: <timestamp_ms>, "schedulable": <boolean> }` per period; without `until_unix_ms` the row is open-ended | `instance` (that instance), or `server` / `game` (every instance of that server or game) |

**Rows.** A row says "from `from_unix_ms` until `until_unix_ms` (half-open), the task package
`package_id` is schedulable or not"; a row without `until_unix_ms` is open-ended: it holds from
`from_unix_ms` on (#429 A.7.1 point 2). `package_id` is the task package's id as its control
declares it (the package the catalog task's procedure binding locates, read metadata-only as the
remedy table reads it); the granularity is the task package, so every catalog task of one
package opens and closes together, never one task and never a whole standard package. It is a
text of 1 to 256 bytes without a control character. A row whose `until_unix_ms` is not after its
`from_unix_ms`, rows of one `package_id` that overlap (an open-ended row overlaps every row of
its package that starts after it), a row of another shape (a member it does not have, a member
of another type, no `package_id`, `from_unix_ms` or `schedulable`) or a value that is not an
inline `record_list` are refused as the non-fatal request error `session_pack_schedule_invalid`
(`fact_key`, `field`), before the fact write gate, with nothing appended. `field` is a JSON
pointer into the list: `/<row>/<member>` for a member (`/<row>/until_unix_ms` for a period that
ends at or before it starts), `/<row>` for a row that overlaps an earlier row of its package
(the later row), `""` for the list as a whole. One scope holds at most 256 rows, for all its
packages together: this key's own bound, which the row rule checks (R-8: a published list beyond
it is refused with `field` `""`, an edit beyond it with `/rows`), so that the general
`record_list` row bound rising to 1024 with S168-LB1a (0.12.55) does not raise it ("List
reading facts", "Row bound"); until LB1a a published list beyond 256 rows is already the
request's own refusal.

**Writing.** One observation writes a scope's whole list, atomically: a `PublishFacts` of the
key alone, or `EditPackSchedule {scope, package_id, rows, expected_version?}`, which replaces
only `package_id`'s rows in the scope's list as a compare-and-swap ([runtime-interface.md](runtime-interface.md),
"Workbench request kinds"; #429 A.7.1 point 3): under the fact write gate the host reads the
scope's list, compares its version (the sequence of the `fact.published` that holds it, `0`
without a record) with `expected_version` (absent compares nothing; another value is
`fact_observation_version_conflict` with `fact_key` and `current_version`, nothing appended),
replaces the package's rows (the other packages' rows kept in their order, the package's after
them; an expired list keeps none), checks the whole list and publishes it as one
`fact.published` without expiry that keeps the request's origin; `rows: []` withdraws the
package's rows of the scope. An edit's refusal points into the request: `/package_id`, `/rows`
(more rows than the bound, the package's or the list's), `/rows/<row>/until_unix_ms` and
`/rows/<row>`. The edit's record is observed at the host's clock, and the store takes a record
of a key only when it is newer than the one it replaces: an edit that changes a scope's list in
the same millisecond as the record it would replace is Denied `fact_observation_not_newer`, as
every observation that is not newer is, with nothing appended, and the client sends it again
(the coordinator's note in the 0.12.55 train, read from the store's publish rule; no test of
R-8 pins it). A run in progress is not stopped by either. The publisher of a whole list chooses
the lifetime: no `expires_at_unix_ms` never expires; publishing an empty list withdraws every
row of the scope; publishing the list without a package's rows withdraws only those. The writers
(R-8) are the Lab's two core rows, `pack-schedule <inst>` (the view) and `pack-schedule set
<scope> <package_id> --rows <json> [--expected-version <n>]` (the edit; the scope one word,
`instance:<inst>`, `server:<id>` or `game:<id>`; `contracts/lab-operations.json`), an agent
through MCP's tools of those rows, and the console; no other command
is added. The key is a family of its own in the general key family (`fact_key_family`,
`FactKeyFamily::PackSchedule`, `contracts/runtime-interface.md`), so all three counters may write
it, and an observation that mixes it with keys of another family is refused as
`fact_origin_mixed`. Until #389's slice U-6 removes the origin exception, R-8 accepts it like a
priority offset: from `(agent, adapter)`, `(user, ui)` and `(cli, cli)`. There is no offline
writer: a write goes through a running actingd.

**Which row applies.** For instance `I`, task package `P` and time `t`, each package is
resolved on its own (Workflow #429 R-0c, the coordinator's decision of 2026-10-29 on #429 item
4, register §1.216 R0C-5; built by R-8, register §1.308): instance over server over game over the
pack's default row, per package, never per record. A layer that holds no row of `P` decides
nothing for `P`, so an instance record that names only package `A` leaves every other package to
the server, game and pack default layers, and `EditPackSchedule` replaces only `P`'s rows in its
scope. A record that has expired holds no row; one the Runtime cannot read (only a record
written before R-8 could be one) decides nothing for the instances it covers (#419), and an
evaluation reports it (below). The general read `PackScheduleView` answers, per package, the
decision, the layer that made it and its row ([runtime-interface.md](runtime-interface.md),
"Workbench request kinds"), when the decision next changes (the deciding row's end, or the
start of the deciding layer's next row of `P`; absent when no row bounds it), and the layer
below's decision `below` (Workflow #429 R-0d, register §1.217): the items below applied again to
`P` without the deciding layer's rows of `P`, that is the decision `P` would have now, and the
layer that would make it (`server`, `game`, `pack_default` or `none`), if those rows were
withdrawn; absent when the pack default or item 3 decided. It lists every task package that at
least one task of the active catalog that covers the instance runs, in package id order, whether
or not a row names it (the coordinator's decision of 2026-11-11, which the plan left to R-8); a
package only a row names, and one no task runs (held, or a helper only chains and recovery run),
are not listed. It names each scope that applies to the instance (instance, then its server and
game when the policy inputs name the instance) with its list's version, `0` without a record. It
reads memory only and records nothing; an alias no instance has is Denied `instance_unknown`.

1. the instruction layer: of the `session.pack.schedule` records that apply to `I`, the most
   specific scope that has a row of `P` (instance over server over game); a row of `P` there
   that covers `t` decides;
2. otherwise the standard package layer: the default rows the instance's standard package
   declares in a data file at its root, compiled when the catalog is activated. The Runtime
   only reads them and never stores them here; the file's name and format belong to the
   standard-package data-file model of Workflow #373 (NAV-M). A default row should not close a
   recognition maintenance package. Workflow #429 R-9 adds this layer; until it, the layer
   decides nothing (`crates/runtime-host/src/pack_schedule.rs`, `pack_default`, the one place
   R-9 fills);
3. otherwise `P` is schedulable.

Schedulable does not mean that it runs: the task's own trigger, budgets, cooldown and blackouts
still decide, and a task that runs only on request still runs only on request.

**Evaluation.** When `P` is not schedulable for `I` at the evaluation instant, every candidate of
`P` on `I` is deferred with `pack_schedule_closed` (info; `package_id`, and
`next_eligible_unix_ms` the end of the covering row, absent for an open-ended row), its wake
that end (none for an open-ended row). Its place in the order of deferrals is after an active
blackout (and after UPD-1's position 4a) and after `pack_registry_not_loaded` of Workflow #389
(`scheduling-blackout.md`, "Order of the deferrals", position 5), before the pacing of position
6. The evaluation reads the records as its facts hold them (the projection overlays them as
ordinary instance facts) and each catalog task's package from the remedy table that evaluation
uses. A row of a package that #389 has unloaded stays stored and takes effect again when the
package is loaded. A changed record wakes the evaluation (`FactsChanged`); a row boundary wakes
it through the deferral's wake time. A client's run (a direct run, a Lab operation) is not held
by it, and a run in progress is not stopped.

**Unknown packages.** A row naming a package that no task of the active catalog uses is not an
error: a cycle evaluated by `evaluate_policy_cycle` reports it once as
`pack_schedule_unknown_package` (info; `package_id`) and the row has no effect. As for a priority
offset's unknown task, the report is one extra `TaskDecision`, here of the task id
`session.pack.schedule` (the key; no task is named), with no instance, eligibility `unknown`,
state `blocked`, no rank and that one reason; it selects nothing and reaches no dispatch intent
or ledger event. A record the evaluation cannot read is reported the same way, once per cycle,
with the reason `session_pack_schedule_invalid` (`fact_key`, `field`).

**Identity.** As for priority offsets, `combined_policy_snapshot_id` hashes the records the
projection consumed, so a record written after an evaluation and before its admission refuses
the intent as `policy_facts_stale` and a just-closed package is never dispatched. Without any
such record the hashed input is exactly the previous one, so identities do not change.

**Capacity and ledger.** The key takes one active fact identity per scope that uses it (the
instance, its server, its game), counted against that scope's own bound (since Workflow #498:
224 an instance, 16 a server or a game; before it the host's shared 256; "Capacity ledger", which
Workflow #383 AO-0 keeps); when the scope is at its bound the write fails as today and nothing is
evicted. A write is an ordinary `fact.published` event of the publishing request;
like every key of this store it is a tagged record that the start loads from the ledger
(Workflow #383).

**Codes.** `pack_schedule_closed` and `pack_schedule_unknown_package` (policy),
`session_pack_schedule_invalid` (runtime-host); none of them triggers the recovery ladder. The
two requests' success codes are `request_edit_pack_schedule_completed` and
`request_pack_schedule_view_completed` (contract, since 0.12.55); an edit's version conflict is
the shared `fact_observation_version_conflict`.

## Remedy choice facts

Workflow #411 B15 ([remedies.md](remedies.md), section 3). A person or an agent states, per
instance or game, which capabilities may serve a need a package's remedy declares, and which
values a provider's parameters take. The state is stored in this store as one record of the
`session.` family per scope; it is the "target record" of the remedy resolution, consulted before
the configuration and the package defaults.

**Status.** Built: slice R6 (register section 1.116) implements the family, the write rule and the
writers; slice R4 reads the record.

| Key | Value | Scope |
| --- | --- | --- |
| `session.remedy.choices` | `record_list` of the rows below, all fields strings | `instance` (that instance) or `game` (every instance of that game); never `server` |

```text
{row: "allow", need, capability}                  this source allows capability for need
{row: "none",  need}                              this source decides: no remedy for need
{row: "parameter", capability, parameter, value}  this source sets a parameter's value
```

**Scopes: instance or game, never server.** The store's `server` scope names a server without its
game (`FactScope::Server { server_id }`) and covers every instance whose server id is equal,
whatever its game. A server id that two games share would then share one record of remedy
choices across both games, which is never intended. Remedy choices are therefore written at
instance or game scope only: the write rule refuses a server-scoped record from every writer
(`field` `/scope`), and the CLI and MCP writers do not offer the scope (`--server` and `server`
are refused as arguments they do not take). Only the instance and game scopes exist for this key,
because the server scope is not game-qualified.

**Which record applies.** The record that applies to an instance is the most specific one
(instance over game) and applies as a whole (unlike the pack schedule, which is resolved per
package): an instance record replaces the game record entirely.

**Write rule.** Refused as the non-fatal request error `session_remedy_choices_invalid`
(`fact_key`, `field` pointing at the row and member, and `instance_id` for a meaning error), before
the fact write gate, with nothing appended. `field` is a JSON pointer into the row list:
`/<row>/<member>` for a member, `/<row>` for a row as a whole (a row twice or a conflict, at the
later row), `""` for the list as a whole (not an inline `record_list`), `/invalidate_on` for the
record's invalidating events, and `/scope` for a server scope. The shape is checked first, the
scope before the rows, row by row; then the meaning, per covered instance in the policy inputs'
order, row by row; the first broken rule answers:

- shape: scope `instance` or `game` (a `server` scope is refused, `/scope`, whatever the rows, the
  empty list included); a `record_list`; `row` is `allow`, `none` or `parameter`, with exactly its
  fields; every name is a token `^[a-z][a-z0-9_]{0,63}$` and `none` is never a capability; no
  row twice; no `none` together with an `allow` of the same need; no two `parameter` rows of the
  same capability and parameter with different values (which value holds would be unsaid; the
  configuration's rows refuse the same, [runtime-config.md](runtime-config.md)); at most 256 rows
  (the `record_list` bound, which the request's own validation already refuses); no
  `invalidate_on` events;
- meaning, against the remedy table ([remedies.md](remedies.md), section 7.1) of every instance
  the scope covers: an `allow` whose need no bound remedy declares, or whose capability that need's
  remedies do not list; a `parameter` row whose capability no bound provider declares, whose
  parameter that capability does not declare, or whose value is not one of its options. Unknown
  names are refused, never ignored. The bound packages are those the active catalog's tasks
  covering the instance bind, read when the write arrives (without an active catalog, none); an
  instance scope covers its instance even when the policy inputs do not name it (it then has no
  bound package), a game scope every instance of the policy inputs of that game. `none` rows name
  nothing a package must declare.

**Writing.** One observation writes a scope's whole list, atomically; publishing an empty list
withdraws the scope's choices. The publisher chooses the lifetime: no `expires_at_unix_ms` never
expires. The writers are the Lab's `remedy set` (`--instance <alias|instance_id|ADB port>` or
`--game <id>`, with a file or `--rows <json>`; `--server` is no flag of the row and is refused as
`actingctl_usage_invalid` with `argument_problem` `unknown`), `remedy [<selector>]` (the
records that apply, most specific first, and the one in effect), `remedy lift <selector>`
(republishes the instance record unchanged, or an
empty one when there is none, with a new observation: the explicit lift of a stopped remedy), the
MCP general tools `ac_remedy_set` (`instance` or `game`, `rows`, optional `lift`; `server` is no
argument and is refused as `arguments_invalid` with `argument_problem` `unknown`) and
`ac_remedy_get` (`instance`), both with no tier, and later the UI console. Under Workflow #389 the
key is a family of its own, "remedy choices" (`fact_key_family`,
[runtime-interface.md](runtime-interface.md)): an observation that mixes it with keys of another
family is refused as `fact_origin_mixed`; until #389's slice U-6 removes the origin exception it is
accepted like a priority offset, from `(agent, adapter)`, `(user, ui)` and `(cli, cli)`. A write
goes through a running actingd; there is no offline writer.

The CLI and MCP answer the same objects: a write `{event_id, scope, key, source_snapshot_id,
observed_at_unix_ms, rows_total}`, a lift that and `previous_source_snapshot_id` (`null` without an
instance record), a read `{instance_alias, read_at_unix_ms, records, in_effect}` where each record
is `{scope, observed_at_unix_ms, expires_at_unix_ms?, source_snapshot_id, rows, in_effect}` and
`in_effect` the scope of the most specific record not expired at the read (`null` when none is).
The CLI writes with its `(cli, cli)` origin, MCP with `(agent, adapter)`. The CLI line's outcome is
the completed receipt's code of the request the command made: `request_publish_facts_completed`
for `set` and `lift`, `request_instance_fact_snapshot_completed` for `get`; a refused write prints
the Runtime's denied receipt beside its outcome and exits non-zero. A lift keeps the record's rows
and, when it has one, the length of its lifetime; its observation is strictly newer than the one
it replaces. An empty instance record, as any instance record, replaces the game record for that
instance.

**Identity.** The record's `source_snapshot_id` is `remedy-choices:<sha256 hex of (scope,
canonical rows, observed_at_unix_ms)>`, so every write, the same rows included, is a new version
(the explicit lift relies on it). As every fact, an observation must be strictly newer. The record
is an overlaid instance fact of the evaluation, like `session.resource_targets`, so
`combined_policy_snapshot_id` covers it: a record written after an evaluation and before its
admission refuses the intent as `policy_facts_stale`.

**Capacity and ledger.** One active fact identity per scope that uses it (the instance, its
game), booked in the capacity ledger above. A write is an ordinary `fact.published`
event of the publishing request, which keeps the request's source and actor; like every key of
this store it is a tagged record that the start loads from the ledger (Workflow #383).

**Codes.** `session_remedy_choices_invalid` (runtime-host); the remedy codes the record decides are
in [remedies.md](remedies.md); none of them triggers the recovery ladder.

## Run duration facts (SCH-M ED-2)

SCH-M frozen model v1.0 §3.4 (D-13, D-14; Alice 10-22: 「每个任务执行所需的时间可以动态的从账本读，
近5次该任务包的平均时间加5分钟」; ruling 39 R6.2, R6.3). An instance's latest durations of its
successful scheduled runs, per task package, from which the evaluation reads the expected duration
E ([scheduling/README.md](scheduling/README.md), "Settlement Feedback And Eligibility Age").

| Key | Value | Scope |
| --- | --- | --- |
| `health.run_duration` | `record_list`, one row `{ "package_id": <string>, "n": <integer>, "d1": <duration_ms>, …, "dn": <duration_ms>, "at": <timestamp_ms> }` per task package, `d1` the newest duration and `at` the terminal time of the run that added it | `instance` only |

- **Samples.** Only the settlement that records a successful scheduled policy run's execution
  (`PolicyExecutionOutcome::Succeeded { runtime_ms }`) adds one, `runtime_ms`, as the newest
  sample of the package its scheduled path admitted (the package's `package_id`; the fact
  refresh's reads add theirs to the recognition maintenance package's row). A failed run, a run a
  condition ended, a direct run, a Lab operation and a dispatch no scheduled path prepared (its
  package unknown) add none; a replayed settlement adds none again. Tasks that share a package
  share its row. Package version, content hash and Runtime version are not part of a row: a
  package update and a Runtime upgrade keep it (R6.2).
- **Rows.** A row keeps the newest `n` samples, `n` at most the instance's
  `scheduling.expected_runtime.runs` when the row was last written (a lowered value takes effect
  at once for E, which reads the newest `runs`; a raised one fills as runs accumulate). At most 256
  rows: a new package's row beyond them drops the row with the oldest `at` (the smallest
  `package_id` among equals, never the row being written) and records `run_duration_row_dropped`
  (warning; `instance_id`, `package_id`). A stored row the write cannot read is dropped and
  reported the same way (`package_id` when it can be read). That package's E falls back to its
  declared duration until it has runs again.
- **Write.** The settlement reads the instance's active record, updates the row and publishes the
  instance's whole record in one `fact.published` (purpose `RunDuration`, origin and actor
  `runtime`, `source_detector` `runtime.run-duration`, `source_snapshot_id`
  `run_duration:<sha256 of alias, observation time and value>`, the same digest as
  `resource_bundle_hash`, confidence 1000, no expiry, no `invalidate_on`). Its observation time is
  max(the run's terminal time, the previous record's observation + 1). A refusal of the store (a
  full store, for one) is recorded as `run_duration_row_dropped` with the run's package and the
  refusal as its `caused_by` link, and the settlement goes on; a fatal failure halts as any other.
  With `scheduling.expected_runtime.enabled` false for the instance nothing is written.
- **Reserved key.** Only that settlement writes the key: a `PublishFact` / `PublishFacts` of it from
  any client, and any other publication path of the Runtime, is refused before the fact write
  gate as the non-fatal request error `run_duration_key_reserved` (`fact_key`), with nothing
  appended.
- **Load.** The record is an ordinary tagged record of this store: the start loads it from the
  tag index with every other record ("Accept first, revisions and tagged load", LN-2), before the
  first evaluation. Nothing is kept outside the ledger.
- **Projection.** The record is never an ordinary fact of an evaluation or of a forward
  projection, and no catalog predicate observes it. Every authoritative projection consumes it
  instead: for each instance whose switch is on, each catalog task that applies to it and whose
  procedure's binding locates a package a scheduled run's preparation admitted in this process
  (its `package_id`; never the package admission after start, so a package's E applies from the
  evaluation after its first preparation since the start and never changes between an evaluation
  and its admission), and the instance's fact refresh with its bound recognition maintenance
  package (read at the start), a pair whose package has samples gets
  `TaskRuntimeSnapshot.expected_runtime_ms` and `.expected_runtime_runs` (a snapshot is created for
  a pair that has none yet). The values enter the evaluation input and so its
  `combined_policy_snapshot_id`; a sample that changes a pair's E refuses an intent evaluated
  before it as `policy_facts_stale`. With no sample, with the switch off, or with the package's id
  not read yet, the members are absent and the input is today's, byte for byte.

## Resource book facts (Workflow #522 BOOK-B1, since 0.12.181)

The owner's plan for v1.0.0 books what a run that succeeded gained and spent, so that fewer readings
are needed; the coordinator's rulings of 12-20 set the shape. "Writers" below names the paths that
write it. Since 0.12.190 the evaluations of an instance whose `scheduling.resource_book.enabled` is on
(off by default) read it ("Projection into the evaluation"); every other evaluation is as without
one.

| Key | Value | Scope |
| --- | --- | --- |
| `session.book` | `record_list`: first `{ "row": "header", "schema_version": "actingcommand.resource-book.v2", "instance": <alias> }`, then one row per booked key, in key order: `{ "row": "key", "fact_key", "state", "base_event", "base_value", "base_observed_at", "regenerated", "gains", "losses", "value", "runs", "first_run", "last_run", "as_of", "end_reason", "end_by" }` | `instance` only |

- **Rows.** `fact_key` a reading key (`resource.` or `inventory.`, never under `inventory.list.`),
  whose own record the book never writes; `state` `in_force`, `ended` or `held`; `base_event` the
  `fact.published` event of the real reading the row rests on, `base_value` and `base_observed_at`
  (a timestamp) what it read and when; `regenerated` what the key regenerated since, as far as it
  was booked (Workflow #522 BOOK-B4b-2, since 0.12.193: the whole periods up to `as_of`, by the one rule
  of the key's pools, else 0; [resource-readings.md](resource-readings.md), "Bookings"); `gains` and
  `losses` the sums booked since, apart; `value` `base_value + regenerated + gains - losses`; `runs`
  the runs that booked, `first_run` and `last_run` there exactly when it is 1 or more; `as_of` (a
  timestamp) when the value was last set; `end_reason` (`run_unbooked`, `underflow`, `max_runs`,
  `drift`, `takeover`, `outside_input`, `restart`, `turns_uncounted`) and the optional `end_by`
  exactly on an `ended` or `held` row. Integers are 0 or more; at most 256 key rows, the format's
  bound. No declared amount or bound on runs is stored.
- **Version.** A reader takes exactly the members of the header's version. Version 2 (Workflow #522
  BOOK-B4b-1) adds `regenerated` and the word `turns_uncounted`, and is the one written; a version 1
  record is still read, its rows as ones with `regenerated` 0. A record a reader cannot read whole is
  no book, no row of it taken: the next write replaces it whole and records the Warning
  `resource_book_record_unreadable` (`alias`, `resource_book_problem`, and `member`, `fact_key`,
  `schema_version` where they apply; never an amount), and the host goes on.
- **Write.** Only the Runtime's own write (`write_resource_book`): in one hold of the fact write
  gate it reads the record, changes rows and publishes the whole book in one `fact.published`
  (origin and actor `runtime`, `source_detector` `runtime.resource-book`, `source_snapshot_id`
  `resource_book:<write>:<subject>`, confidence 1000, no expiry, no `invalidate_on`), observed at
  max(the Runtime clock, the previous record's observation + 1) and judged at that observation.
  Any other publication of the key, a client's `PublishFact` / `PublishFacts` or another path of
  the Runtime, is refused before the gate as the non-fatal request error
  `resource_book_key_reserved` (`fact_key`), nothing appended.
- **Load and projection.** An ordinary tagged record, which the start loads with every other one.
  It is never a fact of an evaluation or of a forward projection ("Left out of the projection"),
  whatever the switch, and the instance fact read shows it as it is.
- **What a row says to an evaluation** (Workflow #522 BOOK-B4a-3, since 0.12.190; the coordinator's
  rulings of 12-26), where the instance's switch is on. A row counts only while its `base_event` is
  the event of the key's active record and `runs` is 1 or more. `in_force`: the key holds `value`,
  and a spending gate counts on `max(<the record's value>, base_value) + regenerated - losses`, both
  from `as_of`.
  `ended` for any reason but `drift`: the key is not known (`fact_stale`) until it is read. `ended`
  `drift`, `held`, no `runs`, or another record: the record is read as without a book. Since 0.12.198
  (Workflow #522 BOOK-B4b-4b) a row with `runs` 0 that a start, a takeover or an outside input ended counts as
  the ended rows with `runs` do: the head of a chain had opened it, and a step may have been under way. The record's
  own expiry, age and resets bound all of it, so a book never makes a reading last longer.
- **What a row cannot be trusted for** (Workflow #522 BOOK-B4a-3). Held in memory, and noted whether
  the switch is on or off; each such key is not known until a newer real reading of it:
  - *a write that failed.* After a `resource_book_unwritten` every row of the instance that runs had
    booked on, based on a reading observed by then, counts as stopped, on a record an adjustment has
    written over the one it rests on too: the stored row may be the one that write would have
    stopped, booked on or moved. So does, since 0.12.198, a row in force with `runs` 0. So does every one after a run whose end stops rows only while the switch is
    on, the switch being off then: one without a terminal, and one that went on from a press no page
    confirmed (Workflow #522 BOOK-B4b-4a, since 0.12.198; [resource-readings.md](resource-readings.md),
    "Bookings", *Stopping* and *Not confirmed*); and after a run a panic ended, whatever the switch;
  - *a book that cannot be read.* Which keys it had booked is not known, so every record of the
    instance the Runtime published from a package's reading, or an adjustment of one, is not known
    until a real reading observed after that book was written. It stops no evaluation and concerns
    no other instance;
  - *the switch turned off* by an instruction ([runtime-config.md](runtime-config.md), "Resource
    books").

  A start forgets all three. It ends every row in force where it rests, so of the first only a key
  whose row was left behind on an earlier record is taken as its record says before it is read. A
  run's adjustments are published before its book is written, so that is a key the very run whose
  write failed had adjusted, and stays one whatever later runs adjust of it. (A later adjustment of a
  key whose row still rests on the key's record moves the row with it once that run's own book is
  written.) So is, of the other two, every key not read when the Runtime stopped. Each says too much
  until its record expires at the latest.
- **Writers** (Workflow #522 BOOK-B2, since 0.12.182). A run's end by its package's
  `resource_bookings` and its adjustments (`resource_book:booked:<run>`, or the reason of the row
  it stopped), the start (`restart`, every book the store holds), a client's pause of the instance
  (`takeover`) and every input no run sent on it (`outside_input`), each through the write above
  ([resource-readings.md](resource-readings.md), "Bookings"), the same whether the instance's switch
  is on or off, but for a run that reads a key back (Workflow #522 BOOK-RB, *Read back* there), which
  opens a row on its own reading only while the switch is on, and (BOOK-B4b-4a, since 0.12.198) for two
  ends that stop rows only then: a run that went on from a press no page confirmed, by the write of its
  end, and one that ends without a terminal, which stops every row in force by a write of its own
  (`resource_book:run_unbooked:<run>/no_terminal`). A run that only hands a key on to the steps of its
  chain after it (Workflow #522 BOOK-B4b, since 0.12.193; "In a chain" there) may open a row
  `in_force` with `runs` 0, written from `resource_book:opened:<run>` when it changed no other row before it; an evaluation reads that key as
  without a book until a step books on it, or (Workflow #522 BOOK-B4b-4b, since 0.12.198) a run ends it, which
  ends it with `runs` 1 as its own. A row's `base_event` is the record it rests on now: the reading it opened on, or the
  latest adjustment write of the key whose change it booked (the coordinator's rulings of 12-20,
  rulings 1 and 5), or, on an `ended` row with `runs` 1 or more that did not end `drift`, the latest
  adjustment write that replaced the record it rested on, whose change it did not book (Workflow
  #522 BOOK-B4a-1, the coordinator's rulings of 12-26, ruling 3); `base_value` and
  `base_observed_at` stay that reading's. A run whose end only moved such a row writes the book from
  `resource_book:<the row's end_reason>:<run>`. A write the book's path
  cannot make is the Warning `resource_book_unwritten`, an underflow `resource_book_underflow`
  (`booked_runs`); neither names an amount. Each of these writers replaces a record it cannot read
  as the next write above does, an empty book when it writes nothing else, so the record is told
  once (the coordinator's rulings of 12-20, the second fix round's ruling 14).
- **Drift** (Workflow #522 BOOK-B3, since 0.12.182; the coordinator's rulings of 12-20 on B3). A
  run's real reading of a key whose row was in force on the record it replaced, and which lay
  outside what the row expected, ends the row in the same write as the run's book (`end_reason`
  `drift`, `end_by` the run), its `base_event` the reading, its sums and `as_of` kept, so no row
  opens on that reading; the Warning `resource_book_drift` names how far outside it lay
  (`drift_by`), never the reading ([resource-readings.md](resource-readings.md),
  "Reconciliation"). No writer writes the state `held`.
- **Proved** (Workflow #522 BOOK-B4b-1; the coordinator's rulings of 12-26 on B4b). Which package
  contents' bookings of a key a real reading has matched, per instance and key, is kept in memory
  beside the book and never in it, and so is (BOOK-B4b-4a) who may have changed the key while its latest
  row stood ([resource-readings.md](resource-readings.md), "Reconciliation", *Proved*). A start knows
  none. Since 0.12.198 an evaluation and the admission of its intents read it, where the instance's
  `scheduling.resource_book.spending` is on ("Projection into the evaluation", *Marked rows*); no view does.

## Application update facts (UPD-1, since 0.12.30)

Design `rd-1029/design-upd1.md` §3 (Alice's rulings 95 and 96 of 2026-10-29: a pack declares its
store, the game's update dialog invokes the store update package automatically; register
§1.215). Whether the instance's game client waits for its update: a run met the page that
`interrupts.json` declares with `result: "application_update_required"`
([package-reference.md](package-reference.md), "Standard package root"), and no store update
package's run, nor (#503 UPD-START, since 0.12.122) a run of the instance's own startup package,
has succeeded there since.

| Key | Value | Scope |
| --- | --- | --- |
| `health.application.update_required` | `boolean` | `instance` only |

- **Writers.** Only the Runtime writes the key, in one `fact.published` each (purpose
  `ApplicationUpdate`, origin and actor `runtime`, `source_detector` `runtime.application-update`,
  confidence 1000, no expiry, no `invalidate_on`, `resource_bundle_hash` the SHA-256 of the alias,
  the observation time and the value; a run's record is observed at max(now on the Runtime clock,
  the previous record's observation + 1), the start's seed at 1, see below):
  - `true`, before the terminal of any run (scheduled, direct, the readings refresh's (the fact
    refresh's run of the instance's recognition package, register §1.215 UPD-16), a startup
    package's, a ladder rung's) that the page ended with
    `contained_task_application_update_required`, after its
    handler, or (fix round 1) after its handler failed short of fatal
    (`source_snapshot_id` `application_update:run:<run_id>`). A refusal of the store fails that
    run with the refusal (Fail Loud); a fatal failure halts as any other.
  - `false`, before the successful terminal of the own run of a package whose `control.json`
    declares `store_update`, scheduled or direct (`application_update:run:<run_id>`), after its
    readings are published. A refusal of the store fails the run instead (its terminal carries
    the refusal; the fact stays as it was). A failed store update run writes nothing.
  - `false` (#503 UPD-START, since 0.12.122), the same way, before the successful terminal of a
    run of the instance's own startup package while the active record is `true`: the package its
    configuration registers (`startup_package`,
    [application-lifecycle.md](application-lifecycle.md)), however the run started (a direct run,
    a scheduled one, the switch before a run, a ladder rung, an emulator start or restart), after
    its readings, `application_update:run:<run_id>`.
    The run's package is the startup package when its path and the registered one resolve to one
    location (each path resolved by the file system, so two spellings of one file are one, as a
    client that resolves its path sends it); a copy elsewhere, even byte for byte, is not, and an
    instance that registers none has no such run. An ordinary start (the record `false`, or none
    yet) writes nothing. A refusal of the store fails the run as above; a failed run writes
    nothing. A startup package that succeeds shows that the client starts; written wrongly, the
    fact turns true again at the next run that meets the update dialog.
  - `false`, at the start, beside the policy instance seeds ("Seeding at startup"), for each
    configured policy instance that has no record of the key (`application_update:seed`), so a
    store update rule's trigger is never Unknown. A record already there (`true` included) is
    kept, and a second start appends nothing. A refusal fails the start, as a seed's does. The
    seed is observed at 1, the earliest time a record may carry (fix round 2): it states the
    default, not something the Runtime saw. The fact is an evaluation input, and the policy
    evaluator refuses a whole input that holds a fact observed after the evaluation's time
    (`policy_evaluation_rejected`; `policy_evaluation_input_invalid` for a forward projection).
    Dated at the start, the seed made every evaluation or forward projection asked about an
    earlier time refuse its input; dated at 1, it never does, and the first record a run writes is
    always newer than it.
  A write of the value the active record already holds appends nothing.
- **Reserved key.** A `PublishFact` / `PublishFacts` of the key from any client, and any other
  publication path of the Runtime, is refused before the fact write gate as the non-fatal request
  error `application_update_key_reserved` (`fact_key`), with nothing appended. To lift the gate by
  hand, run the instance's store update package directly (`ac_run_pack`): its success clears the
  fact, also when no update was needed. For a game without a store update package (#503
  UPD-START), update the client and run the instance's startup package directly: its success
  clears the fact, since it shows that the client starts, and a client still out of date meets
  the dialog again and keeps the fact true.
- **Lifetime.** The record never expires. A restart (it is an ordinary tagged record, loaded with
  the store), a takeover, and an emulator stop or restart leave it as it is: the client is still
  the old one. A timeline event whose `invalidates_fact_prefixes` covers the key (the key or any
  prefix of it) would invalidate it, so the composer refuses a `schedule.json` that writes one
  (UPD-1 fix round 5, [standard-pack-schedule.md](standard-pack-schedule.md), "The store update
  rule").
- **Projection.** It is an ordinary evaluation fact: the projection passes it to the evaluation
  (a catalog predicate reads it; its change changes `fact_snapshot_id`, so an intent evaluated
  before it is `policy_facts_stale` at admission). A missing `health.` key raises no reading
  refresh. While it is `true`, position 4a of the eligibility closure holds every candidate of the
  instance except a store update package's task ([scheduling-blackout.md](scheduling-blackout.md),
  "Order of the deferrals"; [scheduling/README.md](scheduling/README.md), "Application update
  hold").

## Person required facts (#479 PERSON, since 0.12.116)

Whether the instance waits for a person: a run met a page that `interrupts.json` declares with
`result: "person_required"` ([package-reference.md](package-reference.md)), and no person has
resumed the instance since.

| Key | Value | Scope |
| --- | --- | --- |
| `health.application.person_required` | `string`: the page, or the empty text | `instance` only |

- **Writers.** Only the Runtime writes the key, as UPD-1's (purpose `PersonRequired`, origin and
  actor `runtime`, `source_detector` `runtime.person-required`, confidence 1000, no expiry, no
  `invalidate_on`; observed at max(now on the Runtime clock, the previous record's observation +
  1), so a record's observation is when the wait began): the page, before the terminal of any run
  that such a page ended (`person_required:run:<run_id>`); the empty text, when a person's resume of
  that one instance says the page is dealt with (fix round 1: `ResumeScheduling.person_dealt_with`,
  Lab `resume --dealt-with`, `ac_resume` with `dealt_with`; [scheduling-pause.md](scheduling-pause.md),
  "Resume"), after its pause is lifted and before its reconnect
  (`person_required:resume:<request_id>`). Such a resume is taken although the instance is not
  paused, as a fenced instance's is; one that names an instance that waits for no one is refused
  `person_required_not_waiting`. A resume without the word, a tool's release of its own hold
  included, writes nothing. No seed, no run's success, no time and no count write it. Fix round 1:
  the active record is read, the observation taken and the record written in one hold of the fact
  write gate; a write of the value the active record holds appends nothing, so the same page met
  again keeps its first time. A refusal of the store fails the run or the resume (Fail Loud).
- **Reserved key.** A client's publication of the key is refused before the fact write gate,
  `person_required_key_reserved` (`fact_key`), with nothing appended. Fix round 1: a timeline event
  that covers it (`health.` included) is not refused and ends no wait: the person's wait reads the
  fact as recorded, not as a reset leaves a rule's reading.
- **Beside the fact** (fix round 1): the host keeps the waiting instances in memory, with since
  when, updated by the fact's only writer under the fact write gate and loaded from the store at
  the start, so the gates that hold a waiting instance read them without that gate
  ([scheduling-blackout.md](scheduling-blackout.md), "Order of the deferrals", the person's wait).
  Nothing of it is persisted apart from the fact.
- **Lifetime and projection.** As UPD-1's: never expires, a restart, a takeover and an emulator
  stop leave it as it is; an ordinary evaluation fact, read by the person's wait
  ([scheduling-blackout.md](scheduling-blackout.md), "Order of the deferrals"). `ac_facts` shows the
  record (the page, its observation, its source) and `ac_schedule` the held candidates' `why`.

## Maintenance facts (MAINT-HOLD, since 0.12.153)

How many runs in a row met a page that `interrupts.json` declares with `result: "maintenance"`
([package-reference.md](package-reference.md)) on the instance, and when the latest met it.

| Key | Value | Scope |
| --- | --- | --- |
| `health.application.maintenance` | `integer`: the count, 0 for none | `instance` only |

- **Writers.** Only the Runtime writes the key (purpose `Maintenance`, origin and actor `runtime`,
  `source_detector` `runtime.maintenance`, confidence 1000, no expiry, no `invalidate_on`;
  observed at max(now on the Runtime clock, the previous record's observation + 1)): one higher,
  before the terminal of any run such a page ended (`maintenance:run:<run_id>`), so each such run
  appends a record and the record's observation is when the latest met the page; 0, before the
  successful terminal of a run of the instance that the host did not start itself and that is no
  run of its own startup package, while the count is above 0 (`maintenance:run:<run_id>`); 0 at the
  start for a configured instance with no record (`maintenance:seed`, observed at 1, as UPD-1's
  seed). The active record is read and the new one written in one hold of the fact write gate. A
  refusal of the store fails the run (Fail Loud).
- **Reserved key.** A client's publication of the key is refused before the fact write gate,
  `maintenance_key_reserved` (`fact_key`), with nothing appended. The composer refuses a timeline
  event whose `invalidates_fact_prefixes` covers the key, as it refuses one that covers UPD-1's.
- **Lifetime and projection.** Never expires; a restart, a takeover and an emulator stop leave it
  as it is. An ordinary evaluation fact: the maintenance deferral reads its count and observation
  at each evaluation ([scheduling-blackout.md](scheduling-blackout.md), "Order of the deferrals"),
  and keeps nothing else. `ac_facts` shows the record and `ac_schedule` the held candidates' `why`.

## Run parameters (`session.dispatch.`, never stored)

Workflow #411 B15 ([remedies.md](remedies.md), section 4), the channel #411 B8 shares. **Status.**
Written ahead of its code (B15 R0); slice R5 implements it.

- The prefix `session.dispatch.` is reserved for a run's read-only parameters. `PublishFact` /
  `PublishFacts` of any record under it is refused as the non-fatal request error
  `session_dispatch_key_reserved` (`fact_key`), from every origin, before the fact write gate,
  with nothing appended.
- For a policy run whose dispatch chain carries `policy_dispatch_parameters`, every instance fact
  snapshot the host takes for that run holds, per `run_parameters` entry, the record
  `session.dispatch.parameter.<parameter_name>` = `<parameter_value>` (a string; instance scope;
  confidence 1000; observed at the dispatch's admission; no expiry). A run without a dispatch (a
  direct or Lab run) holds every parameter its package declares with its declared default. The
  Lab's single-step select evaluations (`dry_run_select`, the scan replay) hold the same overlay,
  each value given to the scan replay (`--parameter <name>=<value>`) in place of its default
  (#411 Lab RP; [remedies.md](remedies.md), section 4). A reason without `run_parameters` (one
  that carries only Workflow #411 B8's values) leaves the parameters at their declared defaults.
  Per variable of the package (Workflow #463 L4, slice V2, 0.12.61) the same snapshots hold
  `session.dispatch.parameter.<name>` with its kind's type: a string, a boolean, an integer, or a
  `record_list` of rows `{key, rank}` (rank from 1); the value of the dispatch's `variable_values`
  when the package's declaration takes it, else, and on a run without a dispatch, the declared
  default, each `--variable <name>=<json>` of the scan replay in place of its default
  ([package-variables.md](package-variables.md), "The run").
- Workflow #411 B8: for a policy run whose `policy_dispatch_parameters` carries schedule values
  (a task that opts in with `dispatch_parameters: true`), the same snapshots also hold, per value,
  the record `session.dispatch.schedule.<key>` with its type: `next_occurrence_unix_ms` and
  `window_end_unix_ms` as `timestamp_ms`, `last_in_window` and `last_daily_slot` as `boolean`,
  `daily_remaining` as `integer` (instance scope; confidence 1000; observed at the dispatch's
  admission; no expiry); #506 S3 (since 0.12.106): always `spend_bounded` as `boolean`. A run
  without a dispatch holds none of them, so a policy that reads one meets an unknown fact and its
  `on_unknown` decides ([remedies.md](remedies.md), section 4).
  SS-6 (since 0.12.31): a policy run whose dispatch carries spend values (a task that reserves a
  pool it consumes, or produces a pool an active goal covers; no opt-in) also holds
  `session.dispatch.schedule.spend_allowance.<i>`, `session.dispatch.schedule.gap_remaining.<j>`
  and `session.dispatch.schedule.run_cap`, each an `integer` with the same members
  ([remedies.md](remedies.md), section 4, "Spend values"). Workflow #455 G-R2s (0.12.60 to
  0.12.76) gave the run of a task that carried the irreversible mark the values of an instance
  without a target record; since Workflow #455 G-R2x (0.12.77, register §1.499) such a run holds
  them as every run does ([resource-targets.md](resource-targets.md), "A task that can do something
  irreversible").
- The overlay is never stored: it appends no record, takes no active fact identity (0 rows in the
  capacity ledger) and is not visible to `InstanceFactSnapshot` or `ac_facts`.

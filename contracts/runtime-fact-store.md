# Runtime fact store

The Runtime keeps a second, separate fact store for facts about itself. It is
distinct from the instance fact store (`crates/actingcommand-contract/src/fact.rs`,
`InstanceFactStore`), which carries observations of the game or application
under automation. A runtime fact never describes game state, and a game
observation never enters the runtime fact store; the two key families are
disjoint by construction.

Workflow #313 owns the design. This document freezes the contract half, the
pure store, and the host wiring that makes the store ledger-backed: the three
ledger events, the append-first rule, startup replay, takeover invalidation,
the periodic snapshot, the read operation, the offline read, and the producers built so far
(see "Producers"). The `task.` family has three single-key producers (`task.game`,
`task.server`, `task.page`) and the four per-task settlement facts
(`task.<catalog_task_id>.*`, Workflow #308 slice 5b); the `backend.` family has
the backend self-check facts (`backend.selfcheck.*`, Workflow #317 slice sc1); the remaining producers
(`host.`, … facts), policy-input rewiring, and the per-instance read operation land
in later slices.

## Records

`RuntimeFactRecord` (contract module `runtime_fact`):

- `scope` — `runtime` (the whole process) or `instance { instance_id }`.
- `key` — at most 128 bytes, no whitespace or control characters, and inside
  exactly one of nine families: `device.`, `backend.`, `task.`, `host.`,
  `lease.`, `config.`, `provider.`, `eligible.`, `application.`.
- `value` — the existing `FactValue` variants; a `record_list` value holds at
  most 256 rows of at most 64 fields.
- `observed_at_unix_ms` — when the producing module observed the value.
- `source` — the `OriginModule` that produced it. The host is the only writer.
- `ttl_ms` — optional lifetime, never zero. Expiry is a read predicate:
  `is_expired(now)`; expired records stay in the store until superseded or
  invalidated, and consumers decide what an expired value means.

`RuntimeFactInvalidation` records a drop with a reason (`runtime_takeover`,
`device_closed`, `adb_unreachable`, `expired`, `operator`); its `validate` checks
the key.
`RuntimeFactSnapshot` is the sealed image of the live records bound to one
ledger position and carries schema version `actingcommand.runtime-fact.v1`.
Since Workflow #308 slice 5d-1 one image may be one part of a snapshot set:
`snapshot_id` (= `ledger_position`, the same in every part of one set),
`part` (from 1) and `parts` (at least 1). All three are defaulted on read, so a
snapshot sealed before them reads as part 1 of 1 with `snapshot_id` 0; the
change is additive on the wire, and a `deny_unknown_fields` reader pinned to an
older Runtime moves its pin.
Its `validate` checks one part: it rejects a foreign schema version
(`runtime_fact_schema_version_mismatch`), a zero ledger position
(`runtime_fact_ledger_position_invalid`), a `part` outside `1..=parts`
(`runtime_fact_snapshot_part_invalid`), more than 16 384 records
(`runtime_fact_snapshot_too_large`), and any invalid record; it is structural
only. A serialized part larger than `MAX_RUNTIME_FACT_SNAPSHOT_BYTES` — the
same 512 KiB bound one `fact.observed` event may carry — is a write-side rule:
`validate_for_append` rejects it with `runtime_fact_snapshot_payload_too_large`
when a part is sealed and again in `EventDraft::sanitize`. A decoded part is
never re-serialized for validation (Workflow #191 B1-S1), so a part sealed by an
older Runtime stays readable after an additive field. A store larger than one
part is sealed as several parts (see "Periodic snapshot"), never truncated. One
record never spans two parts, so a record too large for a part of its own is
refused before it is written, with the same code, `fact_key` its key and
`actual_bytes` against `limit_bytes`
(`RuntimeFactRecord::validate_for_append`), so that no seal stops the Runtime
over it.

## Store

`actingcommand_scheduler::facts::RuntimeFactStore` is memory-only and pure: no
clock, no ledger, no I/O. It holds at most 16 384 live records
(`MAX_RUNTIME_FACTS`, 4 096 before Workflow #308 slice 5d-1) keyed by scope and
key.

- `record` accepts a validated record. An identical record is idempotent
  (`Unchanged`); a strictly newer observation replaces the stored one
  (`Updated`); an observation at the same or an older millisecond is rejected
  (`Stale`), so a late writer can never roll a value back and two producers
  cannot race within one millisecond. Capacity overflow is an error, not an
  eviction.
- `invalidate` drops one record and returns the audit entry;
  `invalidate_instance` drops every record of one instance under the given
  families and returns one audit entry per dropped record, used on owner
  takeover and device close.
- `snapshot(ledger_position, now)` returns the sealed image of every record as
  part 1 of 1 with `snapshot_id` = `ledger_position`; `replay(snapshot)`
  replaces the store from one part.

## Ledger events

Three events in the existing `Runtime` family carry the store. Family
membership is derived, so they appear in the `events` and `changes` views
without any view definition change. All three are appended by the host with
origin source `runtime`, origin module `runtime-facts`, actor `runtime`,
severity `info`, and derived sensitivity `internal`.

| Event | Action | Payload | Links |
| --- | --- | --- | --- |
| `runtime.fact_recorded` | `fact.publish` | one `RuntimeFactRecord` | system links, plus `instance_id` for an instance scope |
| `runtime.fact_invalidated` | `fact.invalidate` | one `RuntimeFactInvalidation` | system links, plus `instance_id` for an instance scope |
| `runtime.fact_snapshot` | `fact.snapshot` | one `RuntimeFactSnapshot` part | system links |

Payload validation delegates to the record, invalidation, and snapshot
validators above; a wrong action is `invalid_runtime_fact_recorded_action`,
`invalid_runtime_fact_invalidated_action`, or
`invalid_runtime_fact_snapshot_action`. The instance link is issued for a
registered instance only; a record whose instance scope is not registered is
refused with `runtime_fact_instance_unknown` before anything is appended.
`EventQuery` selects all three with `origin_module` `runtime-facts`.

## Append-first rule

Every change is ledger-first, under the same `fact_write_gate` as the instance
fact store:

1. **Pre-check without mutating the store.** `record` runs the record's
   validation and the store's own acceptance rules against the live store: an
   identical record returns `Unchanged` and appends nothing; an older or
   equal observation is refused with `runtime_fact_stale`; a new key on a full
   store is refused with `runtime_fact_capacity_exceeded`; an invalid record
   is refused with its validation code. `invalidate` refuses an absent key with
   `runtime_fact_missing`. These are request-class errors; the ledger is
   untouched.
2. **Append.** `runtime.fact_recorded` or `runtime.fact_invalidated` is
   appended through the host's gated append path. An append failure returns
   the ledger error and touches nothing in memory.
3. **Apply.** The store is updated and marked dirty. If the store still refuses
   a change the ledger already holds, memory and ledger disagree: the host
   marks itself fatal with `runtime_fact_store_desync` and returns it.

The store keeps no pending queue: the per-record append is the persistence
step. An instance-scoped record is observational: it survives a process crash
and becomes durable across power loss at the next durable commit; a
Runtime-scoped record (the configuration inventory) is durable (see
[Durability classes](ledger-store.md#durability-classes-workflow-191-i)).
Anything not appended is gone with the process (iron rule 13).

> **Superseded by Workflow #383** (this section, "Startup replay", "Takeover invalidation" and
> "Periodic snapshot"): see "Accept-first rule (Workflow #383 target)" below. AO-4 replaces the
> append-first rule and the core's snapshot; AO-6 replaces the startup replay; each deletes the
> old text when it merges.

## Accept-first rule (Workflow #383 target)

The target of [Ledger observer](ledger-observer.md) for this store (LEDG §3.1–§3.2, §8, §14.3).

1. **Accept first.** `record` and `invalidate` apply the change to the store under
   `fact_write_gate` with today's acceptance rules (identical → `Unchanged` and nothing captured;
   older or equal observation → `runtime_fact_stale`; full store → `runtime_fact_capacity_exceeded`;
   absent key → `runtime_fact_missing`). An accepted change raises the workbench `revision` by one.
2. **Copy.** The gate G3 captures `runtime.fact_recorded` / `runtime.fact_invalidated` with the
   workbench (lineage, revision); nothing waits for the ledger. `runtime_fact_store_desync`
   ("the ledger holds a change the store refuses") cannot happen any more and is not emitted.
3. **Lineage.** The workbench opens a new lineage at every process start; its base record is the
   lifecycle phase `tagged_state_loaded`.
4. **Persistence across a restart** is the tag: only keys that match
   `ledger_observer.tag.workbench_patterns` are loaded at start, from the ledger index
   ([ledger-observer.md §11](ledger-observer.md#11-tags-and-the-index-table-ao-2-maintains-ao-5-rules-and-seeding-ao-6-loads)):
   the four settlement keys `task.*.last_duration_ms`, `.last_outcome`, `.failure_streak`,
   `.completed_at_unix_ms`, `host.scheduling_pause`, `host.install_transition` and its `.pauses`
   (since Workflow #434 LAB-6S4a, 0.12.63, loaded only so that a start invalidates what a ledger of
   0.12.62 or earlier holds of them; nothing writes them any more),
   `host.perf_baseline.*`, `host.perf_calibration.*`, `host.config_overrides`,
   `host.contained_settlement` (#411 A65), `host.idle_state` (#405 IDLE-1P), `host.agent_wake`
   (#432 AGT-1b, [agent-wake.md](agent-wake.md)), `host.capped_episodes` (#428 SCHED-C1d,
   0.12.53), `host.state_root_installation` (Workflow #453 S11, 0.12.60),
   `host.start_pause_applied` (Workflow #453 S2, 0.12.60), `host.realtime_holds` (Realtime S2,
   0.12.181), `host.storage` (#285 S12, 0.12.205) and `host.ledger_holds` (Workflow #285,
   0.12.206). Keys under
   `ledger_observer.tag.reobserve_prefixes` (`device.`, `backend.`, `application.`, `lease.`,
   `provider.`, `config.`, `task.page`, `task.game`, `task.server`, `host.pack_registry.`) are not
   loaded: this start observes or replays them again, so the takeover invalidation of
   `device.`/`backend.`/`application.` and `task.page` has nothing left to drop. Any other key is
   not loaded and reports `ledger_tag_key_unclassified` once per prefix.
5. **Snapshot.** Not built: the host seals `runtime.fact_snapshot` itself, on the performance
   monitor's thread, as "Periodic snapshot" below says, and no thread of the ledger does. The model
   has the core stop (AO-4) and the ledger seal it when a revision changed (probe T2, AO-8), so that
   the offline "latest snapshot plus later records" read keeps working.
6. **Workbench changes use only** `runtime.fact_recorded` / `runtime.fact_invalidated`; the key
   tells what changed (no per-feature record type).

**Capacity of `config.parameters`.** The one-revision v0.12.0 configuration adds about 170 keys;
the row budget is booked in [the v0.12.0 register](v012-register.md#51-capacity-of-configparameters).
Since Workflow #387 D1b the rows are one `config.parameters.<section>` fact per section, each
at most 256 rows ([runtime-config.md](runtime-config.md)). Since Workflow #515 INSTANCE-FACTS
(`runtime-client` 29) the per-instance rows are one fact per instance,
`config.parameters.instance.<instance id>` (`config_parameter_fact_section`), so their number
does not grow with the instances; a record list past 256 rows is refused naming its `fact_key` and
its rows (`count` against `limit_count`).

## Startup replay

`recover_runtime_fact_store` runs during `start_with_provider`, after
`runtime.started` / `runtime.takeover` and the `runtime.instance_bound`
events, next to the instance fact store's recovery:

1. The newest complete snapshot set is searched backwards from the ledger
   tail (Workflow #308 slice 5d-1): `runtime.fact_snapshot` events are read
   through `query_page` on that event type in sequence windows that start at
   the tail sequence and double, newest first; after a part other than part 1
   the next window reaches back no further than that part's `snapshot_id` (the
   set's earlier parts were appended after it). The search stops at the first
   complete set, so older snapshot events are not read. The newest part names
   the set's `snapshot_id` and `parts`; the set is complete when that part is
   part `parts` and the snapshot events before it are parts `parts - 1` down
   to 1 of the same `snapshot_id` and `parts`. An incomplete set (a stop while
   sealing) is skipped and the search continues with the next older part.
   Every part read is validated; a part that fails is fatal
   (`runtime_fact_replay_failed`).
2. Each skipped set is recorded, before replay, as one
   `runtime.lifecycle_observed` (severity `warning`, origin module `runtime`,
   system links) with phase
   `fact_snapshot_set_skipped { snapshot_id, parts_found, parts }`, where
   `parts_found` counts the contiguous parts found (`1 <= parts_found <
   parts`, otherwise `invalid_fact_snapshot_set_skipped`).
3. If a complete set exists, part 1 replaces the store with `replay` and the
   records of parts 2 to `parts` join it in part order through `record`.
4. Every `runtime.fact_recorded` / `runtime.fact_invalidated` with a sequence
   greater than the set's last part — or every one of them when no complete
   set exists — is applied in ledger order through `record` / `invalidate`,
   selected with `origin_module` `runtime-facts`. A `runtime.fact_snapshot`
   among them is a part of a skipped set and changes nothing.
5. Any rejection while replaying our own ledger (stale, invalid, capacity,
   missing, an unexpected payload under that module) is fatal:
   `runtime_fact_replay_failed`, with the offending sequence in the native
   detail. Nothing else is skipped.

Replay marks nothing dirty; the ledger already holds everything the store
holds. What it rebuilds does not depend on how long ago the last set was sealed:
a longer `ledger_observer.fact_snapshot_interval_ms` ("Periodic snapshot" below)
only leaves it more events to read after the set, in step 4. Their number has no
limit of its own; they are read by their `origin_module` index, a page of
`ledger_observer.history_page_rows` events at a time.

## Takeover invalidation

When the owner guard reports a takeover (a new owner epoch over an existing
state root), device-bound facts of the previous epoch are stale until the
post-connect self-check writes them again. After replay, every instance-scoped
record whose key starts with `device.`, `backend.` or `application.` is
dropped, and so is the single key `task.page` (the other `task.` keys survive a
takeover), ledger first:
one `runtime.fact_invalidated` with reason `runtime_takeover` per record
(`at_unix_ms` = the host clock now, instance link from the record's scope),
then `invalidate_instance` for the families and `invalidate` for `task.page`
per distinct instance with the same time. The
dropped keys must equal the appended keys, otherwise
`runtime_fact_store_desync` is fatal. The store is then dirty. Zero matching
records append nothing, so a fresh ledger and the startup event order are
unchanged.

Since 0.12.201 the same records of one instance, its `task.game` and
`task.server` too, are dropped with `device_closed` when its file gives it
another kind of device, an emulator for a phone or back, or a phone of the other
device system: by the apply that moves it without a restart
([runtime-interface.md](runtime-interface.md), "An emulator and a phone"), and
by a start whose configuration names another one than the stored
`config.parameters.instance.<instance id>` does, before that fact is recorded
again. A start that finds the device kind as it was drops nothing of it.

## Periodic snapshot

`append_runtime_fact_snapshot_if_dirty` seals the store only when it is dirty,
under one `fact_write_gate` hold: it reads the ledger's latest sequence and the
clock, builds the snapshot, splits its records (in store order, greedily by
serialized size) into parts of at most 512 KiB serialized, all with
`snapshot_id` = that sequence and the same `parts` (an empty store is one empty
part), checks every part with `validate_for_append` (the size, part and
position codes above surface
here as fatal host errors, before anything is appended), appends one
`runtime.fact_snapshot` per part in part order, and clears the dirty flag only
once every part is appended. A failed part append is fatal like any failed
append; the parts already appended form an incomplete set that startup replay
skips. A store that never changed appends nothing, so there is no ledger noise
before producers exist.

The performance monitor thread calls it with its own elapsed accumulator, so a
seal is attempted at most once every `ledger_observer.fact_snapshot_interval_ms`
(600 000 ms unless set, `60000..=3600000`; until 0.12.205 a constant 60 000 ms)
regardless of the performance sample interval. The key is settable and read at
every performance tick: a changed interval is in force from the next one and
measured from the last attempt. Each set carries the whole store, so it is the
interval and not the number of changes that decides how much it adds to the
ledger ([runtime-config.md](runtime-config.md), "The `ledger_observer` section").
Two attempts do not wait for the interval. Until a start has sealed once, one is
due every minute, so that starts that each run longer than a minute but shorter
than the interval do not leave the next one ever more changes to replay. And an
attempt whose read of the ledger's position the writer did not answer in time
is skipped, said in the daemon's log, and made again one minute later. A
Runtime that closes seals nothing: the next start replays the changes since the
last set. When that thread
is not spawned (no performance sample interval and frame retention disabled)
or has exited (sampling stopped with retention disabled), periodic snapshots
stop; durability then rests entirely on the per-record events, which is the
rule anyway (instance-scoped records are observational, durable across power
loss from the next durable commit). The snapshot only shortens replay.

So the interval costs no fact when the process crashes. A power loss is another
matter: it can take the observational records after the last durable commit,
whatever the interval ([ledger-store.md](ledger-store.md), "Durability
classes"). A set is itself a durable commit. While nothing else commits durably
and a long read snapshot keeps the write-ahead log from being copied back, it is
the only thing that makes those records durable, and they wait for it up to the
interval: ten minutes by default, where it was one until 0.12.205.

## Read operation

`RuntimeOperation::RuntimeFactSnapshot` (no source gate beyond a valid client
origin, like `Status`) returns
`RuntimeResult::RuntimeFactSnapshot { snapshot, config_version }`: the live store
sealed under the write gate at the ledger's latest sequence, with
`taken_at_unix_ms` from the host clock, as part 1 of 1 with `snapshot_id` = that
sequence (the 512 KiB part bound does not apply to the read), and the settings'
version read with it under the settings' gate. `ledger_position` therefore names
the last event the reader can rely on having been applied; every accepted record
and invalidation at or below it is reflected. The read appends nothing and does not mark the store
dirty. `RuntimeHost::runtime_fact_snapshot` and
`RuntimeClient::runtime_fact_snapshot` expose the same read. Over IPC, a store
whose reply receipt would exceed the host's `maximum_frame_bytes` is refused
with the request error `runtime_fact_snapshot_too_large_for_frame` (receipt
state `denied`, not fatal) instead of failing the frame write. There is no
paged whole read yet (the Lab's `facts --program` without `--prefix` reads
the whole store, and is refused past the frame); a paged read is a follow-up.
The offline read below has no frame bound.

**The read by key prefixes** (FACT-PREFIX, `runtime-client` 27; [component-interfaces.md](component-interfaces.md), the `runtime-client` row of revision 27):

- The request's optional member `key_prefixes` names 1 to 16 prefixes
  (`MAX_RUNTIME_FACT_KEY_PREFIXES`), each not empty, at most 128 bytes (a key's
  bound) and without a control or whitespace character; any other list is
  refused as an invalid request (`invalid_runtime_fact_key`, `key_prefixes`). A
  prefix need not end at a family's dot: a whole key (`host.config_overrides`)
  is a prefix too, and one no key starts keeps nothing. Without the member the
  request, and its answer, are byte for byte those of revision 26.
- **A record is kept when its key starts with any one of the prefixes**, a
  comparison of the key's bytes, **whatever its scope**: the Runtime-scoped
  records (`config.parameters.<section>`, `host.config_overrides`) and the
  instance-scoped ones (`backend.selfcheck.<entry>.<suffix>`, `task.game`,
  `task.server`, `task.page`, `device.link`) alike, every instance's. The kept
  records keep the store's order, so they are, record for record, the whole
  read's records kept by the same prefixes.
- They are kept under the same write gate the whole read seals under, before
  the answer is built and measured: **the answer's snapshot header is the whole
  read's**, `ledger_position` the ledger's sequence at that sealing (with the
  same meaning), `taken_at_unix_ms`, `snapshot_id` = that sequence and part 1 of
  1; only `records` is kept. **`config_version` is answered as for the whole
  read**, the settings' version read with the records under the settings' gate,
  so a reader of the configuration facts asks only their keys and still has the
  `expected_version` of its next `ConfigureSettings`; there is no other request
  kind for it. **The answer adds `records_total`**, the store's records before
  the prefixes, present exactly when the request carried `key_prefixes`.
- A read by prefixes whose kept records still pass the frame is refused
  `runtime_fact_snapshot_too_large_for_frame`, as the whole read is; no new code
  is added and the sealed snapshot's shape does not change.
- **A Runtime of revision 26 or lower does not read the member**: its request
  kind is a unit variant of an internally tagged enum, which passes over a member
  it does not name, so it answers the whole store without `records_total`, or
  refuses it past the frame. A client therefore sends `key_prefixes` only to a
  Runtime whose program root's `runtime\BUILD-MANIFEST.json` declares
  `runtime-client` 27 or later under `interfaces` (as FGBG-1 reads it before
  `pending_move`; the installer reads its root's, the overview its place's, the
  Lab's other readers the root they run from, found by the program's place alone
  without reading the configuration, `actingcommand_lab_ops::runtime_facts`). For
  any other Runtime, a manifest that cannot be read included, it reads the whole
  store as before and keeps the prefixes itself, its refusal past the frame
  answered as it is (`RuntimeClient::runtime_fact_snapshot_kept`). When the
  revisions could not be learnt, that refusal says why the read was whole, as a
  `related` link: `install_root_unresolved` (no program root) or
  `install_build_manifest_unreadable` (the manifest could not be read).
  `RuntimeClient::runtime_fact_snapshot_by_prefixes` takes an answer without
  `records_total`, or one that holds a record no prefix starts, as an unexpected
  result.
- The installer's configuration read asks only the keys it reads
  (`config.parameters.`, `config.start`, `config.selection`,
  `host.config_overrides`, `host.scheduling_pause`, `device.link`), and so do
  the Lab's readers of the Runtime's facts (the overview, a diagnosis's
  `not_run`, `perf-preset`, `wake-test`'s row, `evidence mark-seen`'s
  `covers`, `config` and `facts --program --prefix`; the instance
  settings `do`, `ensure`, `wait` and `session recover --capture` read, and the
  instance listing's `runtime_backends`, by `config.parameters.`).

The Lab's `facts --program [--prefix <prefix>]`
prints the snapshot (Workflow #389 MCP-4; MCP `ac_facts` with
`program`) as `{scope, read_at_unix_ms, snapshot, records_total, records_kept}`:
`read_at_unix_ms` is the snapshot's `taken_at_unix_ms`, and `--prefix` keeps
only the records whose key starts with it, read by that prefix as above
(`records_total` counts the store's records, `records_kept` those printed). `facts <instance>` reads one
instance's facts instead ([instance-fact-store.md](instance-fact-store.md),
"Reading the seeds"); `--program` with an instance is a usage error.

The Lab's `config` runs the same
`runtime_fact_snapshot` read (no new operation) and prints only the `config.*`
records: `config.subsystems`, `config.selection` when recorded, and every
`config.parameters.<section>` in key order (Workflow #387 D1b), as a JSON array
of `RuntimeFactRecord` objects in the same shape the snapshot carries them, under
`records` of `{scope, read_at_unix_ms, records, records_total, records_kept}`
(Workflow #389 MCP-4, the `ac_facts` answer of scope `config`). A
snapshot without `config.subsystems` or without any `config.parameters.<section>`
is an error (`config_facts_missing`, exit code 1), never an empty array. Plain `status`
is unchanged; `--config` on any other command is a usage error.

## Offline read

`actingcommand_ledger_forensics::runtime_facts_at(state_root, position,
deadline)` is the single offline implementation of the startup replay above,
bound to a ledger position (inclusive) instead of the latest one. The UI and
every other offline consumer call it, or `runtime_facts_at_per_phase(state_root,
position, budget)`, the same read with a deadline per phase; none folds
`runtime.fact_*` events itself. Its three steps are its phases (Workflow #395),
named `read_runtime_facts_position`, `read_runtime_fact_snapshot_set` and
`read_runtime_fact_changes`. `runtime_facts_at`'s one `deadline` bounds them
together; `runtime_facts_at_per_phase` gives each phase its budget from the
phase's own start, and the snapshot serves each later phase under that phase's
deadline (`GlobalLedgerMetadata::set_read_deadline`).

1. It opens one read-only metadata snapshot of the state root
   (`GlobalLedger::open_metadata`, the source `actingledger views` uses) and
   reads through the shared view page at snapshot `position`.
2. The newest complete snapshot set at or below `position` is found with the
   startup rule (Workflow #308 slice 5d-1; the same contract function): the
   sequences of the snapshot events are read without payload, then the parts
   are read one at a time, newest first, each validated, until the first
   complete set. Its parts' records fill the empty store in part order;
   without a complete set the store stays empty. An incomplete set is passed
   over without a record (the read writes nothing).
3. Every `runtime.fact_recorded` / `runtime.fact_invalidated` after that
   set's last part, through `position`, is applied in ledger order under the
   store's rules; a `runtime.fact_snapshot` among them (a part of an
   incomplete set) changes nothing. An identical record changes nothing; an
   older or equal observation, a new key on a full store, an invalid record or
   snapshot part, an absent key on invalidation, or any other payload under
   `runtime-facts` fails with `runtime_fact_replay_failed` naming the sequence.
   No partial store is returned.

Takeover and device-close drops need no rule of their own: every dropped key is
its own `runtime.fact_invalidated` event. A position between `runtime.takeover`
and that takeover's `runtime_takeover` invalidations shows the previous epoch's
records; the host serves no online read there.

The result `ForensicRuntimeFactsResult` is one of:

- `available { source, position, facts }` — `facts` is the `RuntimeFactSnapshot`
  the online read returns, records in scope-then-key order, with
  `ledger_position` = `snapshot_id` = `position`, part 1 of 1.
  `taken_at_unix_ms` is the ledger's latest time through `position`: the maximum timestamp of
  the events at or before it, not the timestamp of the event at it, since a record's time is not
  monotonic in sequence (#411 A24); the online read samples the host clock instead,
  which the ledger does not record. Expired records are included, as online;
  expiry stays the consumer's `is_expired(taken_at_unix_ms)`. `source` is the
  final page's `LedgerReadScope` (`offline`, complete, scanned through
  `position`).
- `not_available { position, latest_sequence, reason }` — `ledger_empty` (the
  snapshot holds no event) or `position_beyond_snapshot`.
- `failed { position, outcome, detail, io_kind? }` — `outcome` is the failure
  as a code with its `operation` (ledger revision 3; was `code` and `operation`):
  position 0 (`runtime_fact_ledger_position_invalid`), an empty state root
  (`invalid_state_root`), the ledger's own open and read codes (`ledger_io` for
  an absent ledger, `ledger_read_budget_exceeded`), a source that is not
  completely readable (`runtime_facts_source_incomplete`), no event at the
  position (`runtime_facts_position_missing`), the cooperative deadline
  (`runtime_facts_read_budget_exceeded`), or `runtime_fact_replay_failed`.
  When a deadline runs out (`ledger_read_budget_exceeded` or
  `runtime_facts_read_budget_exceeded`), the outcome's `operation` names the
  phase it ran out in.

`actingledger --state-root <state-root> facts --at <sequence>` prints the
result as one JSON line under `command: facts`, with 30 s for each phase. It exits
0 only for `available`; otherwise the result is printed first and the tool
exits nonzero with `runtime_facts_not_available` or the failure code.

## Producers

Seven producers write the store today; all go through the append-first rule
above, with source `runtime` except the settlement facts (source `policy`) and
the backend self-check facts (source `device-proxy` or `capture`).

- `device.connected` (slice #316-B) — instance scope, `boolean`: the running
  state emulator instance control observed after `status` / `start` / `stop` /
  `restart`. After `stop` the key is also invalidated with `device_closed`.
  Slice #316-B3 adds a second invalidation path: a failed ADB read of what is in
  front (below; the switch before a run, an idle `close_app`, an external step's
  check; no input since 0.12.185) invalidates the key with `adb_unreachable`, even while
  a Nemu session still delivers frames, because ADB is the only health anchor.
  Slice #316-P4 adds the second `adb_unreachable` invalidation point: a physical
  instance's first contained-task capture that fails while one ADB baseline
  probe fails too invalidates this key and `application.foreground` the same way
  (#411 A7: for any of the instance's capture codes; the run fails nonfatal).
  Workflow #398 RD-2: for a bound handset the device-link watch writes it too:
  `false` when the handset leaves `device` for a state adb reports, `true` when
  the watch's first list finds it prepared at `device` and when its restore
  preparation passes; each only when the value changes. #411 A48: a
  self-check that recognizes an emulator running while the Runtime held it
  stopped or unrecognized records it `true` once the ADB baseline answers
  ("Emulator status first" below).
- `device.link` (Workflow #398 RD-2, model-398 v1.1 §4.7) — instance scope,
  `string`, a bound handset only: the state of its wired device link as the
  `adb track-devices` watch reports it (`device`, `absent`, `offline`,
  `unauthorized`, `no_permissions`, `other`) or `unwatched` while the watch is
  failed or (since 0.12.198) its first list is overdue. Recorded only when it
  changes, with source `runtime`. A handset back at
  `device` gets its connection preparation on a self-check claim after
  `device_link.settle_ms` (a new trigger of the preparation phase, cause: the
  link was restored).
- `device.screen`, `device.keyguard`, `device.battery`, `device.thermal`,
  `device.screen_off_timeout_ms` (Workflow #398 RD-5b, model-398 v1.1 §7.6) —
  instance scope, a bound handset only, source `runtime`, each with the lifetime
  `device_state.fact_ttl_ms`: what the device-state sampling read while the
  link is `device`. `device.screen` is `awake`, `asleep`, `dozing` or
  `dreaming`; `device.keyguard` is `none`, `insecure` or `secure`; both are
  `by_convention` for a handset whose touch backend in effect is `acipb`, whose
  power and keyguard are never read (Workflow #515 ACIPB-WIRE,
  [device-binding.md](device-binding.md), "The ACIPB backends");
  `device.battery` is one `record_list` row (`level` 0-100, `plugged`
  `unplugged`/`ac`/`usb`/`wireless`/`dock`, `status`
  `unknown`/`charging`/`discharging`/`not_charging`/`full`,
  `temperature_deci_c`); `device.thermal` is a thermal status word;
  `device.screen_off_timeout_ms` is a duration. A changed value is recorded at
  once, an unchanged one when its record would expire before the next sample. A
  read that failed writes nothing. No value names the device.
- `application.foreground` (slice #316-B3) — instance scope, `string`: the
  package name Android reported as the resumed activity, read through ADB
  (`dumpsys activity activities`, `contracts/application-lifecycle.md`). Since
  0.12.185 the switch before a run writes it (`contracts/device-group.md`, "The
  switch before a run"): the package it read in front, the instance's own or
  another one, and, once the startup package it ran succeeded, the instance's
  own again; an external step's check before its program starts writes what it
  read. Until then the foreground gate wrote it before every pointer input. It is
  recorded only when the value differs from the stored one, so an instance that
  stays in one application appends one record; two observations inside one
  millisecond keep the first. An instance that takes no switch (one that declares
  no startup package, a person's direct run of an instance alone) gets none.
  Invalidated with `device_closed` after emulator `stop`, with
  `adb_unreachable` on an ADB failure, and with `runtime_takeover` like every
  device-bound family. Never written for a fixture instance. The switch before a
  run never writes it for an iOS handset; an external step's check writes what it
  read of one as of any other.
- `task.game` and `task.server` (Workflow #191, slice g) — instance scope,
  `string`, no lifetime: the admitted contained-task package's `control.json`
  `game` and `server` declarations, copied verbatim (the Runtime names no game
  or server of its own). The host records both for the leased instance right
  after `task.package_admitted` is appended, each only when its value differs
  from the stored one, so repeated runs of packages with the same declarations
  append nothing; two observations inside one millisecond keep the first. An
  entry-recovery package's admission records nothing. Invalidated with
  `device_closed` after emulator `stop`; an ADB failure and a takeover leave
  them in place (they name the last admitted package, not device state).
  Written for fixture and physical instances alike.
- `task.page` (Workflow #191, slice g) — instance scope, `string`, no lifetime:
  the page label the last contained-task recognition matched (`matched_page`
  of `task.recognition_completed`), copied verbatim. Recorded right after that
  event is appended, only when a page matched and the label differs from the
  stored one; an unmatched recognition leaves the stored value in place.
  Invalidated with `device_closed` after emulator `stop`, with
  `adb_unreachable` wherever `device.connected` is (a failed read of what is in
  front and contained-task capture), and with `runtime_takeover`. Written for fixture and
  physical instances alike.
- Settlement facts (Workflow #308, slice 5b) — instance scope (the registered
  instance the policy run was dispatched to), source `policy`, no lifetime,
  all four with `observed_at_unix_ms` = the run's settlement time. They describe
  the latest settled policy run of one catalog task on one instance:
  - `task.<catalog_task_id>.last_duration_ms` (`integer`): the run's
    `runtime_ms` when it succeeded; for a failure, the execution record's
    `observed_at_unix_ms` minus the admission's `admitted_at_unix_ms` (0 when a
    settlement reconciled from ledger timestamps precedes its admission).
  - `task.<catalog_task_id>.last_outcome` (`string`): `succeeded` or `failed`.
  - `task.<catalog_task_id>.failure_streak` (`integer`): consecutive failed
    runs of that task on that instance ending at this run; 0 after a success.
  - `task.<catalog_task_id>.completed_at_unix_ms` (`integer`): the settlement
    time.

  A stopped run (Workflow #429 R-6b, since 0.12.55; `policy-suspension.md`,
  "A stopped run") is no settlement for these four (since 0.12.55): its
  settlement records none of them, also for a pair whose only run it is;
  they keep describing the pair's latest run that succeeded or failed, and
  `last_outcome` keeps its two values.

  The host records them right after `policy.execution_recorded` and its
  `policy.dispatch_completed` are appended (live settlement, the replayed
  completion of an already recorded execution, and the reconciliation trigger),
  computed from the policy dispatch records, so the values equal the evaluator
  inputs of "Settlement feedback and eligibility age" in
  `contracts/scheduling/README.md`. Once per startup, after the configuration
  facts, the host derives the four facts of every pair's latest settled run
  again: settlements reconciled during startup (before this store exists) and a
  stop between a settlement and its facts reach the same store state as the
  live path, and identical records append nothing, so replay never appends a
  record twice. A pair whose instance is no longer registered has no instance
  scope and keeps what the ledger holds. Any refusal while recording them
  after a settlement (live, replayed or reconciled) is fatal: the settlement
  is already durable. At the start's derivation (ISO-START-1, since 0.12.52,
  `v012-register.md` §1.301) a refusal of one pair's facts is that pair's
  alone, and the start goes on with the other pairs: a pair whose record the
  store refuses before anything of it is appended (stale, invalid, over
  capacity) or whose value does not fit is recorded once,
  `policy_settlement_facts_skipped` (Warning, under the instance's links,
  with the task, the instance alias, the refused key and its observation, the
  refusal's code as `failure_code` and the refusal as the `caused_by` link,
  which for `runtime_fact_stale` carries the stored record's observation),
  and nothing more of the pair is written. A stale pair holds nothing: the
  store holds a record of the key at least as new. Any other refused pair
  pauses its instance with that code as the reason, after the persisted
  pauses are restored and before any instance is prepared, as the start holds
  the instance of a dispatch it could not settle. A fatal failure (the
  ledger's append, a lock, the store and the ledger disagreeing, a failure
  after a record's commit) still fails the start. They survive a takeover and
  emulator `stop`.
  The key bound limits a catalog task id to 102 bytes (128 −
  `task.` − `.completed_at_unix_ms`); catalog activation, rollback and
  promotion refuse a catalog with a longer task id with
  `task_id_too_long_for_facts` (request class) before anything is appended, so
  no run of such a task can exist.
- Backend self-check facts (Workflow #317, slice sc1) — instance scope, no
  lifetime, source `device-proxy` for the `input` and `nemu` entries and
  `capture` for `capture`. Every original open of one entry for one instance,
  success or failure and whatever the provider (native, fixture simulation,
  unobserved), is recorded as one `runtime.lifecycle_observed` event with phase
  `backend_open_observed` (`backend-open-observation.md`); right after that
  event the host records four facts from its report, all from one host-clock
  sample, under `backend.selfcheck.<entry>.` where `<entry>` is `input`,
  `capture` or `nemu` (the `nemu_pair` entry):
  - `status` (`string`): `passed` when the report's `status` and `connection`
    are `passed` and so is the entry's own check (`input_check` for input,
    `capture_check` for capture, both for nemu); `failed` when any of those is
    `failed`; otherwise `unknown` (an unobserved provider, a fixture
    simulation, or a check the open did not make).
  - `generation` (`integer`): the report's `session_generation`.
  - `selected` (`string`): the selected backend name, or `-` when none was
    selected.
  - `checked_at_unix_ms` (`integer`): the clock sample, saturated at the
    largest integer for a wall clock beyond it (the records'
    `observed_at_unix_ms` stays exact).

  Each record's `observed_at_unix_ms` is the clock sample, or one millisecond
  after the stored record of the same key when the sample is not later (an
  open of the entry in the same millisecond or after a wall-clock step back),
  read and written under one `fact_write_gate` hold, so a newer open of the
  same entry always replaces all four and never meets `runtime_fact_stale`.
  A report whose event links carry no instance fails with
  `backend_selfcheck_instance_missing` (fatal); every refusal of a record is
  returned to the open's observation consumer, whose existing failure path
  poisons the Runtime exactly as a failed event append does. For a device
  self-checked instance (`instance-fact-store.md`, "Backend self-check
  availability") one `device.self_check` status hint follows the four facts
  under the same gate hold (`backend-open-observation.md`, "Device self-check
  event", Workflow #317 sc3). A lease release, a task end
  or a retained-session close leaves them in place: they describe the last
  open. Invalidated with `device_closed` by emulator control after `stop`,
  `start` and `restart`, once the endpoint was rebound (or returned to
  pending) and still under the instance admission guard, so a session opened
  on the new binding never loses its facts; and with `runtime_takeover` as
  part of the `backend.` family. An ADB failure leaves them in place. The
  policy layer does not read them; a device self-checked policy instance is
  available only while they pass (Workflow #317 sc3, which replaced sc2's
  bounded reading; `instance-fact-store.md`, "Backend self-check
  availability"). The connection preparation phase below writes them at
  startup, after emulator `start` / `restart`, on an instance resume and on
  `SelfCheckInstance`. The Lab's `facts --program` lists them.
- `config.subsystems` and `config.parameters.<section>` (Workflow #318,
  slice 1; one parameters fact per section since Workflow #387 D1b) —
  runtime scope, `record_list`, no lifetime: the in-memory runtime
  configuration manifest (`RuntimeConfigManifest` in contract module
  `runtime_fact`). `actingd` builds it in `assemble` from what it actually
  applies and hands it to the host with
  `RuntimeHostConfig::with_config_manifest`; `RuntimeHostConfig::validate`
  runs the manifest's own validation (at most 64 subsystems and 256
  parameters per section; names and keys non-empty, control-free, at most
  128 / 128 bytes, and a section whose fact key is a valid runtime fact key)
  and refuses a bad one with `invalid_runtime_config_manifest`. The host
  records the facts once per startup, after the startup events, replay and
  the instance-fact synchronization and before any instance is prepared,
  with the restored instruction values in effect ([runtime-config.md](runtime-config.md),
  "Restore at start"); a refusal there (stale, capacity, invalid) fails
  startup through the normal abort path. A section is recorded again when a
  `ConfigureSettings` instruction changes one of its keys. On a restart the
  replayed records are superseded by the fresh observation, never refused as
  stale. Hosts built without a manifest (tests, `actinglab` goldens,
  `ledger-maintenance`) record nothing.
  - `config.subsystems` rows: `name` (string), `enabled` (boolean),
    `code` (string, the subsystem's `config_subsystem_*` outcome code, ledger
    revision 3) plus each scalar value of that outcome under its own key (for
    example `count`); no links. A row `env_overrides` an earlier Runtime
    recorded may also carry `ignored_variables` (retired with it in 0.12.196).
  - `config.parameters.<section>` rows (the section is the key's first
    segment, `top_level` for a key without a dot; since Workflow #515
    INSTANCE-FACTS a per-instance key `instance.<instance id>.<member>` is a
    row of its instance's own `config.parameters.instance.<instance id>`, the
    row itself as before, and the bound of 256 parameters holds per fact):
    `key` (string, the whole key), `value`
    (the effective scalar: `string`, `integer`, `boolean` or `duration_ms`),
    `source` (`explicit` for a value set in the configuration file, `default`
    for a library default, `instruction` for a value a `ConfigureSettings`
    instruction set, `discovered` is reserved for values learned at startup
    and is not produced yet), `settable` (boolean: whether an instruction may
    change the key while the Runtime runs; Workflow #387 D1b). Values are effective values, not raw file contents: since Workflow
    #318 cfg2 every one is read back from the assembled `RuntimeHostConfig`
    (scheduler, policy cadence, performance control, I/O timeout, frame
    bound, capacity thresholds, frame retention), and a host that cannot report
    one fails assembly with `config_manifest_incomplete` instead of writing a
    default; the sections the configuration mechanism resolves (Workflow #387
    D1b on; since Workflow #385 P-c the `performance` section, the pressure
    streaks `performance.pressure_start_samples` /
    `performance.pressure_end_samples` among its keys) are the values the host
    is assembled with. Configured daemon-level device tool paths appear as
    `device_paths.<name>` (`explicit`); unconfigured ones are omitted. The
    secret fingerprint salt is never a value: only
    `secret_fingerprint_salt_bytes`, its byte length, is reported. Since
    Workflow #318 cfg3 every configured instance, in declaration order, adds
    `instance.<instance_id>.stuck_recovery` (`boolean`) and
    `instance.<instance_id>.stuck_recovery_cooldown_secs` (`integer`), read
    back from the host's per-instance stuck-recovery settings and `explicit`
    when the instance named the field; they are keyed by the registry's bounded
    `instance_id` (`instance_<32 hex>`), never by the alias, which may exceed
    the 128-byte key bound. Workflow #369 S6a adds
    `instance.<instance_id>.start_emulator` (`boolean`, `explicit`; not
    settable until Workflow #429 R-3, settable since 0.12.39,
    `contracts/runtime-config.md`, "Starting an instance's emulator") for an
    instance whose entry names `start_emulator`, and nothing for one that does
    not (off). Workflow #513 A2 (0.12.130) retired the four
    `policy.monitor.*` rows Workflow #397 added with a `policy` section; a
    `config.parameters.policy` fact an earlier start recorded with them is recorded
    again at the next start, with this start's `policy` rows, or empty when the
    manifest has none (a section the manifest no longer has is recorded empty).
- `config.start` (Workflow #454, 0.12.59; register §1.348) — runtime scope, `record_list`, no
  lifetime, source `runtime`: what this start found, one row `{owner_epoch, first_start,
  tagged_state}`: the start's owner epoch (as the status spells it), whether it found no earlier
  start record (`first_start` true: no `runtime.started` or `runtime.takeover` before its own, the
  root's first start, which writes no seeding marker, [ledger-observer.md](ledger-observer.md)
  §11.5) and whether it seeded or loaded the tagged state (`seed`, `load`). Every start of a
  build that records it (0.12.59 and later) and records the configuration facts records it with
  them, after `config.parameters.<section>` and before any instance is prepared, so the record an
  earlier start left (the start replays it) is overwritten with the start's own epoch before the
  Runtime is ready; a refusal fails the start, as for the other configuration facts. A start that
  does not record it, a build before 0.12.59 (after a rollback to one) or a start without a
  configuration manifest (a host built without one), leaves the last row in place, which then
  names another epoch than the running one; a reader compares the row's `owner_epoch` with the
  epoch it judges. Re-observed like every `config.` fact
  (`ledger_observer.tag.reobserve_prefixes`), never tagged. The installer (the Lab's rescue module) reads it before a
  stop and compares its epoch with S0's ([install-cli.md](install-cli.md), "The post-start checks
  (INST-2)"); a reader built before it ignores it, as every reader of the snapshot reads only the
  keys it knows.

- `host.scheduling_pause` (Workflow #361 B1) — runtime scope, `record_list`,
  no lifetime: the operator's held scheduling pauses, one row per pause
  (`scope`, `instance_alias`, `pause_reason`, `since_unix_ms`,
  `set_in_owner_epoch`, `restored_from_owner_epoch`; PAUSE-EXPIRY: and
  `expires_at_unix_ms` on the row of an instance pause that has a deadline),
  recorded before every pause or resume changes the gate and again by the start
  that restores them (`contracts/scheduling-pause.md`, "Persistence and expiry").
- `host.contained_settlement` (#411 A65, 0.12.12) — runtime scope, `integer`,
  no lifetime: the ledger sequence of the start event (`runtime.started` or
  `runtime.takeover`) of the last start that completed the settlement of
  direct contained runs left open by earlier epochs. Each start records it
  once that settlement has completed, with its own start event, and the next
  start settles the open direct runs first recorded after the start event it
  names, so a start that failed after appending its own start event leaves
  the earlier epochs' runs to the next start. Without the fact a start
  settles the runs of the epoch before its own. A value that is not the
  Runtime's integer or names no earlier start event fails the start with
  `contained_settlement_anchor_invalid`. Since 0.12.75 (Workflow #485
  START-1, register §1.489) the settlement does not read the range whole: the
  runs with a record in it come from the ledger's link rows alone
  ([ledger-store.md](ledger-store.md), "The runs of a range"), its semantic
  terminals (`task.completed`, `task.failed`, `task.cancelled`) and package
  admissions (`task.requested`) are read by type, and a run with one terminal
  and at most one package admission there is finished and not read. Every
  other run is read: its records of the range by its run link (the first
  semantic fact is the run's, and a semantic fact without the run's whole
  identity fails the start with `contained_task_identity_missing`), then as
  before by its request, its run and its lease, in the order of the runs'
  first facts. On a sound ledger the runs settled, the records written and
  their order are those of the whole read. A finished run is no longer checked
  at the start for its identity across its request's records
  (`contained_task_recovery_identity_invalid`) or for the identity of each of
  its semantic facts (`contained_task_identity_missing`). A double package
  admission (`contained_task_request_package_reused`) or a double terminal
  (`contained_task_terminal_state_inconsistent`) is found at the start only
  when both records lie in the range on one run's link: those reads by type
  count them by run, and such a run is read and checked as before. A pair
  across the anchor is not found at the start, and was not before 0.12.75
  either (a request with a semantic fact before the range is left before
  those checks). Neither `ledger-maintenance verify --full` nor the
  background scrub finds what the start no longer checks: they find a record
  changed after it was written, not one the Runtime itself wrote wrongly.
  Only a later request naming the run's request reads its records again: a
  direct run sent again with that request id refuses two package admissions
  or another correlation or instance (`Denied`), and on two terminals,
  another task, run or lease, or a semantic fact without the whole identity
  it is `poison_without_terminal`, which latches the running Runtime; a
  cancellation of that request latches it on two terminals or a terminal
  without its lease link. Nothing else finds them (register §1.489). The
  developer line
  `actingd contained_settlement runs=<n> finished=<n> read=<n> records=<n>`
  says what one settlement read.
- `host.idle_state` (#405 IDLE-1P, 0.12.20) — runtime scope, `record_list`,
  no lifetime: the instances the idle action closed, or is closing. The first
  row names the writer, `start_anchor` alone (an integer, since 0.12.25, #405
  N-2: the start event sequence of the recording start, as
  `host.contained_settlement` names it; it was the owner's `owner_epoch`);
  each further row is one instance (`instance_alias`, `action` `close_app` or
  `stop_emulator`, `wake_at_unix_ms` when a wake is planned, and, since
  0.12.25 (#405 O-2), `woken` true for an instance woken whose startup package
  has not run, its `wake_at_unix_ms` the time it was woken). Since 0.12.26
  (W2-B), after those rows, one row per instance whose startup package an
  emulator start (an operator's `start` / `restart`, or a configured start)
  queued behind a scheduling pause: `instance_alias` and
  `startup_package_queued` (true) alone, from the hand-off until the package's
  claim is granted or an emulator control cancels it; a start restores it
  (for an instance still registered with its startup package configured, and
  not woken by the same record) and schedules the package again behind the
  restored pause ([emulator-control.md](emulator-control.md), "Startup package
  hook"). A build before 0.12.26 reads a record with such a row as another
  shape (below). Recorded
  whenever that set or a wake changes and again by the start that restores
  the idle planner from it ([runtime-config.md](runtime-config.md), "The
  `idle` section"). A start of a configuration that names an idle action
  records it even when no instance is closed, so the next start knows. A
  start restores from it only when its writer is the last start that
  completed its settlement (the anchor `host.contained_settlement` named
  before that start; an owner that settled no start in between, such as an
  offline ledger maintenance, leaves it current); a record another start
  wrote (a start that kept none ran in between, such as a rollback's older
  build) leaves every instance's state unknown (closed, never open, with its
  wake at the start's time, so the start's first idle check wakes it once). A
  woken row is restored as closed, owing its wake at the time it was woken, so
  the start's first idle check queues its startup package again. A value of
  another shape is `invalid_runtime_state_fact` (operation
  `restore_idle_state`), recorded, and the start goes on with every
  instance's state unknown; a record a build before 0.12.25 wrote (its writer
  row names `owner_epoch`) is one. IDLE-2 (0.12.54): under `idle.action`
  `auto` a row's `action` is the tier the instance took (`close_app` or
  `stop_emulator`), never `auto`, so the shape and an older build's read are
  unchanged; an instance that rested at home is open and has no row; an
  unknown state of an `auto` instance counts as closed after the highest tier
  it can take (`stop_emulator` with its emulator start, `close_app` without).
- `host.capped_episodes` (#428 SCHED-C1d, 0.12.53; register §1.299 SC1-11;
  [scheduling/README.md](scheduling/README.md), "Episodes survive") — runtime
  scope, `record_list`, no lifetime, source `runtime`: the capped spending
  order's episodes, kept across a start under iron rule 13 (no state file).
  The first row names the writer, `start_anchor` alone (an integer: the start
  event sequence of the recording start, as `host.idle_state`'s, #405 N-2).
  Then, per instance and pool with an open or waiting episode, one episode row
  (`instance_alias`, `pool_id`, `capped_episode` its number, `capped_round` its
  rounds, and while a round is under way `round_started_at_unix_ms` and
  `pool_reading`, the reading the round's plan starts from), its consumer rows
  (`consumer_task_id`, `consumed`, `limited`: the consumers key) and, while a
  round is under way, its member rows in the round's frozen order
  (`member_task_id`, `consumed`, `passed` true for a member the round passed,
  with `gate_code` when it was passed with one). A record row holds scalars
  only, so an episode's lists are rows of their own after it. Recorded after
  every evaluated cycle that changed an episode and once by a start that found
  the fact, under its own anchor; a Runtime that never has an episode records
  none. Workflow #522 BOOK-B4a-3 (since 0.12.191): a round whose every member
  the round passed, in the order and by the gates of the recorded one, is no
  change: while a gate refuses them all, each evaluation begins such a round and
  the next one ends it, and only the first is recorded. The rows then name that
  round's number, start and reading, and a start counts its rounds on from it.
  A start keeps it by the anchor rule of `host.idle_state` (only when its
  writer is the last start that completed its settlement); what it cannot keep
  (a value of another shape or against its rules, a stale one, an episode whose
  instance is not registered or whose pool the active catalog does not give a
  declared valuation) is dropped with the warning `capped_state_failed`
  (`operation` `load_capped_episodes`), and a record the store refuses for this
  fact alone is the same warning (`operation` `store_capped_episodes`); neither
  stops the Runtime or an instance. At most 256 rows (writer, episode, consumer
  and member rows together); a larger list is a record the store refuses.
- `host.state_root_installation` (Workflow #453 S11, 0.12.60;
  [state-root-installation.md](state-root-installation.md)) — runtime scope,
  `record_list` of one row, no lifetime, source `runtime`, observed at the claim's
  time: the claim of the state root by the installation the Runtime runs from,
  mirrored once from the state root's record `installation.json` for the audit
  trail: `claimed_at_unix_ms`, `claimed_by_pid`, `claimed_by_owner_epoch` (as the
  status spells it) and, when the record names the build's commit,
  `claimed_by_build_commit`; never the installation's number. The fact follows
  the record: recorded once the ledger is open by the start that placed the
  record, or, from the record, by a start that finds its installation's record
  while the store holds no such fact (an earlier start placed the record and
  failed before the fact). Since Workflow #453 S12 a start compares the claims:
  it records the fact from the record whenever the latest such fact is not of
  the record's claim (another `claimed_at_unix_ms` or `claimed_by_owner_epoch`),
  so after a hand-over by `actingd claim-state-root` the next start records the
  new claim once; such a row also carries the optional
  `previous_claimed_at_unix_ms`, the stored claim's time, and is observed at the
  claim's time or one millisecond after the stored observation when that is not
  earlier. A start whose record's claim the latest fact is records nothing. A
  Runtime not started from an installation root never records it. Tagged
  (`tag.workbench_patterns`), so a start loads it.
- `host.start_pause_applied` (Workflow #453 S2, 0.12.60; register §1.362;
  [scheduling-pause.md](scheduling-pause.md), "Pauses held at a first start")
  — runtime scope, `record_list`, no lifetime, source `runtime`: the
  configuration entries whose first-start pause was applied, one row per
  entry `{instance_id, applied_at_unix_ms}` (the entry's instance id as the
  configuration names it, `timestamp_ms` the clock when it recorded the row).
  Recorded by a start that applies an entry declaring `start_paused` whose
  instance id no row names yet, after that start recorded its pause
  (`host.scheduling_pause`), and (fix 1) by the release of a pause of another
  reason that held such an entry at its start, after that release recorded the
  `instance.added` pause it holds in that pause's place. Each record keeps the
  rows it found whose instance id the start's configuration names (any entry,
  with or without the member), drops the others, and adds the new ones: at
  most one row per configured instance, so the store's bound of 256 rows is
  never reached by history; an instance id removed from the configuration and
  back with the member is held again. A start reads it only when an entry
  declares `start_paused`, so a configuration without the member neither reads
  nor writes it. In the default `tag.workbench_patterns`. Today's start replays
  the program facts from the snapshot and every later record whatever the
  tags, so it reads the fact either way; the list decides only the index row
  and the synchronous write. The key is listed because the rule for program
  state is tagged records and a later ledger change is to load by tag;
  check-config notes a configuration with the member whose own list leaves it
  out (`ledger_tag_key_unclassified`, `fact_key` `host.start_pause_applied`).
  A value of another shape (another source, not a
  record list, a row without its string `instance_id` or its `timestamp_ms`
  `applied_at_unix_ms`) fails the start (`invalid_runtime_state_fact`,
  operation `hold_start_instance_pause`), as a malformed `host.scheduling_pause`
  does. A build before it never reads or writes it.
- `provider.adb_gate` (since 0.12.197; [runtime-config.md](runtime-config.md), "What the Runtime
  records of the gate") — runtime scope, `record_list`, no lifetime, source `runtime`: how the adb gate
  stands that the Runtime keeps, the first row, and who it refused last, a row each behind it; no record
  while the adb server is on adb's own port, and an empty list where an earlier start recorded one.

  *The first row.* The words are those of the gate's own answer in `actingwatch status`, each member
  flat. Always there: `answers` (boolean: whether the gate answers), `server_port` (integer) and `stand` (who has adb's own port: `held` the gate, `pending`, or `trouble`
  with `stand_trouble`, a word of `adb_gate_trouble`; `stand_process_id` where one is known). While it
  answers also `mode` (`enforce`, `observe` or `off`), `allowed_programs` (how many are on its list),
  `check_device_registration` (since 0.12.203, boolean: the gate's current rule, not confirmation
  that the Runtime can answer; `off` skips the check even when the rule is `true`),
  `server`, `server_trouble` and `server_process_id` of the real adb server in the same form,
  `server_started` (boolean: whether this gate started that server; it found it there otherwise),
  `began_at_unix_ms`, and since then `refused_programs` and `refused_requests` with
  `last_refused_at_unix_ms`, `counts_incomplete` (boolean: whether the gate judged requests its full table
  of a thousand rows has no row for, so that the two may be more than they say), and `closed_servers` with
  `last_closed_at_unix_ms` (the times absent where there was none). Since 0.12.198 also `left_servers`:
  how many adb servers, or what may be one, of other programs stand on other ports than adb's own that the
  gate did not end, and of one of them, one that is another program's for sure first,
  `left_server_trouble` (why, a word of `adb_gate_trouble`), `left_server_program` (its full path) and
  `left_server_port`, each absent where it is not known. Also since 0.12.198, only where there is one: of
  the program whose adb server the gate ended last on another port than adb's own,
  `closed_elsewhere_program` (the full path of its adb), `closed_elsewhere_servers` (how many of that
  program's it ended there since it began), `closed_elsewhere_port` and `closed_elsewhere_at_unix_ms` (the
  last one's); and `protected_elsewhere`, how many servers of the protected adb run on other ports than the
  configured one, which nothing ends, with `protected_elsewhere_port` and `protected_elsewhere_process_id`
  of one of them.

  *Each further row, 20 at most, only while the gate answers*: a program it refused since it began and
  the reason, the last one refused first; past 20 the one refused longest ago is left out. `program` (its
  full path, where it lay the last time) and `sha256` (`sha256:` and 64 digits), both just as an entry of
  `adb_gate.allow` takes them, each absent where it could not be told; `refusal` (a word of
  `adb_gate_refusal`), for the reason `external_step` with `adb_refusal` (since 0.12.198: what the
  step does not lend it, a word of `adb_refusal`); `request` (what it asked the last time, a word of
  `adb_request`), never the device, its address or the digest used to check ownership;
  `first_refused_at_unix_ms`, `last_refused_at_unix_ms` and `refused_requests` (how often). A file of the
  same name and bytes at another place is the same program, and one refused for two reasons has two rows.
  One that found no room in the gate's full table has none (`counts_incomplete`), and whom `observe` lets
  through is no refused one. Since 0.12.203 `not_listed` means a managed target and no matching
  registration, `target_unknown` no single target and `registry_unavailable` a known target whose
  ownership could not be established. Only `not_listed` can be observed instead of refused.
  **This is where to read who was refused**: a page of the ledger shows it in
  the `forensic` profile alone. The rows are for this machine: a path has the user's folder name in it, so
  they are copied into no report, issue or document.

  Recorded when the first row changes, a program is among the others that was in none of them since the
  gate began or an `adb_gate_server_closed` was recorded; `refused_requests`, `closed_servers`, the
  `closed_elsewhere_` members, the times and the order alone do not count as a change and are as old as
  the record, an hour at most while programs go on being refused or their servers ended. A gate that does
  not answer is recorded once that lasted half a minute. Its family is observed anew by every start
  (`tag.reobserve_prefixes`), so it is never tagged.
- `host.storage` (#285 S12, since 0.12.205; [capacity-admission.md](capacity-admission.md), "How much
  is stored and how long the disk lasts") — runtime scope, `record_list`, no lifetime, source `runtime`:
  how much the Runtime stores and how long the disk lasts, one record a reading, a minute after the start
  and then every `storage.sample_interval_ms`. In the default `tag.workbench_patterns`: each reading goes
  on from the record before it, of an earlier start too, and nothing else remembers anything.

  *The first row* is the reading. Always there: `free_warn_bytes` and `days_left_warn` (integers, the two
  lines it was judged by, 0 off). Where they are known: `free_bytes`; `database_bytes`,
  `database_free_bytes` and `log_bytes`; `materials_bytes`, `materials_files` and
  `materials_counted_at_unix_ms`, with `materials_unread_files` when the size of so many more files could
  not be read; `growth_bytes_per_day` (negative when less is stored) and
  `growth_since_unix_ms`; `days_left`. While a warning holds, since when and when it was last said:
  `free_low_since_unix_ms` and `free_low_said_at_unix_ms`, `days_low_since_unix_ms` and
  `days_low_said_at_unix_ms`; and, when the reading was clear of the line, how many in a row were,
  `free_low_clear_readings` and `days_low_clear_readings`: the third ends the warning. Every time is a
  `timestamp_ms`, every other member an `integer`. The Lab's `status` shows this row as its block
  `storage`, with the time of the reading (`observed_at_unix_ms`) and `archive_bytes` and
  `migration_peak_bytes`, `null` until a build records them.

  *Each further row*, fourteen at most, is an earlier reading the growth is measured from: `at_unix_ms`,
  `database_bytes` and, where the materials lay on the same volume and were counted, `materials_bytes`.
  A reader passes over a member it does not know. No row names a path, an instance or a game.
- `host.ledger_holds` (Workflow #285, since 0.12.206; [ledger-store.md](ledger-store.md), "Ledger holds")
  — runtime scope, `record_list`, no lifetime, source `runtime`: what a person marked to be left where it
  is, one row a hold, 256 at most, written whole by each `LedgerHold` that changes something. In the
  default `tag.workbench_patterns`: a restart keeps it, and nothing else remembers a hold. Every row:
  `name`, `kind` (`run` or `range`), `reason`, `marked_by` (strings) and `marked_at_unix_ms`; of a run
  `run_id`; of a range `from_sequence` and `to_sequence` (integers), `from_unix_ms` and `to_unix_ms`, and
  `instance_id` when it is of one application. Every time is a `timestamp_ms`. A row with a member more or
  less does not read whole: it holds as far as it reads, and every change of the list keeps it as it is.
- `host.agent_wake_build` (since 0.12.205; [agent-wake.md](agent-wake.md), "What went wrong, by kind")
  — runtime scope, a text, no lifetime, source `runtime`: the commit of the build that ran last, as a
  start notes it whose `agent_wake` section has a rule that names `runtime_started`, when it knows its
  build and another or none is noted. Without such a rule nothing writes or reads it. The next such
  start compares its own build with it and wakes the rule when they differ. It is not in the default
  `tag.workbench_patterns`, whose list is every installation's: today's start replays it with the
  program facts, and one that loads only tagged facts would find none and tell no update. A value of
  another shape counts as none.
- `host.realtime_holds` (Realtime S2, 0.12.181, `runtime-client` 33; the
  coordinator's rulings of 12-20; [runtime-interface.md](runtime-interface.md),
  `RealtimeControl`) — runtime scope, `record_list`, no lifetime, source
  `runtime`: the takeovers declared realtime, one row per application
  `{instance_alias, hold_reason, hold_due_unix_ms, mode, game, server,
  package_id, since_unix_ms}` (`mode` always `realtime`, the two times
  `timestamp_ms`): the pause reason and the deadline of the hold the row was
  written under, the game and server of the application's policy identity, the
  package of their entry in the game root's `realtime.json` and when the
  declaration was written. Only the Runtime writes it, under the pauses'
  persist gate, when a `RealtimeControl` declares a takeover realtime (its row
  written) or normal (its row dropped); a client cannot write a runtime fact. A
  row counts only while the application's own pause is the hold it names: the
  same reason and the same deadline. Since 0.12.196 (`hand_over`,
  `runtime-client` 44; since 0.12.197 the takeover's deadline too) a takeover
  handed over with its battle on has its row written again, in the same shape, under the pause that replaced its hold
  (`hold_reason` `takeover.running_out` and that deadline): the row of the
  battle the Runtime looks at. A hold resumed, displaced by a person's
  pause or lifted at its deadline leaves its row counting for nothing; each
  write drops every row that no longer counts, and nothing else cleans it up. A
  start replays it with the program facts and restores the hold with its
  deadline, so after a restart a row counts exactly when its hold came back. In
  the default `tag.workbench_patterns`. A record of another shape (another
  source, not a record list, a row this build does not write) fails the
  request that reads it (`invalid_runtime_state_fact`, operation
  `realtime_control`). A build before it never reads or writes it. Realtime S3
  (since 0.12.182, `runtime-client` 35): a realtime takeover's judgements read
  the row and keep the entry's package loaded in memory for it, a cache only
  (dropped with the row or its hold, and loaded again from the game root when
  wanted, so after a restart); nothing of a judgement is a fact. The package so
  kept holds the instance's template allowance, variants and display rule of
  the moment it was loaded: a change of them reaches a realtime takeover once
  it is declared again or the Runtime restarts. A package loaded again must be
  the one the row names (the coordinator's rulings of 12-20 on S3, item 6): the
  declaration of its server naming another, or the package read declaring
  another id, refuses the judgement (`realtime_declaration_invalid`,
  `package_changed`) until the takeover is declared again. A realtime
  declaration whose request fails with no answer on its receipt writes the row
  the application had before back (none for a first declaration; item 5). The
  application's last press, which a later request's judgement keeps apart by
  the set's `repress_after_ms` (item 2), is kept with the cached package in
  memory alone, never in this fact.

`contracts/actingd-check-config.md` lists the subsystems and parameters
`actingd` reports; the Lab's `facts --program` returns both records as part of
the snapshot and its `config` returns just the two (see "Read
operation").

## Connection preparation phase

Workflow #317 sc3: opens happen inside leases (lazily, inside contained
tasks), so the host connects and self-checks a device outside any client
lease in a controlled preparation phase (`prepare_instance_connection`, host
internal). For one physical instance, under its admission guard:

1. **Preparation lease.** The host grants itself a dedicated lease following
   the resource-close lease precedent: `prepare_resource_close` (a
   resource-close-only lease, so no input can be sent under it; a waiting
   lease queue is `lease_transfer_not_safe`) for the fixed Runtime connection
   of the preparation phase, granted through `grant_prepared_lease_with_links`
   with `CapacityUse::Drain` (`lease.granted`, synthetic links). A refusal (an
   active lease `lease_busy`, the takeover cooldown `lease_cooldown`, a queue)
   skips the instance: one `runtime.failed` record with lifecycle stage
   `runtime_lifecycle_connection_preparation` names the instance and the code,
   and its availability is withdrawn. An instance resume's reconnect and a
   `SelfCheckInstance` take no dedicated lease (Workflow #369 S5): each first
   waits, without the admission guard, for its operator claim
   (`ResumeReconnect`, `SelfCheck`; drain capacity, no bound-endpoint or
   performance-control check) in the instance's one queue for at most
   `CONNECTION_PREPARATION_CLAIM_WAIT_MS` (3 s), under the request's own links.
   Not granted in time, the request is refused `lease_queue_expired` and no
   phase runs; granted, the phase runs on the claim's key, under the admission
   guard for its device steps only.
2. **Opens.** The preparation phase closes a retained session before it
   connects, so the self-check covers every required entry (Workflow #191 h3:
   a read-only observe keeping its capture session open without a lease is the
   existing sc2 design, and the preparation phase reconciles it; the close is
   step 3's fenced close with its `ResourceQuiescence` record, and a failed one
   skips the opens and ends the phase as in step 3).
   `ExecutionKernel::open_instance_backends` opens the input and
   capture backends through the provider opens the lazy paths use (a Nemu pair
   once) and takes the first frame of a capture it opened, which is dropped
   inside the open (no frame artifact is written). The opens are recorded like
   every open: `runtime.lifecycle_observed` `backend_open_observed`, the four
   `backend.selfcheck.<entry>.*` facts, one `device.self_check` per entry and
   the availability they decide. A failed open is recorded the same way with
   its failure report.
3. **Keep and release.** When the self-check passed its opens, the session
   stays open for the instance's next leases (Workflow #191 H: the session
   belongs to the instance and only an external command disconnects it) and the
   preparation lease, or a resume's or self-check's claim key, is released
   (`lease.released`). After a failed open, or for
   an instance outside the multi-Nemu gate (`read-session-resource-close.md`,
   "Device session lifetime"), the session is first closed through the fenced
   close path and the lease is released once the close is confirmed. The
   self-check facts stay. A failed close is recorded by the close path and
   withdraws availability; an unconfirmed one is fatal, as on every close path.

Nothing is sent to the device and nothing is retried but the daemon start's
cooldown retry (below). The phase answers the
self-check projected from its own opens in the shape of an instance resume's
(`scheduling-pause.md`, "Resume"), with the code of the failing step as
`failure_code`. Only a fatal failure (a ledger append, an unconfirmed close)
is returned as an error; every other failure leaves the instance unavailable.

**Triggers.**

- **Daemon start** — after the registry, the fact seeds, the configuration
  manifest, the settlement facts and the agent session expiry, before any
  thread is spawned and so before `actingd ready`: every registered device
  self-checked instance, in registry order, is first withdrawn
  (`backend_selfcheck:unchecked`) and then prepared. A failed preparation does
  not stop the start; a fatal one does. Workflow #191 h2: an instance whose
  preparation lease the takeover cooldown refused (`lease_cooldown`, after an
  unclean restart) is prepared once more after the first pass, once its
  cooldown deadline has passed and still before `actingd ready` (the whole wait
  is bounded by `takeover_cooldown_ms`); a second refusal is recorded like the
  first and leaves it unavailable.
- **Emulator control** — after a successful `start` / `restart` of a device
  self-checked instance (its `command.validated`, `runtime.instance_bound` and
  `device.connected` recorded, before its startup package is scheduled); the
  invalidation of the control already withdrew availability. A failed
  preparation does not fail the completed control action. The stuck-recovery
  emulator-restart rung drives the same path.
- **Instance resume** — `ResumeScheduling { Instance }` reconnects through the
  preparation phase on its reconnect claim's key, granted before the gate is
  lifted (`scheduling-pause.md`, "Resume"). RESUME-DEFER (since 0.12.164): on a
  member of a device group of several whose claim another member's lease kept
  past its wait, the gate is lifted first and the phase runs later on a claim
  of the Runtime's own, once the device is free and before the member's
  startup package and dispatch (`scheduling-pause.md`, "A member whose device
  another member holds"). That claim is memory only: a restart before it ran
  drops it, and the daemon start prepares the member as it prepares every
  member.
- **`SelfCheckInstance { instance_alias }`** — the operator's manual reconnect
  and self-check of one physical instance (the Lab's `emu selfcheck <alias>`, the
  Lab's `emu selfcheck`; until Workflow #434 LAB-6S1b origin gate User+Ui or
  Cli+Cli, `invalid_emulator_control_origin` otherwise, since then none),
  on its own `SelfCheck` claim's key (a claim not granted within 3 s refuses it
  `lease_queue_expired`), answered with `RuntimeResult::InstanceSelfChecked {
  instance_alias, selfcheck }`.

Fixture instances and providers without a device endpoint are not prepared by
the automatic triggers.

**Emulator status first (#411 A48).** A self-check (`SelfCheckInstance` and an
instance resume's reconnect, the phase on an operator claim; #411 A50: the
Runtime's own recovery preparation; EMU-BIND, since 0.12.28: the emulator
watch's recognition on its autostart claim, `emulator-control.md`, "Emulator
watch"; for an instance already bound to the reported port and `on` that holds
no `backend.selfcheck.*` fact, EMU-BIND fix 1, the read takes the "running and
already recognized" branch below, so the opens go on without the ADB baseline
wait and `device.connected` keeps its earlier value) of a
discovery-bound instance reads the emulator's status once (`MuMuManager info`,
bounded; a status read that never starts or stops anything) after step 2's
close of a retained session and before its opens:

- stopped (no emulator process): the check ends `instance_not_running` (stage
  `read_instance_state`); nothing opens and nothing is started;
- (since 0.12.205) a status of its own emulator that contradicts itself
  (`emulator-control.md`, "A status that contradicts itself") is first settled
  by one ADB probe at the reported port: answered, the emulator is running as
  in the next item; silent, its device cannot be recognized;
- running while the Runtime holds the instance stopped or unrecognized (its
  binding pending, its emulator reading not `on`, or bound to another port
  than the one reported): the recognition that follows a Runtime `start`
  once its emulator runs, without the start: the reported port is bound
  (`runtime.instance_bound` when the binding changed, the reading `on`), the
  ADB baseline is awaited as after a start (`emulator-control.md`, "ADB
  baseline"; an adb child a probe left unconfirmed fences the instance), and
  `device.connected` is recorded true; the opens then go on as before and the
  check passes when they do;
- running, but its device cannot be recognized (Android not started or no ADB
  port reported, stage `read_instance_state`; adbd silent through the ADB wait,
  stage `probe_adb_baseline`, the last probe's failure or the fence as the
  cause): the check ends `emulator_device_unrecognized` (error,
  `environment_fault`) with the status read as typed values
  (`process_started`, `android_started`, `adb_port_present`, `adb_port`) and
  `elapsed_ms`;
- running and already recognized: the reading is renewed and the opens go on;
- the read failed: `emulator_state_read_failed` (warning, the read's text as
  its cause) is recorded and the check goes on from the Runtime's own state: a
  bound instance opens as before, a pending one ends `instance_not_running`
  (stage `require_bound_adb_endpoint`), as every device-facing request on a
  pending binding does.

A check that ends there writes one connection-preparation `runtime.failed`
record with its code, values and step, then `instance_preparation_finished`,
and answers that code as the self-check's `failure_code`, never
`input_backend_open_failed`. #486 ASLEEP-4 (since 0.12.82): a check that finds
no emulator process on an instance whose idle action holds its emulator stopped
writes neither record and answers `instance_not_running` as before
([emulator-control.md](emulator-control.md), "An instance asleep by its idle
action"). An instance without a discovery binding, and
every other preparation (daemon start, emulator control, ladder, handset
restore), reads no status. Before A48 a self-check of an emulator started
outside the Runtime opened nothing and reported `input_backend_open_failed`
with an unobserved provider and no attempt.

## Typed codes

Contract: `runtime_fact_ledger_position_invalid`,
`runtime_fact_snapshot_part_invalid`, `runtime_fact_snapshot_too_large`,
`runtime_fact_snapshot_payload_too_large`, `invalid_runtime_fact_snapshot`,
`invalid_runtime_fact_recorded_action`, `invalid_runtime_fact_invalidated_action`,
`invalid_runtime_fact_snapshot_action`, `invalid_fact_snapshot_set_skipped`; manifest:
`config_manifest_subsystems_too_many`, `config_manifest_parameters_too_many`,
`invalid_config_subsystem_name`, `invalid_config_parameter_key`. Host: `runtime_fact_stale`,
`runtime_fact_capacity_exceeded`, `runtime_fact_missing`,
`runtime_fact_instance_unknown`, `task_id_too_long_for_facts` (request class;
a refusal while recording settlement facts after a settlement is raised as
fatal with the same code; at the start's derivation it is the refused pair's
`failure_code` in `policy_settlement_facts_skipped`, warning, ISO-START-1);
`runtime_fact_store_desync`, `runtime_fact_replay_failed`,
`invalid_runtime_config_manifest`, `policy_settlement_instance_unknown`,
`policy_settlement_missing`, `policy_settlement_fact_overflow`,
`backend_selfcheck_instance_missing`, `backend_selfcheck_fact_overflow` (fatal);
`runtime_fact_snapshot_too_large_for_frame` (request class, the IPC read). Offline read:
`runtime_facts_source_incomplete`, `runtime_facts_position_missing`,
`runtime_facts_read_budget_exceeded`; `actingledger facts`:
`runtime_facts_not_available`.

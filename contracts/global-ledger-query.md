# GlobalLedger query conditions

The private persistence boundary and staged database behavior are specified in
[GlobalLedger storage contract](ledger-store.md).

`EventQuery` is the shared, storage-independent query declaration. #422 LN-5: the
Runtime's live queries (`query`, `query_page`, `project`, `project_page`, a
subscription's replay) read the SQLite store a page of
`ledger_observer.history_page_rows` rows at a time: the statement selects through
the sequence key, the view indexes (type, module, source, time, severity) and the
link indexes, and every selected row is authenticated on its own and checked
against the whole query again, conditions without a column (`diagnostic_code`,
`fact_key`, the Lab view's relation) included. The Lab relation of a live query is
read from the view and link indexes at the query's position. Read-only snapshots,
the offline readers and the test-only segment store keep `EventIndexes`, rebuilt
from the persisted events, including their `origin.module` and optional payload
diagnostic code; both apply the same predicates. Events without a diagnostic code
do not match a code filter.

All selected conditions are conjoined. `from_sequence` and `to_sequence` are
inclusive; `minimum_severity` and `maximum_severity` are inclusive bounds.
`from_timestamp_unix_ms` is inclusive and `to_timestamp_unix_ms` is exclusive.
`timestamp_unix_ms` is the producer's capture or occurrence time, not the append
time, so it is not monotonic in `sequence` (a run's diagnostic
`artifact.created`/`verified` carry its start time and are appended at its end);
order by `sequence`, let time bounds filter records but never end a scan, and take
the latest time as the maximum timestamp, not the last record's. (#411 A24)
An equal pair of time bounds selects no events. Inverted time or severity bounds
are rejected by the typed request. Source, module,
diagnostic code, event type and typed association IDs use exact equality.
`origin_module` and `diagnostic_code` use the existing schema-owned enums.
The Runtime's own fact events (`runtime.fact_recorded`, `runtime.fact_invalidated`,
`runtime.fact_snapshot`; see [runtime-fact-store.md](runtime-fact-store.md)) are
selected with `origin_module` `runtime-facts`.
Omitted new fields retain unfiltered behavior and are omitted from the wire
encoding, preserving query cursor identity for requests without new conditions.
Changing a selected condition changes the query-bound pagination cursor.

`actinglab lab watch` exposes the query through these value flags:

- `--from-sequence`, `--to-sequence`, `--event-type`, `--minimum-severity`, `--source`;
- `--origin-module`, `--diagnostic-code`;
- `--instance-id`, `--request-id`, `--correlation-id`, `--causation-id`,
  `--task-id`, `--run-id`, `--lease-id`, `--frame-id`, `--action-id`, `--recognition-id`.

`--req` is an alias for the correlation condition; use it or `--correlation-id`
once. `--request-id` is the distinct request link. Missing values, duplicate
conditions, unknown options, invalid IDs and unknown enum values fail before
connecting to Runtime. Help and capabilities publish these options. The
response's `filter` contains the actual typed query.

One watch call still returns one bounded batch. `--after` is exclusive and
intersects the query's inclusive range. Existing `--wait-ms`, `--max-events`,
idle response and next-cursor semantics remain the subscription owner's contract.

```text
actinglab lab watch --origin-module capture --diagnostic-code capture_failed --after 0 --max-events 64
actinglab lab watch --req <correlation-id> --after <sequence> --wait-ms 1000
actingledger --state-root <root> events --origin-module capture --diagnostic-code capture_failed --severity error --after 0 --through <sequence> --limit 64
actingledger --state-root <root> events --exclude-event-type perf.summary --exclude-event-type monitor.probe_completed --after 0 --limit 64
```

Offline `actingledger events` converts its existing module, diagnostic and
correlation filters into the same typed query and uses read-only indexed pages.
On an SQLite root it reads only its range (Workflow #411 A4,
`GlobalLedger::open_range` in [ledger-store](ledger-store.md)): the rows after
`--after` through `--through`, or without `--through` through the head
authenticated when the read starts, until one more than `--limit` match, plus
the head row and the eviction rows of the page's artifacts, each checked on its
own rather than against a whole-ledger retention replay. Its report is the one
the whole opening gives on a valid ledger. `export --performance` reads its
range the same way; a segment root is read whole.
Its existing `--severity` remains exact equality by setting both shared severity
bounds to that value. A page's
continuation indicates another matching event within the frozen through bound;
higher-severity candidates do not count as exact matches. Existing offline
commands that do not support event filters continue to reject them.

Queries read the original GlobalLedger facts. The offline leaf neither opens a
writer nor records matching facts, and creates no secondary signature store.

[Diagnostic signatures](diagnostic-signatures.md) provide explicit Runtime
registration, matching and retirement plus B's read-only historical replay.

`device-test ledger`, a second read-only consumer of the same
`ledger-forensics` events request and result, was retired with the device-test
tool in Runtime v0.11.6.

## Shared view and snapshot types

`LedgerView::definition()` is the closed classification source for event stream,
observation, changes, errors, health and Lab. Snapshot page projection populates
`ProjectedEvent.views` with overlapping memberships. An omitted membership list
means that the projection has no snapshot membership context. The storage owner
derives SQL predicates from these
typed definitions; adding these interfaces does not install SQL views.

The errors view selects Warning, Error and Fatal without changing the original
severity. Observation and changes use the explicit families and event types in
the definition. Health selects the performance and monitor families and, from ledger
revision 3, the ledger's gap, probe and dump-import records (table below). Missing
unload or clock-jump facts are not inferred from other lifecycle observations.

Lab includes direct Lab sources and LabRequest events. Related Runtime events
must share an existing Lab request/correlation anchor visible within the same
snapshot. Run expansion additionally requires an event that explicitly links
that run to the anchored request/correlation, also within that snapshot.

`RuntimeEventQueryPageRequest::at_snapshot` selects an existing position on the
first page. A continuation must match the query, profile and snapshot; the
fingerprint includes view, time and both severity bounds. Changing conditions
starts a new first page at the chosen snapshot. Changing a Runtime connection or
offline root starts a new query. A cursor carries no cross-source content identity.

`EventQuery.instance_ids` is a set condition on the event's `instance_id` link:
OR within the set, AND with every other condition. An empty set is no constraint
and leaves the serialized query, and therefore an existing cursor fingerprint,
unchanged; a non-empty set enters the fingerprint. Giving both `instance_id` and
a non-empty `instance_ids` is rejected with `invalid_event_query_instance_filter`.
The in-memory selector takes the union of the instance index positions and the
SQLite selector pushes down `l.instance_id IN (...)` with one binding per id;
both paths apply the same membership test. An ADB port is the identity of an
emulator instance, so every `instance_id` ever bound to the same port through
`runtime.instance_bound` is one instance and is queried together as this set:
`ledger-forensics::instance_bindings` derives, at a snapshot, the latest binding
per instance id and the port map (port to every instance id ever bound as
HOST:PORT, in first-binding order); serial-configured instances and instances
without a port stay out of the port map and are listed separately. A device
fingerprint is the identity of a handset (Workflow #398 RD-1b,
[device-binding.md](device-binding.md)): `instance_bindings` also derives the
device map, fingerprint to every instance id ever bound to it, in first-binding
order, beside the port map, and each latest binding names its fingerprint.

`EventQuery.exclude_event_types` excludes every event whose type is in the set,
AND with every other condition (an empty set is no constraint and leaves the
serialized query unchanged; the in-memory predicate and the SQLite
`e.event_type NOT IN (...)` apply the same test), and more than 32 entries, a
duplicate or the selected `event_type` is rejected with
`invalid_event_query_event_type_filter`.

`EventQuery.event_types` (Workflow #389 MCP-2) selects every event whose type is
in the set: OR within the set, AND with every other condition (an empty set is
no constraint and leaves the serialized query unchanged; the in-memory predicate
and the SQLite `e.event_type IN (...)` apply the same test). It is the
alternative of `event_type`: giving both, more than 32 entries, a duplicate or a
type that `exclude_event_types` also lists is rejected with
`invalid_event_query_event_type_filter`.

`EventQuery.fact_key` (Workflow #389 MCP-2) keeps only the records that name that
fact key: `fact.published` (its record or one of its related records),
`fact.invalidated`, `runtime.fact_recorded` and `runtime.fact_invalidated`; no
other record names a fact key, so none matches. It is AND with every other
condition, and absent it leaves the serialized query unchanged. The key must
follow the rule of an instance fact key or of a runtime fact key; any other is
rejected with `invalid_event_query_fact_key_filter`. Both selectors read the key
from the typed payload, the SQLite one as it reads the diagnostic code.

`EventQuery.policy_task_prefix` (Workflow #512, `runtime-client` 20) keeps only
the records of the scheduled runs whose policy task id starts with it, byte for
byte: a record whose `run_id` link names a run whose first
`policy.dispatch_intent` at or before the page's snapshot has a `task_id` that
starts with the prefix, the same id the run list's `task_prefix` compares. A
record of no run, or of a run without a dispatch intent (a manual run), never
matches. It is AND with every other condition; pages, cursors, sequence and time
bounds are as before, and a page stays in ledger order. It takes 1 to 256 bytes
and needs an instance condition (`instance_id` or a non-empty `instance_ids`);
anything else is rejected with `invalid_event_query_policy_task_prefix_filter`.
A view page evaluates it in the one selection the Runtime's pages, its reader
pool's and an offline snapshot's (`ledger-forensics` `query_view_page`) share:
the statement keeps the rows of a run (`+l.run_id IS NOT NULL`, the instance
condition's index driving it), and each run a page meets is looked up once, its
first dispatch intent by the run's link index; a lookup the read budget stops
ends the page before its row, as a cut Lab relation read does. The in-memory
indexes judge it the same way. A subscription does not take it
(`invalid_runtime_subscription_request`).

`RuntimeEventQueryPage.read_scope` separates source completeness from `has_more`.
It gives the formal Runtime/offline source, material read state, actual
`scanned_through_position` and event-count, response-byte or incomplete-source
limits. A lookahead may make the read-through position greater than the last
returned row. The next cursor remains at the last returned row so byte trimming
cannot skip facts. An empty match can exhaust the requested snapshot even when
the source itself is incomplete. The existing 256-row and 768-KiB response limits
remain in force, and a single oversized result is rejected.

#411 A51: a Runtime read on the writer has a work budget
(`ledger_observer.read_budget_ms`). A page whose read the budget stopped answers
the rows it decided with the limit `read_budget`, `read_complete` false,
`has_more` true and the `scanned_through_position` its read reached, below the
snapshot; it may hold no row. Its cursor goes on after that position (after the
last row when the event-count or byte limit cut the page too), at the same
snapshot, so the next page continues where the read stopped and every row before
it was decided. A Runtime page of any view selects its rows in memory from the
writer's indexes; the Lab view's link groups are facts the writer keeps per run,
request and correlation, so its cost follows the candidates, not candidates times
anchors. The stored SQL views (their DDL unchanged) serve the offline readers.

The Host delegates an event page to one `GlobalLedger::project_view_page` call,
so the writer's read branch freezes the position and derives the page together.
Subscriptions retain their receive limits and resume cursor. A Lab-filtered
subscription resolves the candidate against the ledger at that event's sequence;
run recovery groups are available through the fixed-snapshot page operation.

`run_recovery` contains derived groups, not changes to persisted events. Each
group includes the run, state, gaps and failure/success event IDs and positions.
Context comes from the complete related run through the snapshot, independently
of the selected page, module, time or severity filters. Context is bounded by the
existing 1024-event query ceiling per run; a larger run yields Unknown with an
explicit context limit. Missing relations, conflicting outcomes and incomplete
sources also yield Unknown. A failure of the grouping is a record of the run's
context of one of the failure kinds it pairs with a later success (an
`input.failed`, a `recognition.failed`, a failed entry recovery), or any other
record of severity `warning` or above; a run whose context holds no failure, read
completely and within the bound, has no group. #429 RG-STOP (since 0.12.58,
[v012-register.md](v012-register.md) §1.337): a record whose outcome code is of
the ladder class `planned_stop` (a stop on request, a pause and the other stops
the recovery ladder does not answer; twenty codes today, `contained_task_cancelled`
and `contained_task_paused` among them, and since 0.12.62 (Workflow #469 D4a)
`device_locked` and `contained_task_application_update_required`) is no failure of the
grouping unless it is of one of those failure kinds, whatever its severity: it is
not listed and causes no gap, so a run that was only stopped or paused has no
group. The rule reads the class the outcome catalog gives the record's code and
names no code. The records' own severity, the page's rows, their views, the
cursor and the read scope do not change.

#422 QR-2 (since 0.12.23): a page request may ask for no run recovery
(`RuntimeEventQueryPageRequest::without_run_recovery`, the optional request
member `without_run_recovery: true`). Such a page derives no group and reads no
run's context for one; its selection, rows, views, cursor and read scope are
those of the same page with its groups (only the response-byte limit, which then
counts no group, may let it hold more rows). Absent, the member is `false`: the
request serializes and the page answers as before. No outcome code is added. The
run listing and the run status reads of `runtime-client` (`latest_runs`,
`list_contained_runs`, `contained_run_status` and the overview's
run block built on them), which never read the groups, ask for every page so.
So does every page of the Lab's `diagnose` (MCP `ac_diagnose`; #422 QR-2b): its
run listing (`list_window_runs`), its runs' status, dispatch intent and relayed
terminal pages, its errors page and its failure-record pages. The errors page's
cursor binds the query and profile, not this member, so `events` / `ac_events`
continue it with pages of their own.
A Runtime before 0.12.23 (v0.12.21, v0.12.22) cannot decode a request that names
the member (the page request denies unknown members there too): it drops the
connection (`runtime_request_decode_failed`), the client's receipt read fails
and the client latches the connection, so every later read of that call (the
overview, `ac_get_run`, `ac_runs`, diagnose) fails as well. A newer client meets
an older Runtime in the seconds of a deploy switch (the MCP front end changes
its child about 10 s after `actingctl.exe` changes) or after a rollback while an
MCP front end still runs the newer client. There is no compatibility code (test
phase, Alice 10-11).

Workflow #392 (since 0.12.137, `runtime-client` 22; the coordinator's rulings of
12-05): a page request may ask for its effect intents' sampling evidence
(`RuntimeEventQueryPageRequest::with_sampling`, the optional request member
`with_sampling: true`). On such a page each effect intent's public payload carries
the input sampling evidence its record keeps, as recorded, in the member
`sampling` (`PublicPayload::sampling`); an effect intent recorded without one and
every other record carry none. Every row that carries a public payload takes it:
every row of `ui` and `normal`, and (the coordinator's rulings of 12-05, item 20)
the rows of `lab` and `verbose` that carry one, a runtime lifecycle or a provider
startup record's, which are no effect intents, so their public payload is
recomputed and comes out unchanged; every other row of `lab` and `verbose`, and
every row of `forensic`, carries the whole payload, the evidence in it, and stays
as it is; `cli` and `concise` rows carry no payload. The selection, rows, views,
cursor and read scope are those of the
same page without it (only the response-byte limit, which counts the evidence,
may let it hold fewer rows). Absent, the member is `false`: the request
serializes and the page answers byte for byte as before. The offline view page
(`ledger-forensics`' `query_view_page`) takes it alike; a subscription does not
(its page request is the Runtime's own). A Runtime of 21 or lower cannot decode a
request that names it, so a client sends it only to a Runtime whose manifest
declares `runtime-client` 22 or later.

LIFECYCLE-PHASE (`runtime-client` 26; the coordinator's rulings of 12-15): a page
request may ask for its lifecycle records' phases
(`RuntimeEventQueryPageRequest::with_lifecycle_phase`, the optional request
member `with_lifecycle_phase: true`). On such a page the public payload of each
runtime lifecycle record (event type `runtime.lifecycle_observed`, action
`runtime.action`) carries the member `lifecycle_phase`
(`PublicPayload::lifecycle_phase`, `PublicLifecyclePhase`), `{kind, decision?,
drill?}`: `kind` is the record's phase word (its `phase.kind`); `decision` is a
shutdown request's decision, present on `shutdown_request` alone; `drill` is
`true` on a drill's own ladder record and absent on every other. The member names
no process id, owner epoch, time, request, event, instance, configuration name or
count. A refused shutdown request's code (`runtime_shutdown_denied`,
`runtime_shutdown_settling`) is in its receipt, not in its record, so the page
carries its `decision` alone. The other records of the same event type,
`device.self_check`, `device.backend_switched` and (since 0.12.194, action
`runtime.live_view`) `live_view_ended`, which are no phase, and every
record of another type carry no such member. Every row that carries a public
payload takes it: the lifecycle rows of `ui` and `normal`, and those of `lab` and
`verbose`, which carry a public payload there; `forensic` rows carry the whole
payload and stay as they are; `cli` and `concise` rows carry no payload. A page
that asks for this member and `with_sampling` gets both.

`kind` and `decision` are open words (`LifecycleWord`): 1 to 64 bytes of
lowercase ASCII letters, digits and `_`, starting with a letter, checked when
they are read. The words grow as the Runtime records new phases or decisions,
without a new interface revision; a reader that meets a word it does not know
explains it generically. The words today: `kind` is one of
`backend_open_observed`, `prior_epoch_owner_imported`,
`prior_epoch_scope_closed`, `prior_epoch_owner_released_by_exit`,
`vendor_stdio_close`, `adb_target_recovery`, `device_diagnostic_detail` (older
ledgers only), `device_diagnostic_summary`, `policy_forward_entered`,
`policy_forward_returned`, `strategic_report_entered`,
`strategic_report_returned`, `shutdown_requested`, `shutdown_request`,
`resource_quiescence`, `startup_package_scheduled`, `recovery_ladder_started`,
`recovery_rung_finished`, `instance_preparation_finished`,
`recovery_environment_ready`, `recovery_instance_stopped`,
`recovery_ladder_finished`, `recovery_ladder_suppressed`,
`fact_snapshot_set_skipped`, `resource_fence_lifted`, `standard_pack_read`,
`device_link_observed`, `device_state_observed`, `tagged_state_loaded` and
`tagged_state_enabled`; `decision` is one of `accepted`, `busy`,
`owner_mismatch` and `already_stopping`. A phase's own outcome stays where it
was, in the payload's `outcome`. The object `lifecycle_phase` refuses an unknown
member: a member added to it later comes with a request member of its own or a
raised `min`.

The selection, rows, views, cursor and read scope are those of the same page
without it (only the response-byte limit, which counts the member, may let it
hold fewer rows). Absent, the member is `false`: the request serializes and the
page answers byte for byte as before. The offline view page (`ledger-forensics`'
`query_view_page`) takes it alike; a subscription does not (its page request is
the Runtime's own). A Runtime of 25 or lower cannot decode a request that names
it: it ends the connection without a receipt, so a client sends it only to a
Runtime whose manifest declares `runtime-client` 26 or later.

#422 P32 B-1 (defined in 0.12.27; served from the release that carries P32 B-3):
a contained run's status is folded from its facts by one contract function,
`actingcommand_contract::run_summary::RunFold` (with `RunListingFacts` for a
listing's facts and `RunLeaseTerminals` for a lease's release or expiry). The
fold reads one fact with its sequence at a time and is commutative: least or
greatest sequence, sets keyed by sequence, and the two lowest sequences of the
facts a run records once, so the same facts in any order, each any number of
times, give one fold. Two terminals, admissions or origins, a semantic fact
without its run's identity or with another run's, and links that disagree stay
anomalies (`run_status_*`), never resolved. Of several anomalies of the facts
themselves, the one at the lowest sequence is reported, which is the one a read
in sequence order refuses first; links that disagree (the lease's among them)
are reported only after those, once every fact is folded and none of those is
found, whatever their sequence, as the read always did.
`runtime-client`'s run status read and its run listing fold with it from
0.12.27 and answer as before; the ledger's `QueryRuns` reader (Workflow #468
S4a, below) folds the same facts with it, so a `QueryRuns` row and a run status
read can never disagree. `QueryRuns` (`QueryRunsRequest`, `QueryRunsPage`, see
[runtime-interface.md](runtime-interface.md), "New request kinds") lists a
window's runs: rows newest first by their first listing fact in the window, at
one snapshot, under a coverage `{state, from_sequence?}`. Workflow #468 S4b
(since 0.12.179, `runtime-client` 32): the Runtime's request `QueryRuns` carries
it and answers the ledger's page as it is, its coverage included.

**QueryRuns by the run index** (Workflow #468 S4a, since 0.12.178; no interface
revision moves, no configuration key). `GlobalLedger::query_runs` reads one page
on the Runtime writer's reader pool, in one read transaction at the point the
writer published (a later page at its cursor's snapshot; past the head is
`invalid_query_runs` naming `cursor`); without a running pool it answers
`writer_unavailable`, not fatal. The run index (`ledger_run_facts`,
[ledger-observer.md](ledger-observer.md) §11.9) chooses the runs; every row comes
from the run's own records folded by `RunFold` with its Runtime restart and lease
reads, never from the index's rows. The coverage is read in the same
transaction: no table, an extent that is missing, untrusted or ends before the
snapshot is `unavailable` (no row); an extent that starts at or before the
window's first record (the first record at or after `since_unix_ms`) is
`complete`; otherwise `partial`, and the page lists only the runs whose first
listing fact in the window is at or after `from_sequence`, its reader listing the
earlier ones from the ledger. The runs are found from the index's rows of the
window, each run once: the admissions' and terminals' rows; then, on each
instance (the one asked for, else every instance the link rows name, so that a
page on every instance lists each instance's runs as a page on it alone does,
also on an instance no row of the index names yet), its entry facts from its
newest admitted run's admission on, as `latest_runs` reads them (a run in its
entry phase, and one whose admission is after the window), read by the
instance's link index, so that an instance costs its own records from there on
and one without any one seek; then each run a dispatch intent's row names (on
the instance, on none, or on any when no instance is asked for) and nothing
found yet, by its first entry fact in the window, read by its run link (a
scheduled run stopped in its entry phase before a later run of its instance).
An intent's row and its instance only add runs, never drop one. This rests on
runs on one instance not overlapping while they run, a run by hand's too:
runtime-host's `run_contained_task` (the command line's, the console's and the
Lab's `run start`) takes its instance's one lease, waiting for its turn in the
instance's queue (`await_operator_claim`, a `DirectTaskRun` claim that never
preempts), before it records any fact of the run, and a policy dispatch takes it
only on a free instance; a terminal may be written later (the
lease sweep's, after a later run started), so a run first found by its terminal
does not move its instance's newest admitted run, and on a later page it is taken
as ordered before the cursor only by an entry fact before the cursor, read by its
run link. The order sequence and the cursor are as before. A scheduled run's
policy task id is its one dispatch intent's at or before the snapshot; two
intents, or one whose task link is another task's, refuse the page with
`ledger_run_inconsistent` (`anomaly=dispatch_intent_count_invalid` or
`anomaly=dispatch_intent_task_mismatch`), as runtime-client's run list refuses
it; a scheduled run with no intent and a run by hand have none. `task_prefix`
keeps only runs with such an id; `package_prefix` keeps the runs whose main
package starts with it. A run whose records are no one run's status refuses the
page with `ledger_run_inconsistent` (`anomaly=` and the record the run was found
at, `sequence=`, in its detail). Once the read budget is spent (after the page's
first examined run) the page ends with `next`: fewer rows, never an error.
Workflow #468 S4b: the Runtime reads its pages with `GlobalLedger::query_runs_within`,
which first counts, in the same transaction, the rows of the index the page
would read to choose its runs (from the window's first record, or the extent's
start when later, through the snapshot; on the asked instance with the intents'
rows of no instance, or on every instance) and refuses the page whole past the
bound it is given, `query_runs_window_too_wide` (`rows=`, `limit=` in its
detail), before any row is read into memory; the Runtime gives
`MAX_QUERY_RUNS_WINDOW_INDEX_ROWS` (245 760). A page the index cannot answer
counts none.
Workflow #285 R9a (since 0.12.206; `runtime-client` 58): with `with_reclaimed` a
row also has `reclaimed`, what was taken out of the ledger of its run's records
([runtime-interface.md](runtime-interface.md), "What was reclaimed of some runs"),
and no such member when nothing was; a request without it is answered as before.
Workflow #468 S4c (the coordinator's ruling of 12-20; no interface revision
moves): a page with `task_prefix` or `package_prefix` on an index whose extent
starts at 1 chooses how it finds its runs by what it reads. In the same
transaction it counts the rows of the index of the prefix's kind (`dispatch`
for `task_prefix`, `admitted` for `package_prefix`) whose key starts with it,
byte for byte, from 1 through the snapshot (the key index walked from the
prefix on, up to the first key that does not start with it), and the window's
rows as above, each count up to the bound plus one (whole without a bound).
When the fewer key rows are fewer than the window's rows, it reads those keys'
rows for their runs (with both prefixes, the fewer one's; the other still drops
a run by its own rows) and meets each run as the window's rows would: by its
first admission's or terminal's row among the window's rows; else (on an asked
instance, not when its admission or terminal is on another one) by its first
entry fact in the window, which meets it when its dispatch intent's row is
among the window's, or when no run of its instance is met by its admission
after that fact (its instance's rows read from there up to the first such
admission, as many as the window holds beyond the key rows; past that the page
finds its runs from the window's rows). So it reads the runs whose keys start
with the prefix, a run dispatched or admitted before the window among them, not
the window's other runs. Otherwise, and on an extent that does not start at 1
(a run's key row may lie below it), the page reads as above. On a ledger whose
runs' records are each one run's status and whose runs on one instance do not
overlap, both ways list the same rows in the same order under the same
coverage; `next` and the number of pages may differ (a last page without rows),
as where a read budget cuts a page. A page the window's way refuses for another
run's records (an entry fact without its run's identity, after its instance's
newest admitted run) is answered the key way, which refuses, with the same
codes, only for the records it reads. With the bound such a page is refused,
`query_runs_window_too_wide`, only when both counts are past it (`rows=`,
`key_rows=`, `limit=` in its detail, the counts cut at the bound plus one, and
the instance rows read added to `key_rows` when they end the key way on a
window past the bound); without a prefix, and on an extent that does not start
at 1, the count and the refusal are as above.
`QueryEvents` reads as before. Where it differs from runtime-client's run list,
each a ledger it allows and rarely holds: a run by hand stopped in its entry
phase, without a terminal, before an admitted run of its instance is not listed
(no row of the index names it); nor is a scheduled run stopped so whose dispatch
intent was recorded before the window's first record while its first fact is in
the window (the intent's row is not among the window's); a run's dispatch
intents refuse the page only where its policy task id is read (a scheduled run
in the window that the filters keep, and that its own rows of the index leave a
match for `task_prefix`), where the run list asked for a task prefix reads every
listed run's intents first. `complete` means every run of the window is listed
but these.
**The Lab's readers** (Workflow #468 S5, since 0.12.181; the coordinator's ruling
of 12-20; no interface revision moves): the Lab's `runs`, the run sections of
`diagnose` and each instance's run listing of `report export` ask a question's
first `QueryRuns` page and read the question one way. Under `complete` its rows
answer it and its later pages are asked at its snapshot (`runs`' cursor `r2`);
under `partial` or `unavailable`, from a Runtime that does not know the request
(`runtime_operation_unsupported`), or (the coordinator's ruling of 12-20 on the
review) denied by a Runtime that still answers with one of the two codes of an
index that cannot answer where the run-by-run read can, `ledger_index_mismatch`
(a row of the index does not match the record it names; the scrub has the fill
reset the index) or `writer_unavailable` (no reader pool serves, while event
pages are read on the writer), the whole question is read run by run as before
(cursor `r1`) with the warning `run_index_not_covering` (`ledger_sequence`, the
coverage's `from_sequence` when partial; the client's failure or the denial as
its `caused_by`). A later page no longer `complete`, or denied so, is refused,
`run_index_coverage_changed` (the denial its `caused_by`), never answered short
nor read on the other way: also within a page of `runs`, its first among them,
when it asks the index on to fill `limit`. Any other refusal,
`query_runs_window_too_wide` among them, and a fatal failure (the Runtime
stopped) are the reader's answer as the Runtime gave them; an `r2` cursor past
the head of a ledger restored to an earlier point is `invalid_query_runs`
(`cursor`). `runs --package` is the request's `package_prefix`; read run by run,
the Lab keeps the rows whose main package starts with it and (the same ruling)
reads on, each page of the run list `limit` runs at the first one's snapshot,
until it keeps `limit` rows, the window is read through or the deadline, checked
between those pages, ends the page `incomplete` with its cursor where the run
list was read to; a page past `limit` is cut at its `limit`-th row, the cursor
just after it. So either way a page holds fewer than `limit` rows only at the
window's end or `incomplete` (or `truncated` to an MCP answer's budget). Each
later page of such a question (an `r1` cursor with `package`) carries
`run_index_not_covering` again without values: it too was read run by run, and
it says nothing of the index's coverage then. Where the two ways answer
differently, each rare: the runs the index does not list (above) are listed the
old way only, so a run stopped in its entry phase without a terminal before a
later admitted run of its instance (a Runtime stopped hard in that phase) is in
`runs`', `diagnose`'s and `report export`'s answers only the old way, the last
two looking for such `interrupted_unterminated` runs; a scheduled run with
two dispatch intents refuses the index's page with the ledger's code, where the
run-by-run read refused with runtime-client's (`run_status_identity_ambiguous`)
only when it read that run's intents (`runs`) or that run (`diagnose`); and
`diagnose`'s 10 most recent runs count, the old way, an unshown run whose entry
check was before the window and whose admission and success or cancellation are
in it, which the index does not list (first recorded before the window), so the
index's 10 reach one run further. Otherwise both ways give the same rows in the
same order. `QueryRuns` is on the UI list since this slice (the coordinator's
ruling of 12-20; [lab-two-entries.md](lab-two-entries.md) §3), so that the three
rows, whose entries are `lab` and `ui`, stay whole on the console's entry.
Workflow #469 F1 (since 0.12.62): the fold's terminal also keeps `failure_values`,
what codes mode keeps of the terminal outcome's own values (the values whose type
is a registered name), taken from the terminal fact it takes `failure_code` from
and absent when there are none; a `QueryRuns` row's status carries it as the
run status read does ([runtime-state-observation.md](runtime-state-observation.md),
"Contained-run queries"). `QueryRuns` is still carried by no operation, so no
interface revision moves.
Workflow #463 S3-3 (since 0.12.63): the fold's terminal also keeps `outcome_key`,
the key of the mapping the host keyed the run by, taken from the same terminal
fact's `scheduling_disposition` and absent when that fact carries none; a
`QueryRuns` row's status carries it as the run status read does
([runtime-state-observation.md](runtime-state-observation.md), "Contained-run
queries"). No interface revision moves.

A Runtime reader-pool thread also keeps, from one of its pages to the next, the
Lab relations through a page's snapshot, for the last 4 snapshots it read at
(the least recently used dropped first), and the window starts first pages
looked up (`from_timestamp_unix_ms`'s first record): a record found, for the
last 4 window starts, at every snapshot (a `ledger_events` row is only ever
added, with a sequence past every earlier one, so the first record found at or
after a time stays the first); no record found, at its snapshot only. A page at
a snapshot it no longer keeps reads the relations again. Each is exact where it
is used, so a page the read budget does not stop has the same rows, views and
cursor with or without them; a page the budget stops may reach further with
them (the reads they save leave more of its budget), and a page whose Lab
relations' read the budget would cut is answered.

#422 QP-1 (since 0.12.49; [ledger-observer.md](ledger-observer.md) §15, the
QP-1 note; [v012-register.md](v012-register.md) §1.292): a Runtime page reads
its selection in segments of the sequence (#422 LN-WS), and each statement
stays inside its segment whatever SQLite's planner chooses. No time bound
drives a statement: `from_timestamp_unix_ms` and `to_timestamp_unix_ms` are
written so that no index serves them, in every page statement, with a per-run
link (#419 DIAG-RUN) or without; they filter the rows a sequence-bounded
search reads. In a statement without a per-run link the window's
`from_sequence` and `to_sequence` are written so too, and the segment's two
bounds are the only sequence range an index can take: whichever index drives
it (the sequence key, a view index on an equality, a link index), its search
carries them. A page's first statement spans one sequence and runs whatever
the read budget; it therefore reads that sequence's rows only. Answers of a
page its read budget does not cut do not change: the rows, their order,
cursors, read scope and continuation are those of the same query before; only
plans may differ. Where the budget cuts a page, the place it stops depends on
the work its statements' plans needed, so it may stop at another place than
before, with the rows, cursor, read scope and continuation of that place.

The Runtime does not limit the distance between `from_sequence` and
`to_sequence`: a client's window width is the client's own rule, and a wide
window costs more segments, each bounded and under the page's budget. Two
reads of a page are not bounded by its window, and QP-1 leaves both as they
are: its Lab relations (a reader-pool page past the end of its pool's relation
index reads from that end through its snapshot, with the earlier link rows of a
request or correlation first anchored there; without a built index, the Lab
anchors of the whole history and the runs that name them), and its run
recovery (each run among its rows read from sequence 0 through the snapshot
through the run link's index, at most 1 025 records). Both run under the
page's budget; ledger-observer.md says what bounds each.

### New record types in the views (Workflow #383, ledger revision 3)

The ledger observer adds record types ([Ledger observer](ledger-observer.md),
[v0.12.0 register](v012-register.md) §1). They join the type lists through the view schema upgrade
of ledger revision 3 (SH-1); the closed definitions stay the only classification source:

| Record type | Family | Views |
|---|---|---|
| `ledger.gap_recorded` (gap records) | `ledger` | Health; Errors by severity (warning or error) |
| `ledger.health_observed` (probe findings) | `ledger` | Health; Errors by severity |
| `ledger.dump_imported` | `ledger` | Health |
| `policy.control_state_recorded` (decision-memory value records) | `policy` | Changes |
| `policy.activity_state_recorded` (activity-state value records) | `policy` | Changes |
| `agent.wake_obligation_recorded` (wake-obligation value records) | `agent` | Changes |
| `policy.fact_refresh_transition` (fact-refresh transitions) | `policy` | Changes |
| `perf.pacing_changed`, `perf.dispatch_share_changed`, `perf.run_hold` | `performance` | Health (by family) |

An intent without its result reads as "in progress or unknown" in a run's derived state; a run
whose events fall inside a gap record's time range is reported with that gap (AO-9). actingledger
gains read-only queries for gap records, dump imports and probe findings (AO-9).

Supported positive relations are input failure/completion with the same action,
recognition failure/later PageMatched with the same recognition/action links,
and native entry-recovery failure/completion with the same run and package.
An unrelated task completion does not resolve a failure. Profiles retain their
existing sanitized payload and artifact-key behavior; sensitivity and actor
remain provenance. The page projection reads no material bytes. Material access
and evidence of authorized eviction belong to the material reader.

## Offline view entry

`actingledger --state-root <root> views` uses `GlobalLedger::open_metadata` and
`GlobalLedgerMetadata::project_view_page`. `LedgerEventMetadata` contains the
validated event fields, typed payload and original artifact references. Source
validation verifies the ledger structure and integrity before exposing those
fields; material state remains `not_requested`. On an SQLite root (#422
LN-OFF-1, since 0.12.32) the opening verifies what the Runtime writer's open
verifies (the keyed meta row, `1..=head` contiguous, the newest
`ledger_observer.open_verify_tail_records` records chained to the head hash)
and pins that point; each page is the reader pool's page at the point, one
short read transaction that authenticates every row it reads, at most a page of
records with a cursor to the rest, within its own deadline
([ledger store](ledger-store.md), "Recovery, artifacts and forensic consumers").

The executable delegates typed parsing and reading to `ledger-forensics`:

- `--query <EventQuery JSON>` selects any combination of the shared conditions;
- `--profile <profile>` uses the existing projection profiles and defaults to `ui`;
- `--snapshot <position>` selects a first-page position or agrees with the cursor;
- `--cursor <next_cursor JSON>` continues the same query, profile and snapshot;
- `--limit <count>` uses the existing page default and maximum;
- `--instance-port <port>` resolves the ADB port at the page's snapshot (the
  cursor's, `--snapshot`, or the latest position) to every instance id ever bound
  to it and runs the page with that set as `instance_ids`. No bound instance is
  `instance_port_unknown`; a `--query` that already carries `instance_id` or
  `instance_ids` other than exactly that set is `instance_port_conflict`.

For example, the query object for exact Error events in one time interval is:

```json
{"view":"errors","minimum_severity":"error","maximum_severity":"error","from_timestamp_unix_ms":1000,"to_timestamp_unix_ms":2000}
```

Query and cursor arguments are bounded at 16 KiB and 2 KiB respectively.
Malformed, duplicate or unknown options fail before opening the root. The result
is the shared page under `command: views`. Source-incomplete pages are printed
with their explicit scope and then return a nonzero CLI exit; ordinary pagination
alone is not an error. The library entry is `run_views(ForensicViewRequest)`;
callers that already own the metadata snapshot can use `query_view_page`.

Changing the offline root starts a new query. Material verification for existing
chain, export and recovery operations retains its original meaning.

# GlobalLedger storage contract

`GlobalLedger` is the public fact owner and single writer behind the private
`global::store::LedgerStore` boundary. RuntimeHost opens the formal SQLite medium
through [Ledger maintenance and cutover](ledger-maintenance.md). The explicit
[SQLite candidate](sqlite-ledger-candidate.md) and Segment corpus share the same
semantic core, query, projection and subscription behavior.

> **Workflow #383 (ledger observer).** The paragraph above and the sections marked "Superseded"
> below describe today's code. Their target is the section "Ledger observer target" that follows
> and [Ledger observer](ledger-observer.md). The slice named in each note deletes the old text
> in the PR that changes the code.

## Ledger observer target (Workflow #383)

- **Role** (replaces "public fact owner"; AO-2 to AO-4): the ledger is an observer. It is the
  only authoritative record for every reader outside the Runtime and the authoritative history
  inside it; the live state belongs to the instance fact store and the scheduler workbench (rule
  12). The Runtime hands records over through the capture interface; only records of the
  exception table, which no probe can see, are appended directly (rule 14).
- **Append failure** (replaces "The writer terminates on a fatal append/settlement error"; AO-1):
  a write failure is retried at once with the same batch and event ids, after reading the
  database head and the batch's event ids back (an id already present counts as written); the
  store stays usable after a failed write; exhausted retries or a stalled attempt
  (`flush_attempt_stall_ms`) write every unflushed record to the dump file and stop the process as
  `ledger_write_failed` (fatal), and so does, since 0.12.193, a writer stuck in anything else, as
  `ledger_writer_stuck` (an error, after which the watchdog considers a start); the next start
  imports the dump before any new record and deletes it. A refused record (sanitizing, validation)
  is `ledger_record_rejected` with a gap record and no retry. An integrity or format failure stays
  fatal without retry. See [ledger-observer.md §9](ledger-observer.md#9-write-failure-retry-dump-fatal-ao-1). Built by
  AO-1 for the running Runtime's writer (opened with a failure plan), except the refused
  record's gap (AO-2).
- **One queue, categories, batch sync** (replaces "Durability classes"; AO-2): one capture queue
  in capture order. A record's category is *decision* (today's durable) or *observation* (today's
  observational), fixed by its type as today, with the exceptions of the gate table
  ([ledger-observer.md §4](ledger-observer.md#4-silent-gates-g1g16), which decides where the two
  differ): `artifact.verified` becomes decision (business reads it, X6; G9); instance-scoped
  `runtime.fact_recorded` / `runtime.fact_invalidated` become decision, except the instance's
  self-check records, which stay observation (G3); `task.step_*`, `task.effect_*` and
  `task.entry_preflight` become observation (G7, Appendix A.8 M10). A batch with a decision
  record commits with FULL sync, otherwise NORMAL. A tagged record commits on arrival, alone if
  needed, with FULL sync. Watermarks and spilling: [ledger-observer.md §7](ledger-observer.md#7-capture-queue-and-watermarks-ao-2).
- **Capture instead of deferred append; the close drain** (replaces "Deferred append"; AO-2,
  AO-4): business captures and never waits; the ledger assigns sequences in capture order. At
  close, business stops, the close record is captured last, the flush thread drains the dump and
  memory segments, and the ledger closes last. Nothing is dropped; a drain that cannot be written
  ends in the dump and `ledger_write_failed`.
- **Index table** (new; AO-2): `ledger_index` in the same database, one row per tagged key
  (`state`), open intent (`open`), recent request id (`request`) and lifecycle mark
  (`lifecycle`), updated in the same SQLite transaction as the batch whose records it points to;
  see [ledger-observer.md §11](ledger-observer.md#11-tags-and-the-index-table-ao-2-maintains-ao-5-rules-and-seeding-ao-6-loads).
- **Every stored record** carries `capture_seq`, its capture time (also its `timestamp`) and, for
  a revisioned source, the source (lineage, revision); per (source, lineage) revisions are
  contiguous or covered by gap records (`ledger_store_revision_skipped` otherwise). The sequence
  follows `capture_seq`, not the capture time: the capture time is the producer's capture or
  occurrence time, not the append time, so it is not monotonic in `sequence` (#411 A24;
  [ledger-observer.md §8.1](ledger-observer.md#81-order-and-sync)).
- **As built by AO-2**: `DurableStorage::persist_batch` writes a batch, its index rows and its
  joint work in one transaction at the batch's sync level; `read_back_batch` reads the batch's
  event ids back for a retry. `LedgerStore` keeps `commit_captured` and `committed_sequence`
  (the barrier's lookup); the per-record `append` and `append_transaction` paths and the
  storage's `persist_transaction` and `read_back` are gone. The records the writer drafts itself
  carry no capture envelope until AO-3 and AO-4. See
  [ledger-observer.md §7](ledger-observer.md#7-capture-queue-and-watermarks-ao-2),
  [§8](ledger-observer.md#8-flush-ao-2) and
  [§11.1](ledger-observer.md#111-the-index-table-ledger_index).

## Open, ownership and append durability

`GlobalLedger::open_with_store` accepts an internal constructor. Configuration
validation precedes creation of a waiting writer thread. The constructor acquires
exclusive ownership, validates/reconstructs persisted facts and indexes, verifies
artifacts when present, and completes recovery before returning a store. It runs
on the opening thread so the existing artifact verifier may borrow its owner.
The recovered store then moves to the writer. Failed construction joins the
waiting thread; failed transfer closes the opened store and joins the thread.
The caller never receives a ledger backed by an unfinished open operation.
#422 LN-9: once the store has moved to the writer, a formal writer whose failure plan names a
scrub (the Runtime's) starts its paced background scrub, a thread of its own that reads the
database on a read-only connection of its own and never takes the writer's shared connection;
a scrub that cannot start ends the writer and fails the open, and the close stops it first,
within one chunk ([ledger-observer.md §15](ledger-observer.md#15-configuration-keys-ledger_observer)).

When the SQLite ledger tables are first created (#285 D2b-I), the non-unique indexes
`ledger_links_causation` and `ledger_links_recognition` keep their keys
(`causation_id, sequence` and `recognition_id, sequence`) but omit entries where the
respective ID is NULL. Every event still has its complete link row, including NULLs.
Equality and `IN` on the ID can use the same index names. Opening an existing ledger
leaves its full indexes in place. Neither the stored record bytes nor the format change;
this saves only those absent IDs' index entries, not space in existing files.

The formal SQLite constructor (#422 LN-8, LEAN-L §3.2 step 2) reads, in one read
transaction, the format and marker, the keyed metadata row (its head sequence and
head record hash), `MAX(sequence)` through the primary key (the stored rows end at
that head; a row past it or a missing head row is `ledger_meta_mismatch`) and the
newest `ledger_observer.open_verify_tail_records` rows (4 096 by default,
`1..=1000000`). It reads the tail in chunks, each row authenticated on its own (record
schema, stored sequence, hash, keyed tag, predecessor, index columns, its link and
artifact rows), contiguous through the head; the oldest tail row is chained to its
predecessor's stored hash and the newest row's hash is the metadata's head hash.
Damage in the tail fails the open with the code and operation a complete read gives
for it (`ledger_record_mismatch`, `corrupt_ledger_record`, `sequence_discontinuity`,
`ledger_index_mismatch`, `ledger_meta_mismatch`). Then it creates the stored views and
indexes a database lacks, checking only that the metadata still names the head it
verified, and reads its retention state by type and by index (LN-7, below). It reads
no other history row and does not check the migrated prefix: every reader
authenticates each row it reads, `ledger-maintenance verify --full` reads every row with the
prefix (#422 LN-VERIFY: `verify` without flags makes this check of the tail, through the same
code, with the contiguity of the stored sequences, and reads no older row:
[ledger-maintenance.md](ledger-maintenance.md), "`verify` of a formal root"), and the background re-check (LN-9, the same release) reads every row once per
pass (LEAN-L model §6; Alice's ruling 57). Its deadline bounds both reads; passing it returns
`ledger_read_budget_exceeded`, which RuntimeHost treats as fatal. Open time and memory
no longer grow with the committed history (model §7.1 A1, A2). The start reports the
open's phases as `ledger_opened`'s `meta_ms`, `tail_ms`, `index_ms` and `import_ms`, and
the tail records it authenticated as `event_count`.
#422 LN-8d (the v0.12.14 start on the production ledger, 10-26): the deadline bounds the
retention reads too, checked before each page they read (`ledger_read_budget_exceeded`,
operation `open_runtime_ledger`), and they read pages of `ledger_observer.history_page_rows`
rows. A read of the records linked to a set of runs, leases, frames, requests,
correlations or artifacts reads all its dimensions at once: each page picks the first rows
of each dimension in that dimension's own index (`ledger_links_<dimension>`,
`ledger_artifacts_artifact`), ordered and limited there, and reads the first rows of their
union by the sequence key, so a page's work does not grow with the linked records after
it. Before, each page joined the link table and sorted every linked record after the page
to return one page of them; on the production ledger the start's read of the records of
the live frames' runs (402 782 records in pages of 256) did not end.
#422 LN-5: the open keeps only the retention state it derives from the records and
drops the records; the writer keeps no list or index of them. Its reads of the
history read SQLite a page of `ledger_observer.history_page_rows` rows at a time,
each row authenticated on its own, and the checks an append makes (event id, a task
fact's run, the scheduled continuation's chain, retention's sources) are indexed
lookups of the store and of the records the batch has staged. A refused batch drops
its staged records; the writer ends ([ledger-observer.md §15](ledger-observer.md#15-configuration-keys-ledger_observer)).
#422 LN-7 (LEAN-L §3.5): the retention state is not derived from the records the open
reads. The open reads it by type and by index: the owner records (lifecycle
observations, capacity samples and runtime-state facts: owner changes and ends,
prior-epoch imports and closes, quiescences); the starts, the instance bindings and the
eviction proof set; the scopes of the epochs whose closes a start may still write,
grouped through the link index, with their `Performed` releases; and what the classes of
the frames present in the live frame store (`artifacts\<shard>\artifact_<hex>.png`) read:
the records that reference them (by the `artifact_id` index) or carry their frame link,
the records of the runs, leases, requests and correlations these name, the
`fact.published` records from the first record of the oldest live frame on that name a
live frame by a snapshot id or a live artifact as content (a resource reading or an
adjustment's confirmation is published with system links and inline content), the
markers of their instances, the error points of their time span, then the runs, marker
neighbours and run scopes these name, and the runs the neighbours' records name. They are
applied in ledger order without the replay's checks, which each record met when it was
written; a listing failure of the frame store fails the open (`ledger_io`). Resident
stay the eviction proof set, the owner changes, ends, imports and closes, the scopes a
start may still close, and the facts of the live frames
with what their classes read (their runs with every frame, the open runs, the runs with a
frame at most 30 s after a live frame, the marker neighbours, the error points whose
window can hold a live frame, the Lab scopes); the rest is dropped again at each sweep
start of the frame cleaner. A record that names a run or a capture frame the writer no
longer holds loads it again from the store, by its link and the `artifact_id` index,
before it is checked, so an old artifact's identity is still its first reference (a
differing reference is refused `artifact_identity_conflict`) and a Lab pin release finds
a kept frame's pins.
#422 LN-7c Q (`rd-1026/ln7c/final-query.md` §2): the open reads no frame. It neither lists
the live frame store nor reads what the classes of its frames read (above), and the writer
keeps no frame facts and answers no frame view: the frame cleaner decides by ledger query
("Frame cleaner"). Resident stay the eviction proof set (a sealed intent whose object's
records were not read brings its object as the intent records it), the owner changes, ends,
imports and closes, the scopes a start may still close, and the objects of the capture
frames that records appended or loaded since the open named; at each pass start the
cleaner hands the writer its listing of the live frame store, and the writer keeps of those
objects only the frames in it and the proof set (`frame_retention_live_objects`). With them
(review F5, as LN-7 dropped the rest at each sweep start) it keeps of the run- and
scope-keyed facts only those of the kept objects' runs and of the runs it knows that have no
terminal yet, of their scopes and the sealed scopes, and the closes, scope extents and lease
releases of the owners a start may still close and of the kept objects; a run whose facts are
dropped is no longer known. A record that names a capture frame the writer does not hold, or
a run it does not know (it has applied or loaded no record of it since the open, or dropped
it since), loads it from the store before it is checked, as above.
#422 LN-7c R (`rd-1026/ln7c/final-query.md` §3): every batch transaction (append and
segment import) also writes the frame index rows of its records, the frames, artifacts and runs
a capture summary, a publication, an input intent, a dedup marker or an evidence read
confirmation names only in its payload, and moves the index's extent to the batch's last
sequence when the extent ends right before the batch; otherwise the batch's rows are not written
and the batch commits as always
([ledger-observer.md §11.7](ledger-observer.md#117-the-frame-index-ledger_frame_refs-422-ln-7c-r)).
After it creates the views and indexes, and before any record is appended, the open fills the
index: the records appended after the extent without rows and, for a root without a trusted
extent, every record down to the first, in pages of `ledger_observer.history_page_rows` pointer
records read by the event type index, each authenticated on its own and each page committed,
within the open's deadline. The derived index never fails the open or an append: a fill that
stops (a damaged record, the deadline) leaves the extent short and the next open tries again, and
the open reports one warning as a `note` of `ledger_opened`. The background scrub and
`ledger-maintenance verify --full` compare the rows inside the extent with the records
(`ledger_index_mismatch`, `verify_ledger_frame_refs`). A difference marks the extent untrusted, so
that the next writer open rebuilds the index. The scrub's finding there is non-fatal and never stops
the Runtime; `verify --full` still fails.
#422 LN-7c O (rd-1026/ln7c/final-query.md §2, §7): the open reads the owner records of
the two latest owner epochs, not of the whole history. It reads the starts first, then
the owner records after the start before the latest one by the type index. A start writes
its first owner records (its capacity sample, its prior-epoch imports and closes, its
startup recovery) before its `runtime.started` or `runtime.takeover`, so the open reads
back from there, in chunks that are forward reads of the same index (the first one
`ledger_observer.history_page_rows` sequences long, each next twice as long), to the
first record of that owner, and keeps the owner record right before it. A retained owner
whose records precede that point (the owner it ended, when a start still closes its
scopes, or when it is the owner before the latest) is read back the same way, from its
last record to its first. So is an owner further back whose closes a later start resumed.
The last chunk of each goes on past that first record; what it reads there is dropped, and a
reclaim keeps it all the same ([ledger-maintenance.md](ledger-maintenance.md), rule
`read_back_by_start`), so whoever changes this read changes that rule.
Between published starts, an intervening owner placed by capture number 1 may have stopped
before it wrote any such close. The read follows a resumed import or close across that
gap only as far as the preceding start's block, then the same placement rules apply.
Each retained owner then has its epochs, end, reopening, import, the closes of its scopes
and their writer, its quiescences, scope sources and releases as the read of every owner
record gives them. An owner change older than that read is not resident (#422 LN-7c Q:
the open reads no frame record, which until then could bring an older one), so `owner_at`
names no owner for an older sequence and never a wrong one. Only the
eviction admission and candidates outside recovery read the owners the bounded read does
not reach; today their one caller (`EvictionRecovery::round`) runs only at startup
recovery, from the eviction proofs.
The bounded read must have reached each retained owner's first record of the whole history.
Two things show it: the owner's first block in the read holds its start record, or, since
0.12.193, the owner's first record in the read is the first its writer captured (capture
number 1, [ledger-observer.md §8.1](ledger-observer.md#81-order-and-sync)). The second is how
the owner of a start that stopped before its start record is told: its first record is its
capacity sample. The open and the writer's trim keep the two latest owners and their direct
subjects, and the interrupted tail needed for the next reconcile (below). Until 0.12.192
the opens after an interrupted start read every owner record. When neither shows it (records of an
owner a later start imported from a dump after another start's, or a first record without a
capture number), or no owner record follows the start before the latest one, the open reads
every owner record, and actingd prints
`actingd ledger_open owner_read=full reason=owner_in_no_start_epoch`
(`LedgerOpenTiming::owner_read_full`). When a ledger dump an earlier run left is at the
dump path or the fallback path, the open imports it after this read and its owner may
precede the bounded read, so the open reads every owner record and actingd prints
`actingd ledger_open owner_read=full reason=dump_present`. Dumps follow only a failed
write, so this costs one full read on those starts. The read of every owner record is not
held to `ledger_observer.open_timeout_ms` (since 0.12.193): its work grows with the history,
so a fixed deadline would in time refuse every start that needs it. It ends with the
history, and the open's later reads have the time that was left before it; the open's phases
and `ledger_open_slow` still report how long it took. The two lines above come once the
ledger is open; the read itself says how it goes, so that a long one is told from a start
that stands still. As it starts, and then when 30 s passed since the last line, looked at
after each page, actingd prints
`actingd ledger_open owner_read=full reason=<reason> state=started head_sequence=<head>` and
`actingd ledger_open owner_read=full reason=<reason> state=reading through_sequence=<…> head_sequence=<head>`.
An open with fewer than two starts
reads every owner record, within the deadline. Nothing is written: an older build opens the
same root unchanged.

The runs of a range (Workflow #485 START-1, 0.12.75, register §1.489):
`GlobalLedger::run_starts_between(after, through)` answers the runs that have a record with
a sequence after `after` through `through`, each with the sequence of its first record there,
in that order. It reads the link rows alone: one statement per span of
`ledger_observer.history_scan_rows` sequences reads `ledger_links` through its integer primary
key (`NOT INDEXED`, so the run link's index, which would serve the grouping by walking the whole
history, never drives it), groups the rows that name a run and orders them by their first
sequence; no record row is read, decoded or authenticated, and the read budget does not stop it
(a span is bounded by its sequences, as the open's scope extents are). Each span is one writer
command of kind `Query`; the spans follow each other to `through` or the head. Nothing is
written and no table, index, schema or record changes: the link rows are those every record
already has.

`LedgerStore` is private, `Send` and owned by one writer. It exposes append,
scheduled settlement, query, query page, replay page, latest sequence, commit
statistics and consuming close. Projection, request validation and subscription
coordination remain in the existing writer. Open/recovery is a constructor
precondition, including artifact verification; it is not a second writer API.

Append takes a sanitized typed draft. Runtime-issued identifiers, timestamps,
origin, links, payload schema, payload, sensitivity and artifact references survive
unchanged. Only the ledger assigns sequence, starting at 1 and continuing across
reopen; an empty ledger reports position 0. `PersistedEvent` remains opaque to
consumers. The existing scheduled continuation alone may derive recovery facts
and issue their identities from an already persisted chain.

The Segment implementation (test builds only) serializes the typed stored record,
writes a complete line and syncs the active file before publishing the event to its
own in-memory records and indexes, which are its read path, and recording
successful commit statistics. Only then does append return
success. Sequence overflow, malformed facts and I/O failures retain their current
errors. An error built from a `std::io::Error` (`ledger_io`, `writer_spawn_failed`)
also carries `io_kind()`, a closed `LedgerIoKind` (`not_found`,
`permission_denied`, `already_exists`, `invalid_input`, `invalid_data`,
`timed_out`, `interrupted`, `unexpected_eof`, `unsupported`, `out_of_memory`,
`other` for every other kind), so callers never parse the OS text in `detail`.
A duplicate EventId is the nonfatal `duplicate_event_id / append_event`
request error, consumes no sequence and leaves the writer usable. Error severity
is taken from the returned error, not inferred from a scenario's historical name.

A failed append is not proof of absence: write/sync or later accounting may fail
after bytes or a fact have become durable. A successful observational append is not
proof of presence after a power loss (see [Durability classes](#durability-classes-workflow-191-i)).
A writer opened without a failure plan (the offline subcommands, a candidate opened
without one) terminates on a fatal append/settlement error, informs subscribers and
returns the error to the caller. The running Runtime's writer follows "Append failure"
above (Workflow #383 AO-1): it reads back, retries, and when it gives up dumps every
unflushed record and stops the Runtime. Callers must recover/read authoritative facts
before deciding whether an effect occurred. For external effects, durable intent still
precedes the attempt and outcome follows it; storage cannot make a device action
transactional.

> **Superseded by Workflow #383** (the paragraph above): AO-4 drops the wait for a durable
> intent before the effect (rule 9: intent and result stay two records, copied in order, never
> waited on).

Close drains the existing command path, syncs the Segment medium (the SQLite medium
adds no sync at close; see [Durability classes](#durability-classes-workflow-191-i))
and releases ownership.
Successful explicit close yields `subscription_closed` to subscribers; close
failure propagates as an error. Physical Segment writer metadata, repair journal,
quarantine and rotation remain owned by `storage.rs`. Commit statistics describe
successful writes by the current owner; timings and the owner incarnation are
observations, not event identity or portable equality inputs.

## Durability classes (Workflow #191 I)

> **Superseded by Workflow #383 AO-2**: "One queue, categories, batch sync" above. The table of
> observational types below stays the category table, with the exceptions of
> [ledger-observer.md §4](ledger-observer.md#4-silent-gates-g1g16): `artifact.verified` becomes a
> decision record (G9); instance-scoped runtime facts other than the instance's self-check
> records become decision records (G3); `task.step_*`, `task.effect_*` and `task.entry_preflight`
> become observation records (G7).

Every append has a durability class fixed by the Ledger from its payload: durable
or observational. Callers cannot choose it; a joint `append_transaction` is always
durable, and `append_durable` refuses an observational draft with the fatal
`critical_event_not_durable`. A durable append returns after its WAL commit is
synced (`synchronous=FULL`). An observational append returns after its commit is
written without a sync (`NORMAL` for that one transaction, set by a freshly
prepared statement and read back; the shared connection is restored to and
verified at `FULL` before release). It survives a process crash and becomes
durable across power loss at the next durable commit on the same database (Ledger
or State) or at an SQLite checkpoint. The table is exhaustive and a new event type
or lifecycle phase is durable by default. The Segment medium still syncs every
append.

Observational: `provider.startup_observed`; `monitor.probe_requested`,
`probe_started`, `probe_completed`, `probe_failed`; `perf.pressure_started`,
`pressure_ended`, `stutter_detected`, `summary`, `monitor_degraded`,
`monitor_recovered`; `task.evidence_indexed`, `geometry_observed`,
`recognition_started`, `recognition_completed`; `capture.requested`, `completed`,
`failed`, `pressure_changed`, `dedup_window`, `policy_changed`;
`recognition.requested`, `completed`, `failed`; `artifact.verified`,
`artifact.pin_recorded`; `runtime.fact_recorded` and `runtime.fact_invalidated`
with an instance scope; `runtime.lifecycle_observed` carrying `device.self_check`,
`live_view_ended` (the end of a live view, since 0.12.194; its open, a
`command.received`, is durable) or the phases `backend_open_observed`, `adb_target_recovery` and
`device_diagnostic_detail`. Everything else is durable, including
`perf.balance_changed`, `artifact.created`, Runtime-scoped runtime facts (the
configuration inventory) and every other lifecycle phase (`vendor_stdio_close`
included, so it reaches storage before the owner journal records the close).
The task family's `task.selection_evaluated` (Workflow #308, the decision record a
select step appends before its input; see `selection-graph.md`, section Records) is
durable as well, as are ledger revision 4's `task.effect_refused` and
`task.operation_capped` (Workflow #411 B train, `v012-register.md` §1.153).

A `task.entry_preflight` of kind `navigation_warning` is a warning of the entry gate's
navigation or, since 0.12.186, what a run did about a screen no page is recognised on
([contained-page-observation.md](contained-page-observation.md)): its `outcome` says
which, and the record's shape and the ledger's revision are unchanged.

WAL recovery keeps the longest valid prefix ending at a commit, so power loss can
drop only a suffix of observational commits; sequence continuity and the hash
chain stay consistent at that boundary, and every State reference to a ledger
sequence was committed after that sequence in the same WAL. Every external
effect — device input and application lifecycle, lease and scheduling decisions,
task terminals, material publication (`artifact.created`) and deletion (eviction
intent), owner-journal writes, catalog/release/state/approval transitions, client
command records, owner unlock and Runtime lifecycle — follows a durable commit.
Replies, receipts and live deliveries may name observational facts that a power
loss removes; later appends then reuse their sequences but never their event ids.
Clients must re-read after a Runtime restart instead of trusting positions kept
across it. A connection whose level could not be set, read back or restored fails
the append with the fatal `state_database_sync_config_failed`; one left below
`FULL` is refused to every later user (`state_database_sync_relaxed`). Close adds
no barrier; the Host's last append before a successful close is the durable device
diagnostic summary.

## Deferred append

> **Superseded by Workflow #383 AO-2 and AO-4**: "Capture instead of deferred append; the close
> drain" above. `ingress_full` and `deferred_append_unconfirmed` leave with it; the
> `lifecycle_append_failed` latch left with AO-1
> ([ledger-observer.md §9.5](ledger-observer.md#95-fatal-paths-removed-or-changed-ao-1-unless-named)).

`GlobalLedger::append_deferred(draft)` accepts a sanitized draft on the same writer
command as `append`: the same bounded ingress queue, the same store transaction, the
same acknowledgement-before-live-delivery order and the same writer exit rules. The
only difference is that the caller does not wait for the reply; the ledger keeps the
reply channel with the draft's event type and acceptance time. Acceptance is not
commit. A full ingress queue is still the fatal `ingress_full`: the bounded queue is
the backpressure, and no unbounded buffer exists behind a deferred append.

`confirm_deferred(deadline)` establishes outcomes at explicit boundaries. It first
drains every reply that has already arrived without blocking, then waits up to
`deadline` for the rest, oldest first. Each committed reply becomes a
`PersistedEventRef` (event id, sequence, type); each failed reply is returned
verbatim in `failed`, never merged, downgraded or summarized into another error;
replies still missing at the deadline stay pending and are counted. A zero deadline
is a drain-only confirmation. Host boundaries are `HostShared::close`,
`finish_device_diagnostics` (and the aborted-start summary) and the performance
sampling tick that hosts the summary producer, each with the writer reply wait as
its budget except the drain-only tick. A boundary that finds a failure fails
through its existing error path, as a synchronous append failure does; no latch
refuses the later appends (Workflow #383 AO-1).

Writer shutdown confirms deferred appends first, since 0.12.197 within the close's own
bound (`close_timeout_ms`), which its wait for the writer shares, and no longer with the
writer reply wait as its budget. A failed reply fails the close with that error; a reply
still pending as the close ends is the
fatal `deferred_append_unconfirmed`, never a silent drop. A close that also leaves the
writer or the dump behind ends with `ledger_close_timeout` first and names the other in
its developer text ([ledger-observer.md §8.2](ledger-observer.md#82-shutdown)). The event
id returned at acceptance exists before commit: nothing may link to it, or treat the fact
as persisted, until a confirmation reports it committed. The device diagnostic close
summary is the first deferred producer and is durable; a deferred append takes the
same durability class as `append`. `append` and `append_transaction`,
subscriptions, the critical path and the writer exit rules are unchanged.

## Prior-epoch scope close (proven or unproven)

Before Provider assembly, Host completes pending eviction recovery and capacity
preflight, then passes the opaque complete owner-journal read to the existing
writer. The original exclusive OwnerGuard remains held. The reader preserves the
4 MiB ceiling, consecutive revisions from the checkpoint base
(`contracts/owner-journal.md`), fatal complete corruption and incomplete tail
recovery. After a fold the checkpoint carries the folded blocks and proofs, which
the reader re-checks as before, and every block-start prefix, which keeps
supporting the sealed complete-read bounds. Only a v2 ConfirmedClosed suffix
without later resource use, Unconfirmed, epoch reuse or contradictory identity
supports a proven import. An inactive record, None, a v1 record or an available
OS lock alone supplies no close evidence.

The first `PriorEpochOwnerImported` lifecycle fact seals the native schema,
subject epoch, positive/final revisions, complete-read bounds and SHA-256, and
replayable positive suffix. It also fixes the authenticated Ledger prefix and the
subject's contiguous epoch upper sequence. A later startup resumes that same
sealed range; subsequent identifiers cannot extend it. Imports originate only
from the native-reader capability, never an RPC or a caller-supplied verdict.
Since 0.12.195 an import or a scope close whose write gave up is brought in by the
next start from the ledger dump its own writer left
([ledger-observer.md §9.4](ledger-observer.md#94-next-start-import-ao-1)); such an
import then fixes the prefix at the place it is written to.

Every import and scope close carries a `basis`: `proven`, or `unproven` with one
of three reasons. A prior owner without a native proof is still imported and
closed, once per owner epoch and once per scope, through the same append path,
links rule and startup barrier. `legacy_journal`: the owner's journal epoch
contains a record older than the v2 schema. `process_exit_only` (released by
process exit): a consistent v2 epoch that never recorded ConfirmedClosed and
either ends in a normal exit record or whose last record still declares InUse or
Unconfirmed. An epoch of the second kind reaches this startup step only after the
OwnerGuard released it because its process had exited
(`contracts/actingd-unlock-owner.md`, "When startup releases the owner itself"),
which is recorded as the lifecycle observation
`prior_epoch_owner_released_by_exit` (`pid`, `started_at_unix_ms`,
`last_disposition`). So the start after a crash imports the crashed epoch with
this reason and closes every scope it left open (Workflow #394 EPOCH-CLOSE;
#332 Q5, Alice's choice (a) of 09-30). `proof_missing`: no journal epoch for
the owner, or one whose records support no positive close (a block that ends
active with None or ConfirmedClosed, reuses an epoch, contradicts its own
identity or follows ConfirmedClosed with later resource use). A block the native
reader could not have produced fails startup as `prior_epoch_unproven_unclassified`.
The release observation itself is not close evidence and authorises nothing on
the device side; the unproven import and scope closes of the same start serve
retention only.
The unproven import seals the observation instead of a suffix: no positive close,
the block identity when one exists and the complete-read bounds, which a later
startup must still support. Facts sealed before `basis` existed read as proven.
An unproven close authorises nothing on the device side; device writes require a
live scheduler lease. Retention treats an unproven close exactly like a proven one.

The writer visits at most `RETENTION_ROUND_OBJECTS` original closure scopes per
command, counting unknown and completed scopes, within the original maintenance
deadline; since 0.12.193 one command's wait has no shorter limit. It appends
only missing typed scope closes, with fresh system identities, current writer
epoch outside and exact old owner/instance/run/lease or request/correlation
inside. A scope close references
its exact import and original scope source. Replay checks each fact against only
its preceding authenticated prefix. Errors or an exhausted deadline stop startup;
uncertain commits are recovered from Ledger, never blindly resent.
#422 LN-7 (LEAN-L §3.5), #394: the writer visits the previous owner's scopes.
When the last `runtime.started` or `runtime.takeover` places an owner, it also visits
that owner's scopes and those of the intervening starts: each may have stopped after
its capacity sample but before it closed even one scope. It resumes the direct subjects
of imports and closes written by the previous owner or those intervening starts,
including subjects whose latest close is now on an earlier page of this reconcile.
It never visits its own scopes. A published start cuts off the interrupted tail: its
own earlier subjects are not followed recursively. Without a placed start the previous
owner and direct continuations alone apply. A sealed
import is checked against the native read once per owner and command, not once
per scope. The scopes of those owners, with their first record and last sequence,
are grouped from the link index over their epochs' sequence ranges when the ledger
opens; their records are not read, and each scope close still reads its scope
source on its own.
#411 P51 (v0.12.25): a scope whose one record is a `client.action` (the trace of an
action outside the Runtime, such as an MCP or Lab call; its request records nothing
else, so the scope holds no resource and no capture) gets no close. The start reads
that one record and passes over the scope, so the closes it writes do not grow with
the client actions of the epoch. The scope stays among the scope sources, so the
closes an earlier start wrote for such scopes still check on replay.
Since 0.12.194 the same holds of a scope whose records are all a live view's own
([live-view.md](live-view.md), "The two records of a view"): its open, and its end
when it has one. The start reads the scope's first record and, only when that is a
view's, the records of its request through the scope's last; one record among them
that is no view's, wherever it stands, and the scope is closed as any other.

These facts close only Runtime-owned sessions and cached Unconfirmed resources
covered by the native positive evidence. They add no task terminal, LeaseReleased,
capture summary, settlement or device action. Retention keeps original verified
and terminal owners, all success/K-T, Lab, warning, preinput, permanent and material
protections. Synthetic close also requires the object's original references to
remain within the sealed range; later references/pins restore protection.
Admission of an Explicit pin release or an eviction Intent checks the exact
synthetic close source. Ordinary close authority is unchanged; replay validates
historical Intents for integrity only (see below).

## Reads, projections and subscriptions

`verify_transaction_event(&RuntimeDatabase, &RuntimeTransaction, &PersistedEvent)`
checks an already verified opaque fact synchronously inside the same owner's
borrowed transaction. It authenticates the ledger metadata/format, the exact
sequence's stored bytes by hash/tag and predecessor hash, and compares the fact's
identity, index columns, link row and ordered artifact metadata with that row.
It also binds the fact's payload and schema version to the stored record: equal
canonical bytes pass; otherwise the strictly decoded stored record must equal the
fact's record structurally (`ledger_record_mismatch` if not). A rejection never
comes from re-serialization alone.
Missing or inconsistent rows and a different Database identity fail explicitly.
The caller retains transaction/rollback ownership. The check does not acquire a
Database lock, send a writer command, commit, append or read artifact bytes. It is
an exact-row check for derived-state work; complete ledger recovery remains the
source of the opaque input and the authority for full-history validity.

`planning_signal_recovery_page(after, upper)` returns an opaque interval of at most
256 consecutive original facts. Non-planning facts remain inside the proof; the
Planning consumer sees only this interval's planning signals. Recovery fixes the
global upper sequence once, including an upper fact that is not a planning signal.
`verify_transaction_planning_page(database, transaction, page, current_checkpoint)`
checks the exact prior checkpoint, every original row in the complete interval and
the verified upper anchor in the same borrowed transaction. It performs no writer
call, material read, connection acquisition or write. Missing or inconsistent
interval rows and a mismatched checkpoint fail explicitly.

A new `PolicyPlanningSignalObserved` uses the existing joint append path with its
State-owned signal, optional cumulative detection quota and checkpoint projections.
Their namespaces, keys and encodings remain unchanged. State checks the prepared
baselines and exact signal identity, quota position and checkpoint monotonicity
before writing through the shared transaction. Host publishes its prepared quota
cache after COMMIT and releases the policy lock before downstream observations and
Timeline/Drift wakes. Historical recovery prepares and verifies each complete page,
then commits its projections and checkpoint together without adding a new signal.
Empty planning intervals still advance to their global through sequence; an empty
ledger produces no checkpoint. Historical quota arithmetic uses the original
catalog and recorded cumulative usage. Rollback/COMMIT uncertainty stays fatal
with original details, and post-commit failures retain the actual committed fact.

Store reads operate on the verified committed snapshot already materialized at
open and maintained by append. They perform no fallible storage I/O, so this
private interface returns values directly. A future backend using this boundary
must preserve that property; it must not convert a failed database read into an
empty query result. Large/lazy database reads require an explicit fallible
boundary in their assigned stage.

`query` returns matching facts in sequence order. All filters are conjoined;
sequence bounds and minimum severity are inclusive, typed links/module/source/
diagnostic/type comparisons are exact. `query_page` additionally intersects the
exclusive-after/inclusive-through interval and limits matching rows. The public
writer accepts page sizes 1–1024 and `after <= through`; invalid query and
projection pages return `invalid_query_page`. A through bound pins the result
even if later events have committed. See [query conditions](global-ledger-query.md).

`replay_page` uses the same `(after, through]` interval in sequence order, without
a filter. The subscription owner validates replay sizes (default 256, maximum
1024), registers the subscriber and captures the current high-water mark in one
serialized writer command. History is fetched in bounded pages; committed events
above the mark are delivered live. Future cursors suppress earlier events.
A page says how far it goes, so a replay steps over reclaimed records
([ledger-observer.md](ledger-observer.md) §11.12, since 0.12.206) and live
delivery follows the mark; at any other gap the replay is refused, after the
records before it were delivered when the page has none after it.
The writer sends an append acknowledgement before live delivery, both after
commit. A reconnect can replay from its last observed sequence when a process
exits between commit and notification. Live queues are bounded (default 64);
lag reports `subscription_lagged` and removes that subscriber. Timeout, clean
closure, dropped receivers and writer failure retain distinct existing behavior.

A lag ends only that subscription (#419 SUB-LAG-1, register §1.261, since
0.12.37). `subscription_lagged` is an error, never fatal (`is_fatal()` is false),
with the value `ledger_sequence`, the event the subscriber's live queue could not
take; it preempts any replay or buffered event and stays latched on that
subscription. The writer keeps committing and every other subscriber keeps
receiving. The subscriber subscribes again from its `resume_cursor()`, the last
sequence it was delivered, and replays everything after it. A writer failure is
still fatal to every subscriber, as before.

All seven existing `ProjectionProfile` values retain their current redaction:
Cli/Concise omit payload; Ui/Normal expose public payload; Lab/Verbose normally
expose sanitized full payload, with Runtime lifecycle/provider startup using
public payload; Forensic exposes the sanitized full form. Object-key inclusion
follows the existing projector. Projection never changes stored facts or query
membership. Profiles are not extended by the SQL views below.

Scheduling outcome projection stays in the writer: it pins a ledger position,
finds the exact run's terminal, admission and lease facts with bounded uniqueness
queries, then validates their full typed identity and order. Request partitioning
cannot hide a second terminal in the same run. Scheduled settlement accepts only
policy-owned outcome semantics, rechecks persisted admission/effect/release facts,
and appends at most one execution and one completion. Repeated reconciliation
returns the established completion and publishes only newly appended events.
An interrupted multi-event continuation is recovered from facts; S0 does not
claim an atomic multi-event transaction.

The records of a settlement (0.12.193): the decision's intent, admission,
execution and completion are selected by their payload's decision, which no
column holds, so the statement parses every record of those four types it spans.
The caller gives the sequence of the decision's dispatch intent, which its
dispatch journal holds, and the selection begins there; before, it began at the
ledger's first record and took longer than the reply limit on a long history. The
records are the same: a decision has one intent and nothing of it is written
before it. The lease transfers on the run's instance begin at the lease's grant
for the same reason. A start settles every scheduled dispatch it finds open, one
after another, in that one start, and waits for the writer however long it is busy
(`ledger-observer.md` §9.1); a settlement the ledger refuses for the run's own
records leaves that dispatch unsettled and the start goes on, and any other
failure fails the start as `ledger_failure` with the ledger's own code as its
cause. An open dispatch the starts cannot settle is read again by each later
start, from its intent to the head. A root's second start (the one that seeds the
tagged records) still reads the whole dispatch history once to build the journal.

## Recovery, artifacts and forensic consumers

`GlobalLedger::open_metadata(GlobalLedgerEvidenceConfig)` returns an immutable
`GlobalLedgerMetadata` for an explicit Runtime state root. It selects the formal
SQLite or Segment reader through existing metadata. Segment uses its original
bounded snapshot scan with the supplied read budget and reports the verified
prefix and any corrupt tail. Neither path opens referenced artifact content.

SQLite (#422 LN-OFF-1, since 0.12.32; design option A) is a bounded snapshot at
one pinned point, never a whole read:

- **Opening.** The database opens read-only without the whole-file
  `quick_check` (`RuntimeDatabase::open_existing_unchecked`), and the snapshot
  holds a read-only connection of its own (`read_snapshot_connection`). In one
  short read transaction it makes the Runtime writer open's checks: the format
  and the views, the keyed meta row (head, head hash, marker `ready`, otherwise
  `ledger_candidate_not_production`), the stored rows ending at the head
  (`MAX(sequence)`), the contiguity of `1..=head` (`COUNT`, `MIN`, `MAX` through
  an index) and the newest `ledger_observer.open_verify_tail_records` records,
  each authenticated on its own with its link and artifact rows and chained to
  the head hash. A damage of that tail, the meta row or the extent is refused
  with the writer open's code and operation. In a second short read
  transaction it reads the `artifact.eviction_intent` and
  `artifact.eviction_outcome` records by type, each authenticated on its own,
  as the eviction proof set the writer keeps resident, and pins the point
  (head, head hash, marker, proofs). It reads no other record and does not
  check the migrated prefix: an older record is authenticated when a read
  reads it, and the whole-ledger check is `ledger-maintenance verify --full` (an
  explicit offline mode is LN-OFF-3). `event_count()` is the head (`1..=head`
  contiguous), `latest_sequence()` the head, `read_complete()` true,
  `corrupt_tail()` and `repair_count()` none.
- **Pages.** `project_view_page` reads the reader pool's page at the pinned
  point (`view_page_at_point`): one short read transaction that checks the
  medium against the point (`verify_published_extent`: the keyed meta row, the
  marker, a head at or past the pinned one, the pinned head's hash), selects
  through the indexes and authenticates each row it reads, with the eviction
  observations of the pinned proofs. Its read scope's source is `offline`. A
  page returns at most its request's limit (`MAX_RUNTIME_EVENT_QUERY_EVENTS`
  records at most) and `MAX_RUNTIME_EVENT_QUERY_RESPONSE_BYTES`; one cut there
  says so (`has_more`, limit `event_count` or `response_bytes`) and its cursor
  reads the rest (Alice, pending decision 115, 10-30: the UI's every read is
  bounded by its page, nothing is cut silently). A page of a root without the
  derived views reads without the time index.
- **Material.** `resolve_artifact` is one authenticated point read at the
  pinned point, its eviction proof from the pinned proof set.
- **Budgets** (no new key; the factory values of existing keys). The opening
  ends within the supplied deadline (`with_budget`, `with_deadline`; its bytes
  and events bound the opening's rows), else within
  `ledger_observer.open_timeout_ms`'s 600 000 ms from its start. Each later read
  ends within `ledger_observer.writer_reply_timeout_ms`'s 10 000 ms from its own
  start, and no later than a deadline the caller set (`set_read_deadline`) or
  passed (`resolve_artifact`). The deadline also holds inside a statement
  (`ledger_observer.read_check_vm_steps`). A page reads under its deadline
  alone and is refused whole when it passes; with
  `sqlite_page_read_budget` it reads under a work budget
  (`ledger_observer.read_budget_ms`) and answers incomplete with its cursor
  (`read_budget`), as the Runtime's pages do. Every deadline refusal is
  `ledger_read_budget_exceeded` (request error), its detail naming the bound
  and the phase (`phase=open|proofs|page|resolve`).
- **A live root** (pending decision 115, A): allowed. Every read is a short
  read transaction at the pinned head; WAL lets the writer commit meanwhile, a
  page never reads a record committed after the point, and the writer
  observation reports the live writer (`Locked`).

`GlobalLedger::open_selected(root, event_types, deadline)` returns the events of
the given types. It opens the database read-only without the whole-file
`quick_check` (`RuntimeDatabase::open_existing_unchecked`). On SQLite it
authenticates, in one read transaction, the keyed
meta row, sequence contiguity (`COUNT`, `MIN`, `MAX` equal to head, 1, head), the
head row against the meta head hash, and each selected row on its own (decode,
metadata, stored sequence, predecessor hash, tag and index columns), with its
link and artifact rows; a head of a selected type is read and checked once. It
uses `ledger_view_index_type_v1` when the derived views exist and scans
otherwise. It does not read other rows, run the retention replay or check the
migrated prefix, so it does not establish their integrity; artifacts are
Unrecorded. Its `query` refuses a query that names no selected type, names a
type it did not select, or names a view (`ledger_selection_query_unsupported`).
Segment roots are read whole.

`GlobalLedger::open_range(root, request)` (Workflow #411 A4) is the range
opening of the offline `actingledger events` page and `export --performance`.
It opens the database as `open_selected` does, without the whole-file
`quick_check`, and authenticates in one read transaction the keyed meta row,
sequence contiguity (`COUNT`, `MIN`, `MAX` equal to head, 1, head) and the head
row against the meta head hash. It then reads the rows `after < sequence <=
bound`, in chunks, until `request.matches` rows match `request.query` or the
bound is reached; the bound is `request.through_sequence`, else the head of
that transaction, and never beyond it, so a writer appending meanwhile does not
extend it. Each row is authenticated on its own as `open_selected` authenticates
its rows, and each chunk's link and artifact rows must be the ones its rows
require. With `request.eviction_proofs` it also reads, through
`ledger_view_index_type_v1` (or a scan without the derived views), the
`artifact.eviction_intent` and `artifact.eviction_outcome` rows after the last
row read and before the head, each authenticated on its own, and gives each
matching event the eviction proofs of the artifacts it references, carrying that
head, as the retention replay gives them on a valid ledger. Every reference of
an artifact precedes its eviction intent, so no earlier row can hold one. Each
eviction row must also pass the checks the replay makes on the row alone
(origin, fact, links, an intent's prefix and success); for a referenced
artifact its identity must name the reference, an intent must be the first and
an outcome must answer it once, with the replay's codes. Any refusal fails the
opening. It does not read other rows, run the retention replay or check the
migrated prefix, so it does not establish their integrity, and it does not
re-judge an eviction against the replay's state. The matching artifacts without
a proof are Unrecorded. A query with a view is refused
(`ledger_selection_query_unsupported`). `None` means the root holds no SQLite
ledger: a segment root is read whole by `open_evidence`, as before. `open`,
`chain` and `export` keep the full verification; `chain` is the full check.
Since 0.12.205 (#285 S2) they, `tail`, `repairs`, `frames` and `signatures` refuse a
database whose files are longer than 4 GiB together before they open it
(`state_database_whole_read_too_large`, "A read of the whole file" in
[runtime-database.md](runtime-database.md)); `--whole-ledger`, a flag without a
value, reads it all the same, taking the memory and the disk from a Runtime
running on the same machine. `events`, `views`, `facts` and `export --performance`
read a bounded part, know no such limit and refuse the flag.

**A report's reads** (since 0.12.205; `LedgerReportReader`, `actingd suspended`; they replace
`open_selected_within` and `open_range_within`). For a report that runs beside the Runtime and must
answer by its deadline with what it read. The opening pins one head in one read transaction: the
keyed meta row, the stored rows ending at its head, the head row against the meta head hash, the row
of the latest time, and the `ledger_index` rows the report names, each joined with its record's hash.
It does not count the rows (`COUNT`, `MIN`, `MAX`), so it does not establish
sequence contiguity, which a walk of the whole table costs; the background re-check and
`ledger-maintenance verify --full` do. A root without the derived views is refused
(`ledger_schema_incomplete`), and a segment root with it. Each further read is a short read
transaction at that head: pages of one type, newest or oldest first; records at given sequences; the
records a run or a frame links; the newest record of a type a run links; a task's dispatches below a
sequence by the run index, whose extent is read with them: an index that ends before that sequence
answers none of them (it lags the ledger, and one it lacks would be the newest), and one that does not
start at the first record says that an earlier one may be missing. Each record is authenticated on its
own, as `open_selected` authenticates its rows, and each statement is driven by an index with a key or
a sequence bound. The deadline is looked at between rows and, every `check_vm_steps` SQLite steps,
inside a statement; a read it stops keeps the pages read before it and says so, and is no error.

Only the Ledger can construct its private `LedgerEventMetadata`. It retains the
typed envelope/payload and structurally valid `ProjectedArtifactReference` values
with their original object keys. It has no conversion to `PersistedEvent` or
`VerifiedArtifactReference`. The verifying openings (the candidate writer through
`open_sqlite_candidate_with_artifact_verifier`, and `open_read_only` with a verifier for
Segment evidence) still require the ArtifactStore verifier and exact verified-reference
equality; the formal openings read no material (Workflow #375 R5a, below).

`GlobalLedgerMetadata::project_view_page(&EventQuery, ProjectionProfile,
&RuntimeEventQueryPageRequest)` and the online
`GlobalLedger::project_view_page(EventQuery, ProjectionProfile,
RuntimeEventQueryPageRequest)` share the existing neutral projector and return
`GlobalLedgerResult<RuntimeEventQueryPage>`. Online requests use one read-only
writer command forwarding to `LedgerStore::project_view_page`; append, settlement
and notification order are unchanged. The projector receives the verified full
snapshot boundary and completeness, preserves complete related-run context, then
applies the output profile. Pages report `material_read: not_requested`; source
incompleteness is separate from count/byte pagination. The snapshot also exposes
`latest_sequence`, `read_complete`, `writer_metadata`, `backend` and `corrupt_tail`
without granting material access. CLI metadata pagination uses this entry rather
than a material-verifying evidence open. #422 LN-OFF-1 (since 0.12.32): on an SQLite
root the offline snapshot's page is the reader pool's page at the snapshot's
pinned point (above, "Recovery, artifacts and forensic consumers"); its scope
source is `offline`.

SQLite page selection uses the six `ledger_view_*_v1` SQL views generated from
`LedgerView::definition()`, with indexes for type, source, module, severity
and time. Their versioned definitions are checked as one derived schema. Initial
creation, import and the existing writer's schema upgrade deploy them in one
transaction; the authenticated fact format, marker and ordered-u64 encoding stay
unchanged. Supported offline roots predating this read schema execute the same
definitions as read-only CTEs. Partial or conflicting derived definitions fail
closed. Offline opening and pagination never create schema objects.

The physical `RuntimeDatabase` owner supplies one read transaction for full
record/index/marker verification, SQL filtering, Lab links and page context. All
typed query conditions are conjoined through bindings. Diagnostic-code selection
uses the original typed payload projection from that verified snapshot. Lab's
closed request/correlation paths, directly or through the same run, share their
definition with the neutral selector; the earliest valid relation position keeps
future anchors and run links outside an older snapshot. Offline pages retain the
opened prefix hash and boundary while revalidating the current complete ledger.
An excluded corrupt row or changed prefix fails the read. A terminal online read
failure reaches subscribers and terminates the writer through its existing error
path. SQL candidate rows do not replace the full related-run recovery context or
its 1024-event bound. An empty match retains the verified global snapshot position.

Within one SQLite verification call, the private result retains the original stored
records and the metadata already constructed and structurally validated for each
record. It is returned only after all rows, relations, head and migration-marker
checks succeed. Offline and read-only query preparation consumes that metadata
after the requested prefix/hash check, retaining its per-item budget checks and
retention annotation. The original records are released before preparation uses
the metadata. #422 LN-6: a Runtime view page or artifact resolution keeps no
verified prefix of the history. In one read transaction it authenticates the keyed
meta row against the writer's head and head hash (the stored rows end at that head,
the view schema is the declared one), selects its rows through the indexes and the
view's condition (the stored view's predicate; for Lab, the anchors and the records
whose request, correlation or run the Lab relations through the page's snapshot
hold), `history_page_rows` rows per statement within `read_budget_ms`, and reads
and authenticates each row it uses on its own, the related-run recovery context
included (by the run's link, at most 1 025 rows). Artifact resolution reads the
selected record by one authenticated point read; its eviction proof comes from the
writer's resident proof set.
#422 RA-1 (since 0.12.38, register §1.266): the Runtime's artifact resolution
(`GlobalLedger::resolve_artifact`, both lookups of a material read) runs on the
writer's reader pool, never on the writer thread, as its view pages do (#422 QR-1).
It only reads: the keyed meta row and the end of the stored rows, the selected
record with its link and artifact rows, each authenticated, and the eviction proof
of its artifact. It opens no artifact file and writes nothing: no pin, lease, read
mark or access time. A reader answers it in one short read transaction on its own
read-only connection at the point the writer last published (its committed head,
head hash, marker and eviction proofs): the medium is checked against that point,
the proof comes from the published proofs, and the availability is that head, so
its answers and refusals are the writer's at that head. It carries its caller's
reply limit as a page does and is refused the same way, naming
`resolve_ledger_artifact`: `writer_response_timeout` past that limit or with the
pool's queue full, `writer_panicked` when its reader ended in it, `writer_unavailable`
of `shutdown_writer` while the pool closes; none of them is fatal. A record the
published point holds whose file retention removed meanwhile resolves without an
eviction, as of that point, and the material read then finds no file: `missing`
(`material_read_missing`), as for every missing file ([material-read.md](material-read.md));
a later resolution sees the eviction. Without a pool (a ledger without a failure
plan, or a pool whose connections did not open) or once every reader ended, the
writer resolves on its queue as before, and its failures stay what they were.
Metadata opening uses the same authenticated result; recovery and schema upgrade
continue to consume the original records. These representations belong only to
the current call and confer no artifact availability capability.

The shared SQLite row projector has a write side and a verification side. Append and
import serialize the complete stored record for canonical bytes, hash and integrity
tag; this write-side canonical form is unchanged. Verification (full and tail
recovery, read-only and forensic opens, `verify_transaction_event` and Release source
authentication) takes the stored bytes as they are: ledger integrity is the hash chain
plus the keyed integrity tag over those stored bytes, compared with the stored hash,
predecessor and tag columns. The index columns must match the decoded record (for
`verify_transaction_event`, the supplied fact). The index-column view borrows only the
original identity/type/origin/links/schema and ordered artifact fields; the same field
serializers and SQL column extraction preserve string/null handling and ordered-u64
values. Decoding stays strict and the decoded record is not re-serialized for
comparison, so an additive `serde(default)` field on a persisted contract structure
does not affect the readability of an existing ledger's rows. A Segment cutover's
imported-prefix content digest and source head digest are computed over the stored
prefix bytes (the same length-prefixed algorithm the import records over its
write-side canonical bytes) and compared only after every row, relation and the meta
row are authenticated. The cutover marker is authenticated as its stored text under
the keyed meta tag, plus strict decoding and record validation; its decoded record is
not re-encoded. A hash, tag or index-column mismatch remains a fatal
`ledger_record_mismatch`.

Segment recovery validates strict typed records, schemas, sequence continuity,
unique EventIds and payload/link/reference consistency before rebuilding indexes.
A dangling final segment tail is quarantined and repaired through the persisted
repair journal, with one recovery event; complete corruption and corruption in a
non-final segment fail closed. Existing crash-boundary and writer ownership
specifications remain authoritative for this physical backend.

The formal SQLite openings (the startup writer open, `actingd unlock-owner` and every
`ledger-maintenance` pass) read no artifact material (Workflow #375 R5a): they never
open, hash or stat a referenced file. A reference with an authenticated eviction proof
takes the proof's state, a `Failed` outcome included (`FailedEviction`); any other
reference is restored `Unrecorded`, so a missing or damaged artifact never fails
startup. Every row still carries the reference's object key, byte count and SHA-256,
so a later read checks the bytes it reads. Only the verifying openings still read
material: `open_sqlite_candidate_with_artifact_verifier` and `open_read_only` with a
verifier (Segment evidence). For them, missing verification or a mismatched/missing
artifact fails the opening, and no reference is accepted solely because its metadata
is self-consistent. `open_evidence` with `sqlite_material_per_artifact` (the forensic
export, stability and task-evidence reads, signature matching, `actinglab resource
restore`) also verifies each unevicted artifact, one at a time: a verifier `None`
leaves only that artifact `Unrecorded`, and the caller reports it. File paths, secret fields and forged metadata retain their existing
non-disclosure rules. ArtifactStore continues to own files; the ledger owns
references and verified event facts.

The #257 forensic/query/signature surfaces continue to read the original facts.
`GlobalLedgerReadOnly` opens a verified read-only prefix without writer ownership
or mutation, retaining explicit corruption/gap reporting. Its physical Segment
metadata/tail/repair observations describe that backend and must not be fabricated
for another backend. `ledger-forensics`, performance/stability exports and
[diagnostic signatures](diagnostic-signatures.md) consume their existing event
and snapshot contracts. Signature catalogs, versions, matches and retirements
are derived from ledger facts; replay creates no second fact or signature store.
S2/S5 must provide the corresponding database read-only source while preserving
portable event results and exposing backend-specific gaps accurately.

## Bounded contract corpus and evidence

`global/tests/store_contract.rs` accepts a ledger-opening function, so the same
writer assertions can run against a private candidate store. Existing named
tests remain entry points for the production Segment constructor. Their bodies
and assertions cover all query links/filters and reopened indexes, bounded pages,
exact-run outcome uniqueness, one-shot settlement, terminal writer propagation,
and paginated signature catalog/replay behavior.

The additional three-event `event_trace` accepts one already-minted draft array.
It captures full persisted facts, canonical typed records, all profile projections
and the duplicate error; it checks durable reopen equality, replay/live ordering,
pinned pages, clean close, sequence and all draft fields. S2 passes the *same*
array to Segment and SQLite on separate empty roots, compares the traces directly,
and runs the reusable assertion bodies for both. Identifiers/timestamps are not
normalized away. Recovery-generated facts additionally require their existing
identity/order/uniqueness assertions; persisted recovery corpus import must retain
the actual identities. S0's Segment run is a reference criterion, not evidence
that a SQLite differential has run.

| Existing evidence family | Criterion retained / S2 application |
| --- | --- |
| `global/tests.rs` and `tests/store_contract.rs` | Append/reopen sequence, every typed query filter, page bounds, exact-run identity, settlement/recovery protection, subscription timeout/lag/failure and signatures. Factory-based cases run unchanged for both stores. |
| `global/v2_tests.rs` | Opaque facts, typed reconstruction, profile redaction, duplicate/unknown JSON layers and artifact verification/forgery rejection. Reuse typed records and mutations with a backend-owned physical seed adapter in S2. |
| `global/recovery_tests.rs` | Prepared repair resumes; invalid journals/transitions fail; kill boundaries produce one recovery event. Retain Segment repair coverage, map the same semantic crash outcomes to the S2 database commit/recovery boundary. |
| `global/read_only_tests.rs` | Read-only bytes remain unchanged, queries match live indexes, incomplete/corrupt prefix is explicit, no writer contention. Preserve physical Segment observations and compare portable queries on both backends. |
| `ledger/tests/global_ledger_process.rs` | OS-lock ownership after process exit, crash after intent never forges outcome, append failure blocks side effects, correlation and secret absence. Keep the existing process/fixture route; no live device execution. |
| Existing scheduling, CaptureSummary, forensic and signature consumers | Reuse #95/#96 and #257 specifications unchanged for the S2 candidate; their public contracts cannot depend on store layout. |

CI executes this corpus through the existing workspace test entry. Required
format, workspace/all-target Clippy, workspace tests and native identity/Windows
gates bind the exact candidate. Local work is source editing/formatting only.
Raw first failures remain at their original CI records. No S0 real ledger import,
model/provider execution, device activity or second production writer is needed.

## Approved terminal views and frame retention

These are staged additions, with implementation and validation assigned below.
They do not change the current S0 event/profile results. Each view is a SQL view
over the one ledger; a row may belong to several. Consumers query through Runtime
host, which owns access to the database.

| View | Selected facts |
| --- | --- |
| Event stream | All events, the common base. |
| Observations and operations | Page decisions, OCR values, candidate pages, projection snapshots, input intent/commit and before/after frame references. |
| Changes | Package loading/unloading, dispatch/admission, leases, lifecycle and process state. |
| Errors | Existing Warning, Error and Fatal severities. Recovery status is derived from a failure and subsequent success in the same run, never stored as a mutable flag on the original row. |
| Health | Resource samples, stutter, clock jumps and disk capacity observations. |
| Lab | Source/session-filtered ledger facts with large debug artifacts mounted by ledger reference. |

The type lists of the Observations and Changes views are compiled into the stored
view DDL, which every open compares with its own definition
(`ledger_view_schema_mismatch`). A new event type therefore joins a type list only
together with a view schema upgrade; until then it belongs to the event stream and,
by severity and request context, to Errors and Lab. `task.selection_evaluated` is
in no type list.

Actor remains audit provenance. Sensitivity is an indexed event column; the
sending-side personal-information switch removes account/player identifiers from
outbound content. Exact view predicates and run recovery evidence are frozen with
their S4 query implementation, without interpreting unrelated success as recovery.

Text events append durably without eviction. Warning-or-higher events pin and
persist their referenced frames and a bounded preceding window in the same run;
Lab frames are pinned. Ordinary successful-operation frames may be evicted under
pressure while the ledger keeps their original hash/reference and the view reports
the registered hash with an evicted-frame state. This requires explicit retention
evidence: retention cannot silently reinterpret file loss as authorized eviction. A
missing file without an eviction proof stays `Unrecorded`; since Workflow #375 R5a no
formal opening reads material, so it no longer fails verification.

The K/T policy is retired (Workflow #382 L-5, after #375 R5d; its remnants by L-5b).
It let a failed or cancelled run's frames qualify for an eviction intent after K
later successful runs on the same InstanceId or T days. Since R5d the frame cleaner
admits no eviction intent, and the Ledger writer no longer evaluates or seals
failed-run evidence: an intent the writer builds names only its original `success`
source. Frames of failed runs follow the frame classes below. Since L-5b the
`failed_run` evidence is no member of an eviction intent and its policy type is
gone, with the actingd keys `frame_retention_failed_run_successes` and
`frame_retention_failed_run_days` (`contracts/actingd-check-config.md`).

An eviction intent names its original `success` source. A stored intent that still
carries `failed_run` evidence (sealed by the retired K/T admission) does not decode:
replay refuses that record as `corrupt_ledger_record` (location
`decode_sqlite_record` on a formal root) and the ledger does not open; no reader
accepts it (no old-version compatibility). Replay checks that every sealed source
reference resolves. Success intents retain their required original proof; no
missing historical facts are synthesized.

Startup recovery consumes sealed pending intents without changing them or
re-judging eligibility, under the same try-only material guard,
intent-before-action/outcome-after-action order and round limits. Under that
guard it re-reads the material: absent material records `recovery_absent`;
material still present with the sealed byte count and SHA-256 is removed once
under the original Intent and records `deleted` (or `failed`). Nothing is unlinked
without that verification. Disabling periodic retention leaves that startup
recovery intact.

Explicit Lab unpin uses the existing `LabRequest` event type with a closed
`ClientPayload::LabPinRelease` target (artifact ID and pin sequence/event ID).
The Host first persists that Lab/Lab request, then the sole Ledger writer resolves
the identity and validates the exact active Lab pin before appending the original
`PinReleased { identity, pin, release }` fact. For Lab pins, `release` references
that exact typed request; Explicit pins still require their original confirmed
close, and that close must follow every pin of the object. A capture with no run
and no lease closes on its epoch's latest quiescence; when that quiescence precedes
the pin, the object is kept until a later close (Workflow #332 R-san).
Warning/DirectEvidence pins remain unreleasable. A repeat returns the
original durable release; a sealed eviction intent is always rejected.

The retention index rebuilds released Lab pins, material-reference scopes, Lab
anchors and run-to-request/correlation link positions from the committed prefix.
Only an object with explicit Lab release evidence and no remaining Lab pins can
pass the historical Lab-association check. The maximum covered prefix is its
released pins' original request sequence. Later Lab anchors, material/frame uses
in a Lab-related scope, or newly linked Lab scopes restore the protection; old
release evidence cannot cover them. Missing or ambiguous coverage keeps the
material. Intent admission performs this check at the sealed Intent prefix;
later releases never supply earlier permission. These indexes have no separate
durable store. The Runtime SQLite view prefix holds an
in-memory copy advanced with its authenticated tail and discarded with it; it has
no separate durable store either.

CaptureSummary pin reasons mark evidence only: since Workflow #332 H2f no summary
pin, historical ones included, grants retention. Warning/nearest-frame evidence,
published-fact artifacts and input before-frames remain protections of eviction
admission; the unlinked-warning latch stops no frame cleanup (Alice 10-08), and since
Workflow #375 R5d the cleaner calls no eviction admission (Frame cleaner, below). The
writer's own stale-owner recovery report (`ledger.recovered`, reason `stale_owner`,
`affected_bytes` 0) is not an unlinked warning.
Releasing a Lab pin does not remove any of those protections or create close or
success evidence. Material guards, the sole eviction
admission/outcome chain and pending-intent recovery are unchanged; no material
I/O occurs in the unpin command.

Replay validates integrity, not eligibility (Workflow #332 H2f Q3). Eligibility
(Warning/nearest-frame, input-before, Lab and unlinked-warning protections, active
pins, close, success, capture summary and settlement) is decided only by the
sole Ledger writer when it admits an Explicit pin release or an eviction Intent.
An Explicit pin release is judged once, at its append; only an eviction Intent
is judged at both admission points, when the writer builds it and again at its
append before it commits. Replay (every open, every
read face and the writer's own startup) checks, after the backend's record
authentication (keyed chain authentication on SQLite roots; the legacy Segment
read-only parser, kept for forensics and migration, has none), integrity only:
the contract structure, origin and links; that the object is in
the index with the same identity and verified source, its identity anchored in
the object's first, scope-checked pin; no earlier proof; that the Intent prefix
equals its position; that every referenced source resolves in the preceding
prefix; that an outcome answers its exact Intent; and that sealed material is never used again. A reader never
rejects a root because its own eligibility rules differ from the writer's. A
missing file without an Intent and outcome is restored `Unrecorded` (Workflow #375
R5a: formal openings read no material). Recovery of
a pending Intent consumes the sealed Intent and does not re-judge eligibility.

The frame owner reuses `frame_store`'s three watermarks, near-duplicate handling and
pinning. ArtifactStore owns pin/persist/evict actions and file integrity, while the
ledger owns immutable references and the derived query result. The same design
connects #287 disk-capacity observations and the #97-P7 budget sweep (retired, Workflow #382 L-4); memory
watermarks alone do not authorize disk deletion. The S4 package must freeze the
run-window bound, pin/retention evidence and I/O failure handling before enabling
these actions. No S0 file retention or verifier behavior changes.

### Frame classes (Workflow #375 R5c)

The frame retention view classes every frame for the listing. It is
read-only and writes nothing: it is derived from the committed prefix and evaluated at
the ledger head and the caller's clock (`GlobalLedgerEvidence::frame_retention_view`,
which builds the retention index once per opening). #422 LN-7c Q: the writer has no
frame view; the cleaner, and the listing for the frames in the live frame store, take a
frame's class from the frame queries, which decide by these rules with the differences
named in "Frame cleaner" (E1 to E5). Kept folders and file names use the machine's local time, through the one
local-offset function of the ledger crate (`local_time::machine_local_offset_ms`); an
instant the system cannot convert refuses the view as a request error. It never
consults the unlinked-warning latch, the Warning ring or the K/T policy, and it adds no
persisted structure.

- **Frame.** A `capture.frame` artifact with its `PinRecorded` identity (instance,
  request, correlation, run, lease) and no eviction proof. Its time is the reference's
  `created_at_unix_ms`, the capture time.
- **Near-duplicate markers** are the existing `capture.dedup_window` records with a
  `preserved_frame_id` (material preserved). The frame store marks a persisted frame
  when its recognition is recorded, against its predecessor and against an already
  recognized successor: the same matched page, or "no page matched" on both, and a
  16x9 thumbnail similarity above 0.95 (not configurable). It never marks a frame
  labelled `initial` or `after-input`, a frame pinned at capture, a `Failed` verdict or
  a frame still `Pending`, and it marks a frame at most once, whichever of always-on
  marking and Tier1Dedup runs first. The host marks an observe capture against the
  previous observe capture of the same instance and origin (a `Lab` or an `Explicit`
  retention pin), captured less than 50 s earlier, in memory per process. A marker
  links the representative (the predecessor) and preserves the marked frame. A frame
  is **interior** when it is marked and another marker links it as the representative.
- **Error points.** A non-retention, non-`perf.*` event on a known instance (its own
  link, or its run's instance) that is a `TerminalCommitted` with outcome `Failure` at
  any severity, a run-linked event at Warning or higher, or an instance-linked event
  without a run at Error or higher. Its t is its ledger timestamp, except that a point
  on a run with no terminal in its own owner epoch, appended after that epoch ended, is
  dated at the run's last frame. A run's owner epoch ends at the first
  `runtime.started` or `runtime.takeover` after the run's first event. A run with frames
  and no terminal in its own epoch also gets an **epoch-end point**: its sequence is
  that start event, its t the run's last frame time.
- **Error window.** The frames of the point's instance captured in `[t - 30 s, t]`
  (`ERROR_WINDOW_MS`), and the frames the point's event names.
- **Settled.** The frame's entry is closed, the frame is at least 60 s old, and no run
  on its instance whose first frame is at most 30 s after it is still without a
  terminal while its epoch and its lease go on. RUN-LEASE-END: a run's lease has ended
  once the lease of its first and of its last record that link one each has a
  `lease.released` or `lease.expired` in the run's epoch, whatever its effect; a run
  without a lease link holds until its terminal or its epoch's end. A Lab debug-package
  run (`task.requested` with the action `runtime.debug_package`) commits no
  `TerminalCommitted`: its `task.completed`,
  `task.failed` or `task.cancelled` is its terminal, and it never holds back the frames of
  its instance. A run closes by its terminal, its capture summary
  and a later `Performed` release of its lease (its own, or a run-less one), or by the
  end of its owner epoch; a run-less frame closes when its capture completes. The entry
  time is the terminal's timestamp, the ending start event's timestamp when that comes
  first, or a run-less frame's capture time. An unsettled frame is `running`.
- **Exempt** (kept even when interior): a capture-summary pin other than
  `recognition_evidence`; a frame an `input.intent` names as its before frame; an
  observe frame (one no capture summary names) whose capture carries a lease, that is,
  Lab operation evidence; a frame a `fact.published` names (as an artifact, or by the
  run and frame of a resource reading's snapshot id); a frame an error point names.
  The retention pins `Explicit` and `Lab` exempt nothing. A run closed by the end of its
  epoch without a capture summary has no duplicates, and no window drops its frames.
- **Classes**, in order of precedence (switches from `actingd.config.json`, revision 4;
  settable since 0.12.197, "Frame cleaner" below):

  | Class | Test | Due |
  | --- | --- | --- |
  | Lab | an unreleased Lab pin or the index's Lab protection; with `frame_retention_dedup_lab` on, an interior, non-exempt Lab frame falls through | moved to its Lab folder at settle; deleted by people |
  | error | kept by at least one window; with `frame_retention_dedup_error` on (the default), a window drops an interior, non-exempt frame whose predecessor and successor are both in it | moved to its error folder at settle; deleted by people |
  | resource | a frame a `fact.published` with a `resource_reading:` detector names, whose snapshot id names the frame's run | 7 days after the entry time |
  | duplicate | interior and not exempt | at settle |
  | default | everything else | 1 day after the entry time |

- **Kept folder** (relative to `<state root>\kept`): `<YYYY-MM-DD>\<leaf>\<HHmmss-fff>_<object
  file name>`, in the machine's local time. An error frame belongs to the
  lowest-sequence point whose window contains it; its leaf is
  `<instance alias>-<sequence>-<code>`, dated at that point's t, where the alias is the
  one bound at the point (for an epoch-end point, at the run's last frame) and the code
  is the code of the point's own `outcome` (ledger revision 3; a `policy.dispatch_rejected`
  names its rejection's outcome), else its own `code` member, else the code of its run's
  failure terminal's outcome when that terminal precedes it, else its event type with `.` as
  `_` (an epoch-end point: `runtime_takeover` or `runtime_started`); characters outside
  `[A-Za-z0-9_-]` become `_`, and the code keeps at most 64 of them. A Lab frame's leaf
  is `lab-<instance alias>`, dated at its capture.

### Frame cleaner (Workflow #375 R5d; #422 LN-7c Q)

The cleaner always runs in actingd (Workflow #513 A1 retired its switch
`frame_retention_enabled`, `actingd-config` revision 44). It writes nothing to
the ledger: no eviction intent or outcome, no proof. It no longer calls eviction
admission, so the K/T policy, the unlinked-warning latch and the seals gate nothing;
replay of eviction records already in a ledger, and startup recovery of an intent left
without its outcome, stay. #422 LN-7c Q (`rd-1026/ln7c/final-query.md` §1, §4; Alice's
ruling 70): it decides by ledger query, and no retention state is kept anywhere: the
writer keeps no frame facts and answers no frame view.

- **Passes and rounds** (model v4.3 note). A pass starts at most every 10 minutes (the
  first at the first round after the start). At its start the cleaner's thread lists the
  live frame store (`artifacts\<shard>\artifact_<hex>.png`) and `kept\` (by the walk's
  rules of "Moved-frame reads"), hands the live listing to the writer, which keeps the
  objects of those frames and the eviction proof set only (operation
  `frame_retention_live_objects`), and opens the pass's frame query: a read-only
  connection of its own to the state database, never the writer's thread or connection.
  Each round of the performance-monitor loop (every
  `performance.monitor.sample_interval_ms`, 2 s by default) then runs the pass's statements
  as their pace allows and acts on at most 16 frames within 1 s. A listing failure
  (`ledger_io`) or a failed statement (operation `query_frame_retention`) is that round's
  error and not fatal: the next pass starts after the interval.
- **The statements** (§1.2). W, once per pass: the open runs of the current owner epoch
  (their instance and first frame time; RUN-LEASE-END: without a terminal and with their
  lease not ended, "Settled" above). L, per chunk of at most
  `ledger_observer.frame_query_chunk_frames` (256) live frames due for examination, every
  chunk at the pass start's time, the time W answered at (review F1: a later chunk's time
  would settle a frame captured in the 30 s before the pass start while a run that began
  after W, which W does not hold, still waits for it); a round's re-check of the frames it
  queued runs at the round's time. L answers each frame's class (`running`, `lab`,
  `error`, `resource`, `duplicate`, `default`) and action (`running`, `keep`,
  `keep_resource`, `move_lab`, `move_error`, `remove`, `remove_duplicate`,
  `remove_confirmed`). K, per chunk of the kept listing: `keep`,
  `remove_confirmed` or `remove_expired`. Workflow #503 FR-1 (0.12.84): W names each open
  run too, and answers the ledger head its snapshot read at; L answers each frame's own
  links too (its frame, instance, run and lease). C, once per pass after the process's
  first completed pass, before any chunk: what was recorded after the head the last
  completed pass's W read at that can end a running frame's wait or a kept frame's keep:
  the runs a terminal (`task.completed`, `task.failed`, `task.cancelled`) or a capture
  summary names, the leases a `lease.released` names, the frames a `capture.completed`
  names, the frames and runs a read confirmation names (`read_confirmed`), and whether a
  `runtime.started` or `runtime.takeover` was recorded. It reads only the records after
  that head: the type index and the frame index's sequence index, each from that head
  on, and the link row of each record found, so its steps follow what was recorded since
  the last pass, not the ledger's length. A pass that does not complete leaves the head
  where it was. Every access is pinned (`INDEXED BY`,
  `CROSS JOIN`, unary `+`, `MATERIALIZED`), so a missing index fails the statement instead
  of reading the whole history; their plans on an empty database pass the rule of §1.3
  (no scan of a ledger table, a type index only with a sequence bound, no history-wide
  index, no automatic index) and equal their golden texts
  (`crates/ledger/src/global/sqlite/frame_query/plan_*.txt`). Each statement runs in a
  read transaction of its own, and only while the frame index covers the snapshot: its
  extent is `1..=` the snapshot's head
  ([ledger-observer.md §11.7](ledger-observer.md#117-the-frame-index-ledger_frame_refs-422-ln-7c-r)).
  Otherwise the pass decides and touches nothing, and actingd prints
  `actingd frame_retention pass skipped=frame_refs_incomplete`.
- **The classes** are those of "Frame classes" above, with §6 of the design: a default
  frame is due 1 day and a resource frame 7 days after its ingestion time
  (`created_at_unix_ms`), still only once settled (E1, at most a run's length earlier than
  by the entry time); a Lab frame whose Lab pins were all released after its latest use
  stays Lab (E3); any Warning-or-higher or `task.failed` record that names the frame, by
  link, artifact row or index row, makes it error (E4); a marker counts only when it is
  first on both sides (E5).
- **The examination schedule** (§1.4) is the process's only memory and never decides a
  class. Workflow #503 FR-1 (0.12.84): a pass costs what is due; nothing a pass examined
  is examined again before its answer can have changed.
  - A frame answered `keep` is examined again 1 day, one answered `keep_resource` 7 days
    after its ingestion time; a busy one and one new to this process at the next pass.
  - A frame answered `running` is examined again when what holds it can have ended. One
    an open run of W held (an open run on its instance whose first frame is at most 30 s
    after it) is examined at the first pass whose W no longer holds it; while W holds it,
    it is not examined, whatever else was recorded. One W did not hold (its own run, lease
    or capture not closed) is examined at the first pass whose C names its run, its lease
    or its frame, or a start or a takeover.
  - A frame L gives no row (not settled at the pass start, not known to the ledger by its
    verified record and its pin, or with an eviction intent) is examined at the next pass;
    given no row again at a pass start at least 10 minutes after the first, it is unknown
    to this process (`live_unknown`) and not examined again until a restart.
  - A kept frame is examined when it is new to this process (its first listing), when it
    reaches `frame_retention_evidence_max_age_days` (the value at the pass start) after its
    ingestion time, and at the first pass whose C names a read confirmation of it or of its
    run; a busy one at the next pass. A kept file K gives no row is looked at once by a
    process. A kept file a person removed leaves the listing and is forgotten at the next
    pass start, with no statement about it.
  - Until a pass of the process completed there is no head for C: every waiting frame and
    every kept frame is examined.
  - Workflow #513 (since 0.12.197): a pass takes the two dedup switches in effect at its
    start and keeps them to its end, its re-checks included, so a change never reaches what
    a pass under way removes or moves. When they are not those of the pass before, every
    live frame kept to its decision age is examined at that pass, as after a restart, since
    its class can be another one. A frame already removed or in `kept\` is as it was.
- **Running** (Workflow #503 FR-1). A frame is `running` only while its run can still be
  running: a run of an owner epoch that ended has ended with it, and its frames follow the
  rules of ended runs, the epoch's end as the run's end ("Settled" above; W lists the open
  runs of the current owner epoch only). Within the current epoch an open run holds its
  frames and the frames of its instance captured after it; the pass's line names how many
  runs are open and the oldest of them, so a run that never ends while its lease is held
  is seen. (An open run
  holds the frames of its instance captured from 30 s before its first frame on.)
  RUN-LEASE-END: a run without a terminal whose lease ended ("Settled" above) is not
  open: it holds no other frame of its instance, and no pass's line counts it, so such a
  run holds the frames of others at most as long as its lease lives. Its own frames still
  wait for their entry to close, which without a terminal is its epoch's end (review of
  12-08, item 1: a known limit; the run is not named by the pass's line then).
- **The pace** (§1.5). Each answer carries its statement's SQLite virtual-machine steps
  (the unit is steps, not rows). A statement starts no earlier than the one before plus
  its steps at `ledger_observer.frame_query_steps_per_second` (500 000), read after each
  statement. The query's stop, the Runtime's shutdown, is watched inside every statement
  (a progress handler on the query's own connection, every
  `ledger_observer.read_check_vm_steps` steps) and interrupts the statement in progress.
- **Never a stale class.** A pass's answers only queue frames. Each round takes at most 16
  queued frames, runs L or K again for those frames only, on a fresh snapshot with the
  pass's W, and acts on that answer: a frame whose class changed is acted on by its
  current class (a frame that became Lab-protected is moved, never removed), a frame no
  longer due is scheduled by its new answer, and a frame no longer answered is examined
  at the next pass. Before it acts, it reads and authenticates the frame's own
  `artifact.verified` record, which names its object key; a moved frame's kept folder is
  named by the rules above from its owner point (one keyed statement) or, for a Lab frame,
  its capture.
- **Live frames: only the object key.** A removal or a move of a live frame acts on
  `<state root>\<object key>` and nowhere else. Nothing there means the frame is absent:
  deleted by hand, or already removed or moved.
- **Kept frames: the evidence-frame rule** (§4; Alice's rule for evidence frames, the
  14-day question answered A: there is no 14-day key). A Lab or error frame is removed at
  the next pass once an agent or a person confirmed reading it: a `client.action` of
  control `evidence_read_frame` (the frame) or `evidence_read_run` (its run) recorded at
  or after the frame's ingestion time (the Lab's `evidence mark-seen`;
  [runtime-interface.md](runtime-interface.md), `evidence confirm-read`), found by its index
  row `read_confirmed`. That holds in `kept\`
  (K's `remove_confirmed`) and for a live frame classed Lab or error (L's
  `remove_confirmed`, instead of the move). An unconfirmed kept frame is removed once
  `frame_retention_evidence_max_age_days` (15) have passed since its ingestion time (K's
  `remove_expired`); the value is taken at each pass start, so a change takes effect at
  the next pass. Opening or reading a frame is no confirmation. A kept file whose artifact
  id has no `artifact.verified` record in this ledger is never touched and counts
  `kept_unknown`. A kept frame's removal takes its use lock try-only, opens the file for
  deletion only, removes it and its lock, then removes its leaf and its date folder when
  they are empty, never recursively: a folder that is not empty, or is held, stays.
- **How large the store is** (#285 S12, since 0.12.205). The pass start's walk of the live store and its
  listing of `kept\` carry each file's size with its name, so the pass sums them as it goes and hands the
  sum with its time to the Runtime's storage reading ([capacity-admission.md](capacity-admission.md), "How
  much is stored and how long the disk lasts"). Nobody else walks the store for it.
- **Diagnostic JSON objects of ended runs** (`actingd-config` revision 50). The top-level key
  `frame_retention_diagnostic_max_age_days` (`1..=3650`, settable) has **no default
  anywhere**: while neither the configuration file names it nor an instruction sets it, the
  cleaner lists no JSON object, runs no statement about one and removes none, one whose run was
  read (below) included, as before. Each pass start takes the key before it lists anything, so a
  listing that fails leaves no earlier age in effect. Set, the pass start's one walk of the live
  store lists its JSON objects (`artifacts\<shard>\artifact_<hex>.json`, no content read) with its
  frames, whose listing stays as it is without the key; once W answered, the objects due join the objects to
  examine, and statement D (`frame_query/diagnostics.sql`, pinned and held to the plan rule
  and its golden text as W, L and K are) answers, per chunk, whether each may go. It answers
  `remove` only for an object
  that is a `diagnostic.json` with its own `artifact.verified` row and a run link, whose run
  has ended (a terminal: any for a debug package's run, else a semantic one; or a
  `runtime.started` or `runtime.takeover` after the run's first record, by L's `rw`/`ry`
  rule), whose run has no Lab use in its request or correlation scopes (L's `lab_runs`), that
  no `published_artifact` or `summary_pin` index row names, and either whose run was read or
  whose ingestion time is at least the key's days old; otherwise `keep_lab`, `keep_referenced`,
  `keep` (younger) or `running`, and no row for every other object (a manifest, a report, a
  diagnostic without a run, an object this ledger does not know), which is never touched.
  Unlike L, D does not look for an `artifact.eviction_intent`: a retention fact's identity names
  a capture frame only (its kind and frame are checked when it is written), so no intent names a
  JSON object. An object D answers `remove` is re-checked by D at the round's time, its own
  `artifact.verified` record is read and authenticated, and it is removed at its object key
  only, with its use lock, by the file handling below: a file that cannot be removed keeps
  its lock.
  - **A run that was read** (the owner's rule: what was looked at may go, what was not stays its
    days). `evidence mark-seen --run` ([runtime-interface.md](runtime-interface.md), `evidence
    confirm-read`) also says that nobody needs the run's diagnostics any more: at the next pass
    they go, younger than the key's days. **A Lab run's stay all the same**: the cleaner removes
    no diagnostic of a run in a Lab scope, confirmed or not, at any age (`keep_lab`); a
    confirmation lets go of such a run's frames only. The confirmation counts for an object only
    when it is recorded after the object's own `artifact.verified`, by the ledger's order and not
    by time: a diagnostic's ingestion time is its run's start, and a confirmation recorded while
    the run still wrote it says nothing about it. That is judged object by object. A run's main
    diagnostic is whole only as the run ends, so a confirmation recorded while the run goes on
    does not count for it; a small one the run finished before the confirmation (an effective
    configuration, a stability comparison, a recognition's own) counts as read and goes once the
    run ended. Reading a run (`run show`, `run evidence`, an export) and confirming one frame of
    it are no confirmation of the run. There is no way to take one back, so the last one who needs
    the run confirms it.
  - **When.** D examines only between passes, at the pass start's time: each round of the
    performance-monitor loop (every 2 s) between two passes is the objects' own round, which
    either removes at most 16 queued objects within 1 s (each re-checked first) or runs D once
    over the next chunk of at most `ledger_observer.frame_query_chunk_frames` (256) objects to
    examine, paced by its steps as the pass's statements are. A pass that fills its interval
    (the next pass starts as it completes) leaves no such round, and D examines nothing until
    a gap between two passes comes. Queued objects are also removed during a pass, in the room
    a round's frames leave of its 16 objects and 1 s (frames first; a backlog never holds a
    pass open).
  - **The schedule** is this process's memory: a `keep` object is examined again at its age
    (the age at that pass start) or when C names a read confirmation of its run; a `running` one
    when C names its run, a start or a takeover; both at every pass start until a pass of this
    process completed; an object with no row once more at a pass start at least 10 minutes later;
    a busy one, one a failed D did not answer, and one the re-check no longer answers or whose
    record is not found, at the next pass start; a `keep_lab` or `keep_referenced` object, a
    removed or absent one, and one whose removal failed (the key cleared and set again included)
    never again by this process.
  - **Failures.** A failed statement D or record read that is not fatal is the round's error,
    as the frames' are (`query_frame_retention`), and drops the objects' work until the next
    pass start lists again; a D that is not answered because the frame index does not cover the
    ledger drops it too, and a stopped D puts its objects back. None of them ends or voids the
    frames' pass, which goes on, completes and prints its line; a fatal error stops the Runtime
    as the frames' does.
  - Its counts go on the pass lines (below). A read of an object removed so reports it missing
    (`material_read_missing`), as for a frame deleted by hand
    ([material-read.md](material-read.md)), and the forensic export lists one removed while it
    runs under `material_missing`.
- **File handling.** The cleaner first stats the path; an absent frame costs no action
  and takes no lock. It then takes the frame's use lock
  (`artifact-use-locks\<name>.lock`) try-only and opens the file for deletion only,
  shared for deletion only, without reading or hashing it. A held lock, or os error 32
  or 33 on the open, the unlink or the rename, is **busy**: the frame is retried by the
  next pass. Any other error is **failed**: one Warning (below), and the frame stays
  until a restart. Once the frame is removed or moved, the cleaner deletes its use lock
  while it still holds it (Workflow #411 A29); a lock already gone is fine.
- **Moves.** The cleaner creates the kept folder if needed, puts the frame into its own
  kept map, renames the file, and then overwrites `kept\.moves` with its process start
  time and its move count (16 bytes). A failed rename takes the map entry out again. A
  rename that finds no folder (a leaf deleted by hand right after its creation) while
  the frame is still there creates the folder again and renames once more.
- **The offline check** (#422 LN-7c V, `final-query.md` §7 row V; opt-in).
  `ledger-maintenance verify --frame-query`, after its complete read, runs W once and L
  and K per chunk over the root's live and kept listings, every statement at one clock,
  with the configuration's dedup switches
  and the keys in effect (`frame_retention_evidence_max_age_days`,
  `ledger_observer.frame_query_chunk_frames`, `.read_check_vm_steps`; the defaults file's
  without actingd's manifest), and compares each answer with the full view of the same
  records (`classify`, the reference) under the ruled rules: E1's due times from
  `created_at_unix_ms`, and E11's evidence rule, whose confirmations it reads from the
  records themselves. For a live frame it compares the class, the ingestion time, the
  action and, for a move, the kept folder; for a kept frame the ingestion time, the run
  and the action. A frame only one side answers is a difference too, except a live frame
  not yet settled (L gives no row, the view says running) and a kept file this ledger
  does not know (neither side touches it). It does not report, and counts, a safe
  difference whose cause the records show: the query classes Lab a frame whose Lab pin
  was released (E3); classes error a resource, duplicate or default frame that a
  Warning-or-higher or `task.failed` record names by link, artifact or index row (E4);
  or does not class duplicate a frame the view does, where a second marker touches the
  frame or its neighbour's side (E5). E12 cannot arise: the check has no schedule. Any
  other difference is `ledger_index_mismatch` of `verify_frame_query` (values
  `artifact_id` and `field`, the answer's member as a JSON pointer: `/class`, `/action`,
  `/created_at_unix_ms`, `/run_id`, `/folder`, or empty for a frame one side does not
  answer; `phase=verify_frame_query`, the statement, both answers and the number of
  differences in its developer text), and the pass fails with a non-zero exit. A frame
  index that does not cover the ledger, or the deadline, fails it too
  (`ledger_index_mismatch` with `frame_refs_incomplete`, `ledger_read_budget_exceeded`).
  Without the flag `verify` runs none of this, and `verify --full` answers as its complete read alone; on a
  root that is not formal the flag is refused (`maintenance_arguments_invalid`), never
  ignored ([ledger-maintenance.md](ledger-maintenance.md)).
- **Done set.** The process remembers the live frames it removed, moved or found absent,
  and the frames whose removal or move failed, and never visits them again; a pass start
  forgets those that left their listing. A listing holds no frame removed or moved before
  the pass started, so `absent` and, in the first pass after a start,
  `rescanned_absent` count only the frames that left the store after the pass's listing.
- **Lock.** A round takes the cleaner's lock try-only and skips while `clear-kept` holds
  it.
- **Fail Loud.** One stdout line per completed pass that queued frames or after which a
  diagnostic JSON object was removed, and always for
  the first pass: `actingd frame_retention pass frames=<n> deleted=<n>
  deleted_bytes=<b> moved=<n> moved_bytes=<b> absent=<n> rescanned_absent=<n> busy=<n>
  failed=<n> kept_error=<n> kept_lab=<n> running=<n> rounds=<n> pass_ms=<ms>
  waiting=<n> open_runs=<n> oldest_open_run=<run id or none> oldest_open_age_ms=<ms>
  live_unknown=<n> kept_examined=<n> removed_confirmed=<n> removed_expired=<n>
  kept_unknown=<n> query_steps=<n> diagnostic_examined=<n> diagnostic_removed=<n>
  diagnostic_removed_bytes=<b>`; the last three count, since the last completed pass (all 0
  while the key is not set), the JSON objects statement D examined between passes (every
  listed JSON object it was asked about, a manifest, a report or one it gave no row as much as
  a diagnostic; a removal's re-check is not counted) and the diagnostic JSON objects removed,
  with their bytes; the frames' counts leave them out. A failed removal of one is the
  frames' Warning `frame_retention_remove_failed` (`artifact_id`, `io_kind`, `os_error`), and
  a lock left after it `frame_retention_lock_remove_failed`, each once per object per
  process; no code is new. `frames` counts the frames the pass queued, live and
  kept; `deleted` the removals of both; `kept_error` and `kept_lab` the live error and Lab
  frames its answers move, `running` the live frames answered running in this pass;
  Workflow #503 FR-1 (0.12.84): `waiting` the live frames answered running before that
  this pass did not examine (nothing that can end their wait happened), `open_runs` the
  open runs of the current owner epoch W answered, `oldest_open_run` the one whose first
  frame is the oldest (`none` without one) and `oldest_open_age_ms` how long before the
  pass start that frame was captured (0 without one), `live_unknown` the live frames this
  pass found unknown (examined no more by the process); `kept_examined` the kept
  frames K examined; `removed_confirmed` the evidence frames removed as confirmed, live
  and kept; `removed_expired` the kept frames removed at their maximum age;
  `kept_unknown` as above, each kept file at the one look the process gives it;
  `query_steps` the steps of the pass's statements. A pass
  without a complete frame index prints the `skipped` line above instead. A failed
  removal or move appends one Warning `runtime.failed` with system
  links, once per object per process, whose detail carries `host_code=`
  `frame_retention_remove_failed` (`artifact_id`, `io_kind`, `os_error`; for a kept frame,
  or its folder that could not be removed, `entry` too) or
  `frame_retention_move_failed` (adds `entry`, the kept folder relative to the state
  root). A move whose counter `kept\.moves` could not be written counts as moved and is
  reported once per process by its own code, `frame_retention_counter_failed` (`entry`,
  `io_kind`, `os_error`). A removed or moved frame whose use lock could not be deleted
  counts as removed or moved, and its lock is reported once per object per process by its
  own code, `frame_retention_lock_remove_failed` (`artifact_id`, `io_kind`, `os_error`; for a
  removed kept frame, `entry` too); the lock stays. Only a fatal ledger error, including a
  failed append of such a Warning and a record that fails its authentication, stops the
  Runtime; a failed statement of the query never does, nor does a held file. Workflow #285 (since
  0.12.206): a line ends in ` held=<n> held_now=<n>` when a ledger hold has to do with it: the files
  (live and kept frames, diagnostic JSON objects) whose removal came due since the last completed pass
  and that a hold kept, and all that the holds keep so now. A pass that found one prints its line.
- **Ledger holds** (Workflow #285, since 0.12.206; the next section). Right before each of its three
  removals, of a live frame, of a kept frame and of a diagnostic JSON object, the cleaner asks the
  ledger holds, and leaves the file where one covers it. A move into `kept\` goes on, and the hold keeps
  the frame there.

### Ledger holds

Workflow #285 (since 0.12.206; `runtime-client` 56). A person marks what is still needed, and nothing that
removes by age removes it while the mark is there: the frame cleaner today, whatever else reclaims the
ledger or its files later by the same list.

- **A hold** keeps one run, or what was recorded from one time to another (both included) of one
  application or of every one. It has a name (1 to 48 of `a-z`, `0-9`, `_`, `.`, `-`; no two the same), a
  reason (1 to 200 characters), who made it (the word the Lab's connection declared, else the channel;
  never given by the caller who makes one) and when. An import alone keeps the two as its file says them:
  they are those of whoever made the hold first.
- **Where.** The holds are the rows of the runtime fact `host.ledger_holds`
  ([runtime-fact-store.md](runtime-fact-store.md)), the only place; they outlive a restart. There are at
  most `storage.ledger_holds.max_holds` (`1..=256`, 256 by default, which is what one fact carries;
  [runtime-config.md](runtime-config.md), "The `storage` section").
- **A time's sequences.** A range is stored with the ledger's sequences of its time beside the two times,
  found when it is made by halving the sequences, one record read at a time by its sequence (some
  twenty-odd reads on any ledger), never by the time index, and taken
  `storage.ledger_holds.widen_records` records wider at each end (`0..=1000000`, 4096 by default), since
  neighbouring records' times may step back a little. A range that is not recorded is refused
  (`ledger_hold_range_unrecorded`), and `hold_range_problem` says what of it: it ends later than the
  Runtime's clock (`not_over`) or before the first record (`before_first_record`), no record lies in it
  (`no_record`: one record is the last before its start and the last before its end), or an exported one
  begins after the ledger's last record (`after_head`). So is a run the ledger has no record of.
- **What a hold covers.** Of a run, what is of that run. Of a range, what lies in it by its sequence or by
  its time, and every run whose records touch its sequences, whole; only what is of its application where
  it names one. What is not known of something counts as covered: a file whose application nobody can
  tell is any application's.
- **The cleaner.** It reads the list from memory at each of its rounds, a few seconds apart, when it
  changed, so a hold is in effect from the next round on and brings nothing back that was removed before.
  A round takes the list before it removes anything, the first round after a start too. A file it left is
  not asked about again until a hold is let go; then it goes by the cleaner's rules, at the next pass. The
  records of a run are read for one file of it: once a hold is found to keep the run whole, its other
  files are left as they are examined. How many files the holds keep whose removal is due, as the cleaner
  has found them since the start, is `held_now` of its line and `held_files` of `LedgerHoldView`.
- **Letting one go cannot be undone.** What its age had passed meanwhile the next pass removes, which
  begins some ten minutes later at most, and the same hold made again brings nothing back. An import only
  adds holds.
- **Going back to a Runtime before 0.12.206 puts the holds out of effect.** That Runtime does not know
  them, and its cleaner's first pass removes what they kept past its age. Copy what is still needed out of
  the state root before going back.
- **What cannot be read** stops neither the cleaner nor the other holds. A row that does not read whole
  (another build wrote it) keeps the run, or the range, it names as far as it reads, and nothing where it
  names neither; a change of the list leaves the row as it is, and a release of its name takes it away. A
  value that is no list of rows, which no build writes, leaves the holds the cleaner read last in effect;
  right after a start there are none. Either is one Warning `ledger_hold_rows_unread` (`fact_key`,
  `count`) for each record read, in the daemon's log and in the ledger, there a
  `runtime.lifecycle_observed` of the phase `device_state_observed` and no `runtime.failed`: one of no
  instance would end every fact that lists that type in its `invalidate_on`. Everything no hold covers is
  removed as ever. A run whose records cannot be read at that moment, which only a range asks for, leaves
  that one file to the next pass, and so does the own record of a kept frame of no run, which only a range
  of one application asks for; the failure is the round's error.
- **Changing them.** `LedgerHold` makes one, releases one or takes in an exported list, and
  `LedgerHoldView` reads them ([runtime-interface.md](runtime-interface.md), "Ledger hold request kinds").

### Moved-frame reads (Workflow #375 R5d)

Every material read goes through `open_projected_stream` (Runtime material reads,
failure comparison, evidence export, planning, signatures, `actingledger`, `actinglab
resource restore`, `ledger-maintenance restore`). When nothing is at the object key, it
looks the artifact id up in a per-process map of the kept folders, so every process
resolves alike.

- **Ids.** A kept file is `<HHmmss-fff>_artifact_<hex>.png`; its artifact id is the text
  after the first `_`, without `.png`. Only `artifact_<hex>.png` objects are looked up.
- **The map** is keyed by the canonical state root. A cached path that is gone (a leaf
  deleted, renamed or copied by hand) is dropped and the read counts as a miss; a frame
  in no kept folder is `artifact_read_failed` with `NotFound`, which readers report as
  missing (R5b).
- **When a miss walks.** The first miss in a process walks `kept\`. Later misses walk
  again when `kept\.moves` differs from the value read just before the last walk (an
  absent file reads as empty), or at most once per 60 s for changes by hand. actingd,
  the only mover, puts its own moves into its map before each rename, so it never misses
  them; misses of deleted frames with no move cause no walk.
- **The walk** lists the date folders and their leaves below `kept\`, and the files in
  each leaf, reading no file contents and never following a reparse point. `kept\`
  absent is an empty map. An entry that vanishes or is delete-pending (os error 303)
  during the walk, and a file where a folder is expected (`.moves`, `desktop.ini`), are
  skipped; a name that does not end in `_artifact_<hex>.png` is ignored. A `kept\` that
  is itself a reparse point (a junction to another drive, say), and any other listing
  error, fail the read with `artifact_kept_walk_failed` (`entry`, `io_kind`, `os_error`;
  model v4.3 note), and the previous map stays: `kept\` must stay a plain folder on the
  state root's volume. Each walk replaces the map whole, and one root has one walk at a
  time: a reader that misses meanwhile waits and uses that walk's map, unless
  `kept\.moves` changed since that walk began, when it walks again.
- **A read during a move.** The cleaner holds the frame for a moment; a reader then gets
  os error 32 or 33, or a held use lock, not `NotFound`. The whole open, the object key
  and then the lookup, is retried up to 3 times 20 ms apart.
- **Restore.** `ArtifactReader::resolved_relative_path()` names the file a reader
  opened. `restore_recovery_reference` writes a frame found in the source's `kept\` at
  the same `kept\` path in the target, verifies it there with the published file's
  bytes, and puts it into the target's map.

### Frame listing (Workflow #375 R5e)

`actingledger --state-root <root> frames [--class lab|error|resource|duplicate|default|due|running|all]
[--before <YYYY-MM-DD>] [--instance <id>] [--run <id>] [--error-sequence <n>] [--paths]
[--whole-ledger]` lists the frames read-only. It reads the whole ledger, one over 4 GiB only with
`--whole-ledger` (#285 S2), and no material, takes the switches from the latest
`config.parameters.top_level` runtime fact, which actingd writes at each start, and evaluates the
frame classes above at the tool's clock, so it classes as the running actingd does. It stats only
the frames it prints, then walks `kept\` for the folder sizes by the walk's rules above (`.moves` skipped); a frame moved
between the two is found by the walk, and a frame found in both places counts
`in_folder`. It writes nothing and reads no file contents.

- **Selection.** `--class` defaults to `all`, every settled class (never `running`);
  `due` is every duplicate, default and resource frame whose due time has come. `--before`
  keeps frames captured before the date's local midnight, and the output repeats that
  bound in UTC ms (`before_unix_ms`). `--instance` and `--run` keep that instance's or
  run's frames. `--error-sequence` keeps the frames of that error point's window; a
  sequence that names no error point is refused.
- **Output** (`{"command":"frames","data":{…}}`, one JSON object): `through_sequence`,
  `evaluated_at_unix_ms`, `switches` (`dedup_error`, `dedup_lab`; Workflow #513 A1 took out
  `retention_enabled` with the retired switch, and the listing reads past that switch's row in a
  fact an earlier actingd wrote);
  `totals` per class (`lab`, `error`, `resource`, `duplicate`, `default`): `frames`,
  `bytes`, and `due_now` (what the next sweep deletes), `to_move` (a Lab or error frame
  still at its object key), `in_folder` (found in `kept\` by the walk, whatever its class
  is now) and `absent` (in neither place), each as `frames` and `bytes`; `running` has
  counts only. `folders[]`, one per kept leaf the walk found or the index places frames
  in: `path` (`kept/<date>/<leaf>`), `date`, `leaf`, `present` (from the walk), `placed`
  (frames the index places there) and `error_points` (its owner, then any later points
  whose windows hold its error frames). `error_points[]` (with `--class error` or
  `--error-sequence`): each point with its `window` and `kept` frames and the `folders`
  holding them. Every point has its `sequence`, `event_type`, `code`, `at_unix_ms`,
  `run_id` and the run's `package_label` and `task_label`. `cleared[]`: every
  `runtime.fact_recorded` event with key `host.kept_folder_cleared` (`sequence`,
  `folder`, `cleared_at_unix_ms`), not only the latest fact. `non_frame`: the
  `artifacts` and `bytes` of artifacts that are not capture frames. `paths[]` (with
  `--paths`): each selected settled frame's `path` (`kept/…` when the walk found it, else
  its object key) and `class`; running frames have no path.
- **#422 LN-7c Q: the cleaner's statements.** The classes and due times of the frames in
  the live frame store are statement L's answers (W, then L per chunk of
  `ledger_observer.frame_query_chunk_frames`'s default, on a read-only connection of the
  listing's own that looks at its stop every `ledger_observer.read_check_vm_steps`'s
  default), so the listing classes as the cleaner does; a frame no longer in the store keeps
  the view's class. `evidence` holds statement K's answers over the kept listing, with
  `frame_retention_evidence_max_age_days` from the same `config.parameters.top_level` fact
  (its default when the fact does not name it). The defaults are read from actingd's
  defaults file `actingd.defaults.json`, embedded as the key table embeds it (review F4);
  one it does not name is `frame_switches_unavailable`:
  `max_age_days`; `kept_staying`, `kept_remove_confirmed`, `kept_remove_expired` and
  `kept_unknown` (kept files this ledger has no `artifact.verified` record of), each as
  `frames` and `bytes`; `live_remove_confirmed` (live Lab and error frames the next pass
  removes instead of moving them); and `confirmed[]`, each confirmed evidence frame, kept or
  live, with its `path`, `artifact_id`, `captured_at_unix_ms` and `confirmed_by {actor,
  source, surface, client, at_unix_ms, sequence}`: the first confirmation at or after its
  ingestion time, `client` being the identity card declared in its correlation (absent
  when none was).
- **Refusals.** Usage errors are `invalid_arguments`. A ledger without the two dedup
  switches in its latest `config.parameters.top_level` fact is
  `frame_switches_unavailable`; a frame file that cannot be stat'ed for a reason other
  than its absence is `frame_stat_failed`; a `host.kept_folder_cleared` fact that is not
  one row with `folder` and `cleared_at_unix_ms` is `kept_folder_cleared_record_invalid`;
  an unreadable clock or local offset is `artifact_retention_clock_failed`; a failed walk
  relays `artifact_kept_walk_failed`; a frame index that does not cover the ledger is
  `ledger_index_mismatch` (#422 LN-7c Q: the cleaner would decide nothing either). The
  operation is `list_frames`.

## S1–S5 ownership and acceptance map

The S1 physical owner and preserved state assembly are described in
[Runtime database owner](runtime-database.md).

The source-tree package reference of #288 was retired with the package reference type itself
(Workflow #336 PKG-S5): a package is identified by its `package_id` and found by its path, and
no ledger record names a package reference. S0 preserves current
package facts and artifact references for the storage comparison. Parallel policy
time/window work (#267) and parser-owner relocation (#288) retain their own
owners; the six SQL views remain assigned to the stages below.

| Stage | Concrete boundary and remaining proof |
| --- | --- |
| S1 | Extract `RuntimeDatabase` as the physical SQLite/path/connection-mutex/key/tag owner, including existing startup and schema-version checks. RuntimeState supplies its schema and retains business transactions and behavior; the database owner has no business-crate dependencies. Database backup/restore and general schema upgrades belong to S3/S5. |
| S2 | Add private candidate `SqliteLedgerStore` through the same writer. Store canonical records, indexed event columns/links/artifact order, sequence and integrity metadata in one append transaction. Verify canonical hashes, chain/head and index consistency; run actual same-input differential and crash/verification matrix. Production stays on Segment until cutover. Prepare sensitivity columns and the schema needed by the terminal views. |
| S3 | Freeze the real migration object separately. Stop its owner, back up both stores, verify segments/artifacts, transactionally import unchanged identities/sequences/timestamps, compare results, then publish one atomic cutover marker. Prove interrupted import/reentry and backup/restore. No live dual write. Once SQLite contains new events, recovery uses SQLite backup/restore; never automatically restart the old writer. |
| S4 | Runtime-owned coordination makes database-internal catalog/release/state/projection changes and their ledger facts one transaction. Implement the six host-query views, sending-side filtering and derived run recovery status; connect frame pins/persistence, disk capacity and retention with explicit owner evidence. External effects keep intent-before-act/outcome-after-act. |
| S5 | Retire the production Segment writer and physical-layout dependencies, retain a bounded legacy importer, complete read-only database forensics and maintenance/backup/restore entry points. |

The complete acceptance matrix is retained by stage, with no S0 claim of future
proof: (1–2) identical facts and every original field, (3) query/page/projection/
scheduling equality, (4) gap-free nonduplicating replay/live and (5) exact-run/
CaptureSummary equality belong to S2; (6) verifier failure closes startup and
(9–10) commit-before-notify replay plus tamper/missing rows/duplicate sequence or
EventId/bad chain/bad link index rejection belong to S2 and cutover verification;
(7–8) interrupted import and zero old writes, and (13) dry-run/backup/restore
position/hash/projection/reference equality belong to S3/S5; (11) database-internal
crash atomicity belongs to S4; (12) external intent/outcome ordering and (14) no
consumer SQL write path apply throughout; (15) production independence from
Segment layout, excluding the importer, completes in S5.

After the approved differential is complete, add no tests or tooling. The
retirement plan inventories the existing corpus, backend fixtures, process
harnesses, guards and CI entries, associates each with the proof above and its
owner's typed module probe, then proposes exact retirements and CI changes in the
assigned stage. Duplicate ordinary evidence can retire only after its replacement
is established. Invariants, fail-closed cases, original failures and historical
evidence remain protected. This plan authorizes no deletion or CI gate removal.


## Catalog SQL transactions

The existing GlobalLedger writer accepts one sanitized catalog outcome or State migration
fact together with bounded, typed Runtime State work. The SQLite owner lends its exact
Immediate transaction to that work; a different database owner or unsupported backend
is rejected. State work cannot publish caches, call Host/GlobalLedger, or commit itself.
The independently durable catalog intent remains unchanged. Event rows, links, meta/tag
and the reserved `policy.catalog.active` document/history (plus its migration row when
applicable) commit once before Ledger indexes/statistics, ack/live and policy caches move.

A State/CAS error is returned as business rejection only after confirmed rollback. The
caller records the original failure fact while preserving Request/Fatal identity. Failed
rollback, uncertain COMMIT and incomplete post-commit publication stop the affected writer
or Host; they never claim NotPerformed or resend the successful operation. Commit readback
uses the same event position with ordered-u64-v1 encoding, exact event/link/artifact/meta
rows and State document/history/migration comparisons. Connection acquisition is nonblocking;
scans use the existing query row ceiling, 2 MiB and a checked two-second deadline, preserving
the database owner's native SQLite busy timeout. Unavailable, expired or conflicting evidence
remains Unknown. State's positive integer position encoding and integrity tags are unchanged.

Only the catalog owner writes the reserved key. Generic State document write, migration
and rollback APIs reject it with a Request error. Startup and historical catalog reads use
one ordered fold of matched intent/outcome and validated migration facts. Current State
must equal the latest effective source, including catalog identity/version and verified
material; an older matching hash is insufficient. File publication/removal, Provider,
device effects and capacity sampling remain outside the SQL transaction. The original
performance monitor and Business/Drain admission retain their own committed-fact boundary.

## Release source references

Release State persists a versioned `ReleaseLedgerSourceReference` containing the original
event identity, sequence and `record_sha256`, the record hash of the authenticated stored
row. `capture_release_source_reference` checks the opaque fact against that row in the
same borrowed RuntimeDatabase transaction and takes the row's stored hash; it does not
re-serialize the fact. Deserialization confers no fact authority. Each later
`verify_release_source_reference` checks the original record, native typed metadata,
canonical hash/tag, predecessor, indexed fields, links and ordered artifact metadata in
the caller's transaction. The returned opaque relationship exposes the original origin,
links and typed payload, with no material access capability. Only ReleaseStaged,
ReleaseActivated, ReleaseRolledBack and StateMigrated for `release.legacy.baseline` are
eligible; the Release owner checks the corresponding manifest, transition or migration.

`read_release_baseline_source` returns absence or one exact baseline source as of the
authenticated head (Workflow #422 LN-DIAG; LEAN-L model §3.2 step 5 X4 and §6, Alice
10-24 #422 ruling 57). The keyed meta row names the head; the newest stored row must be at
it and is authenticated with its predecessor against the head hash. The candidates are the
`state.migrated` records, selected through the event-type index in pages of at most 256
original records, each authenticated on its own (canonical record and hash, keyed tag,
predecessor link, indexed columns, links and ordered artifacts); duplicate boundaries are
reported with both original locators. The read does not grow with the history: a record it
does not select is not read here, and its damage is found by the open's verification, by
`ledger-maintenance verify --full` and, once the open verifies only its tail, by the scrub. It runs
in the start's `runtime_state` step and inside the boundary's joint append, where the whole
chain read it replaced took about 87 s each at a million records. No new fact is written. A standalone State database can
return absence only with format zero and no Ledger tables or other Ledger schema objects;
partial schema, existing format/metadata declarations and invalid rows fail. A persisted
locator always fails when its Ledger storage is absent. State also checks all its own
boundary/source/migration records before permitting first capture.

These synchronous interfaces borrow the existing transaction and neither acquire a new
connection nor wait for the writer, read artifact bytes, publish an event or commit.
Their module verification does not replace the complete Release consumer's recovery,
atomicity and required CI evidence.

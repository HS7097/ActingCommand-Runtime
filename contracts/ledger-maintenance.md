# Ledger maintenance and cutover

RuntimeHost owns one `Arc<RuntimeDatabase>` for State and GlobalLedger. Startup
acquires OwnerGuard, validates State/ArtifactStore, classifies the formal Ledger
by its keyed metadata row alone without reading history, then opens the one
SQLite writer, which authenticates the keyed metadata, the end of the stored rows
and the newest `ledger_observer.open_verify_tail_records` records (#422 LN-8). That
open must finish within the held maintenance operation deadline. It reads no artifact material (Workflow #375 R5a). Startup then assembles Provider and the
remaining Runtime.
Existing roots without a formal marker require explicit maintenance. An empty
root initializes formal schema and metadata atomically. Candidate, partial,
invalid or unauthenticated metadata never enables a production writer.

Segment construction, append, rotation and repair writes compile only in Ledger's
own physical specifications. Production retains the Legacy read-only parser,
repair journal and quarantine verification used by maintenance and forensic
consumers. The shared ownership and lock metadata remain part of the SQLite
writer; retiring Segment writes does not remove those files or read capabilities.

## Offline entry

`actingd ledger-maintenance` reads the normal configuration only for state root,
fingerprint salt, (#422 LN-7c V, used only by `verify --frame-query`) the two frame
retention dedup switches, at their defaults when the file names neither, and (#422
LN-VERIFY, used only by `verify` without flags) `ledger_observer.open_verify_tail_records`,
at its default when the file does not name it; a value that key does not take is
`maintenance_config_invalid`. It does not assemble Provider, policy, IPC or devices.
All operations acquire the existing OwnerGuard and Ledger OS locks; unresolved
resource ownership refuses maintenance. The canonical Ledger lock remains
`ledger/writer.lock`; a present candidate `writer.lock` is also held and must
have a provably closed owner.

Workflow #453 S11 (since 0.12.60, [state-root-installation.md](state-root-installation.md)): when
the directory of `--config` holds the installer's own `install\state.json`, every pass (`dry-run`,
`import`, `backup`, `restore`, `usage`, `archive-plan`, `reclaim-plan` and `reclaim-build` of a stopped root, `reclaim-swap`, `reclaim-undo`, `reclaim-restore` and `verify`, with or without `--full` and `--frame-query`) first
reads the state root's installation record as a start does, before it takes the owner: every pass
takes the owner and so writes to the state root (the owner journal's open and close records),
`verify` without flags included. Another installation's record, or a record while the
installation has no identity file, is `state_root_installation_mismatch`, a record or identity
file it cannot read `state_root_installation_record_invalid`, each with `activated` `false` and
nothing written, the owner journal included. It never mints an identity and never writes a
record. A pass started from another directory reads neither file.

```text
actingd ledger-maintenance backup --config runtime.json --backup frozen-backup
actingd ledger-maintenance dry-run --config runtime.json --backup frozen-backup
actingd ledger-maintenance import --config runtime.json --backup frozen-backup
actingd ledger-maintenance verify --config runtime.json [--full] [--frame-query]
actingd ledger-maintenance verify --config runtime.json --structure
actingd ledger-maintenance usage --config runtime.json
actingd ledger-maintenance archive-plan --config runtime.json --after <u64> --through <u64>
actingd ledger-maintenance reclaim-plan --config runtime.json --request request.json
actingd ledger-maintenance reclaim-build --config runtime.json --request request.json
actingd ledger-maintenance reclaim-swap --config runtime.json --request request.json
actingd ledger-maintenance reclaim-undo --config runtime.json --request request.json
actingd ledger-maintenance reclaim-restore --config runtime.json --request request.json
actingd ledger-maintenance restore --config runtime.json --backup frozen-backup --target restored-root
```

`usage`, `archive-plan` and the five commands of the reclaim accept only their options shown above, each
exactly once.
Extra flags are `maintenance_option_invalid`;
the following flag rules apply to the other operations.

`--full` (#422 LN-VERIFY, since 0.12.36, a flag without a value) makes `verify` of a formal
root the complete read of every record ("`verify` of a formal root" below). It is never
ignored: any operation other than `verify` refuses it with `maintenance_arguments_invalid`
before the root is touched; a root that is not formal has one read, with or without it. Since
0.12.205 a formal root whose database files are longer than 4 GiB together is refused before the
read, and `--structure` is the check for it ("On a large ledger" below).

`--frame-query` (#422 LN-7c V, a flag without a value) implies `--full` and adds the frame
query check described under the limits below. It is never ignored: any operation other than
`verify` refuses it with `maintenance_arguments_invalid` before the root is touched, and
`verify` refuses it the same way on a root that is not formal (a Segment or candidate root),
where the check cannot run. Without it `verify --full` is exactly the complete read it was
before the check existed. The installer (the Lab's rescue module) and `acsetup` pass neither flag.

`--structure` (since 0.12.195, a flag without a value) makes `verify` the structure check of the
whole file alone, without a time limit ("The structure of the whole file" below). Any operation
other than `verify` refuses it, and so does `verify` with `--full` or `--frame-query` beside it,
with `maintenance_arguments_invalid` before the root is touched.

Relative destinations resolve against the process working directory before
validation, creation and sync. Backup paths must be disjoint from the source and
must not already exist.
Import and dry-run explicitly reuse a completed, frozen pre-cutover backup.
Restore creates a new empty stopped root; `--artifact-root` optionally supplies
the original external artifact bytes.

Every exit prints one stdout line, the v2 report
`actingcommand.ledger-maintenance.v2` (Workflow #378 A6a): `{schema_version,
outcome, …}`, where `outcome` is the full `actingcommand.outcome.v1` envelope
(only its registered names with `ACTINGCOMMAND_DETAIL=codes`). A completed pass
is `ledger_maintenance_completed` (success) with the receipt's members: `status`,
its precise operation result (`verified-sqlite-bounded`, `verified-sqlite`,
`verified-segment`, `verified-structure`, `backed-up`, `dry-run`, `imported`, `already-imported` or
`restored`), `ledger`,
`backup_id`, `warnings` and `activated: false`; `verify --structure` has `status` and `activated`
alone. `usage` and `archive-plan` have the separate measurements below. A failed pass is
`{schema_version, outcome, activated: false}`: the outcome keeps the failure's
original code with its `operation` when that is a registered location, an OS error of a
maintenance step as a
`foreign_os_error` link, each failed cleanup as a `cleanup` link and each
maintenance warning as a `note` link. v1's `status: "failed"` and
`error {code, operation, cause, cleanup, warnings}` are gone. An argument or
configuration refusal (for example `maintenance_usage_invalid`,
`maintenance_config_missing`, `maintenance_config_invalid`) prints its outcome
alone. A failure also writes its developer line `<LEVEL> actingd: <code> <text>`
on stderr, whose text keeps the English cause (SQL detail included), and the
process exits by the outcome's category: `0` on success, `1` for an error, `2`
for a fatal failure.

## Capacity of a stopped formal root

`usage --config <config>` (#285 D2a) runs under the normal installation check, owner and
ledger locks, and the default maintenance deadline. The ledger writer must be closed. This
pass opens existing storage read-only, never creates a key, and refuses a missing, candidate
or unauthenticated ledger. The owner journal still records the open and close. Its v2 success
report has `status: "usage-sqlite"`, `activated: false` and two objects:

- `database`: `main_file_bytes` and `wal_file_bytes` are separate file lengths **before** the
  SQLite open. A missing WAL is `null`; an empty one is `0`. An unsafe or unreadable entry
  fails the pass. The logical database is `page_count × page_size_bytes` (`logical_bytes`),
  including `freelist_count` whole reusable pages (`reusable_page_bytes`). The remainder,
  `non_freelist_bytes`, includes indexes, headers and unused space inside pages. Do not add
  the WAL to the logical size: the page view already includes committed changes.
  `exceeds_default_backup_page_limit` and `exceeds_max_backup_page_limit` compare **all**
  logical pages, including free pages, with `backup_default_max_bytes` (512 MiB) and
  `backup_max_allowed_bytes` (4 GiB) respectively. Equality does not exceed a limit.
- `ledger.head_sequence` is the sequence in the authenticated metadata, not a row count.
  `ledger.canonical_record_sample` reports the newest at most 64 records (`limit`) by primary
  key, the inclusive `first_sequence` and `last_sequence`, `sample_count` and the sum of
  their BLOB lengths (`sample_bytes`). An empty ledger has null endpoints and zero count
  and bytes. A missing sampled row, invalid length or read failure refuses the pass, with
  no partial figures; a reclaimed record ([ledger-observer.md](ledger-observer.md) §11.12) is
  only left out of the count and the sum. No record contents, identities, keys or paths are reported; failures
  keep registered names and links only, including on the developer line.

This does not verify history or measure all record bytes. It inventories no materials,
checks no restore target and makes no backup. A page limit not exceeded says nothing about
the other limits, available space, integrity, migration or recoverability.

## Measuring one ledger segment in memory

`archive-plan` (#285 D2c) measures only the requested `(after, through]` interval of an
existing, stopped formal ledger. Both endpoints are unsigned decimal sequence numbers.
For example, `--after 100 --through 120` selects records 101 through 120. An empty or reversed
range or one longer than 4,096 records is `maintenance_arguments_invalid`. A range past
the authenticated head is `ledger_prefix_beyond_head`. There is no truncation, sampling,
automatic retry or output path.

The installation check and both maintenance locks are the same as for `usage`. The default
120-second deadline covers reading, compression and comparison. In one read-only snapshot
the reader authenticates the formal head and checks the requested lengths before fetching
the record BLOBs. Their combined limit is 8 MiB. The dedicated connection also caps SQLite
value and row length at 16 MiB and the reader charges at most 32 MiB across the SQL values
it reads, including projections and relations. Lower existing limits still apply. These
are admission bounds, not measurements of memory or disk traffic. Chunks share that
snapshot, deadline and budget, carrying the preceding record's verified hash forward. Each record's
id must resolve through the unique index to its own sequence. The reader authenticates the
stored bytes, order, chain, link rows and ordered artifact references, not attachment content.
From sequence 1 the chain starts at its origin; otherwise the stored hash at `after` is
the anchor, not a verified prefix. If `through` is the head, the last hash must match it.

Only for the complete nonempty interval `(0, head]`, the reader also rejects event, link
or artifact rows outside that sequence range. On an imported ledger it checks the migration
marker against the exact stored prefix bytes, their last record hash and the completion
event. A partial request never extends its interval to do this. These checks do not replay
retention or verify derived indexes or State.

The private in-memory frame holds an eight-byte versioned signature, a 32-bit count and,
for each record, its 64-bit sequence, 32-bit length and exact stored bytes. The integers are
little endian. A single ZIP member uses Deflate. The container buffer is capped at the
framed length plus 64 KiB. The pass must finish the container, read it back, compare
every sequence, length and byte and check the exact end. A codec or comparison
failure is `maintenance_archive_failed`; a failed pass reports no partial measurements.
Only registered error names and cause links are shown, including on the developer line.

On success `status` is `archive-plan-sqlite`. The v2 report gives `after`, `through`,
`head_sequence`, `chain_anchor` (`genesis` or `stored-predecessor`), `record_count`,
`raw_bytes` (stored BLOBs), `framed_bytes` (including their framing) and `archive_bytes`
(including the ZIP container). Only `round_trip_verified` is true; `whole_ledger_verified`,
`backup_created` and `activated` are false even for a range spanning the entire sequence.
These sizes exclude the database's other columns, indexes, State and external materials.
The pass writes no archive or progress record. The normal owner journal and SQLite's own
WAL and shared-memory sidecar behavior still apply. This is neither a persistent format nor
evidence that the source can be replaced, recovered or removed.

## `verify` of a formal root (#422 LN-VERIFY, since 0.12.36)

**The default**, `verify --config <config>`, reports `verified-sqlite-bounded`. It does what the
start's ledger open does to authenticate the ledger, through the same code
(`verify_open_tail`, [ledger-store.md](ledger-store.md#open-ownership-and-append-durability)), so
the two cannot drift, on a read-only connection without the whole-file `quick_check(1)`, within
the pass's 120 s:

- the database format and the stored views' definitions;
- the keyed meta row and its head, and that the stored rows end at that head (`MAX(sequence)`);
- that the stored sequences are exactly `1..=head` (`COUNT`, `MIN` and `MAX` through an index;
  the start's open itself does not make this check, the installer's head read and the offline
  open do): one statement that returns one row, whose time follows the size of that index under
  SQLite's page cache and whose memory does not;
- the newest `ledger_observer.open_verify_tail_records` records (the file's, else 4 096), read in
  chunks, each authenticated on its own with this binary's decoder (record schema, stored
  sequence, hash, keyed tag, predecessor, index columns, its link and artifact rows), contiguous
  through the head, the oldest chained to its predecessor's stored hash and the newest's hash the
  meta row's.

Its memory is in the class of the Runtime's open: one chunk of rows, and no read that keeps the
history. Damage in what it reads fails it with the code and operation the complete read gives for
the same damage, the same exit code and the same failure shape, with the `ledger_open_measured`
note link once the read is under way (phases `meta_ms` and `tail_ms`, `event_count` the tail's
records).

**What the default does not check.** A damaged older record, its link and artifact rows, the
migrated prefix, the frame index rows and page damage in the rest of the file: they are found when
a reader reads them, by the Runtime's background re-check ([ledger-observer.md
§15](ledger-observer.md#15-configuration-keys-ledger_observer), LN-9) or by `--full`, not by the
default. It reads no State table: neither their validation (`RuntimeStateStore::from_database`)
nor their digest (`maintenance_digest`, nine whole tables sorted by every column, whose value
only backup, import and restore use) authenticates the ledger, and the next start validates them.
It reads no retention state: an eviction intent without its outcome does not fail it, and the next
start completes that eviction, as it always does.

**The default writes nothing.** It takes none of the writer's steps after that check: no view or
index build, no frame index fill or mark, no retention completion, no dump import and no record.
The root stays as it was but for the owner journal's records that every maintenance pass appends.
Its receipt's `ledger` is the authenticated head, head hash and migration record. Since 0.12.206 it
also has `reclaimed_unreadable_segments` when a row that says which records were reclaimed cannot be
trusted: of how many segments a missing record was not told from a lost one
([ledger-observer.md](ledger-observer.md) §11.12). The verification passes all the same.

**`--full`** reports `verified-sqlite` and is the complete read described under the limits below:
the checked open's whole-file `quick_check(1)`, the State validation and digest, every record with
the migrated prefix, the frame index rows, and the refusal of an unsettled eviction. Workflow #468
S2b: it also compares the run index rows inside their extent with the verified records and fails
on a difference (`ledger_index_mismatch` of `verify_ledger_run_facts`, with the sequence); it
resets nothing, and a root without the run index is not compared
([ledger-observer.md §11.9](ledger-observer.md)). Of a ledger some of whose records were reclaimed
(§11.12 there) it says in the receipt's `ledger` what it did not check: an imported prefix without
some of its records has no identity left to compare (`"prefix_reclaimed": true`), and the retention
records are not checked against the earlier ones (`"retention_unchecked": "records_reclaimed"`); and,
as the default does, `reclaimed_unreadable_segments`. No receipt of a ledger with every record has any
of the three. `--frame-query`
is `--full` with its check. The installer and `acsetup` never pass them.

**On a large ledger `--full` is refused before the read** (#285 S2, since 0.12.205). When the main
file and its write-ahead log of a formal root are longer than 4 GiB together, the most any pass may be
given, `--full` and `--frame-query` fail with `state_database_whole_read_too_large` (`actual_bytes`,
`limit_bytes`) and the developer text names `verify --structure`; only the files' lengths and the
keyed meta row that says the root is a formal one were read. Until then the pass ran all the same and
could not finish: its 120 s begin before it opens the file, the whole-file `quick_check(1)` of that
open does not look at them and runs to its end, and the State digest after it found the time over and
failed with `maintenance_budget_exceeded` before a record was read. The command takes no option for
either limit. So `--full` is no check to fall back on there: `--structure` below checks the structure
of the file, and the records are read by the Runtime's background re-check alone. Where `--full` does
run, it also keeps every event in memory, and on a slow disk it can still end at its 120 s.

A Missing (Segment) or candidate root behaves as before, with or without `--full`: the checked
open, the State validation and digest, and the full status read under the limits (a Segment root
reports `verified-segment`; a candidate root is `candidate_requires_explicit_disposition`).

## The structure of the whole file (since 0.12.195)

`verify --config <config> --structure` runs SQLite's `quick_check` over the whole state database, the
State store's tables included, and nothing else: that every page is well formed and used once, that
the rows of every table are in order, that every index has as many entries as its table has rows (a
partial index is not counted), and `NOT NULL` and the columns' types
([runtime-database.md](runtime-database.md) says what a read-only connection leaves out). It does not
say whether the entries of an index are in order or are those of its rows, and it authenticates no
record: one altered within a sound page is not found. The running Runtime's background check reads the
same file table by table since 0.12.200, and three things are found here alone: a page that two tables
use, a page in the list of the free pages that a table uses all the same, and a page that nothing uses
([ledger-observer.md §15](ledger-observer.md)).

- **A stopped Runtime only.** It takes the state root as every maintenance pass does. A Runtime that
  runs on it refuses the check with `owner_conflict`, and a Runtime started while the check runs is
  refused the same way until it ends, so keep the watchdog from starting one meanwhile. It writes
  nothing but the owner journal's records.
- **No time limit.** The pass's 120 s bound how it takes the ledger's locks, not the check.
- **It says how far it is**: one line on stderr when it begins and then about every 30 s, `INFO
  actingd: ledger-maintenance verify --structure is running, no answer yet: elapsed_ms=<ms> steps=<n>
  file_pages=<n>`. SQLite walks the pages of the tables and indexes first, one step for each (an
  overflow page and a free one take none), then reads the rows, several steps for each: `steps` past
  `file_pages` means that it reads rows. SQLite gives no total for those.
- **Sound**: `ledger_maintenance_completed`, `status` `verified-structure`, exit 0.
- **Damaged**: `state_database_corrupt` of `verify_existing_database`, exit 1. The report has
  `findings`, SQLite's own texts, with the name of the table or index behind the root page's number
  of a tree, and `findings_complete`; `count` is how many there are, and the developer line lists
  them too. `findings_complete` `false`: the check did not reach its end, because it was interrupted,
  because an error ended it, or because SQLite ends it at its hundredth finding, so there may be more.
- **Interrupted**: the first Ctrl+C (or Ctrl+Break) stops the check, which answers
  `maintenance_check_interrupted`, exit 1, and gives the state root back; it says nothing about the
  file. Damage SQLite had listed before is `state_database_corrupt` instead, not complete; what its
  walk of the pages finds it lists only at the end of that walk. The second Ctrl+C ends the process
  at once.
- **No report line, no answer.** A process that was ended (killed, its console closed) prints none.
  Its lines on stderr are no answer either: run the check again; it starts from the beginning.

An error that is no damage of the file is the failure's own code
(`database_maintenance_sql_failed`), as for every pass.

## What a reclaim would let go (since 0.12.206)

`reclaim-plan --config <config> --request <request.json>` (Workflow #285 R1) judges every record of a
ledger once: whether it has outlived its look-back and may go, or which rule keeps it. **It deletes
nothing**: it writes a plan for the owner to decide by. It has no time limit, says how far it is on
stderr as `--structure` does, and the first Ctrl+C stops it (`maintenance_check_interrupted`, none of its
files written).

**The request** takes no other member; a wrong one is `maintenance_arguments_invalid` with `field`.

| Member | |
|---|---|
| `schema` | `actingcommand.ledger-reclaim-plan-request.v1` |
| `out_dir` | An empty folder, or one that is not there yet, outside the state root. |
| `profile` | `light`, `standard`, `detailed` or `developer`: its look-backs, counted from the time of the ledger's newest record, never from this machine's clock. |
| `steps_before_unix_ms`, `observations_before_unix_ms`, `evidence_before_unix_ms` | Instead of `profile`, all three: the cutoffs themselves, `evidence` ≤ `steps` ≤ `observations` ≤ the newest record's time. |
| `files_list` | Only for a copy, and required there: a UTF-8 text file with the relative path of every file below `artifacts` and `kept`, one a line. |
| `no_frames_in` | Which of the two frame folders, `artifacts` and `kept`, hold no frame (`[]` by default). What is kept for a folder's frames goes where the plan is given none of them, and a folder that is missing or was not listed gives none. So each folder the plan gets no frame of has to be named here, and one it gets frames of may not be: otherwise the request is refused. |
| `holds_file` | An exported list of the holds ([ledger-store.md](ledger-store.md), "Ledger holds"), for a copy older than a mark: kept to beside the holds the database has itself. |
| `progress_interval_ms` | How long it is silent at most; 30,000 by default, 1,000 to 3,600,000. |

**A stopped root or a copy.** A stopped root is held as by every other pass, and its two frame folders
are listed, names only. A copy taken of a running Runtime's root says that its writer is at work, which
every pass refuses (`source_writer_not_closed`). The file `ledger-copy.json` directly below the root marks
it as a copy: `{"schema": "actingcommand.ledger-copy.v1", "copied_at_unix_ms": …, "files": [{"relative_path",
"byte_count", "sha256"}, …], "files_list": {"byte_count", "sha256"}}`, `files` being
`runtime-state.sqlite` and, where there is one, `runtime-state.sqlite-wal`, and `files_list` the list made
with the copy, the only one taken; and optionally `source` (what it was copied from, in the copier's
words) and `source_head_sequence`. Whoever copies writes it last. With it
the writer record is not asked, only the ledger's file lock is taken, and no owner journal is written; the
lengths of `files` are compared (`ledger_copy_record_invalid`), their digests are for whoever checks the copy
whole. The copy's write-ahead log is read with its database file and is not merged into it: neither of the
two changes, so a second plan of the copy is the same. Beside the database SQLite writes its `-shm`, and a
stopped root's empty `-wal` and its `-shm` come and go. Never put the mark into a root a Runtime uses.

**What may go** is told by the event type's class without its severity: the steps and the observations. The
summaries (a failed or cancelled task among them) and every other type never go, whatever the cutoffs.
A record goes once its look-back has passed: `observations` or `steps` by its class, `evidence` for a record
at Warning or above and for the steps of a run that did not succeed. A run's records count from its
terminal, or without one from the start after its last record; a record of no run, and one written after
its run ended, from its own time. Of those, these stay, each counted under the first rule that holds
(`kept` in `plan.json`):

| `rule` | What stays |
|---|---|
| `within_look_back` | What has not outlived its look-back, or whose run is not settled. |
| `time_out_of_order` | What has outlived it by the time it names and not by its place: it, or the end of its run, does not stand before the record (`cutoff_lines` in `plan.json`) that follows the latest one of a time before the cutoff, of those before the first record of the cutoff or a later time. The ledger's times need not rise: a clock that was set back writes old times after newer records. One record of a clock that ran ahead keeps everything after it, until its own time has passed. Where a gap as long as the look-back has no record in it, the line is right after the latest record before the gap, so what a clock set back wrote after that one stays too. |
| `after_start_line` | Everything from the start line on, the least of four places the next start reads back to: the first record of the owner epochs it still settles, the start that last settled direct runs, the planning signals' checkpoint, and the first part of the newest complete image of the Runtime's facts. Where one is not known, the frame index does not cover every record, or a dump of records the ledger never took waits for the next start (`ledger-dump.jsonl` in the root, or this root's in the fallback folder, which is not asked for a copy), the line is 1 and **nothing goes**. |
| `named_by_index`, `named_by_projection` | What a row of `ledger_index` or an entry of the State projection names. |
| `unfinished_run` | Every record of a run that began something without a known end, for the first of these causes that holds (`unfinished` in `plan.json` has the runs and records of each): `open_effect`, a `task.effect_intent` with no later `task.effect_completed` or `task.step_finished` of the same action, which is one attempt of one step; `open_dispatch`, an admitted dispatch without its completion; `open_intent`, an open intent in `ledger_index`; `cut`, a run that had begun a step and was cut (no terminal, or the cancellation a restart writes), whether or not the step announced a press: an application step and an external step write no `task.effect_intent`; `made_effect`, as `open_effect`, but of each such press the run recorded the input it made (`input.committed`) before its next one: nothing is in doubt, and it is counted apart to see how much stays for it. |
| `live_frame` | Every record of a run with a frame below `artifacts`, and every record that names such a frame. |
| `kept_frame` | Of a run with a frame below `kept`, the steps and what is at Warning or above, and every record that names the frame. |
| `lab` | What the Lab wrote. |
| `last_named` | The `perf.summary` that names another owner than the one before it, and the last `capture.completed` of a run that did not succeed. |
| `fact` | Each key's last `fact.published` and its last `fact.invalidated` as of the steps' cutoff, each by its sequence and whatever follows it; every one after the cutoff; and one that names a stored file. What reads the facts afterwards relies on it ([ledger-observer.md](ledger-observer.md) §11.12, `facts_before_sequence`). Not the later of the two alone: the invalidation of an older reading can be written after the reading that replaced it. An older invalidation that a tombstone of the State names stays by `named_by_projection`. |
| `looked_at_by_start` | Of each key whose last record is a `fact.invalidated` that a trigger led to, the one `fact.published` a start looks at for a newer reading of the key ([ledger-observer.md](ledger-observer.md) §11.5 step 2): the last one between the trigger and that record, or the last one before it where the trigger is gone. None beside an adjustment's, where a start looks at none. Mostly it is a replaced one of another key, and a start loads the same without it; it stays because a start reads it, so at most one a key. |
| `held` | What a person marked: every record of a run that is held or reaches into a range that is held, and every record of that range, by the Runtime's fact `host.ledger_holds` in the database and the request's `holds_file`. A mark that says neither a run nor a range refuses the plan. |
| `first_entry` | The first `task.entry_preflight` of a run with neither a main admission nor a terminal. |

What cannot be judged (a type or severity this build does not know, no link row, a payload that does not
decode) stays too and is counted apart (`unjudged`, in sum `undecided`). A missing link row that would hide
what a run began or how it ended, of a type that never goes or of `task.step_started`, refuses the plan
instead (`ledger_index_mismatch` of `verify_sqlite_relations`): other records of the run would go because of
it. So does a `fact.invalidated` that is its key's last record and does not decode (`invalid_sqlite_value` of
`ledger_reclaim_plan`): it hides what `looked_at_by_start` keeps, and no start gets past it.

**The plan.** `plan.bits` has one bit for each sequence, the lowest bit of the first byte for sequence 1, set
where the record would go. `plan.json` has the head and its time, the cutoffs, the start line and its four
places, the counts by type and rule, how many files it was given (`stored_files`, `listed` all of them), the
digest of `plan.bits`, and `plan_sha256`, the digest of its member `plan` as compact JSON, which names the plan. `plan.md` is the owner's page. Nothing in them names a path or the time
of the run: the same ledger and request give the same bytes. Bytes are those of the canonical records alone,
without their share of the indexes. `plan.json` is written last; without it there is no plan.

On success `status` is `reclaim-plan-sqlite`, with `plan_sha256`, `head_sequence`, `start_line_sequence`,
`total`, `remove` and `undecided` (each `records` and `bytes`) and `copied_at_unix_ms`. Two things the rules
leave to the reader: a dispatch completion that links no run leaves its run `unfinished_run`, which only
keeps more; and only the rows the plan reads the payload of are checked to decode, none is authenticated
but the owners' of the latest starts and the head's place in the chain.

`rule_version` in `plan.json` says by which rules it was made. A build carries out plans of its own
version alone: a plan of another is refused (`ledger_reclaim_plan_mismatch`, `field` `/plan/rule_version`),
so what an earlier build let go has to be planned again. 2: the line of `time_out_of_order` and the marks;
3: `fact` keeps each key's last `fact.published` and its last `fact.invalidated`, not the later of the two
alone; 4: `looked_at_by_start`.

## A database without the reclaimed records (since 0.12.206)

`reclaim-build --config <config> --request <request.json>` (Workflow #285 R4) carries out an approved plan:
it writes a new database into a folder of its own, compares it with the one it was made from, and only
when it passes every check writes `build.json` beside it. **The state root's database and its log are only
read**; only `reclaim-swap` puts the new database in their place. No other command and no start runs it. It takes
a stopped root, or a marked copy, as `reclaim-plan` does, and a running Runtime's root is refused. It has
no time limit, says at every `progress_interval_ms` how far it is, and the first Ctrl+C stops it
(`maintenance_check_interrupted`).

**The request** takes no other member; a wrong one is `maintenance_arguments_invalid` with `field`.

| Member | |
|---|---|
| `schema` | `actingcommand.ledger-reclaim-build-request.v1` |
| `plan_dir`, `plan_sha256` | The folder of the plan, and the digest of it that was approved. |
| `out_dir` | An empty folder, or one that is not there yet, outside the state root; with `compare`, the folder of a database that was written to its end. |
| `compare` | `true` only compares the two databases again and writes nothing; `false` by default. |
| `files_list`, `no_frames_in`, `holds_file` | As for `reclaim-plan`, for the root as it is now. |
| `max_spared_percent` | How many of a hundred of the plan's records may stay; 10 by default, 0 to 100. Where more would, nothing is written ("What goes" below). |
| `temp_dir` | A folder that is there, outside the state root, where SQLite sorts what does not fit in memory; `out_dir` by default. |
| `cache_bytes` | How much of the new database is held in memory at most, and of what is sorted at a time, there up to 512 MiB; 1 GiB by default, 1 MiB to 64 GiB. |
| `sort_threads` | How many threads help SQLite sort the indexes, each with as much memory as the one they help; 4 by default, 0 to 8. What is sorted comes out the same. |
| `progress_interval_ms` | How long it is silent at most; 30,000 by default, 1,000 to 3,600,000. |
| `approved_by`, `approved_at_unix_ms` | Who approved the plan, up to 64 characters, and when, for the new ledger to say; left out by default. |
| `start_read_log` | What a rehearsed start read (`ledger_observer.start_read_log_path`, [ledger-observer.md](ledger-observer.md) §15): none of it may be gone. Not checked by default. |

**What goes** is never more than the plan: a record goes when the plan lets it go and the same rules, asked
again of the ledger as it is now with the plan's own cutoffs, let it go too. So a mark made since, a fact
that is the latest now and everything recorded after the plan stays; `spared_records` counts the plan's
records that stayed. The plan has to be of this ledger: its head's record is still there with the same hash
(`ledger_reclaim_plan_mismatch`).

What that comes to is said on stderr before anything is written: `INFO actingd: ledger-maintenance
reclaim-build judged the ledger as it is now: planned_records=… now_records=… least_records=… start_line=…
owner_epochs=… contained_settlement=… planning_checkpoint=… fact_snapshot=… frame_index_whole=…
dump_waits=…`, the last seven being the start line as it is now and what it is the least of (`unknown`
where a place is not). Where fewer records go than `least_records`, which `max_spared_percent` gives and
which is never less than one while the plan lets any go, the command ends there with
`ledger_reclaim_shortfall` and the folder is still empty. A plan that lets nothing go is carried out.

**How it is written.** An empty database with incremental auto-vacuum and then the write-ahead log; every
record that stays with its link and artifact rows, in the ledger's order, each checked against its keyed
hash on the way; every other table whole, but the frame index without the records that go and the usage
tally (§11.10 of [ledger-observer.md](ledger-observer.md)), which is counted anew over every record of the
old ledger; the four tables of §11.12 there; the indexes and views; the format 3 last. The moment in
`ledger_reclaimed_runs` and `ledger_reclaimed` is when the command began. While it is written nothing is
synchronized: whether what a crash leaves looks like a ledger is not said. What can be relied on is that a
folder without a whole `build.json` holds none to use.

**The usage tally** of the new ledger has, of every segment, type and side of warning, all records the
ledger was given: those that are there and those of `ledger_reclaimed_counts` together. So what is there
is the one less the other, also of segments written before 0.12.205, which the old ledger never counted.
Where the old ledger has no tally at all the new one has none, and its first writer makes it.

**What it has to pass**, each told in `checks` by its word. Both databases are read anew for it, and SQLite
checks the structure of the new one meanwhile, on a connection of its own and with lines on stderr of its
own (`pass=structure`):

| `checks` | |
|---|---|
| `schema_same` | Format 3, incremental auto-vacuum, a write-ahead log, and every table, index and view in the same words, with the four tables and nothing else. |
| `head_same` | The same head, its hash and its keyed row, and the rows end there. |
| `records_accounted` | Every sequence has its row or its bit, never both, never neither; only the plan's have a bit. |
| `records_same` | Every record that stays has the same row, link row and artifact rows, and no others are there. |
| `tables_same` | Every other table but the usage tally has the same rows; the frame index those of the records that stay. |
| `reclaimed_told` | How much went, by segment and type, of which runs, by which plan and up to where, is as the old ledger has it. |
| `usage_accounted` | The usage tally has of every segment and type what the old ledger's own records come to, read again for it: what is there, which `records_same` held row by row, and what `reclaimed_told` found told as gone. A segment the old ledger had counted whole has the same counts as there too. |
| `named_present` | Every record the index table or the State projection names is there, and is the one it names. |
| `latest_present` | Of each package and application the latest admission and the latest end of each kind, and the last frame of the latest failed run. |
| `starts_same` | The next start reads back to the same record and reads the same runs, scopes and Lab relations. |
| `start_reads_present` | No record of `start_read_log` is gone. Only when it was given. |
| `frames_same` | The frame cleaner gets the same answers about every stored file. |
| `structure_sound` | SQLite finds the whole new file sound ("The structure of the whole file" above). |
| `file_same` | The file has the length and digest `build.json` names. Only with `compare`, of one that has a `build.json`. |
| `source_unchanged` | The old database file has the length and time of its last write it had before, and its log the same bytes. |

A check that does not pass is `ledger_reclaim_build_mismatch`, with the first one's word as `name` and how
many did not pass as `count`; one that could not be made did not pass. The developer line has what each of
them found first: a row or a segment by its place; of `frames_same` the file and what the old and the new
database answered about it; of the Lab relations the run only one of them has; of `start_reads_present`
how many records of each type are gone. It also has how long each pass took.

Two of them are asked early, for the rest takes long: `usage_accounted` once more as soon as the records are
copied, where a segment the old ledger had counted whole is held against what was just read of it, and then
the command ends with its word before the comparison; and with `compare` `head_same` first, so that a root
a Runtime ran on since is told at once. With `compare`, `records_accounted` also holds how many records stay
and went against what `build.json` or `written.json` says.

When the two databases are compared and the check of the structure still runs, it is said on stderr: `INFO
actingd: ledger-maintenance reclaim-build compared the two databases, no answer yet: passed=<true|false>
checks_not_passed=<words or none>`; the lines after it are of `pass=wait`. Ctrl+C then, where a check did not
pass, answers with what was found, `structure_sound` among the ones not passed. A comparison that broke off
has in its developer line what the check of the structure had found, and that the folder can be compared
again.

**What a rehearsal looks at besides.** No check starts a Runtime on the new database. So on a copy, before
any database is put in the place of a root's own:

1. Start a Runtime once on the unchanged copy and once on a copy with the new database in place of the
   old, and compare the instance facts one by one: the active ones, the ended ones, those whose
   `fact.invalidated` is still to be written, and when each was last observed; above all the keys whose
   last record is a `fact.invalidated`. **This is never left out**, `start_reads_present` or not. Where
   what ended a reading was reclaimed, a start looks at the last `fact.published` before its
   `fact.invalidated` ([ledger-observer.md](ledger-observer.md) §11.5 step 2), and that no older reading of
   the key passes for a newer one then rests on the publication which that `fact.invalidated` names being
   there still. The log of a start on the unchanged copy cannot tell: what ended the reading is still
   there, so that start does not read this publication, and only the facts the two starts load show whether
   it is missing.
2. Count the keys whose last record is a `fact.invalidated`, and those of them where the record that ended
   the reading is among the plan's. For each of these, see that the publication its `fact.invalidated`
   names is in the new database.
3. Read `fact_store_ms` in the `actingd startup_recovery` line of both starts, each of them cold. It has to
   lie well below `ledger_observer.read_budget_ms` (1,000 by default): the facts are read as one command
   under that budget, and a start that spends it fails with `fact_store_recovery_failed`.
4. Compare the facts at `facts_before_sequence` and at some positions after it. At the position before it
   the new database answers `fact_history_reclaimed`, and its Runtime goes on.

**`build.json`** is the last thing written: `{"schema": "actingcommand.ledger-reclaim-build.v1", "qualified":
true, "build_sha256", "build"}`, `build_sha256` the digest of the member `build` as compact JSON. `build` has
`plan_sha256`, `rule_version`, `head_sequence`, `head_sha256`, `left` and `removed` (each `records` and
`bytes`), `spared_records`, `built_at_unix_ms`, `approved_by`, `approved_at_unix_ms`; `source`, what it was
made from: `root` (`stopped` or `copy`), `copied_at_unix_ms`, `database_bytes` and
`database_modified_unix_ms` of the old file and `log` (`relative_path`, `byte_count`, `sha256`), each as
before the first read; `database` (`relative_path`, `byte_count`, `sha256` of the new file); `checks`; and
`steps` (`pass`, `elapsed_ms`) and `elapsed_ms`, how long the command was in each of its passes and in all,
where `structure` ran beside `compare` and `frames`. **A folder without a whole `build.json`
holds no database to use**, whatever else is in it: after a stop, a failure or a crash there is none, no
file ever says `"qualified": false`, and the next one to be written needs an empty folder. The integrity
key is not copied; the new database is read with the key of its root. Beside it an empty `-wal` and its
`-shm` may remain of the reading.

**`written.json`** (`"schema": "actingcommand.ledger-reclaim-written.v1"`) is there from the moment the
database was written to its end, before it is compared: by which plan, from what (`source`, `head_sequence`
and `head_sha256`) and how much.
It says nothing of whether the database may be used. It is there so that one that did not pass, whose
comparison was stopped or that broke off in it can be compared again without being written once more: the
same request with `compare` `true`. Passing then qualifies nothing: the answer has `qualified` false, and no
`build.json` is written.

On success `status` is `reclaim-build-sqlite`, or `reclaim-compare-sqlite` with `compare`, with `qualified`
(whether the folder has a `build.json`), `plan_sha256`, `head_sequence`, `left`, `removed`, `spared_records`
(not with `compare`), `database`, `checks`, `steps`, `elapsed_ms` and, of a copy, `copied_at_unix_ms`.

## Putting the new database in its place (since 0.12.206)

`reclaim-swap --config <config> --request <request.json>` (Workflow #285 R5) puts a database that passed
`reclaim-build` in the place of a stopped state root's own, which it moves whole into a folder of its own.
Only a person runs it. It holds the owner's and the writer's locks from before its first look to after its
last move, and refuses a root a Runtime runs on and one `ledger-copy.json` marks as a copy. It has no time
limit and says how far it is as `reclaim-build` does; Ctrl+C stops it as long as no file was moved.

| Member | |
|---|---|
| `schema` | `actingcommand.ledger-reclaim-swap-request.v1` |
| `new_dir` | The `out_dir` of the `reclaim-build`. |
| `retired_dir` | Where the old database goes: into a folder in this one, named by `built_at_unix_ms` of `build.json`. Outside the state root and `new_dir`, and on their volume: the files are moved and never copied. |
| `merge_wal` | `true` copies the write-ahead log of the old database into its file first, once; `false` by default. |
| `progress_interval_ms` | 30,000 by default, 1,000 to 3,600,000. |

**What it asks before it moves anything**, each refused as `ledger_reclaim_place_refused` with its word as
`name`, and no file moved: `new_dir` has a whole `build.json` (a `written.json` and a passed `compare` are no
word for a database; without one it is `maintenance_arguments_invalid`, `field` `/new_dir`); it names every
check but `start_reads_present` and `file_same` (`checks`); it was made from a stopped root, and the old
database file still has the length, the time of its last write and the log it had (`source`; a log that held
something and holds nothing now was copied into the file, and `head` tells the rest; where the file is
another one and its log is byte for byte the one it had, the copying was cut, and with `merge_wal` it is
copied again); the new database has
nothing in its log (`new_log`), reads with the key of this root, is of format 3 and keeps a log
(`new_ledger`), and says of itself the plan, the rules, the source and the number of reclaimed records
`build.json` says (`told`); no dump waits for the next start (`dump`); the old one has nothing in its log, or
`merge_wal` is set (`log`); it reads and no record of it was reclaimed (`old_ledger`); both end with the
record `build.json` names (`head`); and the whole new file has the digest of `build.json` (`file`).

**Where it stands is told by where the files are**, and by nothing else:

| State root | `new_dir` | Folder in `retired_dir` | |
|---|---|---|---|
| has it | has it | no | Not swapped: it checks and swaps. |
| no | has it | has it | Cut between the two moves: it checks the same and moves the new one in. |
| has it | no | has it | Swapped: it says so and moves nothing (`activated` false), where the root's database is the one of this `build.json`. |
| anything else | | | `ledger_reclaim_files_unexpected`, with what each of the three has. |

It moves the old log and its index, which hold nothing, then the old file, then the new one, each by its
name alone, and does not stop between them. The log and the index of the new database are left behind. A
crash or a failure in between leaves one of the rows above, and **the same request goes on from there**;
until then no Runtime starts on a root without a database, and none makes an empty one. The old database is
not changed by a byte but for a log that was copied into it.

On success `status` is `reclaim-swap-sqlite`, with `activated` (whether this run moved it), `plan_sha256`,
`head_sequence`, `retired` (the name of the old one's folder), `merged_wal`, `steps` and `elapsed_ms`. The
receipt and the developer line name no path.

## Putting the old one back (since 0.12.206)

`reclaim-undo --config <config> --request <request.json>` (Workflow #285 R5) moves the new database into
`new_dir` and the old one back into the state root, as long as nothing is lost with the new one.

The request has the members of the swap's, `schema` `actingcommand.ledger-reclaim-undo-request.v1`, with the
same two folders, `merge_wal` for the new database's log, and `listed_records`, how many records a refusal
lists (10 by default, 1 to 1,000).

It reads every record the new database was given after the swap, each checked and none missing. **Only what
the next start on the old database, or an evaluation after it, writes again by itself, or what says the same
as the old one says already, may be lost.** So a start on the new database, a look at it under a pause and a
close as usual leave the way back open, as long as every device passed its self-check and nothing further
below was written. These are let through, each for one of the two reasons:

| Record | Condition | Why it may be lost |
|---|---|---|
| `runtime.started`, `runtime.takeover`, `runtime.instance_bound`, `provider.startup_observed` | none | Every start writes its own. A binding can also be a person's word that an emulator is the instance's under its new name (`emu selfcheck --accept-name`, [provider-startup.md](provider-startup.md), "The emulator under a number"). The start on the old database asks for it again: "After an undo" below. |
| `runtime.lifecycle_observed` | of no run, and how an epoch began, ran and ended or what was seen of a device: not a recovery's rungs, a startup package, another backend, a lifted fence, or what others were told | The next start and its own look at the devices write them again. |
| `runtime.fact_recorded`, `runtime.fact_invalidated` of `config.…`, `device.…`, `backend.…`, `provider.adb_gate`, `host.storage…`, `host.contained_settlement…`, `host.idle_state…`, `host.capped_episodes…` | none | Observed or counted anew by the next start. What else could change the last two is a dispatch or a command, which has a record of its own. |
| `runtime.fact_recorded` of `host.scheduling_pause`, `host.config_overrides` | it says what the old database's latest record of that fact says, but for which start found it | Every start that finds one records it again. The old database has the same pauses and the same changed settings. |
| `fact.published` | each fact in it is `session.instance.available`, `session.instance.capabilities` or `session.instance.preferred_tasks`, and its source one the Runtime names itself by | The next start publishes them of its instances again. |
| `fact.published` of `session.book`, an instance's book of resources | the Runtime's own, and its `source_snapshot_id` begins with `resource_book:restart:start-` | Every start ends each row in force of the book it finds, and the old database has the same book. |
| `policy.planning_signal_observed`, a task held past its time and the end of that | its `signal_id` begins with `signal:task_held:held:` or `signal:task_held:ended:` | A start ends each hold the run before it told of and left open, under the same id. An evaluation tells again of a task that is still held. No decision reads either ([scheduling/README.md](scheduling/README.md), "Held records"). |
| `policy.planning_signal_observed`, a due slot a pause held back | its `signal_id` begins with `signal:clock_slot:deferred:` and its `gate_code` is `dispatch_paused_global` or `dispatch_paused_instance` | The old database has the same pause, for one set since is refused itself. An evaluation under it tells of the slot at first sight, under the same id, or, when a later slot came due meanwhile, that this one was superseded. No decision reads it. |
| `runtime.failed` | of no run, by the Runtime, and it says that nothing was done | A warning of what was found, which is given again as long as it is so. |
| `runtime.fact_snapshot` | none | An image of the runtime facts, each of which is judged by its own record. |
| `ledger.health_observed`, the `performance.…` records | none | The ledger's check and the measuring go on by themselves. |
| probes, captures and recognitions, with the artifacts they stored | of no run | The next start looks again. A frame stored since stays on the disk as one no record names. |
| leases, and the scheduler's admissions, queueings and denials | of no run | Each start takes one of every instance to look at its device. One a client asked for directly looks the same; it ended with its Runtime, and what was done under it has records of its own. |

Any other one refuses the undo: `ledger_reclaim_undo_refused`, with how many there are as `count` and the
first as `ledger_sequence`, and the first `listed_records` of them in the report's `records` (`sequence`,
`event_type` and, where it has one, `fact_key`, `phase`, `signal_id` and `run_id`). So each of these keeps
the new database:

- what somebody did: a pause or a setting changed since, a pause whose time came, a hold, a command, a press,
  a book of resources written for a person who took the instance over;
- what was done: a task, a dispatch, a climb of the recovery ladder, a message that woke an agent, a book a
  run booked on, and a self-check that failed, for it does not say that nothing was done;
- a reading published by anyone but the Runtime of its own instances, and one that ended
  (`fact.invalidated`);
- **every other planning signal.** Three kinds an evaluation writes under a pause as well: a detection
  allowance taken, or used up, for a fact it does not know (`signal:detection:`; the allowance is counted for
  each window of activity, so the first evaluations of a new window take it again); a slot that expired, was
  superseded, was refused or was held back by another gate than a pause (`signal:clock_slot:expired:`,
  `…:superseded:`, `…:refused:`, `…:deferred:`); and a remedy's (`signal:remedy:`). A task or a package that was
  suspended or let go again is told by such a signal as well;
- a ledger whose writer was not closed (`ledger.recovered`), which misses records (`ledger.gap_recorded`) or
  took a dump in (`ledger.dump_imported`).

That a stored file was cleaned up is in no record and keeps nothing. `reclaim-restore` is the way to a record
that is missed.

Where the new database does not read at all, or a Runtime crashed on it, the undo is refused too, for nobody
can tell what is in it. Then stop and let a person decide: start nothing, move nothing and delete nothing.
The old database is whole in its folder in `retired_dir`.

It asks the old database in its folder `source`, `old_ledger` and `head` as the swap does, that no dump waits
and that the new one's log holds nothing or `merge_wal` is set. The table of the swap holds, read from the
other end: where both are out of their places it moves the old one back, so it also takes back a swap that
was cut, and where the old one is in the root there is nothing to do. On success `status` is
`reclaim-undo-sqlite`, with the swap's members, `records_since`, how many records went with the new
database, and `types_since`, how many of each event type. That one is no longer the file `build.json` names:
another swap needs a new plan and a new build.
The owner journal keeps the epochs that ran on the new database; a start on the old one takes them as it
takes the epochs of these commands, which no ledger has either.

**For who carries it out:**

- **Write `merge_wal` `true` into both requests from the start.** A log that holds nothing is then left as it
  is, and one that holds something needs no second run.
- **Before the Runtime is stopped for the swap, see that every device passes its self-check**
  (`emu selfcheck <instance>`). Pause each instance whose device does not, by itself: a start leaves the device
  of a paused instance alone, but looks at one that only the pause of everything holds. One self-check that
  fails at the first start on the new database closes the way back. So does a pause with a deadline that
  comes meanwhile: lift it before, or set it again without one.
- **Keep away from the daily resets and from the beginning of a window of activity**, from the stop until the
  decision. After a reset facts are unknown, and in a new window an evaluation has a new allowance to take for
  them; and a slot that runs out of its grace (`missed`) while the Runtime is stopped, or that a later one
  replaces, is told of at the first evaluation after it. Each of these closes the way back, under a pause too.
- **Between the first start on the new database and the decision to keep it, only look**, and not for long.
  Open no live view, set and lift no pause, change no setting, mark nothing to be kept and run nothing of the
  Lab, nobody at all: each leaves a record that closes the way back. Look, stop the Runtime, decide.
- **Stop it as usual (`actinglab down`), never by ending its process.** Once a Runtime crashed or was ended on
  the new database there is no way back to the old one, whatever was written: the next open records
  `ledger.recovered`, and like `ledger.gap_recorded` and `ledger.dump_imported` it always refuses the undo, for
  records may be missing and nobody can tell which. From then on the only way is forward: keep the new
  database and write what is missed back with `reclaim-restore`.
- **Keep `build.json` in `new_dir`.** Neither command runs without it, and the undo needs the old database on
  the volume of the state root: once that was moved to another one, only `reclaim-restore` is left, with its
  new folder as `old_dir`.
- **After an undo reopen the console and the MCP clients.** The same sequence is another record in each of the
  two databases, and what they have read stays with them. **And accept an emulator's new name again**, where
  somebody did since the swap (`emu selfcheck --accept-name`). It is the one thing a person does that an undo
  lets go: the start on the old database finds the emulator under the name it does not know, records the error
  `emulator_name_mismatch`, holds that instance and does nothing with it until it is accepted once more.
- **Rehearse on a copy first, and count there.** Take the latest restart under a pause in the copied ledger,
  count what it wrote from the start to the first dispatch by type and key, and hold it against the table
  above: none of it should be refused. Count three of them apart: `policy.planning_signal_observed` by how the
  `signal_id` begins, `session.book` by how its `source_snapshot_id` does, and `runtime.failed` by whether it
  says that nothing was done (`effect_disposition` `not_performed`) or does not know. Then go the whole way
  with the pause set: swap, start, stop, undo, start. A fixture has no device to look at; only a real ledger
  shows all a start writes.

## Writing reclaimed records back (since 0.12.206)

`reclaim-restore --config <config> --request <request.json>` (Workflow #285 R5) writes records that were
reclaimed back into a stopped root's ledger from the database it was made from, which is only read.

| Member | |
|---|---|
| `schema` | `actingcommand.ledger-reclaim-restore-request.v1` |
| `old_dir` | The folder of the old database: the one `reclaim-swap` put it into, or of a whole copy of it, on any volume. |
| `sequences` | Records by their sequences; none by default. |
| `runs` | Runs by their ids, every record of them; none by default. |
| `kinds` | Of an event type a stretch of the ledger: `event_type`, `from_sequence`, `to_sequence`; none by default. |
| `plan_dir` | The folder of the plan they were reclaimed by: rows of `ledger_reclaimed` that cannot be trusted are first written anew by it; not done by default. |
| `progress_interval_ms` | 30,000 by default, 1,000 to 3,600,000. |

A request that names neither a record nor `plan_dir` is refused. What it names and is there is counted
(`there_already`) and left as it is.

- **The two belong together**, or nothing is written and it is `ledger_reclaim_source_mismatch`, with the
  check as `name`: the ledger is of format 3 (`format`), the other one has every record (`old_format`), reads
  with the key of this root and ends with the record `ledger_reclaim_state` names as the source's
  (`old_head`), and the tables have the same columns (`columns`); with `plan_dir`, the plan is the one that
  was carried out (`plan`).
- **Each record** is checked against its hash, its tag and the hash of the one before it, and where it is
  written back against the records on both sides of it that are there.
- **So is what goes with it.** The columns beside the record, its link row, its artifact rows and its frame
  index rows are in none of those hashes. Before a segment is committed its records are read there again, and
  each of those rows is held against what the record's own bytes say. Where one differs nothing of the
  segment is written back (`ledger_record_mismatch`, `ledger_index_mismatch`), and the developer line names the
  first record that differs (`sequence`): the same request without it writes the others.
- **One transaction for each segment** of 65,536 sequences has its records with their link, artifact and
  frame index rows, clears their bits, takes them out of `ledger_reclaimed_counts` and
  `ledger_reclaimed_runs`, where a row that comes to none goes, and raises `generation`. Ctrl+C, a failure or
  a crash leaves the segments that were written, and the same request goes on with the others.
- **`facts_before_sequence` stays** where it is, until no record of any type through it is missing.
- **A row of `ledger_reclaimed` that cannot be trusted**, or that is missing, is written anew from
  `plan.bits`: the records of its segment that are not there, each of which the plan let go, as many as
  `ledger_reclaimed_counts` has; otherwise it is the damage it is (`sequence_discontinuity`,
  `ledger_index_mismatch`).

On success `status` is `reclaim-restore-sqlite`, with `activated` (whether anything was written), `restored`
(`records`, `bytes`), `there_already`, `rewritten_segments`, `generation`, `facts_before_sequence` while it
has one, `steps` and `elapsed_ms`.

## Frozen source and one transaction

`LedgerMaintenance` locks without appending or repairing writer metadata. Backup
reads locked journals through the held handles. Source validation requires the
complete bounded Segment snapshot, verified bytes, no corrupt tail, and every
completed repair's quarantine and matching recovery fact. Its material identity
is compared before and after reads. Mutable writer metadata is frozen in the
backup; the Segment/repair source identity binds the immutable import material.

The importer preserves each original canonical event, sequence, identity,
timestamp, origin, links and artifacts. It reads no artifact material (Workflow #375
R5a): a reference without an eviction proof is imported `Unrecorded`, and the import
transaction's reconstructed facts and common indexes are compared without it.

One Immediate transaction creates the Ledger schema, inserts all original
records and indexes, appends the typed `LedgerRecovered / storage_cutover`
completion, and writes the authenticated ready marker. The database format
header (`user_version = 2`, ledger revision 3) changes in that same transaction; a
database whose ledger tables carry `user_version = 1` is refused with
`ledger_format_unsupported` (fatal) and never imported into. It distinguishes
missing formal tables from an unmigrated database; State rows and their tags
remain unchanged. The completion records source/backup identity, count, first
and last sequence, original head/content digest, State digest and cutover position.
Ordinary append cannot submit a migration completion.

Dry-run verifies the same transaction and rolls it back. The deterministic
migration ID binds the source and original frozen backup. A matching committed
marker verifies and returns without inserting again; conflicts fail closed.
An uncertain COMMIT reports the original error and a readback classification;
it never retries the import. Writer startup consumes the same held lock handle
without an unlock/relock interval. This writer open is the only verification in
startup and in `actingd unlock-owner`, of the newest records (#422 LN-8). Subsequent SQLite appends
preserve the marker and revalidate its original prefix and completion.

## Backup and restore

For an offline `backup` (#285 D2b-II), the source opens read-only under the same installation,
owner and ledger checks. If `page_count × page_size` alone exceeds this pass's byte limit,
the keyed ledger metadata must establish a formal root before the early refusal. An unreadable
page count or failed authentication reports its own error. For a formal root with a valid new
destination, this refusal is `maintenance_budget_exceeded` at `bound_maintenance`, before the
whole-file check, State validation and digest, history and material reads or destination creation.
It says nothing about the health of the unchecked data. Equality passes this first gate.
Every other backup continues through the usual `quick_check(1)` on the same connection and
the original checks, including page admission again at copy time and the cumulative file budget.
Segment and candidate roots get no early page refusal.

RuntimeDatabase uses SQLite's online backup API in bounded page steps. `Done`
is required, then explicit connection close, file sync and manifest verification.
The snapshot includes committed WAL content, original key, Segment/repair
material and release blobs. A keyed manifest binds every copied file and the
State/Ledger projection baseline. Artifact references and hashes are bound while
the bytes remain in ArtifactStore's external namespace.

The first Busy/Locked result is retained as a warning `{outcome}` (Workflow #378
A6a): `sqlite_backup_busy` or `sqlite_backup_locked` (category `warning`), the
code saying which one SQLite reported, with `operation` `step_database_backup`.
At most three waits occur within the original deadline. The receipt's `warnings`
and the backup manifest's (`DatabaseBackup.warnings`) retain this warning; a
later backup failure carries it as a `note` link of its outcome. A v1 backup
manifest does not decode. No diagnostic writer is started for maintenance.

Restore first verifies the current source lineage, complete backup, State rows and
Ledger prefix; a backup that records evictions restores too (Workflow #375 R5a). A
pre-cutover restore requires the current head to equal the cutover position and the
State baseline to be unchanged. New facts or unprovable current state refuse
restoration. Each distinct referenced artifact without a recorded `Deleted` or
`RecoveryAbsent` eviction whose file exists in the artifact root is copied as a
verified create-new copy with its exact reference, within the operation limits;
evicted and absent artifacts are skipped. Restore verifies the restored State and
Ledger head before returning, and actingd then prints one stderr line,
`INFO actingd: ledger_maintenance_completed restore artifacts_copied=<n> artifacts_evicted=<n>
artifacts_absent=<n>`; the receipt is unchanged. The source is retained and the
result is not activated. Failed destination material is retained for explicit
disposition.

Defaults are 512 MiB total file material, 16,384 entries, 200,000 events, 120
seconds and 128 SQLite pages per step. Typed limits must be positive and cannot
exceed 4 GiB, 65,536 entries, 1,000,000 events, 600 seconds or 1,024 pages.
Artifact copying uses bounded chunks and the same operation deadline. Existing
State validation and database mutex acquisition retain their owner semantics.
The defaults bound one maintenance operation. Startup, `actingd unlock-owner` and
`verify` of a formal root use only their deadline; their material bound is the
authenticated Ledger extent (Workflow #375). `verify` classifies a formal root by
its keyed meta row, as startup does. `verify --full`, when the files are not too long for it ("On a
large ledger" above), then verifies it in one complete read that reads no further than the
authenticated head; its receipt's `ledger` comes from that read. #422 LN-7c V
(`rd-1026/ln7c/final-query.md` §7 row V), opt-in: only with `--frame-query`, after that read passes, `verify` runs the frame cleaner's statements
W, L and K, as the cleaner runs them, against the full frame view of the same records,
over the root's `artifacts\` and `kept\` listings (directory entries only: no frame
file is opened, hashed or read) at one clock, within the same deadline
([ledger-store.md](ledger-store.md), "Frame cleaner", the offline check). A
difference is `ledger_index_mismatch` of `verify_frame_query` with the frame's
`artifact_id` and the answer's differing `field`, and fails the pass; a frame index
that does not cover the ledger fails it the same way (`frame_refs_incomplete` in the
developer text). A pass prints one stderr line, `INFO actingd:
ledger_maintenance_completed verify frame_query_live=<n> frame_query_kept=<n>
frame_query_accounted=<n>`: the live and kept frames compared and the safe
differences accounted; the receipt is unchanged. The check builds the full retention
index of every record on top of the complete read and runs the statements unpaced, all
inside `verify`'s deadline, so on a large ledger it may fail with
`ledger_read_budget_exceeded` where the read alone passes; that is why it is opt-in.
Without the flag `verify` builds no retention index, runs no statement, lists no
frame store, resolves none of the check's keys and prints no extra line: the read, the
findings and the answer of `verify --full` are those of the complete read alone. The Runtime never runs
this check. A Missing (Segment) or candidate root keeps the full status read under
the limits without the flag. With the flag such a root is refused with
`maintenance_arguments_invalid` (Fail Loud, fix round 1b) right after `verify` classifies
it by its keyed meta row: before the State digest and the status read, with nothing
written but the owner journal's records that every maintenance pass appends. When reached,
the ledger reads of `backup` (including its binding read), dry-run, import and restore still
return `ledger_read_budget_exceeded` for a root beyond their read limits; such a
root needs `RuntimeHost::maintain_ledger` with explicit limits (at most 1,000,000
events, 4 GiB, 600 seconds). The CLI takes no limit options.

Workflow #375 R5a: no opening of a formal root reads artifact material. Startup,
`unlock-owner` and every maintenance pass (`verify`, `status`, `backup` with its
binding read, `dry-run`, `import`, `restore`'s checks) never open, hash or stat a
referenced file. A reference with an authenticated eviction proof takes the proof's
state (`Evicted`, `PendingEviction`, or `FailedEviction` for a `Failed` outcome, which
no longer stops an opening); any other reference is `Unrecorded`, so a missing or
damaged artifact never stops startup or `verify`. Row authentication, the hash chain,
the keyed head and the retention replay are unchanged. A formal `verify --full` refuses only
the retention state the ledger itself leaves unsettled: an eviction intent without its
outcome, which only the next actingd start completes. It fails with
`maintenance_artifact_material_unavailable`, whose value `count` is the number of
distinct pending artifacts (the developer text says `pending_evictions=<n>`;
start actingd once so that it finishes the eviction, then run
`verify --full` again); `Unrecorded`, `Evicted` and
`FailedEviction` pass. `verify` without `--full` does not look: it reads no retention state.
A Segment root still refuses any eviction. After the writer
open, the started daemon writes the daemon lines of `ledger_opened` (info) on
stderr, never as a Ledger event (Workflow #378 A6a; it replaced the stdout line
`actingd ledger_open …`), with the values `event_count`, `artifact_count`,
`artifact_bytes`, `worker_count`, `sql_read_ms`, `verify_ms`, `material_ms`,
`restore_ms` and `timeout_ms` (the deadline; from P0-LO the configured
`ledger_observer.open_timeout_ms`, and a slow open's warning `ledger_open_slow` follows
it, [ledger-observer.md](ledger-observer.md) §15). A failed open carries the same
values as the `note` link `ledger_open_measured` of its failure. Material is never
read, so `artifact_count`, `artifact_bytes`, `worker_count` and `material_ms` are
always 0. A failed formal `verify` carries the same `ledger_open_measured` note
link, and its developer text names the read's phases as `ledger_open events=<n> …
restore_ms=<ms> deadline_ms=<ms>`.

Later startup steps keep
their own bounds: instance-fact and agent-dispatch recovery each query the full
history from the writer within its 10 second command timeout, and a restart
fails with `policy_scheduling_outcome_capacity_exceeded` when more than 16,384
distinct (catalog task, instance) pairs have a completed policy run that
references outcome keys; only each pair's latest completed run is re-verified.

## Portable evidence

`GlobalLedger::open_evidence(GlobalLedgerEvidenceConfig::new(state_root), verifier)`
accepts an explicit state root and selects from formal database metadata. One
verified immutable snapshot supplies events, query/page, latest position and
signature input. Actual writer metadata is read from the canonical lock;
Absent/Locked/unknown observations remain distinct from a closed owner.

Forensics open/export, event/task/performance/stability reports and signature
replay use this reader. SQLite reports its backend and completeness while Segment
byte snapshots, repair counts and tail observations are explicitly not applicable.

On an SQLite root, forensics open/events/chain/tail/repairs/performance open the
ledger with the same record authentication but read no artifact material; open
reports `artifact_material_complete` as `null`. Of a ledger some of whose records were
reclaimed, open and export also say what was not told and not checked, as `verify`'s
receipt does (`reclaimed_unreadable_segments`, `retention_unchecked`, since 0.12.206;
[ledger-observer.md](ledger-observer.md) §11.12). Stability, task-evidence and export
verify each artifact separately. An artifact whose file does not exist (Workflow #375
R5b: a frame deleted by hand) is listed once in `material_missing` (export: a
`material_missing:` line) and is neither a failure nor a gap; the reports and the
export complete, and no later projection reads it. Other material failures enter
`failures` and a gap without de-duplication: one damaged artifact appears once per
referencing event at opening, without a source sequence, and again with its source
sequence when a report projects it. Export fails with an error naming each failed
artifact and withholds all content. One damaged artifact no longer fails the whole
snapshot. Artifact identity conflicts remain fatal; a failed eviction is reported as
`eviction_failed`. Segment roots keep their existing behavior.

Segment reports retain their original physical meaning. Saved-artifact OCR holds
the source writer lock, rejects the target root, requires a closed source whose
keyed head row and declared prefix authenticate (a segment source is read whole)
and a valid through-sequence, and preserves exact artifact/capture causality
(`contracts/saved-artifact-ocr.md`).
Package loading and OCR evaluation keep their existing entry semantics.

## Stage boundary

The existing storage/owner/artifact specifications cover source preservation,
dry-run rollback, idempotent import, marker corruption, normal startup and empty
root restoration using fixtures under CI. The existing SQLite process boundary
continues to prove committed append replay. Actual migration, process interruption
of import, old production writer inactivity and operational backup/restore remain
separate migration evidence; no real state/key/device execution is implied.
Database-internal Ledger/State transactions belong to S4 and full legacy code
retirement belongs to S5.

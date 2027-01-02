# Runtime database owner

`actingcommand-runtime-database` owns the SQLite connection, its mutex, database
path and integrity key. Runtime shares one `Arc<RuntimeDatabase>` with its typed
state facade. `runtime-state` owns the business schema, documents, projections,
revision/CAS rules, release files, pointer consistency and transaction boundaries.
GlobalLedger shares this database through the
[private ledger store contract](ledger-store.md) and owns coordinated writes.

## Construction and file ownership

The Host creates fresh storage through `RuntimeStateStore::open_database` and
opens existing Runtime storage through `RuntimeDatabase::open_existing_for_start`
(#422 LN-8; `open_existing` before it). It injects the same owner into State using
`from_database`.
`RuntimeStateStore::open` provides the same assembly for existing callers. Each
assembly opens one connection; facades share that owner rather than reopening it.
The Host's existing OwnerGuard continues to arbitrate process ownership.

`RuntimeDatabase::open_existing_unchecked(root)` opens existing storage
read-only, with the same path, key and connection checks as
`open_existing(root, true)`, but without `quick_check(1)`. Only the
`check-config` catalog preview uses it, for its selected ledger read and its
State view, and the range opening of the offline `actingledger events` and
`export --performance` (`GlobalLedger::open_range`, Workflow #411 A4), and the
bounded offline snapshot of an SQLite root (`GlobalLedger::open_metadata`, #422
LN-OFF-1, since 0.12.32), and `ledger-maintenance verify` without flags (#422
LN-VERIFY, since 0.12.36): every row they read is authenticated on its own.
The Lab's `recognition-regression` opens through it a second time (#285, since 0.12.206;
`GlobalLedger::reclaimed_runs_offline`), for the format's number and the run's own rows of
`ledger_reclaimed_runs`, which only say why a frame has no original record.
`verify --structure` (since 0.12.195) opens through it too, reads no row's content and then
runs the whole-file check itself (`check_structure`, below).
`ledger-maintenance usage` (#285 D2a) uses it under both offline locks after measuring the
main file and WAL. It authenticates only the ledger head, then samples lengths, not contents
([ledger-maintenance.md](ledger-maintenance.md#capacity-of-a-stopped-formal-root)).
`ledger-maintenance archive-plan` (#285 D2c) uses the same read-only source opening and
authenticates the exact records of its bounded segment. It writes no archive and does not
change how SQLite handles its WAL or shared-memory files
([ledger-maintenance.md](ledger-maintenance.md#measuring-one-ledger-segment-in-memory)).
`open_existing_for_backup` (#285 D2b-II) opens the source read-only with the same path and
key checks. A formal ledger already over the page budget can be refused before `quick_check(1)`;
every successful open runs that check on the same connection
([ledger-maintenance.md](ledger-maintenance.md#backup-and-restore)).
Every other `ledger-maintenance` pass, `verify --full` and a root that is not formal
among them, and the other forensic readers open through
`open_existing` and keep the whole-file check.

`RuntimeDatabase::open_existing_for_start(root)` (#422 LN-8, LEAN-L §3.2 step 1) is
the Runtime start's open of existing storage: read-write, with the same path, key,
connection, journal and synchronous checks as `open_existing(root, false)`, but
without `quick_check(1)`, whose time grows with the file. The start reads only the
ledger's keyed meta row, the end of its rows, its newest records and its indexes,
each authenticated ([ledger-store.md](ledger-store.md#open-ownership-and-append-durability));
`ledger-maintenance verify --full` and the background re-check (LN-9) keep the whole-file
check. A fresh root's construction below still runs it, over the database it has
just created. `actingd unlock-owner` opens through it too since 0.12.205 (#285 S2), for the one record
it writes ([actingd-unlock-owner.md](actingd-unlock-owner.md)).

**A read of the whole file** (#285 S2, since 0.12.205). `RuntimeDatabase::admit_whole_read(root,
limit_bytes)` adds the lengths of the main file and its write-ahead log, opens neither, and refuses
files longer than the limit with `state_database_whole_read_too_large` (`actual_bytes`,
`limit_bytes`); files as long as the limit pass. A command that has the whole file checked, or keeps
every record in memory, asks it first, for no deadline stops that check:

- `ledger-maintenance verify --full` and `--frame-query` of a formal root: 4 GiB, and then no read but
  the keyed meta row that says the root is a formal one
  ([ledger-maintenance.md](ledger-maintenance.md));
- `actingledger`'s `open`, `chain`, `tail`, `repairs`, `frames`, `signatures` (each of its two roots)
  and `export` without `--performance`: 4 GiB, unless `--whole-ledger` is given
  ([ledger-store.md](ledger-store.md));
- the Lab's `recognition-regression` and `resource restore`, whose state root is the one a Runtime
  recorded on: 4 GiB, with no switch around it ([recognition-regression.md](recognition-regression.md),
  [resource-restore.md](resource-restore.md));
- a signature match of the running Runtime: 512 MiB of its input root
  ([diagnostic-signatures.md](diagnostic-signatures.md)).

**One table at a time** (since 0.12.200; until then #422 LN-9's `RuntimeDatabase::quick_check`, one
`PRAGMA quick_check(1)` over the whole file). `RuntimeDatabase::tables(connection, operation)` names
the file's tables, the schema's own (`sqlite_schema`) first and the others in the order they were
created, and `RuntimeDatabase::quick_check_table(connection, table, operation)` runs `PRAGMA
quick_check(<table>)`, that table with all its indexes, on a caller's own connection to the file,
outside any transaction, so that its read snapshot ends with the table. The Ledger's background scrub
runs them on its read-only snapshot connection (`read_snapshot_connection`), at an interval of its own
and until the write-ahead log passes its limit ([ledger-observer.md](ledger-observer.md) §15). A table
that does not check is `state_database_corrupt`, a failed statement `database_maintenance_sql_failed`,
both of the caller's operation. SQLite checks the list of the free pages with `sqlite_schema` alone. All
tables together leave out three things that the check of the whole file finds: a page that two tables
use, a page in the list of the free pages that a table uses all the same (but for `sqlite_schema`
itself), and a page that nothing uses. On a read-only connection SQLite drops every `CHECK` constraint as it reads the
schema, so there the check covers the tables' and indexes' structure, `NOT NULL` and the columns'
types, but no `CHECK` constraint; `open_existing(root, true)`, which `ledger-maintenance verify
--full` uses, is such a connection too.

Since 0.12.205 `RuntimeDatabase::table_check_bytes(connection, operation)` gives about how many bytes
that check reads of each table, by name, without reading the tables: of each tree of the file it reads
the way down to the first leaf (a few pages, through SQLite's `dbstat`) and scales what all of them
come to to the pages the file has in use. A table with a damaged page on that way is left out; a
statement that fails is `database_maintenance_sql_failed`. `RuntimeDatabase::wal_generation(operation)`
reads the first salt in the header of the log's file, another number each time the log has started
again from its beginning; `None` while there is no header. The Ledger's background scrub and its copy
of the log use both, only when told to estimate ([ledger-observer.md](ledger-observer.md) §15).

`RuntimeDatabase::check_structure(look)` (since 0.12.195) is `ledger-maintenance verify
--structure`: `PRAGMA quick_check(100)` on the owner's own connection, without a time limit. It asks
`look` before it begins and every thousand steps, stops at the first `true`, and answers sound,
damaged (SQLite's texts, a tree's table or index named, and whether the check ran to its end) or
stopped ([ledger-maintenance.md](ledger-maintenance.md), "The structure of the whole file").

**How large the file is** (since 0.12.205). `RuntimeDatabase::file_usage(operation)` is how large the
database is while the Runtime runs: the lengths of its file and of its write-ahead log's, as the file system
answers them, and its page size, pages and free pages, which SQLite keeps in the database's first page. It
opens a read-only connection of its own (`read_snapshot_connection`) for one short read transaction, so it
waits for no commit and none waits for it, and it reads that page and the schema's alone: as many for a file
of a hundred gigabytes as for an empty one. A length that cannot be read is `state_database_inspect_failed`,
a failed statement `database_maintenance_sql_failed`, both of the caller's operation. The Runtime reads it
for what its `status` shows ([capacity-admission.md](capacity-admission.md), "How much is stored and how
long the disk lasts"); `ledger-maintenance usage` measures a stopped root by `open_existing_for_usage`.

**A new file gives its free pages back** (Workflow #285 R4, since 0.12.206). The file of a new root is
created with `PRAGMA auto_vacuum = INCREMENTAL`, so that the pages its deleted rows leave can be given back
to the disk a few at a time. Nothing does that yet, and only a file without a page takes the setting in: a
file that is there when a root is opened stays as it was made, whatever opens it.

**A database written anew** (Workflow #285 R4, since 0.12.206; `ledger-maintenance reclaim-build`,
[ledger-maintenance.md](ledger-maintenance.md)). `DatabaseRebuild::create(source, folder, settings,
operation)` creates `runtime-state.sqlite` in an existing folder that has none, with the page size of the
database it is made from and the setting above, and holds the one connection that fills it: without a
journal and without waiting for the disk, for the file is worth nothing before its last row, with SQLite's
temporary files in the folder the caller names, as much memory as it gives and as many more threads to
sort with as it says. `finish` puts it into
write-ahead log mode, closes it and waits until it is whole on the disk. The integrity key is not copied:
`RuntimeDatabase::open_rebuilt(folder, operation)` opens the new file read-only with the key of the
database it is called on.

**A database put in the place of another one** (Workflow #285 R5, since 0.12.206; `ledger-maintenance
reclaim-swap` and `reclaim-undo`, [ledger-maintenance.md](ledger-maintenance.md)). Whoever holds the root
and has closed every connection moves a database file by its name alone: `move_database_file(from, to,
operation)` never writes over one that is there, so the file is in one of the two folders at any moment.
`move_empty_sidecars` moves the log and its index, and only while the log holds nothing. `admit_moves` tries
beforehand, with an empty file, that one can be moved between the folders, which have to be on one volume.
`merge_log(root, operation)` copies the log into the file once. `RuntimeDatabase::open_with_key_of(root,
folder, operation)` opens the file in a folder read-only with the key of a root that may have no database
itself. Where a system lets a program wait for a folder to be on the disk (not Windows, see below), each move
waits for both.

**Which ledger rows were read** (Workflow #285 R4, since 0.12.206). After
`RuntimeDatabase::keep_read_rows` the sequences the Ledger notes with `note_read_row` are kept in memory,
one bit for each, and `read_rows` gives them; until then noting one does nothing. Only a rehearsal asks for
it (`ledger_observer.start_read_log_path`, [ledger-observer.md](ledger-observer.md) §15).

State database construction preserves this order:

1. Validate the bootstrap seed length (16–1024 bytes), create and validate the root.
2. Run the state-owned release-blobs preparation callback. This happens before
   key/connection creation, preserving the original file and error ordering.
3. Inspect any existing database path; load or create the 32-byte key.
4. Open SQLite; set its five-second busy timeout, for a file that was not there incremental
   auto-vacuum (before WAL, whose first page would settle it), foreign keys, WAL and FULL
   synchronous mode (the connection's standing level; see `set_commit_sync`
   below); execute the state-supplied schema and check the existing
   `state_meta` version; run `quick_check(1)`.
5. Construct the state facade and validate every typed document, projection,
   release and pointer relation through its existing validation path.

`contracts/sqlite/schema.sql` (embedded by `crates/runtime-state`) remains unchanged.
The state owner supplies the existing nine-table DDL and version to database
construction. The database owner performs that initialization and metadata check;
schema semantics remain with state.

The files remain `runtime-state.sqlite` and `runtime-state.key`. Existing state
filename constants refer to the database owner's constants. State retains the
`release-blobs` directory and its file copy, hashing, publication and cleanup
behavior. Database/key path checks retain the existing regular-file/directory
and symlink/reparse rules. The existing platform-specific directory-sync behavior
is preserved for both owners' respective files.

Host startup acquires OwnerGuard, constructs the shared database and State facade,
opens ArtifactStore and the verified Ledger writer, and assembles the Provider and
monitor registry before Policy and state/projection reconciliation. Failures unwind through
the existing owners and error path. There is no new database thread or control
entry; the connection's lifetime ends when its final shared owner is dropped.

## Scoped connection and integrity services

Database access returns a lifetime-bound `MutexGuard<Connection>` to the internal
typed owner. State retains the guard for exactly the existing operation scope.
State-owned transactions retain explicit begin, commit and rollback boundaries;
coordinated work borrows the Ledger transaction without committing it. Domain
validation and SQL request errors remain state-owned.
The SQLite busy timeout applies to SQLite lock contention; it does not establish
a timeout for acquisition of the Rust mutex.

`set_commit_sync(connection, CommitSync)` is for the Ledger only: while holding the
guard and outside a transaction, it sets `synchronous` to `NORMAL` for one
observational event transaction and back to `FULL` before the guard is released
(see [Durability classes](ledger-store.md#durability-classes-workflow-191-i)). Each
call prepares a fresh statement, never a cached one, because SQLite applies the
level while preparing; it then reads the level back (`1` for `NORMAL`, `2` for
`FULL`). Any failure is `state_database_sync_config_failed` (`set_commit_sync`,
detail `sqlite=<extended code>` or `readback=<n>`). The database is marked relaxed
before `NORMAL` is set and unmarked only after `FULL` is read back; while marked,
`connection` and `try_connection` refuse every caller with
`state_database_sync_relaxed`, so State never runs below `FULL`.

`integrity_tag` reads the immutable key without acquiring the connection mutex.
Row validation and transaction callbacks can compute tags while holding the
connection guard. Callers must not reacquire that same mutex within its scope.
Client-facing contracts remain typed Runtime requests, with no SQL connection
or statement in the wire/API data. The existing client dependency guard also
covers the database owner, and the generic Runtime identity guard covers its root.

Tags retain `actingcommand-keyed-integrity-v1\0`, the same length-prefixed domain,
key and field bytes, SHA-256 and `sha256:` hexadecimal output. Each length remains
a big-endian `u64`; state still selects the domains, fields and ordering. Existing
keys are read unchanged even if a later bootstrap seed differs. A missing key
beside an existing database fails instead of creating a replacement key. First
creation retains the original seed/time/process derivation and write/sync sequence.

## The write-ahead log

Every connection opens with SQLite's default: a commit that leaves 1 000 pages or more in the log
copies it into the database file, as far as no reader's snapshot holds it. The Runtime's Ledger
writer turns that off on the shared connection while it runs (since 0.12.193;
`set_commit_checkpoint(connection, CommitCheckpoint::Never, operation)`, read back, a failure
`state_database_config_failed`) and copies the log from a thread of its own, on the read-write
connection `wal_checkpointer(operation)` opens for that alone (`synchronous` `FULL`):
`WalCheckpointer::copy` is one `PRAGMA wal_checkpoint(PASSIVE)` and answers the log's frames and
how many of them are copied, or that another connection's checkpoint was under way. When to copy,
and what is said when it fails or the log stays long, is the Ledger's
([ledger-observer.md](ledger-observer.md) §15). Two connections that write and checkpoint one file
at the same instant need SQLite 3.51.3 or later (its WAL-reset fix); the bundled one is 3.53.2.

## Release transactions and legacy provenance

Runtime stages a generation with `ReleaseStaged` and its source reference in the
Ledger writer's transaction. Activation and rollback preserve the durable intent;
the pointer, pointer history, transition, source reference and corresponding
outcome then commit together. The Release critical entry uses the existing event
family, outcome type, identity links, action and effect predicates. Only confirmed
rolled-back State work permits a `NotPerformed` failure. A COMMIT error remains an
error with its original detail and observed disposition; it never produces a
success response or an opposite outcome. Live publication follows COMMIT.

State prepares and verifies immutable release bytes under the Host's state write
gate before submitting work to the writer. Borrowed `RuntimeTransaction` apply and
observe operations validate metadata, hashes, tags and the prepared SQL baseline
without acquiring the database lock again or reading files. State retains unused
content-addressed blobs after a failed SQL transaction for verified reentry.
Active-release and artifact resolution check the committed source relationship
before returning the selected generation or verifying its bytes.

The first Release recovery freezes `release.legacy.baseline` through the existing
`StateMigrated` construction from `release.state.v1` to `release.atomic.v1`.
Its immutable document contains the member count, deterministic member digest and
active pointer. `release.legacy.members.v1` contains the individually enumerable
generation identities and manifest digests, complete committed transitions, and
pointer history. Enumeration is bounded to 16,384 members; the existing 1 MiB
document and 64 KiB projection-entry limits remain in force. Revision order,
previous pointers, target manifests and rollback eligibility establish the
history chain independently of the order in which recovery facts are appended.

Capture requires absence of every State boundary component and the corresponding
Ledger boundary fact. Freeze binds its actual Ledger position inside the same
transaction and permanently reserves the Release write path. Recovery validates
the immutable document, migration, historical revision and each member on every
entry. It binds already present verified facts or appends the original staged or
`Recovered`/`ReplayedCommitted` outcome only for a frozen committed member. Such a
legacy member may have no intent. Atomic admission follows closure of every
required source; an unresolved intent retains its unknown effect and closes
startup. Partial recovery resumes against the same baseline. Generic State
document, migration, rollback and projection writes reject the reserved key and
namespaces. Standalone State specifications construct their legacy history before
the first Host recovery boundary.

## Error and validation contract

Physical errors retain their existing `state_*` code and operation, including
`open_runtime_state`, key failures, schema/version failures, quick-check failure
and the caller operation on a poisoned connection. `RuntimeDatabaseError` carries
those two fields; state maps it to its existing Fatal class. Domain Request/Fatal
classification, SQL operation-specific error mapping and public formatting remain
unchanged. Database errors expose no key or file contents.

The existing runtime-state document, projection, legacy-document migration,
integrity-key/reopen, release-file, pointer rollback, replay and concurrent revision
specifications exercise the delegated owner through the same state assembly.
Host specifications exercise the shared construction at startup. S0's corpus and
the existing structural guards continue in native CI. This extraction adds no
test function or local product execution.

Operational maintenance and integration follow their assigned stages in the
[S1–S5 acceptance map](ledger-store.md#s1s5-ownership-and-acceptance-map).

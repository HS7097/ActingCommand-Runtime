# Runtime watchdog

The Runtime watchdog (Workflow #374) starts the Runtime of a single-location root
(from v0.12.1, Workflow #390 WD-1; a root of the A/B layout, which it began with, is
refused since 0.12.200, see "Layout") again when it is gone
without a formal close: a crash, a closed console window, an end in
Task Manager, a reboot; and when its last start ended in an error, a held start that
stopped among them (Workflow #381 A, #378 A6a). It never starts a Runtime that was
closed formally, that is alive, that the installer is working on, or whose last start
ended in a fatal outcome; those stay down, and the fatal case stays down loudly. Task
Scheduler runs one tick a minute through `<root>\tools\actingwatch.exe`. From Workflow #434
LAB-4 the watchdog is the crate `crates/watchdog`: `actingwatch.exe` runs the tick in its own
process (see "Launcher"), and the Lab's rescue rows `alive`, `watchdog install` and `watchdog
uninstall` run the same code ([lab-two-entries.md](lab-two-entries.md) §7, §8.1); `actingctl
watchdog` ran it too until LAB-7 (0.12.168) deleted actingctl.

The watchdog reads the ledger never and writes it never. It adds no event type, no
fact and no persisted Runtime structure. It is a read-only consumer of `owner.lock`
(it never locks it), `runtime-info.json` and the `state_root` of the root's
`actingd.config.json` and, from #411 A66, its
`watchdog.start_window_ms` (see "Start window"); of `install\active.json` it asks only whether it is
there. Its own memory is the
operational file `<root>\watchdog\state.json`, outside the ledger (below).

## Commands

Each acts on one root and prints one report on stdout (see "Exit codes").
`<root>\tools\actingwatch.exe` runs them for the root it lies in (below; `run-once` is its tick,
without a word), and the Lab's rescue module runs `status` (its row `alive`), `install` and
`uninstall` (`watchdog install`, `watchdog uninstall`) for its own root.

| Command | Effect |
|---|---|
| `status` | Read-only: what `run-once` from the task would decide now, plus attention outcomes (below). It writes nothing and takes no lock but a momentary shared probe of `install\writer.lock`, only when a start would be considered. |
| `run-once [--from-task]` | One tick. `--from-task` is passed only by the launcher; it selects the start method and enables the gap grace. |
| `install` | Registers or refreshes the task (below) and creates `<root>\watchdog\`. Idempotent. |
| `uninstall` | Deletes the task; every file under `<root>\watchdog\` stays. `was_registered` says whether there was one. The root need not be a working installation any more. |

Until 0.12.200 a process that ran with an inherited installation (started through a fixed entry)
was refused with `watchdog_root_mismatch` when that installation's root was not the root it acts
on; no program inherits an installation any more, and the code is retired.

From LAB-4, `<root>\tools\actingwatch.exe status|install|uninstall` answers the command of that
word for the root it lies in (until LAB-7 as `actingctl watchdog <word> --root <root>` did, with
the same report, codes and exits); it takes no `--root`. Another word is
`actingctl_usage_invalid`, and a program that is not `<root>\tools\actingwatch.exe` is
`watchdog_launcher_misplaced`, each as the Lab's result line (`crates/lab-ops`' `cli_line`),
exit 1.

**Where a subcommand of actingwatch prints** (LAB-4 fix 1). actingwatch is a GUI-subsystem
program, which Windows starts without standard handles in its parent's console. Started with a
word, it first attaches to its parent's console when there is one
(`AttachConsole(ATTACH_PARENT_PROCESS)`, through `actingcommand-host-metrics`'
`standard_handles::attach_parent_console`, so actingwatch itself still forbids unsafe code):
the report line, the developer line and any `DIAG actingctl:` line (the lines keep that prefix)
then appear in that console, on its stdout and stderr. Handles the parent gave it
(a redirection or a pipe) stay as they are and receive the same lines; a parent without a
console (Explorer, a GUI) leaves nothing to attach to, and nothing is shown. The exit code is
set on every path (0, 1 or 2 by the top's category; 1 for a refused command line). An
interactive cmd or PowerShell does not wait for a GUI-subsystem program: its lines may come
after the next prompt, and `%ERRORLEVEL%` or `$LASTEXITCODE` does not hold its exit. Wait for
it to read the exit: in cmd `start /wait "" <root>\tools\actingwatch.exe status`, then
`%ERRORLEVEL%`; in PowerShell `(Start-Process -FilePath <root>\tools\actingwatch.exe
-ArgumentList status -NoNewWindow -Wait -PassThru).ExitCode`. The task's tick (no word) attaches
to nothing and stays windowless.

## Layout

One layout qualifies, the **single-location root** (Workflow #390 WD-1, v0.12.1):
`<root>\runtime\BUILD-MANIFEST.json` is a file (the mark of an executable root, as
for `packs` and `mcp-serve`). Its config is `<root>\actingd.config.json`, read with
a bound (1 MiB): one that cannot be read, is larger or is not
JSON is `watchdog_config_unreadable`.

Since 0.12.200 a root that holds `install\active.json`, whatever the file holds, and a watchdog
that itself runs from an A/B installation, are refused as the installer refuses such a root,
`install_command_refused` with `layout_ab_unsupported`
([install-cli.md](install-cli.md), "A root of the A/B layout"); a root with neither mark is
`watchdog_layout_unknown`. `status` and `run-once` answer `watchdog_misconfigured` with either as the
cause (row 1), and `install` refuses with it; `actingwatch.exe` of such a root ends before its tick or
its answer with the refusal itself, one line of `watchdog.log` or its output, exit 1.

The state root is the config's `state_root` and must
be absolute (`watchdog_state_root_invalid`). The report names the layout and the
config (`layout`, `config`; see "Exit codes").

A single-location root's installer is the Lab's rescue module (Workflow #421, Workflow #434
LAB-3; [install-cli.md](install-cli.md)). It, and any deploy or successor script that replaces
the root's `runtime\` or `tools\`, holds `install\writer.lock` exclusively for the
whole replacement (creating the file when it is missing), or disables the task first.
While the lock is held the launcher runs nothing and a tick answers
`watchdog_installer_busy` (row 7a). While `install\current.json` names an unfinished
installer update or rollback (or its undo), a tick that would consider a start answers
`watchdog_installer_unfinished` (row 7a″; the kinds and the one exception: "Observation", U). The manual start (`start::start`), which the Lab's
`restart` runs, takes the root's configuration and refuses a root of the A/B layout as above.

## Observation

1. **L**, `<state>\owner.lock`: a read refused by the owner's lock (os error 33) is
   *locked*; a read is *unlocked*; no file is *missing*.
2. **J**, the last complete owner record: a v1 or v2 record, or the checkpoint's
   `last_record` when the checkpoint is the last line. A torn tail is ignored. Any
   other schema is `watchdog_journal_unrecognised`. J carries `owner.lock`'s
   modification time. For row 6′ only, every owner's last record too (one per run of
   records of one epoch, the checkpoint's `last_record` included); a complete line
   that is no owner record is then `watchdog_journal_unrecognised`.
3. **Live owner**, with L locked only: the owner that `runtime-info.json` names
   answers a health request through the Runtime client. Health records nothing.
4. **F**, with L unlocked and a record only: among `actingd-*.log` in `<root>`, in
   `<root>\watchdog` and in the console's log directory
   `%LOCALAPPDATA%\ActingCommand\logs` (the task runs as the same user; actingd's
   fallback log lies there too) modified at or after J's time minus 2 s, the newest
   whose last 64 KiB hold a terminal outcome: the last `OUTCOME actingd:` or
   `OUTCOME acforward:` line that holds an outcome envelope (Workflow #378 A6a). A
   terminal outcome whose `install_root` names another installation is not this
   root's; one without `install_root` is every root's. A log without one is passed
   over for the next older log. actingd's last daemon line is its terminal outcome:
   `runtime_stopped` after a requested stop, `runtime_stopped` followed by the
   stopping condition after any other stop, or the refusal that ended a start (a held
   start that stopped among them).

   **A log's modification time is the file's own** (WD-MT, Workflow #421 INV-1119, since
   0.12.28). An observation lists the candidate logs once: F, the test for a log written
   during the closed epoch (row 6 or 6′) and row 6′'s look-back read that one list. When
   `status` (and so the `overview` block) decides a formal close (row 6), it lists them once
   more, the same way, for its close evidence (`watchdog_formal_close_unlogged`), and reads F's
   log once more, the same way, for `last_shutdown` ("Exit codes"). Each log's
   time is read from the file itself (`fs::metadata`, which opens it without data access, so
   no sharing mode of the writer refuses it, and reads through that handle), not from the
   directory listing's entry. Only when that open is refused as access denied (an access
   control list that denies reading the file's attributes) does Rust's `fs::metadata` fall
   back to the directory entry's data. NTFS does not refresh a directory entry as the file is
   written: the entry catches up when the last handle to the writing file object closes, and
   also whenever any other process opens and closes the file. So while another process holds
   a log open (on 2026-10-29 an adb server that had inherited actingd's stdout and stderr) and
   nothing else opens it, the entry keeps the time the log was created: the stop that ended in
   an error was read as a formal close (row 6) for 35 minutes, until another process opened
   and closed the err log. A log's tail is read through its own open handle, so its size is
   the file's own too. A log whose time cannot be read is
   `watchdog_log_unreadable` (`path`); a log gone between the listing and the read is passed
   over. The installer's shutdown evidence reads the same list the same way, and its
   rollback gate dates a start log without a time in its name by the file's own modification
   time. Since 0.12.28 actingd also makes its own stdout and stderr not inheritable at its
   start, so no child it starts keeps its log open ("Logs held open" below).
5. Only when a start is considered:
   - **W**, `install\writer.lock` tried shared. Held exclusively means acsetup is
     working. A free lock stays held shared until the tick ends, so acsetup cannot
     enter between the check and the start ("writer is occupied", retryable). No file
     counts as free.
   - **Selection**: `install\active.json` looked for again under that shared lock; one
     that appeared since the tick resolved the root, whatever it holds, is a changed selection:
     the tick stands aside (row 7a′).
   - **U** (Workflow #421 INST-1), `install\current.json` read under that shared lock:
     an installer update or rollback (or its undo) that is unfinished, named by its
     `operation_id`. The file is absent when none is; an unfinished `release stage` or
     `adopt` changes only `install\` and is no U (INST-1b-F fix round 1); one that cannot
     be read or names no operation id is `watchdog_installer_unfinished` too, without the
     id: the watchdog never starts a root whose installer state it cannot read.
     **The pass list**: the code lists the kinds that are *no* U, `release_stage`, `adopt`,
     `stop`, `start`, `release_hold` and (External runners L3, since 0.12.198)
     `runner_host_place`, and every other kind is a U. A kind this build does
     not know is unreadable and stands aside. C3 fix round 1: a `pack_place` whose journal
     (`install\operations\<id>.json`) says it placed and checked every item and owes only the
     release of its hold is no U either; a journal that cannot be read or is of any other shape
     keeps it a U ([install-cli.md](install-cli.md), "A placement's release owed").
     **One U is started beside** (since 0.12.205): a conditional handset binding, of one instance or
     of a group, or an addition or removal with `--hot-only`, whose journal says that its swap is
     `done` and its apply `started`, with no answer, or a success, received or found and no return,
     hand-back or undo begun. Its files are all in place, and the Runtime it asked is gone. The tick
     names it ("Exit codes", `unsettled_operation`): `op resume` settles it
     ([install-cli.md](install-cli.md), "Settling a change whose Runtime is gone"). Without an answer
     it stays a U for the Lab's `restart`, which would stop a Runtime that may still be answering;
     with a success `restart` goes on beside it too. It stays a U for every other reader, and every
     other state of these operations, a recorded refusal among them, stands aside.
   - **P**, processes named `actingcommand-actingd.exe` whose executable path is under
     `<root>\` (case-insensitive), or whose path cannot be read, through a CIM query
     in a hidden Windows PowerShell. The same query reads the last boot time
     (`Win32_OperatingSystem.LastBootUpTime`) for the gap grace. #503 HALT-1 (0.12.87): when
     that query fails or times out (60 s), P is read a second way that uses no WMI, the
     operating system's process list (`CreateToolhelp32Snapshot`: names and pids, and the image
     path where a limited query can read it); a process with the daemon's name whose path
     cannot be read counts as under the root. The second way reads no boot time, so that tick's
     gap grace opens on the gap alone ("Gap grace"). P is unknown (`process_probe_failed`) only when both ways
     fail.

## Decision

First match wins.

Each decision is one registered code; its category sets the exit (Workflow #378 A5,
"Exit codes").

| # | Condition | Decision | run-once exit | Log, on change |
|---|---|---|---|---|
| 1 | layout, selection, config, state root, journal, logs or state file unreadable; root mismatch | `watchdog_misconfigured`, the failure as its `caused_by` link and `failure_code` | 1 | ERROR `watchdog_misconfigured` |
| 2 | L locked, the owner answers | `watchdog_alive` | 0 | INFO `watchdog_formal_start_observed` when the watchdog did not start it |
| 2′ | L locked, no answering owner (starting, `ledger-maintenance`, `unlock-owner`) | `watchdog_owner_lock_held` | 0 | INFO |
| 3 | no journal, or no record yet | `watchdog_never_started` | 0 | INFO |
| 4 | J of an unknown schema | `watchdog_misconfigured` (`watchdog_journal_unrecognised`) | 1 | ERROR |
| 4′ | J active with `resource_disposition: unconfirmed` (retention) | `watchdog_owner_retained_unconfirmed` | 1 | ERROR; next step: a formal start, whose startup releases a retained owner whose process has exited |
| 5 | F's terminal outcome is an error (a held start that stopped, a lost start race, a start refused with an error) | a start is considered: rows 7a-7f | as rows 7a-7f | as rows 7a-7f |
| 5′ | F's terminal outcome is fatal | `watchdog_fatal_hold`, the terminal outcome as its link | 2 | ERROR, once per log file |
| 6′ | J inactive, no candidate log written between its start and its close plus 2 s, and among the 16 owners before it the newest whose epoch a log covers (from its start to its close plus 2 s, or to the next owner's start) has a terminal outcome in the newest such log | rows 5 and 5′ for that terminal outcome | as those rows | as those rows |
| 6 | J inactive otherwise | `watchdog_formal_close` | 0 | INFO, once per epoch |
| 7a | W held | `watchdog_installer_busy` | 0 | INFO |
| 7a′ | selection changed | `watchdog_selection_changed` | 0 | INFO |
| 7a″ | U present: an unfinished installer update or rollback (Workflow #421 INST-1), or any unfinished kind off the pass list, but one that owes only its answer or its end (U above) | `watchdog_installer_unfinished` (warning; `install_operation_id` when U names one) | 0 | WARN |
| 7b | P present, under 10 minutes: a process that may be this root's daemon, seen by either way of P | `watchdog_runtime_process_present` | 0 | INFO |
| 7b′ | P present for 10 minutes or more | `watchdog_runtime_process_without_owner` | 1 | ERROR |
| 7c | exhaustion recorded | `watchdog_budget_exhausted` or `panic_unrecovered` (see "Budget") | 1 or 2 | ERROR |
| 7d | task tick inside the gap grace | `watchdog_grace` | 0 | INFO |
| 7e | 3 starts in the last 30 minutes, each of which spawned a process (see "Budget") | as row 7c, recorded | 1 or 2 | ERROR |
| 7f | otherwise (J active: a crash, a closed window, Task Manager, a reboot), P read by either way and empty | start: `watchdog_started_runtime`, `watchdog_start_failed` or, still going on when the tick's wait ends ("Start"), `watchdog_start_pending` | 1 when it failed, else 0 | WARN `watchdog_started_runtime`, ERROR `watchdog_start_failed` or INFO `watchdog_start_pending`, every attempt, and ERROR every tick whose P is unknown (both ways failed) |

Row 5 precedes row 6 because a stop by a condition also writes `active=false`. A
refusal before the owner lock was taken leaves J untouched and is still newer than it.
Among the fatal start refusals row 5′ holds down are, since Workflow #453 S11 (0.12.60,
[state-root-installation.md](state-root-installation.md)), `state_root_installation_mismatch`
(the configuration names a state root another installation recorded) and
`state_root_installation_record_invalid` (that record or the installation's identity file cannot
be read), both before the owner lock, so J stays untouched; after two starts raced the losing
start refuses with the first after the lock and closes the epoch it opened, which row 5′ holds
down as well. The watchdog itself reads neither file. Row 5′ also holds down a start refused, after
the lock, by a code the catalog files as fatal because the stored records it checks contradict each
other, pass their bounds or cannot be read as what they are, and would refuse every later start of
the same root too: of the release history in the state database and the ledger, for example
`release_pointer_history_missing`, `release_boundary_already_present` (its other records without the
baseline's document) and `release_transition_effect_unresolved` (a switch without an outcome),
`state_document_history_missing`, `catalog_migration_source_missing` (a catalog migration the
ledger does not record), `catalog_active_source_mismatch` (since 0.12.200: the active catalog the
state document names is not the one the ledger's records give), and of the old catalog pointer file
`active.json`, still to import,
`state_migration_content_conflict` (the state document it becomes already holds something else),
`state_migration_schema_conflict` (that document is of a schema the import knows neither as its old
nor as its new one) and `state_migration_state_conflict` (the import is recorded as made while that
document is still of the old schema); of the monitor registry's import,
`monitor_import_conflict` (the ledger
holds an import that does not follow from its earlier records), `monitor_import_source_conflict`
(`monitor.journal` is not the one imported) and `monitor_journal_too_large`; and of the persisted
scheduling pauses, `scheduling_pause_fact_invalid`.
Rows 5 and 5′ never see a terminal outcome of an earlier owner: every later owner
appended a record; only row 6′ looks back, past a close that no log covers. Rows 5
and 5′ read only the terminal outcome's category, never its code, operation or links
(Workflow #378 A6a): a fatal outcome holds, since only an external fix helps; an error
is a halt a restart or the person may fix, so the start rows, the budget among them,
decide as after a crash. A held start that stopped (`install_startup_stopped`,
`held_timeout`, `release_timeout`; Workflow #381 A R5′) and a lost start race
(`owner_conflict`) are errors like any other. A success, info or warning terminal
outcome leaves the journal rows to decide. Row 6′ (R5b) covers an installer that,
after such a stop, closed a maintenance owner without a log of its own: that later
record would otherwise hide the terminal outcome as a formal close. An owner that
closed formally ends in `runtime_stopped` (info), so it stays `watchdog_formal_close`.
A held start whose shutdown was accepted ended in `runtime_stopped` too, with
`install_startup_shut_down` (info, Workflow #378 A7-R) as its link, and actingd exited
0: a formal close (row 6) that the watchdog never restarts. Since Workflow #434 LAB-6S4a
(0.12.63) no start is held and a starting Runtime refuses a shutdown request as busy, so
nothing raises that code any more (retired); a log of 0.12.61 that carries it reads as before.
A process probe whose two ways both fail is `watchdog_start_failed` caused by
`process_probe_failed` (the first way's failure, with the second's as its `secondary` link), and
nothing is started: while either way may see a process that is this root's daemon, nothing is
started beside it. Such a tick leaves no state behind (#503 HALT-1, 0.12.87): the next tick
decides again from what it reads, and starts the Runtime once P is read empty and nothing else
forbids it (an installer's hold, row 7a to 7a″; the budget, rows 7c and 7e; the gap grace, row
7d). Each such tick writes its ERROR line, whatever the last line was: on 11-27 one tick could
not read P within 60 s and the 73 ticks after it, whose probes failed the same way, wrote
nothing, as the log-on-change held their repeats back.

### Upgrade-state close (Workflow #389 U-4; not before v0.12.x)

The installer's upgrade state (`runtime-interface.md`, section Upgrade state) closes
the Runtime for an upgrade, not as a stop. Its close is the one formal close the
watchdog brings back:

- The Runtime that accepts its own close in the upgrade state writes a marker on its
  owner-journal close record (an optional field of the owner record, named in
  `owner-journal.md`; the schema number does not change). A RequestShutdown close
  never carries it.
- A maintenance owner (`ledger-maintenance`) whose preceding record is a marked close
  copies the marker onto its own close, so the installer's cold ledger verification
  after the upgrade state does not hide it. The marker is used up when a
  non-maintenance Runtime owner starts; that owner's own close does not carry it.
- U-4 adds one row after rows 5, 5′ and 6′ and before row 6 (its number is U-4's):
  **J inactive and its close carries the upgrade-state marker → a start is
  considered: rows 7a-7f.** So a held installer (row 7a, `watchdog_installer_busy`),
  a changed selection (7a′) and the budget (7c, 7e) still apply; otherwise the
  selected generation starts.
- A held new Runtime has its own owner, so rows 2 and 2′ match first and the new row no
  longer does; a held start that times out is row 5 (an error); a new Runtime that
  stops with a fatal outcome after its release is row 5′.
- The installer holds `install\writer.lock` in every flow that closes the Runtime and
  starts it again, from before the close until after the start, so the new row never
  starts a Runtime the installer is still working on.
- It works only where the task is registered (`install`); acsetup never registers it,
  and on a machine without it the Runtime stays stopped as before. The watchdog still
  only reads `owner.lock`; the marker is written by the Runtime and the maintenance
  owner that copies it.

**Formal starts.** A live owner is the watchdog's own when a start record names its
epoch, or when a start whose result is still open (`watchdog_start_pending`,
`start_timeout`) spawned it: its recorded start lies in `[at − 2 s, at + start window]`
(#411 A66; it was 180 s).
Every other live owner is a formal start (acsetup, a logon script, an operator's
restart script, the console). This is decided again on every tick, from an answering
owner only. A formal start clears sticky exhaustion; starts before it no longer count.

**Budget.** At most 3 starts whose record lies within the last 30 minutes and after
the last formal start. The fourth would-be start records `exhausted_since` and every
tick then answers as row 7c, past the window, until a formal start. `run-once` reads
the terminal outcome of each start that ran the budget out from the log it gave that
start: when every one ended in `runtime_restart_required`, neither the Runtime nor the
person recovered it and the decision is `panic_unrecovered` (fatal); otherwise it is
`watchdog_budget_exhausted` (error) with the newest of those terminal outcomes as its
link (Workflow #378 A6a). `status` answers `watchdog_budget_exhausted` in both cases. A
`watchdog_fatal_hold` starts nothing, so a fatal terminal outcome never uses the
budget.

The line of a run-out budget is written once, when it runs out, and (since 0.12.193) says what a
person needs: `starts`, how many ran it out; `ended`, for each of them when it was made, its result
and the terminal outcome of its own log; `next`, that nothing starts any more until someone starts
the Runtime. After it the hold shows where the watchdog is asked: in `status` (the Lab's `alive`)
and the overview's `watchdog` block as the decision, with the attention `watchdog_last_start_failed`
when the last start failed, and as the task's last result. Nothing is sent to anyone.

The count is the same for starts that fail alike and for starts that each get further, because
nothing outside the ledger tells the two apart: not a start's result, nor its log's terminal
outcome, nor the recovery step its log's `startup_recovery` line stops at. On 12-27 two starts in a
row were refused with the same outcome at the same step, and each had settled one run more than the
one before; only the ledger, which the watchdog never reads, held that.

**A start counts only when it spawned a process** (#503 HALT-1, 0.12.87). A start whose method
failed before any process existed (the fixed entry missing, the start log not created, the
breakaway refused and WMI failing or timing out, any other failure to launch) writes its ERROR
`watchdog_start_failed` line with its cause at every tick it happens, leaves no start record, so
nothing row 7e counts, and the next tick decides again from what it reads. A start whose method
timed out is not counted either: whether a daemon came of it is what the next tick's P answers,
either way, and a daemon P sees is not started beside (row 7b). A start that spawned a process
that then exited or did not answer within the start window counts, as before. On the production
machine the task's job refuses the breakaway, so its starts go through WMI; while WMI as a whole
does not answer, which is also what fails P's first way, three starts failing at their timeout
would otherwise run the budget out and row 7c would hold until a person's formal start.

**Gap grace.** A task tick whose previous task tick ended more than 90 s earlier (one
and a half tick periods: a logon, a resume), or ended before the current boot (a
reboot; a scheduled reboot leaves gaps of only about 100-180 s), holds starts for
300 s, so that a logon starter can start the Runtime itself first: a logon script
that waits up to 180 s for readiness, acsetup's autostart. The boot time comes from
the same hidden query as P (none when P was read the second way, #503 HALT-1: the grace
then opens on the gap alone). The first tick ever has no grace, and a manual `run-once`
has none. In grace the watchdog still observes, and a Runtime process under the root
(row 7b) or an owner lock (row 2) keeps it standing aside after the grace too.

**A tick ended in the middle of its start** (since 0.12.193). A start's record is saved before the
spawn, a task tick's end only when the tick ends by itself. So a tick that was ended while it
waited (Task Scheduler's time limit, "Task") leaves a last start that is still
`watchdog_start_pending` and later than the last tick end the state knows. The gap after such a
tick is its own start's length, not a logon's, and opens no grace; only a boot after that start
does (none is known when P was read the second way, and then no grace opens). On 12-27 such a gap
held the next start back for five minutes.

## Start

The fixed entry `<root>\runtime\actingcommand-actingd.exe --config <config>` (the
root's `<root>\actingd.config.json`: the logon
script's command line), working directory `<root>`, stdin NUL, stdout and stderr
appended to `<root>\watchdog\actingd-<unix_ms>.log` (created before the spawn). The
child gets neither variable an A/B installation's launcher handed a selection in
(`ACTINGCOMMAND_INSTALL_ROOT`, `ACTINGCOMMAND_INSTALL_SELECTION`): no build since 0.12.200 reads
them, one a rollback placed back may. Paths handed to children are plain (no `\\?\`).

- **Task tick (`--from-task`)**: CreateProcess with `CREATE_NO_WINDOW |
  CREATE_BREAKAWAY_FROM_JOB | CREATE_NEW_PROCESS_GROUP | NORMAL_PRIORITY_CLASS`. The
  fixed entry has a console without a window, which actingd inherits; both leave the
  task's job, so ending the task cannot end them; both run at normal priority although
  the task runs below normal. Only when breakaway is denied (os error 5): WMI.
- **Manual run, and the fallback**: WMI `Win32_Process.Create` through a hidden
  Windows PowerShell, `ShowWindow = 0`, `PriorityClass = 32`, command line
  `"%ComSpec%" /d /s /c ""<entry>" --config "<config>" 1>>"<log>" 2>&1"`. The
  paths travel in environment variables, never in script text; a path holding one of
  `& | < > ^ % ! "` refuses with `watchdog_wmi_path_unsafe`. No handle of the caller
  reaches the Runtime, so a manual run never holds its caller's terminal.
- There is no third method: the Runtime is never started inside a job.

**Readiness**, polled every 500 ms for the start window (below; it was 180 s): L locked
and an answering owner whose
recorded start is not older than the spawn minus 2 s. An exit of the started process
first is `exited_during_startup` (`log`, and the child's `exit_code` or the `cmd`'s
`pid`). No answer in time is `start_timeout` (`log`, `timeout_ms`); the process is
left running.

**A start that outlives its tick** (since 0.12.193). Task Scheduler ends a tick after five minutes
("Task"), and a start may take the start window, fifteen by default. So a task tick waits for its
start only until four minutes after the tick began. A start still going on then keeps its record
open: the tick is `watchdog_start_pending` (exit 0), writes `INFO watchdog_start_pending` with
`method`, `previous_epoch`, `previous_pid`, `log`, `waited_ms` and `last_line`, and
ends by itself. The ticks after it stand aside as before while the start goes on (rows 2′ and 7b),
and the first that can tell how it ended writes that, in its record and as its line, before it
starts anything else. The same holds for the open start of a tick that was ended:

- the live owner is the one the start brought up ("Formal starts"): `watchdog_started_runtime`;
- P was read and is empty (rows 7c to 7f), or the start's own log holds the fatal outcome of row 5′:
  `watchdog_start_failed`, `exited_during_startup` without an exit code;
- row 2′, 7b or 7b′ with the start window over since the start was made: `watchdog_start_failed`,
  `start_timeout`.

Any other decision (a held writer lock, an unknown P, a formal close) leaves it open for the next
tick. Such a line carries `start_at_unix_ms`, the start it is about, instead of `previous_epoch` and
`previous_pid`; a success carries `ready_within_ms`, from the start to the tick that saw it answer,
instead of `ready_ms`. In the record of a tick that was ended, `method` is the one it tried first.
Between the tick's end and the start's, `run.lock` and the shared `install\writer.lock` are free, as
they were once Task Scheduler had ended the tick. A run by hand has no time limit and waits for the
whole window.

The start record is saved before the spawn, so a crash mid-start still counts. The
tick keeps it only when the start spawned a process ("Budget": a start that spawned none
leaves no record). The line on success:

`WARN watchdog_started_runtime method=<breakaway|wmi> owner_epoch=<e> pid=<actingd pid> log=<path> previous_epoch=<J epoch> previous_pid=<J pid> ready_ms=<n>`

Since 0.12.205 the line a tick writes of its own start beside an installer's operation that owes only
its answer or its end (U), started, failed or still going on, has `unsettled_operation=<operation id>` after
`previous_pid`.

A single-location root has no generation: its lines and its start records carry no
`generation`. A start record an A/B installation's watchdog left in `state.json` still reads, and the
line that settles it names its `generation`.

**Start window** (#411 A66, Runtime v0.12.12; coordinator ruling 10-24). How long a start may
take is `watchdog.start_window_ms` of the configuration the tick already reads for the state
root: the file's value, else the defaults file's, 900 000 ms (15 minutes; a start's ledger
open alone may take up to `ledger_observer.open_timeout_ms`, 600 s, and a whole start took 4
to 6 minutes on the 10-24 ledger). Since 0.12.193 an open that reads every owner record of the
history has no such bound: it reads to the history's end and says in the start log how far it
is ([ledger-store.md](ledger-store.md), "Open, ownership and append durability"), so it may
outlast the window; such a start is `start_timeout` and its process is left running. The window
lies in `60000..=3600000`; a value outside it or no
integer is `config_value_invalid` (`config_key`, `config_value_problem`, `range_min`,
`range_max`), and the tick is `watchdog_misconfigured` with it as the cause (row 1). Every
wait for a start uses the same window: the readiness above (`start_timeout` carries it as
`timeout_ms`; a task tick's share of the wait is shorter, its successors do the rest), the formal-start test (`[at − 2 s, at + start window]`), the manual start of the
Lab's `restart` and `up` (its readiness and its wait for `run.lock`, the window plus 20 s) and `uninstall`'s wait for `run.lock` (the
window plus 20 s; the defaults file's window when the root no longer resolves). The key is
read from the file at every tick and command, never from the Runtime's configuration in
effect, so an instruction cannot change it ([runtime-config.md](runtime-config.md), "The
`watchdog` section").

On failure, `ERROR watchdog_start_failed` with `method`, the failure as
`failure_code` and a `cause` field, `previous_epoch`, `previous_pid` and `last_line`:
the start log's terminal outcome, else its last line (developer text).

### The adb gate

Since 0.12.196, and only while the configuration gives the adb server a port of its own
(`adb_gate.server_port` other than 5037; [runtime-config.md](runtime-config.md), "The adb gate"): a
tick looks after the adb gate once it has observed the root and before it decides on the Runtime. It
asks the gate that stands, two seconds at most.

**While a process holds the owner lock** (what the tick observed already, whether it answers or not) that
is all: a gate that is started ends the adb server on 5037 and, since 0.12.198, other programs' on other
ports, unless its mode is `off`, and the port in the file may be one the Runtime that runs does not use
yet, since it reads it at its start alone. That Runtime keeps the gate itself, by its own port, once its
start has opened its ledger. A gate that is missing then is said (`absent`) at every tick; after a change
of the port that lasts until the Runtime is restarted.

**Without one** the tick starts a gate where none answers or the one there is outdated, outside its
task's job as it does the Runtime ("Start") and, since 0.12.200, through WMI too where that job denies the
breakaway (os error 5): until then the gate could not be started from such a task at all, which was said as
`start_refused` with `os_error` 5 at every tick. WMI has thirty seconds to answer and creates the gate
itself, without a `cmd` between, so `pid` of `adb_gate_started` is the gate's by either way; since 0.12.205
a gate that comes later than forty seconds after WMI was asked for it, those thirty and the ten it is
waited for after them, ends at once and touches nothing. Where WMI had answered, the tick says `silent` of
such a gate, or `not_replaced` while an earlier one stands, and `adb-gate.log` has the reason. The tick waits
ten seconds for the gate and asks once more at their end, so all of it takes about fourteen seconds at the
worst, and about forty-five where WMI is asked: while WMI as a whole does not answer each tick turns to the
Runtime half a minute later. That counts within the time a tick waits for a start, which begins with the
tick.

What came of it changes nothing of the decision and counts against no
budget; the Runtime is started without a gate too. The log gets one line for a gate that was started
(`adb_gate_started`, INFO), one, once, for the adb server the gate said last that it ended
(`adb_gate_server_closed`, WARN; on another port than 5037 it says the first of each program alone) and,
at every tick for as long as it lasts, one for whatever keeps the gate from standing or its adb server
from its port (`adb_gate_not_standing`, `adb_gate_server_unready`, WARN). Since 0.12.197 the gate is
started with the configuration file's `adb_gate.mode` and `adb_gate.allow`, and since 0.12.203 also
`adb_gate.check_device_registration` (default `true`). While no process holds the owner lock, a tick
restores those rules from the file if they differ. It does not answer device ownership questions:
until the Runtime can answer, a request that needs a check is refused even under `observe`.
Mode `off` skips that check and leaves other servers alone; the caller, target, whole-server and
external step rules still apply. The gate's `status` reports the three rules and whether that gate
started its adb server (`server_started`) and when it began (`began_ms`); since 0.12.198 also what it
left of other programs' adb servers on other ports (`left_servers`) and which servers of the protected adb
it found there (`protected_elsewhere`), neither of which is a line of this log. The
report has the member `adb_gate` (`server_port`, `status` the gate's own answer or null,
`said` these outcomes); `status` asks the gate too, starts nothing and gives them as attention
outcomes. While the port is 5037, the default, a tick does and says nothing of a gate, and the
report has no such member. A value that is no port is `watchdog_misconfigured`, as a start window
outside its range is.

## Launcher

`<root>\tools\actingwatch.exe`, shipped in the Tools artifact (layout
`platform-tools-v3`), is the program Task Scheduler runs. It is a GUI-subsystem
program, so it opens no console window, and forbids unsafe code; from LAB-4 it is
`apps/actingwatch` and links `crates/watchdog` (and, from LAB-4 fix 1, for its subcommands'
console only, `actingcommand-host-metrics`; see "Commands"). Without arguments it:

1. requires to be `<root>\tools\actingwatch.exe` itself, else exits 1
   (`watchdog_launcher_misplaced`);
2. opens `<root>\watchdog\watchdog.log` for appending, else (no directory) exits 1
   (`watchdog_launcher_log_unavailable`);
3. tries `install\writer.lock` shared: held by acsetup, it exits 0 and runs nothing;
   free, it keeps it for the tick, so acsetup cannot replace the launcher or the fixed
   entry meanwhile; a lock that cannot be probed is
   `watchdog_launcher_writer_lock_failed`, exit 1;
4. runs the tick, `run-once --root <root> --from-task`, and exits with its code (0, 1 or
   2). Before LAB-4 it ran `<root>\runtime\actingctl.exe watchdog run-once --root <root>
   --from-task` with `CREATE_NO_WINDOW`, stdin and stdout NUL, stderr appended to the log
   and the working directory `<root>`, and a fixed entry that could not run, or ended
   without an exit code, was `watchdog_launcher_spawn_failed`, exit 1. From LAB-4
   (Workflow #434) it runs the tick in its own process, from `crates/watchdog`, in the
   order actingctl ran it (its diagnostic sink, the refusal of an A/B installation ("Layout"),
   `ACTINGCOMMAND_DETAIL`, the tick), with the same decisions, files, log lines, codes and
   exits; what the child wrote to stderr (its developer lines, `DIAG actingctl:` lines and
   a panic's message) is appended to the log in the same words, and its report goes to
   this program's stdout, which the task does not read. `watchdog_launcher_spawn_failed`
   has no site any more and is retired in 0.12.47 (LAB-4 fix 1). The developer lines reach
   the log because actingwatch names the log as the crate's developer sink in every call;
   the crate has no default sink and prints nothing on stderr of its own.

Its own failures are registered codes (Workflow #378 A5); from step 3 on, it appends
`ERROR actingwatch: <code> <path>: <error>` to the log.

## Task

`install` registers a per-user task through `schtasks.exe`.

- **Preconditions**, each refused with exit 1: a
  single-location root ("Layout"); the Runtime's daemon
  `<root>\runtime\actingcommand-actingd.exe` (since Workflow #434 LAB-7, 0.12.168; before it
  `<root>\runtime\actingctl.exe`, which LAB-7 deleted) and `<root>\tools\actingwatch.exe` exist
  (`watchdog_launcher_missing`: deploy the Runtime and Tools that carry the watchdog
  first); the config's state root resolves; acsetup's writer lock is free
  at that moment (`watchdog_install_refused` caused by `watchdog_installer_busy`).
- **State**: `<root>\watchdog\` is created. A valid `state.json` is kept, a document
  of another schema version is set aside as in "Files", an unreadable one is renamed
  `state.json.unreadable-<ms>`; each with a WARN `watchdog_state_reset` line. The end
  of the last task tick is set to the install time, so the first task tick opens no
  gap grace.
- **Name**: `ActingCommand Runtime watchdog <fp12>` in the root folder `\`, `fp12` the
  first 12 hex digits of SHA-256 over the plain install root without trailing
  separators, lowercased. The root folder takes a user's own task without elevation;
  a subfolder could need it.
- **Principal**: the current user's SID (`whoami /user`), `InteractiveToken`,
  `LeastPrivilege`. No password is stored and no elevation is needed.
- **Definition**, written to `<root>\watchdog\task.xml` as UTF-16LE with a BOM and
  `encoding="UTF-16"`: a `TimeTrigger` from the install time (UTC) repeating every
  `PT1M` with no duration; `IgnoreNew`; no battery conditions; `StartWhenAvailable`
  false; `ExecutionTimeLimit` `PT5M` with hard termination allowed (with `IgnoreNew`, a tick that
  hangs keeps the next ones away for that long, so it stays shorter than the start window and a
  tick does not wait past it: "A start that outlives its tick"); not hidden;
  priority 7; no `RestartOnFailure` (a failure stays visible, and the next minute
  retries anyway); action `<root>\tools\actingwatch.exe` with the working directory
  `<root>` and no arguments. The description names the root and how to remove it.
- **Registration**: `schtasks /Create /TN <name> /XML <task.xml> /F`; a non-zero exit
  is `watchdog_task_register_failed` (exit 1), caused by schtasks' failure with its
  text.
- **Check**: the definition Task Scheduler holds (the registered task's XML) must
  show the same command
  (case-insensitive), interval `PT1M`, logon type `InteractiveToken`, no run level
  other than `LeastPrivilege` (Task Scheduler omits the default) and no
  `<Enabled>false</Enabled>`; otherwise `watchdog_task_mismatch` (exit 1), with the
  `names` of what differs.
- The log gets `INFO watchdog_installed task=<name> user=<sid>`; `uninstall` writes
  `INFO watchdog_uninstalled task=<name>` when it deleted one.

The hidden Windows PowerShell reads the local Task Scheduler through `Schedule.Service`
and answers in UTF-8 JSON. It lists the root folder `\` including hidden tasks
(`GetTasks(1)`), reading XML and run properties only for the matching name. A failed or
incomplete enumeration is `watchdog_task_query_failed`, not a missing task. `status`
reports the definition, `status` (`Unknown`, `Disabled`, `Queued`, `Ready` or `Running`),
`last_run_time`, `last_result` (the unsigned 32-bit result) and `next_run_time`. Local
times retain their wall time and offset in round-trip format; an absent time or a
zero OLE date is null. A missing task is the attention outcome `watchdog_task_missing`,
one that is disabled or differs `watchdog_task_mismatch` (with the `names` of what
differs); a query that failed is `watchdog_misconfigured` in `attention`, and the
section carries it as `error`. Since 0.12.205 the section also says how long the query took,
`query_ms`, whichever way it ended (the overview's `watchdog` block repeats it as
`task_query_ms`): a slow PowerShell or scheduler shows there and nowhere else in the report.
The checks of a deployment that the Runtime is alive do not ask about the task at all: the
report they read has no `task` and none of its attention outcomes.

`uninstall` ends a tick in flight (`schtasks /End`; a start it already issued keeps
running), deletes the task (`schtasks /Delete /F`), then waits up to the start window plus
20 s (#411 A66; it was 200 s) for `run.lock` and reports `tick_in_progress` if a tick still
holds it. When the name is
not registered it lists `other_watchdog_tasks` in `\`, so a root spelled differently
than at install can be found. `install` holds `run.lock` (for up to 30 s, else
`watchdog_install_refused` caused by `watchdog_run_in_progress`) while it rewrites
`state.json`.

Without the product, a registered task fails every minute (the launcher is gone,
0x80070002 in its last result): run `uninstall` before removing an installation.

## Files

`<root>\watchdog\`, created by `run-once` or `install` when missing:

| File | Content |
|---|---|
| `watchdog.log` | UTF-8 lines `<RFC3339 UTC> <unix_ms> <LEVEL> <code> key=value…`, written on a decision change, a start, an error; a decision line's fields are its outcome's values and one `cause` field per link, then developer fields (Workflow #378 A5). The launcher's own failures and the tick's stderr land here too; a task tick prints no per-tick summary there, and repeats a misconfiguration only when the last structured line is a different one; a tick whose process probe failed (`watchdog_start_failed` caused by `process_probe_failed`) writes its line every time (#503 HALT-1). A quiet day writes nothing. |
| `adb-gate.log`, `adb-gate.log.1` | What the adb gate says, since 0.12.196 ("The adb gate" above): every gate of the installation appends to the first, which the next start puts aside as the second once it is longer than 1 MiB |
| `state.json` | Operational memory across ticks, schema `actingcommand.runtime-watchdog-state.v2` (Workflow #378 A5): `root`, the last tick and task tick, `grace_until_unix_ms`, `last_decision` (`{code, values}`, the log-on-change key), `decision_since_unix_ms`, `exhausted_since_unix_ms`, `formal_start_at_unix_ms`, `process_present_since_unix_ms`, `adb_server_closed_at_unix_ms` (since 0.12.196: when the adb gate ended the server the log's last `adb_gate_server_closed` line names; absent until there is one) and the last 10 `starts` (`at_unix_ms`, `method`, `log`, `start_result` `{code, values}`: `watchdog_start_pending` until a tick has seen the start end, then `watchdog_started_runtime`, `start_timeout` or the failure's code; `generation`, absent for a single-location root; `actingd_pid`, `owner_epoch`), each of a start that spawned a process (#503 HALT-1: a start that spawned none leaves no record once its tick ends). Written to a temporary file, flushed to disk and renamed. Readers ignore unknown fields. `run-once` and `install` rename a document of another schema version (version 1 included) `state.json.other-schema-<ms>` with a WARN `watchdog_state_reset` line and replace it by a fresh state, so the budget restarts; a corrupt document is `watchdog_state_unreadable` (row 1). |
| `actingd-<unix_ms>.log` | stdout and stderr of each start; created before the spawn (a start whose method then spawned no process leaves it empty). |
| `run.lock` | Held exclusively by a tick; a second concurrent tick answers `watchdog_run_in_progress` (exit 0). The manual start (the Lab's `restart`) holds it through its start (Workflow #389 MCP-10). |
| `task.xml` | The definition `install` registered last. |

`state.json` is not a ledger structure and no Runtime component reads it (Workflow
#374, ruling M7: an operational file outside the ledger, recorded as a deviation note
on #374).

## Exit codes

Every subcommand, and the usage exit, prints one stdout line, the report
`actingcommand.watchdog.report.v2`: `{schema_version, outcome, attention, …data}`
(Workflow #378 A5). `outcome` is the top outcome's envelope: the decision for
`run-once` and `status`, the result for `install` and `uninstall`. `attention` lists
`status`'s attention outcomes and is empty for the others. The data members follow
(for example `live_owner.started_by_watchdog`, and `terminal {log, outcome}`, the
terminal outcome a decision read). A tick's report names the installation: `root`,
`layout` and `config` (the plain path of the config the fixed
entry gets; both Workflow #390 WD-1), `generation`, `slot`
and `state_root`; since 0.12.200 `layout` (`single`), `generation` and `slot` (null) are fixed.
Since 0.12.205 a tick, and `status`, that considered a start beside an installer's operation that owes
only its answer or its end (U) names it: `unsettled_operation {operation_id, next}`, `next.resume` the Lab's
`op resume` that settles it; absent otherwise.
A warning, error or fatal top also prints the developer line
`<LEVEL> actingctl: <code> …` on stderr; a task tick, whose stderr is `watchdog.log`, prints it only for a misconfiguration it could not write there.

`status` (and so the Lab's `alive`) also says who asked for the shutdown when it decides a
formal close (row 6), since 0.12.166: `last_shutdown {requested_at_unix_ms, request_id, source,
actor, channel?, via?, completed_at_unix_ms?}`. It is read from the last
`runtime_shutdown_accepted` line ([runtime-interface.md](runtime-interface.md), "Who asked for an
accepted shutdown") in F's log, the closed owner's own, read again as F reads it (its last
64 KiB; a line that holds no envelope is passed over): `requested_at_unix_ms` is the line's
`at_unix_ms`; `request_id`, `source` and `actor` are its values, and `channel` and `via` too where
the line has them. `completed_at_unix_ms` is J's `closed_at_unix_ms`, the moment the owner
recorded its close, and is absent when J has none. The member is absent with any other decision
(a live Runtime among them), when F found no log (an earlier owner's log, the one row 6′ looks
back to included, is never this close's) and when F's log holds no such line (a Runtime from
before the line, a stop no accepted request made). A line whose value is missing or holds no word
of that value's vocabulary (`request_id` no request id, `at_unix_ms` no time) leaves the member
out with the attention `watchdog_shutdown_line_unrecognised`; a log that cannot be read again,
with `watchdog_misconfigured`. Neither changes the decision. The report stays
`actingcommand.watchdog.report.v2`: a new member is optional, as `layout` and `config` were.

The process exits by the top outcome's category: 0 success, info or warning; 1 error;
2 fatal. `attention` never changes the exit. This replaces the exit codes 10–17 and
the launcher's 20–23; their conditions are outcome codes now.

| Exit | `run-once` and `status` |
|---|---|
| 0 | healthy or a deliberate stand-aside: `watchdog_alive`, `watchdog_owner_lock_held`, `watchdog_never_started`, `watchdog_formal_close`, `watchdog_installer_busy`, `watchdog_selection_changed`, `watchdog_installer_unfinished` (a warning: the installer must `resume` or `undo`), `watchdog_runtime_process_present`, `watchdog_grace`; `run-once` also `watchdog_run_in_progress`, `watchdog_started_runtime` and `watchdog_start_pending`; `status` also `watchdog_start_due` (gone without a formal close, the next tick starts it) |
| 1 | `watchdog_misconfigured`, `watchdog_owner_retained_unconfirmed`, `watchdog_runtime_process_without_owner`, `watchdog_budget_exhausted`, `watchdog_start_failed` |
| 2 | `watchdog_fatal_hold`; `run-once` also `panic_unrecovered` |

`status`'s attention outcomes:

| Attention | When |
|---|---|
| `watchdog_task_missing` | the task is not registered |
| `watchdog_task_mismatch` | the task is disabled or differs from what `install` writes |
| `watchdog_owner_lock_unanswered` | the owner lock held for 10 minutes or more with no answering owner (an error-report dialog, a start that never publishes runtime-info) |
| `watchdog_last_start_failed` | no owner answers, and the last watchdog start since the last formal start ended other than `watchdog_started_runtime`; its result is the link |
| `watchdog_restarts_repeated` | 2 or more watchdog starts within 24 hours and since the last formal start |
| `watchdog_formal_close_unlogged` | no candidate log was written between the closed epoch's start and its close plus 2 s, so the terminal outcome of an unlogged start would be invisible |
| `watchdog_shutdown_line_unrecognised` | with a formal close, the last `runtime_shutdown_accepted` line of F's log lacks a value or holds there no word of its vocabulary (`log`; `name`, the value); `last_shutdown` is left out |
| `watchdog_misconfigured` | the log directories for the close evidence, F's log for `last_shutdown`, or the task, could not be read |
| `watchdog_installer_unfinished` | `install\current.json` names an unfinished installer update or rollback and the decision is another one (Workflow #421 INST-1; row 7a″ decides it when a start would be considered) |

`install` exits 0 with `watchdog_installed`, else 1 with its failure; a refusal by an
info decision (acsetup's writer lock, a tick's run lock) is `watchdog_install_refused`
caused by it. `uninstall` exits 0 with `watchdog_uninstalled` (a `schtasks /End` that
failed is its `secondary` link), else 1. A usage error is `actingctl_usage_invalid`,
exit 1. The launcher exits 1 on its own failures (above) and passes the tick's exit
through.

## Starters and logs

The terminal outcome is read only from `actingd-*.log` files in `<root>`,
`<root>\watchdog` and `%LOCALAPPDATA%\ActingCommand\logs`. Every program that starts
the Runtime must write stdout and stderr to such a log (X3):

| Starter | Log |
|---|---|
| acsetup (start after install, upgrade, configuration) | `<root>\actingd-<ms>.log` |
| the console | `%LOCALAPPDATA%\ActingCommand\logs\actingd-<ms>.log` |
| a logon script | `<root>\actingd-autostart-<stamp>.out.log` and `.err.log` |
| an operator's WMI restart script | `<root>\actingd-wmi-<stamp>.log` |
| the Lab's `restart` (Workflow #389 MCP-10: the manual start above, holding `run.lock`, waiting for readiness up to the start window (#411 A66; until LAB-7 actingctl's `start` and `restart` ran it, with `--ready-timeout-s` and `--wait-idle`); while acsetup or the installer holds `install\writer.lock` it refuses as row 7a does, with `start_runtime_refused` caused by `watchdog_installer_busy`, and while `install\current.json` names an unfinished installer operation as row 7a″ does, caused by `watchdog_installer_unfinished` (Workflow #421 INST-1), before it stops anything) | `<root>\actingd-<ms>.log` |
| the watchdog | `<root>\watchdog\actingd-<ms>.log` |
| acsetup's Startup-folder launcher | the UI's side: the UI major's launcher has acforward write its own and actingd's output to `<root>\actingd-autostart-<stamp>.log` (Workflow #378, model §16 A-3). A launcher start that writes no log is, for the Runtime, a hand start (next row). |
| a hand start in a terminal | actingd's fallback log, for a start refusal only: when its stderr is a console or absent, actingd also appends the refusal's daemon lines to `%LOCALAPPDATA%\ActingCommand\logs\actingd-<ms>.log`, with `install_root` once it resolved its installation (Workflow #378 A6a). A stop after the start has no log: it shows only as `watchdog_formal_close_unlogged` in `status`. |

The console's log directory, where actingd's fallback log lies too, is the user's, not
the root's: every root's watchdog reads it. A terminal outcome that names another
root's `install_root` is ignored (Workflow #378 A6a); actingd puts `install_root` on a
start refusal once it resolved its installation. Any other terminal outcome there, a
console-started Runtime's stop or a refusal before actingd resolved its installation,
also counts for the other root of a machine with two installation roots while it is
newer than that root's journal.

### Logs held open (WD-MT, Workflow #421 INV-1119, since 0.12.28)

A log is dated by the file's own modification time (Observation 4), so a log another process
holds open no longer changes a decision. actingd also keeps its log out of every process it
starts:

- **At start**, before anything can start a child process, the daemon clears
  `HANDLE_FLAG_INHERIT` on its own stdout and stderr handles (`SetHandleInformation`). Windows
  hands a new process every inheritable handle of its parent, not only the standard handles it
  is given, and a child that starts a long-lived process hands them on: on 2026-10-29 an adb
  client started the adb server, which kept actingd's `.out.log` and `.err.log` open for its
  whole life. The flag on actingd's own handles covers every child at once, whatever starts it:
  the adb clients and the server they start, MuMuManager, PowerShell, and a vendor library's
  own process starts. A failed call is one warning daemon line,
  `host_stdio_inheritance_failed`, with each failure a `caused_by` `foreign_os_error`
  whose operation is `process_stdout_inheritance_clear` or `process_stderr_inheritance_clear`;
  the start goes on. Nothing is written when both were cleared or the process has none.
- **Each child actingd starts** is given its stdout and stderr explicitly: pipes it reads, or
  null where it reads nothing. None receives actingd's own.
- **The vendor output** (FOREIGN-WRITE, [nemu-owned-resource-close.md](nemu-owned-resource-close.md),
  "Vendor output") never duplicates, replaces or closes the process's stdout and stderr. The
  vendor sink's handles, the one a vendor library's load puts into both standard slots among
  them, are opened not inheritable.
- The adb server rules are unchanged: Tools never starts or kills an adb server on its own.

The stop manner is still read from the log's end (row 5); recording it in the owner journal's
close record is a follow-up.

## Limits

- A crash that leaves an error-report dialog keeps the process, and its owner lock,
  alive until the dialog is dismissed; the watchdog reports `watchdog_owner_lock_held`,
  and `status` adds the attention `watchdog_owner_lock_unanswered` after 10 minutes. A
  hung but answering Runtime is `watchdog_alive`.
- Ending a Runtime is never a watchdog action. It starts no emulator and unlocks no
  owner.
- The Task Scheduler history of a per-minute task turns over fast; `watchdog.log` is
  the record, the history shows the last runs.

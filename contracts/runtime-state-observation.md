# Runtime state observations

`Status`, `MonitorStatus`, `ProjectInterface` and `DiscoverInstances` read memory only and
append no ledger record (Workflow #383 AO-4q; [Ledger observer](ledger-observer.md) §13,
[v0.12.0 register](v012-register.md) W1). The response carries the sampled state and its
`source` (`RuntimeStateSource`, runtime-client revision 2):

```json
{
  "instance_facts": {"lineage": "<owner epoch>", "revision": 12},
  "runtime_facts": {"lineage": "<owner epoch>", "revision": 40},
  "ledger_committed_head": 42,
  "sampled_started_at_unix_ms": 1790000000000,
  "sampled_completed_at_unix_ms": 1790000000003
}
```

- `instance_facts` and `runtime_facts` are the two memory stores' (lineage, revision) at the
  sample. They stay absent until AO-3 gives the stores their revisions, and every reader
  accepts their absence.
- `ledger_committed_head` is the highest committed ledger sequence when the state was sampled
  (0 for an empty ledger). It is read inside the sampling interval. #422 W1-8 (P30, since
  0.12.25): it is the head the ledger writer last published for its reader pool, which the
  writer publishes after every commit and before it answers the commit's appends, read without
  a writer command; a record captured and not flushed yet is not in it. A ledger that publishes
  no head reads the writer's. So Status and MonitorStatus no longer wait for the writer. The
  RuntimeFactSnapshot read takes its `ledger_position` the same way, so it does not wait for
  the writer to read the head; it still waits for the fact write gate, whose holders (a fact
  write, the seal) may wait for the writer.
- The sampled status carries the owner epoch. The existing receipt terminal convention
  remains unchanged: a status read is `completed` without a terminal.
- `InstanceFactSnapshot` (Workflow #389 MCP-4, register W2) samples one instance's facts the
  same way: it appends nothing, and its answer's `source` is this source
  ([instance-fact-store.md](instance-fact-store.md), "Reading the seeds").

The owner samples current scheduler/registry state using its existing locks.
The interval covers those reads; it does not assert a globally atomic instant
across different locks. Existing native transport size limits still apply. An invalid
source or a failed read of the committed head is an explicit error. There is no added
polling, state cache or permission owner; Scheduler continues to decide lease/admission
authority.

`DiscoverInstances` samples `RuntimeObservedState::InstanceDiscovery { owner_epoch,
provider_version, instances }`: the provider's discovery answer, each instance with its
`bound_alias` read under the registry lock after the vendor tool answered, ordered by index.
The variant has no `source` field; the response `RuntimeInstanceDiscovery` adds the sampled
one. The interval covers the vendor tool run. A provider refusal records its refusal
(`emulator-control.md`, "Instance discovery query").

ProjectInterface preserves historical pagination position L for its catalog,
facts, decisions, approvals and diagnostics. The separately sampled current view
has position C = `source.ledger_committed_head` in `observed_ledger_position`, with C ≥ L.
Legacy project responses carry the same source under `runtime.source`; L remains
the historical `runtime.ledger_position`. Each page samples its own current view
while retaining the original historical pagination cursor.

## Monitor state

Configuration and clear commands validate a proposed update under the existing
monitor lock. Their original `command.validated` event contains the configuration
version, prior/resulting registry revision, whether the update applied, and the
complete resulting instance status. Only then is the in-memory projection updated;
the command response is read from the committed payload. Idempotent commands keep
the configuration version and state while retaining their ordinary command receipt.

`monitor.completed` and `monitor.failed` retain the actual observation/decision
or failure and include the probe's configuration version, actual completed state,
and applied/current status. A stale probe is recorded with `applied: false`; it
cannot overwrite a replacement configuration or a clear/configure cycle. Recovery
replays these committed facts and never infers a running probe from an old start.

Before the listener and scheduling are enabled, the existing Host startup owner
opens MonitorRegistry with its already established GlobalLedger and owner epoch.
The original bounded journal validator reads `monitor.journal` once, up to 4 MiB.
One import event records the original SHA256, length, final revision and full final
state. Its marker prevents another import. A missing file is an explicit empty
baseline; an existing valid empty file retains its actual zero-byte source/hash.
The original final revision identifies the imported configurations. No historical
per-command events are manufactured.

The original file remains read-only history: there is no append or recovery
fallback to it. Recovery replays the ledger and checks that the retained import
source is unchanged. Corruption, a partial record, unknown instance, revision
conflict or changed source fails explicitly. A failed import preserves the original
file and records the cause through the existing Runtime failure payload when the
ledger remains writable; ledger failure propagates as fatal. The provider/startup,
resource-close, fencing and committed-effect owners retain their existing roles.

## Contained-run queries

`contained_run_status` reads a request or reverses a RunId through the same complete
semantic-fact identity used by Host recovery. A maintenance fact can be the run's
first fact before the main `PackageAdmitted`. Full and Brief project the same bounded
facts at one ledger snapshot; Brief omits step progress. Both retain the existing
page, event, resident-memory and time limits. Within those limits a run's own read, by
its request and when a RunId is reversed, queries only the record types its projection
folds, `RUN_STATUS_EVENT_TYPES` (Workflow #411 A6: the request's origin, the run's
semantic facts other than its evidence, recognition, selection and effect records, and
its lease's release or expiry), so a run's captures do not count against them. A partial
timed read stays incomplete. `named_run_status` (Workflow #467 RPT-2) is the same Brief read
under a deadline, with the two times a run list's row carries (the run's first fact and its
terminal); it answers no value when the deadline ended it.

A stored terminal has priority. Without one, a maintenance-only run in the current
epoch is `running`; a later `runtime.started` or `runtime.takeover` makes it
`interrupted_unterminated`. An actual main admission retains its admitted/running
states. RUN-LEASE-END: without a terminal, a release or an expiry of the run's lease (the
lease terminal its status reads) makes any run `interrupted_unterminated` too, admitted or
not; a run whose lease is still held keeps its state. Since 0.12.147 a scheduled run that ended
with a failure no task step raised (a handset's start gate, among others) has its
terminal ([policy-suspension.md](policy-suspension.md), "A failure without task evidence"), so
it reads `failed` with its code where it read `interrupted_unterminated` before. The internal first-fact sequence
drives interruption classification;
`admitted_sequence` and `restarted_after_admission` describe only the actual main
admission. Main package metadata remains absent until recorded, and maintenance
packages belong only to `recovery_package_labels`. Workflow #336 PKG-S2 (option 丙): a run
names its packages by `package_id` (`package_label`, `recovery_package_labels`); no package
digest is projected. `recovery_package_labels` lists the packages a run admitted for its entry
recovery; a bound recovery package the run never needed is not listed.

A run's terminal (`ContainedRunTerminal`) names its committed outcome's code as `failure_code`.
Workflow #469 F1 (since 0.12.62): beside it, `failure_values` holds what codes mode keeps of that
outcome's own values (`Outcome::codes_only`): the values whose type is a registered name (a code,
a location, a word of a vocabulary, and lists of them), by key, as an outcome envelope's `values`
holds them; an id, a name, a number or a duration is never there, nor are the outcome's causes.
It is absent when the outcome carries none, so such a terminal serializes as before. The fold
takes it from the terminal fact it takes the code from, in Full and Brief alike, with no other
read. The terminal denies unknown members, and no reader keeps an earlier shape: every reader of
this repository builds on the same contract crate. A run's status is the client's projection of
`QueryEvents` pages, not a wire answer, and `QueryRuns`, whose rows carry the same terminal, is
answered by no Runtime yet ([global-ledger-query.md](global-ledger-query.md)), so no interface
revision moves.

Workflow #463 S3-3 (since 0.12.63): the terminal also names the business end the run finished on
as `outcome_key`, the `outcome_key` of the package's `scheduling_outcome` mapping whose terminal
page the run completed on: its target page, one of its ending pages
([linear-steps.md](linear-steps.md), "Endings"), a select's `on_empty` page, or any other terminal
page one of its mappings names (a page graph's terminal pages included). The host writes that key on the terminal fact
(`scheduling_disposition`, beside the effect evidence the mapping was chosen by), and the fold
takes the key from that fact, in Full and Brief alike, with no other read; the effect evidence is
not projected. It is absent when the terminal carries no disposition: a failed or cancelled run,
a completed run whose package declares no mappings, and a run whose keying the host refused (that
run is committed failed). It is never an empty text and never derived from the final page. A
completed run is therefore not read as the business having succeeded: the key says which end it
was. `run show` and MCP `ac_get_run` answer the status as it is, and so does the overview's
`run`; the diagnosis's `runs` lists failed and open runs only, which carry none; the run list's
row (the Lab's `runs`, MCP `ac_runs`) builds its own members and does not carry it. As for
`failure_values`, no interface revision moves.

Workflow #501 L-1 (`ledger` 14): `external` lists the tags the run's external steps' starts carry
(`{runner, device_access}`), sorted and without repeats, folded in Full and Brief alike with no
other read; absent for a native run. Only the Full read of a run with such a step also carries
`external_probes`, each such step whose information probe was on as `{step_index, probe}`, its
effect's probe summary as recorded: it follows each tagged start by its `action_id` to the step's
one `task.effect_completed` (one targeted read a step), so a native run's read reads nothing more.
The external step the run ended in, started last and never finished, whose program did not exit on
its own, has no effect: its summary is the one the run's failed or cancelled terminal recorded in
its `external_result`, read with the run's other records. The run list's row carries `external`
and no probe summary.

The run listing reads by run (Workflow #391 item 3): it first lists the runs of the
window by their main admission (`task.requested`), their entry facts
(`task.entry_preflight`) and their terminal (`task.completed`, `task.failed`,
`task.cancelled`), one query per type, and never reads the instance's other events.
It deduplicates their request/run identities before selecting the runs a reader
asks for, and orders them by their first fact, newest first. A later fact in the time
window does not make an older run recent. The listing keeps none of these facts
(Workflow #411 A6): a run's entry gate navigation and its shared interrupts record
several entry facts each, so it folds each page into the runs as the page arrives and
holds only the runs. A window's listing facts therefore do not count against the
16 384-record limit of a run's own read; a listing type is read in at most 1 024 pages
(`run_status_page_limit_exceeded`), and a listing of more than 81 920 runs fails with
`run_status_resident_limit_exceeded`; `list_contained_runs` (MCP `ac_runs`) and
`list_window_runs` (`ac_diagnose`, #422 QR-2b) share the listing. The listing and each
projection share one snapshot and the caller's deadline; reaching it returns `incomplete`.
#422 P32 A-2 (0.12.26): the listing asks its pages with the `concise` profile, which carries
no payload, and finds each fact's run from its links (instance, request, correlation, task,
run); a record of a listing type that links no instance (the Runtime's own task records of a
Lab debug run, an evidence export or a package debug run) is no listed run, and one that links
an instance without the rest of the identity fails `run_status_identity_missing`. A run's own
status read keeps `forensic`. The profile is the page request's existing member, so every
Runtime answers it; no request member is added. #422 P32 A-1 (0.12.26): a run status read's
Runtime restart, lease and dispatch intent reads go on past a page the Runtime's read budget
cut (#411 A51), under the same deadline between pages (`contained_run_status`, which has
none, reads on to the end); one the deadline ends leaves the run unread as a cut status read
does (`latest_runs` and `list_contained_runs` answer `incomplete`, `window_run_status` and
`window_run_catalog_task_id` answer no value), never "not restarted", "no lease terminal" or
"dispatched by hand".
#422 QR-2b L4 (0.12.25): the client's `recent_runs`, which read one instance's 1–10 most
recent runs under a 20-second budget of its own and which no first-party reader called any
more, is retired with its code `recent_runs_budget_invalid`; `list_contained_runs` on the
instance lists and reads the same runs. MCP
`ac_get_run`, `ac_diagnose` and the latest-run lookup consume this projection directly. Beside the runs, `ac_diagnose`
carries at most 10 of the instance's `clock_slots` rows of `actingd suspended` recorded in its
window, refused and superseded rows first, then deferred and expired rows, then owed ones
(Workflow #372 K4; a row's rank reads its code's category in the catalog the build embeds),
newest first in each, with
`clock_slots_total` when fewer are kept; to fit its output budget it cuts them before any
other list but the two groups below (Workflow #372 K3, `policy-suspension.md`). It also carries
the `packs` rows of `actingd suspended` whose `instances` name the instance (every row without
one), verbatim; under its output budget they are cut after `suspended` and before the report's
warnings (Workflow #386 SR-3, `policy-suspension.md`, "Task package suspension").

The Lab's `diagnose` (MCP `ac_diagnose`; Workflow #389 MCP-7) takes the instance as optional:
without it they diagnose every instance. Both add `runs_grouped`, the window's failed and open
runs grouped by (policy task id `catalog_task_id`, failure code, final page), and
`failures_grouped`, the window's `runtime.failed`, `command.rejected` and the
`policy.execution_recorded` records of runs that paused their task, grouped by (type,
`catalog_task_id`, code); a code is its record's outcome, with an unregistered relayed
spelling read back (`scheduled_failure_code`). To fit its output budget `ac_diagnose` cuts
`failures_grouped`, then `runs_grouped`, the fewest-count groups first, before any other
list. Workflow #469 F1 (since 0.12.62): a `runs` row is the run's brief status as it is, so its
terminal carries `failure_values`; `runs_grouped` and `failures_grouped` still group by the code
alone.

#422 QR-2b: a diagnosis lists the window's runs once, with
`list_window_runs` (the listing `list_contained_runs` reads, on the instance or on every
instance), and both `runs` (the failed and open runs among the 10 most recent) and
`runs_grouped` take their runs from it, newest first. A run the listing shows settled (its one
terminal `task.completed` or `task.cancelled`) with its main admission (`task.requested`) in
the window is not read: it can be neither failed nor open, and it takes its place among the 10
most recent from the listing (a run whose entry check began before the window's start and
whose admission falls in the window is counted in it; it is never shown). A settled run with
only entry facts or its terminal in the window (begun before it, or ended before its
admission) is read like any other. Every other run is read in brief mode, at the
listing's snapshot, while the 10 most recent are not all found, and after that only when
`runs_grouped` can keep it; a run's dispatch intent page is read only for a scheduled failed
or open run `runs_grouped` keeps, its terminal record only for a relayed code the catalog does
not register. Every QueryEvents page of a diagnosis (the errors page, the failure records, the
listing, the runs' status, the dispatch intents and relayed terminals) asks for no run
recovery (`without_run_recovery`, [global-ledger-query.md](global-ledger-query.md)): no part
of a diagnosis reads the groups. Every section reads only before the call's deadline (MCP's
call budget less the second it keeps back, the CLI's 24 s), in this order: the errors page,
`failures_grouped`, who is paused (below, since 0.12.205), `not_run`, then the listing, `runs`
and `runs_grouped`, so that the
listing, the read that grows with the window, cannot leave the others unread. Who is paused and
`not_run` wait while the Runtime evaluates its policy; an answer that does not come within the
client's socket timeout ends the connection for every read after it. A section the
deadline cut, or whose read failed, answers `<section>_incomplete: true` (`suspended`, `runs`,
`errors_page`, `runs_grouped`, `failures_grouped`; an errors page not read has no rows) with
the warning `call_budget_exhausted` naming it (`member`) or the read's failure, and the
diagnosis answers the other sections and is `incomplete`; `not_run` not read is absent, with
`call_budget_exhausted` (`member` `not_run`). Only the status read that resolves `instance`
fails the whole diagnosis. Each read starts only before the deadline and checks it between
its pages, but a read under way at the deadline can still send more than the page in flight,
each page ending at the client's own socket timeout: the listing, the first page of each
listing type it has not read yet (at most four); or one run's status read, its Runtime
restart pages (up to four) and its lease pages (up to two).

**Who is paused** (since 0.12.205). A diagnosis's `suspended` is read of the running Runtime:
`ScheduleExplanation` with `with_paused_tasks` and no candidate rows, a request apart from
`not_run`'s, whose answer grows with the rules and is refused whole past one frame. The `actingd
suspended` child still runs beside it and only adds the detail ([policy-suspension.md](policy-suspension.md),
"What a client reads" and "`actingd suspended`").
- Where its report read both lists a pause is in, `suspended` and `lifted`, the rows are the report's
  alone, as before: a pair a changed package lifts is under `lift` alone, and the Runtime's list adds
  no row. That list holds on to a pause a changed package has lifted until a run of the pair succeeds
  or fails again (one a condition ended is neither), so a pause only the Runtime lists may be over.
- Else each pause is a row of what the Runtime keeps, its members where the report's row has
  them: `task_id`, `instance_id` (the alias), `failure` with its `code` alone, `pause_cause`, `paused`
  with `decision_id` and `observed_at_unix_ms`, and `in_catalog`. Such a row has no `step`, `package`,
  `frames` or `lifts_when`, and **a pair a changed package has lifted may be among them**: the Runtime
  measures no package. Only one the report lists under `lift` is left out.
- A report that did not come (`suspended_report` says why), or not whole, answers
  `suspended_detail_incomplete: true` and `suspended_detail_missing`, the names of the lists it left
  out: `packs`, `remedies`, `reruns`, `lift`, `repeating`, `report_warnings`, `clock_slots`, `held`. An
  empty list named there was not read; it does not say there is none. In the report itself a list it
  did not finish is `null` or absent, and so named; one that is `[]` was read, and there is none
  (but in a report whose `through_sequence` is `null` with `ledger_read_incomplete` no list was
  read). `suspended_detail_missing` `[]` says that only parts of
  rows were left out (a run's `step` and `frames`, the daemon's start; `report_warnings` has
  `ledger_read_incomplete`), or the report's own `suspended`, whose rows are then the Runtime's.
  **Neither makes the diagnosis `incomplete`**, which its sections and its
  warnings alone decide: what the Runtime did not answer. So `incomplete` absent does not say that
  `held`, `remedies`, `packs` and the others were read: see `suspended_detail_missing` before them.
- The Runtime's list ends at 256 pauses: where the rows are its own and it holds more,
  `suspended_total` counts them all and `suspended_incomplete` is `true`.
- A Runtime whose manifest in the program root does not declare `runtime-client` 45 is not asked. Its
  rows are the report's alone, and without a whole report `suspended_incomplete` and `incomplete` are
  `true`, with why it was not asked as the warning (`runtime_operation_unsupported`, or why its
  revisions could not be learnt). One that declares 45 and still ends the connection at the request (a
  manifest newer than the Runtime that runs) counts as not asked, `runtime_operation_unsupported`: the
  client connects anew once, and the reads after it go over the new connection.
- A diagnosis that fails before it reads the report (no Runtime reached, no such instance) ends the
  child first and waits until it has ended.

`list_contained_runs` (Workflow #389 MCP-3) pages the same listing for the Lab's `runs`
and MCP `ac_runs`: the runs first recorded in a window, on one instance or all, newest
first by their first listing fact, each read in brief mode and kept by its dispatch and
state, at most 100 a page. A row takes from the run's terminal its `task_result`,
`failure_code`, `final_page` and `executed_steps` and, since Workflow #469 F1 (0.12.62),
`failure_values` beside `failure_code`, absent when there are none. As in the listing above, a run is not listed until it writes its
first listing fact, which for a run with an entry check is when that check ends, at most
`min(step_timeout, task_timeout)`; meanwhile its instance shows `lease_active: true`.
A scheduled run also carries its policy task id as
`catalog_task_id`: the `task_id` of its `policy.dispatch_intent`. That event is linked to
the run but recorded under the admission request, not the run's own request, so it is
read with one query by run. A manual run has none. `task_prefix` matches
`catalog_task_id`, not the run's own `task_id`, so a manual run never matches it
(Workflow #389 MCP-3 ruling). A later page continues at the first page's snapshot, after
the last run the page before it examined. A listing the deadline ended early examines no
run; a page the deadline ended early is `incomplete` and continues after the last run it
read.

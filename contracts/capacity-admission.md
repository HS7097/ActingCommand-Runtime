# Capacity admission

Runtime uses the performance owner to sample the executable installation, State,
Artifact objects and Artifact stream staging directories. Windows resolves each
target to its actual volume GUID, including junctions, and queries the bytes
available to the Runtime account once per distinct volume per cycle. An unresolved
binding or unsupported platform produces Unknown with the original native cause.
Private directory paths are not capacity-fact fields.

Each binding resolution opens its nearest existing ancestor with a temporary
attribute-query handle, follows reparse targets, and obtains the normalized final
GUID volume root. Sampling and admission use this same resolver; each call releases
its handle. Missing GUID identities, native errors and results exceeding the bounded
UTF-16 buffer remain unavailable. Only the volume root enters the capacity identity.

`capacity_thresholds` in the actingd configuration contains `hard_bytes` and
`soft_bytes`. Defaults are 536870912 (512 MiB) and 2147483648 (2 GiB), with
`0 < hard_bytes < soft_bytes`. These are initial policy values, not a measurement
or a reservation. The existing performance interval defaults to two seconds;
capacity freshness is twice that interval. Optional counter shutdown does not
stop capacity sampling.

**Changing the thresholds** (Workflow #513, since 0.12.197). Both keys may change while
the Runtime runs ([runtime-config.md](runtime-config.md), "Keys a start read once").
Before the request that changed them is answered, the Runtime takes one fresh sample,
judges it by the new pair and records it at once through the same `perf.summary`
producer, whatever the summary-due rules say; every admission after it decides by that
fact, so none is decided by the pair before, whichever way the pair moved, and the rules
below are unchanged. A stream already open keeps the allowance its last decision gave it
(at most one chunk, below). A change that leaves the pair as it was, one of another key
among them, samples nothing and does not wait for a sample under way.
A start's first capacity check, its preflight, runs before any instruction value is
restored, so it reads the pair of the configuration file, and so does what the start
writes until the restore; the restored pair is taken as above before any instance is
prepared or business admitted. So a pair set by instruction does not carry a start: while
the free space is below the file's `hard_bytes`, a lower one set by instruction keeps the
running Runtime working and its next start is refused all the same. Change the file too
when the new line is to last. A `hard_bytes` set above the free space stops no Runtime and
closes the gate to new work until it is lowered or cleared ("While the gate is closed" below;
[runtime-config.md](runtime-config.md), "Keys a start read once").

Capacity is sampled every interval, but a sample is recorded only through the
single `perf.summary` producer. A summary is due when none has been recorded yet
in this owner epoch, when the summary interval (60 seconds by default) has
elapsed since the last recorded summary, or when the live sample changed
materially against the last recorded capacity fact: a volume (identity plus
purpose set) appeared or disappeared, a volume's state changed, its available
bytes went to or from unknown, or they moved by at least 5 % of the recorded
value or by at least 1 GiB. A material-change summary is recorded at most every
10 seconds after the last recorded summary (not configurable) unless a volume's
state changed or (since 0.12.198) the sample closes or opens the gate, which bypass
that floor. The recorded summary carries the host
performance context of that moment (unavailable only when counters are disabled
or its window holds no data), the latest capacity sample and the ledger commit
window.
Ticks on which no summary is due record nothing.

Each small typed B3 `PerformanceSummary.capacity` is committed directly to
GlobalLedger before it can authorize business. It includes owner epoch, original
Unix and monotonic observation times, thresholds, volume identities and purpose
sets, available bytes or Unknown, and native failure detail. It needs no context
artifact. A recorded fact enters the derived view only with its append receipt;
queuing and appending do not refresh observation time. A sample that records no
summary replaces only the derived view's live sample and keeps the last recorded
fact's reference, so freshness, binding and thresholds follow the live sample.
Admission carries its decision time and the fact reference: the EventId/sequence
of the last recorded fact, which may lag the live sample by at most the summary
interval and the 5 % / 1 GiB band, or by the 10-second floor for a material
change without a state change. A failed recording clears the derived view and
returns its error. Missing, failed, stale, future, changed-binding or
cross-owner facts refuse new work. Old summaries without capacity do not authorize
capacity admission.

An admission whose fact is stale (`outside_freshness`), and only such an admission,
first samples capacity once more through the same `perf.summary` producer, the
summary recorded at once whatever the summary-due rules say, and decides on that
fact (#411 A34): a late periodic sample under host load does not refuse by itself.
This holds for business admission and Artifact byte admission alike, at most once
per admission. A re-sample that cannot be taken records its Unknown volume and
cause and refuses; one that cannot be recorded returns its error. Thresholds,
owner and binding checks are unchanged.

For each required volume, `free < hard` refuses and `hard <= free < soft` warns.
Known new Artifact bytes require `free >= hard + bytes`, using checked addition.
All relevant volumes must pass, including the actual target of a future shard or
staging file. Capacity refusal is nonfatal for this attempted admission; it says
nothing about earlier device inputs or already committed effects.

**While the gate is closed** (since 0.12.198): the last capacity sample holds a volume with
`free < hard` or one whose free space is unknown, or no sample is recorded. The policy
evaluation reads that as it starts and dispatches nothing. Every candidate waits with
`capacity_admission_refused` (`operation` `evaluate_policy_cycle`), with no wake of its own
and no dispatch intent ([scheduling-blackout.md](scheduling-blackout.md), "Order of the
deferrals", position 2a); the schedule explanation shows it as the task's `why`. So however
long it lasts, what the evaluations record of it does not grow with their number: before, each
one dispatched a due task of every application and had it refused, three records at least
each time. What they still write is bounded. A clock slot whose grace passes meanwhile, or
which its next slot supersedes, is recorded once as ever (`clock_slot_expired`,
`clock_slot_superseded`). An instance with no dispatch in an evaluation records its
reservations for the facts it does not know (`planning_fact_unknown`, of severity info), one
for a new snapshot of its facts until its activity window's quota is used, as under a pause:
before, its refused dispatch stood in their place. No task due or coming due sets a wake for
an instance already asleep. A wake that is planned stays and comes at its time, whether it
was planned before the closing or when an instance went to rest during it: the emulator
starts, the startup package is refused once, and the instance stays awake with its due work
until the gate opens; so does an emulator that memory relief stops meanwhile, asked to start
again at the next check. Neither is new in 0.12.198.
The sample that closes the gate and the one that opens it are each one `perf.summary`,
recorded at once and waking the policy driver, so the next evaluation after the opening
dispatches as usual; while the gate stays closed the summaries of the interval go on as ever.
A `perf.summary` is of severity info whatever its volumes hold, and the pressure's start
(`perf.pressure_started`, once below `soft_bytes`) a warning, so the closing says itself what
it is: one `runtime.failed` with system links whose outcome is the error
`capacity_gate_closed` (`capacity_purposes`, what the volume is used for; `free_bytes`;
`limit_bytes`, the hard line; `count`, how many volumes close it), and before it the line
`ERROR actingd: capacity_gate_closed …` of the daemon's log. The opening is one of the info
`capacity_gate_opened` (`elapsed_ms`, how long it was closed; `limit_bytes`), told the same
way. Each is told once: with changed thresholds before their request is answered, otherwise
at the performance tick that finds it or the next one. Nothing repeats it while the gate
stays closed; only a volume that cannot be read has the monitor's own records of its failed
samples beside it (below). A start begins with an open gate: one whose thresholds in effect
close it says so once more, and `elapsed_ms` counts from there; one that the file's pair
refuses does not run and says that instead. The
evaluation judges neither the sample's age nor its volumes' bindings; the admission does, by
the rules above, and still refuses a dispatch that the closing met between its evaluation and
its admission. What a client asks for is answered as before: a run, a lease or a capture is
refused `capacity_admission_refused` at once, with its records.

The performance owner records first sampling failure, escalation on the third
consecutive failure, and recovery through existing monitor events. Low-space
transitions use the existing performance pressure family. Capacity remains
recoverable in the same loop; Ledger failures remain fatal.

**How much is stored and how long the disk lasts** (#285 S12, since 0.12.205). The gate
above speaks when the disk is almost full. This says early that it will be: a reading a
minute after the start and then every `storage.sample_interval_ms`
([runtime-config.md](runtime-config.md), "The `storage` section"), recorded as the runtime
fact `host.storage` ([runtime-fact-store.md](runtime-fact-store.md)) and shown by the Lab's
`status` as its block `storage`. **It only tells: nothing is deleted, cleared, stopped or
refused for it.** What each number is and what it costs, however long the history:

| Number | Where from | Cost |
|---|---|---|
| `free_bytes`, of the volume the state root lies on | the last capacity sample above | none of its own |
| `database_bytes`, `log_bytes`: the lengths of the database file and of its write-ahead log's | the file system | two lookups |
| `database_free_bytes`: the pages of the file that hold nothing and are used again before it grows | two fields of the database's first page | that page and the schema's ([runtime-database.md](runtime-database.md), "How large the file is") |
| `materials_bytes`, `materials_files`: every file below `artifacts\` and the kept frames below `kept\` | summed by the walk the frame cleaner makes at each pass start anyway, ten minutes apart at least ([ledger-store.md](ledger-store.md), "Frame cleaner"); `materials_counted_at_unix_ms` is when | none of its own: a reading walks no folder. The cleaner's round and the reading take turns on one thread, so a long walk makes the next reading late; who asks for `status` waits for neither and is answered the last reading |

- **Not counted**: the log is its largest use since the start, cut back only by a clean stop,
  so it is in no growth. Spilled frames, recordings of the Lab and everything outside the
  state root are in none of the numbers but `free_bytes`. A file whose size cannot be read is left out
  of the materials and counted in `materials_unread_files`; the cleaner's walk goes on and lists it as
  ever. `archive_bytes` and `migration_peak_bytes` are `null` in the Lab's block: names kept for what
  later slices of #285 take out of the database, and for the room that needs.
- **The growth** (`growth_bytes_per_day`, since `growth_since_unix_ms`; it can be negative) is
  that of the database file and, where they lie on the same volume, of the materials, from the
  newest reading that is a day old. While there is none that old it is from the oldest there is,
  and absent while that is less than six hours ago: a start or one busy hour is no day's growth.
  Readings older than two days count no more, and none from before a stop of the Runtime: when a
  reading comes more than an hour later than it was due, the growth starts anew from it and is not
  known for six hours. **`days_left`** is `free_bytes` divided by it, absent while nothing grows: an
  estimate that other programs on the volume and a busier day shorten.
- **Two lines** warn: `free_bytes` below `storage.free_warn_bytes` (`capacity_free_low`), and
  `days_left` below `storage.days_left_warn` (`capacity_days_low`, with the numbers it was judged
  by). Each is said as it is crossed and again each `storage.warn_repeat_ms` while it holds, with
  how long it has held (`elapsed_ms`). One info says that it is over (`capacity_free_recovered`,
  `capacity_days_recovered`): when three readings in a row were clear of the line, which is a tenth
  over it for the free space and half over it for the days, or nothing grew; or at once when the line
  is set to 0. A reading under the line or near it, one that does not know the number and a stop as
  above start the row anew, so a number that goes up and down from one reading to the next is one
  warning. One that was clear for three readings and is under its line again is a new one, said at
  once. A number that is not known starts nothing and ends nothing. What was said is kept in the
  fact, so a restart neither repeats a warning nor forgets one. A database that cannot be read is
  one warning until it is read again (`capacity_usage_unreadable`, its cause the database's
  failure), and leaves only its own numbers out.
- Each is one `runtime.lifecycle_observed` record with system links in the phase
  `device_state_observed`, severity by its code, and one line of the daemon's log; none is a
  `runtime.failed`, which without an instance would end every fact that lists that type in its
  `invalidate_on`. A rule of `agent_wake` that names `storage_low` sends the two warnings to its
  channel ([agent-wake.md](agent-wake.md)).
- **The defaults.** 32 GiB is twice what the write-ahead log alone may take while a large table is
  checked (`ledger_observer.scrub_whole_file_check_wal_limit_bytes`, 16 GiB): once for that, once to
  act in. Thirty days, because a day's growth is easily half or twice the next one's, so thirty days
  by the estimate are two weeks at the least, time to find a place for the data.

In `start_with_provider`, startup preflight follows successful Ledger construction
and precedes Provider assembly. `start` passes a Provider that its caller has
already constructed. Preflight returns the same performance owner used by the existing thread. A
low/Unknown initial fact is recorded before the existing failed-start cleanup.
Once start preparation ends and before any thread can admit business, Runtime
samples capacity once more through the same `perf.summary` producer; whether that
sample is recorded still follows the summary-due rules above.
Direct/scheduled task admission follows replay resolution. Lease admission and
queued transfer authorization use the same predicate; rejection of a successor
must still release the previous owner. Lease-free observation and monitor windows
also require this admission.

If a monitor captures a frame and its subsequent Artifact byte admission is
refused, the capture remains recorded as performed. The existing monitor failure
owner records the failed attempt, unperformed recognition and capacity reference,
then keeps the monitor loop running. Actual Artifact I/O failures remain fatal.

ArtifactStore consumes Runtime's read-only committed projection at stream open,
prepared-byte commit, and a stream write that the last decision does not cover.
These admissions and capacity inheritance require an installed owner. Its absence
returns fatal `capacity_owner_missing` during `admit_artifact_bytes`, without a
capacity decision or fact reference. Opening a store for reads and verifying
material remain valid without an admission owner.

Workflow #407 PF-1 (0.12.37; `contracts/v012-register.md` §1.248): one decision on a
stream covers `artifact_store.stream_admit_chunk_bytes` bytes (default 1 MiB;
[runtime-config.md](runtime-config.md), "The `artifact_store` section"), counted from
the write that took it. A write within what is left takes no decision. A write beyond
it takes one for its own bytes, as every write did before PF-1, so a refusal has the
same meaning, condition and code, and never comes earlier. A refusal, a stale fact or
a changed binding surfaces at most one chunk later than it would have, and a stream
may pass the hard threshold by that much (the projection never reserved storage, and
its fact already lags by the band above). 0 takes a decision for every write, and a
store whose owner sets no value keeps 0: the Runtime's host hands the value in effect
to its store at start and after every change; offline tools and fixtures set none. A
stream takes the value when it opens and keeps it. Stream open, Drain and the seal's
zero-new-byte decision are unchanged.

The edges of that rule (CHECK-M addendum item 2):

- **Several streams.** The allowance is each stream's own count, not shared and not held
  by the owner: a decision reserves nothing. "At most one chunk late" is per stream. The
  whole machine's bound is the chunk times the live streams, each of which may write what
  is left of its own chunk after the volume fills. Production's live streams are one
  diagnostic stream per run in progress and short-lived PPOCR diagnostic documents.
- **A write larger than what is left, or than a chunk.** One decision for all of that
  write's own bytes, before any of them is written; what was left does not count towards
  it. Refused, none of it is written. Allowed, a write of a chunk or more leaves nothing over.
  Such a write is never late.
- **A changed bound volume.** A stream binds at its opening decision and compares at each
  later decision, so a change is seen at its next one, at most a chunk of bytes later:
  `capacity_admission_refused` with `binding_changed`, as before. Those bytes go through
  the file handle the stream already holds. Drain still passes it, as before.
- **An I/O failure.** A file write that fails inside a chunk takes no new decision. It is
  the stream's fatal `artifact_write_failed` with its native detail and the last decision
  as context; the staging file is removed and the stream stays failed. The count ends
  with the stream, so nothing leaks: no other stream's chunk and no later decision moves.

Trusted terminal/error/release owners select Drain in Rust; there is no client or
resource field for it. Drain still requires an owner. A stream retains the owner
used at its successful open; sealing its already-written bytes uses that same
owner, including when a store opened for the same root performs the seal.
Low or stale capacity decisions do not block this trusted completion. The
projection does not reserve storage: an I/O
failure can still occur after successful admission. Original error code, operation,
native detail, optional raw OS code and bounded secondary causes remain intact,
with capacity fact references as context. A real cleanup or Ledger failure is
fatal even when its primary admission refusal was nonfatal.

Runtime evidence exports share this projection, including ZIP output writes. A
capture pipeline receives its caller's existing ArtifactStore; its standalone
constructor keeps the original capture provenance and retention profile. A
target on a volume absent from the committed sample is Unknown. The ZIP writer
retains its first write refusal/error through finalization and cleanup.
The same decision accompanies output-directory preparation, temporary-file
creation, verification, publication and cleanup failures. Primary and secondary
native OS errors are retained; Host classification follows the original error's
fatality.

Detachable offline resource tools do not construct a production Runtime capacity
owner. Formal offline Ledger maintenance retains its existing ownership, inactive
recovery and error rules. Its recovery-reference restore uses a separate byte-copy
entry, outside the admission calls described above; this does not establish
capacity admission for that restore path.

Frame pressure uses the same existing `CaptureFrame` material path. FrameStore
owns resident bytes, pressure selection and recognition state; CapturePipeline
retains each frame's original context. Each selected frame is encoded or borrowed
individually, admitted as Business bytes, and committed through ArtifactStore.
Only successful Created, verification, Verified and the Host's required pin
permit the resident payload to be replaced by its original artifact reference.
Reads verify that reference and the retained original PNG length and hash.
Already published frames release resident memory without another write.

A frame store's memory budget is the sampled available and total memory less
`os_reserve_bytes` (2 GiB), capped by `max_mem_bytes`. #411 A67 (0.12.12): a sample
that leaves a budget below the floor after the reserve, zero or not, no longer fails
the open (with `frame_store_usage` or on its watermarks); the store opens, and
refreshes its budget, on `floor_mem_bytes` (default 256 MiB, never above
`max_mem_bytes`), whose watermarks and flush workspace validate, and holds the
warning `frame_store_budget_floor_applied` (`memory_total_bytes`,
`memory_available_bytes`, `memory_reserve_bytes`, `memory_floor_bytes`) while its
budget stands on the floor. A sample that leaves at least the floor is used as
before.

#411 A67-R (0.12.13): the Runtime records that warning when the budget of its
capture frame stores enters the floor, at the start (the daemon-start preparation's
open) or at a refresh (a later open, a frame's budget refresh or an admission's
limit): its daemon lines in actingd's log (the developer line
`WARN actingd: frame_store_budget_floor_applied` with the four values, then its
`OUTCOME actingd:` envelope), then one Warning `runtime.failed` with system links
whose outcome is the warning (detail `frame_store` /
`frame_store` / `artifact_store` / `frame_store`). All capture frame stores share
one floor watch (`BudgetFloorWatch`): a budget that stays on the floor records
nothing more; one that leaves it and comes back is recorded again. The start
records an entry before it goes on; later entries are recorded by the lease
sweep's next tick. A failed record is fatal to the Runtime, as the sweep's other
ledger records are.

The original memory budget admits the live frame/copy, PNG workspace and material
verification buffer before allocation or publication. Host copies run inside one
synchronous pipeline operation: a fresh budget is sampled before the copy, and
the caller's original remains charged through recording, publication and pressure
polling, including failure returns. An incoming frame remains charged while
history is published, until its charge transfers to the resident entry. Each
material candidate refreshes the budget and includes both live charges alongside
resident bytes, verified-read material and the publication buffer. Encoding checks
that same live set with its codec workspace before allocating it. The original
charge is released only when the synchronous material operation returns.
RGB8/RGBA8 Fast/Up encoding reserves the locked codec's rows and both compression
outputs, including allocation overlap. It appends to a preallocated output buffer
without growing it; the admitted byte limit applies even if the allocator supplies
more space. Supplied original PNGs are borrowed. No batch of encoded frames is
assembled. Completed encoding releases its workspace reservation; refused
persistence keeps the actual resident charge.
Insufficient workspace returns nonfatal `frame_workspace_unavailable`, while
the original pixel-layout owner classifies malformed incoming frames before
copying or encoding. The admission error retains that category. Readonly capture
rejects that category with `capture_frame_invalid` / `CaptureFailed`, an
Indeterminate CaptureFailed and NotPerformed RecognitionFailed, and a Failed
receipt referencing the recognition terminal. The request does not poison Host
health; failure to record its facts remains fatal. Sealed-material validation,
identity/hash and real persistence/recording failures retain their fatal route.

Prepared-byte admission refusal emits the existing typed ArtifactStoreFailed
record at BeforePublication with its attempted identity and capacity decision;
it does not attach a readable artifact. Errors before preparation retain their
original frame context for the Host's existing lifecycle failure record.
Optional pressure refusals are typed per-frame results, stop further writes in
that pressure round and do not increment successful persistence or dropped-frame
counts. Explicit persistence cannot immediately retry the refused write.
The existing pressure poll may resume on available workspace and a fresh allowed
capacity decision; the original request deadline and cancellation still apply.
Required current-frame evidence must exist before an observation can succeed.

Host publication constructs one existing single-Verified sink per original frame.
History publication uses the history frame's links and pin; it cannot consume the
current frame's receipt. Frame pressure never uses Drain to admit a new PNG.
The existing stream's trusted zero-new-byte seal and publication rollback are
unchanged. FrameStore does not create segment ZIPs, side manifests or screenshot
files. Cleanup releases resident ownership only; old directories and all published
objects remain with their original Ledger/retention owners.

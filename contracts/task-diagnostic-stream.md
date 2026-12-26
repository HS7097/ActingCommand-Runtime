# Task diagnostic stream

The existing task terminal may carry `task_timing`, a bounded observation of
`recognition_evaluate`, `diagnostic_record_write`, `capture_recognition` and
`recognition_completed_record`. Each has separate preflight,
execution and finalization counts, error counts, accumulated/maximum microseconds
and a last sample with its actual frame/recognition or record index. The clock is
the current process's `std::time::Instant`. These spans do not share the origin of
RuntimeClock step/dispatch values, summary `runtime_ms` or event Unix timestamps.
The recognition result describes the outer page-batch Result; individual page
failures remain in the original page outcomes. Home preflight does not measure
this batch call and remains unobserved; entry recovery retains its own budget
origin within the preflight phase.

The kernel supplies its original start/deadline only for observation. A last
sample records the task budget known before that call; absent/not-started budgets
and incomplete conversions are explicit. A measured zero is a valid measurement,
not a replacement for a missing sample. Checked count, duration or accumulation
failure marks the observation incomplete without changing the original result.
The original `TaskTimingFailure` remains in milliseconds and is also retained in
the terminal observation with its phase and budget origin.

The record-write span includes the original encode/framing/append call, including
an Err return, and excludes the document footer and seal. It never writes its own
measurement into that record. The existing task terminal receives the snapshot
after the last diagnostic record returns. An existing permitted RuntimeFailed
lifecycle record can carry the snapshot when diagnostics are aborted; the
original deduplication and LedgerFailure prohibition are unchanged. Missing
terminal/failure evidence, interrupted execution and older records do not supply
timing observations. No extra event or artifact write is introduced.

`capture_recognition` measures the original Host recognition-state handling and
CapturePipeline recognition call through its returned Result, including early
returns and errors. `recognition_completed_record` measures only the original
RecognitionCompleted arm, including its ordered recognition and task Ledger
commits; the preceding active check and trace offset are outside that span.
Both freeze the original frame/recognition identities before the call, record
the original Result with record_index absent, and update only the fixed in-memory
Observer summaries. Identity clearing still follows both successful commits.
Unentered summaries are omitted and decode as Unobserved; observed zero and
Incomplete remain explicit. The existing snapshot and terminal carry the last
completed calls without an extra event or query.

The optional task_failure.check_position is postcondition_before_capture or
postcondition_after_capture only for Task/Postcondition timing failures. It
identifies the original await_postcondition deadline check that returned the
error. A missing position is unobserved. The original scope, stage, elapsed/limit
values, checks and sleeps are unchanged; entry recovery forwards the same error
position while retaining its original observation phase and budget origin.

Each phase may also carry a fixed `boundaries` object. `capture_page` covers the
original kernel call from before capture through page/scene/OCR result handling,
including returned errors. `capture` covers the complete Host capture call;
`capture_active_pressure` covers its initial active and pressure checks,
`capture_backend` the original retained backend call, and `capture_material` the
successful backend arm through its returned frame or error (FrameStore, PNG,
material persistence, pinning, pressure and configuration handling).
`capture_completed_record` and `recognition_started_record` cover their original
Host arms. `input` covers the complete original Host input call. `post_input_wait`,
`retry_wait`, `page_recognition_wait` and `postcondition_wait` cover only their
original wait calls, with the original duration expressions and results.

`effect_completed_record` covers the complete original Kernel record call,
including Host active/trace handling and the EffectCompleted arm. Its original
Result and Task budgets are retained before error propagation. `input_to_effect_completed`
starts at the existing input observation's end, before its aggregation, and ends
at that record return. `effect_completed_to_post_input_wait` starts at the same
record return and ends at the original post_input_wait start; it includes the
original operation-state update and observation/entry preparation. The original
input and wait endpoints are unchanged. Two fixed Observer markers require the
same task, phase, timing context, step, action and known frame/recognition. They
are consumed once and cleared on a new input, context or phase. An unmatched or
unclosed marker is Incomplete in the existing snapshot; it never borrows a later
action's endpoint. A returned record error completes the first bridge as Err;
it does not start the second bridge.

`recognition_payload_append` and `recognition_task_append` retain the two ordered
RecognitionCompleted commits separately. `effect_completed_append` retains the
single original TaskEffectCompleted commit, before the unchanged capture-evidence
transition. Their fixed `recognition_payload_stages`, `recognition_task_stages`
and `effect_completed_stages` contain `fact_gate` (original lock acquisition),
`draft` (construction and sanitization), `writer_response` (the original Ledger
call), `device_diagnostics`, `fact_sync` (including required invalidation), and
`pipeline` (the original performance callback after dropping the Fact gate).
An original error completes the entered observations before it propagates;
later, unentered stages remain Unobserved.

Since 0.12.37 (#407 PF-2, [register §1.252](v012-register.md)) the two families
`recognition_payload_stages` and `recognition_task_stages` also hold the two
ordered RecognitionStarted commits: `recognition.requested` in the first and
`task.recognition_started` in the second, each with the started record's frame
and the recognition's id. A family's `attempts` is therefore started records plus
completed records. `recognition_payload_append` and `recognition_task_append` stay
RecognitionCompleted's alone, and `recognition_started_record` still covers the
started arm. One family holds one stage of both records and does not split them;
the started record's share of a stage is bounded by the record spans: at most
`recognition_started_record`, and at least that stage's total over the two families
less `recognition_payload_append` and `recognition_task_append`. A
`first_observed_expiry` in a started commit's stage names the family's
`*_append` boundary with that `append_stage`.

The same Ledger append reply transports process-local endpoints for `ledger_queue`
(immediately before sending through writer receipt), `ledger_persistence` (writer
receipt through backend persist return, including validation/preparation), and
`ledger_publication` (successful backend return through retention/index/event/
statistics publication and original reply preparation). `ledger_durable` directly
covers only that backend persist call inside persistence; for an observational
append that call contains no WAL sync (see
[Durability classes](ledger-store.md#durability-classes-workflow-191-i)). An earlier store error
ends persistence at store return; publication remains unentered. Channel creation,
sender setup, response send/wakeup tails and post-reply delivery are outside these
inner spans. No cumulative statistics subtraction supplies a missing endpoint.
Missing same-request reply observations stay absent; partial endpoints/results
remain Incomplete, with unknown duration/result represented explicitly.

`ledger_send` covers the same original send_command call, after command construction,
with its own original Result. Queue retains its original endpoints. Each append
stage family also retains one optional `writer` snapshot from that same reply,
replaced on every append; a missing reply never reuses the previous append's data.
It includes the send return and writer receipt relative to this send's start,
and the writer's immediately preceding completed command kind, processing span,
reply-send result and after-reply span. Previous processing starts when the original
writer receive returns and ends after its original match arm, including reply,
tail work and local drops. After-reply starts after the original send result and
ends at that same arm end. Its Ok means the original tail returned, while the
separate reply result describes response.send; neither proves subscriber delivery.
Previous work has no current-task identifiers, budgets or aggregate attribution.

Endpoint direction and checked microsecond distance are relative to the original
same-append send start. Sub-microsecond distances may round to zero without losing
their before/after direction. `receive_order` preserves receipt before, at or
after send return; there is no fabricated negative or zero wait. The writer's
`previous_work_relation` states completed by send start, overlapping send, or
starting at/after send return. Unobserved/Incomplete remain explicit. These direct
process intervals include thread scheduling. After-reply is nested in processing;
send overlaps queue. A single predecessor cannot establish queue depth, complete
waiting history, CPU/SQL cost or the cause of an uncovered gap. No query, extra
command, event, diagnostic channel or timing-history buffer supplies these fields.

The optional `writer.previous_project_view` carries the preceding SQLite
ProjectViewPage command's own fixed internal observations. Older records and
other preceding commands/backends omit it. These distinguish original database
connection acquisition from work performed after acquiring its guard: Deferred
transaction establishment, snapshot reading, record and fixed-prefix verification,
sequence selection, page/context/profile projection, and original transaction
close operations. Each stage uses its own original endpoints and Result; nested
transaction and inner spans are not added or subtracted to derive another stage.
An automatic transaction drop has no observed rollback return. Missing and
incomplete stages retain their own state without replacing the original query
Result or reusing an earlier command's stages.

The fixed stages are `admission` (original bounds and initial budget check),
`connection`, `with_connection`, `begin_transaction`, `read_snapshot`,
`verify_snapshot`, `prepare_events`, `select_sequences`, `project_page`, `commit`
and `rollback`. `with_connection` ends before the original connection guard drops.
Verification includes the original prefix lookup and fixed boundary checks. On a
Runtime read it also applies each authenticated tail row to the writer prefix's
retention and event indexes; a fallback full read rebuilds the prefix with both
indexes within verification. Preparation then borrows the prefix's metadata and
indexes without copying, annotating or re-deriving them. A read whose prefix
extends past the writer head, and offline or read-only reads, consume their fully
authenticated snapshot and retain the original per-item budget checks and
retention annotation. Page projection includes index creation where an index is
created, and its original final budget check. Only the original explicit
transaction calls can complete commit/rollback observations.

The same command's scale observations use already available snapshot byte and
row counts, original bounds and returned sizes. Unknown or overflowing values
remain explicit; observation performs no extra query, traversal, serialization
or hash pass. Stages and scale belong to that preceding writer command, without
current-append task/frame identity or query/record content. These remain in the
existing TaskTiming snapshot/terminal or permitted lifecycle carrier, with no
additional event, diagnostic channel or command history. #422 LN-6: the writer
keeps no verified prefix; each Runtime-source read authenticates the keyed meta row
against the writer's head and reads and authenticates only the rows it selects
(`ledger-store.md`), so its snapshot-read, verification and preparation stages and
its raw and verified counts stay unobserved. Offline and read-only snapshots still
verify everything. The physical read transaction, selection, projection, replies
and all limits retain their original behavior.

Scale fields retain request/selection and original event/byte/recovery-context
limits; raw bytes and event/link/artifact row counts; verified/prepared/selected
counts; and returned event/recovery-group counts. Prepared events may describe
completed work before a failure. Returned counts are observed only after the
whole SQLite query returns Ok. Raw bytes are snapshot input size, not encoded
response size; no extra serialization supplies a return-byte count. Checked count
conversion failure maps to Unavailable/CountOverflow. The optional `read_budget`
retains the existing byte/event limits and its deadline through the same checked
relative endpoint mapping. Null means that original optional budget is absent;
it does not grant a new execution deadline or alter a query Result.

Boundary samples have no record index. `last_call` adds the same call's budget
after return and its already known logical step/action. Identity is frozen before
the original clearing; a frame or recognition identity not yet issued is null.
The two append samples retain their common original frame/recognition identity.
All summaries use checked counters and microseconds in constant space. Parent
and child spans overlap and must not be added together.

`first_observed_expiry`, when present, retains the first completed interval
observed with a nonexpired Task budget at entry and an expired Task budget at
return. Completed inner append intervals are considered before their enclosing
append; later outer observations do not replace the first recorded interval.
This identifies a directly covered interval, not the first actual expiry instant
or a cause inferred across unmeasured gaps. Already-expired entry, entry-recovery
budgets, missing endpoints and incomplete aggregates cannot establish it. The
original four summaries retain their original endpoints and meaning.

The Runtime still times each connection's `receive`, `validated_dispatch`,
`policy_identity_projection` and `receipt_write` (the read-frame, validated
operation, projection return and write-frame results; dispatch excludes receipt
construction), resetting them for each read. From ledger revision 3 (Workflow
#378 A3, model-378 §8.1) no record carries them: a connection failure is recorded
as the record's outcome, and the timings, like the PPOCR provider's failure
source and message, stay in the process's memory and are not written to the
ledger or to a log. Successful requests and client timeouts alone create no new
server fact, and no server span proves that the client received a receipt.

The existing Planning process failure output serializes only the original
header-I/O request/correlation/expected-owner/PID and native I/O kind/code. Its
already opened snapshot retains the original RuntimeFailed and lifecycle event
selection, with per-event request/correlation/known-owner comparisons and counts.
Null means unavailable, false means an observed mismatch. Zero matches within
those selected kinds cannot establish server progress, shutdown or full-event
coverage. No additional Runtime query, connection or request supplies evidence.

The optional `diagnostic_record_write.subphases` contains exactly `encode`,
`framing`, `capacity_admit`, `file_write` and `material_update`. Host measures the
original serde call (including its typed `to_value` conversion) and checked
framing/reserve/comma/newline work. ArtifactStream returns in-memory observations
of entered calls within that same single append: the capacity check (the chunk
count, and the complete capacity decision/binding/Drain check when the last decision
no longer covers the write, Workflow #407 PF-1; [capacity-admission.md](capacity-admission.md)),
the actual file write, and the original hash/count update of only the successfully
returned bytes. Each short-write iteration keeps its own check and file/material call
in the fixed cumulative counts and last sample, so `capacity_admit.attempts` still
equals `file_write.attempts` and counts checks, not decisions. Host adds the actual
record index and merges into the original phase/run.

A run's diagnostic stream caches its capacity allowance itself (Workflow #407 PF-1, CHECK-M
addendum item 2; `contracts/v012-register.md` §1.248; [capacity-admission.md](capacity-admission.md)
is the rule):

- **Per stream.** Each stream has its own count; streams share none, and the owner holds none.
  "At most one chunk late" (`artifact_store.stream_admit_chunk_bytes`, default 1 MiB) is per
  stream. The whole machine's bound is the chunk times the live streams.
- **A write larger than what is left, or than a chunk.** One decision for all of its own bytes,
  before any is written. A refused record leaves nothing of itself in the stream, and the run takes
  the refusal path it always took.
- **A changed bound volume.** Seen at the stream's next decision, so at most a chunk of bytes later:
  `capacity_admission_refused` with `binding_changed`.
- **An I/O failure.** A failed write takes no new decision and is reported at once as the stream's
  fatal `artifact_write_failed`; the stream stays failed, and its count ends with it, so no other
  stream's allowance moves.

Every subphase retains attempts/errors/total/max/last with checked microseconds
and accumulation. Unentered calls have `unobserved` status and absent elapsed
values; zero attempt/error/byte counts are counts, not measured zero durations.
File `successful_returned_bytes` sums only successful file returns, including a
zero return; its last `returned_bytes` is absent on Err. It does not claim how
many physical bytes an errored OS operation wrote. WriteZero and material errors
retain the original write failure even when the file call itself returned Ok.
Cleanup and other unmeasured overhead are outside these five items; their cause
cannot be inferred by subtracting subphase totals from the outer span.

The optional append observer is taken after the original append returns, before
owner abort, including on Err. Other stream calls keep observation disabled.
No state is borrowed from a previous append, stream or record. The same terminal
or permitted failure snapshot includes the last record's subphases; an absent
field in older facts means unrecorded and strict typed decoding remains in force.

Template deadline errors retain a typed `timing` observation through the original
recognition error and diagnostic error record: exact/coarse/refinement,
imageproc-returned or joint-template-color check stage, elapsed and limit in
microseconds. The original five-second deadline, check positions and messages
remain. Template PNG/ROI preparation precedes that deadline's original start.
Forensic event reads expose the optional typed fields; a run summary copies
`task_timing` only from its original terminal. Field absence means not recorded.

`request_id` identifies the actual contained-task execution. Scheduled runs also
retain the distinct `admission_request_id` from their validated PolicyRunContext,
with the original correlation/task/run identity. The task terminal keeps its
execution request link. An existing RuntimeFailed lifecycle carrier may retain
its admission request link only when that recorded admission ID and all three
correlation/task/run links match the observation. Neither request is rewritten,
and this association creates no additional event or bypass of failure handling.

The task diagnostic stream is one immutable, task-scoped `DiagnosticJson` artifact
produced by the Runtime through ArtifactStore. The Runtime writes schema
`actingcommand.runtime.task-diagnostic.v2`; readers also accept
`actingcommand.runtime.task-diagnostic.v1` (see [Schema v2 and v1
compatibility](#schema-v2-and-v1-compatibility)). Its
authority is the original GlobalLedger `ArtifactVerified` reference. Unpublished
staging bytes are not diagnostic evidence. The Runtime receipt keeps its existing
fields and artifact selection.

The Host opens one staging stream after task admission. Existing page, Home
preflight, guard and post-admission OCR evaluation points append their actual
results before the interpreter handles the original result or error. Evaluations
use the original Scene, provider calls, ordering, short circuits and unique-page
decision. The final record references existing verified screenshot, OCR,
stability and configuration artifacts by their source event sequence, native
identity and hash, using a fixed ledger cut. It does not capture or evaluate again.

Success and normally terminable failures/cancellations seal before the existing
task completion path. ArtifactStore reads back the entire stream with bounded IO,
verifies actual length/hash, and performs its existing atomic publication and
required created/verified event pair. Each task adds one artifact and O(1) new
artifact facts. A recording, seal, publication or cleanup error follows the
existing fatal/durability boundary. Fatal execution abandons the unpublished
stream; only earlier published facts remain provable. A killed process can leave
staging material without a published reference. No recovery log or background
publication is introduced.

## JSON framing and record bounds

The document is ordinary UTF-8 JSON with deterministic streaming framing:

- The first line contains the `TaskDiagnosticHeader` object fields, then
  `,"records":[` and LF, in place of the header's closing brace.
- Each `TaskDiagnosticRecord` occupies one compact JSON line. Every line after
  the first record starts with a comma. The footer is `]}\n`.
- The header binds request, correlation, task, run, instance and lease IDs to the
  artifact's publishing event. Indices start at 1 and increase without gaps.
  `parent_index`, when present, points to an earlier owning page, target or model
  result. Frame, source step action and physical action IDs are actual nullable
  links. Absence is retained; temporal proximity does not create an ID.

A serialized record is at most 1 MiB, excluding its comma and LF. OCR aggregate
and derived text each retain the existing 64 KiB limit; worst-case JSON escaping
uses at most 768 KiB for that pair. The remaining space holds the current ROI,
execution binding, IDs and metadata. Existing 4096-byte block/label strings and
1024-element provider result bounds remain unchanged. Blocks and labels are
separate records, so a legal multi-megabyte NN result does not become one large
record. Metadata that exceeds the record envelope fails explicitly; bytes are
never sampled or truncated. Serialization holds only the current source item,
its bounded encoded record and bounded provider-order indices. Each encoded
record is appended as a byte chunk; no whole-task document is assembled.

`kind` determines `data`:

The contract's `TaskDiagnosticPayload` is the discriminated transport type for
these thirteen kinds; `color_digest` exists only in v2. Host explicitly maps its
existing evaluation values to the contract DTOs; the contract has no dependency on
evaluators or Host. Forensics
decodes the same `TaskDiagnosticRecord` and rejects unknown envelope/payload
fields and mismatched payload shapes. The private wire decoder resolves
`kind/data` before exposing a typed record. Nullable values stay nullable and
floating data uses `PartialEq`. Serialization retains the existing JSON number
precision within the current bounded record. Business results remain owned by
their original evaluators.

| Kind | Actual data |
| --- | --- |
| `page` | phase (`page` or `home_preflight`), native page index/ID, matched flag, group pass/total counts and message; errors carry the failed target and original typed cause |
| `target` | target ID/kind, passed/message, actual template and color evaluation, source role/group/target index, guard phase (`guard`, `candidate_sample`, or Workflow #390 EXEC-1 `when` for the target of a candidate operation's `when`; from 0.12.37 ACT-4 `expect_after` for a target of an operation's `expect_after.target_present` or `target_gone`, on the frame it judges, the same row shape, register §1.254; from ledger revision 4 also `refusal` for a refusal marker of Workflow #411 B18 and `agreement_sample` for each agreement frame of a value test of #411 B1, `contracts/v012-register.md` §1.153 LR-4, LR-6, which an `error` row of such an evaluation carries too; from 0.12.108 Workflow #506 S5 `post_admission` for a check of a reading mark's `when_seen` evaluated on the frame the mark reads, the same row shape, register §1.571, [resource-readings.md](resource-readings.md), "A check that stands for the number") or (v2) composite member; (Workflow #396) the typed `failure` reason and the `uniqueness` check when present; the template's `scale_milli` when its target declares `scales` (REC-5); from ledger revision 4 the template's `luma` `{mean_ratio_milli, contrast_ratio_milli}` when its target declares `luma_floor` (#411 B13, LR-2) and a value test side's `problem` `no_agreement` when its agreement frames did not agree (#411 B1, LR-5); from ledger revision 12 the template's `allowance` `{allowance_milli, reached}` (`reached` `threshold`, `allowance` or `neither`) when the frame is an instance's whose template allowance is above 0, beside the declared `threshold`, a required and a forbidden mark alike, and the same member on an OCR region's anchor (#479 TPL-ALLOW, [runtime-config.md](runtime-config.md), "Template allowance"); from ledger revision 13 the template's `smoothed` `{sigma_milli, scale_milli, dx, dy}` when the match reached its bar only on the second comparison on a frame the frame gate resampled, both sides smoothed, its box and scores that comparison's (Workflow #392 RM-1, [display-adapter.md](display-adapter.md), section 8); from ledger revision 19 two optional members, each only on the row of a target of that judgement: `color_share` `{region, pixels, near_pixels, share_milli, min_milli, colors, tolerance, median}`, the share of the area's pixels near one of `colors` within `tolerance` on each channel (`floor(1000 * near_pixels / pixels)`, passed from `min_milli` on) and the area's per-channel median, and `color_compare`, two areas by their medians `{measure, region, against, region_median, against_median}` with `luma_delta` and `min_delta` (`measure` `luma`) or `rgb_delta`, `expected_delta` and `tolerance` (`rgb`); the row of a `color_share` target carries the first, passed or not, and no Runtime writes `color_compare` yet |
| `color_digest` | (v2) actual `color_digest.v1` evaluation of its parent target row: algorithm, grid, active cells, mean/max/worst cell, both thresholds and the observed digest |
| `ocr` | requested/resolved region evidence, provider `raw_text`, business `derived_text`, aggregate confidence, actual selection/execution metadata and block count; from ledger revision 15 the region evidence's `between` (both anchors' matches and insets, `top_from`, `top_offset`, `min_width`) for a region between two templates, and its `unresolved` word `region_too_narrow` ([ocr-fields.md](ocr-fields.md), "A region between two templates") |
| `ocr_block` | original text/confidence/rect with `source_index` and `derived_rank` |
| `nn` | actual requested ROI, selected label/score, selection mode and label count |
| `nn_label` | original label/score with `source_index`; separate derived candidate flag/rank |
| `error`, `unexecuted` | existing cause or unexecuted reason at the original evaluation boundary, as an `outcome`: a recognition error's is the registered outcome of an evaluation that refused to conclude, else the recognition pack's code (`recognition_pack_invalid`, `ocr_region_unresolved`, ...), beside its region, timing and sample; an unexecuted page's is `batch_validation_failed` or `batch_terminated`, an unexecuted guard's `contained_task_guard_skipped` or `contained_task_guard_page_mismatch` |
| `step_started` | actual step index and RuntimeClock monotonic timestamp |
| `step_elapsed` | actual start/end timestamps, checked monotonic difference and completion flag |
| `artifact` | original ArtifactVerified sequence and projected native artifact reference |
| `terminal` | interpreter result or original error code; unavailable executed-step counts are null |

A post-admission `ocr` row's `execution` is the provider's execution evidence of
that read: its invocation and session, `requested_provider` and
`resolved_provider`, the CUDA selector and identity (CUDA only), the provider and
runtime identity, the model, and `cpu_ep_registered`, `cpu_fallback_disabled`,
`fallback_forbidden`, `fallback_observed` and `complete`. Workflow #407 GPU-1 C
(since 0.12.44; register §1.286; design `rd-1031/perf-407/design-gpu1.md` §2.4,
§6.2): the provider members are `cpu`, `cuda` or `directml`, and the evidence is
recorded only in one of four bindings, the recognition pack's (runtime-client's
official OCR reads the same four):

| requested | resolved | `cpu_ep_registered` | `cpu_fallback_disabled` | `fallback_forbidden` | `fallback_observed` |
| --- | --- | --- | --- | --- | --- |
| `cpu` | `cpu` | true | false | true | null |
| `cuda` | `cuda` | false | true | true | null |
| `directml` | `directml` | false | false | false | true or false: whether a model role that ran in the read had a node on the CPU |
| `directml` | `cpu` | true | false | false | true (the whole model on the CPU after a fallback) |

A read whose evidence is any other combination fails as the provider's invalid
response (`recognition_pack_provider_response_invalid`) and writes its `error` row in place
of an `ocr` row. `directml` is a new value of the free-text
members, not a new shape: ledger stays at revision 7. A DirectML read records no
adapter identity and no node counts; the adapter is in the startup record and the
node placement in the `DiagnosticJson` placement report.

`executed_steps` is the run owner's count of dispatched logical steps. A dispatched
step counts even if its guard, input or postcondition fails; retries of that step
retain its index. It is distinct from physical input count and successful
postcondition count. Phase transitions retain the global run count. Entry recovery
contributes its own run count exactly once before the target run's count.

Kernel snapshots this count at run start and logical-step dispatch through the
existing Runtime boundary. Host uses that same snapshot for error/cancellation
task terminals and diagnostic terminals, including errors while recording the
result. A known pre-dispatch state is zero. If progress cannot be obtained, such
as an interrupted run recovered after restart, `task.terminal_committed` retains
`executed_steps: null`; a successful terminal requires a known count. No progress
is inferred by counting ledger completion events, and original errors and
committed effects remain unchanged.

A direct contained run (no `policy.dispatch_intent` on its run or request) whose first
semantic task fact belongs to the previous owner epoch and which never terminated
is settled when the next owner starts (Workflow #338 R3): after the scheduler chain's
reconciliation, the start scans the events between the last two `runtime.started` /
`runtime.takeover` events and writes, as Runtime/Runtime on the run's original links
(request, correlation, causation, instance, lease, task, run), the same two events a
resubmission of the original request writes: `task.terminal_intent` (cancelled) and
`task.cancelled` whose terminal fact carries `task_result: cancelled`, the outcome
`contained_task_recovered_after_restart` (ledger revision 3; it was `failure_code`) and
`executed_steps: null`; an actually granted lease without `lease.released` / `lease.expired` gets the
same `lease.released` (`not_performed`). A resubmission of the original request afterwards
meets that terminal and answers `ContainedTaskCancelled(RecoveredAfterRestart)` unchanged.
Only the previous epoch is scanned: a run left open two epochs back stays open (a run
status reports it as interrupted), as does a run on an instance this start did not
register. A run settled once lies outside every later start's scan. A failed settlement
fails the start.

The first fact is the earliest `TaskPayload::Semantic` under the original request
with complete, consistent request/correlation/instance/task/run links. Home recovery
and prerequisite facts count before the main package is admitted; they retain the
business run's identity and original producer timing. Ordinary request audits and
preparation rejections without a run do not create one. Host and runtime-client use
the same in-memory identity extraction; nothing is migrated or backfilled.

Replaying an active run remains denied as already running. An existing main-package
fact still binds its original hash. A maintenance-only run with a committed terminal
returns that original outcome; if it has no terminal and is no longer active, replay
reports `contained_task_previous_attempt_incomplete`. The main package, label and
deadline stay unknown when no main admission was recorded. Recovery-package count,
uniqueness and binding checks still apply. The cancellation receipt omits
`lease_terminal` when no release or expiry is known; recovery never fabricates a
grant or a release. This nullable receipt field is not a ledger-schema change.

Task-error terminals retain the optional typed `timing` observation from the
Kernel's original decision. `scope` identifies the task budget, page-recognition
wait or postcondition wait; `stage` identifies the decision point. `elapsed_ms`
and `limit_ms` use the owner's monotonic clock and milliseconds. A present
`required_delay_ms` means the remaining task budget could not admit that wait;
otherwise the measured limit had elapsed. An error page or another cause has no
timing observation. The original error code/detail and retry/recovery decision
remain authoritative. Older or unavailable timing remains absent, without a
zero substitute. These observations do not identify a device or provider cause.

An unfinished step's terminal retains its existing step action ID, linking the
original StepStarted operation, phase and global index to its actual elapsed
record. Pre-dispatch failures have no step action. Completed steps and stability
terminals retain their existing step events and verified comparison references.
Stability comparison artifacts include the declared `max_steps` alongside the
threshold, counter transition, reason and exact frame pair. Read-side projection
leaves `max_steps` null when an existing artifact has no such fact.

Model blocks and labels are written in provider order. Business sorting and
selection retain their original behavior. Template raw/normalized score,
threshold and hit rectangle and color mean/expected/distance/max-distance come
from the existing evaluator. No overall page score or NN bounding box is invented.

Step intervals begin at the actual StepStarted callback and end at StepFinished,
covering guard, input and post-input waiting. An unfinished attempt ends only at
the next actual attempt or task termination, with `completed=false`; this does
not emit StepFinished. RuntimeClock `checked_sub` supplies elapsed time. Wall
clock values do not supply or correct the interval.

## Schema v2 and v1 compatibility

v2 keeps the v1 framing, header fields, record envelope, record bounds and the twelve v1
kinds with their data unchanged. It adds exactly two rows, for the `color_digest` and
`composite` targets of a schema `0.7` recognition pack ([color-digest.md](color-digest.md),
[selection-graph.md](selection-graph.md#checks)):

- A `color_digest` record is a child of the target row of a `color_digest` target:
  `parent_index` is that target row. Its data is the evaluator's own result: `algorithm`,
  `columns`, `rows`, `active_cells`, `mean_milli`, `max_cell`, `worst_cell`,
  `max_mean_milli`, `max_cell_threshold` (null when the target declares no `max_cell`) and
  `observed_cells`, the lowercase hex digest of the evaluated frame's region. The target row
  itself has kind `color_digest` and null template and color data.
- A target row of kind `composite` has null template and color data. Every member follows
  it, in declaration order, as the member's own target row whose `parent_index` is the
  composite row and whose source is `composite_member`:
  `{"composite_target_id": <composite ID>, "member_index": <0-based declaration index>}`.
  A member's OCR, OCR block, NN, NN label and `color_digest` rows are children of that
  member row, exactly as for a target evaluated directly.

Every member was evaluated, so there is no unexecuted member row and no new `unexecuted`
variant. A member's evaluation error is the composite's error and is recorded where the
original error is recorded (the page's failed target or the guard's `error` row); the
members completed before it are not recorded. Composite and color digest results enter
the ledger only as their existing `task.recognition_completed` targets; the ledger and its
persisted shapes do not change.

Readers recognize both schemas as a task stream in each place that identifies one: the
stream check that exempts it from the legacy document limits of `export --stability` and
of `export`'s effective configuration, the record pages of `export --task-evidence`, and
the diagnostic coverage of a run. A v1 stream is decoded exactly as before and keeps its
closed v1 row set: a `color_digest` row or a `composite_member` source in a v1 stream is
`task_diagnostic_record_invalid`. Existing v1 artifacts read and re-serialize unchanged.

A reader that knows only v1 reports a v2 stream as `unknown_schema` in task records, and
its stability and export reads treat it as a legacy document, which can fail at the size
limit or at the pending redaction. Such a reader is not supported against a state root
written by a v2 Runtime (no downgrade).

## Read-only export and privacy

`actingledger export --task-evidence` retains the existing ledger event window.
`--record-limit N` bounds the total expanded records in that page (default 16,
range 1–64). Each diagnostic page provides its own `next_cursor`; pass its JSON
unchanged as `--record-cursor JSON` together with the same ledger window. A cursor
binds the exact artifact ID and SHA-256 plus the last emitted record index.
It selects that artifact only. The other artifact pages retain their own cursors,
including index zero when the current record budget did not reach them.

The reader scans records with a bounded line buffer and retains only the selected
page. It validates framing, identities, record order, length and full artifact
hash before returning `state=verified`. Each page rereads the immutable artifact
to verify its complete contents; it never claims a verified prefix from an
unchecked suffix. Event paging and record paging remain separate continuations.
`window_complete` retains the event/input-chain window meaning. Diagnostic
coverage is reported separately by each artifact's state, total and cursor and
by `diagnostic_gaps`; it must not be inferred from that window flag.

Raw task diagnostics use the existing `Pending` redaction policy. Ordinary
export returns `privacy_withheld`, without header, records or a claimed count.
`--include-private` explicitly enables local controlled reads; it does not mark
the artifact public or change personal/source projection rules. Original OCR,
stability, online-observation, Lab operation and effective-configuration schemas
can be expanded from their existing verified references as one legacy record,
up to the same bounded 1 MiB document envelope. Larger legacy documents remain
native references with an explicit read-limit failure. Unknown schemas remain
references with `unknown_schema`, never a guessed interpretation.

Unsealed, malformed, wrong-identity or damaged artifacts are explicit
failures/gaps. On an SQLite root an artifact whose file does not exist (Workflow #375
R5b: deleted by hand) is listed once in the report's `material_missing` and is neither
a failure nor a gap; it is not expanded. A run without an accessible task diagnostic reports
`not_recorded_or_unpublished_or_withheld_or_outside_window` and an unknown record
count. Missing facts cannot establish how many evaluations preceded a fatal
termination. Reading uses GlobalLedger's public read-only surface and does not
take writer locks, repair files or publish staging material.

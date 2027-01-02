# Performance timing signals (part 1)

Two typed durations join the existing event payloads and the performance
context. Both are measured in **microseconds** (`_us`), are optional, and are
absent from the legacy wire: an old event without the field decodes as `None`.
`None` means unmeasured; a measured value is never replaced by `0`.

## Payload fields

- `input.committed` (`InputPayload::Committed`, the shared `OutcomePayload`)
  gains `touch_response_us`. The kernel measures the original `execute_action`
  call after prepare, committed-frame checks and backend open, and before
  collecting selection/recovery metadata. `ExecutionInputOutcome` carries the
  optional successful span to the shared Host input consumer. It includes the
  synchronous backend action's validation, hold/segmented delays, write/flush
  and worker or child-process wait. MaaTouch/Minitouch have no action-completion
  acknowledgement; this is a program-side call span, not physical device
  response. ADB tap retains its original child termination and output-drain
  boundary. `InputPayloadDraft::committed_with_touch_response`
  carries it; `InputPayloadDraft::committed` leaves it unset.
- `capture.completed` (`CapturePayload::Completed`, the shared
  `ObservationResultPayload`) gains `capture_acquire_us`. It is the span of one
  backend frame acquisition. `CaptureBackend::capture_timed` measures the
  original real `capture` call, including its existing dimension reads, decode
  or worker round-trip. Selected/primed/Nemu view wrappers forward the original
  scalar stored in `Frame`; taking a prime does not measure the take. Automatic
  probes measure each existing candidate's acquisition separately, while their
  selection `elapsed_ms` retains its complete construction/probe/budget scope
  and ranking. The successful chosen frame supplies the event measurement.
  Normal, explicit, cached-selection and Nemu capture use their current call.
  `Frame::try_clone` carries the scalar without sampling or changing the copy's
  independent memory admission. Readonly/sequence/Lab, monitor and contained
  consumers use `Frame::capture_acquire_us`; contained tasks retain their outer
  `TaskTimingBoundary` measurement and its attribution/budget meaning separately.
  `CapturePayloadDraft::completed_with_capture_acquire` carries it;
  `recognition.completed` shares the payload type but never carries the field.

Both clocks use checked monotonic differences and checked microsecond conversion.
Unavailable measurements remain `None`; they do not fall back to a Host/channel
span or retained-frame take. Failed actions/captures keep the existing failure
path and do not publish these success fields. Timing holds no device authority
and changes no native call, cancellation, deadline, cleanup or event count.

Family scope is enforced by `EventPayload::validate`:

- `touch_response_us` present on any payload other than `input.committed`
  fails with `invalid_touch_response_scope`.
- `capture_acquire_us` present on any payload other than `capture.completed`
  fails with `invalid_capture_acquire_scope`.

The outcome value `touch_response_us` (since 0.12.181) is no payload field and
this scope does not apply to it: a contained run that ends on a step it did not
confirm names there the span of the last input that step committed, copied from
that input's `input.committed` ([performance-control.md](performance-control.md),
"Slow judgment").

The public projection does not expose either field (read-face changes are a
separate slice). Existing `capture_latency_ms` semantics, derived from the
`capture.requested` → `capture.completed` timestamps, are unchanged; the new
fields are separate measurements.

## The parts of an acquisition

Since 0.12.205 two backends also measure parts of an acquisition while they take a frame
(`Frame::capture_timing`, `CaptureTiming`). The numbers are read from what the capture does anyway:
no frame is taken and no process started for them. A number is absent where the backend has no such
part or could not measure it, and a measured 0 is 0. No score reads them.

They are summed up, and no record of one frame names them: `capture.completed` is byte for byte what
it was, so the ledger's interface stays at revision 21. The summary is the info outcome
`capture_timing_summarized` in a `runtime.lifecycle_observed` record of the phase
`device_state_observed`, which takes any outcome:

- `instance_id` is the application's alias, and `capture_purpose` what the captures were taken for.
- `capture_measures` has one item for each of the numbers below that at least one frame gave
  (`capture_measure`, which ends in the unit): `count`, how many frames gave it, and its least
  (`measure_min`), its median (`measure_median`), its 95th percentile (`measure_p95`) and its greatest
  value (`measure_max`). Both quantiles go by the nearest rank, so each is a value a frame gave; of
  two values the median is the lower one. Past 1,024 values they are of an even sample of them
  (every second one, then every fourth, and so on); the other three are of all.
- A run has one record (`run`), at its end and under its links, before its terminal, whether it
  succeeded or not. A run that ends with a severe failure has none: one that stops the Runtime, or a
  fault of its device or backend that fences its instance.
- The captures of no run are summed by application and purpose: the monitor's probes (`monitor`), the
  frames a control window acts on (`live_control`) and every other observation (`observation`). Each
  has one record a minute at most, written by the first performance tick a minute or more after the
  last ones and linked to the instance; `elapsed_ms` is the time it covers. What was not written yet
  when the Runtime stops is lost.
- Captures of which none measured anything have no record.

Consoles need not be upgraded first, whether they read public projections or records in full: no
record gets a member or a closed word, and codes and value keys are open to a reader. That holds for
these records alone. A later version that puts one of the numbers on a record raises the ledger's
revision, and a console that reads records in full then has to be upgraded first.

The numbers:

- `frame_age_us` (`acipb`): how old the picture was when the backend gave the frame, decoding
  included; what comes after, the frame's storing and its recognition, is in the run's `task_timing`.
  It is counted from the earliest time the frame can have been taken at (the bound that keeps a frame
  of before an input from passing for one of after it), which is early by about the time the module
  takes to start, some half a second: the real age is at most this. Within one stream it is too great
  by the same amount but for the clocks' drift, never by more than that stream's
  `stream_first_frame_us`; in another stream the amount is another. So:
  - it does not say whether a frame was taken after an input. The backend has judged that by the same
    bound before it gives the frame, so asking this number again always answers yes;
  - it is not to be held against a fixed limit. A value below the limit is sure, one above it says
    nothing: a picture 350 ms old can read 950 ms;
  - where a later version counts from another time, its values and these are not to be compared.
- `stream_first_frame_us` (`acipb`): from the start of the stream's adb to its first whole frame, on
  the first frame given of each stream alone, so its `count` is the number of streams that gave a
  frame (one that ended before it gave any is not in it). An open
  takes a frame of its own; where that frame is given up for a newer one, the number is on the newer
  one. A stream opened with no capture asked (an instance's resume, a start's preparation) is not
  counted.
- `decode_us` (`acipb`, `acib_screen_capture`): making the frame's pixels of the picture as it came,
  the conversion of its colors included.
- `acib_request_ms`, `acib_command_ms` (`acib_screen_capture`): what the `acib` child that gave the
  picture answers of its own time (`elapsed_ms`), in whole milliseconds: the device's picture request
  alone, and the whole command up to its answer. What `capture_acquire_us` has beyond the command is
  the child's start, its picture's way through the pipe, its end, the decoding and the asks before.
- `child_cpu_us` (`acib_screen_capture`): the CPU time, kernel and user, of every child this
  acquisition started, a refused ask's included, as the system says it once the child ended. The
  sampling behind `perf.summary` does not see a child that lives less than it. The system counts in
  its clock's ticks (some 16 ms), so one frame's is rough and can be 0. Not in it: the Runtime's own
  CPU time, which the system's counter of its process has; the children of an input or of an `adb`
  capture; and a process the system starts beside a child, as it usually starts a console host for
  one of a console program without a window, so the capture's whole cost is somewhat more.

## Performance context

`PerformanceContext` gains `max_touch_response_us` and `max_capture_acquire_us`:
the window maximum of the respective payload field over the pipeline samples in
the context window. Both default to `None` when absent (legacy `perf_context`
and `perf.summary` records decode without migration) and are omitted from the
wire when unset. `validate` is unchanged.

The pipeline monitor now observes `input.committed` events as well as the
capture, recognition and task-effect events it already tracked; it reads the
two typed fields from the persisted payload and folds them into the same
per-instance sample queue. The host responsiveness score gains two entries,
`touch_response_us` against a 100 ms target and `capture_acquire_us` against a
250 ms target (the capture acquisition alone sits under the existing 500 ms
event-to-event capture latency target). #503 PERF-GATE (since 0.12.133): only a
tap's touch response scores, and neither span on a handset; the others are kept
and score nothing ([performance-control.md](performance-control.md),
"Responsiveness input").

## Pipeline observation

Every event the host persists through `append_event` / `append_event_raw` is
handed to the pipeline monitor by the append hook itself (after the fact write
gate is released), so the read-only observation, capture sequence, online
observation, lab operation frame and monitor probe paths all feed the monitor
without a call of their own; only paths that append under the fact write gate
or straight to the ledger (contained task, input receipt, lifecycle,
governance, planning, release control, policy catalog) observe explicitly once
the gate is dropped. The pipeline maxima therefore appear in the host-level
`perf.summary`. It has one producer, recorded on the summary interval (60 s) or
on a material capacity change (see `capacity-admission.md`; at most every 10 s
unless a volume's capacity state changed or the disk gate closed or opened),
never on every sample; each
recorded summary carries both the monitor context of that moment
and the capacity admission fact. Its context is `PerformanceContext::unavailable`
only when counters are disabled or the window holds no data.

An application step (#503 NOISE-A, since 0.12.102; [v012-register.md](v012-register.md)
§1.552): by [application-lifecycle.md](application-lifecycle.md) the step writes
`task.effect_completed` and no `task.effect_intent`, so the monitor takes a
`task.effect_completed` whose action has no pending intent for that effect without
an input. It records no pipeline sample (no `action_effect_latency_ms`) and no
failure, and the event counts as accepted, as any other. A completion of a pending
intent is measured as before; one of an intent another instance recorded is still
`performance_pipeline_identity_conflict`; and an unpaired capture or recognition
completion is still `performance_pipeline_start_missing`, recorded as a
`perf.monitor_degraded`. Until 0.12.102 every application step wrote a
`perf.monitor_degraded` (`performance_pipeline_start_missing`) and then a
`perf.monitor_recovered`.

What follows a record (#503 CYC-2, 0.12.85; [v012-register.md](v012-register.md)
§1.528, ruling 3; [scheduling/README.md](scheduling/README.md), "What of the
performance thread wakes the driver"): a `perf.summary` wakes the policy driver
only when its capacity sample changes what the disk gate decides on against the
last summary recorded (a volume came or went, or a volume's capacity state
changed); a `perf.stutter_detected` wakes it never. Every other performance
record wakes it at once, as before.

## Summary instance semantics

The periodic (60 s) `perf.summary` context previously queried the pipeline
samples for a literal `"runtime"` instance id, so its pipeline maxima never
matched the per-instance-alias samples and stayed empty. The summary is a
host-level event with no instance link, so it now folds the pipeline samples of
**every instance alias** seen in the window: each `max_*` field is the maximum
over all instances, not a per-instance breakdown. Per-instance contexts (policy
failure `perf_context`, the runtime API context) keep filtering by the
requested instance alias.

## Pressure event time

`perf.pressure_started` is observed at the sample that completed the start
streak: `observed_at_unix_ms == pressure.last_observed_at_unix_ms`, while
`started_at_unix_ms` is the streak's first sample. `perf.pressure_ended` is
observed at the sample that completed the end streak, so
`observed_at_unix_ms >= pressure.last_observed_at_unix_ms`: the record keeps the
last sample that still held the end threshold. The contract (draft sanitization
and payload validation) requires a non-zero `observed_at_unix_ms` and
`started_at_unix_ms <= last_observed_at_unix_ms <= observed_at_unix_ms`;
anything else fails with `invalid_performance_pressure_time`.

## Observation events the contract rejects

A performance observation event (`perf.pressure_started`, `perf.pressure_ended`,
`perf.stutter_detected`, `perf.summary`, `perf.monitor_degraded`,
`perf.monitor_recovered`, `perf.balance_changed`) whose draft fails contract
sanitization no longer ends the runtime. The host drops that one event and
records the failure through the existing monitor machinery
(`record_monitor_failure`): a `perf.monitor_degraded` event is written whose
`outcome` is `performance_event_rejected` (error) with the rejected event type as
its value `event_type` (for example `perf.summary`) and the contract's own
sanitization outcome (for example `invalid_performance_process`) as its `caused_by`
link, `consecutive_failures` counts up,
and after `max_consecutive_failures` the degraded event is `terminal`. A
degraded event is written for the first failure and once more on the
transition into terminal; later failures only count (saturating) and write
nothing. Recovery follows the existing degraded rules. The capacity summary
path keeps clearing the committed capacity fact on the failed append. Every
other ledger write (task, lease, command, fact, lifecycle) still fails fatally,
and every fatal
sanitization message now carries the concrete contract code instead of
`event_sanitization_failed`. A degraded event that fails sanitization itself is
fatal as before. Windows process records are normalised at the sampler boundary
(peak working set at least the working set, no peak without a non-zero creation
time, control characters replaced by `process-<pid>`, names cut to the contract
limit), so a raw counter value does not reach the contract as a rejection.

## Touch backend diagnostics

`TouchBackendDiagnostics` now records a successful action on the primary
(selected) backend as an attempt with its elapsed milliseconds, matching what
the fallback path already recorded. No other behaviour of the selection or
fallback logic changes.

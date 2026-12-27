# Backend open observations

`ExecutionBackendProvider::open_input`, `open_capture` and the optional
`open_nemu_session` return `OpenedBackend<T>`. The backend and its report are
produced by the same original call. The execution session consumes the report
when it takes ownership of the backend. A reused session returns no new open
observation. `open_nemu_session = None` selects the independent input/capture
path without reporting a paired open.

The registry observes the selected backend's existing connection metadata:

- Touch factories supply their actual connect attempts and elapsed milliseconds,
  the selected backend, screen-size response, handshake limits and the ADB
  input geometry retained by that connection.
  The report identifies the selected touch backend's configured pressure and
  the exact MuMu installation source when that resolution was observed.
- Capture factories supply selection attempts and the dimensions already
  obtained by construction or an existing probe. A fresh automatic probe can
  report that capture check as passed. A cached selection reports Unknown and
  carries no current-attempt duration. An explicit selection primes one frame
  at open and reports that capture check ("Primed first frame" below).
- A Nemu paired open reports one owner, its actual connection/resolution
  initialization and both backend roles. The resolution probe is distinct from
  acquisition of a complete frame; a paired open by a Capture command also
  primes one frame inside the owner.
- Production fixture providers report SimulationNotApplicable. A provider
  without observation data reports Unknown.

`status` describes the return of the open, `connection` the observed connection,
and `capture_check` the actual capture/layout check. A constructed backend can therefore
have Passed open status and Unknown connection/capture status. These observations
are not dispatch eligibility or evidence of an input effect; only the
self-check facts derived from them decide a physical policy instance's
availability (`instance-fact-store.md`, "Backend self-check availability",
Workflow #317 sc3). Existing connect,
capture, input, cleanup, cancellation and deadline operations retain their order
and count. The getters read data already in memory.

## Primed first frame

Workflow #317 slice sc2: an explicitly selected capture backend (`adb`,
`droidcast_raw`, `nemu_ipc`) acquires one frame at open through the same prime
as a fresh automatic probe. The frame's layout is checked and it is admitted to
the opening Capture command's `FrameMemoryBudget`, so the held frame counts
against that live set (an open without a budget fails
`frame_memory_owner_missing_or_mismatched`, as an automatic open does).
`open_report()` records `capture_check` and `connection` Passed and the
frame's dimensions. The first `capture()` returns that frame with its own
acquisition span (`capture_acquire_us`): open plus first capture acquire
exactly one frame, and the frame enters the performance samples once, when it
is returned. A paired Nemu open by a Capture command does the same inside its
owner (the capture view is primed through the owner's worker); a paired open by
an Input command has no budget and acquires nothing. A failed prime closes the
backend (for a pair, the owner) and fails the open with the check in its one
open failure report and no selected backend, exactly as an automatic probe
failure; construction failures before any acquisition keep their paths.

## Request and session identity

The kernel assigns a checked, monotonically increasing generation to each
logical execution session. It is interpreted with the Host event's owner epoch
and instance. It is an observation identity, not a lease, SDK handle or write
witness. A generation is never reused inside a kernel owner.

The report travels in `ExecutionInputOutcome`, in the capture result's `Frame`,
or in `ExecutionFailureContext` if open or a subsequent stage fails. The report
does not contain a `FencedWrite` or extend its lifetime. Nemu remains paired;
its input/capture views and original worker/close owner remain shared.

Host drains capture-result reports before passing the frame into material
processing. A report is not a new resident frame, a retained prime or a second
artifact. Original pixels, PNG bytes, geometry and their budget/publication
rules continue through the existing capture path.

## Ledger consumer and codec

The original `runtime.lifecycle_observed` event has phase
`backend_open_observed` and an optional `backend_open` typed payload. The event
reuses the triggering request/correlation/frame/run/instance links and the Host
owner epoch. Source/module follow the triggering capture or input operation,
including its fixture/Lab provenance; a paired open retains that caller's origin.
Its severity is info whatever the open did, a failed open's too: the record
carries no outcome, so it has its event type's category. Whether the open failed
is read from the report (`status`, `connection`, the checks) and what it noted
from its `warnings`. The primary operation outcome,
its diagnostics, cleanup and vendor stdio keep their original paths.

Readonly observations, capture sequences and Lab capture share the observation
consumer. Contained tasks and monitor captures consume the same report before
material processing. The explicit opens of an instance resume
(`ExecutionKernel::open_instance_backends`, `scheduling-pause.md`) go through the same
provider opens and are recorded the same way, under the resume request's links.
Formal input, including contained-task and Lab input,
uses the shared Host input consumer. Failed results are recorded under those
same request links before the existing cleanup path; lifecycle error propagation
retains the report as well. A shared occurrence receipt prevents a cleanup or
terminal propagation from reporting the original open twice.

Host appends under the existing fact write gate and synchronizes the existing
projection. A failed append remains a fatal observation-write failure. On a
failed backend result, the complete original failure remains attached if its
observation cannot be recorded. Successful input retains its actual performed
effect even if recording subsequently fails.

The serde codec denies unknown fields and uses closed stage/status/source
enums. Event sanitization requires a nonzero session generation and the matching
phase/payload pair. Reports contain at most eight attempts and eight warnings,
with explicit dropped counts; native detail uses the existing 1,024-byte UTF-8 boundary and
truncation marker. A native detail is cleaned as it is made: a control character other than
`\n` `\r` `\t` becomes U+FFFD, and from the first word that marks a secret (`authorization:`,
`bearer `, `password=`, `password:`, `secret=`, `secret:`, `token=`, `token:`, any ASCII case) on
the text is dropped for `[redacted]` and marked truncated; a text that already passes the check is
kept byte for byte. Native details stay Sensitive. The public projection retains
typed metadata and removes native attempt text and the raw screen-size response.
Historical lifecycle events decode with the new optional field absent. The
legacy `runtime-events.schema.json` describes a separate legacy event protocol;
the Event V2 Rust contract and its strict serde codec own this payload.

Connection/probe attempt durations retain their actual original measurement
scope. No new timing sample is taken. They do not populate `touch_response_us`
or `capture_acquire_us`; the original Input/Capture events remain the only source
of those performance samples. The host maps each event to the instance's
`backend.selfcheck.*` runtime facts (`runtime-fact-store.md`, "Producers"); the
event itself publishes no availability record and changes no policy admission.

## Device self-check event

Workflow #317 sc3 (a status hint): right after it records an open's four
`backend.selfcheck.<entry>.*` facts, under the same gate hold, the host appends
one `device.self_check` event for that open when the instance is device
self-checked (physical provenance with a device endpoint,
`instance-fact-store.md`, "Backend self-check availability"). Every open of
such an instance emits it through this one site: the connection preparation
phase (startup, emulator `start` / `restart`, instance resume,
`SelfCheckInstance`), the lazy business opens and a failed open's report alike.
A fixture simulation, or a provider without a device endpoint, has no device
connection to hint at and emits none (its facts are recorded as before).

```text
event_type runtime.lifecycle_observed, action device.self_check,
origin (runtime, runtime, runtime), the open's links,
severity info, or warning when status is failed
payload runtime / device_self_check = {
  instance_alias, entry: input | capture | nemu,
  status: passed | failed | unknown,          # the backend.selfcheck.<entry>.status fact
  selected?: <backend name>,
  capture?: { width, height },                 # capture and nemu: the primed first frame
  touch?: { max_x, max_y },                    # input and nemu: input geometry, else handshake limits
  failure_code?: input_backend_open_failed | capture_backend_open_failed
               | paired_backend_open_failed | input_check_failed | capture_check_failed,
  generation                                   # the open's session generation
}
```

`failure_code` is present exactly when `status` is `failed`: the entry's open
code when the report's `status` or `connection` failed, else the entry's own
check (`capture_check_failed` for a capture or pair capture check,
`input_check_failed` otherwise). No frame artifact is attached. The payload is
a new `RuntimePayload::DeviceSelfCheck` variant with the new closed
`EventAction::DeviceSelfCheck`; its sensitivity is `internal`, and the public
projection carries only the event type and action. The wire change is
additive: a `deny_unknown_fields` reader must move to this contract before it
reads such an event.

## Backend switch event (#402 HS-2)

#402 HS-2 ([v012-register.md](v012-register.md) §1.270; design HS-M §3.5; since 0.12.39). A
`ConfigureSettings` that switched an instance's touch and capture backends
([runtime-config.md](runtime-config.md), "Switching an instance's backends") records one
`runtime.lifecycle_observed` with the action `device.backend_switched`, after
`host.config_overrides` and the instance's `config.parameters.instance.<instance id>` and before the command's
`command.validated`, only when the switch committed:

```text
device.backend_switched {
  instance_alias,
  touch:   { from, to },                       # the device layer's names, before and after
  capture: { from, to },
  nemu_app_index?,                             # when touch `to` is nemu_ipc and the instance has one
  nemu_app_index_source?: file | resolved,     # with nemu_app_index: the file's, or (HS-3) resolved by the candidate's paired open
  session_generation                           # the session the switch's preparation opened
}
```

The opens the switch made (the candidate's, and after a failed candidate the previous backends'
again) are recorded as every open is (`backend.open_observed`, the `backend.selfcheck.*` facts,
`device.self_check`); a refused switch records no `device.backend_switched`. The payload is a new
`RuntimePayload::DeviceBackendSwitched` variant with the new closed
`EventAction::DeviceBackendSwitched`; its sensitivity is `internal`, and the public projection
carries only the event type and action. The action, the payload and its vocabulary
`nemu_app_index_source` are `ledger` revision 6 (#402 HS-2b, [v012-register.md](v012-register.md)
§1.274; [component-interfaces.md](component-interfaces.md)): a reader of [3, 5] refuses such a
record, so the Runtime declares [3, 6] and going back to a Runtime of [3, 5] is refused. (HS-2 had
called it additive as `device.self_check` was; `device.self_check` predates the interface table
and is part of revision 1.) A record names a valid alias, backend names that are tokens, at least
one backend that changed, and an index exactly with its source.

## Input parameters from the original connection

`input_check` in BackendOpenReport and its public Summary is the original
connection's parameter-check state. Missing historical fields decode as Unknown;
Unknown is omitted when encoding. Simulation input/pair reports use
SimulationNotApplicable. Capture-only reports always leave this check Unknown.
These observations do not grant input authority, availability or bootstrap.

The producer records Passed only at the following existing success points:

- MaaTouch: parsed positive contacts/x/y and the original pressure-range check,
  before saving the successful handshake. A nonpositive maximum pressure still
  takes the original default-pressure failure path. Invalid maxima are never
  placed in a successful handshake observation.
- Minitouch: the original four positive maxima and configured pressure check.
  A later screen/coordinate-mapping failure retains this completed parameter
  check while the connection still fails.
- ADB shell input: the original device-state, positive natural bounds and
  rotation chain. Read/transport failure before a value is checked stays Unknown;
  an observed invalid state, parsed bounds or rotation rejection records Failed.
  Original fenced recovery and cleanup remain unchanged. The shared ADB
  prerequisite of MaaTouch/Minitouch does not stand in for their handshake check.
- Nemu paired input/capture: the original version gate, positive handle,
  get-display/down/up symbols, nonnegative display and positive resolution.
  Construction and capture-only dimensions do not imply an input check. Actual
  parameter or required-symbol rejection retains Failed through original error
  and cleanup propagation; missing installation/transport observations remain
  Unknown. The capture-triggered pair reports its checked input role as well.

- ACIPB (Workflow #515 ACIPB-WIRE, `ledger` 16; see "ACIPB" below): the open's
  handshake, its session's hello of protocol version 2, `ping` and
  `capabilities`.

The checked pressure comes from the producer's actual start result. Registry
does not fill it from an assumed default. PID remains original handshake metadata;
this check neither queries process liveness nor adds a touch protocol-version
compatibility decision. No new handshake, command, tap/reset or timing is taken.

Each original bounded Connect attempt may also carry `input_parameters`: the
typed check and its valid handshake/pressure/geometry data. This is needed when
a successful check is followed by connection, selection or cleanup failure, or
an earlier candidate's check must survive a bounded fallback. Attempt order,
selection status, elapsed scope and native operation counts are unchanged.
The selected connection supplies the successful report's top-level check;
without a selection, the last actual attempt supplies that observation and its
metadata. Earlier attempts retain their own checks. A Passed parameter check
does not change a Failed candidate or Failed open.

These scalars travel in the original ConnectedTouchBackend/DeviceError and open
report. They retain no Frame, charge, SDK handle, FencedWrite or persistent owner.
Kernel generation assignment and all Host success/failure consumers use the
original request/correlation/frame/run/instance and occurrence receipt. Host
records actual Failed checks in the report, at info severity; original Ledger write failure
remains fatal. The existing raw diagnostics stay Sensitive, while public attempt
summaries retain only these typed parameters. Strict serde and sanitization
enforce source/role, positive successful handshake/geometry/dimensions, legal
pressure and rotation, and the matching backend. Unknown and Simulation are not
failures. Original PR462 timings, capture checks, budget/charge, failure classes,
I1 step/finish/close and single performance samples are unchanged.

### Connections inside an existing input action

The original bounded `run_touch_action` fallback can open another backend after
the session's initial provider open. Each such actual `factory.connect` creates
one new observation from its returned ConnectedTouchBackend or DeviceError,
including the check and valid parameters. It contains only this connection's
attempt, not the accumulated diagnostics or an old open occurrence. A successful
connection remains a successful connection observation if the later action or
cleanup fails; that operation's original error and disposition remain intact.
Failed connect remains Failed, including when its parameter check had completed.
The existing combined fallback/action elapsed value stays in its original
diagnostics; the new connection-only duration is unknown, with no extra timer.

Success observations are moved out through `InputBackend::take_backend_open_observations`;
every action error, including fallback exhaustion and cleanup failure, carries
them in the original DeviceError. Storage is bounded by the original remaining
factory chain and holds only typed reports/occurrence receipts. The actingd
diagnostic wrapper forwards the success transfer and preserves error evidence.
Kernel drains after the original action timer ends on both success and failure,
orders the initial provider observation before action connections and applies
the same current session generation. Host's original shared input consumer writes
them once under the triggering request and occurrence, before its existing
success/failure receipt. Later session reuse drains no prior connection. No
extra connection, action, fallback, cleanup, write witness or performance sample
is introduced.

## First actual capture in the opening request

Before the kernel returns the original Capture result, it completes any native
Capture/NemuPair open report created in that same command from the actual frame
and `Frame::validate_layout`. A valid frame records Passed and its dimensions;
an acquisition or layout failure records Failed. This changes only the
`capture_check` and valid frame dimensions. Construct/Connect/CachedSelection
attempts, open status, connection status and their elapsed values keep their
original meanings. In particular, a cached selection remains Unknown with no
current selection duration even when its new actual frame passes. Simulation
remains SimulationNotApplicable; an unobserved provider remains Unknown.
After a primed open the first capture is the primed frame, so this completion
restates the check and dimensions the open already recorded.

The check runs before frame memory admission so a later budget refusal retains
the capture/layout result that actually occurred. Layout failure still reaches
the original consumer's request/material failure handling; it is not reclassified
by this observation. Host records a Failed capture check in the report of
the original lifecycle event, at info severity, with the original operation failure and cleanup
facts unchanged. No extra acquisition or separate performance sample is emitted.

Automatic and explicit prime admission failures retain the actual check and valid dimensions
in the original DeviceError evidence before cleanup. Selection transfers those
scalars into its one open failure report even when open returns before the kernel
capture loop. The current candidate attempt remains Failed and the open has no
selected backend; a passed frame check cannot turn a rejected candidate into a
successful selection. Earlier attempts retain their order and details. Owner or
build failure before acquisition carries no capture-check evidence. Invalid
layout/acquisition on these early error returns records Failed without invented valid dimensions. This is
ephemeral metadata only; it retains no Frame, charge, permission or cached result.

Every reachable successful first capture currently has this same-command open
report: independent input opens no capture backend; its first Capture opens it.
A fresh paired Nemu open in Input cannot have a committed frame and fails through
the existing retained-close path. Capture and Input are the only prepare callers;
geometry observation opens nothing. Thus a prior Input cannot establish a usable
paired session whose first capture needs a new event carrier. A reused session
returns no new open report or first-check claim; its old occurrence is not copied
or mutated. Independent backends reopened after application invalidation supply
their new actual open report, while an existing paired owner retains its history.

A capture backend that opens anew inside a capture (Workflow #515 S2a: a stream
it started again) reports that open on the frame it returns. The kernel keeps such
a report after the opens its provider made for the same capture, and on the failure
when the frame is refused by its memory admission; it leaves the report's
`capture_check` as the backend made it. Since 0.12.195 the capture `acipb` makes
them ("ACIPB", below); no other backend does.

The kernel stamps the original session generation and all formal Host consumers
drain the report under the current request/correlation/frame/run/instance links.
The existing strict codec, sanitizer, Sensitive native details and public summary
already carry the closed capture-check enum and dimensions; no wire field or
event type is added. This is a capture/layout observation, not a complete
connection self-check or dispatch availability by itself.

## ACIPB (Workflow #515 ACIPB-WIRE, `ledger` 16)

An Android handset's touch and capture `acipb`
([device-binding.md](device-binding.md), "The ACIPB backends").

- **The touch's open** is its handshake. Passed, its Input report is native,
  `requested` and `selected` `acipb`, its status, `connection` and
  `input_check` passed, and `input_geometry` the screen the session's
  `capabilities` answered: its natural (unturned) width and height
  (`natural_max_x`, `natural_max_y`, the width and height swapped for a
  rotation of 1 or 3) and its rotation in degrees. No `handshake`, pressure or
  frame size. `warnings` holds what the self-check noted, one closed word
  each (`self_check policy_not_active`, `self_check root_not_off`,
  `self_check display_not_calibrated`, `self_check not_ok <command>`,
  `self_check not_clean <command>`, `self_check schema_other <command>`,
  `self_check unanswered <command>`), at most 8 (`dropped_warnings` counts the
  rest); the protocol is none of them (fix round 1: an open that passed spoke
  version 2), so an open whose self-check noted nothing is an info record.
  Failed, its status is failed, `connection` failed when the handshake
  was not done (left unknown when the self-check held the phone back),
  `input_check` unknown and nothing selected; the failure's cause is its
  `acipb_problem`. The record's check takes `acipb` with no `handshake`,
  pressure or frame size, and a passed one with its `input_geometry`.
- **The capture's open** is its first frame (the explicit choice's prime,
  `capture_check`), which starts its stream (Workflow #515 S2d, since 0.12.195;
  one single-frame command before): `requested` and `selected` `acipb`, the
  frame's size.
- **A stream started again** inside a capture has a Capture report of its own
  (S2d): native, `requested` `acipb`, `connection` passed when it gave a whole
  frame, and, when the capture got its frame of it, `selected` `acipb`, its
  status and `capture_check` passed and the frame's size, else both failed. Its
  first warning says why the stream before it ended: `stream_reopened idle`
  (nobody asked for a frame for 10 s), `stream_reopened expired` (it gave the
  3,000 frames its command asks for), `stream_reopened stuck` (no first frame
  within 10 s, or none for 3 s after one) or `stream_reopened broken`. The record
  is an info one whichever it says, and beside a second warning too: look for a
  stream that broke or got stuck in `warnings`, not by severity. Two breaks in one
  capture, or a third within a minute, are that capture's failure (below).
- **How long the stream stays.** It is the session's, and ends with it. On a device
  whose group has two or more applications a capture without a lease closes the
  session once it is done ([device-group.md](device-group.md), "The session close of
  a keyless observation"), so there the stream stays only within one lease: during a
  run, a `do` with capture, a press with a recording, or one realtime request. On a
  device with one application registered the session stays between operations, and the
  stream with it until one of the ends above (10 s without a capture, for one).
- **A run's geometry record of an ACIPB frame** names the capture backend
  `acipb`, the source `acipb_frame_header` and the rotation source
  `frame_header` (the frame header's width, height and rotation, the picture
  its display, `frame_transform` `identity`); a record of that source with
  another backend, another rotation source or a transform is refused, and no
  other source records `frame_header`.
- Neither report nor record names the phone's serial or a text it answered.

## Stream backends and frame freshness (#398 R1 RD-3i, #402 RD-3)

`CaptureBackend::capture_fresh(floor)` acquires a frame that meets a
`CaptureFloor { after, after_sequence }`. `after` is the host time the last
input completed; `after_sequence` is the stream sequence of the frame delivered
last. A contained task's capture passes the input's completion as the floor of
the first capture after that input (even when it belongs to the next step), and
otherwise the sequence of the frame it received last; the kernel hands the floor
to the session's capture backend, and wrappers (the selected and the primed
backend) forward it.

Since Workflow #515 S2a the execution session itself remembers when its last input
completed (the host's monotonic clock, read once the input backend's call
returned) and hands every later capture a floor whose `after` is no earlier: a
run's, a Lab operation's or a read-only observe's, a monitor probe's and the first
frame of an explicit open, also under a later lease of the same session. A caller's
own later `after` stays, and its `after_sequence` is passed on as it came. An input
its backend refused before it sent anything does not count, and before the
session's first input the caller's floor, or none, goes on unchanged. So on a
stream backend a Lab capture after a tap no longer gets the picture of before the
tap: on a still screen it can wait for one more frame (below). When none comes it
fails as a run's capture does. The code the Lab reads is
`capture_backend_operation_failed`; `capture_frame_stale`, below, is the device
layer's own name for that failure and is no code of the outcome. The failure closes
the instance's session, whoever asked for the capture, and the next capture opens a
fresh one ([read-session-resource-close.md](read-session-resource-close.md)).

A snapshot backend (`adb`, `droidcast_raw`, `nemu_ipc`, fixtures) acquires after
the call, so every frame it returns meets any floor: `capture_fresh` is its
`capture_timed`, the primed frame is returned exactly as before, and its frames
carry no stream stamp. Nothing changes for an instance on a snapshot backend.

A stream backend (`scrcpy`, explicit selection only; on a handset, and on an
emulator since 0.12.170, #402 SCRCPY-EMU) keeps the
latest decoded frame with a `FrameStreamStamp { sequence, device_pts_us,
received_at }` (sequence 1, 2, … per open). It delivers a frame only when the
frame is newer than `after_sequence` and, for `after`, arrived after it and was
encoded no earlier: the encode time is estimated from the device presentation
time plus the smallest arrival-minus-presentation difference in the offset window,
less the configured margin (the conservative side). When no such frame arrives
within its `fresh_wait`, the capture fails with `capture_frame_stale` and the step
makes no input. A stream that ended fails at once with `scrcpy_stream_ended`; it
never falls back to another backend. A primed stream frame goes back through the
backend's own check when a floor is given.

`acipb` (an Android handset's; Workflow #515 S2d, since 0.12.195; a snapshot backend
before) is a stream backend too, by rules of its own. It keeps the newest frame of its
stream undecoded, stamped with a sequence that goes on over every stream of the
process, its header's capture time and its arrival. A frame is given only when its
sequence is above `after_sequence`, when it was taken 50 ms or more after `after`,
and when it was taken no more than 1 s before the capture was asked. When it was taken
is told on the host's clock by the start of the stream it is of, never by how long it
was on its way: the stream's first frame was taken no earlier than its adb was
started, so a time told is early, by the half a second or so the module takes to
start. A capture after an input therefore waits that much longer than the phone would
need. The touch's answers would tell the time closer and are not used: that they are on
the frames' clock is not measured.

That no frame of before an input is given after it rests on one thing: the phone's
module stamps a frame's header when it takes the picture, not once it encoded it. It
was measured on 12-27 on one Android phone of 2800 x 1272, by the stream's own command,
20 frames of each screen. From the header's time to the whole frame's arrival a nearly
plain screen's frames (about 0.11 MB each) took 433 ms in the median (320 to 596), a
dense screen's (about 2.8 MB) 1540 ms (1298 to 2161); the 1.1 s between them is the
encoding, so the stamp is from before it. The first frame was taken after the stream
was started, some 0.5 s after the phone's clock was read before that. Were a header
stamped once its picture is encoded, a dense frame of a stream that began with a plain
one would be told about a second late, and one of before an input would be given after
it: this rule cannot be used with such a module.

The same figures say what the stream does not make quicker. A dense screen's frame is
whole here some 1.5 s after it was taken, so the first frame after an input comes no
sooner than it did by a command of its own; quicker is only looking on, one capture
after another with no input between, and by these figures a dense screen's still takes a
second or more, as its frame may be no older than 1 s when it is asked for. A sooner
first frame needs a smaller picture (a lossy format or a reduced size), which this
stream does not ask for.

How many frames a second the phone gives is not counted on; fewer only make a capture
wait longer. A running stream has 5 s for a frame new enough, and beside them as long as
it took to its first whole frame, since a stream slow to start tells every time that much
earlier. One capture has 14 s for all it meets (a stream that broke, its ending, the
first frame of the next); the command that opens the backend takes two captures, the
open's and its own, each with its 14 s. A capture whose time passes fails with
`capture_frame_stale`, its record's diagnostic detail naming the step,
`capture_acipb_stream_fresh_wait` or `capture_acipb_stream_capture_wait`. A stream that
breaks is started again once in a capture; the second break in it, or the third within a
minute, is its failure with its `acipb_problem`. It never falls back to another backend;
the way out is the instance's `capture_backend` set to `adb`.

A still screen (Workflow #402 SCRCPY-STILL, since 0.12.170). The scrcpy server
sends a frame only when the screen changes, so a still screen sends none. A
capture with a floor waits up to 200 ms (the device layer's `RESET_QUIET_WAIT`)
for a frame that meets it; when none comes, the backend sends the server its video
reset (the control message `RESET_VIDEO`, the only control message it ever sends),
which restarts the server's capture session: a new session packet, the codec
configuration and a key frame of the screen as it is. The capture then waits for a
frame that meets the floor until `fresh_wait` has passed since it started, the
reset's wait included, and fails `capture_frame_stale` as before when none does. A
frame the reset brings passes the same checks as every other frame (newer than
`after_sequence`; arrived after `after` and estimated encoded no earlier); none is
let through because the backend asked for it. A capture sends at most one reset;
a reset is never sent while the last one is in flight (no session started since
it, for less than `fresh_wait`), nor within 1 s of the last one (`RESET_MIN_INTERVAL`);
a capture that may not send one yet waits for the moment it may, within its
`fresh_wait`. A capture without a floor never sends one, nor does one whose floor
the latest frame already meets: once a capture got its frame after an input, the
next one that names no sequence takes the latest frame at once. The session a reset
starts is judged by the size rule below, as every session: the same size or its
quarter turn goes on, any other ends the stream with `scrcpy_video_size_mismatch`.
Sequences go on across sessions, and the offset window keeps its samples across
them: the server sends the encoder's presentation times as they are, on the
device's clock, with no origin of their own per session, and the estimate takes
the smallest difference, so a sample of an earlier session can only move the
estimated encode time earlier, never later. A reset the control socket refuses
ends the stream (`scrcpy_stream_ended`). What the device sends on the control
channel is read and dropped on a thread of its own; nothing of it is kept or
logged, and the video never waits for it.

A stream frame must show the logical display pixel for pixel. When the display's
sides are not multiples of the encoder alignment, the stream encodes a centred
aligned crop and `observe_geometry` records it as `frame_transform: { "crop":
{ x, y, width, height } }` in logical display pixels; the host compares such a
frame with the recorded crop instead of the display's proportions. A frame that
differs from its display without a recorded crop is judged as before. The stream
is never downsampled: a stream of any other size is refused with
`scrcpy_video_size_mismatch`.

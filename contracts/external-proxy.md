# External proxy protocol (`external-proxy` 1)

Workflow #501 P1. The line protocol between the Runtime and an *external runner*, the program an
external step starts: what travels on the program's standard input and output, the handshake both
forms share, what a program may ask and what it may report. The codec is
`crates/actingcommand-contract/src/external_proxy.rs`, pure. Workflow #501 S4: the host serves the
`lent` form ([linear-steps.md](linear-steps.md), "External steps", "The host"); Workflow #501 P2:
and the `proxy` form ("How the host serves a `proxy` program" below). Interface `external-proxy`
[1, 1] ([component-interfaces.md](component-interfaces.md)).

## Parties and channel

- The Runtime serves; the external runner, an adapter program that drives an engine, requests.
  The channel is the program's standard input (Runtime to program) and standard output (program
  to Runtime). Its standard error is diagnostics only, kept bounded and never read as protocol.
  No port, no token, no file.
- One question at a time: a `proxy` program sends one request and waits for its answer; the
  Runtime reads the next frame only after it wrote the answer. A program waiting for an answer
  sends nothing else.
- The program's standard output carries frames and nothing else. An adapter keeps a private copy
  of its standard output for frames as it starts, sends its own and its engine's output to
  standard error and turns off any logging to standard output; otherwise a log line ends the step.
- Two forms, the runner's configured `device_access`: `lent`, the Runtime lends the device for the
  step and the program reaches it itself; `proxy`, the program reaches the device only through
  requests. Both open with the same handshake.

## Frames

Every message, either way, is one frame:

| Bytes | Content |
|---|---|
| 4 | the magic `0x89 0x41 0x43 0x58` (0x89, then `ACX`) |
| 4 | the header's length, unsigned and big-endian, at most 16 384 |
| 4 | the body's length, unsigned and big-endian, at most 67 108 864 (64 MiB) |
| header length | the header: one JSON object in UTF-8 with the member `kind` |
| body length | the body: raw bytes; only a frame answer, an `event` and an `image` carry one |

Input that breaks this page is refused with one word (Refusals) and ends the step with
`external_proxy_protocol_invalid`, the word in its value. The Runtime then reads nothing more,
never looks for the next magic, keeps a bounded excerpt of the bytes, closes the program's standard
input and ends its process tree. A stream that ends before a frame's first byte is the program
closing its output, not a refusal.

## Handshake (both forms)

1. The Runtime: `{"kind":"hello","protocol":1,"nonce":…,"device_access":…,"probe":…,"device":…}`.
   `nonce` is 32 lowercase hexadecimal digits made for this run; `device_access` is `lent` or
   `proxy`; `probe` is `off`, `events` or `frames` (Probe messages); `device` only for `proxy`:
   an opaque id made for this run, 32 lowercase hexadecimal digits, the only device identity the
   program gets.
2. The program, as its first frame:
   `{"kind":"ready","protocol":1,"nonce":…,"adapter_name":…,"adapter_version":…,"engine_version":…}`:
   the greeting's protocol and nonce, its own name and version and the version text of the engine
   it loaded, each 1 to 64 bytes of printable ASCII (0x20 to 0x7E). It does not repeat `probe`.

3. `lent` only (Workflow #501 S4 fix round 1): the Runtime, once it has closed its own session of
   the device and that close is confirmed: `{"kind":"begin"}`, no other member and no body. A
   close that is not confirmed sends none: the program's tree is ended and the instance fenced.

Only after `ready` does `lent` lend the device and `proxy` serve requests. **A `lent` program
touches the device only after it read `begin`**: between its `ready` and the `begin` the Runtime
still holds its own session of the device. A program reads the Runtime's frame after its `ready`
as the `begin` (`decode_begin`): another kind is `kind_unknown`, another member `header_shape`, a
body `body_unexpected`; a `begin` the program sends is none of its frames (`handshake_expected`
before `ready`, `lent_frame` after it). After the handshake a `lent` program sends only probe
messages; a `proxy` program sends requests and probe messages.

Workflow #501 S4: the host waits for `ready` at most the runner's `handshake_ms` from the
program's start (fix round 1; 30 s when the configuration leaves it out, 1 s to 10 min,
[runtime-config.md](runtime-config.md), "External runners"), or the step's limit when that is
shorter, and gives the program as long again to take its `begin`. No valid `ready` by then, any
break of this page before it, an output that ended or an exit before the `begin` was written ends
the step with `external_run_handshake_failed` instead of `external_proxy_protocol_invalid`, its
value `external_handshake_failure` saying how (`no_reply`, `nonce_mismatch`, `protocol_mismatch`,
`output_before_reply`, `output_ended`, `exited` with `exit_code`, `input_refused`); after the
handshake a break is `external_proxy_protocol_invalid`. In this build no image is kept: a
greeting asks `events` at most, and a runner configured for `frames` is greeted `events`.

Workflow #501 P2: a `proxy` handshake is the first two steps alone. Once its `ready` is checked
the host serves the program's requests; it closes no session of the device and lends nothing,
so no `begin` is written (a program would read one as `kind_unknown`). The failures before the
`ready` are the same `external_run_handshake_failed`, its value saying how.

## Requests (`proxy`)

`{"kind":…,"seq":…,…}`, `seq` 1, 2, 3 and so on with no gap. The closed set:

| `kind` | Members | |
|---|---|---|
| `capture` | none | one frame of the device |
| `tap` | `frame`, `x`, `y` | |
| `swipe` | `frame`, `x1`, `y1`, `x2`, `y2`, `duration_ms` | |
| `long_tap` | `frame`, `x`, `y`, `duration_ms` | |
| `drag` | `frame`, `points` (2 to 32 `{"x","y"}`), `segment_duration_ms` (one per segment), `corner_hold_ms` | one finger's whole stroke |
| `key` | `frame`, `key` (1 to 64 bytes of ASCII without space) | the Runtime presses only the words of its key vocabulary (today `back`) |
| `application` | `action`: `launch`, `stop` or `restart` | the instance's assigned application |

A duration is 1 to 60 000 ms, a corner hold 0 to 60 000 ms. There is no instance, no
application's name, no command, no text and no separate press, move and release.

## Frames and coordinates

- A capture's answer is the device's own frame: its pixels as the device layer holds them, `rgb8`
  or `rgba8` (the device frame's words), rows top to bottom without padding, neither encoded nor
  converted; the channel order is the program's to change. Its `frame.id`, from 1, made by the
  Runtime and opaque, is what the program's inputs name in `frame`.
- Coordinates are the device's pixels, from 0; the Runtime checks only that a point lies within
  the frame.
- An input is decided on the last frame the Runtime handed the program; one that names another is
  refused (`refused`). Workflow #501 P2 fix round 1: an `application` action answered `ok` leaves
  no such frame until the next capture.
- A capture sooner than the runner's configured minimum interval is not refused: its answer comes
  once the interval has passed, the Runtime checking stop and deadline while it waits.

## Answers

`{"kind":"answer","seq":…,"result":…}`, `seq` the request's:

- `ok`: done. To a capture, with `"frame":{"id","width","height","pixel_format"}` and a body of
  width × height × 3 (`rgb8`) or 4 (`rgba8`) bytes.
- `unsupported`: the Runtime does not do this action here (a key outside its vocabulary, an input
  the instance's backend cannot send); nothing happened and the step goes on;
  `external_proxy_request_unsupported` records it.
- `refused`: a gate refused it (the foreground, the fence, an input not on the last frame); the
  step ends with that gate's own code and the Runtime reads nothing more. Workflow #501 P2 fix
  round 1: the run's own stop (a stop of it, its deadline, a pause, its key handed on) ends the
  program without an answer.

## How the host serves a `proxy` program

Workflow #501 P2 (the coordinator's work order of 12-16; [linear-steps.md](linear-steps.md),
"External steps", "The host"):

- **One at a time, on the run's own thread.** The run's worker thread serves the requests in the
  step, each answered before the next frame is taken: no endpoint, no token, no thread of its own.
  What the program sends while a request is served waits, in order, for after the answer. Fix
  round 1: while a capture waits for its interval the Runtime goes on reading: probe messages are
  taken as they come, bytes out of the protocol end the step there, and the next request, once
  whole, is held unserved and nothing past it is read until the capture is answered, so at most
  one frame waits.
- **Through the run's own exit.** Every request goes through the run's capture, input or
  application effect, never the device layer: first the run's stop, its deadline and a pause, a
  fence of its instance and whether the run's key is still its own; then that exit, which checks
  them again, holds the foreground gate for inputs and writes the intents and outcomes. Each
  `capture.requested` and `application.intent` the program's requests leave names the step
  (`source_step_action_id`), and each input intent names it as every step's input does.
- **Frames.** A capture's answer is the frame the run took, the device's own (`rgb8` or `rgba8`,
  not encoded), under the next id of the step from 1; the frame is kept as the run's evidence as
  every frame of the run is. A capture sooner than the runner's `capture_interval_ms`
  ([runtime-config.md](runtime-config.md), "External runners") after the last one began is
  answered once the interval has passed, the stop and the deadline read at least every 25 ms
  meanwhile. Fix round 1: an `application` action answered `ok` leaves no frame handed until the
  next capture, whose id is still the step's next (an id never comes twice in a step). A frame the
  protocol cannot carry (over a frame's bound, or pixels that do not fill its size) is answered
  `unsupported`, counted with the requests answered so under the same warning. Each frame a
  program is answered with counts toward the run's capture summary, at most 16 384 frames a run:
  at the 200 ms floor about 55 minutes of a run's `proxy` captures reach it, at the default
  1000 ms about 4.5 hours.
- **Inputs.** An input that names another frame than the last one handed, or one before any (fix
  round 1: or one after an `application` action and before the next capture), is answered
  `refused` and nothing is sent; the step ends (`external_proxy_input_frame_stale`). A
  point outside that frame is `value_invalid`. A key outside the vocabulary, or an input the
  instance's backend refuses as its capability's refusal before sending anything, is answered
  `unsupported` and the step goes on; the step's warning `external_proxy_request_unsupported`
  counts them once its tree ended. A drag is one press through its points inside the whole frame.
  The coordinates are sent as they are, in the device's pixels: no display map applies.
- **A gate's refusal.** A request a gate refuses ends the step with that gate's own failure, as
  the kernel's own input does when it meets it. Fix round 1: a gate that does not stop the run
  (the fence, the foreground) is answered `refused`, at most 2 s; the run's own stop (a stop of
  it, its deadline, a pause, a key no longer the run's) ends the tree without an answer. A
  `refused` the program does not take changes nothing: the step's end is still the gate's, or
  `external_proxy_input_frame_stale`.
- **The stop.** While the program is awaited, the run's stop and the step's limit are read at
  least every 25 ms. Once either came, or a gate refused, or a frame broke this page, nothing more
  is read or served, and the tree is ended (its standard input closed as the runner lets the
  channel go): no input is sent after it.
- **An answer not taken.** Fix round 1: an answer other than `refused` that the program's standard
  input does not take ends the serving (nothing more is served). The program's own exit within
  2 s ends the step as its exit does, with its exit code (as a `lent` program's would); one still
  running after them ends it with `external_run_wait_failed`, `external_run_stage` `write`.
- **What the step records.** The step's `StepStarted` tag names `device_access` `proxy`; its result
  (`external_result`) adds `proxy` `{captures, inputs}`: the frames handed and the inputs the run
  sent for it (an application's action is no input). Fix round 1: a step for which the run sent an
  input or did an `application` action drops the instance's page fact at its end, as a `lent`
  step's device coming back does (the foreground fact follows the run's own application effects
  already); a step of captures alone keeps it.
- **The probe.** As for `lent`: a runner configured `frames` is greeted `events` in this build and
  no image is kept; the frames the program saw are the run's own, kept with its evidence. An
  event's line names the run's last frame as it was when the event came.
- **Not served.** A `proxy` runner on a handset (`external_proxy_backend_unsupported`; fix round
  1: asked with the runner's files, before the run's first frame and any of its layers, of the
  instance's declared device kind, and again at the step), and a step argument `{adb_path}` or
  `{device_address}` for it
  (`external_run_argument_refused`): the device id of the greeting is the only device identity a
  `proxy` program gets.

## Probe messages (one way, both forms)

Their one use: what the program's engine gave out, kept as it was for later reading and for making
packages. The Runtime decides nothing on them, never rewrites them and never answers them.

- `{"kind":"event","seq":…,"sent_ms":…,"topic":…}` and a body of at most 256 KiB, possibly empty:
  the engine's bytes as they are, not parsed. `topic` is 1 to 32 bytes of `a`-`z`, `0`-`9` and
  `_`; `sent_ms`, optional, the sender's own time in milliseconds. Workflow #501 S4 fix round 1:
  an event whose frame is whole and within the frame's bounds, its header an event's and next in
  its sequence, but whose body is over 256 KiB is no refusal: the reader hands it on as an
  oversized event (its number, time, topic and size), which no run keeps; it is counted and
  dropped and the stream goes on. A writer still refuses to write one.
- `{"kind":"image","seq":…,"sent_ms":…,"event":…,"width":…,"height":…,"format":…}` and a body of
  at most 32 MiB: `format` `rgb8` or `rgba8`, raw pixels of width × height × 3 or 4 bytes, or
  `png`, a PNG file whose header names the width and the height (nothing else of it is read).
  `event`, optional, is the `seq` of an event the stream already carried.
- Events and images are each numbered 1, 2, 3 and so on with no gap, apart from each other and
  from the requests.
- The greeting's `probe` says what the run keeps: `off` nothing, `events` the events, `frames`
  both. A message the level does not keep is no refusal: it is read and checked as any frame, then
  dropped and counted.

## Refusals

| Word | When |
|---|---|
| `magic_mismatch` | a frame does not begin with the magic, refused at the first byte that differs |
| `header_too_long` | the header's length is over 16 384 |
| `body_too_long` | the body's length is over 64 MiB, or over its kind's bound (an image's; an event's only when written, fix round 1) |
| `truncated` | the stream ended inside a frame |
| `header_unreadable` | the header is not one JSON value in UTF-8 |
| `header_shape` | not an object, no `kind` word, or a member missing, unknown, null, of another type or outside its closed words |
| `kind_unknown` | after a `proxy` handshake, a kind that is neither a request nor a probe message; to a program, a frame other than an answer after the greeting (a `lent` program: other than the `begin`) |
| `handshake_expected` | the first frame is not the greeting (to the program) or `ready` (to the Runtime) |
| `protocol_mismatch` | the handshake names another protocol |
| `nonce_mismatch` | `ready` does not carry the greeting's nonce |
| `lent_frame` | after a `lent` handshake, a frame other than a probe message |
| `sequence_mismatch` | a request's, an event's or an image's `seq` is not the next of its kind's; an answer's is not its request's |
| `value_invalid` | a value outside its bounds or form: a frame id 0, a negative coordinate, a duration, a point count, a key word, a label, a topic, a nonce or a device id, a zero side, an image's `event` not yet carried, bytes that are no PNG, a frame where none belongs |
| `body_unexpected` | a body on a frame that carries none |
| `body_size_mismatch` | a frame answer's or a raw image's body is not width × height × its pixel's bytes; a PNG names another size |

This page is the one exception to the note of [primitive-service.md](primitive-service.md) that
raw frames do not cross a boundary: here the Runtime hands the program the device's raw frame.

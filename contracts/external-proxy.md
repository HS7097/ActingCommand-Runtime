# External proxy protocol (`external-proxy` 1)

Workflow #501 P1. The line protocol between the Runtime and an *external runner*, the program an
external step starts: what travels on the program's standard input and output, the handshake both
forms share, what a program may ask and what it may report. The codec is
`crates/actingcommand-contract/src/external_proxy.rs`, pure. Workflow #501 S4: the host serves the
`lent` form ([linear-steps.md](linear-steps.md), "External steps", "The host"); the `proxy` form's
host comes in a later slice. Interface `external-proxy` [1, 1]
([component-interfaces.md](component-interfaces.md)).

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

Only after `ready` does `lent` lend the device and `proxy` serve requests. After it a `lent`
program sends only probe messages; a `proxy` program sends requests and probe messages.

Workflow #501 S4: the host waits for `ready` at most 30 s from the program's start, or the step's
limit when that is shorter (the time an adapter takes to start and load its engine, with room). No
valid `ready` by then, any break of this page before it, an output that ended or an exit before it
ends the step with `external_run_handshake_failed` instead of `external_proxy_protocol_invalid`,
nothing lent; after `ready` a break is `external_proxy_protocol_invalid`. In this build no image
is kept: a greeting asks `events` at most, and a runner configured for `frames` is greeted
`events`.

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
  refused (`refused`).
- A capture sooner than the runner's configured minimum interval is not refused: its answer comes
  once the interval has passed, the Runtime checking stop and deadline while it waits.

## Answers

`{"kind":"answer","seq":…,"result":…}`, `seq` the request's:

- `ok`: done. To a capture, with `"frame":{"id","width","height","pixel_format"}` and a body of
  width × height × 3 (`rgb8`) or 4 (`rgba8`) bytes.
- `unsupported`: the Runtime does not do this action here (a key outside its vocabulary, an input
  the instance's backend cannot send); nothing happened and the step goes on;
  `external_proxy_request_unsupported` records it.
- `refused`: a gate refused it (the foreground, the fence, a pause, the deadline, an input not on
  the last frame); the step ends with that gate's own code and the Runtime reads nothing more.

## Probe messages (one way, both forms)

Their one use: what the program's engine gave out, kept as it was for later reading and for making
packages. The Runtime decides nothing on them, never rewrites them and never answers them.

- `{"kind":"event","seq":…,"sent_ms":…,"topic":…}` and a body of at most 256 KiB, possibly empty:
  the engine's bytes as they are, not parsed. `topic` is 1 to 32 bytes of `a`-`z`, `0`-`9` and
  `_`; `sent_ms`, optional, the sender's own time in milliseconds.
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
| `body_too_long` | the body's length is over 64 MiB, or over its kind's bound (an event's, an image's) |
| `truncated` | the stream ended inside a frame |
| `header_unreadable` | the header is not one JSON value in UTF-8 |
| `header_shape` | not an object, no `kind` word, or a member missing, unknown, null, of another type or outside its closed words |
| `kind_unknown` | after a `proxy` handshake, a kind that is neither a request nor a probe message; to a program, a frame other than an answer after the greeting |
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

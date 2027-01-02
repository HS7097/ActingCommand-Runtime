# Input receipt wait

The RuntimeClient receipt selector is the budget owner for direct and debug
input, LiveViewControl, SafeReset and ReleaseLease. Callers submit one request
and await its original terminal receipt; a timeout or disconnected transport remains latched
and does not authorize replay.

Let `B` be the existing configured `backend_open_timeout`, `I` the configured
`io_timeout`, and `G` the explicit gesture duration (the sum of all phases for a
segmented gesture). The client uses these finite response wait allowances:

| Operation | Response wait |
| --- | --- |
| Input, including tap, key, text and reset | `B + G + B + I` |
| OpenLiveView with `ios_window` (`runtime-client` 54) | `12s + I` |
| LiveViewControl: take_over, presence | `max(B, I)` |
| LiveViewControl: release; CloseLiveView on a device window | `B + I` |
| CloseLiveView on an ordinary preview | `I` |
| LiveViewControl: refresh, take_over_video, poll | `max(22s, B) + B + B + I` |
| LiveViewControl: input | `B + G + B + I` |
| LiveViewControl: press | `max(22s, B) + B + G + B + I` |
| SafeReset, which includes input and resource release | `B + B + I + 3s` |
| ReleaseLease | `B + I` |
| ApplicationLifecycle, launch or stop | `3s + 22s + B + 4 * 121s + I` |
| ApplicationLifecycle, restart | `3s + 22s + B + 5 * 121s + 0.5s + I` |

The first backend allowance covers opening the input backend. The second allows
the input owner to settle a failure and close retained resources before returning
the original error. SafeReset first waits for its turn in the instance's queue,
at most `INPUT_LIFECYCLE_CLAIM_WAIT_MS` (`3_000` ms; Workflow #369 S5), which its
wait adds. An ApplicationLifecycle request adds that same queue wait, the name check
and possible confirmation (two 10 s reads), and one backend close allowance. The
application command opens no input or capture backend. Independent backends close
before the command, or the retained pair may close when the lease ends.

The client does not know the target's `command_timeout_ms`, so it allows its legal
maximum of 120 s per ADB command. The emulator path can run `get-state`, `connect`,
then `get-state` again before sending the stop or launch. A restart sends both with a
half-second pause, sharing the same transport check. Every vendor or ADB command adds
500 ms each for child and pipe cleanup. With the defaults this is 574 s for one command
and 695.5 s for a restart. An earlier reply ends the wait. An explicit session deadline
still caps it, and a timeout does not resubmit the request or extend the lease.

ReleaseLease, returning a control grant and closing its window all need the close allowance
and transport margin. A window close cancels its wait or returns its grant in that same request.
All duration sums are checked; overflow is a visible error before submission.
With the existing defaults (`B = 60s`, `I = 5s`), tap waits at most 125s and
ReleaseLease waits at most 65s for a response read. Explicit gesture duration is
added without changing its requested execution time.

For [window control](live-view.md), a first refresh can require an emulator identity check
(two 10 s reads plus 1 s of cleanup each) or closing a retained Android session (`B`) when
a permanent pause prevented preparation, or looking at an iPhone (5 s and 10 s, plus 1 s of
cleanup each). These paths are mutually exclusive. The client
allows the longer one before capture, failure cleanup and transport on every refresh, since
it cannot tell which call needs it. That is 185 s in total with the defaults. This is only
a receipt wait: it extends neither the view, the lease nor the frame's validity.
Control on a window's video (`runtime-client` 57) makes the same check and opens the touch as the
device is granted, in the takeover or in the poll that finds the grant, and once more in a press
whose session was closed meanwhile; a poll of the other kind of control needs none of it, which the
client cannot tell either.

Ordinary video reads do not wait for the Manager. `G` is zero for `tap` and `back`, and
`duration_ms` for `long_tap` and `swipe`. A waiting receipt completes the current call; check
the same takeover with `poll`. A successful reply that does not match the requested window,
control id or action latches the client.

These are client waiting allowances. Host leases, fencing, backend command
deadlines, geometry validation, recovery attempts and resource-close authority
remain unchanged. Other operation budgets retain their existing selection.
The shared operation/close error presentation names an input backend and retains
the primary diagnostic, sensitivity, ADB recovery record and resource causes.

The existing typed input, debug correlation, reset failure, receipt-selector,
latched transport and close-combination specifications include the Workflow
#284 B14 regression. Scaled I/O and backend allowances preserve the 5:12 ratio;
an open or close can outlive I/O while its original terminal remains receivable.
The exhaustion case preserves uncertainty about an already submitted input and
checks that subsequent client calls do not submit it again. Validation is CI-only.

The existing mapped-successor specification correlates one captured event set.
It preserves exactly one source input and the unique outcome-driven successor.
Every observed input belongs to one of those runs and has its prior policy
admission, matching lease grant, Scheduler request admission and original action
intent. The successor's own single-step input is distinct from an independent
wake effect; the specification does not rely on a changing global input count.

## Single-input command receipts

RuntimeClient and its Debug session return the original validated RuntimeReceipt
for a committed input. RuntimeInputAuthority and RuntimeInputProxy carry that
value through the same call. The CLI input adapter exposes it for the current
single tap/swipe/long-tap/key/text command; shared unit-returning input interfaces
and multi-action consumers retain their existing semantics.

The command owns the returned value before it closes the proxy. Its success data
or LabError details contain input_outcome, also displayed in human output:
input_stage is committed when the current call returned its input receipt,
receipt_unavailable when that call failed without one, or not_submitted when
command preparation failed before input was invoked. input_receipt retains the
original request_id, correlation_id, state, terminal sequence/event_id and
InputCommitted.action_id. close_stage records succeeded or failed after the
existing close call, with the original close_error on failure. Preparation
failure makes no claim about a subsequent close phase.

The existing operation/close combiner preserves all four outcomes: both successes
return the command result; either failure remains an error; both failures retain
the input error followed by the close error. A close failure still exits with
code4. Receipt serialization failure also fails visibly, retaining any original
operation/close error and its serialization error in details. No last-input cache,
reconnection, resubmission, ledger lookup or extra input is introduced.

Committed is the receipt stage. Physical effect disposition is established by the
original InputPayload referenced by its terminal; this projection does not infer
performed or NotPerformed from InputCommitted. A receipt for one input does not
assert completion of a stream, recovery sequence or other multi-action command.

The existing typed-client, Debug correlation, heartbeat proxy, transport latching
and production-tap specifications cover the return path and original effect
counts. The existing four-quadrant combiner specification retains its error and
resource-close assertions. The production-tap fixture always closes successfully;
it does not execute the historical closing-failure branch. The original Workflow
#284 B32 close failure and #302 Unconfirmed boundary remain preserved. All current
validation runs through CI; no new fixture or failure-injection interface is added.

## Receipt-header I/O context

A failed four-byte receipt-header read retains its original I/O ErrorKind,
optional raw OS code and up to 256 Unicode characters of the original message in
RuntimeClientError.receipt_header_io. message_truncated explicitly marks a longer
message. The current exchange attaches its sent request_id/correlation_id and the
expected owner_epoch/PID frozen in this connection's RuntimeInfo. These owner
fields are connection metadata, not a new observation of another process or a
claim about its shutdown. A successful connection's existing health check verifies
that epoch; an initial health failure retains only the expected discovery identity.
Lower-level exchanges without those values keep None.

The existing error code, operation, fatal/related and committed_receipt meanings
remain. A deadline mapping may retain an original UnexpectedEof kind even when its
code is the existing receipt-timeout code. The fields are displayed by the existing
Debug/Display error paths, including planning assertion failures and CLI errors;
no request body, token, authentication frame, configuration or extra query is added.
The latched error keeps the original failed request context on later refused calls.
If timeout restoration also fails, the existing restoration error stays primary
and the actual header error remains related.

A client read failure does not establish Runtime Fatal, request non-processing or
physical non-performance. The normal 500ms planning reader and existing
ReceiptReadDeadline behavior are unchanged. Existing EOF and broken-IPC
specifications retain their deadlines/no-reconnect/no-resend assertions while
checking direct cause/known identities and unknown values. The original P6 failure
has no preserved original I/O kind or current-child request association; a successor
result cannot supply those facts retroactively. Untriggered restoration and message
truncation branches retain their actual CI coverage boundary.

# Nemu owned-resource close

Nemu close accounts for the Runtime's exclusive opaque connection, serial capture
worker, vendor stdio session and library reference. It runs under the existing
fenced device-write close authority. The emulator and SDK global threads are
outside this owned-resource boundary, and so is the vendor library itself, which
stays loaded for the process (see "Vendor output").

The worker completes each earlier capture before handling shutdown. It resolves
`nemu_disconnect`, calls it once for the owned connection and records its actual
return by retiring that connection ID. Subsequent close reads use the cached close
result and cannot call the retired connection again. A void return supplies no
independent provider termination acknowledgement; no vendor guarantee about global
SDK state is inferred from this ABI.

The owner then closes its vendor stdio session, lets go of its library reference
(nothing is unloaded) and joins its worker within the existing bounds. Only the
complete successful local chain yields owned-resource quiescence. Host persists the
stdio close observations through its existing lifecycle path before the typed
resource-quiescence fact and lease release. Lifecycle failure and M4 summary facts
retain their existing paths.

Symbol resolution, call wrapping, vendor output, channel and join failures preserve
their real causes. A timed-out or still-running worker remains unconfirmed, and
Host retains its existing Unconfirmed/Fatal and OwnerGuard behavior. A returned
disconnect call does not complete those remaining resources. The first close
result, including a failure, is stable on repeated reads.

CI specifications establish the owned Rust/OS close chain with an in-test void
callback. Actual SDK closure, subsequent lease release and Lab arrival require the
assigned real-device window. SDK postconditions beyond the observed call return
remain unverified.

Workflow #191 H: the Nemu session stays open across leases. Each native call
(`nemu_connect`, `nemu_get_display_id`, `nemu_capture_display`, the finger down /
up events, the key down / up events, `nemu_disconnect`) begins (takes the vendor
gate), is made, and ends (reads its text, releases the gate). A call that cannot
begin is skipped, except the release calls (`nemu_disconnect`, finger up, key up),
which are made anyway; either failure is reported.

### The opener's own connection

HS-5a (#402, since 0.12.40; `v012-register.md` §1.276; design R1–R3). The close authority
above is the holder's: once an open has handed its backend over (it returned it), the
disconnect needs the current ResourceClose witness, and `LocalOnly` leaves the connection
open and Unconfirmed, as before (R2). Before that, an open that fails after `nemu_connect`
returned a handle (its resolution probe, the paired session's or a capture-only session's
first frame, its memory admission, its probe cache) closes the backend as its opener, under
`LocalOnly`, and that close calls `nemu_disconnect` for the connection the open made itself,
provided nothing was pressed on it (no paired input, or a contact that never started): the
handle is retired, the stdio session and the library reference close as above, and the open
fails with its resources confirmed, so only the work that opened it fails (#411 A7) and
nothing is fenced. An adb open's failure ends the child it started the same way. A
disconnect that fails (its symbol, its vendor output, a worker that timed out or stays stuck)
keeps its real cause and stays Unconfirmed, and the instance is fenced as before (R3,
Workflow #403); a connection something was pressed on is never released this way.

HS-4 (#402, since 0.12.39; `v012-register.md` §1.268): the input's reset is a release
call too. It needs no frame and reads no display: a contact whose lift was not confirmed
(pressed, or lifted without a confirmed answer) is lifted once with the finger up event
on the connection's current display, under the reset's own input check; a confirmed
lift releases the contact, an unconfirmed one fails the reset as Unconfirmed and keeps
the contact so. Any other contact is left as it is and no native call is made. The
close's final lift is unchanged.

### Vendor output

FOREIGN-WRITE (the coordinator's ruling of 2026-12-13). The vendor library may carry a C
runtime of its own that copies the process's two Win32 standard handles when the library
loads and writes its text through those copies from then on. The process therefore gives it
one handle that stays valid for the process's life, and changes its standard streams for
nothing else.

- **The sink.** The daemon's start, under its owner lock and before any device opens, opens
  `vendor-output.log` in the state root, emptied (nothing reads it across restarts), with
  three handles that are never closed: an append-only one, not inheritable, owned by a CRT
  descriptor; one that only reads, by offset; and one that cuts the file back. The reading and
  the cutting handles are opened by the path after the append-only one; either on another file
  (two known file identities that differ) is a sink that did not open. The start
  writes one stdout line, `actingd vendor_output stdout=<state> stderr=<state> sink=open`,
  `<state>` naming each standard handle (`file`, `pipe`, `char`, or `absent`, `invalid`,
  `unknown`); a sink that does not open is `sink=unavailable (<reason>)` and the warning
  `vendor_output_sink_in_temp`, and a library loaded later opens one in the system's temporary
  directory, as a process other than the daemon does. That one is opened to be deleted when
  the process's last handle to it closes, at the process's end. A process opens its sink once:
  one that opened in neither place stays unavailable until the process restarts, and every
  vendor library load fails meanwhile.
- **The load.** The library is loaded once for its path in the process and never freed; every
  worker on that path uses the same one, and a new path (an updated emulator) loads its own.
  The load waits at the vendor gate, reads both Win32 standard slots, points both at the sink's
  append-only handle, loads the library and gives each slot back the value it held, on every
  path out of the load, a failed or panicking load included. This is the only place in the
  workspace that calls `SetStdHandle`, `_dup2` or `freopen` (a workspace guard holds it so).
  FD1, FD2 and the process's logs are never changed or closed; a library that writes through
  the process's shared C runtime writes into the daemon's log. Another thread's own log line
  written during a load lands in the sink.
- **An emulator updated in place.** The loaded library stays in use until the Runtime
  restarts: an emulator updated at the same path keeps running against the copy loaded before,
  and a library at a new path is loaded beside the old one, whose file stays in use. Restart
  the Runtime before and after updating the emulator. Each worker that takes a loaded library
  again compares the file at its path (file identity, length, last write time) with what the
  load read right after it loaded; another state, an unreadable file included, is the warning
  `vendor_library_changed`, once for each state of the file, and the worker goes on with the
  loaded copy.
- **A call's text.** The vendor gate (Workflow #411 A36a) lets one vendor call or one load in
  at a time, across all threads and sessions; a call or load waits at most 3 s, and a longer
  wait fails with `vendor_stdio_redirect_busy` and begins nothing. A call's text is what the
  sink grew by between the call's begin and its end, read through the reading handle, as the
  capture's `stdout` (both slots held the one sink, so `stderr` stays empty), and belongs to
  the instance whose worker made the call. A call keeps at most its last 64 KiB; the bytes
  before them are counted. The text of a load belongs to the worker that loaded. Text the
  library writes between two calls is in the file and belongs to no call.
- **The bound.** When a call or a load ends with the sink longer than 1 MiB, the sink is cut
  back to empty, inside the gate, so no vendor call is in progress; the append-only handle's
  next text lands at the new end. The bound is soft: a cut that fails (the length unread, or
  the system refusing the cut while another process maps the file or a scanner holds it) is
  not the call's or the load's failure, which ends as it would without the cut; the next end
  of a call or a load tries again. The refusals are counted and given as the warning
  `vendor_output_cut_refused` (`count`, the refusals since the last one, and `os_error`), at
  most one in 10 minutes.
- **No gate kept.** The gate is held only by a call in progress or a load in progress. A
  worker whose state is kept after an unconfirmed failure ends its call first; a panic in a
  call fails that instance's worker only. A vendor call that never returns keeps the gate, and
  the other instances' calls fail with `vendor_stdio_redirect_busy` meanwhile.
- **The warnings.** `vendor_output_cut_refused`, `vendor_library_changed`,
  `vendor_output_sink_in_temp` and `vendor_output_sink_moved` (below) wait in the process; the
  host takes them at its start and at each tick of its sweep and writes each as its daemon
  lines and a Warning `runtime.failed` record (`stage` `record_vendor_output_warnings`). A
  process without a host (the Lab) keeps the first 64 and gives them nowhere. None of them
  fails a call, a load, an open or a close.
- **The self-test.** `lab vendor-stdio-selftest` opens a sink of its own in the system's
  temporary directory, points both slots at it as a load does, writes one line through each
  slot, gives the slots back and reads both lines back from the sink as `captured.stdout`
  (`captured.stderr` stays empty); its answer's `stdout_captured` says whether they came back,
  and it has no `stderr_captured`. The sink's file is deleted afterwards.

The vendor text the Nemu worker captured is bounded: between two frames it keeps at
most 64 KiB in at most 256 snapshots, dropping the oldest first (a single oversized
snapshot keeps its tail), and writes each drop into the text itself as a leading
`…[N bytes dropped]` line per stream, a call's own dropped bytes included. A frame
carries only the text captured since the previous frame; the worker keeps no copy.

### The session's facts

A session's close records its facts (`vendor_stdio`, the existing vocabulary): the steps of
the load of its library, then the close's check.

- The load: for each slot, `acquire` `get_std_handle` of `win32_stdout` / `win32_stderr` (the
  value it gives back; `related` the handle FD1 / FD2 owns); then for each slot,
  `install` `get_osfhandle` of `capture_stdout` (the sink's handle, `after` its handle, flags
  and file identity) and `install` `set_std_handle` of the slot from `capture_stdout` (`after`
  the slot, its metadata taken from the sink's observation when it holds the sink's number);
  then for each slot, `restore` `set_std_handle` of the slot from itself (`before` and `after`
  the slot).
- The check: `close` `get_osfhandle` of `capture_stdout`: the sink's handle as it is now
  (`after`: number, flags, file identity) beside the load's record of it (`related`; the
  sink's own at its open for a session that loaded no library). The sink moved when the check
  failed, the handle no longer answers (its flags unknown), or its number or file identity
  differs from the load's; a close that found it moved is a Warning `vendor_stdio_close`
  record, and the first such close of the process also gives the warning
  `vendor_output_sink_moved` (see "The warnings"); the close does not fail for it. On a file
  system without file IDs both identities stay unknown and only a handle that no longer answers
  or a number that changed is seen.

Each step carries its API, phase, roles, actual return and immediately captured CRT/Win32
error. Handle flags come from GetHandleInformation; file identity is the volume serial and
128-bit file ID returned by GetFileInformationByHandleEx(FileIdInfo). These queries use only
handles the process holds; a borrowed Win32 slot value has unknown metadata unless the same
observation associates it with a held handle, whose metadata it then names as its source.
PID, process creation FILETIME and observation FILETIMEs distinguish the producing process
and read timing. The context stores at most 32 steps (up to three reference observations
per step); overflow increments a saturating dropped count. Calls and frames append no
steps. Records of earlier Runtimes keep the steps, paths and Restart Manager observation
they hold and read as they were; the vocabulary is the same.

The context travels on the existing DeviceResourceCloseOutcome through Kernel to the Host
lifecycle ledger event. A record with a residual path or a moved sink uses Warning severity.
Later library/worker/backend errors retain already obtained observations through the
existing error context. Occurrence identity and cached results prevent a repeated close from
emitting the same observation again. Facts are sensitive and absent from public projections.
Ledger append or synchronization failure is a program failure and stops further writes.
Native observation failure cannot replace a close error or confirm release.

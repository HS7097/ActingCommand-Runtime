# Observation session resource close

Readonly observations can retain execution sessions without a business input
lease. Host closes those resources through the same Scheduler that owns business
leases. After shutdown stops admission and drains its workers, Host enumerates
Kernel-owned instances and acquires a current, exclusive resource-close lease for
each remaining session. Grant and release use the existing critical ledger and
OwnerGuard transitions.

The Scheduler marks this lease as resource-close-only. Epoch, connection, lease
identity, expiry, cooldown and destructive-step checks remain effective. One
resource-close-only lease passes the takeover cooldown, for its own close only: the
session close ahead that closes a keyless observation's session of a member of a
device group of several (Workflow #437 MAPP-1c, [device-group.md](device-group.md),
"The session close of a keyless observation"). Workflow #437 MAPP-1d uses the same
session close ahead for two more sessions of such a member, each under the device's
admission guard and on a free device: the session the monitor's probe opened
([device-group.md](device-group.md), "The monitor's probe in a device group"), and the
session a run's lease that lapsed in its end phase left open (below, and
[device-group.md](device-group.md), "Device-level actions", row 7). Workflow #458 uses it for
the session any instance's lease left open when its close at the lease's expiry was refused,
an instance alone on its device included (below); Workflow #461 for the session it left open when
the close at a client's disconnect, at a backend failure's lease end or in a failed input's
clean-up met the lapsed lease before the lease sweep did (below); Workflow #475 for the sessions
five more closes under a lapsed key left open (below).
`begin_resource_close` admits the native close and returns its `FencedWrite`;
ordinary input validation rejects this lease. Host invokes
`close_instance(FencedDeviceWrite(Arc<FencedWrite>))` only after that
admission, persists resource quiescence, and releases the lease after confirmed
retirement. The operation produces no game input.

The witness contains the complete admitted token identity, connection identity,
nonzero scheduler-local step ID and ResourceClose purpose. It has no Copy, Clone,
Default or serialization implementation. The contract's single issuing bridge is
public across crates: the source guard restricts its production callers to the
Scheduler's two begin methods. Private fields prevent ordinary field construction;
they do not provide a Rust friend-crate guarantee. Device and Kernel have no
Scheduler dependency.

Host keeps the consumable root. Kernel and Nemu commands carry short-lived Arc
references to that same step, and synchronous close operations borrow its witness.
Every normal or failed response releases its command/context/check references
before sending. This includes Business input/application failures before entering
the retained-close loop. Host recovers the unique root on an originally permitted
finish branch and passes the value to Scheduler, which checks the current step
identity and consumes it. Finish does not add an expiry check. Missing references,
lost responses and unconfirmed effects never permit a replacement witness, forced
step clearing, delayed retry or automatic finish on Drop.

ResourceClose permits the original ordered close of both backends even when the
first fails. A Business witness cannot authorize a device-effect close. LocalOnly
retains its original local-cleanup semantics. Cached close results contain outcome
and occurrence data, never a witness. Business input and application-lifecycle
writes take the witness as described in the section below; their existing checks
remain.

Application preparation reuses this same Host begin/result/finish path for the
existing Session's independent backends. Host holds instance admission until the
subsequent Business application command returns, and finishes ResourceClose before
issuing Business. The worker releases close authority/check references before its
reply. Preparation preserves Session identity/generation and paired Nemu ownership,
clears input frames, and caches any consumed-backend close failure for the original
terminal Close. That failure never becomes an empty, successfully closed backend.
Paired Nemu still invalidates its display in the application command. Original
lease cleanup, cancellation, expiry and Unconfirmed owner retention remain in force.

Preparation and operation failures retain their original resource summary through
the worker's terminal Close. The close owner combines that summary with the actual
installed backends' close results, including successful siblings. Any known
Unconfirmed contribution makes the combined close Unconfirmed: Host retains the
owner, marks the failure fatal and keeps the lease and destructive step. A Confirmed
operation failure remains an operation failure; its confirmed resource retirement
can finish and release the preparation lease.

The lifecycle failure and ResourceQuiescence facts have an optional
`resource_dispositions` array. Each row contains only `scope`, `resource_count`
(`u16`) and `quiescence`; there is at most one row for each of these scopes:

- `operation_resources`: the operation's temporary resources not transferred to an
  installed session backend;
- `session_backends`: installed backends and the resources those backends own.

Only a real resource summary creates a row. `None` means no grouped evidence was
recorded; an actually empty backend set can contribute SessionBackends 0/Confirmed.
The combined count and decision come from the same contributions as these rows.
Counts describe that event's boundary and are not summed across ledger rows.

Device summaries and successful close outcomes carry stable in-memory occurrence
identities. Unions count only new independent contributions, including partial
overlap. Scope annotations belong to individual contributions. SelectedTouch marks
its active backend's actual cleanup before caching it; an untransferred candidate's
cleanup has operation scope. Kernel conversion preserves those identities and
annotations through the original operation and cached Close. An acquisition
failure assigns all of its untransferred resources to operation scope.

The existing Nemu worker binds partial and complete reports about its owned resources
to one shared occurrence, including its paired session's poisoned-lock result. A
later complete summary expands that occurrence's known count, and any Unconfirmed
observation remains dominant. Capture acquisition and priming keep successful
cleanup outcomes, including the paired owner's cleanup after its view detached.
Clones, conversion, responses, worker joins and terminal caches retain contribution
identities. This metadata grants no close authority.

A failed terminal Close composition allocates one fresh lifecycle receipt before
the worker sends or returns it. An already recorded original operation keeps its
own receipt; the combined failure refers to it when available. Cause and stdio
receipts stay shared, so cached returns neither suppress the combined fact nor
duplicate its original causes. A confirmed Close records its combined rows in the
existing ResourceQuiescence fact. Host error conversion retains the full grouped
summary in its existing failure context.

Full typed events and Forensic readers expose both kinds of fact. The existing
public lifecycle-failure summary retains the categorical groups and counts while
clearing native and sensitive details. Public lifecycle-observed projections keep
their existing field selection; use the full event for ResourceQuiescence groups.
The new optional fields default to None and omit None on serialization, so new
readers retain the original meaning of old ledgers. Strict readers from before
this schema change reject events carrying the new fields. Producer, reader and
Tools therefore belong to the same deployed artifact; existing ledger history is
not rewritten.

Readonly, monitor and contained-task capture failures share this close path under
the instance admission mutex. They can reuse a current business lease only when
its existing close checks permit it. That lease remains with its original cleanup
owner. A dedicated close lease is released by the same Host cleanup implementation.
An instance scheduling pause closes the session through this path, without reusing a
lease, only for an instance outside the multi-Nemu gate (`scheduling-pause.md`, stage (c);
"Device session lifetime" below); its dedicated close lease is released with
`LeaseReleaseReason::InstancePaused`, which names no transfer, where the other callers
release with `HostShutdown`.
The dedicated preparation lease of the connection preparation phase (`runtime-fact-store.md`,
"Connection preparation phase") is released with `LeaseReleaseReason::ConnectionPrepared`,
which names no transfer either (Workflow #191 h2; `lease.released` carries no reason field).
The primary capture failure and any actual cleanup cause retain their existing
typed GlobalLedger representation.
A dedicated close lease is prepared as every resource-close lease is: an entry waiting in the
instance's queue that the routine gate lets through refuses it (`prepare_resource_close`:
`lease_transfer_not_safe`, Workflow #369 §5.1); on a device of a device group of several every
waiting entry is judged by the routine gate of the member that asks for the close lease, as for an
instance alone (Workflow #437 MAPP-1d keeps it so: judged by each entry's own member's gate, a
claim its member's gate holds would refuse nothing, the close lease would then be refused as a
queue ahead, `lease_busy`, which is no refusal by the queue, and the capture failure would end the
Runtime). #411 A52: a capture failure whose dedicated close
lease is refused so attempts no close and ends only its own work. The refusal is recorded once
(`runtime.failed` with lifecycle stage `runtime_lifecycle_session_close`, the instance, under the
failed work's links) and the capture failure is answered as every capture failure is. The host
goes on and the instance is not fenced: nothing is unconfirmed (Workflow #403 fences an
unconfirmed close). The session keeps its backends and must close: the waiting entry is granted
once the failed work lets the instance go, and its lease end closes the session under its lease,
or its preparation closes it first ("Device session lifetime" below; `runtime-fact-store.md`,
"Connection preparation phase"). Workflow #456 (Runtime 0.12.60): a close refused before it
began for a reason of the instance's own key fences that instance, as an unconfirmed close does
(Workflow #403): its dedicated close lease refused by the device's takeover cooldown
(`lease_cooldown`), by a queued claim the instance's routine gate holds back or a lease that holds
the device (`lease_busy`) or by a lapsed lease the device still holds (`lease_expired`), or the
close's write authority refused on a reused lease that lapsed (`lease_expired`). The refusal is
recorded once (as above, with the instance), the instance is fenced with the refusal as its
cause, and the capture failure is answered as every capture failure is; the Runtime goes on. The
session keeps its backends and must close: a lapsed lease's expiry closes it once that lease has
ended (below), a waiting entry at its lease end, and every preparation of the fenced instance
(its recovery ladder, the fence's recheck, a person's self-check or resume) before it opens.
Since Runtime 0.12.110 (Workflow #456) the capture failure of an instance that holds no lease of
its own (a keyless observation, a monitor probe) asks for no dedicated close lease: its session is
closed under the session close ahead (Workflow #437 MAPP-1c, above), which neither a waiting entry
(one the instance's pause holds back included) nor the takeover cooldown refuses and which hands
the device to no one, so only that capture fails, nothing is fenced and the next capture opens a
fresh session. Only a lease that holds the device (`lease_busy`) or a lapsed one it still holds
(`lease_expired`) refuses that close, and the refusal fences the instance as above; an instance
whose own lease holds the device closes under that lease, as before.
During shutdown, and for every other failure of this close (a record that cannot be appended, a
lock, an identifier, an invariant of the scheduler), the close keeps its fatality.

An earlier fatal does not skip other instances' permitted cleanup. A close attempted
under an otherwise invalid lease, an unresolved destructive step, or an unconfirmed native
close retains failure and owner protection; a close refused under an expired lease fences its
instance instead, at a lease's expiry, at a holder's own end of the lapsed lease, in a failed
input's clean-up, in the five closes under a held key of Workflow #475 and in the closes under a
held key of #503 HALT-1 (below), and after a capture failure (above). The end of an
expired lease attempts no close (Workflow #191 H): it keeps the session and forgets its input
frames, as for no session. A session that must close (it needs the close, its instance is
outside the multi-Nemu gate, or it is a member of a device group of several) is asked to close
under the lapsed lease, which `begin_resource_close` refuses (`lease_expired`) every time: the
lease sweep and an acquire that meets a due lease end only a lease whose time is over. A run's
lease that lapsed in its end phase is #411 A64's: the refused close fences the instance and
the session is closed once the lease has ended (`close_lapsed_run_session_guarded`). Not a lease
that had lapsed already when an end that is not the run's deadline began (LEASE-GONE fix round 1,
[runtime-config.md](runtime-config.md), "LEASE-GONE"): that end has its phase, but its closes are
a holder's own end's of a lapsed lease, Workflows #461 and #475 below. Workflow
#458 (Runtime 0.12.60) does the same for every other lease at its expiry (a client's, a Lab
session's, a direct run's outside its end phase, an operator's claim, the Runtime's own claims
and dedicated leases): the refusal is recorded once (it names the lease; its stage is the session
close), the instance is fenced with `lease_expired` as its cause, and the lease ends handing the
device to no one, an instance alone on its device as a member of several (fix round 1: handed on
to a claim of the same instance, the transfer's own close met the lapsed lease again and stopped
the Runtime). Once the lease has ended, still under the instance's admission guard, the session is
closed under the session close ahead (`close_expired_lease_session_guarded`), which no claim
waiting in the device's queue refuses; the claim that waited first, of the same instance or of
another member, is granted afterwards by the queue's own grant, so the device passes on only
after that close. A refusal of that close lease that is not fatal is recorded once and leaves
the session to a preparation of the fenced instance; a failed close is recorded, and an
unconfirmed one settled, by the close path. Only a preparation whose self-check passes lifts the
fence. During shutdown, and where no fence may take the instance, the lease end fails as before;
a failure of the Runtime itself in these paths (a record that cannot be appended, a poisoned
lock, the owner's journal) stays fatal. Workflow #461 (Runtime 0.12.66) does the same for two
paths that meet the lapsed lease before the lease sweep does. A holder's own end of its lapsed
lease, a client's connection that closes (`cleanup_connection`) or a backend failure's lease end,
asks the close under the lapsed lease and is refused the same way; and an input under way when
its lease lapses, which then fails, asks its clean-up's close under that lease
(`finish_input_failure`) and is refused the same way, before its own lease end is. Each refusal
is recorded once (it names the lease; its stage is the session close), the instance is fenced
with `lease_expired` as its cause, and the lease ends handing the device to no one; once it has
ended, still under the instance's admission guard, the session is closed under the session close
ahead (`close_expired_lease_session_guarded`), as above. The failed input answers its own failure
and retains no owner as unconfirmed: the close it owes is made after its lease ended, and while
the fence holds the owner's resources stay `in_use`. During shutdown, where no fence may take the
instance, and for a failure of the Runtime itself, these two paths keep their fatality as above
(the failed input's clean-up then records the failure, retains the owner as unconfirmed and
latches, as before, except for a failure of the ledger itself, such as the refusal's record that
cannot be appended: no record carries it, so the clean-up returns it unrecorded, before that
retention, and the request's boundary latches it with the owner not retained; Workflow #475, fix
round 2). Workflow #475
(Runtime 0.12.67) does the same for five closes made under a held key whose lease lapsed before
the lease sweep met it: a failed run's hand-over of its key to its admitted ladder
(`hand_off_to_ladder`, a run whose lease lapsed before its end began, which no end phase of #411
A64 covers); a pre-emption's hand-over of an idle or preempted lease, and its end of that lease
(`perform_transfer`, `promote_idle_preemption`, `transfer_preempted_while_guarded`); an
application command's preparation (`prepare_application_resources_result`); a backend switch's
close of the kept or the candidate session (`close_switch_session`); and a member switch's close
of the stopped member's session under the run's key (`stop_member_application`). Each close is
refused the same way; the refusal is recorded once, the instance whose session it is (the
stopped member's, in a member switch) is fenced with `lease_expired` as its cause, and the close
is owed under the lease. The key is handed to no one: the hand-over to the ladder or to the
preempting claim is not made, and the lease ends instead (a backend failure's end, a
pre-emption's end, the command's own clean-up, the switch's end of its key, the run's end or the
expiry), which closes every owed session under the session close ahead once it has ended, as
above; the ladder and the preempting claim then wait in the queue. Each caller answers its own
failure: the run its own, the application command and the member switch (`application_switch_failed`
at its step `stop`) the refusal, the backend switch `backend_switch_refused` with
`instance_fenced`. The refusal the close met is fatal as the close path builds it, so neither the
application command nor the member switch hands it on: each answers with a refusal of its own
that is not fatal, `lease_expired` naming the key's lease (at `prepare_application_resources`, at
`close_execution_session`), and so does a member switch's stop whose preparation met it. Each
session the key's end owes is closed so, except two: during shutdown the Host close's second pass
closes it, and a session whose instance's own key a holder took on is that holder's, whose lease
end or preparation closes it. A session owed for a member whose device a lease of another member
holds then (no path reaches it today) is not passed over: its close is tried, the session close
ahead refuses the held device (`lease_busy`), and that refusal is recorded once and leaves the
session to a preparation of the fenced member, as any refusal of that close does. #503 HALT-1
(Runtime 0.12.87; on 11-27 one instance's emulator start by its idle wake waited 970 s in its
preparation's opens, its key's lease lapsed, the close after the opens was refused, and the
refusal stopped the whole Runtime) does the same for the closes left out until then. A close that
a connection preparation makes under a held key (`prepare_connection_attempt` on the key of a
person's self-check, an emulator control, the recovery ladder, the emulator watch or a backend
switch's candidate and restored backends: the retained session's close before the opens, and the
close after a failed open or outside the multi-Nemu gate) is refused the same way; the refusal is
recorded once, the instance is fenced with `lease_expired` as its cause and the close is owed
under the key; the preparation then opens and closes nothing more and fails with a refusal of its
own, `lease_expired` at `close_prepared_instance_session` naming the key's lease, not fatal: its
self-check fails with that code, so no passing self-check lifts the fence, and its caller goes on
as after any failed preparation (an emulator control's start ends its hold, whose release the
lapsed key refuses, and its clean-up ends the key). An emulator control's close of the instance's
retained session under its own key before its provider step (`ready_control_phase`) is refused
the same way and handled the same way; the control fails with `lease_expired` at
`close_emulator_device_session`, not fatal, before its provider step. And an explicit release of
a held lease whose close meets the lapsed lease after the release was validated (`release_lease`,
`release_lease_to_claim`: the lease lapsed between the validation and the close) is handled the
same way; the release ends nothing and answers `lease_expired` at `close_execution_session`, not
fatal, as a release that met the lapse at its validation is refused; the holder's clean-up or the
sweep's expiry then ends the lease and makes the close. In each, the key's end, whichever it is,
makes the owed close under the session close ahead, as above. During shutdown, where no fence
may take the instance, and for a failure of the Runtime itself, these paths keep their fatality
as above. #411 A64's own
dedicated close lease, refused for any
reason that is not fatal (a waiting entry, the takeover cooldown, a queue ahead whose claim the
fenced instance's gate holds back), is recorded once and leaves the session to the waiting entry
or to a preparation of the fenced instance (fix round 1: before, a queue ahead reached the lease
sweep, whose fatal mark refuses a failure that is not fatal, and the sweep's thread ended with
nothing latched). The lease sweep's expiry step now stops the Runtime loudly on any error it
returns, as the sweep's other steps do (since fix round 2 every step of the tick does so). For a
member of a device group of several (Workflow #437 MAPP-1d) that end hands the key to no one,
and the session is closed under the session close ahead, still under the device's admission
guard, before any waiting claim is granted; an unconfirmed close there keeps its close lease,
as every dedicated close lease is kept then, for that lease's time to live only: the lease sweep
then ends it and hands the device to the next waiting member ([device-group.md](device-group.md),
"Release."). Final
Kernel shutdown aggregates cached
unconfirmed causes and retains any session whose close authority was not established;
it cannot retry that session through a local-only native close. The first native
close result remains stable.

If one instance remains unconfirmed, the same retained OwnerGuard handle still
records the retirement of other instances. Its overall Unconfirmed disposition
stays fixed and its OS lock remains retained after Host shutdown. Journal failures
continue to fail explicitly; a successful sibling close cannot clear that state.

Resource quiescence has the existing Runtime-owned resource boundary described in
`nemu-owned-resource-close.md`. SDK global state and a real-device recovery remain
outside CI's proof.

## Device session lifetime (Workflow #191 H)

An instance's device session belongs to the instance, not to a lease: once open it
stays open until an external command disconnects it (owner ruling 2026-09-29). There
is no idle timeout, and a pause is not a disconnect. A task terminal, an explicit
release, a cleanup (disconnect, expiry, backend failure, preemption, Host shutdown) and
a lease transfer keep the session and only forget its input frames: the kept session
drops its pending and committed input frame, so the next holder starts from its own
capture, exactly as after a close. Keeping a session writes no event; a later task
shows no `backend.open_observed` and the same `session_generation`.

A real close, with its unchanged `ResourceQuiescence` proof, happens only:

- on an external disconnect or reconnect command: emulator `stop`, `start` and
  `restart` (the control path closes first; after `start` / `restart` the preparation
  phase reopens and keeps the session, after `stop` nothing reopens it), `SelfCheckInstance`
  and an instance `ResumeScheduling` (the preparation phase closes the kept session and
  reopens it), and the Host close, whose second pass closes every remaining session
  under a dedicated close lease (its first pass ends the active leases, keeping their
  sessions, including a lease that has already expired);
- when the session itself must close: its worker stopped or retains its backends
  after a failure (an application-lifecycle failure, a lost geometry reply), a close
  is in progress, or an unconfirmed close result is cached; the lease end then closes
  it under that lease, still under the admission guard and before the release;
- on a capture or input failure, closed at once as before;
- for an instance outside the multi-Nemu gate: while two or more registered instances
  use Nemu (`nemu_ipc` or an automatic choice for capture or input), each of them
  closes its session at every lease end, preparation phase and instance pause exactly
  as before this change. Two Nemu sessions cannot stay open together; a registration
  without a device configuration (a fixture) keeps its session.

A lease end with a destructive step still in flight fails fatally
(`destructive_state_mismatch`, operation `end_lease_device_use`), except an expiry,
which the scheduler defers under the step. The Kernel closes one instance's session
outside its registry lock, so another instance's capture never waits for it; the
closing instance still counts as owning resources, and an operation on it meanwhile is
refused at once with the fatal `execution_session_close_in_progress` (the Host's
admission guard and the step checks make that unreachable). A Kernel close that meets
a close in progress reports that instance unconfirmed.

A contained task's first capture that fails with `capture_backend_operation_failed` on
a session kept from an earlier lease (no backend open in that capture) while the ADB
baseline probe answers is a stale idle session: it is closed as every capture failure
is, the task fails nonfatal (`CaptureFailed`, `task.failed` Warning) and the next
capture opens a new session. Since #411 A7 (Alice 2026-10-19) every capture failure of the
instance's own capture with confirmed disposal fails only its run, nonfatal, a newly opened
backend and a later capture included (`application-lifecycle.md`).

A kept session keeps the owner journal's `InUse` disposition across leases;
`ConfirmedClosed` is written when every instance is closed. That disposition gates no
frame retention: the frame cleaner calls no eviction admission (Workflow #375 R5d;
[ledger-store.md](ledger-store.md), "Frame cleaner"). A frame captured without a lease
(read-only observe, capture sequence, monitor) has no run; its entry closes when its
capture completes, and it is kept by its class like every frame
([ledger-store.md](ledger-store.md), "Frame classes"): a default frame until 1 day
after its ingestion time, a duplicate until it settles, a Lab or error frame moved
to its kept folder. It does not wait for the instance's next disconnect or
reconnect command.

## Input and application-lifecycle writes take a FencedWrite

Every device input and application-lifecycle write entry point requires the
Business witness that `begin_destructive_step` issued for the step:

- Device: the `InputBackend` write methods (`tap`, `tap_in_frame`, `long_tap`,
  `swipe`, `segmented_swipe`, `segmented_swipe_prepared`,
  `segmented_swipe_prepared_in_frame`, `key`, `text`, `reset`) take
  `&FencedWrite` as their leading parameter, as do the ADB write methods
  `shell_input_tap`, `shell_input_swipe`, `force_stop` and `launch_package` and
  the device helpers that drive writes (`replay_input_records`,
  `validate_maatouch`). `Adb::run` serves read-only commands and the
  open-phase commands below; a command with a device effect
  goes through `Adb::run_write(&FencedWrite, args)`. A backend treats the witness
  only as the type-level proof that a step was begun; validating its content
  belongs to the Scheduler. Wrappers pass the caller's witness through unchanged.
- Kernel: the session's input and application-lifecycle commands carry a
  required `Arc<FencedWrite>`, and the public `ExecutionKernel` and
  `ExecutionSession` input and `control_application` entry points take it. The
  Kernel neither issues nor copies a witness: the `Arc` only carries the Host's
  step across the session thread, which lends `&FencedWrite` to the device write
  and to `ExecutionBackendProvider::control_application`.
- Host: the two `begin_destructive_step` sites (input and application lifecycle)
  pass the witness they issued. Contained-task input and application effects
  reach the device only through those two sites. A failed
  `begin_destructive_step` reaches no write path. Workflow #398 RD-5b adds a
  third site for a handset's screen check (the start gate of a package run and
  the keepalive before an input, [application-lifecycle.md](application-lifecycle.md)):
  its two device-effect commands (`input keyevent KEYCODE_WAKEUP`,
  `wm dismiss-keyguard`) go through `Adb::run_write` under the Business witness
  it issued on the run's lease, and the step is finished right after the check.

Boundary of this step: connection-time writes of backend opening (`connect`,
`push`, `chmod`, `forward`, `shell_spawn`) and the link watch's `reconnect` stay
under the existing open-phase authority. `Adb::reconnect` (`adb -s <serial>
reconnect`, Workflow #398 RD-2) is a host-side transport kick that sends nothing
to the device, issued only by the link watch while the handset is `offline`
(model-398 §4.3). Read-only operations (capture, `dumpsys`, `wm size`, version probes,
foreground observation) take no witness; the close side is unchanged and keeps
`DeviceCloseAuthority`. Host position-only checks remain only on non-write paths
(below). Witness semantics, the Scheduler's issue and consume, wire formats and
the ledger's `input.committed` sequence are unchanged.

Source guards pin the table: the production callers of `issue_fenced_write` are
exactly `SeedScheduler::begin_destructive_step`, which mints Business, and
`SeedScheduler::begin_resource_close`, which mints ResourceClose. In `crates/device`
and `crates/execution-kernel`, every `InputBackend` method other than its
read-only accessors and closes, every public `Adb` method other than its
read-only and open-phase commands, and every Kernel `input*` /
`control_application*` entry takes a `FencedWrite` parameter; `close_once`,
`close_with_authority`, `close_with_input_check` and every public function
calling one take a `DeviceCloseAuthority` parameter unless they pass only
`DeviceCloseAuthority::LocalOnly`.

### Lab port and the lease field

Lab reaches input only through `SemanticInputExecutor`. Inside `crates/lab`, only
its implementations call the `LabInputPort` write methods; an env-detection touch
step goes through the factory-backed implementation, which opens one port for
the action and closes it before returning. `crates/lab` names no device input
backend (`InputBackend`, `Adb` or a touch backend). A source guard pins both.

`InputBackendRequest.lease` carries a lease the caller already holds. With
`Some`, the ActingLab Runtime port submits each input under that lease and
acquires, renews and releases none: the holder does, and the port reports
`lease_held`. With `None`, the port acquires its own lease through
`RuntimeInputProxy` as before. A lease belongs to the Runtime connection that
holds it; the Runtime refuses one presented on another connection with its
existing lease denial. In both cases Lab holds no witness: the Runtime validates
the lease and mints the `FencedWrite` for each input. Offline and fixture paths
are unchanged.

### Position validation remains only on non-write paths

Host lease validation by position (`validate_write` without a witness) remains
only where it admits a request before any witness exists:
`HostShared::validated_instance`, used by lease renewal and release, input and
application admission, contained-task admission and the Lab-operation capture
fences. It authorizes no device write. The Nemu input check validates only the
step's witness (`validate_destructive_step`); its former second `validate_write`
on the same token repeated that validation and is removed. The Scheduler's own
`validate_write` inside `begin_destructive_step` remains the Business mint's
admission. The ledger event sequence is unchanged.

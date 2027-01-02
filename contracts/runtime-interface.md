# Runtime interface

Workflow #389 (unified interface). One door takes every request to actingd. Behind it
are the general interface, which normal operation needs and which three counters (CLI,
MCP, UI) reach, and the Lab, a debugging module that is not installed by default and
has two independent options. This document is the contract that slices U-1 to U-6
implement; a behaviour described here exists in the Runtime only from the slice named
for it.

Source: the frozen model v2.2.3 (Workflow `rd-1009/perm/model-unified-interface.md`),
with its §14.2 correction (writing resource targets and instance facts is general) and
its §14.3 correction (Workflow #336, option 丙, M-PKG v1.1 §5.1: task packages have no
content digest). Where the model's body and §14.2 differ, this document follows §14.2.
Alice decided M-PKG D10 on 2026-10-12: an unload stops the manual runs of the same
`package_id`.

**Since Workflow #434** ([lab-two-entries.md](lab-two-entries.md) §11, "What this replaces, and
from when"): the three counters, `via`, the Lab options' gate and the origin gates are replaced
by [lab-two-entries.md](lab-two-entries.md) sections 2 and 3 (LAB-6), and the plans U-3 to U-6
and the upgrade state are not built. The clean mapping's counters of actingctl and of its MCP
server ("actingctl (counter `cli`; a record up to LAB-7)", "MCP (counter `mcp`; a record up to
LAB-7)" below) record what those programs
sent: Workflow #434 LAB-7 (0.12.168) deleted both, and the Lab's rows
([lab-operations.json](lab-operations.json), each with the requests it sends) serve their
commands and tools on the command line and through the Lab's MCP server.

| Slice | Release | What it brings |
|---|---|---|
| U-1 | v0.12.0 | the classification `RuntimeOperation::interface_class()` and `fact_key_family()`; the `LabOption` enum; the wire shapes of the new request kinds; the owner-journal reader accepts the upgrade-state marker (`owner-journal.md`). No behaviour changes |
| U-2 | v0.12.0 | channel binding that marks and never refuses; the two Lab options read and reported, never enforced; actinglab's envelopes become Lab; actingd's own two connections become in-process calls |
| U-3 | v0.12.x | Lab commands and the clean mapping; pack load and unload; MCP tiers retired |
| U-4 | v0.12.x, same Runtime release as U-3 | the upgrade state; the watchdog row; install-control 2 |
| U-5 | next UI release | the installer's Lab page and its transaction; acsetup speaks install-control 2 |
| U-6 | first paired Runtime and UI release, after #383 AO-4 | the gate closes: refusals by channel and by option; the origin gates leave the contract (they left with Workflow #434 LAB-6S1b, 0.12.58) |

## Words

- **Door**: actingd's request entry (`crates/runtime-host/src/host/requests.rs`), one
  loopback TCP pipe for every client.
- **Counter**: one of the three entries of the general interface: `cli`, `mcp` and `ui`
  (acui). Since Workflow #434 LAB-7 (0.12.168) no program of this repository binds `cli` or
  `mcp`: actingctl and `actingctl mcp-serve`, which did, are deleted.
- **Lab channel**: the channel `lab`, bound by actinglab and by whatever forwards to it.
- **Channel** (`RuntimeChannel`): the identity a connection binds once: `cli`, `mcp`,
  `ui` or `lab`.
- **via** (`ChannelVia`): on the Lab channel only, the counter that forwarded the work
  to actinglab: `mcp` or `ui`.
- **Option one, authoring** (`lab_module_authoring`) and **option two, debugging**
  (`lab_module_debugging`): the two Lab options (`LabOption`: `authoring`,
  `debugging`; section Lab options).
- **Block**: where a request kind belongs: handshake, general, option one, option two,
  retired or compat.
- **Class**: read, instruction or operation. It explains a kind; only the block
  decides whether the gate takes it.
- **G14**: the ledger's request write boundary (#383): every write request is copied as
  `command.received`, `command.validated` or `command.rejected`.

## The gate

- Position: in `process_request_observed`, after `request.validate()` and before
  `begin_request`.
- Duties, nothing else:
  1. know the connection's channel;
  2. look up the request kind's block (section Blocks), and the two Lab options, and
     decide whether this channel takes it (section Lab options, The gate's decision);
  3. tag the request with its channel (and `via`) and hand it to its existing handler.
- The channel decision is made at the gate only, never in `RuntimeRequest::validate()`.
  The host builds `(Agent, Adapter)` lease requests itself and validates them
  (`policy_dispatch.rs`, `events.rs`); internal requests do not pass the gate.
  `validate()` keeps the shape and content checks only: Workflow #434 LAB-6S1b (0.12.58;
  [lab-two-entries.md](lab-two-entries.md) §2.4) deleted the origin gates that were in it, and
  the one envelope rule left is `valid_client_origin` (section Outcome codes, "Retired later").
- Everything behind the gate stays as it is, including the C4 source check and frame
  pinning.
- Since Workflow #434 LAB-6S3 (0.12.58) the gate refuses on one channel only: on `ui`, the UI
  list of [lab-two-entries.md](lab-two-entries.md) §3 (`actingcommand_contract::ui_allows`) and,
  for a `ConfigureSettings`, the console's tiers (its §2.3 step 5; `runtime-host`'s `ui_gate`), at
  this position, before any work of the request begins. Every other channel, and a connection not
  bound, passes as before.
- Not requests, never at the gate, whether or not the Lab is installed: the Runtime's
  own policy dispatch, recovery ladder (emulator restart included), startup packages,
  emulator autostart, monitor capture and recovery, performance pacing, host shutdown
  handling, the upgrade state's own drain and close, and the stopping of runs when a
  package is unloaded.

## Channels

### Binding

1. A connection's identity is the counter or the Lab channel it came through. There
   are four values: `cli`, `mcp`, `ui`, `lab`. Nothing records a person, an agent or a
   script, and there is no "undeclared" value.
2. A connection binds once, at open: the handshake is `Health` (owner epoch check)
   followed by `BindChannel{channel, via?, initiator?}` (`initiator` from Workflow #434
   LAB-6S1a, rule 9). Every request on the connection then carries that channel.
   - The runtime client opens TCP connections in three places: `connect`,
     `reconnect_in_owner_epoch` (the fallback of `send_or_dropped`) and
     `recover_contained_task_timeout`. All three call one internal handshake function,
     so a reconnect keeps the channel.
3. The channel is never inferred from a request: neither from its envelope (actor,
   source) nor from its kind. A `(Lab, Lab)` envelope on a `cli` connection is a `cli`
   request.
4. A second `BindChannel` on one connection is refused with `channel_binding_exists`.
5. From U-6, a connection that has not bound is refused everything but the handshake
   with `channel_binding_missing`, in the receipt only, never in the ledger.
6. Each frontend hard-codes its channel, and its user cannot change it: acui `ui`; the Lab's
   programs (actinglab, actinglab-mcp, actingwatch, the frontends of this repository) `lab`,
   each with its word ([lab-two-entries.md](lab-two-entries.md) §4.2). Until Workflow #434 LAB-7
   (Runtime 0.12.168) actingctl bound `cli` and `actingctl mcp-serve` `mcp` (from LAB-6S2-B2,
   0.12.59, both `lab` with `Lab-CLI` and `Lab-MCP`, keeping the envelope each sent on 0.12.58,
   recorded and answered on `cli` and `mcp` by rule 9), and acsetup reached the Runtime through
   actingctl child processes. LAB-7 deleted actingctl and its MCP server: a build of LAB-7
   carries no `actingctl.exe` for acsetup to run; its replacement is the console's (on
   actinglab).
7. `via` exists only on the Lab channel and only a forwarding counter sets it: MCP's
   option tools start actinglab with `--via mcp`; a future UI Lab frontend that forwards
   to actinglab passes `--via ui`. actinglab puts it into `BindChannel{lab, via}`.
   actinglab run directly from a shell has no `via`.
8. `BindChannel` is its own request kind, not a field of `Health`: `Health` is what the
   watchdog and every reconnect use to check the owner epoch, and a new client must
   still be able to check the epoch on an old actingd.
9. From Workflow #434 LAB-6S1a (`runtime-client` 8; [lab-two-entries.md](lab-two-entries.md)
   §2.2, §4.1) a `lab` connection may declare its initiator: `initiator`, one of the five Lab
   words (`Lab-CLI`, `Lab-MCP`, `Lab-制包`, `Lab-救急`, `Lab-看门狗`), on the Lab channel only and
   never with `via`. An initiator on another channel, with `via`, the word `UI` or a word
   outside the list is refused `invalid_bind_channel` and the connection stays unbound. The
   answer is `ChannelBound{channel, via?, initiator?}`, which echoes the word, and every receipt
   of the connection carries `initiator` beside `channel`; the runtime client requires the echo
   of both (`runtime_result_unexpected` otherwise). From Workflow #434 LAB-6S2-M (Runtime
   0.12.59) until LAB-6S2-E, on such a connection the Runtime records each request with the
   channel that program's binding had on 0.12.58, by the word and the envelope's source, and a
   request whose envelope's source is not `Lab` is receipted with that channel (`cli`, or `mcp`
   under `Lab-MCP`) and without `initiator` ([lab-two-entries.md](lab-two-entries.md) §2.4, the
   map M; §4.3, the receipt rule R), except the answer to `BindChannel` itself, which carries
   `lab` and the word whatever the envelope (the first binding's and a refused second one's);
   the connection's binding itself is unchanged. A connection that declares no word, the
   console's `ui` among them, binds, is answered and reads its receipts byte for byte as before
   (a `ui` connection's initiator `UI` is implied by its channel and never written). Nothing
   records the word, and no status read reports it.

The Runtime keeps a connection-to-channel (and `via`, and from LAB-6S1a the initiator) table in
memory only; an entry leaves when its connection closes. It replaced the `governance_connections` set, which Workflow #434 LAB-6S4a (0.12.63) deleted with the identity card.
The table is not part of any status read and no connection count is reported:
`RuntimeControlPlaneStatus` denies unknown fields, and which channel sent a request is
visible in its receipt and its G14 record.

### Old Runtimes

An actingd older than U-2 fails to decode `BindChannel` and drops the connection without
a receipt (and records one connection failure in its own ledger). The client sends
`BindChannel` through `send_or_dropped`; when the connection is dropped it reconnects
once, checks the owner epoch again, goes on unbound and reports one line
`client_channel_unsupported` (stderr, or the MCP warnings) once per process. Later
reconnects of that client (one `RuntimeClient`, with its clones and the interactions it
begins) send no `BindChannel`; another client the same process connects sends it again and
is dropped once more. `runtime-info.json` carries no interface
revision, so the client cannot ask first. This happens only when root Tools are newer
than the slot's actingd, for example after a slot rollback. In the same way an actingd before
Workflow #434 LAB-6S1a cannot decode a `BindChannel` that names an initiator (the request
denies unknown members) and drops the connection: such a client goes on unbound. No client
declared a word before a Runtime of LAB-6S1a (0.12.58) was built; since Workflow #434 LAB-6S2-B1
and LAB-6S2-B2 (0.12.59) the programs of the Runtime repository declare one (but the `lab`
bindings without a word LAB-6S2-B1 keeps), so a program of that build that meets an actingd
before LAB-6S1a (`actingctl install` of the new build during a deploy over it, root Tools newer
than the slot) is dropped once per connection, the actingd recording that connection failure,
and goes on unbound, bound by its first request's envelope as that actingd binds it.

### Transition: v0.12.0 to U-6

v0.12.0 ships the Runtime only; the console still uses the runtime client pinned at
`484bdc14`, which never sends `BindChannel`. Until U-6, an unbound connection is bound
at its first request from that request's envelope source: `Ui` → `ui`, `Lab` → `lab`,
`Cli` and `Adapter` → `cli`. The recorded value is still one of the four. U-6 deletes
this rule; from then on an unbound connection is refused (`channel_binding_missing`).
The rule is not a configuration switch.

### Envelope

- Until U-6 each frontend fills the envelope (actor, source) as today; the C4 check,
  frame pinning, debug-run attachment and the offset projection's `origin` read it. A
  channel is not a source value (#338 Q2 holds).
- From U-6 the envelope is a fixed function of the channel, and the runtime client is
  the one place that guarantees it: its configuration is built from a channel only.
  `cli` → `(Cli, Cli)`; `mcp` → `(Cli, Cli)` (MCP is a clean mapping of the CLI, so the
  same request has the same envelope); `ui` → `(User, Ui)` (both console connections);
  `lab` → `(Lab, Lab)`. The Runtime never rewrites an envelope; a request whose
  envelope does not match its channel is judged by its channel.
- The actor is then a legacy field and expresses no identity.
- actinglab's three `(Cli, Cli)` connections (the input proxy behind tap, swipe,
  long-tap, key, text, `touch-probe`, `session recover` and the stream's input
  forwarding; and `session app`, twice) bind `lab` and send `(Lab, Lab)` from U-2. They
  carry Input, lease and ApplicationLifecycle requests, which pin no frame by envelope,
  so frame retention does not change for them.
- A manual run (RunContainedTask) pins its frames by envelope: once `task-run` and
  `ac_run_pack` move to actinglab `run start` (U-3), their frames are pinned `Lab` and
  kept in `kept\` like every Lab frame (Alice 10-10 12:3x item 7).

### actingd's own connections

Today actingd connects to itself twice: at start, as `(User, Ui)` with an identity
card, to transcribe the approvals written in its configuration; and as
`(Agent, Adapter)` for the policy driver's queries and subscription. U-2 turns both into
in-process calls:

- The approval transcription calls the host's approval write directly and is recorded
  through #383 G15. The ledger provenance of an approval record stays
  `(Governance, User, Ui)`: the approval projection is replayed before every approval
  write and at every start, and a record of another provenance is a fatal
  `approval_projection_origin_invalid`. The catalog transition still comes before the
  approvals.
- The policy driver reads the host directly (it no longer subscribes after #383 AO-7).

External requests then come only through the three counters and the Lab channel.

### Lifecycle control

`BindChannel`, `UpgradeState` and `UpgradeStateStatus` are lifecycle control, like
`Health` and `InstallTransition` today: the Runtime takes them while draining, while
held and while preparing. Otherwise a held new Runtime could not even bind a channel.
Workflow #434 LAB-6S4a (0.12.63) deletes `InstallTransition`, `UpgradeState` and `UpgradeStateStatus` (the last two
never answered more than `not_implemented`), and with them the drain and the held start; a
Runtime that stops still takes the lifecycle control kinds that remain (`Health`,
`BindChannel`, `RequestShutdown`, and the reads `RuntimeFactSnapshot`, `QueryEvents`,
`ReadMaterial`, since 0.12.179 `QueryRuns` and, since 0.12.206 (Workflow #285), `ReclaimedRuns`, which
is asked right after a run is read).

### A shutdown request that finds work in flight

Workflow #503 SD-1 (0.12.83; `contracts/v012-register.md` §1.525). `RequestShutdown` is decided
under the lifecycle admission, in one order:

1. A target that is not this Runtime's: `runtime_shutdown_denied`, Runtime error code
   `runtime_owner_mismatch`. A Runtime that already stops: `runtime_shutdown_denied`,
   `runtime_unavailable`.
2. What refuses it at once, the first that holds, each `runtime_shutdown_denied` with
   `runtime_busy` and the word `shutdown_obstacle`: the start still prepares
   (`start_preparing`); a lease is held (`lease`); an entry waits that no scheduling pause holds
   (`waiting_entry`); a client whose contained run ended cancelled has not reset its instance yet
   (`client_reset`); a policy run an instance worker holds (`policy_run`); lifecycle work of the
   requesting thread itself (`requesting_thread_work`). None of them opens a settling window, nor
   does `work_outlived_window` (below).
3. Lifecycle work in flight on other threads alone (a policy cycle, a tick of the performance
   thread, the lease sweep, a reply still being written): the request lets it end, at most 2 s
   (its settle), with the admission still held between that end and the decision. Work that
   ended: the shutdown is accepted. Work still in flight: the Runtime opens a **settling window**
   and answers `runtime_shutdown_settling` (Error) with `retry_after_ms` 1000, its Runtime error
   code `runtime_busy`; the request's `runtime.lifecycle_observed` record keeps the decision
   `busy`.

The settling window is memory only and lasts 15 000 ms on the Runtime clock from the answer that
opened it; an answer `runtime_shutdown_settling` given while it is open opens it again from that
answer, never past 75 000 ms from the window's first opening (fix round 1: the installer's asks
stop within `install.stop.shutdown_wait_ms`, 60 s as shipped, of the first, with one window of
room). A request kept busy by work in flight on other threads alone after the window ended, at its
own end or at that bound, and before a policy cycle has begun since, is refused at once,
`runtime_shutdown_denied` with `runtime_busy` and `shutdown_obstacle` `work_outlived_window`, and
opens nothing; once a policy cycle has begun, a window may open again. While it is open:

| Held back | Admitted as before |
|---|---|
| A new policy cycle: `begin_policy_work` gives none, so a trigger the policy driver holds waits in `wait_policy_work` and runs once the window ended | A client's request, a lease's renewal and release, a contained run, an instance worker's run and its settlement, a host claim |
| A new tick of the performance thread (its sample, its frame cleaner's round, the seal of the runtime facts) | Cleanup, a closed connection's and a refused run's |
| The frame cleaner's round of a tick already running gives way at its next stop check, its pass kept for a later round; a pass start that gives way while it hands over its listing does not begin, and the next pass starts only after the cleaner's interval (ten minutes), as one the stop ended; a statement in progress runs to its end | The lease sweep |
| | A policy cycle or a tick already running ends as it would |

A request admitted inside the window that takes a lease or starts a run makes the next shutdown
request refused at once, as it would be without a window. The window ends by itself at its end or
at its bound (the first cycle or tick that may begin after it sees it ended), and at once when a
shutdown is accepted: nothing it held back stays held, and a Runtime asked once and never again
runs on as if it had not been asked. The settle and the decision read one order: the request
waits its 2 s exactly while work in flight on other threads alone keeps it busy. The window and its answer are the Runtime's own, set by nothing but a
shutdown request of its own target.

A client reads `runtime_busy` as before: the receipt's Runtime error code is unchanged, and
`retry_after_ms` is the error projection's existing member. The Lab's install close step asks
again after `retry_after_ms` within its `install.stop.shutdown_wait_ms`
([install-cli.md](install-cli.md), "The close"); every other client asks once, as before. No
declared interface range moves.

### Who asked for an accepted shutdown

An accepted `RequestShutdown` is also one daemon line, `runtime_shutdown_accepted` (Info), so that
a stopped Runtime whose ledger cannot be read still names the request in its log. It is made once
per accepted request, after the request's `runtime.lifecycle_observed` record (`shutdown_request`,
decision `accepted`) is written and before the stop is raised, and it goes out as a report line
(actingd writes those while it runs and once more before its terminal outcome), so it always comes
before `runtime_stopped`, which does not change. Its values:

| Value | What | Words |
|---|---|---|
| `source` | the request envelope's source, as the client sent it | vocabulary `event_source` |
| `actor` | the request envelope's actor, as the client sent it | vocabulary `event_actor` |
| `channel` | the channel the door tagged the request with, the one its command records name; absent for a request that passed no door | vocabulary `channel` |
| `via` | the counter that forwarded the request, only where that binding names one | vocabulary `channel_via` |
| `request_id` | the request's id | — |
| `at_unix_ms` | the time of the request's record, the same number | — |

The line carries no other text. A refused request (`runtime_shutdown_denied`,
`runtime_shutdown_settling`) makes no line; its record says it. A page asked `with_lifecycle_phase`
(`runtime-client` 26; [global-ledger-query.md](global-ledger-query.md)) shows that record's
decision publicly, `lifecycle_phase` `{kind: shutdown_request, decision}` with `busy`,
`owner_mismatch` or `already_stopping` (`accepted` for an accepted one); the refusal's code itself
is only in the receipt. A line that cannot be handed over
never holds the stop back: the daemon log says so as it says a skipped step. No interface range
moves.

Once the Runtime is formally closed, the watchdog's `status` (and so the Lab's `alive`) reads the
last such line of the closed owner's own log into `last_shutdown`, with the owner's recorded close
as `completed_at_unix_ms` ([runtime-watchdog.md](runtime-watchdog.md), "Exit codes").

## Blocks

### Criteria

A kind's block depends on its channel and its kind only (for PublishFact and
PublishFacts, on its key family too, section Instance fact key families). The table is
static and exhaustive over `RuntimeOperation`: no content, no heuristics.

- **General interface: what normal operation needs.** All three counters take it,
  whether or not the Lab is installed.
  - Reads: every query (status, ledger, frames, instance discovery, resource targets).
    A read may record an observation (a capture) or write a copy (material export).
    A successful instance discovery appends no observation record (Workflow #383
    AO-4q); only G14 copies its request.
  - Instructions: a decision or setting handed to the Runtime, which does the work
    itself: pause and resume, monitor settings, whether a package is scheduled for a
    period, the priority offset, instance facts and resource targets, request shutdown,
    and the upgrade state (for upgrades only). Workflow #429 R-0 (section Workbench
    request kinds): running a task bound to the instance now, stopping the instance's
    run, and what acts only on what is bound to the instance: emulator start, stop and
    restart, the self-check, and the assigned application's start and stop.
  - Approvals stay in the configuration; they are not requests.
- **Lab: the debugging module.** It takes the kinds its two options open:
  - option one, authoring: the agent planning session and the package tools
    (recording, binding draft, the Lab observation page's capture, artifact
    recognition, signature matching, package check, evidence export) and the
    resource-authoring event;
  - option two, debugging: what only the Runtime itself could otherwise do: tap and
    input, manual runs of a package named by its path, stopping a run with the client's
    own reset, reset, pack load and unload, Lab operations, releasing a frame pin and
    clearing kept frames, registering and retiring diagnostic signatures, debug events.
    (Application start and stop, emulator control and the self-check were here until
    Workflow #429 R-0 moved them to the general interface.)
  - The Lab channel also takes general reads (actinglab reads status, events and
    receipts). It takes no general instruction: the counters are their only entry.
- **Handshake**: `Health` and `BindChannel`, on any connection and any channel, before
  or after binding, whether or not the Lab is installed.
- Capture is the one kind on both sides: ObserveReadonly and CaptureSequence are general
  reads on every channel. From a counter they pin `Explicit`; from the Lab channel they
  pin `Lab` and attach to the debug run, as today. That is retention, not permission.

### The 60 request kinds

Column G14: whether #383's request boundary copies the request (after AO-4). "no" means
a pure query that writes nothing. A refused request is copied exactly when an accepted
one would be (section Records).

**Handshake (2)**

| Kind | Block | Class | Sent by | G14 |
|---|---|---|---|---|
| Health | handshake | — | every connection; the watchdog connects and sends only this | no |
| DeclareGovernanceIdentity | handshake, retired at U-6; deleted by Workflow #434 LAB-6S4a (0.12.63) | — | replaced by `BindChannel`; accepted from old clients until U-6 | no (today it writes `governance.identity_declared`; not after U-6) |

**General reads (11)**

| Kind | Block | Class | Sent by | G14 |
|---|---|---|---|---|
| Status, MonitorStatus, RuntimeFactSnapshot, ProjectInterface, QueryEvents, SubscribeEvents, ReadMaterial, ResourceTargetView | general | read (`Status` takes four independent booleans, omitted when false: `with_pending_move` asks for `emulator_host.pending_move` (revision 25); `with_pause_expiry` asks for instance pause deadlines on `ui` (revision 49; [scheduling-pause.md](scheduling-pause.md), "Status"); `with_handset_bindings` asks for [effective handset bindings](#effective-handset-bindings) (revision 50); `with_standby` asks how each instance's standby stands (revision 53; [runtime-config.md](runtime-config.md), "Reading the standby state"). Send each only to a Runtime declaring its revision. With none, the request is revision 24's. FACT-PREFIX, `runtime-client` 27: `RuntimeFactSnapshot` takes the optional `key_prefixes`, which keeps the records whose key starts with one of them and adds `records_total` to the answer, its header and `config_version` the whole read's; absent, the request is revision 26's, [runtime-fact-store.md](runtime-fact-store.md), "Read operation") | cli, mcp, ui; the Lab channel too | no (a failed ReadMaterial is recorded as today) |
| ObserveReadonly, CaptureSequence | general | read (frames) | cli `observe`, `stream`; mcp `ac_observe`, `ac_stream` (new); both pin `Explicit`. Lab channel: actinglab's capture commands and `runtime observe`, pinned `Lab` | yes |
| DiscoverInstances | general | read (instance discovery) | cli `emulator discover` (and acsetup's instance step); mcp `ac_emulator_discover` (new); ui instance discovery | yes (the request only; a successful discovery appends no observation record, Workflow #383 AO-4q) |

**A subscriber that falls behind** (#419 SUB-LAG-1, register §1.261, since 0.12.37). A
`SubscribeEvents` request reads one bounded batch through a ledger subscription whose live
queue is bounded ([ledger-store](ledger-store.md), "Reads, projections and subscriptions").
When more events are committed than that queue holds before the request has read them, the
subscription ends and the request is answered `failed`, not fatal:

- the top code is `subscription_lagged` (operation `receive_runtime_subscription`), with
  `runtime_code` `runtime_unavailable`, `host_halted` false, `ledger_sequence` (the event
  the queue could not take) and `resume_after_sequence`;
- `resume_after_sequence` is the cursor to subscribe again from: the sequence before the
  first event the request had gathered, which it does not answer, or, when it had gathered
  none, the last sequence its subscription had read (events its query filtered out count as
  read). Every event after it comes again; none is lost. A failed receipt keeps
  `resume_after_sequence` in codes mode, as it keeps `host_halted`, so the console reads it
  too;
- nothing latches: the ledger writer, every other subscription, every other request and the
  Runtime go on, and the client sends `SubscribeEvents` again with
  `after_sequence = resume_after_sequence`.

Any other end of a subscription keeps its handling: a timeout answers the batch with what it
gathered, and a writer failure is still fatal and stops the Runtime. The typed client (`runtime-client`)
returns the failure without latching its connection; `actinglab lab watch` reports it and
ends that call; actingctl and MCP read events by `QueryEvents` pages and hold no
subscription.

**A batch larger than one frame** (#503 FACT-P, register §1.563, since 0.12.105; no revision
moves). A `SubscribeEvents` batch counts its events (`max_events`) and, before its receipt is
written, its bytes: a batch whose receipt, encoded as its connection writes it, would pass the
frame is cut there, through its own cursor. It keeps its first events, as many as keep the
receipt within the frame, and its `next_cursor` is the sequence before the first event it leaves
out, so the next request from that cursor reads that event first: no event is lost at the cut and
none is answered twice. `timed_out` stays false and no member is added. A batch that fits the frame
is answered byte for byte as before. The cut batch is measured once more before it is written (fix
round 1); one that still passed the frame would be answered as any read past the frame (below),
never by an ended connection. A batch whose first event alone passes the frame is answered as any
read past the frame, its refusal naming that event's sequence (`ledger_sequence`, under the same
code); a narrower query or a profile without payloads reads past it, and a subscriber that skips
it subscribes again with `after_sequence` at that sequence.

**An answer larger than one frame** (#503 FACT-P, register §1.563, since 0.12.105; no revision
moves: a code is a string to every client). Every receipt is encoded once, before anything is
written. Before FACT-P a receipt whose body passed the frame failed the frame write: the
connection ended without a receipt, one connection failure was recorded, and a client that reads
through its unsupported-kind check reported `runtime_operation_unsupported`, which was false. Now
a read that changes nothing (class read, no G14 copy) whose answer passes the frame is answered
Denied `runtime_read_too_large_for_frame` (`actual_bytes` the answer's bytes as written,
`limit_bytes` the frame's), with no result, and the connection goes on; the reads that measure
their own answer keep their codes (`instance_fact_snapshot_too_large_for_frame`,
`runtime_fact_snapshot_too_large_for_frame`, `runtime_schedule_explanation_too_large_for_frame`,
`runtime_fact_refresh_status_too_large_for_frame`). Nothing is recorded and nothing is changed. An
instruction's or a recorded read's receipt is never replaced, since its effect or its record
happened: past the frame it ends the connection as before. To read less: the instance fact read's
`key_prefix` or `page`, an event page's cursor (`QueryEvents`), a part and a cursor of
`GoalPageView`, a narrower query or a profile without payloads for a subscription.

**General instructions (12)**

| Kind | Block | Class | Sent by | G14 |
|---|---|---|---|---|
| ApplicationLifecycle | general (Workflow #429 R-0; option two before) | instruction (the assigned application's start and stop) | ui (the workbench's "restart the game"); the senders of today (actinglab `session app`, mcp `ac_app`) keep sending it | yes |
| ControlEmulatorInstance | general (Workflow #429 R-0; option two before) | instruction (emulator start, stop, restart) | ui (the workbench); the senders of today (the Lab's `emu start`, `emu stop` and `emu restart`, on the command line and through MCP, and actinglab's own commands) keep sending it. Its origin gate (User+Ui, Cli+Cli) stayed until Workflow #434 LAB-6S1b deleted it | yes |
| SelfCheckInstance | general (Workflow #429 R-0; option two before) | instruction (self-check). Since 0.12.200 (`runtime-client` 46): `accept_name`, a person's word that the emulator under the instance's number is its own under this name ([provider-startup.md](provider-startup.md), "The emulator under a number"): on the check's key the Runtime reads the name the emulator has now; the same to the letter, it is recorded as bound, a hold for `emulator_name_mismatch` ends and the check goes on; any other, or none read, refuses the request `emulator_name_not_accepted` (Denied; the name read in `instances`), nothing changed or checked. A returned check confirms the name was taken even if the check fails (e.g. the emulator is stopped); the Lab reports `name_accepted: true` then. No installer command and no resume sends it | ui (the workbench's check); the senders of today (the Lab's `emu selfcheck`, actinglab's own commands) keep sending it. Its origin gate (User+Ui, Cli+Cli) stayed until Workflow #434 LAB-6S1b deleted it | yes |
| PauseScheduling, ResumeScheduling | general | instruction. #480 PG-2c (0.12.73, `runtime-client` 12; [scheduling-pause.md](scheduling-pause.md), "Two modes"): `PauseScheduling.pause_mode`, `stand` (a person's pause, also when absent) or `quiet_or_lift` (a tool's hold); a completed instance pause may carry `scheduling_pause_standing`, `scheduling_pause_kept_at_shutdown` or `scheduling_pause_lifted_by_resume` as its success code's cause (`RuntimeClient::pause_scheduling_as` returns it); the status members `InstancePauseState.pause_mode` and `.in_the_way` are declared and not answered by 0.12.73 or 0.12.74; #480 PG-2e (0.12.75, `runtime-client` [12, 12]): every instance pause of the status answers `pause_mode` and, before `released`, `in_the_way` ([scheduling-pause.md](scheduling-pause.md), "Status"); #479 PERSON fix round 1 (0.12.116, `runtime-client` 19): `ResumeScheduling.person_dealt_with`, a person's word that ends an instance's wait for a person, absent when `false` (a request without it is revision 18's; [scheduling-pause.md](scheduling-pause.md), "Resume"); HOLD-WAIT (`runtime-client` 24): `PauseScheduling.drain_timeout_ms` `1_000..=3_600_000` (the bounds of `install.stop.drain_timeout_ms`), and a `quiet_or_lift` pause asks no run to stop: a run still in flight at the end of its caller's time fails it `scheduling_pause_drain_incomplete` (`count`) and goes on; the words and members are revision 12's | cli `pause`, `resume` (`--dealt-with`); mcp `ac_pause`, `ac_resume` (`stand`); the rescue module's holds and the recording's hold (`quiet_or_lift`); ui later | yes |
| ConfigureMonitor, ClearMonitor | general | instruction (monitor settings, `recovery_enabled` included) | cli `monitor-set`, `monitor-clear`; mcp `ac_monitor_set`, `ac_monitor_clear` (new). actinglab `session monitor-policy` retires | yes |
| RequestShutdown | general | instruction (the Runtime closes itself) | cli `request-shutdown` (stays); ui "request shutdown", sent directly as today; mcp `ac_request_shutdown` (new) | yes |
| RecordClientAction | general | instruction (trace of an action outside the Runtime) | ui (for example starting the daemon) | yes |
| ApplyResourceTargets | general (§14.2) | instruction (write resource targets) | cli `agent-apply-resource-targets` (stays); mcp `ac_targets_set` (general tool); ui (the console's goals, on the UI list since Workflow #455 T1-R, 0.12.60) | yes |
| AcquirePlayerHold, ReleasePlayerHold | general (Workflow #429 R-7a, register §1.233) | instruction (a person takes the instance from the Runtime, and gives it back; section Player hold request kinds) | ui (UI-3d); cli `hold`, `hold-release` and mcp `ac_hold`, `ac_hold_release` (R-7b); the Lab channel too (Alice's ruling 135). Source gate (User, Ui), (Cli, Cli), (Lab, Lab) | yes |

The origin gates this table names (the emulator control's, the player hold's source gate)
stood until Workflow #434 LAB-6S1b (0.12.58) deleted them with every origin gate of
`RuntimeRequest::validate()`.

**General by key family (2)**

| Kind | Block | Class | Sent by | G14 |
|---|---|---|---|---|
| PublishFact, PublishFacts | general for every key family (§14.2) | instruction | cli `task-offset`, `agent-publish-facts` (stays) and the SR-5a entry; mcp `ac_task_offset` (new); ui (#386 UI-2). Workflow #429 R-8: a pack schedule list may be published whole here by the three counters; the Lab's row `pack-schedule set` and the console edit one package with `EditPackSchedule` instead | yes |

**Option one, authoring (16)**

| Kind | Block | Class | Sent by | G14 |
|---|---|---|---|---|
| StartAgentSession, ResumeAgentSession, RecordAgentResponse (deleted by Workflow #513 A3, 0.12.137), PromoteProposal, PrepareStrategicReport, AssessPredictiveMaintenance | option one | instruction (agent planning session) | no program sends them today; later actinglab, and nothing starts a session automatically ([agent-wake.md](agent-wake.md) is a separate path, which has no automatic trigger yet either). PromoteProposal also needs an approval | yes |
| ProjectPolicyForward, AgentSessionStatus (deleted by Workflow #513 A3, 0.12.137), ProjectPolicyInputIdentity, CompileProposal | option one | read (the planning session's reads) | as above | ProjectPolicyForward yes (it writes its entry and return); the other three no |
| ObserveContainedPage | option one | read (the Lab observation page, pins a `Lab` frame) | actinglab `observe --capture`; mcp `ac_lab_observe` | yes |
| RecognizeArtifact, MatchDiagnosticSignatures, DebugPackage, ExportEvidence | option one | read (package tools; an export writes a copy only) | actinglab `recognize-artifact`, `lab signatures match`, `lab debug-package`, `lab export-evidence` | yes |
| RecordAuthoringEvent | option one | operation (resource-authoring event) | actinglab's resource-authoring session | yes |

In composer mode (a `policy` section without `catalog`) the catalog is composed only from the
packages' schedule files, so `CompileProposal` and `PromoteProposal` are both refused with
`proposal_catalog_composed` (`Denied`, before the proposal's reports are read; since 0.12.197: until
then `CompileProposal` stopped the Runtime). Only the request is refused; the Runtime goes on.

**Option two, debugging (15)**

| Kind | Block | Class | Sent by | G14 |
|---|---|---|---|---|
| RunContainedTask | option two | operation (manual package run) | actinglab `run start` (new, replaces `actingctl task-run`) and `lab run`; mcp `ac_run_pack` (forwarded to `run start`). Frames pinned `Lab` and kept | yes |
| Input | option two | operation (tap and input) | actinglab tap commands, `touch-probe`, `session recover`, `ensure`, the stream's input forwarding (Workflow #434 LW-1: not `tap-target` and `navigate`, which only plan on a saved frame and send nothing) | yes |
| AcquireLease, QueueLease, PollQueuedLease, RenewLease, ReleaseLease, CancelQueuedLease | option two | operation (the leases input needs) | actinglab's input proxy and debug session; queueing and polling stay on one Lab connection | yes |
| SafeReset | option two | operation (reset) | actinglab `runtime reset`, `run stop`; `actingctl reset` retires | yes |
| RunContainedLabOperation | option two | operation (Lab operation) | actinglab `do`; mcp `ac_lab_do` | yes |
| CancelContainedTask | option two | operation (stop a run) | actinglab `run stop` (`--cancel-only` stops without reset); mcp `ac_stop_run` | yes |
| RegisterDiagnosticSignature, RetireDiagnosticSignature | option two | operation | actinglab `lab signatures register`, `retire` | yes |
| RecordDebugEvent | option two | operation (debug event) | actinglab's debug session | yes |
| ReleaseLabPin | option two | operation (release a frame pin) | actinglab `lab unpin` | yes |

**Retired (1)**

| Kind | Block | Class | Sent by | G14 |
|---|---|---|---|---|
| RecordApprovalDecision | retired (external approval); deleted by Workflow #434 LAB-6S4a (0.12.63) | instruction | today only actingd itself, transcribing its configuration's approvals; U-2 makes that in-process. From U-6 it is refused on every channel with `channel_request_refused` | no; the in-process transcription is recorded through G15 with provenance `(Governance, User, Ui)` |

**Compat (1)**

| Kind | Block | Class | Sent by | G14 |
|---|---|---|---|---|
| InstallTransition | compat: general on `cli`, only for an old acsetup speaking install-control revision 1; superseded by the upgrade state from U-4; retires when the install-control minimum becomes 2; deleted by Workflow #434 LAB-6S4a (0.12.63) with install-control [0, 0] | instruction | an old acsetup through the installed slot's `actingctl install-transition` | yes |

Counts: handshake 2, general reads 11, general instructions 12, general by key family 2,
option one 16, option two 15, retired 1, compat 1; 60 in total (Workflow #429 R-0 moved
three kinds from option two to the general instructions; Workflow #429 R-7a added the two
player hold kinds). Tests assert each kind, never a total. Workflow #434 LAB-6S4a (0.12.63) deletes DeclareGovernanceIdentity, RecordApprovalDecision and InstallTransition (and
the new kinds UpgradeState and UpgradeStateStatus below): the groups retired and compat are
empty, and the handshake is `Health` and `BindChannel`; a request of a deleted kind does not
decode (section "Old Runtimes": the connection is dropped without a receipt). Workflow #513 A3
(0.12.137, `runtime-client` 22) deletes the agent dispatcher's four kinds, StartAgentSession,
ResumeAgentSession, AgentSessionStatus and RecordAgentResponse, with their results; no program
sent them, and a request of one does not decode either.

Two consequences of §14.2 for U-3 (the model's body predates it): `actingctl
agent-apply-resource-targets` and `agent-publish-facts` stay in actingctl and do not
move to actinglab (no actinglab `targets set`, `targets apply` or `facts publish`), and
the contract's source gates need no widening for ApplyResourceTargets or for instance
facts: they kept reaching the Runtime from the counters with their envelopes until
Workflow #434 LAB-6S1b deleted the source gates (0.12.58); since then every client
envelope sends them, the Lab's `targets set` and `facts publish` included.

### The keys an input sends (Workflow #463 KB-1, 0.12.69; register §1.447)

`Input` with the action `Key { key }` is unchanged on the wire (no interface revision); which
keys reach the device depends on the instance's touch backend, and its capability table's row
`input.key` says so:

| Touch backend | Keys it sends | Every other key | How |
|---|---|---|---|
| `maatouch` | every key it is given | — | its `k <key> o` command |
| `nemu_ipc` | the back key (`back`, or Android's `4` or `KEYCODE_BACK`; actinglab's `key back` sends `4`) and, since 0.12.190, every key given by Android's key code in decimal digits (`66` is Enter; a code is a number, so `04` is the back key too) | one of another spelling: refused by the host before anything is sent, `nemu_input_capability_unsupported` (`denied`) | since 0.12.190 one `adb shell input -d <display> keyevent` through the instance's adb, the one its application commands run on, once the device answers `get-state`; the emulator library's own key calls are no longer used. The back key goes on the step's frame as before (without one `nemu_input_frame_required`, `denied`; on a frame that is no longer the display's it fails in the backend, no command sent); another key needs none |
| `adb_shell_input` | the back key alone, the same three spellings | fix round 1: refused by the host before anything is sent and before an intent is written (`denied`); since the key train with `input_key_unsupported` | one `adb shell input keyevent KEYCODE_BACK`, the path its taps take |
| `minitouch` | none | fails in the backend before anything reaches the device (`input_backend_operation_failed`) | — |

A key that fails in the backend is recorded as any backend failure of an input is (on a physical
instance its effect is `indeterminate`).

`Text` is sent by `maatouch` and, since 0.12.190, by `nemu_ipc`: there as one `adb shell input -d
<display> text` through the same adb, with no frame, for a text of printable ASCII characters. An
empty one, one with any other character, or with the two characters `%s` (which `input text` types as
a space), is refused by the
host before anything is sent, `nemu_input_capability_unsupported` (`denied`); nothing of a text is
dropped or changed. A failed command's error does not hold the key or the text. `<display>` is the
display the instance's paired session addresses, its touches' and its captures', looked up for each
([device-binding.md](device-binding.md), "The paired session's display"). Where the session cannot
say it, no command is sent and the input fails as a touch does there
(`input_backend_operation_failed`): never one without a display, which Android would send to
whichever display holds the focus.
Since 0.12.185 a key, as every input of an emulator or an Android handset, is sent whatever
application is in front ([application-lifecycle.md](application-lifecycle.md), "The foreground
gate"). The handset's wake key
(`KEYCODE_WAKEUP`, the device state's own command) is not an `Input` and is unchanged.

### New request kinds

| Kind | Block | Class | Sent by | G14 |
|---|---|---|---|---|
| `BindChannel{channel, via?, initiator?}` (`initiator` Workflow #434 LAB-6S1a, `runtime-client` 8: one of the five Lab words, on `lab` only, never with `via`; answered `ChannelBound{channel, via?, initiator?}`) | handshake | — | the runtime client's handshake, once on every new TCP connection | no |
| `UpgradeState{target, action}` (`enter`, `cancel`, `leave`; never built past `not_implemented`, deleted by Workflow #434 LAB-6S4a (0.12.63)) | general | instruction (upgrades only) | cli: `actingctl upgrade-state`, used by acsetup. The gate takes it from mcp and ui too, but neither frontend maps it | yes |
| `UpgradeStateStatus{transition_id}` (never built past `not_implemented`, deleted by Workflow #434 LAB-6S4a (0.12.63)) | general | read | cli | no |
| `InstanceFactSnapshot{instance, key_prefix?, page?}` (#389 MCP-4; `key_prefix` and the answer's `records_total` #428 S168-LB1a, since 0.12.55, `runtime-client` 7: the prefix's records kept before the view is built and measured against the frame, `records_total` the instance's records before the filter, both absent unless a prefix is sent; `page: {after?: {key, scope}}` and the answer's `page: {view_records, next?}` #503 FACT-P, since 0.12.105, `runtime-client` 16: the records after `after` in the view's order, cut by their bytes at 768 KiB, at least one, each page read from the store as it is then, both absent unless a page is asked; [instance-fact-store.md](instance-fact-store.md), "The frame bound with long lists") | general | read (one instance's facts, from memory) | cli `facts --instance [--key-prefix]` (since FACT-P fix round 1 the read without `page` first, every page only after its refusal past the frame), `remedy get`, `remedy lift` (the prefix `session.remedy.choices`); mcp `ac_facts` (scope instance, `key_prefix`), `ac_remedy_get` | no |
| `DrillRecoveryLadder{instance_alias, mode}` (#390 DRILL-1; `mode` `plan` or `device`) | option two | operation (a drill of one physical instance's stuck-recovery ladder, recorded like a real one and tagged `drill`; [emulator-control.md](emulator-control.md), "Drills") | cli `ladder-drill`; mcp `ac_ladder_drill` (operator before U-3); the emulator control origin gate (User+Ui, Cli+Cli) until Workflow #434 LAB-6S1b deleted it | yes |
| `LoadPack`, `UnloadPack` | option two | operation (pack load and unload) | actinglab `pack load`, `pack unload` (new) | yes |
| `AgentWakeTest{to, instance_alias?}` (#432 AGT-1b; `runtime-client` 5; [agent-wake.md](agent-wake.md)) | general | instruction (a person's test of the delivery to a registered channel; origins User+Ui and Cli+Cli only, `invalid_agent_wake_test_origin`, until Workflow #434 LAB-6S1b deleted the gate) | cli `agent-wake-test`; the Lab's `wake-test`; **no tool of `actingctl mcp-serve`** | yes |
| `ClearKeptFolder` (#375 R5e, planned) | option two | operation (clear kept frames) | actinglab `clear-kept` (moved from the planned actingctl command) | yes |
| `FactRefreshStatus` (#384 D2-S5, the D2 S5 transition query; register §1.68) | general | read (what the fact refresh waits for, from the transition recorder's memory; nothing read from or written to the ledger) | cli `fact-refresh`; mcp `ac_overview` (block `fact_refresh`) | no |
| `PerformanceStatus` (#385 P-m; register §1.61 W15) | general | read (the shadow measurement's status, from memory; nothing read from or written to the ledger); #422 W1-8 (register W20, since 0.12.25): `ledger_read_pages {pages, total_ms, longest_ms, last_ms}`, the view pages the ledger's reader pool read since the start and their times, from the ledger's memory, absent without a pool; since 0.12.196 (`runtime-client` 43), only with the optional request member `with_ledger_check` `true` (`false`, its default, is not written): `ledger_check {checked_at_unix_ms? \| unchecked_since_unix_ms?, phase, rows_checked, rows_total, interrupted? {at_unix_ms, by}}`, how far the ledger's background check is, from the ledger's memory; #407 PERF-READ (register §1.280, W23, since 0.12.41; `runtime-client` 6): `memory {process?, frame_stores, vision_models, ledger_capture, packages, facts}`, the process's counters and the parts its owners hold (the parts' bytes never above the private bytes; `process` absent, never zero, with `perf_memory_unavailable`), and `vision [{model_ref, kind, requests, inferences, lock_wait_total_us, lock_wait_longest_us, inference_total_us, inference_longest_us}]`, each vision model's lock waits and inference times since the start, both from memory ([performance-control.md](performance-control.md)) | cli `perf-status`; mcp `ac_overview` (block `performance`) | no |
| `ScheduleExplanation{instance?, candidates, with_paused_tasks?}` (#386 SR-6b, MCP-19a; register §1.143, §3 W5; `with_paused_tasks`, since 0.12.198, `runtime-client` 45: the answer's `paused_tasks`, every task a pause holds whatever the evaluation said, [policy-suspension.md](policy-suspension.md), "What a client reads") | general | read (the latest evaluation's not-run explanation, from the policy host's memory; nothing read from or written to the ledger) | cli `schedule`; mcp `ac_schedule`, `ac_overview` (`not_running`), `ac_diagnose` (`not_run`; since 0.12.205 `suspended`, a request of its own with `with_paused_tasks`) | no |
| `StartReport{with_timings?}` (#421 INST-2; #421 deploy design §4; served since v0.12.19 under `runtime-client` 2, as `ScheduleExplanation` is: only actingctl of the same build sent it; Workflow #429 R-0c, register §1.216: part of `runtime-client` revision 3, as §3 W5 is, since it reads only memory and the console reads its `instructions_dropped`) | general | read (what the Runtime knows about its own start, from memory: the ledger open's eight phases, their sum, the deadline, `slow`, the owner read and the frame index note; the tagged state `load` or `seed`; the recovery's time; the pauses restored and the aliases dropped; the instructions restored (`instructions_restored`, those kept over a changed default included), the keys not restored (`instructions_dropped`: `config_override_dropped` or `config_override_superseded`) and, from v0.12.21 (#421 S2-IF), the keys restored although the default they override changed (`instructions_base_changed`, `config_override_base_changed`; informational, never in `instructions_dropped`; additive, absent when empty); the instances bound; the standard packs registered with their counts; the dispatches admitted per instance since the start; `ready_at_unix_ms` once ready; since 0.12.205 (`runtime-client` 55), only with the optional request member `with_timings` `true` (`false`, its default, is not written): `timings {stages, total_ms, selfchecks?}`, how long the start took in whole milliseconds: `stages` the eighteen of the daemon's line `actingd start_stages` under its names (`daemon_ms`, `owner_ms`, `storage_ms`, `ledger_open_ms`, `frame_retention_ms`, `capacity_ms`, `prior_epochs_ms`, `facts_ms`, `shared_ms`, `provider_ms`, `resolve_ms`, `recover_ms`, `start_event_ms`, `configure_ms`, `settle_ms`, `restore_ms`, `instances_ms`, `publish_ms`), one that has not ended absent, `total_ms` their sum, and `selfchecks [{instance_alias, elapsed_ms}]` the self-check of each instance the start checked, one after another within `instances_ms`; nothing read from or written to the ledger; success `request_start_report_completed`, a wrong shape `invalid_start_report`). A build before it drops the connection without a receipt; the client reports `runtime_operation_unsupported` and the installer checks from status, the configuration facts and the start log instead | cli: `actingctl install start` and the composite `install update apply … --start` (post-start checks) | no |
| `QueryRuns{request}` (#422 P32 B-1: the request `QueryRunsRequest` `{instance_id?, since_unix_ms, until_unix_ms?, cursor?, limit, states?, dispatch?, task_prefix?, package_prefix?}` and the result `QueryRunsPage` defined in 0.12.27; Workflow #468 S4b, since 0.12.179, `runtime-client` 32: the operation, answered `RunsQueried{page}`) | general | read (not from an in-memory run summary: the ledger's reader pool reads one page in one read transaction at the point the writer published, a later page at its cursor's snapshot, the run index choosing the runs and each run's own records, folded by the contract's `RunFold`, giving its row; [global-ledger-query.md](global-ledger-query.md) "QueryRuns by the run index". The window's runs newest first by their first listing fact in it, each row a run's brief status, its order sequence, first fact and terminal times, policy task id, `settled` and `opened_in_window`; the page's snapshot; `next` `{snapshot_ledger_position, before_sequence}` while runs are left to examine (a page its read budget ended holds fewer rows and `next`, never an error); and the coverage `{state, from_sequence?}` the page was answered under: `complete`, the index covers the window from its first record through the snapshot and every run of it is listed but the few that contract names; `partial`, the index starts after the window's first record, at `from_sequence`, and only the runs ordered at or after it are listed, the reader listing the earlier ones the old way; `unavailable`, the index is missing, untrusted or does not reach the snapshot, no row and no `from_sequence`, the reader reading the window the old way. Neither `partial` nor `unavailable` is a failure: the Runtime answers the page as the ledger read it. Success `request_query_runs_completed`. A wrong request or cursor is `invalid_query_runs` (runtime-client refuses a wrong request before sending it, `runtime_request_invalid`), a run whose records are no one run's status `ledger_run_inconsistent`, a window that holds more than `MAX_QUERY_RUNS_WINDOW_INDEX_ROWS` (245 760) rows of the run index `query_runs_window_too_wide` (counted from the window's first record through the snapshot, so a later `since_unix_ms` or an instance narrows it, not `until_unix_ms`; Workflow #468 S4c: with `task_prefix` or `package_prefix` on an index that starts at 1, only when the index's rows whose key starts with the prefix are past it too), each Denied with the ledger's code and the operation `query_runtime_runs`, as a `QueryEvents` page's refusal is (the ledger's detail, the member, the anomaly or the count, stays in the ledger's error); a read the writer did not answer in time Failed `runtime_unavailable` with the ledger's code; nothing is recorded) | the Lab's `runs`, `diagnose` and `report export` (Workflow #468 S5, since 0.12.181; [global-ledger-query.md](global-ledger-query.md) "The Lab's readers"); on the UI list since that slice (the coordinator's ruling of 12-20), so that the three operations stay whole on the `ui` entry | no |
| `PoolView{instance_alias, with_book?}` (POOL-VIEW, `runtime-client` 23; answered `PoolViewed{view}`; `with_book`, Workflow #522 BOOK-B5-1, `runtime-client` 39: what the resource book says too; section "The pools of an application") | general | read (one application's pools read at the request from the catalog in force, the fact store and the list readings; records nothing and stores nothing) | ui (on the UI list, its first reader the console's resource bar); the Lab's `pools` (actinglab, mcp `ac_pools`) | no |
| `ForegroundView{instance_alias}` (Workflow #515 FOCUS-READ, `runtime-client` 31; answered `ForegroundViewed{view}`; [application-lifecycle.md](application-lifecycle.md), "The foreground gate") | general | read (one instance's resumed activity and the window focus of each display that names one, two adb queries through its endpoint at the request; records nothing, writes and invalidates no fact; an adb child left unconfirmed fences the instance as every adb query's does) | not on the UI list; the Lab's `foreground` (actinglab, mcp `ac_foreground`) | no |
| `RealtimeControl{instance_alias, holder_id, hold_reason, action}` (Realtime S2, since 0.12.181, `runtime-client` 33; the owner's direction that a takeover is normal or realtime, the agent declaring which; the coordinator's rulings of 12-20; `action` `{kind: declare, mode: normal or realtime}`, `{kind: after_press}`, `{kind: resume}` or `{kind: step, run_ms}`, `run_ms` 1 to 10 000, or, since 0.12.195 (`runtime-client` 42), `{kind: press, input, run_ms?}`, `input` a tap, a long tap, a swipe or a key as an `Input`'s action, `run_ms` 0 (the default) to 10 000, or, since 0.12.196 (`runtime-client` 44), `{kind: hand_over}`; answered `RealtimeControlled{answer}`, `answer` `{instance_alias, mode, declaration?, judgement?, resumed?, ran_ms?, agent_press?, run_out?}`, `declaration` `{game, server, package_id, sets: [{id, operable_while_paused, resume_lead_ms}]}` for a realtime declaration only; Realtime S3 (since 0.12.182, `runtime-client` 35): `judgement` and a step's `resumed` `{press: pause or resume, verdict?, shortfall?, set_id?, operable_while_paused?, presses, waited_ms, captures, frames: [{frame, complete, pages, at_ms}]}`, `shortfall` `{kind: not_pressed, evidence, limit?}` or `{kind: unconfirmed, limit?}`, a step's `ran_ms`; unknown members refused) | option two | operation (a takeover's realtime state under its hold. Every action first reads the application's own pause: of the reason `hold_reason`, compared as a string, and with a deadline (a tool's hold, [scheduling-pause.md](scheduling-pause.md), "Persistence and expiry"), else Denied `realtime_hold_missing` with the reason and the deadline found. `declare realtime` takes the game and server of the application's policy identity (none: `invalid_application_identity`), reads the game root's `realtime.json` ([package-reference.md](package-reference.md), "Standard package root") through its bound, reads the package its entry of the server names with the kernel's metadata reader and holds the entry to it as the tools do; no root, file or entry of the server is `realtime_declaration_absent`, a refused file, an unlisted or unreadable package and each reference problem `realtime_declaration_invalid` with `realtime_problem`, `json_pointer` and, where the contract crate named it, `standard_pack_problem`; then it writes the application's row of the runtime fact `host.realtime_holds` ([runtime-fact-store.md](runtime-fact-store.md)) and answers the declaration. `declare normal` drops the row. A row counts only while its hold is the application's pause. `after_press` under a normal takeover answers `normal` at once: no frame, no lease, no record; `resume`, `step` and `press` under a normal one are Denied `realtime_not_declared`. Realtime S3 (since 0.12.182, `runtime-client` 35; the owner's direction that a realtime takeover pauses the battle after every press; the coordinator's rulings of 12-20, items 1, 2, 5, 7 and 13, and on S3, items 1 to 9): under a realtime takeover the request judges the screen under a lease of its own (`LabOperation`): frame after frame, the first at once, each a capture transaction and one evaluation of every page of the entry's package (loaded as a Lab operation loads one and kept in memory for the row), recorded as a Lab operation's; the frames begin the package's own sampling interval apart (its target consensus interval, none without one), start to start, each on a later millisecond of the Runtime's clock. It presses a set's click only on a frame that shows that one set's page to press on (a battle page for the pause, a paused page for the resume) and on which the click resolves (`target`, `offset` and `rect` as a projection's element, by the one judgement of a click's box the tools' check reads too, [package-reference.md](package-reference.md), `realtime.json`; it leaves as an element's press does), never on a frame that shows no page, pages of two sets or another page, and never on a frame begun before the set's `repress_after_ms` passed since the application's last press of the same click, in this request or an earlier one (kept in memory with the package, never recorded); a set's paused page answers `already_paused`, a battle page a resume's `already_running`, another page of the package `not_in_battle`, none of them pressing. After a press it looks for the page the click leads to (`paused`, `resumed`), at least one frame, until the set's `confirm_within_ms` after its last press, pressing again under the same rules within `max_presses`. Looking without a decision until the entry's `settle_within_ms`, or a frame of two sets, is `realtime_not_pressed` (`realtime_evidence` `unrecognized`, `target_missing`, `ambiguous` or `pressed_recently`; nothing pressed); a press not confirmed is `realtime_unconfirmed` (the press sent); `realtime_limit` names the bound that ended either (`settle`, `confirm`, or `total`: the request's bound, `RealtimeAction::judging_bound_ms` from its judging's start, which ends looking or confirming where it is and past which nothing is pressed). Both fail the request (Failed, its answer on the receipt beside the code, item 1; the receipt's top `runtime_code` `recognition_failed`). Once a judgement pressed, any later failure of a capture, an evaluation, an input, the lease or the hold, and a lease not let go after it, ends it `realtime_unconfirmed` with that failure as its `caused_by`, the presses and the frames on the answer (S3 item 1); before any press a failure keeps its own code, nothing done, and one that stops the Runtime stops it as before. The hold is read again before every press and after a step's wait (S3 item 9). A realtime declaration is judged so at once after its row is written: completed, `realtime_not_pressed` or `realtime_unconfirmed`, its row stands, the answer naming the declaration and the mode; any other failure writes back the row the application had under the hold before the request, or none (S3 item 5). After a restart the package is loaded again and must be the row's: the declaration naming another package now, or the package read declaring another id, refuses the request `realtime_declaration_invalid` (`package_changed`) until the takeover is declared again (S3 item 6); the package kept in memory holds the instance's template allowance, variants and display rule of the moment it was loaded. `step` judges its resume without confirmation, waits with no lock held until its pause's first frame, begun early by the time this request's first frame took, lands the pause at `run_ms` after the resume's input and the set's `resume_lead_ms` (or after the frame that found the battle running), and judges the pause; while its own resume was pressed, the set's paused page decides nothing there until `settle_within_ms` (S3 item 9), and still shown then it is the resume's `realtime_unconfirmed`; `ran_ms` is the time to that pause's first input or the frame that ended the step. `press` (since 0.12.195, `runtime-client` 42; the owner's direction that resuming a paused battle, the agent's press and pausing again are one action; the coordinator's rulings of 12-27 on it) does all three under one lease: it judges the resume with its confirmation (a battle seen running at the start is not resumed), waits until the set's `resume_lead_ms` after the application's last resume passed, reads the lease and the hold again, holds every point of `input` to the size of the frame that showed the battle, sends `input` as it was given (the device's pixels) on that frame, and judges the pause, at once or, with `run_ms`, so that its press lands that long after the input returned. Its answer's `agent_press` says what became of the input, and every answer of a press has it: `sent` (never send it again), `not_sent`, or `uncertain` (its sending failed at or after the device: it may have been sent, look first). Not in battle it completes with `not_sent`; so it does where another page of the package came after the resume was pressed (`resumed` `not_in_battle` with its `presses`), the pause judged all the same, since the battle may come after that page: neither another page nor the set's paused page decides anything there until `settle_within_ms`, a battle that shows is paused, and a pause that fell short is its own code. A resume not pressed is `realtime_not_pressed` and one not confirmed `realtime_unconfirmed` (`realtime_press` `resume`), both `not_sent`; after the second the pause is judged all the same, in the same way. An input refused before anything was sent (a point of it outside that frame is `invalid_input_coordinate`), or the lease or the hold gone before it, is `realtime_not_pressed` (`realtime_press` `agent`, `realtime_evidence` `input_refused`), `not_sent`, the refusal its `caused_by`, and the pause is judged where the lease and the hold still stand. An input that failed at its device is `realtime_unconfirmed` (`agent`, `presses` 0), `uncertain`, the failure its `caused_by`, and nothing follows: its lease ended with it, so ask an `after_press` next. A pause that fell short after a `sent` input is its own code (`realtime_press` `pause`), and one that could not be judged is `realtime_unconfirmed` (`agent`, `presses` 1), the failure its `caused_by`. All this holds however severe the failure of the device or the capture was: one that is fatal for its own work stops no Runtime. A terminal record that cannot be written after a press leaves the answer on the receipt without a `terminal`: its last press unconfirmed with that failure its `caused_by`, or, where it had fallen short already, that shortfall with the failure as a `secondary` link. A receipt of a press without an answer is read by its state: Denied, the request was refused and nothing of `input` was sent; Failed, what became of `input` is not known, as with `uncertain` (and as when no receipt comes): look first, never read it as not sent. The answer is the request's terminal record `actingcommand.realtime-control.v1` (with the package judged by), an artifact of the request, and the receipt's terminal; a judgement's answer lists its last `MAX_REALTIME_JUDGEMENT_FRAMES` (64) frames and counts them all (`captures`). A judgement that fell short records nothing more: no command record of the request names `realtime_not_pressed` or `realtime_unconfirmed`, which are in its receipt and its terminal record alone. A client waits for the receipt `RealtimeAction::judging_bound_ms` plus its IO margin (`realtime_control_receipt_wait`): 0 for a normal declaration; 40 000 ms (`settle_within_ms` and `max_presses` windows of `confirm_within_ms` at the format's bounds, 10 000 + 3 × 10 000) for a realtime declaration, an after-press, a resume and a hand-over; 10 000 + 5 000 + `run_ms` + 40 000 for a step; 40 000 + 5 000 + the time a long tap or a swipe holds the touch + `run_ms` + 40 000 for a press; a receipt not in time is `runtime_receipt_timeout`, a result not known. `hand_over` (since 0.12.196, `runtime-client` 44; the owner's direction that an application handed back while its battle still runs is resumed and marked as being operated; the coordinator's rulings of 12-27 on it) is sent before a realtime takeover's holds are released: it judges the resume with its confirmation (a battle seen running is not pressed) and replaces the hold of every application of the device the takeover holds by the Runtime's own pause `takeover.running_out` until a deadline, in one step, under which the battle runs out ([scheduling-pause.md](scheduling-pause.md), "A battle that runs out"); the answer's `run_out` `{pause_reason, expires_at_unix_ms, instance_aliases, watched}` says so. A resume not pressed or not confirmed replaces them all the same: the request is completed, `realtime_hand_over_unresumed` the cause of its success code, caused by that shortfall. Once they were replaced a write that fails does not fail the request either: it is completed with a warning, caused by that failure and a line of the daemon's log. A row of `host.realtime_holds` not written is `realtime_hand_over_unwatched` (`watched` false: nothing looks at the battle, and the pause ends at its deadline, not before); a terminal record not written is `realtime_hand_over_unrecorded` (no `terminal` on the receipt; the looks go on; the answer does not say it, the receipt does). Of several warnings the first in this order is the cause and each later one its `secondary` link. A page of the package outside the battle seen before anything was pressed replaces nothing, and neither does a normal takeover (answered `normal` at once): without `run_out` every hold stands, and the caller releases it with `ResumeScheduling` as before; after a hand-over that replaced them it finds its hold gone. No frame before a press fails the request with the capture's own code, the holds standing; a hold gone before it was replaced is `realtime_hold_missing`, after a press `realtime_unconfirmed` caused by it (since 0.12.197 a hold its own deadline replaced while the request judged is answered as replaced, `run_out` the pause in its place); a hold whose own request still hands the device back is refused `scheduling_pause_draining` or `scheduling_pause_releasing` before anything is looked at. A Failed receipt without an answer, and one that does not come, do not say whether the holds were replaced: the application's pause reason does. That pause is no takeover's hold: every action that names it, or the takeover's own reason after it, is `realtime_hold_missing` with it as the pause found. Whoever releases a takeover's holds keeps two rules. Where it holds several applications of one device, `hand_over` goes to the one declared realtime, before any of them is released: any other answers `normal`, which says nothing of the battle, and an application released on that answer may take the game from the front while its battle runs. And every release names the pause its hold was answered (`ResumeScheduling` with `expected`, its revision and owner epoch): one without it lifts whatever pause the application has, the one that replaced its hold too. The Lab's `handback` sends `hand_over` (since 0.12.197; [lab-two-entries.md](lab-two-entries.md) §9.3, "A battle still on at the hand-back"), and since 0.12.197 the takeover's deadline does what `hand_over` does by itself ([scheduling-pause.md](scheduling-pause.md), "A takeover's deadline in a battle"). Every time and count of a battle is its declaration's; those of a battle that runs out are the configuration's ([runtime-config.md](runtime-config.md), `scheduling.realtime`). Success `request_realtime_control_completed`; a wrong shape `invalid_realtime_control`, the operation `realtime_control`. Every failure ends the request alone) | the Lab's `takeover --mode realtime` and `takeover mode` (Realtime S4, since 0.12.182: `declare` only, waiting `realtime_control_receipt_wait`; [lab-two-entries.md](lab-two-entries.md) §9.3); the presses' automatic pause and `realtime pause`, `realtime resume` and `realtime step` (Realtime S5, since 0.12.182), and `press` from `tap`, `swipe`, `long-tap` and `key` with `--resume-first` (since 0.12.195); `hand_over` from `handback` (since 0.12.197); not on the UI list | yes |
| `OpenLiveView{instance_alias, request}`, `RenewLiveView{view_id}`, `CloseLiveView{view_id}`, `LiveViewStatus{view_id?}` (the console's live view, S0, since 0.12.181, `runtime-client` 34; [live-view.md](live-view.md): `request` `{edge?, max_fps?, ttl_ms?, window_for?}`; `window_for` (`InstanceId`, revision 47) asks for a scaled video window fixed to the named instance's device; omit for an ordinary preview. Answered `LiveViewOpened{opened}`, `LiveViewRenewed{renewed}`, `LiveViewClosed{closed}`, `LiveViewStatusRead{status}`; unknown members refused) | general | read (a device's frames through a shared memory surface, in memory only. Served since S2, 0.12.182: sources, state, lease and refusals in [live-view.md](live-view.md); each completes with its own success code (`request_open_live_view_completed`, `request_renew_live_view_completed`, `request_close_live_view_completed`, `request_live_view_status_completed`); only the connection that opened a view renews or closes it; an open past a bound or a window requesting an original is `invalid_live_view_request`; since S5, 0.12.194, only a view's open and its end are recorded (`ledger` 20)) | ui (on the UI list, its reader the console); the `lab` entry takes them too; since 0.12.183 the Lab's debugging row `live-view probe` (mcp `ac_live_view_probe`) sends them without `window_for` ([lab-two-entries.md](lab-two-entries.md) §9.3, "A live view probe") and, since 0.12.205, with it under `--window`, as `live-view control` does | `OpenLiveView` yes (since 0.12.194, once it opened); the others no |
| `LiftTaskPause{instance_alias, task_id, decision_id?, reason}` (a pause lifted by hand, since 0.12.183, `runtime-client` 36; the owner's direction of 12-20 that a paused task a person checked may be lifted; the coordinator's rulings of 12-20 on lifting a pause by hand; `reason` `checked`, `screen_passed`, `person_dealt_with` or `repaired_elsewhere`; ids of 1 to 256 bytes, else `invalid_arguments`; answered `TaskPauseLifted{lifted}`, `lifted` `{instance_alias, task_id, decision_id, pause_cause, failure_code?, lift_reason, recorded}`; unknown members refused) | general | instruction (a person's lift of the pause that holds a pair (task, application) now, [policy-suspension.md](policy-suspension.md), "Lifting (R19)": refused, nothing written, for a pair no pause holds (`policy_task_pause_not_held`), the fact refresh (`policy_task_pause_fact_refresh`), a `decision_id` that is not the pause's (`policy_task_pause_decision_mismatch`, `decision_id` the one that holds it) and a pause whose execution record the dispatch journal does not hold (`policy_task_pause_unidentified`), each Denied `invalid_request`, operation `task_pause_lift`. Otherwise the Runtime writes one `policy.planning_signal_observed` `goal_missed` `signal:task_pause:released:<hex>` with `policy_task_pause_released` unless the planning-signal projection holds it already (then `recorded` false and the earlier lift's word), and lifts the pause in memory; success `request_lift_task_pause_completed`; a refusal appends nothing) | ui (on the UI list); the Lab's `task lift` (actinglab, mcp `ac_task_lift`) | yes |
| `LiveViewControl{instance_alias, view_id, action}` (`runtime-client` 48; [live-view.md](live-view.md), "Window control") | general | instruction (take over a video window, poll, refresh its authoritative frame, submit one gesture or release. The opening connection and fixed binding are required. Success `request_live_view_control_completed`: `LiveViewControlled{answer}` or, for input, `InputCommitted{action_id}` with its terminal. Waiting grants no input. The host keeps the actual lease; since `runtime-client` 57 also, "Control on the live video": `{kind: take_over_video}`, a takeover on the window's live video, without members and answered `waiting` or `held` as `take_over` is; `{kind: press, control_id, frame_seq, geometry_seq, gesture}`, a press on a frame of it, `gesture` a `tap {x, y}`, a `long_tap {x, y, duration_ms}` or a `swipe {from_x, from_y, to_x, to_y, duration_ms}` in that frame's pixels (`back` is refused), answered `{kind: pressed, view_id, control_id, action_id, expires_at_unix_ms, picture}`, `picture` `{kind: bound, frame_id, frame_seq}` or `{kind: none, reason: not_kept, busy or capacity}`, whose receipt has the input's own terminal; and `{kind: presence, control_id}`, the word that somebody is there, answered `{kind: present, view_id, control_id, expires_at_unix_ms, renewed}`) | ui (on the UI list); since 0.12.205 the Lab's debugging row `live-view control` (mcp `ac_live_view_control`), one tap at its caller's point, and since 0.12.206 with `on_video` the three on the live video | yes |
| a later #369 same-queue request, if any | option two | operation (lease family) | actinglab | yes |

The new option-two kinds `LoadPack` and `UnloadPack` were to accept only a `(Lab, Lab)`
envelope until U-6, like the Lab-only kinds of then; no such gate was built, and Workflow #434
LAB-6S1b deleted the Lab-only origin gates.

### Workbench request kinds

Workflow #429 A.2 R-0 (register §1.213, since 0.12.30; `runtime-client` revision 3): every
wire shape the player workbench needs, defined once so that the console pins them once.
Like U-1's shapes, this is the wire shape of new request kinds, no behaviour change: each
kind below is refused `not_implemented` (Denied, recording nothing, as `LoadPack` before
U-3) until the slice named adds its behaviour and its shape checks; until then only an
instance alias is checked, as for every request that names one (`EditPackSchedule`: its
scope's `instance_id` when the scope is an instance). No member says how many times a task
ran or may run (Alice's ruling 100). Shapes: `crates/actingcommand-contract`,
`runtime/workbench.rs` and `resource_targets.rs`.

| Kind or member | Block | Class | Shape | Answer | Behaviour | G14 |
|---|---|---|---|---|---|---|
| `RunInstanceTask` | general | instruction (run a task bound to the instance now, as a direct run) | `{instance_alias, package_id, holder_id, response_deadline_ms?}`; the Runtime resolves `package_id` to the bound package's path | as `RunContainedTask`; the result's `task_request_id` is this request's `request_id`, the one the direct run's `activity.request_id` carries. The Runtime resets the device with the run's lease before it writes a cancelled run's receipt (Workflow #429 R-0c, register §1.216 R0C-1) | R-5 | yes |
| `StopInstanceRun` | general | instruction (stop the instance's scheduled or client-started run; the Runtime resets the device itself) | `{instance_alias, request_id, wait_ms}` | `InstanceRunStopped {stopped: {request_id, settled, reset?}}`; `reset` is `done`, `not_needed` or `failed`, absent while `settled` is `false` (still stopping after `wait_ms`). The Runtime resets the device with the run's lease before it writes a settled stop's receipt; a failed reset's code travels in the receipt's outcome, where R-6 puts it (Workflow #429 R-0c, register §1.216 R0C-1): as the cause (`caused_by`) of the kind's success code | R-6, first slice since 0.12.53 (register §1.302), and R-6b since 0.12.55 (below): a client's direct run (`RunContainedTask`) of the instance is asked to stop at its next checkpoint as its client's cancel asks it (`ClientRequested`) and ends `contained_task_cancelled`; the Runtime resets the device with the run's own lease before the run's terminal and its lease end, an `Input` `reset` recorded as every input is and linked to the run (`InputReset`), whether or not the requesting client is still connected, and the run's client owes no `SafeReset`. The request waits up to `wait_ms` for the run's end (`settled: true` with `reset`) and answers `settled: false` without `reset` after it, the stop staying asked; a later stop of the same run answers from the instance's latest stopped run (memory only, one per instance). `reset` is `done`; `failed`, when the reset failed: the failure fences that instance only (#419), the run's lease ends as a failed run's, and the receipt's success code carries the fence's failure (`instance_resources_fenced`, caused by the reset's) as its cause, kept in codes mode; or `not_needed`, for a run that ended without the stop's reset (it ended on its own before its check saw the stop, or its deadline or a pause ended it), as the client's own cancel-and-reset answers `not_needed`; since #402 HS-4 every touch backend performs the reset, so no backend answers it. Refused, recorded as `command.rejected`, nothing asked of any run: a run the Runtime started for itself (a startup package, a ladder rung, an idle action's rest), `scheduled_contained_task_not_client_cancellable` with `run_origin` `host` and the run's `request_id` (0.12.53 refused a policy run so too, with `run_origin` `policy`, until `ledger` 8; the token stays registered); a run the instance neither runs nor stopped last, `contained_task_cancellation_identity_missing` with the `request_id`. The request itself is a command (`command.received`, then `command.validated`). A stopped direct run is an interruption in the routine summary, never a failure, starts no ladder and owes no rerun; no count is used, a direct run counting none. **R-6b, since 0.12.55 (register §1.314, §1.315, §1.316; `ledger` 8 and `runtime-client` 7, shared with the slices of the same release):** a policy run, a fact refresh read included, is stopped as a direct run is, its control registered before its package's preparation so that a stop sent while it prepares reaches it too: asked to stop at its next checkpoint (`ClientRequested`), reset by the Runtime with the run's own lease before its terminal and its lease end, the same wait, `settled` and `reset`, a failed reset fencing that instance only with the fence as the success code's cause; the stopped run's terminal starts no ladder of its own, and the fence a failed reset leaves is handed on as every fence is, to a `resource_fence` ladder or to a person. Its terminal is the `task.failed` with `contained_task_cancelled` that every scheduled cancel writes, and it settles as a stop, neither a success nor a failure of its task: `policy.execution_recorded` of the result kind `stopped` (since 0.12.55; [policy-suspension.md](policy-suspension.md), "A stopped run"), with no failure count, streak, backoff, pause, ladder, condition or owed rerun; the routine summary counts it under `interruptions`. For a policy run `settled: true` means, as for a direct run, that the run left the registry; its settlement record follows on the run's worker. Only a run the Runtime started for itself stays refused, with `run_origin` `host`; the request and the answer keep their shapes; a client's own `CancelContainedTask` still refuses every scheduled run. **A stop ends this run only:** a task whose trigger still holds is dispatched again once its cooldown, counted from its dispatch, has passed, at the next evaluation when the stopped run outlasted it; a closing row of the pack schedule (`EditPackSchedule`, the Lab's `pack-schedule set`) or a pause keeps it from running. Before 0.12.53 refused `not_implemented` (`operation` `stop_instance_run`) | yes |
| `EditPackSchedule` | general | instruction (replace one package's rows in one scope's `session.pack.schedule`) | `{scope, package_id, rows: [{from_unix_ms, until_unix_ms?, schedulable}], expected_version?}`; a row without `until_unix_ms` is open-ended ([instance-fact-store.md](instance-fact-store.md), "Pack schedule facts") | `PackScheduleEdited {edited: {version, event_id}}`: `version` is the list's version after the edit, the next `expected_version` | R-8, since 0.12.55 (register §1.308): the request's rows are checked first (`session_pack_schedule_invalid` with `fact_key` and `field`: `/package_id`, `/rows`, `/rows/<n>/until_unix_ms`, `/rows/<n>`); then, under the fact write gate, the scope's list is read and its version (the `fact.published` sequence that holds it, `0` without a record) compared with `expected_version` (absent compares nothing; another is `fact_observation_version_conflict` with `fact_key` and `current_version`, kept in codes mode), the package's rows replaced (`rows: []` withdraws them), the whole list checked and published as one `fact.published` that keeps the request's origin, which is the receipt's terminal; every refusal is Denied and appends nothing. A run in progress is not stopped. Success `request_edit_pack_schedule_completed`. Before 0.12.55 refused `not_implemented` (`operation` `edit_pack_schedule`) | yes |
| `EditResourceTarget` | general | instruction (one change of one instance's resource target table, only at `expected_version`) | `{instance_alias, expected_version, op}`; `expected_version` is `ResourceTargetView`'s `active.version`, or `0` when the view has no `active` (no table in effect: never sent, withdrawn, or not readable). `op` is `{kind: upsert, target_json}`, `{kind: set_paused, id, paused}` or `{kind: delete, id}`. `target_json` is one `actingcommand.resource-targets.v3` target as JSON text, as `ApplyResourceTargets` carries its document: `id`, the kind `maintain` with `at_least` or `gain` with `amount`, the resource pool, `paused?`, `valid_until_unix_ms?`; no `tasks`, no `on_met`. R-13a parses and checks it. That table was never built: Workflow #455 G-R2a (0.12.60, register §1.361) took the version name `actingcommand.resource-targets.v3` for the goal document ([resource-targets.md](resource-targets.md)), and this kind stays answered `not_implemented` | as `ApplyResourceTargets` (`ResourceTargetsApplied`) | R-13c | yes |
| `RoutineSummary` | general | read (health statistics from the host's memory; nothing read from or written to the ledger) | `{instance?, granularity: hour \| day, since_revision?}` | `RoutineSummary {summary: {owner_epoch, granularity, revision, instances: [{instance_alias, coverage_from_unix_ms, buckets: [{start_unix_ms, end_unix_ms, revision, tasks: [{task_id, successes, failures?: [{code, count}], interruptions}]}]}]}}`: health statistics only, never a count of runs done or allowed. `failures` counts the runs that failed, by code; `interruptions` counts the runs that ended `contained_task_cancelled` (a stop, `StopInstanceRun` or `CancelContainedTask`, or a drain's cancel), which are neither a success nor a failure of the task and never in `failures`. Since 0.12.147 `interruptions` also counts a run whose terminal code the embedded outcome catalog gives the ladder class `planned_stop` (a run stopped on purpose: a handset's start gate, a pause's drain, a required update or a person's page, a blackout, a yield, among others), a scheduled run's and a direct run's alike, read by the code's class and never from a list of codes; before, such a run counted in `failures` under its code. The summary and its `revision` live in one owner epoch's memory: when a page's `owner_epoch` differs from the one the client's `since_revision` came with, the client drops that cursor and reads again without it | R-12, since 0.12.38 (register §1.264): the host counts each policy run and direct run of an instance as it settles it (host runs, such as a startup package or a ladder's rung, are not counted), under the task its run record names (`PackageAdmitted.task_label`), in the buckets of its settle time: a success; a failure under its terminal's outcome code; an interruption for `contained_task_cancelled`, also a scheduled run's failure terminal that carries it, and since 0.12.147 for a code of the ladder class `planned_stop`. `hour` is an hour of the host's local clock, `day` a calendar day of it, each from the host's local offset when the bucket opens: a day runs from local midnight to the next local midnight, so a day across a daylight saving change lasts 23 or 25 hours (UTC when the system cannot convert an instant); no two buckets of an instance and width overlap. Per instance at most the last 48 hour buckets and 14 day buckets are kept: an older one is dropped, and `coverage_from_unix_ms` is then the start of the oldest kept bucket, before that the Runtime's start. One `revision` per owner epoch, raised by every counted run; a bucket carries the revision of its last change, and `since_revision` answers only the buckets changed after it (none for one at or above the current revision; every instance is still listed with its coverage). `instance` names one bound instance, else every bound instance answers by alias; an alias no instance has is Denied `instance_unknown`, as the instance reads refuse it. Nothing is read from or written to the ledger; a restart begins the memory, its revisions and every coverage again. Success `request_routine_summary_completed`. Before 0.12.38 refused `not_implemented` (`operation` `routine_summary`) | no |
| `ConfigureSettings.expected_version?` | (the kind's) | | the settings' version: the `config_version` of `SettingsConfigured` or `RuntimeFactSnapshot` | as today | R-4, since 0.12.36 (register §1.239): the changes apply only at that version, compared under the settings' gate; another is Denied `fact_observation_version_conflict` (`fact_key` `host.config_overrides`, `current_version`, kept in codes mode), recorded as `command.rejected` only, nothing changed; without it the last writer wins ([runtime-config.md](runtime-config.md), "`ConfigureSettings`"); before 0.12.36 a request that named it was refused `not_implemented` (`operation` `configure_settings`) | (the kind's) |
| `ApplyResourceTargets.expected_version?` | (the kind's) | | the table's version: `ResourceTargetView`'s `active.version`, or `0` when the view has no `active` | as today | Workflow #455 T1-R, since 0.12.60 (register §1.351), R-13c's check of this member: the document is checked first as without it; then, in the hold of the fact write gate that writes the record, the instance's version (the sequence of the `fact.published` that holds its `session.resource_targets` record, `0` without one and, since Workflow #455 G-R2a (register §1.361), the version the view answers in every state: `0` whenever it shows no `active`, a withdrawal and a v3 record of entries alone included; before G-R2a a withdrawal compared with its own sequence) is compared with it; another is Denied `fact_observation_version_conflict` (`fact_key` `session.resource_targets`, `current_version`, kept in codes mode), nothing appended; the equal version applies, or answers an equal active policy's replay, as without the member; without it nothing is compared ([resource-targets.md](resource-targets.md), "Entry and receipts"). The same release puts the kind on the UI list ([lab-two-entries.md](lab-two-entries.md) §3). Before 0.12.60 a request that named it was refused `not_implemented` (`operation` `apply_resource_targets`) | (the kind's) |
| `SettingsConfigured.config_version?` | (`ConfigureSettings`') | | the settings' version after the change | the answer's member | R-4: every completed answer carries it from 0.12.36 (register §1.239); absent in every answer before | — |
| `RuntimeFactSnapshot.config_version?` (the result, beside `snapshot`) | (`RuntimeFactSnapshot`'s) | | the settings' version now, read with the snapshot under the settings' gate, so the snapshot's `config.*` records are that version's; beside the snapshot, never in the persisted `RuntimeFactSnapshot` | the answer's member | R-4: every answer carries it from 0.12.36 (register §1.239), and the Lab's `config` and `facts --config` answer it beside their records; absent in every answer before | — |
| `ResourceTargetView`: `active.rows?` | (`ResourceTargetView`'s) | | #429 A.5's read model, one row per target in document order: `{id, kind: maintain \| gain, resource, goal, baseline?, current?, remaining, progress_milli, state, reading: {observed_at_unix_ms?, fresh_until_unix_ms?, pending_reason?}, completed_at_unix_ms?, updated_at_unix_ms}`; `state` is `active`, `met`, `completed`, `paused`, `awaiting_baseline`, `unknown` or `unmapped`; `pending_reason` as `ResourceTargetObservation.pending`. The table's version is `active.version` | the answer's member | R-13e; absent in every answer of 0.12.30, and of every release since: Workflow #455 G-R2a's v3 record (register §1.361) is shown in `active.targets` and fills none of it | — |
| `ResourceTargetView.stale_schema?` (top level, beside `active`) | (`ResourceTargetView`'s) | | a boolean, #429 A.5: `true` when the instance's stored policy is an `actingcommand.resource-targets.v1` or `v2` record, which the v3 reader reads as no table (no `active`, so `expected_version` `0`) instead of refusing the view | the answer's member | R-13a; absent in every answer of 0.12.30, and of every release since: Workflow #455 G-R2a's v3 reader (register §1.361) reads v1 and v2 records exactly as before, so nothing is marked stale | — |
| `RuntimeInstanceStatus.activity?` | — | — | `{kind, request_id?, package_id?, since_unix_ms}`; `kind` is `policy_run`, `direct_run`, `host_run`, `reconnect`, `selfcheck`, `emulator_control` or `ladder`; kept in memory, never read from the ledger | absent while the instance does none of these; while it does several at once, the one "What an instance does now" below names | R-0b fills all kinds (0.12.36, register §1.238; Workflow #429 R-0c, §1.216 R0C-4), `policy_run` and `direct_run` always with `request_id` and `package_id`, and the same release raises `runtime-client` `min` to 3 ([3, 4]); absent in every answer of 0.12.30 to 0.12.35 | — |
| `RuntimeInstanceStatus.device_held?` | — | — | `{device_group_wait, alias}`; `device_group_wait` is `close_unconfirmed`, the word `device_group_waiting` gives the member's dispatch for the same cause, and `alias` the other member of the instance's device group of several whose fence holds the device for resources of its own whose state is not confirmed; read from the fences in memory, never from the ledger | absent for an instance alone on its device, for the fenced member itself (its row carries `resource_fence`), and while no other member's fence holds the device | Workflow #437 G1 fix round 1, since 0.12.67 (register §1.433; [device-group.md](device-group.md), "A failure stays where it belongs"); the Lab's overview row (`ac_status`) carries it as the Runtime answers it (and actingctl's MCP overview schema named it until Workflow #434 LAB-7). Fix round 2 raises `runtime-client` to [3, 10] for it ([component-interfaces.md](component-interfaces.md), row 10): a reader of revision 9 or lower refuses a status that carries it (the status denies unknown members), and an answer without it is as before; `min` stays 3 until the slice that lets a group of several load | — |
| `RuntimeInstanceStatus.standby?` | — | — | `{rest, set_aside?, plan?, device?}` (`InstanceStandby`, unknown members refused): whether the idle instance rests and on what, its standby package set aside, the next work, and the member its device of several is told to rest on; the members and words are [runtime-config.md](runtime-config.md)'s, "Reading the standby state"; read from the idle check's memory, never from the ledger or the device | on every connection whose `Status` did not ask it (`with_standby`); asked, there for every instance, or for none when `standby_unread` (the next row) says why | Workflow #526 standby read, since 0.12.205; the Lab's overview row (`ac_status`) carries it as the Runtime answers it. It raises `runtime-client` to [18, 53] ([component-interfaces.md](component-interfaces.md), row 53), `min` staying 18, since only a request that asks is answered it | — |
| `RuntimeControlPlaneStatus.standby_unread?` | — | — | `idle_check_busy` (`StandbyUnread`): the `Status` asked its instances' `standby` and none has it, because an idle check, which writes its records while it holds them, held them for as long as a status waits for them (500 ms); the status is otherwise whole, and the next one reads them again | on every connection whose `Status` did not ask `standby`, and whenever the instances have it | Workflow #526 standby read, since 0.12.205, the same revision 53; the Lab's overview (`ac_status`) carries it beside `instances`, with `incomplete` | — |
| `RuntimeInstanceStatus.unavailable?` | — | — | `{since_unix_ms, cause?, probes, last_probe_unix_ms?, next_probe_unix_ms?, awaiting_person}` (`InstanceUnavailable`, unknown members refused): since when the backend self-check gate holds the instance unavailable (since UNAVAIL-SINCE, its entry into the probes' set, not an earlier withdrawal of the gate), why (`cause`, the code of the failed device self-check, `paired_backend_open_failed` and the like), the probes started since, when the latest ended, when the next is due (its interval's end, or the end of the ladder's cool-down that holds a recovery back when that comes first; absent while one is queued or runs), and whether the unavailability was brought to a person's attention; read from memory, never from the ledger | **declared, not answered**: absent in every answer of 0.12.76, whatever the instance's state (fix round 1, the coordinator's ruling; register §1.493), since a reader of 0.12.75 refuses a status that carries it. Until a release answers it, an instance the probes take up shows to every reader by what 0.12.75 already decodes: `not_running` (`why` `instance_unavailable` with `availability_source` `self_check`) and the overview row's `backend_selfcheck` (fix round 2: an entry `failed` after a failed open, an entry `unknown` after an open that left one `unknown`, and an empty object after any other failing step of a preparation, whose facts were dropped; [scheduling/README.md](scheduling/README.md), "Status"), and the ledger's probe records and `instance_unavailable_awaiting_person` | Workflow #489 AVAIL-1, since 0.12.76 (register §1.493; [scheduling/README.md](scheduling/README.md), "An unavailable instance is probed again"); the Lab's overview row (`ac_status`) would carry it as a Runtime answers it (as actingctl's overview row and `ac_overview` would until Workflow #434 LAB-7, whose MCP overview schema named it). It raises `runtime-client` to [12, 14] ([component-interfaces.md](component-interfaces.md), row 14) so that every reader built from 0.12.76 on decodes it; the release whose Runtime first answers it raises `min` to 14 in the same release (rows 10 and 12's practice) | — |
| `RuntimeControlPlaneStatus.emulator_host?` | — | — | `{observed_at_unix_ms, placement, next_start, background_desktop, mismatch?}` (`EmulatorHostStatus`, unknown members refused); `placement` `{host, emulators: [{desktop, instance_indices, unnumbered}], service_duplicated, runtime_desktop?}` (`EmulatorHostPlacement`), `host` by `kind`: `not_running`, `on_desktop {desktop}` or `unreadable {cause, desktop?, os_error?}`; `next_start` `foreground` or `background` and `background_desktop` the `emulator_host` section in effect; `mismatch` `host_on_other_desktop` or `emulators_on_other_desktop`; one bounded, read-only read of where the emulator host program runs, made for the answer ([emulator-control.md](emulator-control.md), "Where the emulator host runs"; Workflow #511 HOSTDESK-2 changed the shape in place before its first release). FGBG-1: `pending_move? {to, running: [{alias, held_by}], unmanaged, phase}` (`EmulatorHostPendingMove`), only to a `Status` that asked it (`with_pending_move`), the move the setting asks for while the host program runs on another desktop, `held_by` `person`, `tool`, `operator`, `not_autostarted`, `run` or `none` and `phase` `waiting` ([emulator-control.md](emulator-control.md), "What a move waits for") | absent where the provider has no emulator host to read and on a connection bound to no channel; on a connection bound to `ui` or one that came `via` the UI, the Runtime's kept read (no read made for it), absent until a read was kept (FGBG-1); `pending_move` absent on every connection whose `Status` did not ask it | Workflow #511 HOSTDESK-1, since 0.12.114; the Lab's `status` block `emulator_host` (`ac_status`) shows it. It raised `runtime-client` to [12, 18] ([component-interfaces.md](component-interfaces.md), row 18), `min` staying 12 while the console was not answered it; FGBG-1 answers the console and adds `Status.with_pending_move` with `pending_move`: [18, 25] (row 25), and no enum or structure of revision 18's shape gains a word or a member until `min` has risen past the revision that adds it | — |
| An entry-blocked instance in `ScheduleExplanation`'s not-running row (no new member) | — | — | the row's `why` is `instance_entry_blocked` with `instance_id` (the alias), `task_id` and `decision_id` of the scheduled run whose failure at its entry blocked the instance, `failure_code` (when the catalog registers it) and `observed_at_unix_ms` (when its settlement blocked the instance); its `since_unix_ms` is the first evaluation that deferred the instance so; each candidate row of the instance carries the same `why`, but a store update package's task's, which the block lets through (fix round 1) | while the instance is entry-blocked and the latest evaluation decided a candidate of it; an instance also unavailable answers `instance_unavailable` alone (the evaluation blocks its candidates at placement, before it asks the order of the deferrals where the block stands), and `instance_entry_blocked` once it is available again and still blocked | Workflow #490 ENTRY-A, since 0.12.77 (register §1.494; [policy-suspension.md](policy-suspension.md), "A failure at the entry"; [scheduling-blackout.md](scheduling-blackout.md), position 4b). No member of `RuntimeInstanceStatus` or of any other answer is added (the coordinator's constraint of 11-20 23:18), so `runtime-client` does not move: a reader of 12 or 13 reads the row, an outcome's code being read as text and its values as a map (`CodeStr`, `Outcome`'s reader at v0.12.75). The attention of a person is a warning record in the ledger and the daemon's log, one code per cause (fix round 1): `instance_entry_blocked_recovery_failed` when one of the block's own recoveries ended without recovering (`entry_recovery_end` `exhausted`, `update_dialog`, `worker_panicked` or, since 0.12.102, `worker_failed`, `trigger_rule`, `next_occurrence_unix_ms` of the block's next climb after an exhausted one), at most once per block, and `instance_entry_blocked_awaiting_person` once a stretch of blocks with nothing let in between them lasted `scheduling.unavailable_probe.attention_after_ms` (`elapsed_ms`, `limit_ms`), at most once per stretch; a block may raise both; not a status member. Since 0.12.144 (the owner's ruling of 12-08) one failure at the entry blocks the instance only when another task failed at its entry there within `scheduling.unavailable_probe.attention_after_ms` before it and no run was let in since that failure, when its own recovery did not recover, or when the instance is blocked already; a task whose failures at the entry in a row, none blocking, lasted that threshold with nothing let in is told once per such series by the warning record `instance_entry_task_failing_awaiting_person` (`count`, `elapsed_ms`, `limit_ms`). Fix round 4: a candidate row of a task whose runs keep failing at their entry on the instance may carry `instance_entry_task_waiting` (`count`, `next_eligible_unix_ms`) or `instance_entry_task_set_aside` (`count`, `limit_count`, `window_end_unix_ms`), and a set-aside task is told once by the warning record `instance_entry_task_set_aside_reported`. #503 PACE (since 0.12.100, register §1.545; [policy-suspension.md](policy-suspension.md), "A pair whose runs keep failing"): a candidate row of a task whose scheduled runs keep failing on the instance otherwise may carry `instance_task_failure_waiting` (`count`, `next_eligible_unix_ms`) or `instance_task_failure_set_aside` (`count`, `limit_count`, `window_end_unix_ms`), and the not-running row names the code when that task is the instance's first due candidate; each failure that sets a wait writes one `runtime.failed` record of it (`instance_task_failure_waiting`, its category info), and a set-aside task is told once by the warning record `instance_task_failure_set_aside_reported`, in place of that record; no member of any answer is added and `runtime-client` does not move | — |
| `PackScheduleView` (Workflow #429 R-0c, register §1.216 R0C-3; `below` R-0d, §1.217) | general | read (one instance's pack schedule per package; records nothing) | `{instance_alias}` | `PackScheduleViewed {view: {instance_alias, scopes: [{scope, version}], packages: [{package_id, schedulable, source, row?: {from_unix_ms, until_unix_ms?, schedulable}, next_change_unix_ms?, below?: {schedulable, source}}]}}`: `scopes` holds each scope that applies to the instance (instance, server, game) with its `session.pack.schedule` list's version, the next `EditPackSchedule.expected_version` of that scope, `0` while the scope has no list; per package, whether it is schedulable now, `source` the layer that decided (`instance`, `server`, `game`, `pack_default` or `none`), the row that decided and when the decision next changes. `none` means that no row covers now (SR-11 item 3: schedulable), and `row` is then absent; a row that takes effect later gives `next_change_unix_ms` its start. `below` is what the package would be now if the deciding layer had no row of it: SR-11 resolved again without that layer's rows of the package, so whether it would be schedulable and which layer would decide (`server`, `game`, `pack_default` or `none`, never `instance`); it is absent when `source` is already `pack_default` or `none`. With it the console sees what withdrawing the deciding layer's rows of the package would give before it edits, so turning a package on or off is one `EditPackSchedule` (withdraw the rows, or write one), never withdraw, read again, then write. Each package is resolved on its own ([instance-fact-store.md](instance-fact-store.md), "Pack schedule facts"); every level, `below` included, denies unknown members | R-8, since 0.12.55 (register §1.308), `below` included (`pack_default` R-9, until which no package has it): the packages are every task package that a task of the active catalog covering the instance runs, in package id order (the coordinator's decision of 2026-11-11); a package only a row names is not listed. Read from memory (the fact store under its gate, the policy host's remedy table, or the bound packages read metadata-only while no evaluation built it); nothing is recorded. An alias no instance has is Denied `instance_unknown`. Success `request_pack_schedule_view_completed`. Before 0.12.55 refused `not_implemented` (`operation` `pack_schedule_view`) | no |

The edit-version tokens (Workflow #429 R-0, review M3 and L5) have one name for the three
things edited, the settings, a resource target table and a pack schedule list:
`expected_version` in a request (`ConfigureSettings`, `ApplyResourceTargets`,
`EditResourceTarget`, `EditPackSchedule`), the answer's own member after a write
(`config_version`, `ResourceTargetsApplied.version`, `PackScheduleEdited.version`) and
`current_version` in a conflict: the slice that adds the check refuses a request whose
`expected_version` is not the current one with the shared `fact_observation_version_conflict`,
its `values` carrying `current_version`. Each token is opaque and compared only for
equality: a client never orders tokens, never adds to or subtracts from one, and never
relates one to a `QueryEvents` sequence. In codes mode (the console's default detail) the
refusal keeps its `current_version` value, as a denied or failed receipt keeps `host_halted`
(register §3 W9): the console reads the current token from the refusal itself. The first slice
that produces the conflict (R-4) implements it (Workflow #429 R-0c, register §1.216 R0C-4): since
0.12.36 (register §1.239) a denied or failed receipt keeps its top's `current_version` in every
detail mode, and the settings' token is the one [runtime-config.md](runtime-config.md) defines
under "`ConfigureSettings`".

Revision rules for the console (review M7):

1. A console that sends any revision-3 shape (a kind above or one of its request members)
   declares `runtime-client` `min` 3. A Runtime that declares at most 2 cannot decode such a
   request: it drops the connection, and the client latches it, as
   [component-interfaces.md](component-interfaces.md) describes under `runtime-client`
   revision 2.
2. Until R-4 deploys, the console does not send `ConfigureSettings.expected_version`; until
   R-13c deploys, it does not send `ApplyResourceTargets.expected_version`. A Denied
   `not_implemented` whose `operation` is `configure_settings` or `apply_resource_targets`
   changed nothing, and the request may be sent again without the member. R-4 is in Runtime
   0.12.36 (register §1.239): from it the console always names `ConfigureSettings.expected_version`.
   R-13c's check of `ApplyResourceTargets.expected_version` is in Runtime 0.12.60 (Workflow #455
   T1-R, register §1.351), which also puts `ApplyResourceTargets` on the UI list
   ([lab-two-entries.md](lab-two-entries.md) §3): from it the console sends the kind on `ui` and
   always names `expected_version`; a Runtime before it refuses the kind on `ui` as
   `channel_request_refused`, which changed nothing.
3. The release that first fills any answer member above (`activity`, either
   `config_version`, `active.rows`, `stale_schema`) raises `runtime-client` `min` to 3: each
   sits in a shape that denies unknown members, which a revision-2 reader refuses. That release
   is 0.12.36 (R-0b, register §1.238), which fills `activity` and declares [3, 4].

#### What an instance does now (`RuntimeInstanceStatus.activity`)

Workflow #429 R-0b (register §1.238, since 0.12.36). The Runtime keeps, in memory only, what
each instance does now, and the `Status` answer carries it in the instance's row. Nothing of it is
read from or written to the ledger, a restart starts with none, and an instance that does none of
the kinds below has no `activity` member at all. An activity begins when the step below begins,
`since_unix_ms` being the Runtime clock's wall reading then, and leaves the status however it ends:
a success, a failure, a cancel, an interruption (an error that ends it early, a worker that
panics) or the shutdown that ends the thread holding it.

| `kind` | Shows while | `request_id` | `package_id` | On the key of |
|---|---|---|---|---|
| `policy_run` | a scheduled run executes, from the end of its package's preparation on its dispatch's lease (the activity names the prepared package, so it begins once the package is prepared; the run's control is registered before the preparation, and a stop that names the run reaches it then, Workflow #429 R-6b2) until its execution returns (its lease released, or handed to its ladder) | the `RunContainedTask` request the Runtime issues for the dispatch: the run's own request, which its records name and `StopInstanceRun` takes | its package's `package_id` | its own (the dispatch's lease) |
| `direct_run` | a client's `RunContainedTask` executes, from its grant until its execution returns (its lease ended before the run answers: released when the run completes; ended as a failed run's when it fails, its backend-failure lease end and the ladder `recovery_ladder.rules.direct_runs` admits for its code, a failure of its terminal step included, such as a list the fact store refuses, Workflow #457 since 0.12.60, register §1.363; when it is cancelled, released, or ended as a failed run's without a ladder when the Runtime's reset of the stopped run failed) | the client's request, the `task_request_id` of `CancelContainedTask` | its package's `package_id` | its own |
| `host_run` | a run the Runtime starts for itself executes: a startup package, or a ladder rung's package | the request the Runtime issues for the run | its package's `package_id` | its own (a startup package's claim), or its ladder's |
| `reconnect` | an instance resume's reconnect prepares the instance on its claim | the `ResumeScheduling` request | — | its own |
| `selfcheck` | a `SelfCheckInstance` runs, from its grant until it returns; or the daemon start prepares the instance | the `SelfCheckInstance` request; none for the start's | — | its own |
| `emulator_control` | an emulator start, stop or restart drives (a person's `ControlEmulatorInstance`, the configured start, the emulator watch's restart, IDLE-1's stop; a restart is one control across its two phases); or a ladder's emulator restart rung drives | the request of the claim it runs on (the ladder's, for a rung) | — | its own, or its ladder's |
| `ladder` | a recovery ladder holds the instance, from its claim's grant until just before it releases its key | its claim's request | — | its own |

`policy_run` and `direct_run` always carry both `request_id` and `package_id`. The global pause's
"finishing" is read from it: an instance that still shows `policy_run` is finishing.

**More than one at once.** An activity that runs on another one's key (a ladder's rung run, its
emulator restart) begins inside it, and the instance's key can pass from one activity to the next
while the first is still ending (an emulator control hands it to its startup package). The status
then shows one:

1. an activity that took the instance's key itself (its lease or its claim, column "On the key
   of": its own) before one that runs on another activity's key;
2. among those that rank the same, the one that began last (the order in which they began, not
   their `since_unix_ms`, which follows the wall clock).

So a ladder shows over its rung's `host_run` and over its emulator restart, and when a control
hands the key to its startup package the package's `host_run` shows. The rule is the key's: the
activity that holds the instance's lease or claim is what the instance does and what decides when
it is free again, and an activity on a borrowed key is one step of it.

The runtime client's methods (Workflow #429 R-0c, register §1.216 R0C-1): `run_instance_task`,
`stop_instance_run`, `edit_pack_schedule`, `edit_resource_target`, `routine_summary` and
`pack_schedule_view`, one per kind above; `configure_settings` and `apply_resource_targets` take
`expected_version` and send it as given (absent when `None`), and `configure_settings` returns
`config_version` beside the settings; `runtime_fact_snapshot_versioned` returns the snapshot
with its `config_version` (FACT-PREFIX: `runtime_fact_snapshot_by_prefixes` and `runtime_fact_snapshot_kept` return a read by key prefixes with it too, a `RuntimeFactRead`). `run_instance_task` mints the holder on its connection, always names
`response_deadline_ms` (1 ms to the contained task's maximum, else
`invalid_contained_task_response_deadline` before anything is sent) and waits for its receipt
the deadline plus the reset's wait plus the IO margin, since the Runtime resets the device
before it writes a cancelled run's receipt; the reset's wait is an `Input` `reset`'s, twice the
backend-open bound plus the IO margin. A cancelled run is the error its reason maps to, as for
`RunContainedTask`, and neither then nor after a receipt timeout does the client send
`SafeReset` or `CancelContainedTask` (both are the Lab's; the Runtime resets the device
itself). A receipt timeout latches the client's connection, as every receipt timeout does, so
the caller reads `Status`' `activity` and sends `StopInstanceRun` on a new connection.
`stop_instance_run` returns the stop with the completed receipt's outcome unchanged
(`StoppedRun {stopped, outcome}`), so a failed reset's code reaches the caller wherever R-6
puts it in the outcome; it waits `wait_ms` plus the reset's wait plus the IO margin, since the
Runtime resets the device before it writes a settled stop's receipt, and refuses as unexpected
an answer for another run, or a `reset` that contradicts `settled`. `edit_resource_target`,
`routine_summary` and `pack_schedule_view` refuse an answer that names another instance, and
the two reads report a Runtime that drops the connection on them as
`runtime_operation_unsupported`, as `StartReport` does.

The kinds `ControlEmulatorInstance`, `SelfCheckInstance` and `ApplicationLifecycle` move
to the general instructions in the same slice: each acts only on what is bound to the
instance, so the workbench sends them without the Lab. The move changes no behaviour
before U-6 (the gate marks and never refuses; the origin gates of `validate()` stayed until
Workflow #434 LAB-6S1b deleted them). They stay general: the clean mapping below did not move them to actinglab, and since
Workflow #434 LAB-7 (0.12.168) the Lab's core rows `emu start|stop|restart` and `emu selfcheck`,
which replaced actingctl's emulator and self-check subcommands, send them; where any wording
still read otherwise, this section would supersede it.
`RunContainedTask` (a package by its path), `CancelContainedTask` with the client's own
`SafeReset`, `Input`, the leases, `RunContainedLabOperation`, `LoadPack`, `UnloadPack`,
the signatures and `ReleaseLabPin` stay in option two.

### Player hold request kinds

Workflow #429 R-7a (register §1.233, since 0.12.35; `runtime-client` revision 4;
[player-hold.md](player-hold.md)): a person takes one instance away from the Runtime and gives
it back. Like R-0's kinds this is the wire shape first: Runtime 0.12.35 refuses both kinds
`not_implemented` (Denied, recording nothing, `operation` `acquire_player_hold` or
`release_player_hold`) on all four channels, after the contract's checks only (the instance
alias, the drain bounds or the expectation, and until Workflow #434 LAB-6S1b the source gate);
R-7b adds the behaviour. Shapes:
`crates/actingcommand-contract`, `runtime/player_hold.rs`.

| Kind or member | Block | Class | Shape | Answer | Behaviour | G14 |
|---|---|---|---|---|---|---|
| `AcquirePlayerHold` | general | instruction (close the instance's gate, drain its runs, hand the device back) | `{instance_alias, drain_timeout_ms}`, `1_000..=600_000` (`invalid_player_hold_drain_timeout`); source gate `(User, Ui)`, `(Cli, Cli)`, `(Lab, Lab)` (`invalid_player_hold_origin`) until Workflow #434 LAB-6S1b deleted it | `PlayerHoldAcquired {hold, drained}`, inline beside `kind`, once the hold is `held`; success `request_acquire_player_hold_completed` | R-7b | yes |
| `ReleasePlayerHold` | general | instruction (give the instance back; reconnect it when no pause holds it) | `{instance_alias, expected: {owner_epoch, hold_id, revision}, startup_package?: run \| skip}` (revision 0: `invalid_player_hold_expectation`); the same source gate; no channel limit (Alice's ruling 135) | `PlayerHoldReleased {instance_alias, hold_id, revision, next, selfcheck?, startup_package, startup_package_withheld?, pauses_at_end?}`, inline beside `kind`; success `request_release_player_hold_completed` | R-7b | yes |
| `RuntimeInstanceStatus.player_hold?`, `.player_hold_operation?`, `.control?` | — | — | the hold, the last accepted operation of the epoch, and the control gates `{code, dispatch, device}` that only `RuntimeControlPlaneStatus::with_derived_control()` fills from the same status's members; `validate` refuses a `control` that disagrees (`invalid_runtime_instance_control`) | absent in every answer of 0.12.35 | R-7b fills them and raises `runtime-client` `min` to 4 | — |
| `RuntimeStartReport.player_holds_restored?`, `.player_holds_dropped?`, `.player_hold_not_durable?` | — | — | the aliases restored and dropped at the start, and whether the tag patterns keep `host.player_hold`; absent when empty or `false` | absent in every answer of 0.12.35 | R-7b | — |

The client (`runtime-client` 4): `prepare_acquire_player_hold` and
`prepare_release_player_hold` fix a request without writing anything;
`submit_acquire_player_hold` and `submit_release_player_hold` write it once on the handle that
prepared it; `acquire_player_hold` and `release_player_hold` do both. The socket read timeout of
the acquire is `drain_timeout_ms + 30 000 + 30 000 + IO`, of the release `33 000 + IO`; each has
a receipt-read deadline of its formula without the IO margin, cut to the session's deadline, so a
receipt that never comes is `runtime_receipt_timeout`. A receipt lost after the frame was written
(the connection ended before the receipt header, or the deadline passed) is settled once from
`Status` by the contract's `settle_player_hold`: `runtime_player_hold_settled`,
`runtime_player_hold_unconfirmed`, or `runtime_operation_unsupported` (an older Runtime dropped
the frame), each with `player_hold_settlement()` and `player_hold_attempt()`; nothing is ever sent
again. A Runtime that declares at most 3 drops either request: the client reconnects in the same
epoch and reports `runtime_operation_unsupported` with the handle usable.

### Goal request kinds

Workflow #463 V3, which is Workflow #455 G-R2b with the variables in it (register §1.383, since
0.12.61; `runtime-client` revision 9; [resource-targets.md](resource-targets.md), "One value by
name"; [package-variables.md](package-variables.md), "Reading and setting a value by name"): one
application's goals, read and set by name. Shapes: `crates/actingcommand-contract`,
`runtime/goals.rs`. Both kinds are on the console's list.

| Kind | Block | Class | Shape | Answer |
|---|---|---|---|---|
| `GoalView` | general | read (memory only, records nothing) | `{instance_alias}` | `GoalViewed {view}`: `instance_alias`, `game_id`, `version` (the sequence of the `fact.published` that holds the application's `session.resource_targets` record, `0` without one; Workflow #455 RR2, since 0.12.94: the greater of that and the sequence that holds its `session.goal_records` record, "One version for the page" below: the next `expected_version`), `declaration` (`absent`, `accepted`, `refused` with its sha256 and first `standard_pack_problem` and pointer, `unreadable`, `not_read` without a composed standard pack, or, for a page that lists nothing, `not_checked_yet`, `root_failing` with the failed file's `path` and the reader's first problem and pointer or the operating system's `io_kind`, or `no_schedule`), `entries`, `orphans`, `remedy_parameters`, `other_targets`, `targets` (the resource target view) |
| `EditGoal` | general | instruction | `{instance_alias, expected_version?, op}`, `op` `{kind: set, name, value_json}` or `{kind: clear, name}` | `GoalEdited {version, event_id, replayed, replaced_target_id?}` |
| `GoalPageView` (Workflow #455 RR4b-1, since 0.12.104, `runtime-client` 15) | general | read (memory and the fact store, records nothing) | `{instance_alias, part, cursor?, limit?, with_book?}`, `part` `{part: records}`, `{part: options, entry}` or `{part: positions, entry, ladder}`, `ladder` `{of: class, class, column}` or `{of: key, key, column, sub?}`, `limit` 1 to 512; Workflow #455 RR4b-2 with RR4b-L (since 0.12.105, `runtime-client` 16): also `{part: needs}`, `{part: items}` or `{part: lines}`; Workflow #522 BOOK-B5-3 (since 0.12.193, `runtime-client` 41): `with_book`, which holdings of `needs` came from the resource book | `GoalPageViewed {page}`: "The goal page in pages" and "The goal page's needs and lines" below |

**The view** reads memory only: what the scheduler workbench keeps of the game root from one
check to the next (with a composed standard pack: the root's `goals.json` as its reader read it,
the judgement of its variables over the whole root and the variable table a dispatch reads), the
remedy table the last evaluation built (only when it is the one of the active catalog and of the
procedure manifest in place, as the next evaluation keeps it), the projection and the record; it
reads no package and no file. Until all of it is in memory (after a start, before the workbench's
first check of the root and the first evaluation) the declaration is `not_checked_yet` and nothing
is listed. Fix round 2 of #1731: one word per cause of a page that lists nothing, each also the
word every `EditGoal` is refused with: `not_checked_yet` only while what the page is judged by is
not in memory yet, which passes by itself (ask again after the next check); `root_failing` when the
workbench checks the game root and no check since the start could read it (the declaration names
the file its last check failed on with the reader's first problem and pointer, or the operating
system's `io_kind`, as the check's `standard_pack_root_invalid` or `standard_pack_root_unreadable`
record does): asking again does not help, the root must be repaired, and since the game is
uncomposed while its root fails no goal of the application is in effect, so no name is set or
cleared, a resource goal that needs no declaration (`{resource, at_least}`) neither; `no_schedule`
when the game has no standard pack root with `schedule.json`: there is nothing to check, the
composed catalog holds no rule and no pool of the game, and no name is set or cleared, a resource
goal that needs no declaration neither (no pool of the game is targetable). The entries, in order: each entry of the game's accepted `goals.json`, as its reader
read it (a heading and a note as they are; a resource entry with the target on its pool, the
pool's reading and the target's gap; a tier `not_built` with its default; a placement with its
variable, or `not_offered` when no package the active catalog binds on the application declares
it, with what the root declares of it), then each variable of the bound packages that no entry
places, in the order the packages declare them, a variable two packages declare once with both
(`packages`) and the root's other packages that declare it (`unbound_packages`). A variable shows
its declaration (`default_origin` `model` when it says so), its default, the stored value with
who set it (`set {unix_ms, channel, initiator?}`), the value the next dispatch hands its run
(`effective_json`, `source`), the dispatch's own `variable_problem` word with, when the word is
the root's judgement's, its detail (`variable_cause`), its state (`not_applied` when the run reads
the default with a word, the variable not applying in the game root included; `in_effect`
otherwise, `keys_left_out` included) and the stored keys the run leaves out. The values come from
the run's own resolution over the same projection and the variable table a dispatch reads; the
view judges no stored value itself. Workflow #500 SV-2 (Runtime 0.12.81, register §1.511): of a
variable a catalog task bound on the application carries a value for (its rule's `variables`),
when no stored value is applied, the rule of the task that runs decides the value, so the entry
names none: no `effective_json`, `source` or `display` (both are optional members; no shape
changes, and `runtime-client` does not move); with a stored value applied, the entry is as before,
since every dispatch then hands that value ([package-variables.md](package-variables.md), "A value
set on the application decides which rules run"). `orphans` are the stored values no entry shows (no tier, no
placement and no listed variable has the name: a value under a heading's name is one);
`remedy_parameters` are the bound packages' remedy parameters, read-only, with what the last
evaluation resolved; `other_targets` are the stored targets on no declared resource entry's pool.

**The edit.** First the page, read as the view reads it. Then, in one hold of the fact write
gate: the version compared (`fact_observation_version_conflict` with `current_version`; absent
compares nothing), and only then the checks, against the page and the record read there, which
they are about to change (so a request of another version is a version conflict whatever its name
and value): a name outside the entry name's form, or that no entry, variable, remedy parameter,
stored value, stored target or variable of the game root has, is `goal_value_invalid` with
`goal_problem` `name_unknown`; a `set` whose value is no JSON `value_not_json`; a page not in
memory yet `not_checked_yet` (nothing is known of the name: send the request again after the next
check; fix round 2: a root no check since the start could read `root_failing`, a game without
`schedule.json` `no_schedule`, for every name); for a `set`, a heading or a note `holds_no_value`
(from Workflow #455 RR1, 0.12.92, until RR2, 0.12.94, a `records` entry too; since RR2 it takes
its records, below); a tier `tier_not_built`; a remedy
parameter `remedy_parameter` (never written here); a variable that does not apply
`variable_not_applying` with its `variable_problem`; a name the root declares that no bound
package declares (a placement, or a variable of a package the catalog does not bind there)
`not_offered`; a variable's value judged by the dispatch's own function (`resolve_variable`, as
the application's stored entry), so a value is taken only when a dispatch would apply it whole,
and otherwise refused with that judgement's word as a write says it (`wrong_type`, `out_of_range`
and `off_step` with `range_min` and `range_max`, `not_an_option` (a key a dispatch would leave out
included), `key_repeated` and the ordered item's `json_pointer`, `count_out_of_range`); the
store's bound (`value_too_large`, 1024 bytes of canonical text); a resource entry's `{at_least}`
and an other target's `{resource, at_least}` (`by_unix_ms` is `deadline_unsupported`; another
member `wrong_type` at it; #503 GOAL-1, since 0.12.88: `resource` names the pool as the game
root's files write its id, a scheduling identifier, and any other text, a composed copy's
`<id>@<alias>` among them, is `wrong_type` at `/resource`; `at_least` from 1 to the pool's capacity, `out_of_range`;
`pool_not_targetable`, `pool_unvalued` with `pool_id`, which names the pool by that same id,
the one the page's targetable list names it by: [resource-targets.md](resource-targets.md), "A
target's pool"; #455 SL2, since 0.12.101: on a pool that writes `spend_line` the value is the
pool's line, which the list names whatever its producers with neither term required, so the same
check takes it, `by_unix_ms` and the range as on any pool, and the page shows its entry as any
resource entry's, with the pool's reading and the gap below the line, no member new:
[resource-targets.md](resource-targets.md), "A pool's line"). A `clear` removes what is stored under the
name whatever its entry is (a resource entry's target on its pool, else the entry row of the name,
else the target of that id); with nothing stored under it the name's own word answers
(`holds_no_value` for a heading or a note (from RR1 until RR2 a `records` entry too),
`tier_not_built`, `value_not_set` for a resource entry, a bound variable or, since RR2, an applied
`records` entry, `remedy_parameter`, `not_offered`, `name_unknown`). Then `record_unreadable` for
a v1 policy or rows no reader reads, `record_out_of_limits` for a 17th target or a 97th entry, one
row replaced, added or removed, the whole record read back by the v3 reader, and one
`fact.published` keeping the request's origin; `fact_observation_not_newer` as for every
observation. The row names the Runtime's clock at the request, the request's channel and, for the
Lab, the initiator its connection declared. A resource entry's `set` replaces the target on its
pool whatever its id (`replaced_target_id` names the one replaced). A refusal is Denied and
appends nothing.

**A records entry** (Workflow #455 RR2, since 0.12.94; register §1.537;
[standard-pack-goals.md](standard-pack-goals.md), "The records entry"). Its value is stored in the
application's own record of the key `session.goal_records`, which only this edit writes
([instance-fact-store.md](instance-fact-store.md), "Goal records facts"). A records entry applies
when its table is a table of the root's accepted `goal-tables.json` as the workbench keeps it for
the generation in force (the page reads it from memory, as it reads `goals.json`); one the root
does not apply (no such entry; its tables file absent, refused or without the table) answers as
an unknown name does. A `set` of an applied records entry takes a JSON array of 0 to
`max_records` records `{key, to}` held to the table, the words at their causes: a part not of the
form `wrong_type` at it (no array; a record no object, or with a member other than `key` and
`to`; a `key` no text; a `to` no object or naming nothing; a sub column's value no object or
naming no sub; a position no array of whole numbers), a key the table does not hold
`not_an_option`, a key twice `key_repeated` (at the later), more than `max_records`
`count_out_of_range` (0 to the bound), a column the key has no ladder for (a name no column of
the table has among them) or a position its ladder does not hold `out_of_range` (at the column
or the sub), a `to` whose canonical text passes 1024 bytes `value_too_large` (at the `to`, 0 to
1024), then, against the stored record, more than 128 records over the application
`record_out_of_limits` (0 to 128) and an unreadable record `record_unreadable`. The array replaces
the entry's records as a whole, where they stood; an empty one removes them (where the
application holds no record of the key at all, an empty array writes the header alone, the empty
record: it holds nothing, and a `clear` after it answers `value_not_set`). A `clear` of a name
under which records are stored removes them, whether or not the root declares an entry of that
name (the rule of a value left under a name, above); else the name is judged as before. Fix round
1 (the review): an unreadable stored record names nothing a `clear` could reach, so the `clear`
of a records entry the page declares, applied or not, rewrites the record as the header alone,
and a `set` then stores as on any application: the one state of this record that nothing else
ends has an end a person can reach. What it held is lost; it was no record a reader read. A
position against the account's progress and the prerequisites are not checked, on purpose: the
computing slice's. The rows name who set them as the other record's rows do; the record is read back by its
reader before it is published (a composed record that does not read back is Denied
`goal_records_record_invalid`, nothing appended, nothing latched), and an equal record is a
replay. `replaced_target_id` is absent.

**One version for the page** (Workflow #455 RR2, since 0.12.94). The `version` `GoalView` answers
is the greater of the sequences of the `fact.published` records that hold the application's
`session.resource_targets` and `session.goal_records` records, `0` without either; every
`EditGoal`'s `expected_version` is compared with it, so an edit of either record refuses a stale
edit of the other, and the conflict's `current_version` is that version with `fact_key` the key
of the record that holds it (`session.resource_targets` when neither is the later). `GoalEdited`'s
`version` is the page's version after the edit: the new record's sequence, or, for a replay, the
page's version as it was. No answer changes shape; an application without a goal records record
answers every byte as before.

**No value of a request stops the Runtime** (#503 GOAL-1, since 0.12.88; register §1.531). A value
the record cannot hold is refused under the gate before anything is composed, with
`goal_value_invalid` and its word. Should a composed record still not read back, that is a refusal
of the one request: Denied with `resource_targets_record_invalid` (an error, its daemon line written
as before), nothing appended, the stored record as it was, nothing latched; the Runtime and its
other instances go on. Until 0.12.88 it latched the Runtime's fatal state (on 11-27 a copy's id in
an other target's `resource` did, and the watchdog started the Runtime again). A fatal that only a
fault of the Runtime reaches (its ledger, its store, a lock, the encoding of a record it built) or
that lies after the append stays fatal, here and in `ApplyResourceTargets`.

The client (`runtime-client` 9): `goal_view` and `edit_goal`. A Runtime that declares at most 8
drops either request: the read reports `runtime_operation_unsupported`; the instruction a
transport failure, whose effect `GoalView` reads back before it is sent again.

**The goal page in pages** (Workflow #455 RR4b-1, since 0.12.104; register §1.557;
`runtime-client` 15). `GoalView` is frozen: its request and answer stay byte for byte those of
revision 14, a `records` entry still unlisted, because its types refuse unknown members and the
Runtime cannot tell a client's revision, so a member added there would break the installed
console on the first page that carried it. What the goal page says of records is the answer of one
other read, `GoalPageView`, which no client of 14 sends. It reads, as `GoalView` does, what the
workbench keeps of the game root, then, under the policy outcome gate, the policy and the fact
write gate (the locks under which the evaluation computes the needs from the records), the
authoritative projection, the remedy table, the instance's two goal records and its progress lists.
A page not in memory yet answers `GoalView`'s word (`not_checked_yet`, `root_failing` or
`no_schedule`) and no row. Fix round 1: a page whose `declaration.state` is one of those three,
not the state of a page in memory, holds nothing of its part, whatever its `tables` says; a client
neither ends a part on it nor keeps anything of it, and reads the part again from its first page
later; a request with a cursor that meets such a state is refused (below). The page:
`instance_alias`, `game_id`, `version` (`GoalView`'s, the next `expected_version`),
`declaration` (as `GoalView` says it), `tables` (what the workbench
holds of `goal-tables.json`: `absent`, `accepted` with its sha256, `refused` with its sha256 and
first problem and pointer, `unreadable`, `not_read`), `read_at_unix_ms`, `fresh_until_unix_ms`
(`records` and `options`: the earliest expiry of the lists read), `records_state` (`records`:
`absent`, `read` or `unreadable`), `ladder` (`positions`: `{source: class|own, class?,
positions}`), `rows`, `rows_total`, `cut` (`count` or `bytes`) and `next`.

- *`records`*: for each `records` entry of the accepted `goals.json` in file order its row `{row:
  entry, name, declared: true, after_entry?, entry, applies, problem?, records_total}`
  (`after_entry` the entry before it, any type; `applies` whether its table is a table of the
  accepted tables, else `problem` `name_unknown`), then its stored records in their order; then,
  for each name the stored records hold that no records entry declares, in stored order, its row
  (`declared: false`) and its records. A record: `{row: record, entry, key, key_name?, to, set,
  applied, problem?, held?, lanes, texts_left_out?}`: `to` the stored canonical target as an
  object; `applied` and `problem` the needs' own judgement of it (the edit's word, or `key_repeated`
  for a key an earlier stored record of the same table names); `held` `{state: held|not_held|
  unknown, fact_key?, unknown_reason?}` from the table's `held_by` list as the walk judges it; one
  lane for each ladder the walk takes, in the table's order (fix round 1: its columns as the file
  writes them and, in a column of `per: "sub"`, its subs as the column writes them; a lane only a
  prerequisite raised in its column's place), `{column, sub?, column_name?, sub_name?, source:
  class|own,
  target?, raised_to?, current?, unknown?, conditions?}`, each position `{index, position, said?}`:
  `target` the record's own (absent for a lane only a prerequisite raised), `raised_to` where a
  prerequisite of another column takes it beyond its target, `current` the key's position, else
  `unknown` with the walk's note (`goal_records_progress_unknown` with `fact_key` and
  `unknown_reason`, `goal_records_row_missing`, `goal_records_reading_missing` with `reading`,
  `goal_records_position_unknown`); a key not held, or whose held state is not known, has its
  targets and no current. These are what the needs' computation reads, by the one walk both call,
  over the same inputs; between an edit of the records and the next evaluation they are the edited
  records walked against the lists now. No amount of what a record lacks is answered.
- *`options`* of a records entry the root applies: its table's `{row: column, column, name?, per,
  subs?, requires}` (each requirement `{column, at_least, at_least_said?, from?, from_said?}` or
  `{condition, name?}`), then `{row: class, class, name?}`, then `{row: key, key, name?, class,
  held, lanes}`, each in file order; a key's lane `{column, sub?, source, positions, current?,
  unknown?}`, its current position read as the walk reads it, for a key held. Default `limit` 64.
- *`positions`* of one ladder: `{row: position, index, position, said?}` for each position; a
  class's ladder (`{of: class}`) is read once for every key of the class. Default `limit` 512.

A text (`name`, `key_name`, `said`, ...) is an object of locale to string in the order the pack
wrote them; the Runtime chooses no language and invents no name, and says a position only through
the pack's own lists ([standard-pack-goal-tables.md](standard-pack-goal-tables.md), "Names for
people"); what the pack names nothing has no such member. **The page rule.** The rows after the
cursor, at most `limit`, cut before the row that would make the serialized page pass 786,432 bytes
(768 KiB), at least one row; a row is at most 262,144 bytes, and a record row that would pass it is
answered without its texts (`texts_left_out: true`); `next` is present exactly when rows remain.
**The cursor** `{records_version?, tables_sha256?, entries_sha256, part_sha256, after}` is sent
back as it came. It refuses instead of mixing two states: one of the part `records` whose
`records_version` (the sequence of the `fact.published` holding `session.goal_records`, 0 without
one) is no longer the record's is `goal_page_view_records_moved`; any part's whose `tables_sha256`
(the accepted tables') or `entries_sha256` (the root's records entries: name, table, `max_records`,
in file order) moved is `goal_page_view_declaration_moved`; each Denied with `current_version`,
and the reader reads the part again from its first page. A cursor of `options` or `positions`
carries no records version: an edit of the records between two of their pages is answered with the
next page. Fix round 1: a cursor that meets a page not in memory (above) is
`goal_page_view_declaration_absent`, Denied with `goal_problem` (the state's word,
`not_checked_yet`, `root_failing` or `no_schedule`) and `current_version`: the declaration did not
move, so a client keeps what it kept under the tables' sha256 and reads the part again from its
first page once a first page (or `GoalView`) says the declaration is in memory; a request without a
cursor is answered with the state and no row. A part, limit or cursor of the wrong form, a cursor
of another part (its `part_sha256`) or one past the part's rows is `invalid_goal_page_view`; a
part that names what the root does not
have is `goal_page_view_refused` with the edit's words at the part's pointer (`name_unknown` at
`/part/entry`, `not_an_option` at `/part/ladder/key` or `/part/ladder/class`, `out_of_range` at
`/part/ladder/column` or `/part/ladder/sub`). A completed receipt carries
`request_goal_page_view_completed`. The client (`runtime-client` 15): `goal_page_view(alias, part,
cursor, limit)`; a Runtime of 14 or lower cannot decode the kind and drops the connection, which the
client reports as `runtime_operation_unsupported`. A console then shows the page of 14 (records
hidden), asking once per owner epoch; it keeps a table's options by instance, entry and tables'
sha256 and a ladder's positions by ladder and sha256, and drops what it kept under the old sha256
on `goal_page_view_declaration_moved`. In codes mode (the console's default detail) a refusal of
this read keeps `goal_problem`, a registered word, and `current_version`, which a denied receipt
keeps at its top in every detail mode (as for `fact_observation_version_conflict`), but not
`json_pointer`: a console that shows the pointer of `goal_page_view_refused` asks this read with
`detail: full`. A known limit (fix round 1, register §1.557): every page holds the policy outcome
gate, the policy, the fact write gate and the fact store's lock while it builds and measures its
rows, and `positions` takes them and the projection too though it reads only the tables; so a
console reads a part when it shows it and again after an edit or a refusal, and never polls pages
in a loop.

**The goal page's needs and lines** (Workflow #455 RR4b-2 with RR4b-L, since 0.12.105; register
§1.562; `runtime-client` 16). Three more parts of `GoalPageView`, which no client of 15 sends; every
part of 15 and every other answer is as before, byte for byte. They take no gate, make no
projection and compute no need: they read the instance as the policy inputs configure it, what the
workbench keeps of the game root and the procedure manifest's digest (as `records` does before its
gates), then under the policy's lock alone the catalogue in force, whether the remedy table is the
one the next evaluation keeps (judged on the table where the policy keeps it: no table is copied
under the lock, which is the evaluation's) and the copy of what the last evaluation handed out for
the part, then under the fact store's lock alone the instance's two goal records. A page not in
memory is answered as above (its word and no row; with a cursor
`goal_page_view_declaration_absent`). So a console may read these three parts whenever it shows
them; the parts of 15 hold four locks and a projection (the known limit above) and are not polled.

*What is kept.* Each evaluated cycle's evaluation hands out, for each instance whose set of the
stored records it stacked on the instance's goals, that set and the numbers of each goal's
`goal_records_need` with the catalogue tasks whose resource term carried it, exactly as it computed
them for its decisions; and (fix round 1) the lines in effect its benefit gate judged by, on each
instance, by catalogue pool, with their amounts. Once the evaluation's decisions stand (after a
second judgement of the round, as the needs are), the policy host notes on each such line the tasks
whose decision carries `spend_line_pressed` for its pool, reading the decisions and changing none.
Nothing more is computed for it, and no decision, reason, identity, wake or record changes. The
policy host keeps the latest beside the not-run explanation and replaces it at each evaluated
cycle; nothing is stored, and a start begins with none.

- *`needs`*: the row `{row: set, evaluated_at_unix_ms, identity, tables_sha256?,
  records_set_at_unix_ms, fresh_until_unix_ms?, current}` (`identity` the set's, which its decisions
  hash; `current` whether the stored `session.goal_records` record is still the one the set was
  computed from and the accepted tables in force still have its sha256: false between an edit or a
  new tables file and the next evaluation; it looks at the stored records and the tables only, so
  it stays true when a stock goal is edited or a new reading arrives, which the next evaluation's
  numbers show); then for each pool of the set, by its id, `{row: pool,
  pool_id, item?, kind, need, made?, goal?, lifted, lifted_total}`: `item` the first item of the
  accepted tables in force on the pool, `kind` `lands`, `covered`, `unsplit` or `making` (with
  `made`, the made part) and `need` the set's, `goal` the numbers of the `goal_records_need` of the
  goal the evaluation stacked the need on, `{needed, made?, stock, held?, to_characters?, gap?,
  pending?}` (`needed` and `made` as the reason says them: a stored goal on a `making` pool stacks
  the part its holding covers, without `made`; `pending` `missing`, `expired`, `low_confidence`,
  `invalid_value` or `unresolved` where the reason says `pending`), absent where no goal carries
  the need (a `covered` or `unsplit` pool without a stored goal, a v1 or unreadable stored record, a
  made part with no maker on the instance); `lifted` the tasks whose term carried that reason, in
  catalogue order, at most 256, `lifted_total` in all, rules that are no candidates on the instance
  included, a disabled one among them (the term is resolved for every catalogue task the
  instance's scope covers); then for each note of the set, in the order
  computed, `{row: note, code, entry?, key?, column?, fact_key?, reading?, unknown_reason?,
  goal_problem?, item?, pool_id?, condition?, need?}`, `code` the `goal_records_*` code its
  candidates' reason says it with. Default `limit` 512.
- *Which holdings came from the resource book* (Workflow #522 BOOK-B5-3, since 0.12.193;
  `runtime-client` 41; the coordinator's rulings of 12-26 on B5). On an application whose
  `scheduling.resource_book.enabled` is on, the evaluation may have taken a holding from what its runs
  booked and not from a reading ("The pools of an application", *The resource book*). Asked with
  `with_book: true`, the row `set` ends with `booked_pools`: the ids of the pools whose holding that
  evaluation took from the book when it worked out the numbers of these rows, each once, in the order
  of the `pool` rows; an empty list when it took none. One list says both kinds: a row's `goal.held`
  (with the `to_characters` and `gap` that follow from it) is a booked amount exactly when its pool is
  named, and a pool the taking apart of the needs reads, an item's with a recipe or one a making
  takes, is named when its holding, behind a `need`, a `made` or a `kind`, was a booked one, a goal on
  it or not. A pool whose key's row stopped has no known holding (`pending`, or the note
  `goal_records_holding_unknown`) and is not named. The set's identity does not cover the list: the
  same numbers from the book and from readings are one set, and the list goes empty at the first
  evaluation after the readings. It is the list of the row's own evaluation, so it says nothing of the
  `pool` rows of a later page answered from another one (another `evaluated_at_unix_ms`). The page
  reads what the evaluation handed out and no book, so asking changes nothing an evaluation reads.
  Without `with_book` (or with `false`) the request and the page are byte for byte those of revision
  40, whether the switch is on or off; every other part answers a page that asks as one that does not.
  A client sends it only to a Runtime whose manifest declares `runtime-client` 41 or later; an older
  one ends the connection (`runtime_operation_unsupported`).
- *`items`*: `{row: item, item, name?, pool?, recipe}` for each item of the accepted tables in force
  whose pool is a pool of the set or that a note of the set names, in file order. Default `limit`
  64.
- Without a set the two parts hold no row and say why in the page member `kept_state`:
  `not_evaluated` (no evaluated cycle since the start) or `no_records` (the last one had no set of
  the instance: it held no stored record of a records entry). The page member
  `evaluated_at_unix_ms` is the time of the evaluation the page was answered from, where there is
  one.
- *`lines`* (RR4b-L): `{row: line, target_id, pool, entry?, at_least, pressed?, pressed_total?}`
  for each target of the instance's stored `session.resource_targets` record as `GoalView` reads
  it, in stored order, whose pool, as the instance resolves it in the catalogue in force, writes
  `spend_line`, by the policy crate's one check (the one the evaluation leaves lines out of what it
  weighs by): the pool's line, whose gap on the goal page is how far below the line it is; every
  other target is a stock goal, whose gap is what is still to produce. `entry` is the first
  `resource` entry of `goals.json` on the pool. Fix round 1: `pressed` the tasks whose decision in
  the last evaluation carried `spend_line_pressed` for the pool on the instance, in catalogue order,
  at most 256, `pressed_total` in all, where that evaluation had this line in effect at this amount;
  an empty list says it judged the line and pressed nothing. A line it did not judge (stored, or
  set to another amount, since; not in effect then; no evaluation since the start) has neither
  member, so "nothing pressed" and "not yet judged" are told apart. The row carries no reading of
  the pool: the evaluation knows the amount there only where it pressed something, and the page
  already shows a line's reading among `GoalView`'s resource entries. The page carries the
  evaluation's `evaluated_at_unix_ms`, where there is one. Default `limit` 512.

The cursor of these parts carries `set_sha256`: `sha256:` and the set's identity (`needs`,
`items`), or the digest of the lines' ids, pools, entries and amounts (`lines`); no other part's
cursor carries it, and the request's check refuses it there or its absence here
(`invalid_goal_page_view`). A cursor whose rows were replaced (another set kept, none any more, or
the lines changed) is `goal_page_view_set_replaced`, Denied with `current_version`: the reader
reads the part again from its first page. A new evaluation that keeps a set of the same identity is
not refused: each page's `lifted`, `pressed` and `evaluated_at_unix_ms` are those of the evaluation
that answered it, and so are a pool row's `goal` numbers (`stock`, `held`, `gap` and the rest): two
pages under one identity may show the holdings of two evaluations. A moved declaration is
`goal_page_view_declaration_moved` as for every part.

### Effective handset bindings

`RuntimeClient::status_with_handset_bindings()` sends `Status` with `with_handset_bindings: true`
only on an explicit call. The caller first checks that the selected Runtime supports
`runtime-client` 50. Earlier readers reject unknown status members. The Runtime omits
`handset_bindings` unless this request asks for it, including on later reads of the same
connection. The project interface never asks for it.

On success, `handset_bindings` is an array in instance alias order. It comes from the same
registration sample as `instances`, under the same `owner_epoch`. Each physical handset instance
has one row with the following five required members:

- `instance_id` and `instance_alias` match the same instance in `instances`.
- `system` is `android` or `ios`.
- `device_group` is the registered group name, or `null` if none.
- `device_key` is the installation's [device fingerprint](device-binding.md), or `null` if unbound.
  Each member of a group of several carries the same system and bound key.

A disconnected phone retains its key. The read neither enumerates devices nor reads a binding
file. Failure to establish a binding fails the read; `[]` means no registered handset instances.
The client rejects a missing or unsolicited array and an answer from another owner epoch. When
comparing against a file, `verify_current_owner(state_root)` checks the client's root and the
complete Runtime discovery record again without switching owners. A read grants no write access.

### Conditional handset binding

Only the installed Lab's explicit binding operation sends `ApplyInstanceChange.expected_binding`
(`runtime-client` 51). The caller first checks the running owner and its installed capability.
The connection must be bound to `lab` without `via`, with a CLI, MCP, authoring or rescue initiator
and the installer's CLI envelope. The recorded channel is therefore `cli` or `mcp` under the usual
channel map. This does not admit an instruction on a UI connection.

The outer `config_sha256` names the exact configuration in use (`sha256:` followed by 64 lowercase
hex digits). No configuration file changes: omit `part`, `with_device` and `with_paused_tasks`.
The condition is a closed object; a null condition is invalid. It carries:

- `owner_epoch`, the `config.selection` record's `selection_observed_at_unix_ms`, the effective
  `config_version` and `overrides_observed_at_unix_ms` of `host.config_overrides` (explicit null
  if absent). These integer values must round-trip exactly.
- `registry_sha256`: SHA-256 of the bytes `actingcommand.handset-registry.v1` followed by LF and
  the compact UTF-8 JSON array of all [effective handset bindings](#effective-handset-bindings)
  sorted by alias. The field order is `instance_id`, `instance_alias`, `system`, `device_group`,
  `device_key`; the two nullable fields are never omitted.
- `source`, one exact row of that registry with no group (even a named group of one is excluded).
  `target` is `{"kind":"bind","device_key":"…"}` on the same system or `{"kind":"unbind"}`.
  No change of key is a no-op handled before submission. A key is an installation fingerprint,
  never an address, transport number or raw identifier.
- `previous_file`, either `{"kind":"absent"}` or `{"kind":"present","sha256":"…"}`, and
  `candidate_sha256` of the entire replacement. The two file digests and the registry digest are
  64 lowercase hex digits without a prefix. Only a dry run sends `stage_ms`, the positive numeric
  suffix of the staged binding file beside the live one. No path is accepted.

The dry run checks the candidate without changing anything. The live apply checks the same
selection, original registration, availability and exact new file again. Both replies use the
existing `InstanceChangeApplied`: the same configuration digest and `dry_run`, kind `change`,
the same instance id and alias, only `device_binding` changed and no device or task list.
A preflight success has no terminal event. A live success has one.

`prepare_handset_binding` fixes the request and correlation ids before the installer records
possible dispatch. `submit_handset_binding` consumes it on that same connection once. A lost
receipt is not an unsupported read and causes no reconnect, retry, restart or rollback.
The installer keeps ids and comparison digests, never the request, a binding row or a salt.
On a fresh connection to the same owner, `handset_binding_terminal` looks up the original pair
of ids in the ledger. It requires one `command.received` followed by exactly one
`command.validated` with effect `performed` or `command.rejected` with effect `not_performed`,
linked to that instance. The terminal sequence and event id must match any original receipt.
Absent or conflicting evidence stays unresolved. A terminal alone does not establish which
files and registration are current; the caller checks both again.

### Conditional handset group binding

Only an installed Lab that verified the running owner supports `runtime-client` 52 may send
`ApplyInstanceChange.expected_group_binding`. It uses the same channel, unchanged configuration,
preflight and single submission as a [conditional handset binding](#conditional-handset-binding).
The object replaces `expected_binding`: neither may be null or sent with the other. No configuration
part, device report or task list is requested. Omitting the new member preserves the old protocol.

The condition has revision 51's fields with these differences:

- `source` is a closed object with `device_group` and `members`. The group is named (1–64 bytes
  under the alias rules). Its complete, nonempty array of [handset rows](#effective-handset-bindings)
  is strictly increasing by alias, with distinct instance ids. Every row names that group, the same
  system and the same non-null device key. A named group of one uses this form too.
- `previous_file` must be present. The only target is `bind` to a different, unoccupied key for
  a single verified USB phone of the same system. A group cannot unbind, gain or lose members,
  or change their order in the configuration. Both preflight and apply verify the actual group
  and its members individually. A matching digest of the entire registry cannot confirm a subset.

`prepare_handset_group_binding` prepares one request for all the members. Only this form can
answer `HandsetGroupBindingApplied {dry_run, config_sha256, device_group, members, candidate_sha256}`.
Both hashes and the group name match the request. The answer's `members` are exactly the
confirmed `{instance_alias, instance_id}` pairs in the same order. No device key is returned.
The original completion code applies. A preflight has no terminal; one completed live apply
has one terminal. An individual instance change never answers a group request.

The smallest confirmed instance id, the group's [scheduling key](device-group.md), links the
command and its terminal, even when it is not the first alias. Individual `runtime.instance_bound`
records do not settle the command. On a missing receipt use the initial request and correlation
ids, that link and the same owner as above. Require the complete registration, file and selection
to agree with the terminal. Partial evidence remains unresolved; never submit again.

### Changing one instance while the Runtime runs

Workflow #513 B1-1a (since 0.12.131; `runtime-client` revision 21; the coordinator's shape):
`ApplyInstanceChange {config_sha256, part?, dry_run, with_paused_tasks?, with_device?, expected_binding?, expected_group_binding?}`
is a general instruction outside the `ui` list. Except for the [group form](#conditional-handset-group-binding),
it answers `InstanceChangeApplied {change}`: `{dry_run, config_sha256,
kind, instance_alias?, instance_id?, changed_members?, paused_tasks?, device?}` (`with_device` and
`device`: "A change of an entry", "The emulator"), `kind` one of `unchanged`, `add`,
`remove`, `change` and (Workflow #501 E1, `runtime-client` revision 38) `external_runners`, the one
change of no instance ("The external runners" below, `with_paused_tasks` and `paused_tasks` too).
The [conditional binding](#conditional-handset-binding) above has its own preflight and apply.
Without either binding condition, the Runtime
reads the file as its start reads its configuration (the same reader, assembly, adb requirement
and recognition bindings; Workflow #513 B1-1b: of the resource packages it admits the one
instance's alone, so a package of another instance broken on disk since the start is refused only
by the next start of the file) and compares it with the configuration in use:
each file's canonical form (its JSON, members unordered, nothing filled in), each without the one
instance's `instances[]` entry and its `policy.facts.instances` row, must be equal; a changed
instance's entry and row keep their indexes, an added instance's are the last of their lists, a
removed instance's may be anywhere (the place is the configuration order alone; else
`not_single_instance` with `instances` or `policy.facts.instances`). Every check of the candidate
that asks which instances are bound by discovery is answered with the candidate's own, as a start of
it would answer, never with the instances running. Its subsystems must be those in use, each on or
off for the same reason's code (their counts and notes are not compared; else `subsystems_changed`,
so the first instance bound by discovery takes the restart; Workflow #501 E1: whether the row
`external_runners` is on is not compared, since it follows the programs' files on disk and not the
configuration); over its file layer the instruction
values in effect are restored as a start restores them, and none of another instance or of no
instance may be dropped or superseded; the rows in effect outside that instance's rows and the
counts of instances must stay as they are. Workflow #515 CONFIG-PREFLIGHT: last, each configuration
fact an apply of the file records over them (`config.subsystems`, `host.config_overrides` when its
rows change, each `config.parameters.<fact section>` that changes) must be one the ledger takes,
checked as the apply checks it before it writes (`candidate_invalid`, the record's refusal its
cause: for a record list past its bound `runtime_fact_record_list_too_large` with `fact_key`,
`count` and `limit_count`), so a dry run refuses what the apply would. Workflow #515
CATALOG-PREFLIGHT: a dry run of an instance added, in composer mode, then composes the scheduler
workbench's rules with it bound beside the instances bound now; a composition refused as a whole
refuses it `candidate_invalid` (`alias` the instance) caused by `policy_catalog_compile_failed`
(`count` the instances composed, caused by the compiler's diagnostic with `actual_bytes` and
`limit_bytes`, or `count` and `limit_count`), as [standard-pack-schedule.md](standard-pack-schedule.md)
says ("A composition refused as a whole"); the apply does not compose. A dry run (`dry_run` `true`) names the candidate `part`,
a file name beside the configuration file of the form the Lab writes (`<file>.new-<digits>.part`;
never a path), whose sha256 must be `config_sha256` (a hash not of the form `sha256:` and 64
lowercase hexadecimal digits is refused `config_changed` before anything is read); it records
nothing and changes nothing. It is the exception to its class, whose requests G14 records with their
refusals: a dry run and its refusals write no record, while a connection bound to `ui` is refused at
the door and that refusal is recorded as G14 records every refusal there. A changed `instance_id` and
a private binding row that differs are refused
`unsupported_change`; an Android handset added is not (Workflow #513 B1-H1, since 0.12.134; the
coordinator's rulings of 12-05), nor since 0.12.197 an iOS one, nor a bound handset removed ("The
applications of one phone" below), and which members of a handset's entry may change "A change of an
entry" below says (since 0.12.196; none before). The rows are
compared by alias outside the one instance's: every other alias's row as in use (a file not read,
without a handset, binds nothing); the row of an instance added or removed is not compared (since
0.12.197: nothing that runs is bound by it), that of one changed is the same;
rows that differ are named by alias (`aliases`). A completed apply's rows and handsets are those in
use from then on. A
dry run reads the private binding file as it stands and takes no binding of its own, so it passes
an Android handset added before the file binds it; check-config and the apply judge the row, and an
apply may refuse what its dry run passed. Since 0.12.200 a file that is the one in use beside which one
handset's row alone differs is that handset bound anew ("A handset bound anew" below), which `devices
bind` and `devices unbind` ask for as they write it. Known limitation: until 0.12.200 always, and since
where that was left to the next start (the rows of a phone's group, a fence), such a row takes effect at the
next start; until then every dry run of another change answers `unsupported_change`, and the next `instance
add` takes the restart. Workflow #437 AG-1 (since 0.12.135; the coordinator's rulings of 12-05): an instance added
whose entry names a `device_group` another entry of the file names too is `unsupported_change`
(`alias` the added instance, `keys` its entry's `instances[<alias>].device_group`, `aliases` the
group's other members), judged by the entries alone after the
file's hash and before its assembly; the restart path's check-config judges the file. Since 0.12.197
a handset whose group's other members are handsets of its own device system is not refused so: it
joins them ("The applications of one phone" below). An instance counts as added
when the configuration in use has no entry of its alias, whatever else the file changes. The first
member of a group, alone in it, is
added as any instance. One `ApplyInstanceChange` runs at a time.

**The apply and the dry run** (Workflow #513 B1-1b, since 0.12.132; the coordinator's shape;
Runtime 0.12.131 serves the dry run alone and refuses every apply `unsupported_change`). An apply
(`dry_run` `false`) names no `part` (`candidate_name_invalid`): the Runtime reads its configuration
file itself, where its start read it, with the same reader, its sha256 `config_sha256`, and judges
it with the dry run's steps and checks. It applies one change: one emulator or fixture instance
(Workflow #513 B1-H1, since 0.12.134: or one Android handset the private binding file binds; since
0.12.197 one iOS handset too)
added whose entry declares `start_paused` (the first-start rule holds it: its id is not in
`host.start_pause_applied` and no pause holds its alias), alone on its device or, a handset, on its
phone beside others, or (Workflow #513
B1-3a, since 0.12.137) one removed, as "A removal" below says, or (Workflow #513 B1-4, since
0.12.192) one whose entry changed, as "A change of an entry" below says; anything else (no change,
a handset added that the file binds to no device) is
`unsupported_change`.
Only the added instance's resource package is admitted again; the recognition bindings' marks are
read again for the file's row of `config.subsystems`, which the apply records as read, while no
other instance's binding in memory is replaced (until the next start that row may say otherwise
of another instance). Every refusal comes before anything is written: for an entry bound by
discovery, one discovery of the Runtime's own (the start's surface) and the start's resolution of
it (`discovery_failed` when it fails or finds the instance as a start refuses it; only that apply is
refused); the start's settings of the instance resolved (its startup package, configured emulator
start, stuck-recovery settings; a start's refusal is `candidate_invalid`); and every record the
apply writes, built and checked as the ledger takes it: the held pauses and applied rows one row
more each, each configuration fact, the instance's `runtime.instance_bound` (a discovered name or
version out of its bounds is `discovery_failed`, anything else of it `candidate_invalid`) and its
seeds (`candidate_invalid`, a seed key the file's policy facts declare for it among them). What only
the fact store answers at its write (the instance's scope past its bound, a record of another
snapshot active) is not checked before: a start of the file meets it at the same write. Then the
records: the instance's pause `instance.added` at stage `released` (`host.scheduling_pause`, then its
row of `host.start_pause_applied`) first, so a Runtime that ends after any record holds the instance
at its next start; then its `runtime.instance_bound`, and the configuration facts of the file
(`config.subsystems`, `config.selection`, the notes of its restored instruction values,
`host.config_overrides` when its rows changed, each `config.parameters.<section>` that changed). A
start writes the same records in its own order; no record kind is new. Then the instance is taken in
by the start's own step of each phase for one instance. Under the policy's lock, which every
evaluation reads its inputs under, so an evaluation sees all of the instance or none of it: its fact
seeds (they name it by alias, so their `fact.published` names no instance yet; no seed key is
invalidated by an event, so nothing reads that list for them), its registration with the policy
inputs and registered set, the remedy table and its variable table marked to be built again by the
next evaluation over those inputs, the configuration in effect, and its availability withheld for a
device. Workflow #513 B1-H1: an Android handset then joins the device state as a start's handsets
do (the first one starts the sampler), with the policy's lock let go and before its worker starts,
so a person's direct run on it, which reads no pause, passes the start gate from the first. Then
the monitor alias, the worker, the recognition binding and the process images. It is not prepared
(a person's resume reconnects it), and no other instance is paused or touched. Workflow #513 B1-H1:
the Android handset then joins the device-link watch as a start's handsets do, with the
configuration's gate let go and before `command.validated`, held as a start holds its handsets (its
link's restore leaves it alone until its resume, since 0.12.198): the first handset opens the watch; with a watch
running, a watch that lists the handset is started first and the running one stopped once it runs,
and one that cannot start (or that the provider does not open) leaves the running watch and only
that handset `unwatched` (`device_watch_failed` naming it by `device_label`) until a person's
self-check of it; a watch restarting lists it at its restart, and a failed watch leaves it
`unwatched` with the others. A running watch whose stop cannot be confirmed (the new watch is
stopped first), and a reader or a sampler that cannot start, stop the Runtime; its next start of the
two files reaches the same state. A game
no instance ran has its packages admitted once in the background, once a check of the scheduler
workbench composes with the instance (while a game root cannot be composed it keeps waiting, one
waiting admission per such apply, until a check does or the Runtime stops). A completed apply
answers its change (`dry_run` `false`) with `command.validated` as its terminal; from the first of
its records a failure is the Runtime's own and stops it, and the next start of the file reaches the
state the apply would have left. An apply records its command (the client's record,
`command.received`) first; its refusal records `command.rejected` and nothing else. An apply holds
the configuration's gate from its last checks to its end, so an instruction (`ConfigureSettings`),
the commit of a backend switch and a versioned read of the Runtime's facts wait for it, and it waits
there for an evaluation in progress to let the policy's lock go; nothing it does under that gate
reaches a device.

**A removal** (Workflow #513 B1-3a, since 0.12.137; the coordinator's rulings of 12-05 and 12-06;
no revision changes, no record kind or claim kind is new). An apply whose file differs from the
configuration in use by one instance's entry and row removed (anywhere in their lists) takes that
instance out of the running Runtime, without a restart and without touching another instance; the
standard is a start of the file, which holds nothing of it. Only an emulator or fixture instance in
no device group and (since 0.12.197; "The applications of one phone" below) a bound handset is
removed so: the removal of any other group's member (its entry names
a `device_group`; `keys` that member, `aliases` the group's other members, judged by the entries
before the file's assembly), of a handset bound to no device, and of an instance the Runtime does not
hold under that alias are
`unsupported_change` naming it, in a dry run and an apply alike, so they take the restart path. A
dry run answers the removal as any change; it never judges quiet. Every refusal comes before
anything is written or closed: the dry run's checks (the removed instance's instruction values are
dropped as a start drops them, and another instance's dropped or superseded refuses); the
instance's admission guard, taken without waiting (`instance_not_quiet` naming it while something
holds it); under the configuration's gate, the checks once more and every configuration fact built
and checked as the ledger takes it (`candidate_invalid`). The last refusal is the door (the
coordinator's ruling 77): the instance's quiet is judged and its door closed in one step, under the
queue-order lock of its device, which every request takes as it queues or is granted there, else
`instance_not_quiet` naming it, nothing waited for and nothing changed: paused at stage `released`,
no client's reset owed, no contained run, no policy run registered (held by its worker or left for
the reconciliation), and, under the scheduler's lock, no lease of its device, no entry waiting in its
queue but the Runtime's own routine ones its pause holds back (a ladder, a startup package; ruling
83: a person's or a client's request waiting there, or any other entry, keeps it not quiet) and, with
a session open, its device out of the takeover cool-down; the scheduler then retires the device. The
routine entries go with the removal: each ends as a request the scheduler refuses
`instance_unknown` ends (its `scheduler.denied`, its work forgotten); no thread waits on one. From
the door on the scheduler refuses every request of the device `instance_unknown`, as it refuses a
request naming an instance the Runtime does not hold, a request that resolved the alias before the
removal and reaches the scheduler after it among them: nothing is queued, prepared or granted there
and no scheduler state of the device is built again; an instance of that id added later opens the
device again. The requests that do not reach the scheduler check the instance again under the lock
they wait for (ruling 85): a keyless observation, once it holds the instance's admission guard (a
removal holds it to its end); an instance pause, under the pause persist gate; a monitor's
configure or clear, under the monitor registry's lock (the removal retires the alias there). An
instance removed meanwhile is `instance_unknown`, before a capture or recognition record and before
the kernel, before any pause row, or with the monitor command's `command.rejected` and nothing of
the monitor changed. From the door nothing turns back (ruling 80): every failure is the
Runtime's own and stops it, whatever instance it names (no boundary fences the removed instance in
its place), and the next start of the file reaches the state the removal would have left. The
instance's session is closed under its guard by the fenced close a dedicated close lease takes, the
one lease the retired device is granted, so a removal reaches its device under the configuration's
gate. A close that fails with its resources confirmed released is recorded as the current rules say
and the instance goes on out, the lease released before the instance leaves the registered set. A
close that leaves them unconfirmed (ruling 81) is recorded as the current rules record it (the
close's own failure, and the instance's fence when the close did not enter one), and then the
Runtime stops, the lease, the fence and the kernel's record of the close kept: a restart clears what
the process left, a removal cannot. Then the records: `host.scheduling_pause` without its pause; an
applied clear of its monitor when it has one (ruling 84: the record `monitor clear` writes, so
neither a start nor the alias added again brings the monitor back), after which the registry no
longer admits the alias (a probe read due before finds it gone and records nothing); then the file's
configuration facts (`config.subsystems`, `config.selection`, a `config_override_dropped` note per
instruction value of it, `host.config_overrides` when its rows changed, each
`config.parameters.<section>` that changed). `host.start_pause_applied` is not recorded again (the
coordinator's ruling 76): a start keeps the row of an id it does not configure until the fact's next
record drops it, and recording it again would make a start after a removal that stopped halfway
differ from a start after the completed one; only the first-start rule's memory of the id is
forgotten. Then memory: under the policy's lock, so an evaluation sees the instance whole or not at
all, the configuration in effect, its backend entry, its registration and instance table record (the
others' places numbered again by the file's order) and the policy inputs, the remedy table and its
variable table marked to be built again; then every other memory of it (its pause, the first-start
rule's, the idle planner's with `host.idle_state` when what it keeps changed, its recognition
binding, its worker, its device's scheduler state, a person's wait, a fence, an unavailability, an
entry block, the failure pairs, the ladder windows, the emulator watch's counts, the observe marks,
the touch history, a stopped run, the routine summary, the fact refresh recorder, the performance
measurement, and the performance control's level and rank of it, ruling 87: a level raised above
the global one is kept without a workload until a recovery) and the process images handed over
again. The task package suspensions (the coordinator's ruling 78): in composer mode, when no
instance of the file plays the removed instance's game any more, the packages the composition binds
for that game are forgotten with their suspensions, as a start of the file composes without the game
and never admits them; in configured mode the bindings are the configuration's, which a start admits
again, so their suspensions stay; the instance leaves what each suspension was copied for. The fact
store, the ledger's history and the decision memory are not touched, as a restart does not touch
them; the emulator is not stopped. A later instance on the same emulator is a new instance: nothing
of the removed one, a fence included, comes with it.

**The applications of one phone** (Workflow #513, since 0.12.197; no revision changes, no record kind
is new). A handset is added beside the applications already on its phone, in their `device_group`, and
a bound handset is removed, whether it is alone on its phone or not, each as "The apply and the dry
run" and "A removal" say and with this besides. No other application is paused, stopped or waited for,
but one alone on its phone may be fenced when another is to join it ("What it does to the others").

- **The device key stays.** A group is keyed by its smallest instance id, and a change moves no other
  member's key. A new id smaller than the others' is `other_instances_affected` (`keys`
  `instances[<alias>].instance_id`, `aliases` the others): nothing is changed and no restart is called
  for, the instance is to be added again under a new id, which is larger. The removal of the member
  whose id keys the others is `unsupported_change` (`keys` its `device_group`, `aliases` the others)
  and takes the restart path; alone on its phone it is removed as any other.
- **Nobody has the phone.** Both changes are made only while no application of the phone runs, holds
  or is lent its device, and none is under a realtime takeover or runs its battle out after one
  (`hold_reason`, with that hold's deadline `due_at_unix_ms`): else `instance_not_quiet`, `aliases` the
  application that has it (every other one of the phone when it cannot be told; none when it is the
  instance's own). A realtime takeover is handed back or declared normal by whoever holds it. Under
  `takeover.running_out` nobody holds one any more: the battle is let run out (the Runtime lifts the
  hold once it sees it over), its deadline is waited for, or a person resumes that application. A normal
  takeover of another application that does nothing at that moment stands in no change's way and stays.
  Nor is the phone held for a close not confirmed yet, of an application a handset joins or of the one
  removed while others stay (`instance_resources_fenced` the cause). The instance removed is itself
  paused at `released`, as for any removal. A dry run judges none of this.
- **The private binding file.** A dry run reads it as it stands and supposes what the change's own swap
  will leave there: a handset joining its phone bound to that phone, a removed one's row gone. An apply
  supposes nothing: a joining handset without its row, and a removed one's row left beside others of its
  phone, are what a start refuses (`candidate_invalid`); the row of one alone on its phone may stay.
- **What it does to the others.** An application alone on its phone keeps its session past its runs, one
  of several does not: before another joins, that session is closed, the one step of a join that
  reaches the device. A close that leaves its resources unconfirmed refuses the join
  (`instance_not_quiet`, `aliases` that application, the close's failure the cause) and fences that
  application, as any such close does, until a self-check of it passes: the one thing a refused join may
  change. The device-link watch is relisted for a handset added, as before; a removal stops or starts no
  watch while a handset is left, and no other link moves; the last one removed ends it.

**A handset bound anew** (Workflow #513 hot slice 6, since 0.12.200; no revision changes, no record kind
is new). A file that is the one in use, beside which the private binding row of one handset alone
differs (another phone, the same one bound again, a first one, none any more), is a `change` of that
handset whose one member is `device_binding`. The apply leaves what a start of the two files would:

- **Refused** `unsupported_change`: a second differing row (`aliases`), a row of the other device system.
  One member of a phone's group bound elsewhere or to none is what a start refuses (`candidate_invalid`),
  so the Lab puts such a file back, and `devices unbind` of a member is refused before the file is written;
  the group moved whole, which `devices bind` of any of it writes, is a second differing row and takes a
  restart.
- **Nobody has the phone**, judged by the apply alone, else `instance_not_quiet` and nothing changed: no
  run or lease of an application of the phone, no hold of one with a deadline (a takeover of either
  mode, `takeover.running_out`; `hold_reason`, `due_at_unix_ms`), no close of one not confirmed
  (`instance_resources_fenced` the cause), no request of a person or a client waiting for the handset, and
  no fence of it but one its own backends' failed open caused, which goes with the phone. A refusal with
  `instance_resources_fenced` among its causes is one a restart ends, and the Lab leaves its file to the
  next start. The handset need not be paused; a pause without a deadline stands, and nothing of the
  handset is opened while it does. One under no pause starts working on the phone it is bound to once it
  is prepared there: pause it first where it is not certain which phone it is.
- **What it does.** The session the handset keeps is closed; `runtime.instance_bound` and the
  configuration facts are recorded; its backend entry is replaced whole. The facts of the phone before
  (`device.link`, its screen, battery and thermal state, what was in front, the self-check) are dropped, as
  are the waits, counts and recoveries kept in memory of it, those of its tasks whose runs kept failing
  among them. A startup package of it that waits goes with it to the new phone, as a start would queue it
  again: no pause is asked for, so under none it runs there by itself once its turn comes. What is open on
  the phone before stays open: only the session is closed. An Android handset
  leaves the device-link watch and the device-state sampler and, bound, joins both again: a watch that
  lists it replaces the running one, and the last one bound to none ends it. Its availability is
  `device_link:unbound`, or `backend_selfcheck:unchecked` until the self-check its link's restore makes
  passes; an iOS one is prepared as at a start.
- **A failure after the first record** stops the Runtime; its next start reads the same two files.

**A change of an entry** (Workflow #513 B1-4, since 0.12.192; no revision changes, no record kind
is new). An apply whose file differs from the configuration in use by members of one instance's
entry, its alias and id as they were, changes the instance where it is: it stays registered, no
other instance is paused, stopped or touched, nothing is paused globally, and what the Runtime holds
of it afterwards is what a start of the file would hold, but for what the value of before had settled
already, which stays as after an instruction and which a start would settle anew: a random delay
already drawn for a due time (unless the change turns the delay off), a stuck-recovery cool-down
already running, the settings and the profile of a ladder already admitted, and, of a resource book
turned off, the keys booked meanwhile, unknown until they are read
([runtime-config.md](runtime-config.md)). The cooldown a failed switch before a run started
([device-group.md](device-group.md), "The member's switch cooldown"; five minutes by default) stays
too, where a restart drops it: after a change that repairs the `startup_package` which failed the
switch, the instance's scheduled tasks still wait for the cooldown's end, a person's direct run does
not. A setting changed starts nothing by itself: an emulator
whose `start_emulator` turned true is started when the emulator watch next finds it stopped (with
the watch off, not before the next start), not at once as a start does. The members fall in three
groups:

- taken whatever the instance does, a run reading each at its next use: `start_paused`,
  `resource_package`, `start_emulator`, `stuck_recovery`, `stuck_recovery_cooldown_secs`,
  `recovery_ladder_profile`, `scheduling`, `execution`, `idle`, `display_layout`,
  `display_safe_area`; but while a takeover of the instance is realtime (`RealtimeControl`),
  `execution`, `display_layout` and `display_safe_area` are `instance_not_quiet` naming it, `keys`
  those members and `hold_reason` the takeover's hold: the takeover judges by the package it loaded
  with the settings of before until it ends, which a change neither reaches nor touches (one declared
  realtime at the very moment of such a change may load the settings of before too). Once it is
  normal, handed back or past its deadline they are taken as ever;
- taken only while the instance is quiet: `application_id`, `recognition_package`,
  `startup_package`, since 0.12.197 `touch_backend` and `capture_backend` and, since 0.12.200,
  `instance_index`, `instance_name` and `nemu_app_index` ("The emulator" below). Quiet is a removal's
  quiet: paused at `released`, no client's reset owed, no
  contained run, no policy run registered, no lease of it and nothing of it waiting in its device's
  queue but the Runtime's own routine entries its pause holds back (a ladder, a startup package).
  A waiting startup package keeps its place and, once the pause ends, is the one the entry names then;
  it is cancelled when the change leaves it none. A waiting ladder keeps its place unless
  `application_id` or (since 0.12.200) the emulator changes: its return-home rung was bound to a package
  of the failed run's application when it was admitted, and the failure that raised it was the emulator's
  of before, so either change cancels every recovery of the instance
  still to come, as a restart keeps none: a queued ladder (`recovery_ladder_suppressed`
  `admission_denied`), one held for a cool-down's end, an unavailable instance's probe or an entry
  block, which ends (each `cooldown` once more), and a resource fence left without its ladder waits for
  a person with its rechecks. A changed `startup_package` or `recognition_package` alone cancels none:
  a ladder reads the startup package when it climbs and never the recognition package. Any pause
  at `released` counts, a takeover's too: whoever asks the change looks to whose it is, as the Lab
  does. Otherwise the apply is `instance_not_quiet` naming it, nothing waited for and nothing
  changed. A dry run never judges quiet, nor whether a takeover is realtime;
- taken by a restart alone, `unsupported_change` naming the instance and each such member by path
  (`keys`), in a dry run and an apply alike, whatever else the file changes with it: every other member
  (`instance_id`, `device` but for "An emulator and a phone" below, `device_group`, the adb and tool members), the
  instance's `policy.facts.instances` row, `application_id` of a handset or of a
  member of a device group, any member of a handset the private binding file binds no device to, and `start_paused` named `true` while the first-start rule was never
  applied to the instance (a start of the file would pause it). A file that leaves its two backends as
  they are but over which the backends in effect would be others is refused so too.

A bound handset's entry, an Android or an iOS one's alike (since 0.12.196; before, any change of it
took a restart), is changed as an emulator's in every member of the first two groups but
`application_id`, which a start checks with the handset's own members (an Android one's launch
component); its `device` and its private binding row must be as they were (an iOS one names no
backend). Its link and its device state are not touched, nor its session but by a changed backend, and
the quiet is that instance's own: what another member of its device runs or waits for neither refuses
the change nor ends for it.

A changed `application_id` takes the instance's admission guard, which is its device's, waiting 2 s
at most for a device step under way, another member's too (`instance_not_quiet` when it is not free by
then), and closes the session the instance still holds, on a dedicated close lease,
as a pause's hand-back does: the one step of a change that reaches a device, after every other
refusal and before any record; an entry the pause holds back is not ahead of that lease. A lease
refused (nothing closed, no fence), and a close that leaves its resources unconfirmed (recorded, the
instance fenced), refuse the change `instance_not_quiet` with that failure as its cause. That fence
ends as every fence does: the instance's next preparation whose self-check passes lifts it, the
reconnect of the pause's end or the fence's own periodic recheck
(`recovery_ladder.fence_recheck`) among them, and a restart keeps none. The next session, a person's
resume's reconnect first, opens with the new application; the application itself is neither stopped
nor started. Then the records a start of the file writes: the
instance's `runtime.instance_bound` for a changed application, then the configuration facts of the
file that changed; then memory, the file in use, and `command.validated`. From the first record on a
failure is the Runtime's own and stops it, and its next start of the file reaches the state the apply
would have left.

A changed `touch_backend` or `capture_backend` (Workflow #513 hot slice 4, since 0.12.197) goes the
application's way: the admission guard, the session closed, then the registration takes the backends in
effect over the file; nothing is opened, so the emulator may be stopped. **Its price**: whether the new
backends open is known only at the instance's next preparation, the reconnect of its pause's end or,
with the emulator stopped then, that of its next start, and the file is in place by then. A preparation
that fails leaves the instance unavailable with its code (`capture_backend_open_failed` for one), the
resume's `selfcheck` saying so: the pause stays lifted and nothing puts
the old backend back; changing the file back, the same way, does, to the values that file names (an
instruction the change superseded is not back with it). Until the new backends opened once, in a
preparation that passed or in a run, an input or an observation that opened both, no preparation that
fails starts a recovery ladder, as a switch's candidate that fails starts none; no failure counts toward
a `stability_warnings` trigger, and those counted before the change are dropped with it; and a resource
fence of the instance waits for a person with its rechecks: restarting an application mends no backend,
and on a phone it would stop the application in front, which may be another member's. **On a phone with
several applications** such a fence, of new backends whose close was not confirmed, holds the whole phone
while it waits: no other member gets it either until a recheck or a person's self-check of the instance
passes, or the Runtime is started again. Once the new backends opened, a later failure
starts the recovery it always does, the count beginning anew; a ladder already waiting behind the pause
keeps its place, and a
Runtime started again on the file prepares the instance as any start does, its ladder with it. Until then
nothing
says the instance is checked: the self-check facts of the backends before are dropped. (A
`ConfigureSettings` of the two keys opens and checks the new ones first and needs the emulator running,
[runtime-config.md](runtime-config.md), "Switching an instance's backends".) An instruction in effect on
a changed key follows the rule of every restore: the file changing the value it was set over supersedes
it (`config_override_superseded`) and the file's is in effect; an instruction on the backend the file
leaves as it was stays, unless the two then break the backends' pairing, which drops both. A backend
that ends the same closes nothing. A fence other backends do not remedy (there, "A fence a switch
remedies") refuses the change `instance_not_quiet` caused by `instance_resources_fenced`. When it came of
the backends in use, which cannot pass the self-check that would end it, no change of them goes through
while the Runtime runs, the change back neither: stop the Runtime, put the file in place, start it again
(a fence ends with the process). On a device of
several this member's session and registration alone are touched: with a session of it still open,
another member that holds the device or waits for it first refuses the change `instance_not_quiet`, as
does a device step of another member that goes on past those 2 s. The last question before anything is
recorded is whether a session of the instance is still open, which the registration would be changed
under: `instance_not_quiet` caused by `execution_endpoint_rebind_session_open`.

**The emulator** (Workflow #513, since 0.12.200; `runtime-client` revision 46; no record kind and no
code is new). A changed `instance_index`, `instance_name` or `nemu_app_index` puts the instance on the
emulator the file names, for one renumbered in the vendor's tool; the emulator may be stopped. The Runtime
follows the file alone: an emulator that got another number with the file unchanged, one an entry names by
its name too, is not followed; what is under its old number then holds the instance
([provider-startup.md](provider-startup.md), "The emulator under a number"), which this change ends. Two
emulators that exchanged their numbers are two entries changed (`not_single_instance`); without a restart
they are followed by one change at a time through a third number that no entry names: the first entry to
it, the second to the number the first left, the first to the one the second left, both paused until the
last is made. The vendor's tool must report an emulator under the number of each step, so the third is the
number of a spare emulator that really is there, running or stopped, not one nobody has; with no spare,
make one in the vendor's tool first or restart. An apply completes an entry bound by discovery as a start
does,
from one discovery of the Runtime's own (a dry run looks for nothing): a number or a name it does not
find, a name several emulators have and a tool that does not answer are `discovery_failed`
(`instance_discovery_no_match`, `instance_discovery_ambiguous`, `instance_discovery_unavailable` the
cause), the emulator of another entry `candidate_invalid` (`device_group_config_invalid`). Beside the
quiet, a realtime takeover of the instance, or a battle that runs out after one, refuses it
`instance_not_quiet` with `hold_reason` and that hold's `due_at_unix_ms`. Then it goes a changed backend's
way: the stream the Runtime keeps of the emulator before for the live views is taken down, the session
closed, `runtime.instance_bound` recorded with the configuration facts, and the whole registration replaced,
the backends in effect over it, an instruction's too. A refusal that comes after that stream was taken down
(the close's own) changes nothing else; the stream opens again. Nothing read of the emulator before is
kept: its self-check, connection, foreground and task facts, its counts and measurements, every
recovery its failures raised that is still to come, which would restart the new emulator for the one
before, and, as at a restart, the waits of the instance's tasks whose runs kept failing there and their being
set aside ([policy-suspension.md](policy-suspension.md)): such a task waits no longer for the time it had;
the pause, a waiting startup package and every reading of the account are the
instance's and stay. Whether the new
one opens is known at the next preparation, no failure starting a ladder before. An instance the start left
without an emulator ([provider-startup.md](provider-startup.md), "An entry the discovery does not resolve") is
given one the same way: `from` names neither number nor name, and the start's withdrawal of its availability
gives way to that of an instance not checked yet; a changed `application_id` alone records no
`runtime.instance_bound` of it, which is bound to nothing. **A fence** refuses it as
it refuses a changed backend: one left by a close that was not confirmed on the emulator before ends only
by a self-check that passes there or with the process, so once that emulator is gone the way out is a
restart: stop the Runtime, put the file in place, start it. An apply sent with `with_device` `true`
(`runtime-client` 46; `false`, its default, is not written) answers `device`: `{from, to, same_name}`,
each side `{kind, system?, instance_index?, instance_name?, running?}`: `kind` `emulator` or `handset`
(a handset's `system` `android` or `ios`; since 0.12.201, "An emulator and a phone" below), the number and name
the discovery gave (absent for an entry that gives its address), and whether it ran when last read
(absent when nothing read it). `same_name` compares names within one kind of device (two unnamed
emulators match): another name is taken all the same and `false` is a reason to look, since two emulators may
have one name and a person may rename one. The member goes to the client that asks alone: a request without
it is answered byte for byte as under revision 45.

**An emulator and a phone** (Workflow #513, since 0.12.201; no revision changes, no record kind and no code
is new). An entry that names its emulator (`instance_index`, `instance_name`) and becomes a phone's, an
Android or an iOS one the application has to itself, or a phone's entry that names an emulator, is a
`change` that goes the way of a changed emulator above in every step: the quiet, the takeover, the fence,
the stream and the session closed, the records, one registration replaced by the other. Every member of the
entry may change with it but its `instance_id`, its `device_group` and its policy row. The answer's `device`
names both, `same_name` `false` even when the start did not find the emulator and neither side has a name.
The apply leaves what a start of the two files would:

- **A pause with a deadline** does not permit a swap, even at `released`: a normal or realtime takeover,
  or a battle running out after one, is refused on apply as `instance_not_quiet` with `alias`, `hold_reason`
  and `due_at_unix_ms`. The pause stays in place.
- **The live display** must finish closing before the swap. A stream still open or closing after the
  bounded wait, or resources its close left unconfirmed, are `instance_not_quiet`. A successful swap
  carries no stream failure or retry delay to the new device.
- **Refused** `unsupported_change`, in a dry run and an apply alike: an entry that names a `device_group` in
  either file (the restart path, whatever the group holds), one phone for another by the entry, an
  emulator the entry gives the address of, and a phone the Runtime holds bound to no device; and by the
  apply alone a phone the private binding file binds to no device, which a dry run does not ask. The
  instance's own row of that file is not compared; the others' must be those in use. An entry that makes
  it the first or leaves none bound by discovery changes which subsystems run (`subsystems_changed`).
- **The phone.** An Android phone joins the device-state sampler and the device-link watch as an added one
  does, and leaves them as a removed one does; no other phone's link moves. An active sample or link step,
  including the report after a restore releases its lease, refuses the swap as `instance_not_quiet`.
  The Runtime checks before closing the session and again as it removes the phone from both machines.
  A step that began during the close can leave the idle session closed, but the original registration,
  watch, pause and configuration stay in place. No swap record is written. A list from before the swap
  cannot send commands or write facts for a later registration under the same alias.
  Nothing is opened on the new device: a person's resume prepares it. A phone that is not connected
  then refuses nothing: its link says so and the application waits for it.
- **What does not follow the application**: every fact of the device before (its `device.*` facts, by which an
  overview shows a phone, its self-check, what was in front), a fence, the waits and counts of its failures,
  every recovery still to come, a switch's cooldown, the touch history, performance measurements and the
  instance's temporary performance level. A start drops the same facts when the file names a different kind or
  device system than the last start's or change's. **What does**: its pause, a startup package waiting
  behind it, its readings, its goals, its calibration and its display settings; a rule written for one
  screen is not rewritten for the other.
- **Asleep.** One whose emulator the idle action had stopped still sleeps, and wakes on a phone by its startup
  package alone ([runtime-config.md](runtime-config.md), "What wakes an idle instance"). The emulator left is
  neither started nor stopped.

**A request that comes meanwhile** (since 0.12.205; of a handset bound anew, of a changed emulator and of an
emulator and a phone; no code is new). The close of the session takes time, and a request may join the
device's queue in it. What waits is looked at once more after the close, the last question before anything
is recorded. A person's or a client's request that waits by then refuses the change `instance_not_quiet`,
and so does an entry of the Runtime's own that is neither a ladder nor a startup package: a self-check it
queued (a fence's recheck, a probe of an unavailable instance, a link's restore) or an automatic start.
Then the session is closed, everything else is as it was, and what waited is served on the device it was
asked for; ask for the change again after it. With none waiting, no request is taken any more on the word
of the registration before: one that had named the instance before the change and reaches the queue after
that look, a direct run or a Lab operation that was reading its package meanwhile and a drill of the
recovery ladder among them, is Denied `runtime_instance_identity_mismatch` (`runtime_busy`; a Lab operation
says it as the failure of its stage `lease`, a switch of backends as the cause of its refusal), or, where
the emulator of after is not running, `instance_not_running` for a direct run, a reset, a command of the
application and a lease asked of the queue, which are asked that first. Nothing of it is sent to either
device, and asked again it goes to the device of after. The same emulator bound at another port is no such
change and denies nothing. The routine entries the quiet lets wait keep or lose their place as the change
says.

Every refusal is Denied `instance_change_refused` with `instance_change_problem`
(`candidate_name_invalid`, `candidate_unreadable`, `config_changed`, `candidate_invalid`,
`not_single_instance`, `other_instances_affected`, `checks_disagree`, `subsystems_changed`,
`unsupported_change`, `discovery_failed`, `instance_not_quiet`, `external_runner_in_use`) and, as
the problem names them, `alias`, `keys` (the key
paths or configuration keys; the subsystems for `subsystems_changed`), `aliases` (other instances
a change would reach; for `external_runner_in_use` those whose runs use the runner), `generation`
(until 0.12.200, of a Runtime of an A/B installation, which now does not start) and `hold_reason`
(the takeover or timed pause in the way, "A change of an entry"); a dry run's refusal records nothing. A failure of the Runtime's own while it
judges (its configuration's lock, its own instruction values) is no refusal of the candidate: it
fails the request as any request's own failure does.

**The external runners** (Workflow #501 E1, since 0.12.190; `runtime-client` revision 38; no record
kind is new; [runtime-config.md](runtime-config.md), "External runners"). The request also takes a
file that changes no instance: when no instance's entry or row differs and the two canonical forms
are equal without their top-level section `external_runners`, the change is `external_runners`, with
no `instance_alias` and no `instance_id`, and `changed_members` names each runner added, removed or
changed as `external_runners.<runner id>`, in identifier order (`external_runners` alone when one
file names the section, empty, and the other does not). An instance's part changed beside it, or any
other top-level key, is `not_single_instance` as before. A private binding row that differs does not
refuse this change, which is of no handset: the row still waits for the next start, and the next
change of an instance is still judged against the rows in use. A dry run makes the checks above,
the subsystem row and the parameter row `external_runners` alone free to differ; it does not judge
whether a runner is in use. An apply makes them too, builds and checks its records as the ledger
takes them, and refuses last: a run registered now, one prepared and waiting for its turn too, whose
own package names a runner the file removes or replaces is `external_runner_in_use`, `aliases` the
instances of those runs and `keys` the runners they name (`external_runners.<runner id>`), nothing
waited for, no run stopped and nothing changed. A runner added, and one that no registered run
names, is changed whatever runs, and so is one that differs in what no run reads alone: a member
written out at its default, or (External runners E3) its `label` and `describe`. External runners R2
(since 0.12.194): a run uses the runner of the kind its package names that is attached to its own
application, so each runner is asked of that application alone, and a run of another application that
names the same kind holds back nothing; a runner given to another application (`instance`) or another
folder (`home`) is replaced. And a runner whose program's process tree could not be confirmed empty
(`external_run_tree_unconfirmed`, of either `device_access`) is in use while its application is
fenced for it, though no run is registered, since what is left of the program may still run from that
folder: the same refusal, `aliases` that application, caused by its `instance_resources_fenced`; a
passing self-check, which lifts the fence, ends it, and a restart keeps neither. Two known limits of
that mark: after a restart of the Runtime nothing says that such a tree was left, and a lifted fence
proves the device (its capture and its input), not that the old processes are gone. Then the records a
start of the file writes: `config.subsystems`,
`config.selection`, `config.parameters.top_level`; the configuration in effect is replaced in one
move, `command.validated` is recorded, and the policy driver is woken once. No instance is paused,
no run is ended, no device is reached. A run that is prepared while the change is made reads the
section only once it is in effect, so it runs under the old section, with the change refused, or
under the new one, never under both: one that names a removed runner ends `external_runner_unknown`
before any layer of it runs, as one that names a runner never registered. From the first record on a
failure is the Runtime's own and stops it, and its next start of the file reaches the state the
apply would have left. **The tasks that waited for a runner** (External runners E4, since 0.12.192;
[policy-suspension.md](policy-suspension.md), "A pair whose runs keep failing", *Released by its
external runner*): with the section in effect, and before `command.validated`, the tasks that wait or
are set aside over a run that ended for want of a runner the file registers, new or with another
entry, are released, so the evaluation the change wakes may dispatch them (External runners R2: those
of the application that runner is attached to, over its kind, and no other's); nothing is recorded of
it, and a removal releases none. A task its own rule paused over such a run stays paused. An apply sent
with `with_paused_tasks` `true` (`runtime-client` revision 40; `false`, its default, is not written)
answers those as `paused_tasks`: `{instance_alias, task_id, external_runner}`, by task and then
application (`external_runner` the kind the package names), left out when there are none;
`LiftTaskPause` takes the same task and application. A dry run and every other change answer none.
The member goes to the client that asks for it alone: a request without it is answered byte for byte
as under revision 39.

**The client's receipt wait** (Workflow #513 B1-2 fix round 1, since 0.12.132; the coordinator's
ruling 32; no revision changes). The runtime client waits for the receipt of a dry run 30 s and
for that of an apply 180 s (which covers the one discovery, its process listing bounded at 60 s,
the wait for an evaluation to let the policy's lock go, and the records), each plus the
connection's IO timeout, as its other long requests do. A receipt that does not come in time is
`runtime_receipt_timeout`: an unconfirmed result, never "not applied".

### The rule a frame is judged under

Workflow #392 (since 0.12.137; `runtime-client` revision 22; the coordinator's rulings of 12-05;
[display-adapter.md](display-adapter.md) section 11): `DisplayRuleView {instance_alias, game,
frame_width, frame_height, base_width?, base_height?, rotation?, frame_id?}`, a general read on the
`ui` list (its first reader the console) that records nothing and touches no device, answers
`DisplayRuleViewed {view}`: `{rule_source, map_kind?, unresolved?, frame_rotation?}`.

- **What the caller gives.** `game` is the game of the package the caller asks about, and
  `base_width` x `base_height` that package's coordinate space when the caller knows it: both or
  neither (one alone is `invalid_frame_dimensions`). The Runtime does not guess the game: a game
  whose standard-pack root holds no directory or no `display-layout.json` declares no layout, as
  for a run or a Lab request of a package of that game, and the rule is the instance's or none.
- **Without a base** the Runtime takes the coordinate space of the game's packages it has
  admitted. The task package registry (the one the scheduling's package suspension reads) keeps,
  beside each package location's `package_id`, the game and the coordinate space (`resolution`)
  its admission read: the admission after the start and a scheduled run's preparation each set
  them with the entry; memory only, nothing recorded, published or written. They go with the entry:
  a later admission at the location replaces them, a refusal with a suspend code of the same
  package keeps them (a package suspended after it was admitted still counts) and one of another
  package drops them; nothing else removes an entry, and a restart starts without any. No other
  reader takes them: admission, suspension, its copies and lifts, and every decision of the
  evaluation are as before. The read
  takes that registry's lock alone, collects the coordinate spaces of the entries of `game`, and
  waits for no admission and starts none: one coordinate space is the base, and the answer is
  exactly the one given that base; none (no package of the game admitted yet, the admission after
  the start not having reached it included) is `unresolved` `display_map_unresolved` with
  `display_problem` `base_undeclared`; more than one is `unresolved` with `base_not_unique`; each
  at `stage` `display_map_build` with the frame's size (`frame_width`, `frame_height`) and no
  base's size, and with its `rule_source`. No game root file declares a game's coordinate space.
  With a base the read is as given. **`base_undeclared` can be passing** (the coordinator's
  rulings of 12-05, item 20): after every start (a deploy, a restart) the registry is empty until
  the admission after the start has read the bound packages (one after another, each within its
  own read budget), and where `scheduling.pack_admission.check_after_start` is false until a
  scheduled run's preparation of a package of the game; in that time a request without a base is
  answered `base_undeclared` (and, while the admission is part way, may first be answered from the
  packages admitted so far), so a caller asks again a little later. **A game's packages of two
  coordinate spaces** (item 21): the base is taken by game, not by instance, so while the registry
  holds admitted packages of the game of more than one coordinate space, every instance of that
  game is answered `base_not_unique` without a base, until a restart at the earliest; and a package
  location no binding names any more, or a package whose coordinate space changed and that no
  admission has read again, keeps the coordinate space it was admitted with until a restart.
- **The rule and the map.** The Runtime settles the rule as it settles a Lab request's for a
  package of `game` on the instance (the game root's own `display-layout.json`, else the instance's
  three keys, else none: `rule_source` `game_root`, `instance` or `none`) and builds the map of a
  frame of `frame_width` x `frame_height` for the base with the frame gate's own function, for a
  frame that shows itself (its display its own size, no crop) with the insets below: `map_kind`
  `identity`, `scale` or `translate` when the gate takes it, else
  `unresolved`, the gate's refusal itself (the coordinator's rulings of 12-05, item 18): the outcome
  the gate gives, serialized as an outcome always is, `{code, category, values}`, here
  `display_map_unresolved` (`error`) with its `display_problem`, its `stage` and the frame's and
  the base's sizes (`frame_width`, `frame_height`, `base_width`, `base_height`). For example, a
  request without a base before any package of the game is admitted answers
  `{"rule_source": "instance", "unresolved": {"code": "display_map_unresolved", "category":
  "error", "values": {"display_problem": "base_undeclared", "stage": "display_map_build",
  "frame_width": 2, "frame_height": 1}}}`. So the answer is what `observe --capture` concludes of
  such a frame.
- **Insets.** Every source is the configuration ([display-adapter.md](display-adapter.md) section
  9.3), read without a device: under a rule on the safe area an emulator that declares no device
  model takes 0 (the map is as on the screen), and a handset that declares none takes none, which
  the gate refuses `safe_area_unavailable`; a rule that measures nothing on the safe area takes
  none. None of these reads `rotation`: their insets are the same with it, without it and whatever
  it says. **An instance that declares a device model** (the coordinator's rulings of 12-05, item
  19) takes, under a rule on the safe area, the insets its declaration file gives the display at
  its rotation, which only a device's frame records: `rotation` is that rotation as the frame's
  capture geometry records it (`CaptureGeometry.rotation` of a run's `task.geometry_observed`
  record, `CaptureRotationObservation`, passed as recorded). Three cases:
  - `{"state": "observed", "rotation": ..., "source": ...}`: the Runtime reads the declarations
    with the same function and the same arguments as a run's frame of that size whose display is
    that size at that rotation (`display_safe_area.directory`, `check_interval_ms` and the model in
    effect), and answers as the frame gate judges such a frame: the map's kind under the insets
    found, or, when the declarations refuse it, the run's own refusal (`display_map_unresolved` at
    `display_map_build` with the frame's size and `safe_area_declaration_invalid`,
    `safe_area_model_repeated`, `safe_area_model_undeclared` or `safe_area_form_undeclared` with its
    path, other path or setting, as a run's frame is refused).
  - absent, or `{"state": "not_provided_by_source"}`: the rotation is unknown, which is no refusal
    of the request. Workflow #522 S5b (0.12.170): on an emulator instance (one bound to no
    handset), where the model's declaration file has exactly one form whose display is the frame's
    size, the Runtime takes that form's insets, as a run's frame from a source that records no
    rotation takes them, and answers as the gate judges the frame under them. Otherwise (two or
    more forms of that size, of other rotations, which it never chooses between; none; a
    declaration that refuses the model; or a handset, whose display turns both ways, the
    coordinator's ruling) the answer is `unresolved`
    `display_map_unresolved` with `display_problem` `rotation_unknown` at `display_map_build` with
    the frame's size, as before. **`rotation_unknown` does not say a run would be refused**: a
    run's frame that records its rotation takes the insets of that rotation; it says only that the
    Runtime cannot judge the frame without it.

  `observe --capture`, whose frame is read back from its picture and records no rotation, was
  refused `safe_area_unavailable` on such an instance until Workflow #522 S5; from 0.12.170 it
  takes the insets of the frame the Runtime captures for it, by the display and the rotation that
  frame's capture recorded, as a run's frame does ([display-adapter.md](display-adapter.md) section
  11). The answer carries no insets.
- **An instance's rule by `calibrated`** (Workflow #522, since 0.12.185;
  [display-adapter.md](display-adapter.md) section 15, "The entries that only read"): the factor is
  the one stored for a frame of that size, the stated `rotation` and the insets above, and the
  answer is the one a rule that gives that factor gets. Without a stored factor it is `unresolved`
  `display_map_unresolved` with `calibration_missing` at `display_map_build` with the frame's size.
  Here `rotation` counts on every instance: not stated, it matches only a factor measured on a
  source that records no rotation. The read opens the game root's calibration and the feature
  package of the instance's server; it measures nothing and records nothing.
- **The rotation of an observed frame** (since 0.12.198, `runtime-client` 45). A frame the Runtime
  answers a client has its size and no rotation, so a client that wants a frame of its own judged
  names it: `frame_id`, the `frame_id` of the observation's artifact, in place of `rotation` (with
  both the request is `invalid_arguments`). The Runtime takes the rotation that frame's capture
  recorded, not the display's rotation at the request, and answers as if it had been stated;
  `frame_rotation` says it, in the shape of `rotation` (`not_provided_by_source` when the frame's
  source records none). It holds the rotations of the latest 64 observed frames of each instance, in
  memory only: of a frame let go or observed before the start, of another instance or another size
  than the one asked, or of a frame that is a part of its display, `frame_rotation` is absent and the
  rotation is unknown, answered as when it is not stated. So an answer never rests on a rotation the
  frame did not record. A request without `frame_id` is answered as under revision 44, without the
  member.
- **Refusals.** An alias no instance has is Denied `instance_unknown`; a game root's
  `display-layout.json` that cannot be read or is not one refuses the read with the root's code
  (`standard_pack_root_unreadable`, `standard_pack_root_invalid`); a game that
  is no identifier is `invalid_arguments`, and a size with a side of 0, a base with one side or a
  base with a side of 0 `invalid_frame_dimensions`, each before anything is read; a `rotation` of
  the closed form is never refused (an unknown one is answered, above) but beside a `frame_id`. A
  client sends it only to a Runtime whose manifest declares `runtime-client` 22 or later, and
  `frame_id` only to one that declares 45 or later: an earlier one cannot decode the request.

### The pools of an application

POOL-VIEW (`runtime-client` revision 23; the coordinator's rulings P1 to P8): `PoolView
{instance_alias}`, a general read on the `ui` list (its first reader the console's resource bar)
that itself records nothing and stores nothing, answers `PoolViewed {view}`: `{instance_alias,
read_at_unix_ms, as_of_ledger_position, catalog_hash?, pools, pools_total}`, and `book_in_use` when it
is asked for the book.

- **What is read.** Each time it is asked, under the locks `ResourceTargetView` reads under (the
  policy outcome gate, the policy, the fact write gate, in that order): the authoritative
  projection at the latest ledger position (`as_of_ledger_position`), with the readings the
  Runtime computes of the pools read from rows of a list, and the active catalog
  (`catalog_hash`; absent, with no row, when none is active). Before the gates, from memory, the
  instance's game from the policy inputs (an alias they do not configure is Denied
  `resource_target_view_instance_unconfigured`) and the accepted `goal-tables.json` the scheduler
  workbench keeps of that game's root alone. No copy is stored and no fact is written; the request
  appends nothing itself. The projection's fact-store synchronization is that of every policy read
  (a pending `fact.invalidated` it finds is appended then, and wakes the scheduler).
- **Not the evaluation's pool values.** A row reads its pool as a resource target's observation
  does, from the latest reading: what a run dispatched since that reading consumed or produced is
  neither taken off nor added until a reading shows it, and a `static_snapshot` pool (the default
  without `value_source`) is given as its fact reads, where the evaluation reads the snapshot the
  policy inputs give it. Workflow #522 BOOK-B4a-3 (since 0.12.190): on an application whose
  `scheduling.resource_book.enabled` is on, the scheduler may read a key at what its runs booked since
  the reading, or as unknown. `current` here, `ResourceTargetView` and the goal page's observations
  still give the record and when it was read; a view that asks for it says beside `current` what the
  scheduler reads instead (*The resource book* below), and the pools of the other two are named as
  here. The needs the goal page shows are the last evaluation's own numbers, so there they may be
  booked ones; a page that asks for it says which ("The goal page's needs and lines",
  `booked_pools`).
- **The rows.** One for each pool of the catalog the application uses, in the catalog's order:
  each named once, as the game root's files write its id (a composed copy `<id>@<alias>` by
  `<id>`), resolved for the instance as a target of that name is; a pool whose scope does not
  cover the instance has no row. A row `{pool, source, fact_key?, current?, observed_at_unix_ms?,
  fresh_until_unix_ms?, pending?, capacity, regenerating?, valuation_name?, valuation_unit?,
  names?, book?}`:
  - `source` is `fact`, `list_rows` or `outcome`, and `fact_key` the fact, or the list reading's
    key, it reads (none for `outcome`);
  - `current` is the reading at `read_at_unix_ms`, as a resource target's observation reads it: a
    `ledger_fact` pool's projected by its regeneration rule up to its capacity, any other as
    observed; `observed_at_unix_ms` when it was observed; `fresh_until_unix_ms` the earliest end of
    the freshness of what it was read from (the record or the list, and a capacity fact), when one
    ends. A reading above the pool's capacity is given as read and projected no further, whether
    the capacity is a number or read from a fact (for a `ledger_fact` pool of a capacity written as
    a number the evaluation takes such a reading as none, `type_mismatch`). Without a reading,
    `pending` says why: `missing`, `expired`, `low_confidence`, `invalid_value` (a resource
    target's four words), or `not_observable` for a pool observed through a task's outcome;
  - when a capacity read from a fact gives no number (`capacity.pending`): a pool that does not
    regenerate still has its reading, as its record or list gives it, `fresh_until_unix_ms` that
    reading's alone and no `pending`; a `ledger_fact` pool that regenerates cannot be projected
    without its capacity and has no reading, its `pending` the capacity fact's word, the same as
    `capacity.pending`, which tells it from a reading of its own that is missing, expired or
    below its confidence;
  - `capacity` `{source, fact_key?, value?, pending?}`: `source` `constant` with the catalog's
    `value`, or `fact` with the capacity reference's `fact_key` and the number it gives
    (`value`, the fact's integer plus the offset) or why it gives none (`pending`);
  - `regenerating` `{amount, per_ms}`, only for a pool that regenerates;
  - the names, copied as written and never made or translated: `valuation_name` and
    `valuation_unit` the pool valuation's `name` and `unit`; `names` the names (an object of
    locale to text) the accepted `goal-tables.json` gives the item that names the pool, when it
    gives that item any (an accepted file names a pool by one item at most). Without either the
    pool is shown by its id.

  No line of the pool (trigger, stop, hard) is in a row: only the evaluation computes them.
- **The resource book** (Workflow #522 BOOK-B5-1, since 0.12.192; `runtime-client` revision 39; the
  coordinator's rulings of 12-26 on B5). `PoolView {instance_alias, with_book: true}` also answers
  what the application's resource book ([resource-readings.md](resource-readings.md), "Bookings")
  makes the scheduler read. Without `with_book` (or with `false`) the request and its answer are byte
  for byte those of revision 38, whether the switch is on or off.
  - `book_in_use`: the application's `scheduling.resource_book.enabled` now; in every answer to a
    view that asks, and in no other. `true` beside a row without `book`: the scheduler reads the key
    as `current` says.
  - A row's `book`, only where the scheduler reads the key otherwise because of the book and
    `current` has a value: a reading that is missing, expired, reset or below its confidence keeps its
    `pending` alone, since a book never outlives its reading. `current` stays the reading, always.

    | Member | What it is | When |
    |---|---|---|
    | `state` | `in_force`: the scheduler reads the booked amount; `stopped`: it takes the key as unknown and waits for its reading | always |
    | `current` | the booked amount at `read_at_unix_ms`, a pool that regenerates projected from `as_of_unix_ms` up to its capacity | `in_force` |
    | `unconfirmed_gain` | `true`: a gain that was booked and no page has shown yet is in the amount; the spending gates do not count on it | `in_force` and `true` |
    | `base_observed_at_unix_ms` | when the real reading the book rests on was observed | but for `book_unreadable` |
    | `as_of_unix_ms` | when the booked amount was last set | always |
    | `runs` | how many runs were booked since that reading | but for `book_unreadable` |
    | `stopped_by` | why it is stopped | `stopped` |

  - `stopped_by` is a closed list. A row's own end, by its word (`end_reason`): `run_unbooked`,
    `underflow`, `max_runs`, `takeover`, `outside_input`, `restart`, `turns_uncounted` (Workflow #522
    BOOK-B4b-1). Else what keeps a row that did not end from being taken as it stands:
    `book_unwritten` (a write of the book failed and the key was not read since; Workflow #522
    BOOK-B4b-4a, since 0.12.198: or a run ended whose end was to stop the row and is not written, the
    switch being off then or the run ended by a panic), `book_unreadable` (the stored book could not be
    read, so which runs it had booked is not known), `switched_off` (the switch was turned off and the key, booked before, was
    not read since) and `past_capacity` (the booked amount is past the constant capacity of a pool
    read from the key). A row that ended says its own end, whatever else holds. There is no `drift`:
    such a row rests on the reading that did not match it, and that reading is read as it is.
  - With the switch off no book is read and no row has one: a book that is only kept is in the
    instance's `session.book`, not here. The one exception is a switch just turned off: `book_in_use`
    is `false`, and each key booked before is `stopped`, `switched_off` (or by its row's own end),
    until it is read.
  - The amounts are the evaluator's own (`pool_view_books`), never computed again here; the pool's
    amount may still be unknown to an evaluation for another reason than its book. One is a run that
    was handed a `run_cap` its reading does not show, which no member says. Another is a reading above
    the capacity of a `ledger_fact` pool written as a number (the row's `current` above its
    `capacity.value`) while the booked amount is within it: `book` is still `in_force` with that
    amount, and a goal's gap and a `fact` trigger are judged by it, but a `resource_projection`
    trigger, the reserves and every line take the pool as without a value, as they do of such a
    reading without a book. Of a pool that regenerates the booked amount is an estimate on the low
    side: what the pool regenerated between the reading and `as_of_unix_ms` is in it by whole periods
    only, each entry leaving out the part of one before it (Workflow #522 BOOK-B4b-2, since 0.12.193).
  - Asking changes nothing: no evaluation reads, decides, records or counts anything else because a
    view was asked for the book before it.
- **Bounded.** The rows are cut, in their order, once their JSON passes 256 KiB
  (`MAX_POOL_VIEW_POOLS_BYTES`, each row with one separator); `pools_total` counts every row, so a
  cut answer says so (`pools_total` more than the rows given).
- **The numbers stay in the answer.** A refusal (`instance_unknown`,
  `resource_target_view_instance_unconfigured`, `policy_evaluation_rejected` caused by the policy's
  code, `runtime_read_too_large_for_frame`) carries its code, its place and the byte counts of a
  frame, never a reading or a capacity; nothing of the read is written to a log or a file. The
  request's `Debug` is redacted, as every request's.
- A client sends it only to a Runtime whose manifest declares `runtime-client` 23 or later; one of
  22 or lower ends the connection, which the client reports as `runtime_operation_unsupported`, and
  so does one of 38 or lower at a request with `with_book`, which a client sends only to a Runtime
  whose manifest declares 39 or later. The Lab's row `pools` sends it, with `with_book` where the
  manifest in its program root declares 39; past a caller's budget (MCP's) its answer is cut, its
  last pools first, marked `pools_truncated: true`, and never written to a file.

### Ledger hold request kinds

Workflow #285 (since 0.12.206; `runtime-client` revision 56; [ledger-store.md](ledger-store.md), "Ledger
holds"). Both are on the UI list.

- `LedgerHold {action}` (general, instruction; G14): `add {name, target, reason}`, the target `{kind: run,
  run_id}` or `{kind: range, instance_alias?, from_unix_ms, to_unix_ms}`; `release {name}`; or `import
  {holds}`, whole holds as the view answers them. It answers `ledger_hold_changed {change}`: `holds`, those
  made, let go or taken in, `unchanged`, how many of an import's were there already with the same contents,
  `total` and `limit`. The change is one record of the fact `host.ledger_holds`; an import that changes
  nothing records none.
- Refused, nothing recorded, an import whole: a name in use, of an import by a hold of other contents
  (`ledger_hold_name_taken`), no hold of the released name (`ledger_hold_unknown`), more in all than
  `storage.ledger_holds.max_holds` (`ledger_hold_limit_reached`), a run the ledger has no record of
  (`ledger_hold_run_unknown`), a time the ledger has not recorded, `hold_range_problem` saying what of it
  (`ledger_hold_range_unrecorded`), an application the Runtime does not have (`instance_unknown`), a name, a
  reason or a pair of times that is none (`invalid_arguments`).
- A release cannot be undone: what the hold kept past its age the next cleaning deletes. The Runtime asks
  nothing before it, so a button of a console for it asks the person first. An import only adds holds.
- `LedgerHoldView` (general, read, from memory, recording nothing) answers `ledger_holds_read {view}`:
  `holds`, each `{hold, instance_alias?}` with the alias its application has now, `held_files`, how many
  files past their age the holds together keep, as the frame cleaner has found them since this start,
  `unread_rows` and `unread_names`, the rows that do not read whole, and `limit`.
- A client sends them only to a Runtime whose manifest declares `runtime-client` 56 or later; one of 55 or
  lower ends the connection, which the client reports as `runtime_operation_unsupported`.

### What was reclaimed of some runs

Workflow #285 R9a (since 0.12.206; `runtime-client` revision 58; [ledger-observer.md](ledger-observer.md)
§11.12): whether a step a run lacks, or what one of its steps recognized, was taken out of the ledger
because its look-back is over, or was never recorded.

- `reclaimed` of a run: `{classes: [{class, state, records, at_unix_ms}], unread_code?}`, `steps` before
  `observations`. `class`: `steps`, how the run went step by step, or `observations`, what was read of
  each single frame and the samples taken meanwhile. `state`, of the latest of the rounds a class is
  taken out in: `marked`, chosen and being taken out, perhaps none of it gone yet; `done`, what was due is
  taken out, and records of the class that are not due yet or are kept on purpose may be left; `partial`,
  stopped after a part, and what is left is still there and may be taken out later. `records`: how many
  of the class were taken out up to now, in all rounds and whatever the state; while it is `marked` it
  can be 0. `at_unix_ms`: when this was last written. `unread_code`: the code of why it is not known of a
  class that is not in `classes`. Nothing was reclaimed of a run without `reclaimed`: what it lacks
  was never recorded.
- `ReclaimedRuns {runs}` (general, read, recording nothing, on the UI list): 1 to 100 run ids, each once. It
  answers `reclaimed_runs_read {view}`: `runs`, each `{run_id, reclaimed}`, of those alone that have it, in
  their order. Ask it after the run was read: nothing taken out meanwhile goes unsaid. It is answered
  while the Runtime prepares and while it stops, as `QueryRuns` is ("Lifecycle control" above).
- `QueryRuns` with `with_reclaimed` puts `reclaimed` into its rows, read with them at once.
- A client sends either only to a Runtime whose manifest declares `runtime-client` 58 or later; one below
  ends the connection, which the client reports as `runtime_operation_unsupported`.

### The variable values of a contained run

Workflow #463 S3-8, S3-9 (register §1.444, since 0.12.68; `runtime-client` revision 11;
[package-variables.md](package-variables.md), "Runs without a dispatch"). A direct run is given
values for the variables its package declares, as a dispatch gives its run the values set on the
application. Shape: `crates/actingcommand-contract`, `runtime.rs`, `ContainedTaskRequest`.

| Member | Shape | Absent |
|---|---|---|
| `RunContainedTask`'s `request.variables?` | `{name: json}`: at most 16 values (a package declares at most 16 variables; more is `invalid_contained_task_variable_count`), each under a name of a variable's form (1 to 64 bytes of `[a-z][a-z0-9_]*`; another is `invalid_contained_task_variable_name`): the contract's check, so a client cannot build such a request (actinglab's `run start` answers too many values `--variable` `out_of_range`, since fix round 1, and a name out of form `--variable` `not_recognised`, before anything is sent) and the Runtime refuses one it receives, Denied, before reading the package | when no value is given: the request is then byte for byte the request of revision 10, and every variable reads its default |

**The judgement**, in the run's preparation, after its package and its prerequisite chain are
read and before any record, claim or lease (`check_run_variables`), each value in the order of its
name, each refusal Denied with `invalid_request`, the package's `package_id` and the value's
`variable_name`, nothing run:

0. Workflow #455 TK-1 (since 0.12.89, register §1.532; [package-variables.md](package-variables.md),
   "A variable a rule gives"), before the values, whether the request gives any or none: a variable
   the package declares only a rule gives (`given_by: "rule"`, no default) that the request gives
   no value of, the first in declaration order: `run_variable_missing`;
1. a name the package declares no variable of: `run_variable_undeclared`;
2. a variable that does not apply on the instance now, as the variable table a dispatch reads says
   it (`VariableTable::root_word` for the instance's game, as the policy's inputs bind it; with a
   composed standard pack the scheduler workbench's table, else the one the last evaluation's
   remedy table built, else none; an instance bound to no game, or a game no check judges, is
   `root_unchecked`): `run_variable_not_applying` with that word as `variable_problem`;
3. a value the variable does not take whole, judged by the dispatch's own function (the policy
   crate's `resolve_variable`, the value given as the application's stored entry, set through the
   request's channel at the Runtime's clock): `run_variable_value_refused` with the judgement's
   word as `variable_problem` (`not_an_option`, `out_of_range`, `off_step`, `type_changed`,
   `key_repeated`, `keys_removed`, `count_out_of_range`, or `keys_left_out` for an `ordered` value
   a dispatch would take in part);
4. a judgement that gives neither the value nor a word, which cannot happen (for an entry whose
   setter is known and a variable that applies, `resolve_variable` answers the value or the default
   with its word): `run_variable_unjudged` (the 0.12.68 train's fix round), this run alone refused
   and the Runtime going on.

Workflow #455 TK-1: a given value of a variable only a rule gives, of which no stored value is read
(the resolution answers none for it), is judged at 3 by the contract crate's one check of a value
taken whole (`PackageVariable::takes_whole`, which that resolution's judgement of a stored entry
amounts to), with the same code and words.

**The overlay.** The values pass into the run's parameters where a dispatch's values pass
(`execute_contained_task_with_lease`: `dispatched_variable_values` and `with_variables`, one
line for both), so the package reads each as `session.dispatch.parameter.<name>` with its kind's
type, exactly as it reads a dispatched value; a variable not given reads its default. A request
without values reads every default (`default_run_values`), as before. Nothing of the values is
recorded with the run: a direct run's command record carries no parameters, and no ledger member
is added.

**An older Runtime.** A Runtime below revision 11 cannot decode a request that carries
`variables` (the request denies unknown members): it ends the connection without a receipt,
nothing runs, and the client reports the connection ended before its receipt. Nothing on the wire
tells a client the Runtime's revision before a request (`runtime-info.json`, `Health`, `Status`
and `ChannelBound` carry none), so no client asks first; in an installation the Lab and the
Runtime come from one build. A request without values is answered by every Runtime as before.

The Lab: `run start --variable <name>=<json>` (repeatable, read by the scan replay's own parser)
and `standard-pack trial --variable` ([standard-pack-trial.md](standard-pack-trial.md), "The
run") send the values; their MCP tools `ac_run_start` and `ac_standard_pack_trial` take
`variable` as a list.

### The prerequisite paths of a contained run

Workflow #482 T (since 0.12.110; `runtime-client` revision 17). A direct run may read a
prerequisite package its chain declares at a path its request gives, in place of the
standard-pack registry's entry of that id, so that a package and the prerequisite packages of the
same checkout are tried together before any of them is registered. Shape:
`crates/actingcommand-contract`, `runtime.rs`, `ContainedTaskRequest`,
`ContainedTaskPrerequisitePath`.

| Member | Shape | Absent |
|---|---|---|
| `RunContainedTask`'s `request.prerequisite_paths?` | `[{package_id, package_path}]`, unknown members refused; each path held to a contained task's package path (not blank, at most 32 KiB, no NUL; else `invalid_contained_task_path`, the contract's check, at the door) | when no path is given: the request is then byte for byte the request of revision 16 |

**The resolution** (`resolve_direct_prerequisite_chain`), in the run's preparation, before any
record, claim or lease: each layer of the chain is resolved in its order as before; a declared
layer (a `prerequisite_package_id`) whose id the member names is read at the first path given for
that id, and every other layer, a return-home layer included, where the registry lists it. The
package read there is admitted and checked as a registry's is: its control must declare the id
(`contained_task_prerequisite_mismatch`), and the chain keeps its limits (three declared layers,
`contained_task_prerequisite_depth_exceeded`; cycles; game, server and resolution). After the
chain resolves, every entry must be the first of its id and name a declared layer of the chain:
the first that does not (an id the chain does not declare, a return-home layer's id, an id given
twice) is `contained_task_prerequisite_path_unused` with its `package_id`, Denied with nothing run.
A refusal of the chain itself comes first.

**Only a direct run.** A scheduled run, the host's own runs (a startup package, a ladder's rung, a
rest) and the stuck-recovery ladder resolve their chain from the registry alone and never read the
member, whatever their request holds. The run's records name each layer by its id as before; where
a layer was read is not recorded, and no ledger member is added.

**An older Runtime.** A Runtime below revision 17 cannot decode a request that carries the member:
it ends the connection without a receipt and nothing runs. The Lab: `run start --prerequisite
<package_id>=<path>` (repeatable, each path resolved as the package's) and `standard-pack trial`,
which carries the prerequisite packages of the checkout of the package tried
([standard-pack-trial.md](standard-pack-trial.md), "The prerequisites"); their MCP tools
`ac_run_start` and `ac_standard_pack_trial`.

### Instance fact key families

`fact_key_family(key)` in the contract looks only at a key's spelling and returns one
of five families:

| Family | Keys | Block |
|---|---|---|
| offset | `session.task.<task_id>.priority_offset` | general |
| pack schedule (#386 SR-11) | `session.pack.schedule` | general |
| feature lock, manual mark (#386 SR-5a) | `session.feature.<feature_key>` | general |
| remedy choices (#411 B15 R6) | `session.remedy.choices` | general |
| instance information | every other key | general (§14.2) |

- Every family is general, so the gate takes PublishFact and PublishFacts from the three
  counters and refuses them on the Lab channel (from U-6). The function stays: the
  content rules use it.
- A write mixes no families: `validate()` refuses a mix with `fact_origin_mixed`, as
  today for offset and other keys; SR-11 and SR-5a add "only keys of this family" for
  theirs. `validate()` therefore guarantees one family per request.
- The two #386 families have no code yet: SR-11 and SR-5a add them to the function.
  Until then the function knows offset and the rest, as the contract does today.
- Workflow #434 LAB-6S1b (0.12.58) deleted only the by-origin half of the rule (agent
  versus person), as U-6 planned; the content rules (offset checks,
  `session_pack_schedule_invalid` and the like) stay.
- The remedy choices family (Workflow #411 B15, [remedies.md](remedies.md)) is built (slice
  R6): `fact_key_family` returns it for `session.remedy.choices`, with the content rule
  `session_remedy_choices_invalid` ([instance-fact-store.md](instance-fact-store.md), "Remedy
  choice facts"). `validate()` refuses any observation whose keys belong to two families as
  `fact_origin_mixed`; until Workflow #434 LAB-6S1b a family with the origin exception
  (offsets, remedy choices) was taken from `(agent, adapter)`, `(user, ui)` and `(cli, cli)`
  only, and since then from every client envelope; its `fact.published` event keeps the
  writer's origin. Its writers are the Lab's `remedy set` and `remedy lift` (read
  with `remedy`), on the command line and through the Lab's MCP server. A record is written at instance or game
  scope only: the store's `server` scope names a server without its game, so a server record
  would apply to every game whose instances share that server id. `remedy set` takes
  `--instance` or `--game` (`--server` is `actingctl_usage_invalid`, `unknown`),
  `ac_remedy_set` takes `instance` or `game` (`server` is `arguments_invalid`, `unknown`), and
  the content rule refuses a server-scoped record from every writer
  (`session_remedy_choices_invalid`, `field` `/scope`).
- The prefix `session.dispatch.` is reserved for a run's read-only parameters (Workflow
  #411 B15 R5): it is no family, since nothing may write it; `PublishFact` and
  `PublishFacts` of such a key are refused from every origin as
  `session_dispatch_key_reserved`, and the records exist only as an overlay of a run's
  snapshots ([instance-fact-store.md](instance-fact-store.md), "Run parameters").

## Lab options

### Configuration

- Two optional booleans in the actingd configuration: `lab_module_authoring` (option
  one) and `lab_module_debugging` (option two). Absent means `false`: the Lab is not
  installed by default. The Lab is installed when at least one is `true`.
- A file names them only when `true`; a configuration that ticks neither does not name
  them and keeps its revision. A file that names one needs `actingd-config` revision 5,
  the one revision v0.12.0 raises (`component-interfaces.md`).
- One writer (Workflow #429 R-0, which settles the earlier wording): the installer (the Lab's
  rescue module) is the only writer of the two keys, by `new --lab-authoring` and the model's
  `install config lab-options`, the planned row `config file lab-options`
  ([install-cli.md](install-cli.md)); acsetup's Lab page and Lab
  transaction write them through it. `acsetup --commit-config` refuses a proposal that
  changes either key (`setup_lab_options_locked`). They are not in #387 D1's editable set:
  `config.parameters` reports their effective value and source, and no setting, MCP
  tool or `config set` changes them; only the installer does (above).
- actingd reads them once at start; they do not change during an epoch. They are
  reported as configuration facts (`config.*`), which the Lab's `config` and `facts
  --config` read. They are not part of `Status`.
- Only the configuration counts, never `tools\actinglab.exe` on disk: the Runtime never
  runs actinglab, a file cannot tell two options apart, and copying the file back must
  not reinstall the Lab. When the file and the configuration disagree,
  the Lab's `config` and acsetup report it from the local machine; the
  Runtime does not.
- Editing a configuration generation by hand, past acsetup, is not prevented: the gate
  prevents misuse, not malice (section Strength of the identity).

### The gate's decision (from U-6)

Workflow #434 replaces this decision, which is not built, by
[lab-two-entries.md](lab-two-entries.md) §2.3; of that one, step 5 (the UI list on `ui`) is in
force since LAB-6S3 (0.12.58), and the rest comes with later slices of LAB-6.

In order; the first match decides.

1. Handshake (`Health`, `BindChannel`) → take.
2. Connection not bound → `channel_binding_missing` (receipt only).
3. Retired kind (external approval; from U-6 also the identity card) →
   `channel_request_refused`. (Workflow #434 LAB-6S4a (0.12.63) deletes both kinds: a request of either does not
   decode.)
4. Channel is a counter (`cli`, `mcp`, `ui`):
   - general (reads, instructions, PublishFact and PublishFacts) → take;
   - option one or option two → `channel_request_refused`.
5. Channel is `lab`:
   - neither option installed → `lab_module_not_installed`, general reads included (never
     emitted; retired in 0.12.181);
   - general read → take;
   - general instruction (facts, shutdown request and upgrade state included) →
     `channel_request_refused`;
   - option-one kind: `lab_module_authoring` true → take; otherwise
     `lab_module_option_disabled` with `lab_option` = `authoring` (never emitted; retired in
     0.12.181);
   - option-two kind: likewise with `lab_module_debugging`, `lab_option` = `debugging`.

From U-6 a refusal's receipt carries its specific code, not only `InvalidRequest`.

Since Workflow #429 R-0, actinglab's `session app` and `emulator start`, `stop`, `restart`
and `selfcheck` send general instructions (ApplicationLifecycle, ControlEmulatorInstance,
SelfCheckInstance) on the Lab channel, which step 5 would refuse from U-6
(`channel_request_refused`), so R-14, which closes this gate, must settle the rule "the Lab
channel takes no general instruction" for them. Workflow #429 R-7a (register §1.233): the same
holds for `AcquirePlayerHold` and `ReleasePlayerHold`, and by Alice's ruling 135 (every formal
channel may begin and end a hold) R-14 must let the Lab channel take these two. #402 HS-L (register
§1.275, since 0.12.40): actinglab's `session backend` sends a `ConfigureSettings` on the Lab channel
whose changes name only one instance's backend keys (design HS-M §2.2: CLI, MCP, the console and the
Lab change the one setting), so R-14 must let the Lab channel take a `ConfigureSettings` of that
shape too; no other `ConfigureSettings` comes from it.

### Before U-6

From v0.12.0 (U-2) to U-6 the Runtime reads both options and reports them, and every
receipt carries its channel, but nothing is refused by channel or by option. Absent
keys mean "not installed", and the installer page that writes them comes only with U-5:
refusing earlier would cut every machine that uses the Lab today. Since Workflow #434
LAB-6S3 (0.12.58) one channel is refused what its list does not hold: `ui`
([lab-two-entries.md](lab-two-entries.md) §2.3 step 5); nothing is refused by option.

### Without the Lab, or with one option

- Never affected: every read and instruction of the three counters (status, events,
  frames, discovery, pause, resume, monitor settings, offsets, pack schedule, instance
  facts, resource targets, shutdown request, upgrade state), and every requester of the
  Runtime itself.
- Neither option: nobody outside the Runtime taps a device, runs a package by its path,
  or loads or unloads a package. Since Workflow #429 R-0 the counters still run a task
  bound to the instance, stop its run, control its emulator, self-check it and start or
  stop its assigned application (section Workbench request kinds); a blackout keeps the
  Runtime's own work silent, and a person's request is that person's. No planning
  session. Stopping the Runtime works as before (request shutdown is general);
  `kept\` still collects the Runtime's own error-window frames, and clearing it is an
  option-two operation, so without it the folder is cleared by hand. MCP lists general
  tools only.
- Option one only: planning sessions and the package tools; no tap, run by path, stop with
  the client's own reset, reset, pack load or unload, kept clearing or pin release.
- Option two only: every option-two kind; no planning session, Lab observation page,
  artifact recognition, signature matching, package check or evidence export. MCP does
  not list the option-one tools, and actinglab's offline package tools refuse with
  `lab_command_option_disabled` (not built: the authoring option only lists,
  [lab-two-entries.md](lab-two-entries.md) section 8.3; the code, never emitted, is retired in
  0.12.181).

## Records

- Every write is recorded (Alice 10-10 12:3x item 2: 「只要有记录就不怕乱改」). G14
  copies every general instruction from a counter and every write on the Lab channel
  as `command.received`, `command.validated` or `command.rejected`, with two members
  added by this model: `channel` (`cli`, `mcp`, `ui`, `lab`) and the optional `via`
  (`mcp`, `ui`).
- Reads that write records (the two capture kinds, option one's reads, the planning
  projection) and discovery (its request only: a successful discovery appends no
  observation record, Workflow #383 AO-4q) are copied with their channel too; pure
  queries (status, events, material, snapshots, the target view, upgrade-state status)
  are not. Since 0.12.194 the open of a live view (`OpenLiveView`; `ledger` 20) is a read
  that writes a record: one `command.received` of the action `runtime.live_view` with its
  channel, once the view opened and only then, and one `live_view_ended` when it ends
  ([live-view.md](live-view.md), "The two records of a view"); its renewal, its close and its
  status are pure queries. `LiveViewControl` is a separate instruction, subject to G14 for
  every action, including a poll. The input itself uses the existing intent and outcome path.
- A refused request is copied when an accepted one of its kind would be:
  `lab_module_not_installed`, `lab_module_option_disabled` and
  `channel_request_refused` on a write become `command.rejected`; a refused pure query
  is only in its receipt. (The first two were U-6's, which was not built; never emitted, they
  are retired in 0.12.181.)
- A request on an unbound connection has not passed the door: its refusal is only in
  the receipt.
- Since Workflow #434 LAB-6S3 (0.12.58): a request the gate refuses on `ui` that G14
  copies (`g14_copied`: a write, or a read that writes a record) is recorded
  `command.rejected` with `channel` `ui` and the refusal (`channel_request_refused`) as its
  outcome; a refused pure query is only in its receipt.
- The gate adds no direct ledger write; the exception table keeps only W1 and W2.
- Who sent a request is found through its request id in its G14 record; effect records
  gain no member.
- Before #383 AO-4: from v0.12.0 (U-2), the `command.received` that the C4 path already
  writes carries the channel; other writes show their channel in the receipt only.
- After U-6 the identity card's `governance.identity_declared` is no longer written. Since
  Workflow #434 LAB-6S4a (0.12.63) no Runtime writes it: the kind is deleted; the records earlier releases
  wrote stay readable.

A request that MCP forwards to actinglab is a `lab` request with `via = mcp`: the Lab
handles it, and `via` keeps what the ledger already shows today (the `client.action`
`surface=mcp` record after a Lab tool) in one optional member instead of an extra record.

## Clean mapping

### Rules (a record up to LAB-7)

The rules of the clean mapping as they stood until Workflow #434 LAB-7 (0.12.168) deleted
actingctl and its MCP server; the operation table ([lab-operations.json](lab-operations.json))
and [lab-two-entries.md](lab-two-entries.md) section 9 are the mapping now.

1. The CLI command set is the original of the general interface. A general command is
   a name, a parameter structure, the request it sends and its outcome codes.
2. The command table lives in the runtime client. actingctl parses its arguments and
   calls it; MCP tools are generated from it (same parameters, same request, same
   codes); console actions call it.
3. Every MCP tool maps 1:1 to one command. Parameter names are the CLI flag names
   without `--` and with `-` replaced by `_`; units and defaults are the CLI's. The CLI
   gains what only MCP had (the instance selector takes an alias, an `instance_id` or an
   ADB port; run time limits). MCP's own handle for long operations (`handle`,
   `wait_s`) is presentation, not a parameter difference.
4. A composite tool is a new command of named steps, and the tool maps 1:1 to it:
   `actingctl overview` = Status + MonitorStatus + QueryEvents (`ac_overview`);
   `actingctl diagnose` = Runtime reads + the `actingd suspended` child process
   (`ac_diagnose`); `actinglab record binding-draft` = `package preflight` + the
   `actingd check-config` child process (`ac_binding_draft`).
5. MCP has no tiers. A tool is listed when it is general (always) or when its Lab
   option is installed (section MCP).
6. Every general CLI command has an MCP tool, 1:1 or covered whole by a composite
   (`status`, `monitor-status` and `emulator status` by `ac_overview`). Two exceptions:
   the upgrade state (only the installer uses it; an agent that entered it without
   holding `install\writer.lock` would hand the watchdog a restart, which is exactly the
   shutdown use Alice ruled out) and the compat `install-transition` (both gone since Workflow #434 LAB-6S4a (0.12.63)).
7. Lab commands live in the Lab module, and actinglab is its command line. An MCP
   option tool maps 1:1 to one actinglab command and runs
   `<root>\tools\actinglab.exe --json` as a child process. MCP and actinglab judge by
   the same option.
8. The Lab commands of actingctl move without forwarding shells (U-3): each new home
   first passes its end-to-end test, then the old command retires.

### actingctl (counter `cli`; a record up to LAB-7)

The record of what actingctl sent until Workflow #434 LAB-7 (0.12.168) deleted it; the Lab's core
and rescue rows serve these commands now ([lab-operations.json](lab-operations.json); the
opening of this document). The last column says where each command was to live while actingctl
stood.

| Command | Request | Block | Home until LAB-7 |
|---|---|---|---|
| `status` | Status | general read | stays; `ac_overview` covers it; #390 九处-1 (board #390 comment 6095942731 item 1, corrected wave-18 ruling 4): each instance carries `emulator_state`, whether its emulator runs as the Runtime last read it, `{state: on \| off, observed_at_unix_ms}`, or `{state: unknown}` while the Runtime holds no reading (never `off` by default); the readings are `MuMuManager info` at the start's discovery (a discovery-bound instance bound to its port is `on`, bound pending `off`), a confirmed emulator start (`on`) or stop (`off`), the state read after a failed control (`unknown` when that read settled nothing after the vendor command ran) and an on-demand `DiscoverInstances` (an instance it no longer lists is `unknown`); no poll is added; an instance that is not discovery-bound is always `unknown`; #411 A35-S5 (register §1.170): an instance whose recovery ladder holds instead of climbing carries `ladder_busy_hold {kind, held_ms, limit_ms}` while the hold waits (`kind` `busy_outcome` or `screen_changing`, `held_ms` since the climb's first hold of that kind, `limit_ms` that kind's configured `max_wait_ms`), the ladder's state in memory, absent otherwise ([emulator-control.md](emulator-control.md), "Busy ends") |
| `status --config`, `facts --program` | RuntimeFactSnapshot | general read | stays; reports the two Lab options from `config.*` and checks `<root>\tools\actinglab.exe` locally, reporting a mismatch; `ac_facts` (new); #389 MCP-4: both answer `{scope, read_at_unix_ms, snapshot \| records, records_total, records_kept}`, `facts --program` also takes `--key-prefix`; Workflow #429 R-4 (since 0.12.36): `status --config` also answers `config_version`, the settings' version the snapshot answered with its records |
| new: `facts --instance <alias\|instance_id\|ADB port> [--key-prefix <prefix>]` (#389 MCP-4, before U-3) | InstanceFactSnapshot | general read | actingctl; `ac_facts` with `scope` instance |
| `monitor-status` | MonitorStatus | general read | stays; `ac_overview` covers it |
| `emulator status` | Status (one instance) | general read | stays; `ac_overview` with `instance` covers it |
| `observe`, `stream` | ObserveReadonly, CaptureSequence | general read | stay (pin `Explicit`); `ac_observe`, `ac_stream` (new) |
| `emulator discover` | DiscoverInstances | general read | stays; `ac_emulator_discover` (new) |
| `pause`, `resume` | PauseScheduling, ResumeScheduling | general instruction | stay; parameters unified with `ac_pause`, `ac_resume` (MCP table) |
| `monitor-set`, `monitor-clear` | ConfigureMonitor, ClearMonitor | general instruction | stay; `ac_monitor_set`, `ac_monitor_clear` (new) |
| `task-offset` | PublishFacts (offset) | general instruction | stays; `ac_task_offset` (new) |
| `request-shutdown` | RequestShutdown | general instruction | stays; `ac_request_shutdown` (new) |
| new: `config set`, `config clear` (#387 D1b) | ConfigureSettings | general instruction | actingctl; `ac_config_set` (observer until U-3); the console's settings page in the next UI release ([runtime-config.md](runtime-config.md)); Workflow #429 R-4 (since 0.12.36): both answer the receipt's `config_version` beside `settings` and send no `expected_version` (the last writer wins); #402 HS-2 (since 0.12.39, register §1.270): a change of an instance's `touch_backend` or `capture_backend` (only that instance's backend keys in the request) switches the device before it answers, on a free instance only, and the client waits `BACKEND_SWITCH_WAIT_MS` plus its IO margin for that receipt (#402 HS-2b, register §1.274: the switch's worst case, 133 s: the claim, two session closes, two preparations and the commit's ledger write); a client whose wait ran out (`runtime_receipt_timeout`) holds an unconfirmed result, never "not applied", and re-reads the settings' `config_version` (RuntimeFactSnapshot) and the instance's `activity` in Status before it sends the change again ([runtime-config.md](runtime-config.md), "A lost receipt"); the first MCP server's `ac_config_set` then needed the operator tier (`tier_not_enabled` naming `operator` otherwise; retired in 0.12.168 with that server, Workflow #434 LAB-7: the Lab's MCP server has no tiers); refusals `backend_switch_refused` with `backend_switch_problem` ([runtime-config.md](runtime-config.md), "Switching an instance's backends") |
| new: `perf-preset get`, `perf-preset set <preset>` (Workflow #429 R-2, since 0.12.31) | `get`: RuntimeFactSnapshot (records nothing); `set`: RuntimeFactSnapshot, then one ConfigureSettings of the preset's members | general read; general instruction | actingctl; `ac_perf_preset` (observer until U-3); the console's top bar. Both read `performance.presets` and the members' values in effect from `config.parameters.performance` and `config.parameters.scheduling` and judge them with `runtime-config`'s `performance::presets::current_preset` ([runtime-config.md](runtime-config.md), "Presets"). `get` answers `{preset, members: [{key, value, source}]}` (`preset` a name or `custom`; `value` `null` and `source` `default` for a key without a value), success `request_runtime_fact_snapshot_completed`; `set` answers `{preset, settings}` (the receipt's settings), success `request_configure_settings_completed`, every member at once or none, a member the preset leaves unwritten sent as a change without a value; a name the table does not have is `actingctl_usage_invalid` (`not_recognised`) and nothing is written; a snapshot without the records or the table's row `config_facts_missing`, a row that does not read back `invalid_fact_snapshot_record`; a refused ConfigureSettings prints its receipt, exit 1 |
| new: `routine-summary (--hour \| --day) [--instance <alias\|instance_id\|ADB port>] [--since <revision>]` (Workflow #429 R-12, since 0.12.38; register §1.264) | RoutineSummary (records nothing); a given `--instance` is resolved with one Status read | general read | actingctl; `ac_routine_summary` (observer until U-3) answers the same page; the line is the page's members `{owner_epoch, granularity, revision, instances}` with the completed receipt's code `request_routine_summary_completed`, as `perf-preset` prints its own; `--since` is a page's `revision` of the same `owner_epoch`; refusals `actingctl_usage_invalid` naming the flag (no width: `--hour\|--day` `required`; both: `conflicting`; one twice: `repeated`; `--since` not a whole number: `wrong_type`), `instance_unknown`, the Runtime's refusal with its receipt; actingd absent: the client's failure, exit 1 |
| `agent-publish-facts` | PublishFacts | general instruction (§14.2) | stays |
| `agent-apply-resource-targets` | ApplyResourceTargets | general instruction (§14.2) | stays (whole `--policy-file` form) |
| `install-transition` | InstallTransition | compat | stayed until Workflow #434 LAB-6S4a (0.12.63) deleted it with the kind (install-control [0, 0]); actingctl refuses the word as any word no subcommand is, `actingctl_usage_invalid`; not mapped |
| `reset` | SafeReset | option two | retires → actinglab `runtime reset` |
| `task-run` | RunContainedTask | option two | retires → actinglab `run start` (not `lab run`, which takes no recovery package or time limit, must write a zip and answers only at the end) |
| `emulator start`, `stop`, `restart` | ControlEmulatorInstance | general (Workflow #429 R-0; option two before) | stay |
| `selfcheck` | SelfCheckInstance | general (Workflow #429 R-0; option two before) | stays |
| new: `ladder-drill --instance <alias\|instance_id\|ADB port> [--device]` (#390 DRILL-1, before U-3) | DrillRecoveryLadder | option two | actingctl until U-3 moves the option-two commands; `ac_ladder_drill`; without `--device` a plan drill (`mode` `plan`) that never acts on the device; answers the admitted drill `{instance_alias, mode, ladder_request_id}`; success `recovery_ladder_drill_queued`; refusals `recovery_ladder_drill_disabled`, `recovery_ladder_drill_already_running`, `recovery_ladder_drill_cooling_down`, `recovery_admission_denied`, `instance_unknown`, `instance_ambiguous` |
| new: `agent-wake-test --to <channel> [--instance <alias>] [--wait-s <seconds>]` (#432 AGT-1b) | AgentWakeTest | general | stays; not an MCP tool |
| new: `upgrade-state enter`, `cancel`, `leave`, `status` | UpgradeState, UpgradeStateStatus | general | actingctl only; not mapped to MCP or the console; never built, the kinds deleted by Workflow #434 LAB-6S4a (0.12.63) |
| new: `overview`, `events`, `run get`, `material`, `diagnose`, `targets list`, `targets get` | as their MCP tools | general read | added so that every general MCP read has a CLI original |
| new: `overview [--instance <alias\|instance_id\|ADB port>] [--sections <block>[,<block>…]] [--root <install root>]` (#389 MCP-8, before U-3) | Status + MonitorStatus + QueryEvents (none records anything); #385 P-m: + PerformanceStatus for the block `performance`; #384 D2-S5: + FactRefreshStatus for the block `fact_refresh`; #386 SR-6b, MCP-19b: + ScheduleExplanation with `candidates: false` for each instance row's `not_running`; #411 A42, #422 IDLE-OV: each row's newest run is read from a forward listing of the run window (QueryEvents on the instance with `from_timestamp_unix_ms`, each first page normally starting at the window's first record): its main admissions and terminals over the window, then its entry facts only from the first listing fact of its newest run found (or from the window's start when none was), so a busy instance does not read the entry facts of its whole window; runs on one instance do not overlap (one lease per instance). A first page whose window lookup the read budget cut (the budget was spent waiting for the shared connection) starts at the query's first sequence instead, sequence 1 without `from_sequence`, and pages through the history before the window, its rows still filtered to it. A row whose read finished without a run carries `run_none_in_window {since_unix_ms, until_unix_ms}`; #429 R-0b2 (register §1.243, since 0.12.36): each row's `activity` is the one Status read's member, with no further request | general read | actingctl; `ac_overview`; the answer is `ac_overview`'s, with every block whole; success `runtime_overview_reported` |
| new: `perf-status [--instance <alias\|instance_id\|ADB port>]` (#385 P-m) | PerformanceStatus (records nothing); a given `--instance` is resolved with one Status read | general read | actingctl; `ac_overview` answers the same object as its block `performance`; the status' `instances` narrowed to the one instance; actingd absent: the client's failure, exit 1; success `runtime_performance_reported` (retired in 0.12.168 with the command, Workflow #434 LAB-7: the Lab's `status` answers the block) |
| new: `fact-refresh [--instance <alias\|instance_id\|ADB port>]` (#384 D2-S5) | FactRefreshStatus (records nothing); a given `--instance` is resolved with one Status read | general read | actingctl; `ac_overview` answers the same object as its block `fact_refresh`; the status' `instances` narrowed to the one instance; actingd absent: the client's failure, exit 1; success `runtime_fact_refresh_reported` (retired in 0.12.168 with the command, Workflow #434 LAB-7: the Lab's `status` answers the block) |
| new: `schedule [--instance <alias\|instance_id\|ADB port>]` (#386 SR-6b, MCP-19b; register §1.144) | ScheduleExplanation with `candidates: true` (records nothing); a given `--instance` is resolved with one Status read | general read | actingctl; `ac_schedule` answers the same object; the answer verbatim, narrowed to the one instance's entry; actingd absent: the client's failure, exit 1; success `runtime_schedule_reported` |
| new: `packs` (#389 MCP-11, before U-3) | not a request: reads the root's configuration file (until 0.12.200 also the generation `install\active.json` selected); from U-3 also the loaded-pack table through RuntimeFactSnapshot; Workflow #357 DB-1 (`v012-register.md` §1.65 TB4): with `standard_packs.root` set, also `standard_packs {root, games [{game, tables}]}`, the tables of each sound game root as check-config lists them; ROUT-L RL-1c (#411): in composer mode (no `policy.catalog`) the installation rows are the procedures the scheduler workbench composes from the bound games' `schedule.json` ([standard-pack-schedule.md](standard-pack-schedule.md), "The readers of composer mode"); Workflow #429 R-11 (`v012-register.md` §1.240, since 0.12.36, offline, no revision): each game of `standard_packs` also carries `ui` (its `ui.json` as written, when it keeps its rules) and `display` (that file's `display`), and each composed installation row `task_ids` (the composed tasks that run its package, in id order, until SS-7's schedule view), `irreversible` (derived as the Runtime derives it: an entry of the package's `control.json` `provides` declares `irreversible: true`, [remedies.md](remedies.md) §2.2; absent with `package_binding_unreadable` when the control file cannot be read) and, from its game's valid `ui.json`, `ui` (the file's entry for the package) and `display`; without `ui.json` a row is as before plus `task_ids` and `irreversible`, and a client shows the `package_id`; a refused `ui.json` adds its `standard_pack_root_invalid` warnings and changes no row; a catalog-mode binding carries none of the four; a composed row and the row of a startup package's directory also carry `server`, the server the package was made on ([package-reference.md](package-reference.md), "Self-contained source layout"), compared with nothing here; Workflow #477 PC-1 (`v012-register.md` §1.438, since 0.12.68, offline, no revision): `pack-catalog.json` replaced `ui.json`, which nothing reads any more ([pack-catalog.md](pack-catalog.md)): a game's `ui` is the file's display part as a client reads it, `{groups, packs}` (the groups and the package displays that keep their rules, as written), `display` the file's `display` and `index` `{producing, consuming}` (per pool the packages that produce or consume it, computed, never stored); a composed row's `ui` is its package's display members, `display` its game's and `catalog` `{consumes, produces}` its package's business part; without the file a row is as before plus `task_ids` and `irreversible`; a file wrong in its business part adds one `standard_pack_root_invalid` warning per error and changes no row; a display defect is `standard_pack_catalog_display_invalid` and that package shows by its id; a root that still holds `ui.json` gets `standard_pack_ui_retired`; a catalog-mode binding carries none of these | general read (offline, no `--state-root`) | actingctl; `ac_packs` (new) |
| new: `codes <code>`, `codes [--prefix <text>] [--owner <owner>] [--limit <1-100>] [--cursor <next_cursor>]` (#389 MCP-14, before U-3) | not a request: reads the outcome catalog the build embeds | general read (offline, no `--state-root`) | actingctl; `ac_outcome_code` (new); one code answers its catalog entry as the catalog holds it with its `code`, the list `{codes: [{code, category, ladder_class, status}], next_cursor?}` in name order; success `outcome_codes_reported`; refusals `outcome_code_unknown`, `cursor_invalid`, `outcome_catalog_unreadable` |
| new: `capability-gap --capability <text> --why <text>` (#410 item 6) | not a request: appends one line to the user's local log `%LOCALAPPDATA%\ActingCommand\actingctl\capability-gaps.jsonl` | general instruction (local only, no `--state-root`, no Runtime, no ledger record) | actingctl; `ac_capability_gap` (new); each text one line, `capability` 1–120 and `why` 1–500 characters; answers `{path, gap: {schema_version, recorded_at_unix_ms, via, capability, why}}`, `via` `cli` or `mcp`; success `actingctl_capability_gap_recorded`; refusals `actingctl_usage_invalid`, `actingctl_capability_gap_write_failed`; nothing reads the log back and nothing sends it anywhere |
| new: `run evidence (--request-id <id> \| --run-id <id>) [--from-step <n>] [--limit <1-100>] [--detail full\|summary]` (#389 MCP-6, before U-3; `--detail` #411 A42) | QueryEvents (Forensic) by the run's request_id, after the run is found as `ac_get_run` finds it; #411 A42: only the record types the evidence folds, page by page, none kept; the frames and the overlay are material refs read with ReadMaterial (`ac_material`) | general read | actingctl; `ac_run_evidence` (new); `{request_id, run_id?, task_id?, steps: [{step_index, page, targets: [{target, matched, box?}], action?: {kind, point?, rect?}, frames: [{ref}]}], final: {page?, frame_ref?}, next_step?, overlay?: {ref}}`; #411 A42: with `--detail summary` each step is `{step_index, page, kind?, started_unix_ms, duration_ms?, frames_total, frame_sequence?, finished?, failure_code?}` and the page holds up to 100 steps by default; the output shape is the client's only; success `run_evidence_reported`; refusals `run_unknown`, `actingctl_usage_invalid` |
| new: `evidence confirm-read (--artifact <artifact_id> \| --run <run_id>)` (#422 LN-7c C, `rd-1026/ln7c/final-query.md` §4; Alice's ruling 70; the Lab's row is `evidence mark-seen` since 0.12.200, MCP `ac_evidence_mark_seen`) | RecordClientAction: one `client.action` of kind `Command`, `surface_id` `cli`, `control_id` `evidence_read_frame` (value: the frame's artifact id) or `evidence_read_run` (value: the run id), each a path-safe string; on a (Cli, Cli) connection (until Workflow #434 LAB-6S4a (0.12.63) after the identity card `actingctl` declared in the same correlation, a refused card failing the command; since then the confirmation is the interaction's only request); `actinglab`'s command line sends it on a (Lab, Lab) connection and the Lab's MCP server on a (Cli, Cli) one. No other record and no new record type; no G14 value. The Runtime checks these two controls only: a `Command` with a path-safe artifact or run id, from (agent, adapter), (cli, cli), (lab, lab) or (user, ui), naming a capture frame the ledger holds (its `artifact.verified` record, by the `artifact_id` index) or a run with at least one (by the run's link index); anything else is refused `client_action_invalid` (receipt `denied`) and nothing is recorded. The ledger's frame index links the record to its target ([ledger-observer.md](ledger-observer.md) §11.7, `read_confirmed`); a run's confirmation counts for the frames captured before it, and, unless the run is in a Lab scope, for its diagnostic JSON objects verified before it in the ledger ([ledger-store.md](ledger-store.md), "Frame cleaner"): the cleaner's next pass may then remove both, and the confirmation cannot be taken back. Opening or reading a frame (`ac_run_evidence`, `ac_observe`, `ac_material`) writes no confirmation | general instruction | actingctl; `ac_evidence_confirm_read` (new); `{target: {artifact_id} \| {run_id}, event_id, sequence, covers: {evidence_frames, in_kept}}`, the recorded `client.action` and (#422 LN-7c Q) the evidence frames it covers, counted by the frame cleaner's classification and the kept listing (`actingcommand_ledger::evidence_covers`: its statements on a read-only connection of actingctl's own to `--state-root`, with the switches of the Runtime's `config.parameters.top_level` at the Runtime's clock): of the frame, or of the run's frames captured at or before the confirmation, `in_kept` those in `kept\`, `evidence_frames` those and the live ones classed Lab or error; a count that cannot be made (a frame index that does not cover the ledger: `ledger_index_mismatch`; an unreadable state root) leaves `covers` out with that outcome in `warnings`, the confirmation recorded all the same; success `request_record_client_action_completed`; refusals `client_action_invalid` (with the receipt), `actingctl_usage_invalid` (exactly one of `--artifact` and `--run`; an id that is none, `not_recognised`) |
| new: `--wait <s>` on `emulator start`, `stop`, `restart` and `task-run` (#389 MCP-21, before U-3) | as the command | as the command | `--wait` 1–3600 s; without it the command waits for its receipt as before; a wait that ends first prints `{request_id?, correlation_id, state: "in_progress"}` with `command_wait_expired` (`operation`, `request_id` when the command knows it, `waited_ms`) and exits 1, and the request goes on in the Runtime (it is served on its connection's thread whether the client still waits or not); no MCP argument (`ac_emulator`, `ac_run_pack` answer within their call budget or with a handle); moves with the commands to actinglab at U-3 |
| planned: `pack-schedule set`, `pack-schedule get` (SR-11), the SR-5a entry (`perf-status` is built, #385 P-m, and the D2 S5 query `fact-refresh`, #384 D2-S5, above) | PublishFacts, reads | general | actingctl; MCP and console as their slices define |
| planned: `clear-kept` (#375 R5e) | ClearKeptFolder | option two | actinglab `clear-kept` instead |
| `watchdog *`, `mcp-config` | not requests | — | stay; `mcp-config`'s example drops `--tier` |

### MCP (counter `mcp`; a record up to LAB-7)

The record of the tools of `actingctl mcp-serve` until Workflow #434 LAB-7 (0.12.168) deleted it;
the Lab's MCP server serves the operation table's rows as its tools now
([lab-two-entries.md](lab-two-entries.md) section 9.3; the opening of this document).

Today 22 tools; U-3 adds 8 general tools, for 30: 18 general, 8 option one, 4 option
two. #410 item 6 adds one general tool, `ac_capability_gap` (observer until U-3): the build's
tool table goes from 34 to 35 tools (observer 19 to 20), and U-3's count gains one general
tool. #386 SR-6b, MCP-19b adds one general read, `ac_schedule` (observer until U-3): the build's
observer tier goes from 22 to 23 tools, and U-3's count gains one general tool. #422 LN-7c C
adds one tool that writes, `ac_evidence_confirm_read` (operator until U-3): the build's operator
tier goes from 8 to 9 tools, and U-3's count gains one general tool. Workflow #429 R-0 moves
`ac_emulator`, one of the four option-two tools above, and `ac_app` (#389 MCP-13a, option two
until then) to the general tools, and `ac_ladder_drill` (#390 DRILL-1) is option two: U-3's
option two is four tools, `ac_run_pack`, `ac_stop_run`, `ac_lab_do` and `ac_ladder_drill`, and
its count gains two general tools. Workflow #429 R-2 (since 0.12.31) adds one general tool,
`ac_perf_preset` (observer until U-3): the build's observer tier gains one tool, and U-3's count
gains one general tool. Workflow #429 R-12 (since 0.12.38) adds one general read,
`ac_routine_summary` (observer until U-3): the build's observer tier gains one tool, and U-3's
count gains one general tool. #463 L1 (since 0.12.60) adds five option-one tools, the recording
family's rows that had none (`ac_record_candidates`, `ac_record_amend`, `ac_record_step`,
`ac_record_archive`, `ac_record_reopen`, author until U-3): the build's author tier goes from 7 to
12 tools, and U-3's option one gains five.

| Tool | Class | Mapped to until LAB-7 | Parameters | Block |
|---|---|---|---|---|
| `ac_overview` | read | `actingctl overview` | `instance` ↔ `--instance`; `sections` ↔ `--sections` (#389 MCP-8: a list of block names, `global_pause`, `instances`, `run_window`, `lab_tool`, `install`, #385 P-m's `performance`, and #389 MCP-9a's `catalog`, `config_generation`, `watchdog`, default all; `daemon` and `incomplete` are always answered; another name is `arguments_invalid`); each instance row carries `foreground {package, observed_at_unix_ms}` from the instance program fact `application.foreground` when it has one: the package the switch before a run or an external step's check last saw in front (since 0.12.185), read with RuntimeFactSnapshot, no wire change (#389 MCP-5b, D10); each instance row carries `emulator_state`, the status' reading of whether the instance's emulator runs (`on`, `off` or `unknown`, with `observed_at_unix_ms` for `on` and `off`), as `actingctl status` shows it (#390 九处-1), never cut; each instance row carries `backend_selfcheck {<entry>: {status, checked_at_unix_ms}}`, the last self-check of each backend entry (`input`, `capture`, `nemu`) the instance's program facts hold, `status` verbatim from `backend.selfcheck.<entry>.status` (`passed`, `failed`, `unknown`) and the time from `.checked_at_unix_ms`, read with RuntimeFactSnapshot, no wire change; an entry whose facts are absent or invalidated is omitted, `{}` while none was checked, and the member is absent only when the snapshot could not be read (a warning and `incomplete`); never cut (#411 A7, register §1.98 A7-1); each instance row whose instance the latest policy evaluation decided for carries `not_running`, that instance's not-running row as `ac_schedule` answers it, from one ScheduleExplanation read with `candidates: false` (a failed read is a warning and `incomplete`, and no row has the member), never cut (#386 SR-6b, MCP-19b, register §1.144 M19B-3); each instance row whose recovery ladder's hold waits carries `ladder_busy_hold {kind, held_ms, limit_ms}`, the status member verbatim (#411 A35-S5, register §1.170); each instance row that does something now carries `activity {kind, request_id?, package_id?, since_unix_ms}`, the status member verbatim ("What an instance does now"), read with the one Status read, with no further request and nothing read from the ledger, absent while the instance has none, never cut (#429 R-0b2, register §1.243, since 0.12.36); each instance row carries `standby {rest, set_aside?, plan?, device?}`, the status member verbatim ([runtime-config.md](runtime-config.md), "Reading the standby state"), asked with the one Status read of a Runtime whose manifest declares `runtime-client` 53 and never for a process the console started (Workflow #526 standby read, since 0.12.205), or, when that status could not read them in time, no row has it and `standby_unread`, the status member verbatim, and `incomplete` stand beside the rows; `catalog` is the program fact `config.catalog` (register A5) read back, null while no generation is active, and, while the active composed generation has compile warnings, its member `compile_warnings {count, codes, items}` read from the program fact `config.catalog_warnings`: how many warnings, their codes, and each warning's place `{warning, game?, pointer}` in its game's `schedule.json`, read with the same RuntimeFactSnapshot, no wire change, and, when the fact's 256 rows left some out (fix 1), `items_omitted` and `counts_omitted`, how many place rows and count rows are missing (a warning whose count row is missing is in neither `count` nor `codes`); absent without warnings, so the block is unchanged (#428 CW-1, register §1.290, since 0.12.47); and, while the active composed generation holds fixed values or declared valuations, its member `benefit_provenance {fixed_value {pack, model}, valuation {pack, model}, items}` read from the program fact `config.catalog_provenance` ([standard-pack-schedule.md](standard-pack-schedule.md), "Provenance"): how many judged rules run on a fixed value and how many pools on a declared valuation block, over every game, as the pack wrote them (`pack`) and as the model's export marked them (`model`), and each one `{game, kind, origin, id}` (`kind` `fixed_value` or `valuation`, `id` the rule's or pool's id in its game's `schedule.json`), in the fact's order, read with the same RuntimeFactSnapshot, no wire change, and, when the fact's 256 rows left some out, `items_omitted` and `counts_omitted`, how many id rows and count rows are missing (a value whose count row is missing is in no count); absent without the fact (a state root an earlier build wrote) or with nothing in it, so the block is unchanged (#428 SCHED-C1b, register §1.299, since 0.12.53); `config_generation {running?, selected?}` is fixed since 0.12.200, empty as on every single-location root (`running` only from a `config.selection` that names a generation, which a Runtime of the retired A/B layout recorded; nothing selects one, so no `selected`), with the warning `config_generation_mismatch` (`path`, the root's configuration) when that file's sha256 is not the `config_sha256` of `config.selection` (an edit actingd has not loaded, #422 OV-24K), and one `package_binding_unreadable` per binding of the root's configuration whose path is missing or unreadable (MCP-11's read); `watchdog {decision, attention, starts_24h?, last_tick?, task_query_ms?}` is `actingctl watchdog status` read locally, null without an install root (#389 MCP-9a), since 0.12.205 after every read of the Runtime, whose time its query of the scheduled task takes none of, and with how long that query took; the server's location stands for `--root`; output as the CLI's; only MCP cuts an answer past the output budget, in the order below (presentation) | general |
| `ac_events` | read | `actingctl events` | `instance`, `view`, `since_unix_ms`, `until_unix_ms`, `after_sequence`, `through_sequence`, `event_type`, `event_types`, `exclude_event_types`, `fact_key`, `min_severity`, `max_severity`, `origin_module`, `task_id`, `run_id`, `request_id`, `correlation_id`, `task_prefix`, `detail`, `limit`, `cursor`, `wait_s` ↔ same flags (#389 MCP-1; `event_types` and `fact_key` #389 MCP-2, a list comma-separated on the CLI; `task_prefix` Workflow #512, the query's `policy_task_prefix`: the records of the scheduled runs whose policy task id starts with it, given with `instance`, else the query rule's `invalid_event_query_policy_task_prefix_filter` before any read). `detail` is `brief` (the default), `summary` (each row adds the outcome its record carries, none on a state change; the MCP-1 follow-up) or `payload`. Workflow #434 CLI-EV ([v012-register.md](v012-register.md) §1.306): without a position or a window (`after_sequence`, `cursor`, `through_sequence`, `since_unix_ms`, `until_unix_ms`, `run_id`, `request_id`, `correlation_id`) the page is the newest `limit` records the other filters match, oldest first, searched in windows of 256, 4 096 and 65 536 sequences that end at the ledger's head, with `first_sequence` (the records before it: `through_sequence` `first_sequence - 1`) and, when fewer than `limit` were found and older records were not searched, `searched_from_sequence`, the lowest sequence searched; with a position or a window the page starts there, oldest first, as before. Paging: MCP with `next_cursor`; the CLI with `--after-sequence <last_sequence>`, because a cursor is bound to the process and connection that issued it, so the `next_cursor` one CLI call prints always answers `cursor_invalid` in the next (by design). #411 B27: an `event_type`, or an element of `event_types` or `exclude_event_types`, that names no event type is `arguments_invalid` (`not_recognised`) with `argument_value`, the value given | general |
| `ac_get_run` | read | `actingctl run get` | `handle` or `run_id` ↔ `--handle` or `--run-id`; `wait_s` is presentation | general |
| `ac_material` | read | `actingctl material` | `ref`, `mode`, `offset`, `max_bytes` ↔ same flags | general |
| `ac_diagnose` | read | `actingctl diagnose` | `instance` (optional: without it every instance, #389 MCP-7), `task_id`, `since_unix_ms` ↔ same flags; the server's location stands for `--root`. Beside today's sections it answers `runs_grouped` and `failures_grouped`, read with QueryEvents, and `not_run` (#386 SR-6b, MCP-19b, register §1.144 M19B-4): per instance of one ScheduleExplanation read with `candidates: true`, in its order, the candidate rows whose `state` is `deferred` (due, or waiting for a gate; not those blocked by their own trigger), and since the #427-B follow-up those whose `state` is `blocked` with a `why` of a shared run limit (`heavy_scene_budget_exhausted`, `heavy_scene_budget_deferred`, `policy_concurrent_runs_deferred`, with their numbers), at most `scheduling.not_run.diagnose_rows` per instance, read from the program fact `config.parameters.scheduling` (RuntimeFactSnapshot; the way MCP learns settings), each with its `instance_alias`, and `not_run_total` when one was left out; a failed read or a missing row is a warning and `incomplete`, with no `not_run`; MCP cuts it from its end after `clock_slots` and before `errors_page` (`not_run_truncated`). #422 QR-2b: the window's runs are listed once for `runs` and `runs_grouped`, a run the listing shows succeeded or cancelled is not read, every page asks for no run recovery, and every section reads only before the call's deadline (the errors page, `failures_grouped`, `not_run`, then the run listing, `runs` and `runs_grouped`); a section the deadline cut or whose read failed answers `<section>_incomplete: true` with `call_budget_exhausted` naming it (`member`) or the read's failure while the others answer, and `not_run` not read is absent with `call_budget_exhausted` (`member` `not_run`) ([runtime-state-observation.md](runtime-state-observation.md)). Its text says that `actingd suspended` reports the configuration and not runtime pack loads or unloads; as in the CLI, the generation it reads is found again at every call; only MCP cuts lists to the output budget (presentation) | general |
| `ac_resources_list`, `ac_targets_get` | read | `actingctl targets list`, `targets get` | `instance` ↔ `--instance` (alias, `instance_id` or ADB port) | general |
| `ac_packs` (new, #389 MCP-11) | read | `actingctl packs` | `instance`, `role` ↔ same flags (`instance` matches the configuration's alias, `instance_id` or ADB port); the server's location stands for `--root` and, as in the CLI, the selected generation is found again at every call; an answer past the output budget is exported (presentation) | general |
| `ac_devices`, `ac_device_bind`, `ac_device_unbind` (new, #398 RD-1c; observer before U-3) | read; instruction (the state root's private binding file) | `actingctl devices list`, `devices bind`, `devices unbind` | none; `alias`, `handle`; `alias` ↔ the positional words; the server's location stands for `--root` and `--state-root`; output as the CLI's; [device-binding.md](device-binding.md), "Choosing a device" | general |
| `ac_outcome_code` (new, #389 MCP-14; observer before U-3) | read (offline) | `actingctl codes` | `code` ↔ the positional `<code>`; `prefix`, `owner`, `limit`, `cursor` ↔ same flags (`limit` 1–100, default 20, on both sides); `code` excludes the other four; output as the CLI's; a cursor holds across processes and both sides, for the same `prefix` and `owner`; only MCP cuts a list to the output budget (`truncated`, presentation) | general |
| `ac_capability_gap` (new, #410 item 6; observer before U-3) | instruction (the user's local log only) | `actingctl capability-gap` | `capability`, `why` ↔ same flags; output as the CLI's, the line's `via` `mcp`; observer because a gap shows wherever an agent works, and it touches neither the Runtime nor a device | general |
| `ac_run_evidence` (new, #389 MCP-6; observer before U-3) | read | `actingctl run evidence` | `handle` ↔ `--request-id` (as for `ac_get_run`), `run_id`, `from_step`, `limit`, `detail` ↔ same flags (`limit` 1–100, default 20, 100 with `detail` `summary`, on both sides); exactly one of `handle` and `run_id`; output as the CLI's; only MCP cuts a page to the output budget, from its last step (`truncated`, presentation), and `next_step` continues after the last step answered; #411 A42: a page whose first step alone is over the budget answers that step with its `frames`, then its `targets` too, left out (`omitted`, `frames_total`, `targets_total`, `ledger_range {after_sequence, through_sequence}`) | general |
| `ac_schedule` (new, #386 SR-6b, MCP-19b; observer before U-3) | read | `actingctl schedule` | `instance` ↔ `--instance` (alias, `instance_id` or ADB port; without it every instance); output as the CLI's; only MCP cuts candidate rows to the output budget, in the rule below (presentation) | general |
| `ac_perf_preset` (new, Workflow #429 R-2; observer before U-3) | read; instruction (one ConfigureSettings) | `actingctl perf-preset get`, `perf-preset set` | `action` (`get` or `set`) ↔ the action word; `preset` ↔ the preset word (`set` only: required there, `conflicting` with `get`); a `set` writes on its own (Cli, Cli) connection, as `ac_config_set`; output as the CLI's; a name the table does not have is `arguments_invalid` (`preset`, `not_recognised`); the Runtime's refusal is passed on | general |
| `ac_config_set` (#387 D1b; observer before U-3; #402 HS-2, since 0.12.39: operator for a call that names a backend key) | instruction (one ConfigureSettings) | `actingctl config set`, `config clear` | `changes` (1 to 64 `{key, value?}`) ↔ the `key=<json>` list (a change without `value` ↔ `config clear <key>`); output as the CLI's (`{settings, config_version?}`); #402 HS-2: a call whose changes name an instance's `touch_backend` or `capture_backend` switches that device and needed the first MCP server's operator tier: without it `tier_not_enabled` (`required_tier` `operator`, `mcp_blocker` `server_tier`) before anything was sent; every other call stayed observer (Workflow #434 LAB-7, 0.12.168: that server and its tiers are deleted and the code is retired; the Lab's MCP server has no tiers); the Runtime's refusal (`backend_switch_refused` among them) is passed on | general |
| `ac_routine_summary` (new, Workflow #429 R-12, since 0.12.38; observer before U-3) | read | `actingctl routine-summary` | `granularity` (`hour` or `day`, required) ↔ `--hour \| --day`; `instance` ↔ `--instance` (alias, `instance_id` or ADB port; without it every instance); `since` ↔ `--since` (a page's `revision`); output as the CLI's; an answer past the output budget is exported (`{owner_epoch, granularity, revision, export}` with `answer_exported`, presentation); a width it does not know is `arguments_invalid` (`granularity`, `not_recognised`); the Runtime's refusal is passed on | general |
| `ac_pause` | instruction | `actingctl pause` | `drain_timeout_ms` in milliseconds, its range a contract constant; default reason `operator` for both (the counter is recorded by the channel); the CLI's `--instance` takes all three selector forms | general |
| `ac_resume` | instruction | `actingctl resume` | the CLI gains the optional expected-pause parameter `ac_resume` has; selector as above | general |
| `ac_evidence_confirm_read` (new, #422 LN-7c C; operator before U-3) | instruction (one `client.action`) | `actingctl evidence confirm-read` | `artifact_id` ↔ `--artifact`, `run_id` ↔ `--run`, exactly one (`arguments_invalid`: `required`, `conflicting`, `not_recognised`); its own (agent, adapter) connection, which declares no identity card, and `surface_id` `mcp`; the confirmation is the call's only record (no provenance `client.action` of the tool beside it); output as the CLI's, `covers` (#422 LN-7c Q) counted on the state root the server locates (unresolved: `install_state_root_unresolved` in `warnings`, no `covers`); the Runtime's refusal `client_action_invalid` is passed on | general |
| `ac_targets_set` | instruction | the actingctl command with `--instance`, `--targets`, `--valid-days` that builds the v2 document as the tool does today (named by U-3) | `instance`, `targets`, `valid_days` | general (§14.2) |
| `ac_request_shutdown` (new) | instruction | `actingctl request-shutdown` | `wait_s` ↔ `--wait` in seconds; MCP allows 0–20 s inside its 25 s call budget, the CLI 3600 s (presentation); an expired wait gives the CLI's answer | general |
| `ac_facts` (new; #389 MCP-4, observer before U-3) | read | `actingctl facts --program`, `facts --instance` or `status --config` | `scope` (`program`, `instance` or `config`) selects the form; `instance` ↔ `--instance` (alias, `instance_id` or ADB port; scope instance only), `key_prefix` ↔ `--key-prefix` (program and instance); output as the CLI's, exported to a file past the output budget (Workflow #429 R-4: scope `config`'s `config_version` stays beside the export) | general |
| `ac_observe` (new) | read (frames) | `actingctl observe` | `instance` ↔ `--instance`; pins `Explicit` | general |
| `ac_stream` (new) | read (frames) | `actingctl stream` | `instance`, `max_frames`, `interval_ms` ↔ same flags (defaults 1 frame, 250 ms); past the call budget it returns a process-local handle | general |
| `ac_emulator_discover` (new) | read (discovery) | `actingctl emulator discover` | as the CLI | general |
| `ac_monitor_set`, `ac_monitor_clear` (new) | instruction | `actingctl monitor-set`, `monitor-clear` | `instance`, `interval_ms`, `expect`, `recover` ↔ same flags (defaults 30 000 ms, `home`) | general |
| `ac_task_offset` (new) | instruction | `actingctl task-offset` | as the CLI | general |
| `ac_lab_observe` | read | actinglab `observe` | unchanged, without package reference parameters (M-PKG); `preview` ↔ `--preview` (#410 item 1: every answer states `frame_coordinates`, the preview is a JPEG file answered by its path and scale, never inlined; an exported answer keeps the frame parts inline while they fit); `sample_scenes` (1 to 4) ↔ the earlier `--scene` frames, before `scene`'s (#411 Lab B-2) | option one |
| `ac_record_start`, `ac_record_mark`, `ac_record_stop`, `ac_record_status` | recording files; #463 S1-7 (0.12.64): the installed actinglab these tools run holds the instance, `ac_record_start` pausing its scheduling through the Runtime with the recording's own reason (it waits as the pause waits) and `ac_record_stop` resuming that pause ([lab-recording.md](lab-recording.md), "A recording holds its instance"; an author-tier session holding and releasing its own recording's instance is intended) | actinglab `record start`, `mark`, `stop`, `status` | `ac_record_start`: optional `display_frame_id` ↔ `--display-frame-id` for the scaled phone display check; no new capture | option one |
| `ac_record_candidates`, `ac_record_amend`, `ac_record_step`, `ac_record_archive`, `ac_record_reopen` (new, #463 L1; author before U-3) | offline (recording files); `ac_record_step` with `capture` reads a frame through the Runtime; #463 S1-7 (0.12.64): `ac_record_archive` resumes the recording's own scheduling pause through the Runtime, as `record archive` does | actinglab `record candidates`, `amend`, `step`, `archive`, `reopen` | each its command's flags by name (`step_id` ↔ `--step-id`, `from_drift_diagnostics` ↔ `--from-drift-diagnostics`, `copy_to` ↔ `--copy-to`, …; [lab-operations.json](lab-operations.json), the rows); `ac_record_step` requires `instance` and `kind`; actinglab's data verbatim and its errors as every Lab tool relays them; no `client.action` | option one |
| `ac_binding_draft` | offline | actinglab `record binding-draft` (new composite) | `record_stop`, `record_stop_export` ↔ same flags | option one |
| `ac_pack_check` | offline | actinglab `package check` (structural admission, M-PKG; #411 A5: answers `{status, package_id, entry_task_id}`) | `package` ↔ `--package` | option one |
| `ac_catalog_check` | offline | actinglab `resource catalog` | unchanged | option one |
| `ac_run_pack` | operation | actinglab `run start` (new) | `instance`, `package`, `recovery_package`, `deadline_s` ↔ same flags; `deadline_s` 60–1800, default 1800 | option two |
| `ac_stop_run` | operation | actinglab `run stop` (new) | `handle` ↔ `--request-id`; `wait_s` ↔ `--wait-s` (0–25); `--cancel-only` while this process's job still runs | option two |
| `ac_emulator` | instruction | `actingctl emulator start`, `stop`, `restart` (stay) | `instance`, `action` ↔ `--instance` and the subcommand | general (Workflow #429 R-0; option two before) |
| `ac_app` (new, #389 MCP-13a; operator before U-3) | instruction | actinglab `session app <launch\|restart\|stop\|force-stop>` | `action` ↔ the action word, `instance` ↔ `--instance` (both required); never `--record`; `force-stop` is the same action as `stop`; marked destructive; actinglab's data verbatim and its errors as every Lab tool relays them | general (Workflow #429 R-0; option two before) |
| `ac_lab_do` | operation | actinglab `do` | unchanged, without package reference parameters (M-PKG); `preview` ↔ `--preview` (#410 item 1: every answer states `frame_coordinates`; after an action `after_attachment` is the known after page's projection or the after frame's path and preview path, never an image; an exported answer keeps the frame parts inline while they fit); `sample_scenes` (1 to 4) ↔ the earlier `--scene` frames, before `scene`'s (#411 Lab B-2); `operation` ↔ `--operation`, refused with an argument of another path or without `capture` (#412 Lab B-3 S2, [contained-lab-operation.md](contained-lab-operation.md)); #463 L1, a recorded step in one call ([lab-recording.md](lab-recording.md), "One call per step"): `mark` ↔ `--mark-request-json` (one `actingcommand.lab-record-mark.v1` request, as `ac_record_mark`'s `request`), `next_frame_after_ms` ↔ `--next-frame-after-ms`, `next_frame_out` ↔ `--next-frame-out`, read with `capture` and `record` only; `dry_run` with `record` reaches actinglab, which refuses it (`record_flag_unsupported`) | option two |
| `ac_ladder_drill` (new, #390 DRILL-1; operator before U-3) | operation | `actingctl ladder-drill` | `instance` ↔ `--instance` (alias, `instance_id` or ADB port), `device` ↔ `--device` (a boolean, absent false); output as the CLI's; marked destructive (a device drill may stop the application or restart the emulator); answers at admission, before the drill climbs | option two |

- The output budget of every MCP tool (#422 OV-24K) is counted on the bytes of the
  `tools/call` result as sent, 24 KiB: the text content repeats the envelope beside
  structuredContent while both fit; where they do not, from 2025-06-18 on the text content is
  the summary beside the whole structuredContent; 2025-03-26, without structuredContent,
  carries the envelope once as the text. The summary, for a client that reads only the text
  content (#422 OV-24K fix 1), is `{ok, structured_content_only, warnings?,
  warnings_omitted?, truncated?, narrow}`: the names of the members whose whole only
  structuredContent carries, the envelope's warnings in order as many as fit
  (`warnings_omitted` counts the rest), the result's `truncated`, and `narrow`, a short
  instruction to narrow the call (`ac_overview`'s names `instance` and `sections`). A result
  that does not fit even so is `output_budget_exceeded` (`actual_bytes`, `limit_bytes`). A
  tool that pages sizes each page to the envelope sent twice, as before.
- `ac_overview` past the output budget (#389 MCP-8, MCP-0 command table §4.9): it is never cut
  silently (#422 OV-24K): the warning `output_budget_exceeded` gives the whole answer's size
  (`actual_bytes`) and the budget (`limit_bytes`), and the answer is cut one block at a time
  until it fits in the protocol version the session negotiated, with every warning in the
  summary text where there is one (#422 OV-24K fix 1), in this order: `adb_gate.refused` (since 0.12.197:
  it leaves `refused_truncated: true`; `facts` gives it whole), `host`, `startup`, `tagged_state`,
  `ledger`, `performance`, `watchdog`, `catalog.benefit_provenance.items` (#428 SCHED-C1b: it
  leaves `items_truncated: true`, the counts stay), `catalog.compile_warnings.items` (#428 CW-1:
  it leaves `items_truncated: true`, the warnings' `count` and `codes` stay), `catalog`,
  `config_generation`,
  each instance row's `standby` (Workflow #526 standby read; the last row first), each row's
  `run`, each row's `monitor`, each row's `foreground` (#389 MCP-5b),
  `install.build`, and `fact_refresh` last (#422 OV-24K: its rows are the warnings an operator
  needs). A cut block leaves `<block>_truncated: true` where it was, and `truncated` lists the
  JSON pointer of each cut block in the order it was cut. The daemon, the global pause, each
  row's identity, `emulator_state` (#390 九处-1), `backend_selfcheck` (#411 A7), `not_running`
  (#386 SR-6b, MCP-19b), `activity` (#429 R-0b2), `pause`, `lease_active` and `queued`,
  `standby_unread`, `incomplete` and each `<block>_incomplete` are never cut; an answer that
  still does not fit is `output_budget_exceeded`. A slice that adds an overview block adds its name to `--sections`
  and registers its place in this order in the same PR.
- The block `performance` (#385 P-m) is the shadow measurement's status, the object
  `actingctl perf-status` prints (PerformanceStatus, register §1.61 W15), its rows narrowed by
  `instance` too. A read that fails leaves a warning and `incomplete`, never an empty block.
  Each distinct dwell object is written once, in `dwell`, and each view names its 24 h and
  total dwell by their index there, `dwell_24h_ref` and `dwell_total_ref` (#422 OV-24K).
- `performance` and `fact_refresh` are read only while the call budget leaves time to start
  their read (#422 OV-24K), as an instance row's run is: a block not read is
  `<block>_incomplete: true` in its place with the warning `call_budget_exhausted` naming the
  block (`member`), and the overview is `incomplete`. So is the instance rows' `not_running`
  (#422 OV-24K fix 1): not read, each row carries `not_running_incomplete: true`, with one
  `call_budget_exhausted` (`member` `not_running`).
- The block `fact_refresh` (#384 D2-S5) is what the scheduler's fact refresh waits for, the
  object `actingctl fact-refresh` prints (FactRefreshStatus, register §1.68): the numbers of
  the latest cycle and transition and one row per instance with a waiting key, its rows
  narrowed by `instance` too ([scheduling/README.md](scheduling/README.md), "Fact Refresh").
  A read that fails leaves a warning and `incomplete`, never an empty block.
- `ac_schedule` past the output budget (#386 SR-6b, MCP-19b): it cuts candidate rows only, from
  the last row of the last entry backwards, and marks each entry that lost rows
  `candidates_truncated: true`. `evaluated_at_unix_ms`, `catalog_hash` and each entry's
  `instance_alias`, `next_wake_unix_ms`, `selected`, `not_running` and `candidates_total` are
  never cut; an answer that still does not fit is `output_budget_exceeded` (narrow it with
  `instance`).
- `ac_run_pack` mints the request id and correlation id itself and returns `handle` =
  that request id at once (valid across restarts, as today); its job runs
  `actinglab --json run start … --request-id <id> --correlation-id <id> --via mcp` with
  a child deadline of `deadline_s` plus a margin. `ac_get_run` reads the Runtime by
  request id. The runtime client gains an entry that prepares a run with a given
  request id.
- `ac_stop_run`: while this process's job still runs, `actinglab run stop --request-id
  <id> --cancel-only --via mcp` (the job's actinglab resets after the cancel);
  otherwise `actinglab run stop --request-id <id> --wait-s <n> --via mcp` (cancel and
  reset).
- **How MCP knows the options**: from the configuration facts (`config.*` in
  RuntimeFactSnapshot, which the Runtime answers while draining too) at start and at
  every `tools/list`; when the Runtime does not answer, from the root's configuration
  file, as the watchdog reads it, with a `tools/list` warning naming the source. From U-3 to U-6 a configuration
  that names either key is taken as written; one that names neither lists every option
  tool when `tools\actinglab.exe` exists and none otherwise. From U-6, naming neither
  means neither is installed.
- The server declares `tools.listChanged: false`, so a changed option shows in the tool
  list from the agent's next session. Each call to an option tool checks the options
  again: an option that is off (or a tool that was not listed) gives
  `lab_tool_option_disabled` with `mcp_blocker` = `installer_lab_option` and starts no
  child process; a missing `actinglab.exe` gives `lab_tool_unavailable`; a refusal by
  the Runtime (`lab_module_*`) passes through.
- `--tier` is accepted and ignored: the server starts as usual and reports
  `mcp_tier_retired` once on stderr and in the `tools/list` warnings. A later release
  removes the argument.
- The three bullets above (how MCP knows the options, the option tools' check, `--tier`) are
  U-3's plan for `actingctl mcp-serve`, which was not built
  ([lab-two-entries.md](lab-two-entries.md) section 11): the Lab's MCP server has no option gate
  and refuses `--tier` (`actingctl_usage_invalid`). Their codes `lab_tool_option_disabled` and
  `mcp_tier_retired`, never emitted, are retired in 0.12.180 (Workflow #378, the coordinator's
  ruling of 12-20).
- U-6 stops MCP's identity card, its per-write `client.action` record and the record
  after a Lab tool; G14's `mcp` and `via` replace them. MCP writes are `(Cli, Cli)`.
  Workflow #434 LAB-6S4a (0.12.63) (the coordinator's ruling N8 on board #434) stops the first two: a write
  is the first request after the handshake, the binding's initiator `Lab-MCP` naming where
  it came from; the `client.action` after a Lab tool's capture stays.
- Instructions text: no tiers; "queries and the instructions operation needs are always
  there; authoring and debugging tools appear only when the installer ticked their
  option, from the next session"; "approvals and configuration file edits belong to
  the person, a setting the Runtime may change while running is set with
  ac_config_set and every change is recorded (#387 D1b, M387 §8.4); starting the
  daemon belongs to the person and the watchdog; request shutdown is a general
  request".

### Console (counter `ui`)

| Action | Request | Block | Maps to |
|---|---|---|---|
| browse and follow the ledger | QueryEvents; cold file reads | general read | the Lab's `events`; a cold read is not a request |
| follow polling | RuntimeFactSnapshot | general read | the Lab's `facts --program` |
| read material | ReadMaterial | general read | the Lab's `material` |
| status | Status | general read | the Lab's `status` |
| instance discovery | DiscoverInstances | general read | the Lab's `discover` |
| request shutdown | RequestShutdown | general instruction | the Lab's `shutdown`; sent directly, with or without the Lab's other modules |
| button trace | RecordClientAction | general instruction | none: it records actions outside the Runtime only. The trace before a request retires at U-6; G14's `ui` replaces it |
| start the daemon, save instance settings, unlock the owner | not requests | — | unchanged; a configuration change takes effect by request shutdown and a new daemon start, as today |

Both console connections bind `ui`; from U-6 both send `(User, Ui)`.

### actinglab (the Lab channel)

| Command | Request | Block |
|---|---|---|
| tap, swipe, long-tap, key, text, `touch-probe`, `session recover`, the stream's input forwarding | leases, Input | option two |
| `session app`, `session instance app …` | ApplicationLifecycle | general (Workflow #429 R-0; option two before) |
| `session backend [--touch <name>] [--capture <name>] [--clear]` (#402 HS-L, since 0.12.40) | Status, then one ConfigureSettings naming only the instance's backend keys ([runtime-config.md](runtime-config.md), "Switching an instance's backends", "The Lab") | general read; general instruction (the Lab channel's exception, section The gate's decision (from U-6)) |
| `tap-target`, `navigate`, `ensure`, `do`, `lab run`, `runtime reset` | Lab operation, Input, manual run, reset | option two |
| capture commands, `runtime observe` | ObserveReadonly, CaptureSequence | general read (pinned `Lab`) |
| `observe --capture` | ObserveContainedPage | option one |
| `status`, `session status`, `lab status`, `lab watch`, `lab receipt`, `run summary`; `session instance list` and `session instance registry` for their `runtime_backends` column (#402 HS-L: Status, RuntimeFactSnapshot) | general reads | general |
| `lab signatures match`, `lab debug-package`, `lab export-evidence`, `recognize-artifact` | package-tool reads | option one |
| the resource-authoring session | RecordAuthoringEvent | option one |
| `lab signatures register`, `retire`, `lab unpin`, the debug session's events | signatures, pin release, RecordDebugEvent | option two |
| `session monitor-policy set`, `clear` | ConfigureMonitor, ClearMonitor | retires → the Lab's core rows `monitor set`, `monitor clear` |
| new: `run start` | RunContainedTask | option two: `--instance` (three selector forms), `--package`, `--recovery-package`, `--deadline-s` (60–1800, default 1800), `--request-id`, `--correlation-id` (minted when absent), `--out` (only when given, a zip projection); output shaped as `actingctl task-run`'s was (`receipt.result.outcome`, `final_page`, `executed_steps`) |
| new: `run stop` | CancelContainedTask (and SafeReset) | option two: `--request-id`, `--wait-s`, `--cancel-only` |
| new: `emulator start`, `stop`, `restart`, `selfcheck` | ControlEmulatorInstance, SelfCheckInstance | general (Workflow #429 R-0; option two before) |
| new: `pack load`, `pack unload` | LoadPack, UnloadPack | option two; `pack unload --wait-s` (0–25) |
| new: `clear-kept` (planned) | ClearKeptFolder | option two, with #375 R5e |
| `package check` (#411 A5); new: `record binding-draft` | offline (`record binding-draft` a composite) | option one |
| `record start`, `record stop`, `record archive` (#463 S1-7: the recording holds its instance); the status read before each `--record` press and `session app … --record` | `record start`: InstanceFactSnapshot of the display size, DisplayRuleView for a larger display of the base's ratio (with `frame_id` only for an explicit `--display-frame-id` on revision 45 or later), Status, then PauseScheduling if needed; the end: Status, then ResumeScheduling of the recording's own pause; a press or an operation: Status, on a connection of its own | general read; general instruction (as `pause` and `resume`) |
| record (with `record binding-draft`) but for the requests of the row above, resource catalog, package, resource, scheduling and operation offline commands | none (no Runtime connection) | option one (package tools); judged by actinglab itself; the per-command list is U-3's |
| help, version, paths, capabilities, doctor, schema, config, explain | none | actinglab's own upkeep; not judged |
| `resource restore` cold read | none | unchanged |

- Every actinglab connection binds `lab`, with `via` when `--via` is given.
- actinglab judges its offline package tools as MCP judges its tools: it reads the two
  options from `config.*` through RuntimeFactSnapshot (a general read on the Lab
  channel; a `lab_module_not_installed` answer means neither is installed), and from
  the selected configuration generation when the Runtime does not answer; until U-6 a
  configuration that names neither counts as both installed. Without option one it
  refuses with `lab_command_option_disabled` (one JSON line, exit code 1, no file
  touched).
- A refused actinglab command prints one JSON line and exits 1.
- The package tools' judgement (the table's row "option one (package tools)" and the second
  bullet) is U-3's plan for actinglab, which was not built: the authoring option only lists its
  operations, and a call still runs ([lab-two-entries.md](lab-two-entries.md) section 8.3; Workflow
  #434 LAB-5F fix 2). Its code `lab_command_option_disabled` and the host's
  `lab_module_not_installed`, never emitted, are retired in 0.12.181 (Workflow #378, the
  coordinator's ruling of 12-20).

Scripts that called `actingctl task-run` call `actinglab run start <instance> <package>
[--recovery <path>] [--deadline <duration>] [--wait <duration>]` (the operation table's row):
there is no `--state-root` (the Lab finds its state root from its place), `--recovery-package`
is `--recovery`, and `--wait` takes a duration where it took seconds; the output keeps its
shape. Scripts that stop the Runtime call the Lab's `shutdown` (`actingctl request-shutdown`
until LAB-7); a script that does not hold `install\writer.lock` would race the watchdog.

## Upgrade state

The installer's family of general instructions, used for upgrades only (Alice 10-10
10:5x: 「安装器只是向RT传递一个专用指令：进入升级态，待RT返回OK后，再执行」; 12:3x item 6: it
is not a shutdown: 「不能，得是单独的指令」). The Runtime drains, records its pause,
releases and closes itself. `enter` closes the old Runtime; `cancel` undoes it; `status`
reads; `leave` releases the new Runtime and stays with the installer, which first proves
that the held Runtime is the process it started (#381 A). It works with or without the
Lab. Shapes are install-control revision 2 (`component-interfaces.md`), from U-4.

Workflow #434 LAB-6S4a (0.12.63): never built (`UpgradeState` and `UpgradeStateStatus` answered
`not_implemented`). The two kinds, `InstallTransition`, the transition machine and actingd's
`--install-held` start are deleted, install-control is [0, 0], and an installer closes a
Runtime with `request-shutdown` (revision 0); the codes below that only these paths emitted
are retired in 0.12.63. What follows is the design as U-0 wrote it.

### Shapes

Every upgrade-state request is `UpgradeState{target, action}`: `target` is the Runtime
it is meant for (`RuntimeShutdownTarget`, as in `InstallTransition`;
`install_owner_mismatch` when it is not this owner), and `action`
(`UpgradeStateAction`) is `enter`, `cancel` or `leave` with the fields below.

| Request | Fields | Sender | The Runtime | Reply |
|---|---|---|---|---|
| `UpgradeState{enter}` | `transition_id` (from the installer); `timeout_ms` (drain limit, default 60 000) | the installer, to the running Runtime | closes admission and drains (as BeginDrain today); when idle, records its pause and reaches Drained; while the requesting connection is still open, accepts its own close (as CommitShutdown today), writes the upgrade-state marker on its owner-journal close record, closes and exits. The request thread watches its own connection while it waits; if the connection closes before the close is accepted, the Runtime handles it as `cancel`: admission reopens, the transition is recorded as Aborted with `failure_code` = `upgrade_state_requester_disconnected`, and the Runtime keeps running | `upgrade_state_entered` (with the ticket) once drained and closed; otherwise a refusal code |
| `UpgradeState{cancel}` | `transition_id` | any `cli` connection | while draining: reopens admission and records Aborted (as Abort today) | `upgrade_state_cancelled`; after the close was accepted, `install_abort_state_invalid` |
| `UpgradeState{leave}` | the ticket; `timeout_ms` (default 60 000) | the installer, to the new Runtime started with `--install-held` | Held → prepares the provider, restores the pause of the previous ticket, opens admission (as Release today) | `upgrade_state_released`; otherwise a refusal code |
| `UpgradeStateStatus` | `transition_id` | any `cli` connection | reads memory only; writes nothing | the phase: `draining`, `drained`, `held`, `preparing`, `released`, `aborted`, `failed` (today's `InstallTransitionPhase`, no new value) |

- The new Runtime is started held by the start argument `--install-held`, as today; that
  is not a request. acsetup checks with `status` that it is its own process (pid and
  minted request id), then sends `leave`. Without `leave` within 60 s the start ends
  with `held_timeout` and the watchdog applies its rules.
- The transition reuses today's transition machine, `host.install_transition` (a
  workbench record) and the lifecycle records; no new phase value.

### The marker, the maintenance owner and the watchdog

- An upgrade-state close carries a marker on its owner-journal close record: the
  field `closed_by` with the value `upgrade_state`. The field is optional; the
  owner-record schema number does not change. U-1 makes every v0.12.0 reader
  (actingd's start, `ledger-maintenance`, and `actingctl request-shutdown --wait`,
  which reads loosely) accept it and names it in `owner-journal.md`; U-4 writes it.
  `owner.lock` is not the ledger.
- A maintenance owner (both lock sites of `ledger-maintenance`) whose preceding record
  is a marked close copies the marker onto its own close. The marker is used up when a
  non-maintenance Runtime owner starts: that owner's close does not carry it. So the
  cold ledger verification that acsetup runs after `enter` does not hide the marker.
  `unlock-owner` acts only on live records and is unchanged.
- The watchdog gains one decision row, after rows 5, 5′ and 6′ and before row 6: "J
  inactive and its close carries the upgrade-state marker → consider a start (rows
  7a–7f)" (`runtime-watchdog.md`, section Upgrade-state close). A held new Runtime has
  its own owner, so the row no longer matches once it runs.
- The installer is "working" exactly while it holds `install\writer.lock`. Every
  installer flow that closes the Runtime and starts it again (instance step,
  `ensure_running`, resource-only update, Lab-options-only change, upgrade, rollback)
  holds the lock from before the close until after the start (U-5).
- The watchdog brings a Runtime back only when its scheduled task is registered;
  acsetup never registers it. Before acsetup says that the watchdog will start the
  selected generation, it runs the read-only `watchdog status --root <root>` through the
  installed slot's actingctl and says so only when `attention` holds neither
  `task_missing` nor `task_mismatch`; otherwise it reports "Runtime remains stopped" and
  how to start it, as today.
- An external stop is only RequestShutdown: a formal close without the marker, which
  the watchdog never restarts.

### Time limits

- actingctl `upgrade-state enter`: one deadline for the whole run = `timeout_ms` + 10 s
  (exchange) + `--wait` (≤ 60 s); 130 s by default.
- acsetup's child-process limit for that step = the above + 5 s, 135 s by default; its
  other actingctl children (`status`, `leave`, `cancel`, probes) keep 75 s.

### Refusals

Today's codes with today's meaning. All are already registered under runtime-host (the
`install_*` codes and `drain_timeout` by #378 A2b, `release_timeout` and `held_timeout` before
it, `upgrade_state_aborted` by U-0); U-4 changes only their paths and texts:

| Code | When |
|---|---|
| `install_owner_mismatch` | the target is not this owner |
| `install_owner_stopping` | already closing |
| `install_transition_conflict` | already in another upgrade state, or the `transition_id` repeats |
| `install_transition_unknown`, `install_ticket_mismatch` | `cancel`, `leave` or `status` do not match |
| `install_abort_state_invalid` | `cancel` after the close was accepted |
| `install_release_state_invalid` | `leave` while not Held |
| `drain_timeout` | the drain timed out: the Runtime reopens admission itself (Aborted) and keeps running |
| `upgrade_state_aborted` | the reply to an `enter` still draining when a `cancel` withdrew it |
| `release_timeout`, `held_timeout` | the release or the held start timed out; the start ends |

`install_identity_required` retires: there is no identity card. No domain is left to
decide: `install_` is already shared by six owners (actingctl, actingd, artifact-store,
contract, runtime-client and runtime-host), so runtime-client's
`install_transition_receipt_unconfirmed` keeps its place beside the host's codes;
`drain_`, `held_` and `upgrade_state_` are runtime-host's, and `release_` is shared.

### The installer when refused or unanswered (Fail Loud)

| Case | Installer | Result |
|---|---|---|
| `upgrade_state_entered`, then the close record and the process exit | goes on: cold ledger verification, root tools, selection commit, new start | the held new Runtime has its own owner |
| a refusal code | installs nothing, leaves the selection, writes the code into its log and page, exits 1 | the old Runtime keeps running |
| `drain_timeout` | as above | the Runtime has reopened itself |
| the installer vanishes during `enter` before the close | — | handled as `cancel`; Aborted with `upgrade_state_requester_disconnected`; the Runtime keeps running |
| no answer (exchange timeout, installer still alive) | does not resend; reads `status` once, reports the phase, installs nothing, exits 1 | if the Runtime had accepted its close, it closed with the marker; the watchdog (when registered) starts the selected generation once the installer releases the writer lock |
| a step after `upgrade_state_entered` fails, or the installer vanishes after it | keeps or restores the selection; reports the watchdog restart only when the task is registered, otherwise "Runtime remains stopped" and how to start it; exits 1 | the maintenance owner copied the marker; the watchdog (when registered) starts the selected generation after the lock is released |
| `leave` refused or timed out | reports it; the new start ends | the watchdog applies #381 A |

### Negotiation

- The Runtime declares install-control [0, 2] from U-4's release: revision 0
  (`actingctl request-shutdown --wait`, a start without `--install-held`) still works
  because `request-shutdown` stays, so the minimum does not rise. v0.12.0 still
  declares [0, 1].
- acsetup declares [0, 2] (U-5) and uses the highest common revision. An old acsetup
  ([0, 1]) uses revision 1 with a new Runtime, as today. acsetup closes the old Runtime
  with the installed slot's actingctl, so the first upgrade to a Runtime that speaks 2
  still closes the old one with revision 1.
- To a Runtime that declares at most 0, acsetup uses `request-shutdown --wait`.
- A later release declares [2, 2]: InstallTransition and `actingctl install-transition`
  retire (Alice decides when). Workflow #434 LAB-6S4a (0.12.63) retires them without revision 2: the Runtime
  declares [0, 0], so every installer takes revision 0.

## Pack load and unload

Pack load and unload are ordinary option-two operations (U-3), not a slice or a release
of their own (Alice 10-10 12:3x item 4). Loading puts a task package into the Runtime's
in-memory table at a given place; unloading takes it out of memory (10-10 10:2x
item 5). Neither touches files on disk.

### The loaded-pack table

- The Runtime builds its packages from the configuration generation at start: the
  procedure manifest (`procedure_ref` → binding: `operation_id`, `yield_points`,
  optional `scheduled_execution`), the startup package per instance, the ladder settings.
  Some are `OnceLock` values set once. Workflow #373 NAV-3a (M-373 §4.3): the start table's
  prerequisite and return-home part is the standard-pack registry, read when it is used (not a
  start snapshot): every package an installed standard pack lists, and its game and server's
  return-home package.
- The effective table = the start table + runtime changes, one logical table:
  - the start table is what the configuration built; it never changes, and the
    procedure manifest is never rebuilt;
  - a runtime change is one entry per package in the scheduler workbench: `unloaded`,
    or `loaded{a complete binding}`;
  - changes override the start table.
- Scope: procedure manifest bindings (with `scheduled_execution`), startup packages,
  prerequisite and return-home packages: the packages the Runtime runs or resolves on
  its own. The catalog is not in it.
- Key: a package's identity is its `package_id`, which is the procedure manifest's
  `procedure_ref` and the `package_id` of SR-11's rows. Startup and prerequisite
  packages are located by their configuration item (a prerequisite package by its registry
  entry); a `LoadPack PrerequisitePackage` lays its `package_id` over the registry, and an
  `UnloadPack` of it makes that id unbound (when U-3 brings the behaviour). A request names an
  entry by
  `PackRegistryKey` (U-1): `procedure{package_id}`, `startup_package{instance_alias}`
  or `prerequisite_package{package_id}`; the workbench key shape is #383 AO-0's.
- Every use reads the effective table: policy evaluation and admission, startup
  packages, the ladder's `return_home` and `application_restart`, prerequisite chain
  resolution, D2's reader dispatch.
- Unloading everything does not trigger `procedure_manifest_empty`: every candidate is
  deferred with `pack_registry_not_loaded` and evaluation ends normally.
- The table belongs to the scheduler workbench; there is no third store.
- `actingd suspended` reports the configuration, without runtime loads or unloads.
- A manual run needs no load: `run start` brings its package location, and the Runtime
  admits the package structurally on the spot.

### Shapes

No shape carries a package digest (M-PKG).

| Request | Fields | Checks | Success |
|---|---|---|---|
| `LoadPack{entry: restore}` (restore a start-table entry) | `key` (`PackRegistryKey`) | the start table has it; the package at its location passes structural admission | `pack_registry_loaded` |
| `LoadPack{entry: procedure}` (a new package or a replacing binding) | one `policy.procedure_manifest` entry: `package_id` (= `procedure_ref`), `operation_id`, `yield_points`, optional `scheduled_execution` (`mode` + `package_path`; absent = a client run) | as at start: the binding's shape; `scheduled_execution`'s instance and backend mode; structural admission; when a catalog task names it, `operation_id` and `yield_points` match; a package no task names may load and is unused, visibly in the receipt and the workbench record | `pack_registry_loaded` |
| `LoadPack{entry: startup_package}`, `LoadPack{entry: prerequisite_package}` | the configuration item (`instance_alias` or `package_id`) + the package location (`package_path`) | as above | `pack_registry_loaded` |
| `UnloadPack{key, wait_ms}` | `key` (`PackRegistryKey`: a procedure's `package_id`, or the startup or prerequisite configuration item); `wait_ms` (0–25 000, as `run stop` waits) | in the effective table; never refused because the package is in use | `pack_registry_unloaded`; the result `PackUnloaded{key, stopped_runs[{request_id, settled}], withdrawn_dispatches}` lists the stopped runs and counts the withdrawn dispatches |

- A package that cannot be read or declares something invalid keeps the structural
  admission codes; there is no new code for it.
- A replacing binding must keep the start-table entry's run mode
  (`scheduled_execution`); otherwise `pack_registry_entry_invalid`. A run mode changes
  through the configuration.
- `pack_registry_entry_unknown`: the package is neither in the effective table nor in
  the configuration.

### Unloading a package in use

The user's or agent's input is always the highest priority (Alice 10-10 12:3x item 4:
「不论正在进行，因为用户/智能体输入永远是最高级那一档」). The Runtime:

1. **Closes the package's admission**: the package leaves the effective table's
   dispatchable set at once; evaluation defers it with `pack_registry_not_loaded`.
2. **Stops the runs that use it**, through the path of a run stop: policy dispatches and
   runs the Runtime scheduled, startup packages, the ladder's `return_home` and
   `application_restart`, the prerequisite layer that is running the package, and the
   manual runs (`run start`, `lab run`) of the same `package_id` (M-PKG D10, decided
   by Alice 2026-10-12).
   - The Runtime sets the cancellation itself. For a scheduled run it bypasses the
     "scheduled runs are not client-cancellable" check
     (`scheduled_contained_task_not_client_cancellable`), as the instance pause's drain
     timeout does today (`request_pause_cancel`).
   - The reason is the existing `ClientRequested`: no new persisted value, and it does
     not trigger the ladder.
   - The run ends at its next checkpoint and is reset (as `run stop`'s SafeReset).
   - A cancelled scheduled run ends as `TaskOutcome::Failure`; how the decision memory
     settles it (not as the task's own failure) is U-3's.
3. **Drops its queued and admitted work**:
   - an admitted dispatch of the package that has not started is withdrawn and recorded
     with `pack_registry_dispatch_withdrawn` (info, in the decision record);
   - of the queued host claims, only the package's startup-package claims are dropped,
     with `pack_registry_not_loaded`;
   - unchanged: policy dispatches never queue; queued client requests stay (a manual
     run waiting for the key starts after the unload and runs, below); queued ladder
     claims stay and skip the rung that needs the package when their turn comes.
     `cancel_instance_queue` is not used (it clears the instance's whole queue);
   - an evaluated but not yet admitted intent: the pack table's revision is part of the
     composite snapshot identity (as SR-11), so admission answers `policy_facts_stale`
     and the next cycle evaluates again.
4. **Unloads**: writes the workbench record and answers `pack_registry_unloaded`.

- The table changes at step 1. The reply waits until the stopped runs reached their
  terminal and were reset, at most `wait_ms`; after that it still answers success and
  marks the runs still stopping (as `run stop --wait-s`).
- A manual run is matched by the `package_id` of its admitted package: the same id
  stops, another id does not; there is one copy per package, so "another version" no
  longer exists (M-PKG D10, decided by Alice 2026-10-12). A manual run started after the unload
  runs: a manual run never needed a load. A prerequisite chain that needs an unloaded prerequisite package is refused as
  today with `contained_task_prerequisite_*`.
- A ladder rung whose run is stopped by an unload is recorded as skipped
  (`RecoveryRungOutcome::Skipped` with the existing reason `no_recovery_package` or
  `no_startup_package`, and the stopped run's id), not as failed; the ladder goes on to
  its next rung. How the ladder recognises such an end is U-3's.

| Work | Load (or replace) | Unload |
|---|---|---|
| a run the Runtime started | unaffected (it uses what its admission read) | step 2 |
| an admitted, unstarted dispatch | unaffected | step 3: withdrawn |
| queued host claims | unaffected | step 3: only its startup-package claims; ladder claims stay; client leases untouched |
| an evaluated, unadmitted intent | `policy_facts_stale` at admission | the same |
| later policy evaluation | uses the new binding; one with `scheduled_execution` is run by the Runtime | candidates deferred with `pack_registry_not_loaded` (before SR-11's `pack_schedule_closed`); evaluation never fails at the missing binding |
| startup package after an emulator start | the new one | skipped, `pack_registry_not_loaded`; no wait |
| ladder `return_home` | a failed run's own recovery package is unaffected; the return-home package is the new one | a failed run's own recovery package is used; a needed return-home package skips the rung as a missing package; a running rung is stopped and skipped (`no_recovery_package`) |
| ladder `application_restart` | the new startup package | skips the rung; a running rung is stopped and skipped (`no_startup_package`) |
| prerequisite chain | the new one | the running layer stops; later resolution is refused (`contained_task_prerequisite_*`) |
| D2 reader dispatch | the new one | the reader's own decision is deferred; a running reader stops; affected candidates fall to D2 §3.7 row 6: `fact_refresh_pending` (info, `gate_code` = `pack_registry_not_loaded`), and `fact_reader_overdue` when `overdue_ms` is set |
| manual Lab runs | unrelated | the running ones of the same `package_id` stop; new ones run |

### Records and lifetime

- The request: G14 (`channel = lab`, possibly `via`), with the existing action value
  `runtime.action`; no new value (`EventAction` is a closed code that older readers
  cannot decode).
- The effect: a workbench record (#383 G3) in the existing `host.` family, key
  `host.pack_registry.<package_id>` (startup and prerequisite packages by
  configuration item, as AO-0 fixes), one per load or unload; its value is the entry
  after the change, and an unload's value also lists the request ids of the runs it
  stopped. The value shape is AO-0's.
- Stopped runs keep today's terminal records, with cancellation reason
  `ClientRequested`; the unload's receipt and workbench value name them by request id.
- Deferrals, skips and withdrawals (`pack_registry_not_loaded`,
  `pack_registry_dispatch_withdrawn`) go into the evaluation record and the reason chain
  (#383 G5), like SR-11's `pack_schedule_closed`.
- Memory only: a new epoch drops these workbench keys (as the installation transition's
  keys at takeover) and the table returns to the configuration generation.
  `host.pack_registry.` is in `ledger_observer.tag.reobserve_prefixes`: not loaded at
  the next start, and never `ledger_tag_key_unclassified`.

### Relation to SR-11 and to installation on disk

| | Pack load and unload | SR-11 pack schedule | installation on disk (acsetup) |
|---|---|---|---|
| What | option two: whether the package is in memory | general instruction: whether the package is scheduled in a period | the installer places packages, rebinds and commits a configuration generation, outside the Runtime |
| Stored in | the workbench, this epoch | the instance store, `session.pack.schedule`, across restarts | disk and configuration generations |
| Sent by | the Lab channel with option two | the three counters | acsetup, while the Runtime closed itself in the upgrade state |
| Running work | stopped first | not stopped | the Runtime has drained |
| Without the Lab or option two | refused | taken | done |
| Order | first: not loaded → `pack_registry_not_loaded` | then: closed → `pack_schedule_closed` | decides the next start's table |

An unloaded package keeps its SR-11 rows; they act again once it is loaded.

## Outcome codes

Every code follows `runtime-outcomes.md` and the outcome-code writing spec. The 21
Runtime codes below are registered by U-0 as pending entries, in their owners'
fragments and registries, with their domains; the slice in the last column first emits
them.

| Code | Category | Owner (domain) | When | Values | Emitted from |
|---|---|---|---|---|---|
| `channel_binding_missing` | error | runtime-host (`channel_`) | an unbound connection sent a request other than the handshake (receipt only) | `operation` | U-6 |
| `channel_binding_exists` | error | runtime-host (`channel_`) | a second BindChannel on one connection | `channel` | U-2 |
| `channel_request_refused` | error | runtime-host (`channel_`) | the kind is not taken on this channel: an option kind on a counter, a general instruction on the Lab channel, an external approval anywhere; since Workflow #434 LAB-6S3, on `ui` a kind off the UI list or a setting outside the console's tiers | `operation`, `channel`; optional `config_key` (the first key refused) | LAB-6S3 (on `ui`); the rest U-6, as replaced by lab-two-entries.md §2.3 |
| `lab_module_not_installed` | error | runtime-host (`lab_module_`) | neither option installed; any non-handshake request on the Lab channel | `operation` | U-6, not built: retired in 0.12.181, never emitted |
| `lab_module_option_disabled` | error | runtime-host (`lab_module_`) | the Lab is installed but not the kind's option | `operation`, `lab_option` | U-6, not built: retired in 0.12.181, never emitted |
| `upgrade_state_entered` | success | runtime-host (`upgrade_state_`) | `enter`: drained, own close accepted | `transition_id` | U-4 |
| `upgrade_state_cancelled` | success | runtime-host (`upgrade_state_`) | `cancel` took effect | `transition_id` | U-4 |
| `upgrade_state_released` | success | runtime-host (`upgrade_state_`) | `leave`: the new Runtime is released | `transition_id` | U-4 |
| `upgrade_state_requester_disconnected` | warning | runtime-host (`upgrade_state_`) | the `enter` connection closed before the close was accepted; Aborted's `failure_code`, never a reply | `transition_id` | U-4 |
| `upgrade_state_aborted` | error | runtime-host (`upgrade_state_`) | `enter`'s reply when a `cancel` withdrew it during the drain | `transition_id` | U-4 |
| `pack_registry_loaded` | success | runtime-host (`pack_registry_`) | load succeeded | `package_id` | U-3 |
| `pack_registry_unloaded` | success | runtime-host (`pack_registry_`) | unload completed (runs stopped first, dispatches withdrawn, runs still stopping marked) | `package_id` | U-3 |
| `pack_registry_entry_unknown` | error | runtime-host (`pack_registry_`) | the package is in neither the table nor the configuration | `package_id` | U-3 |
| `pack_registry_entry_invalid` | error | runtime-host (`pack_registry_`) | a replacing binding changes the run mode | `package_id` | U-3 |
| `pack_registry_not_loaded` | info | runtime-host (`pack_registry_`) | a Runtime requester met an unloaded package: deferred or skipped | `package_id`; optional `instance_id` | U-3 |
| `pack_registry_dispatch_withdrawn` | info | runtime-host (`pack_registry_`) | an unload withdrew an admitted, unstarted dispatch | `package_id`; optional `request_id`, `instance_id` | U-3 |
| `client_channel_unsupported` | warning | runtime-client (`client_channel_`) | an old actingd dropped the connection on BindChannel; the client goes on unbound | `operation` | U-2 |
| `client_channel_refused` | error | runtime-client (`client_channel_`) | the client library's Lab-only session check: the channel is not `lab` | `operation`, `channel` | U-6, not built: retired in 0.12.180, never emitted |
| `lab_tool_option_disabled` | error | actingctl (`lab_tool_`) | an MCP option tool whose option is not installed | `operation`, `lab_option`, `mcp_blocker` (= `installer_lab_option`) | U-3, not built: retired in 0.12.180, never emitted |
| `mcp_tier_retired` | warning | actingctl (`mcp_tier_`) | mcp-serve got the retired `--tier`; it starts as usual | `operation` | U-3, not built: retired in 0.12.180, never emitted |
| `lab_command_option_disabled` | error | actinglab (`lab_command_`) | an actinglab offline package tool without option one | `operation`, `lab_option` | U-3, not built: retired in 0.12.181, never emitted |

- Workflow #434 LAB-6S4a (0.12.63) retires the five `upgrade_state_` codes, never emitted (U-4
  was not built).
- Workflow #378 (0.12.180, the coordinator's ruling of 12-20) retires `client_channel_refused`,
  `lab_tool_option_disabled` and `mcp_tier_retired`, never emitted (U-3 and U-6 were not built;
  [lab-two-entries.md](lab-two-entries.md) section 11), and with them `lab_module_not_installed`,
  `lab_module_option_disabled` and `lab_command_option_disabled`, never emitted either (the gate
  judges no Lab option and the authoring option only lists, lab-two-entries.md sections 2.5 and
  8.3).
- `pack_registry_loaded` carries `package_id` only (M-PKG). Its result is
  `PackLoaded{key, named_by_catalog?}` (U-1).
- U-0 registers the keys `channel` and `lab_option` and their vocabularies of the
  same names, whose sources are U-1's `RuntimeChannel` and `LabOption` (coordinator
  decision 2, 10-12).
- Each prefix belongs to one crate: `lab_tool_` is actingctl's (its existing
  `lab_tool_unavailable` is in it), `lab_command_` actinglab's, `lab_module_`
  runtime-host's.
- Not adopted: `pack_registry_unload_busy` (an unload never refuses a package in use)
  and `setup_lab_developer_conflict` (acsetup has no developer option).

**Codes of the UI** (the UI's table, U-5; listed here for the installer's contract):

| Code | Category | When | Values |
|---|---|---|---|
| `setup_lab_choice_required` | error | a headless upgrade of an old installation (`actinglab.exe` present, neither key in the configuration) without `--lab` | `operation` |
| `setup_lab_options_locked` | error | a `--commit-config` proposal changes a Lab option | `config_path` |
| `setup_lab_tool_source_missing` | error | the Lab-options-only path must place `actinglab.exe` and finds no Tools package of the installed release | `tag` |

**Registered by the slices that change the path**:

- U-4: the paths and texts of the upgrade-state refusals of section Upgrade state,
  Refusals; the codes and their domains are already registered.
- U-3: `lab_tool_unavailable` (registered by #378 A2a) changes its path: option tools
  now appear by option.

**Retired later** (status `retired` once the path changes; codes the catalog does not
hold yet are registered as retired then):

| Code | Retires at | `replaced_by` |
|---|---|---|
| `invalid_shutdown_origin` | retired by Workflow #434 LAB-6S1b (`retired_in` 0.12.58; U-6 planned it) | none: the Runtime takes the request (U-6 planned `channel_request_refused`, which LAB-6S3 emits by channel, not in place of this code) |
| `invalid_resource_authoring_origin`, `invalid_signature_origin`, `invalid_runtime_debug_origin` | retired by LAB-6S1b (0.12.58) | none, as above |
| `invalid_emulator_control_origin` | retired by LAB-6S1b (0.12.58) | none, as above (discovery, the self-check and the drill had the same gate) |
| `invalid_scheduling_pause_origin` | retired by LAB-6S1b (0.12.58) | none |
| `invalid_install_transition_origin` | retired by LAB-6S1b (0.12.58), before its kind | none; the host's `install_identity_required` stayed with the kind until LAB-6S4a |
| `invalid_agent_wake_test_origin` (Workflow #432 AGT-1b), `invalid_player_hold_origin` (Workflow #429 R-7a) | retired by LAB-6S1b (0.12.58) | none |
| `invalid_governance_origin` | retired with `DeclareGovernanceIdentity` by LAB-6S4a (`retired_in` 0.12.63); between LAB-6S1b and LAB-6S4a only the host's own check of the card emitted it | none |
| `invalid_agent_dispatcher_origin` | retired by LAB-6S1b (0.12.58) | none, as above |
| `governance_authority_required` | retired with `RecordApprovalDecision` by LAB-6S4a (`retired_in` 0.12.63) | none |
| `install_identity_required` | retired with `InstallTransition` by LAB-6S4a (`retired_in` 0.12.63; U-4 planned it) | none |
| `runtime_debug_origin_invalid`, `runtime_authoring_origin_invalid` | kept: U-6, which was to retire them, was not built; they are still the client's own check of a Lab session's envelope | none (U-6 planned `client_channel_refused`, retired in 0.12.180, never emitted) |
| `tier_not_enabled` | retired by Workflow #434 LAB-7 (`retired_in` 0.12.168; U-3 planned it) with the first MCP server and its tiers | none: the Lab's MCP server has no tiers (U-3 planned `lab_tool_option_disabled`) |
| `invalid_governance_identity_card` and the identity card's refusals | U-6 | none |

Kept: `invalid_client_origin` (the envelope's own check), `fact_origin_mixed` (a content
rule), `c4_client_source_unsupported` (C4). Since Workflow #434 LAB-6S1b
(contracts/lab-two-entries.md §2.4) `invalid_client_origin` is the one refusal of
`RuntimeRequest::validate()` that reads the envelope.

**Keys and vocabularies**: U-3, in the PR that deletes the MCP `Tier` enum, deletes the
key `required_tier` and the vocabulary `mcp_tier` (whose source is that enum), removes
the `mcp_blocker` token `server_tier` and adds the token `installer_lab_option`. If a
released snapshot holds them by then, they stay unused and lose their source, as #378's
rules decide. U-3 was not built ([lab-two-entries.md](lab-two-entries.md) section 11): Workflow
#434 LAB-7 (0.12.168) deleted the `Tier` enum with `actingctl mcp-serve`, the key and the
vocabulary stay without a source, and the token `installer_lab_option`, which only
`lab_tool_option_disabled` was to carry, was never added (that code is retired in 0.12.180).

## Hand-off to #383 AO-0

AO-0 registers every v0.12.0 persisted shape at once. From this model:

1. G14's two members: `channel` (vocabulary `channel`: `cli`, `mcp`, `ui`, `lab`) and
   the optional `via` (`mcp`, `ui`).
2. G14 action values: none new. `UpgradeState`, `LoadPack` and `UnloadPack` reuse the
   value AO-0 gives InstallTransition (suggested: the existing `runtime.action`; LAB-6S4a
   deletes `UpgradeState` and InstallTransition);
   `ClearKeptFolder` reuses `artifact.retention`.
3. The pack table's workbench record: key `host.pack_registry.<package_id>` (startup
   and prerequisite packages by configuration item, shape AO-0's); one record per load
   or unload; value = the entry after the change: `unloaded` with the request ids of
   the stopped runs, or `loaded` with its binding (`package_id`, `operation_id`,
   `yield_points`, optional `scheduled_execution{mode, package_path}`). No package
   digest.
4. Tag classification: `host.pack_registry.` in `ledger_observer.tag.reobserve_prefixes`
   (memory only).
5. The two Lab options in `actingd-config` revision 5, the one v0.12.0 raise;
   `config.parameters` reports them; not in #387 D1's editable set.
6. Not AO-0's: the upgrade-state marker on the owner-journal close record (U-1 reader,
   U-4 writer; `owner.lock` is not the ledger). The number stays so that references
   match the model.
7. Not AO-0's either (coordinator decision 2, 10-12): U-0 registers the vocabularies
   `channel` (`cli`, `mcp`, `ui`, `lab`; source `RuntimeChannel`, U-1) and
   `lab_option` (`authoring`, `debugging`; source `LabOption`, U-1) and the keys of
   the same names, which the codes above carry.

The persisted invariants this model keeps: the approval records' provenance
`(Governance, User, Ui)`, the structure of `Status`, and `ContainedTaskCancellationReason`
(an unload reuses `ClientRequested`).

## Wording handed to #386 SR-0

Wording only; no behaviour changes. Line numbers are those of the scheduling model
`rd-1009/sched/model-sched-rules.md` (v1.4.2). §14.2 of the interface model applies.

- Blackout rule: "the blackout and the gradual silence hold back only the requesters the
  Runtime starts itself; runs and operations that come through the Lab channel (option
  two) are always let through". Detection by requester kind is unchanged.
- T44, T45 (:1063-1064): the entry is "the Lab channel's option two (`run start`,
  `lab run`, and `ac_run_pack` forwarded to it)".
- :158, :612: "a direct run by a person, an agent or the Lab is an instruction" → "is a
  Lab option-two operation, let through".
- :606: "a manual reconnect self-check is an instruction, done" → "is a Lab option-two
  operation, done (it cannot be sent when the Lab or option two is not installed)".
- :616-619 (today's three direct-run entries, :618 "operator-tier `ac_run_pack`"): →
  "once the model lands, one entry: the Lab channel's option two: actinglab `run start`,
  `lab run`, and MCP `ac_run_pack` forwarded to it (no tiers)"; requester kinds and the
  blackout test unchanged.
- :1259 (G2's answer): "three entries" → "only Lab option two once the model lands".
- :738: "MCP `ac_pack_schedule_set` / `_get` (operator tier, like `ac_targets_set`)" →
  "MCP general tools (no tiers)"; the CLI splits into `pack-schedule set` and
  `pack-schedule get`.
- :721, :750: the resource-target write is a general instruction (§14.2): actingctl and
  MCP `ac_targets_set` (a general tool, three counters, with or without the Lab). It is
  still the first layer and acts on #308's selection and scoring; unchanged otherwise.
  (This replaces the model body's "actinglab `targets set` and MCP `ac_targets_set`
  (Lab option one)".)
- :734 (SR-11) and :797 (SR-5a), "origin exception … accepts (user, ui), (cli, cli),
  (agent, adapter)": → "general by key family: register the family as general in
  `fact_key_family` (`runtime-interface.md`, Instance fact key families); a mix is
  refused with `fact_origin_mixed`; after U-6 there is no envelope-source exception. A
  slice that lands before U-6 accepts (user, ui) and (cli, cli) in the meantime, like
  today's offset exception, and U-6 deletes it". MCP's general tools write `(Cli, Cli)`
  from U-6, so (agent, adapter) is not needed.
- T40 (SR-11), T21 (SR-5a): "the three counters are accepted; from U-6 the Lab channel is
  refused with `channel_request_refused`"; the mixing and validation half is unchanged.
- The new deferral code `pack_registry_not_loaded` enters the evaluation closure before
  `pack_schedule_closed`; `pack_registry_dispatch_withdrawn` enters the reason-code
  table (:916-918).

## Installer page (UI repository, U-5)

The specification the UI channel implements; the page's name, an English version and
its number in the step bar are settled with the UI channel.

- **Place**: a page between "0 location" and "1 install/upgrade". The choice joins the
  same installation or upgrade transaction: one new configuration generation, one
  restart through the upgrade state.
- **Content**: the page name, two checkboxes and the page's note line (which reports
  only why "next" failed). No consequences and no list of what an option opens (Alice:
  「以上勾选这个都不显示后果或操作，当做门槛」).
- **Labels**, verbatim:
  1. option one: 「我已安装智能体的harness，并且知晓智能体控制会有一些异常或我不想要的结果」
  2. option two: 「勾选此项即代表，我/智能体是调试者/我是高级用户，我/智能体知道我/智能体在做什么，我/智能体能判断我需要什么。」
- The two are independent and may both be ticked; ticking either installs the Lab
  (places `tools\actinglab.exe`); ticking neither does not install it.
- **Defaults**: a fresh install ticks neither; an upgrade preselects the installation's
  current options; the first upgrade of an installation that has neither key ticks
  neither.
- **Headless** (`--plan`, `--yes`): `--lab <none|authoring|debugging|authoring,debugging>`.
  A fresh install without it is `none`; an upgrade without it keeps the current options;
  the first upgrade of an old installation (`actinglab.exe` present, neither key)
  without it is refused with `setup_lab_choice_required`, changes nothing and lists
  `--lab` among the arguments still needed.
- **Developer channel**: only in the pwsh and bash one-click deployment scripts
  (`-Developer`, `--developer`). It bypasses every threshold by passing everything
  acsetup needs, both options included (`--lab authoring,debugging`), and says so in
  its own output and deployment record. Neither the installer's pages nor acsetup have a
  developer option.
- **Transaction**: place or retire `tools\actinglab.exe` (retire = move into the backup;
  root tools are never deleted); write the ticked keys (only `true`) into the new
  configuration generation, only when the target Runtime speaks `actingd-config` 5;
  restart through the upgrade state. Failure rolls back as today. acsetup writes the two
  keys through the installer, their only writer (Workflow #429 R-0; section Lab options).
- **Lab options only** (a new maintenance path, like "resource-only update"): page 0 →
  the Lab page → apply; close and start through the lifecycle (the upgrade state for a
  Runtime speaking install-control 2), holding the writer lock from before the close to
  after the start. `actinglab.exe` is needed only when going from no option to one, and
  comes only from the installed release's Tools package (`<root>\downloads\<installed
  tag>\`, a release folder the person gives, or online when the latest release is the
  installed tag), checked as at installation (`SHA256SUMS`, `MEMBERS.json` equal to the
  selected generation's, the zip's `BUILD-MANIFEST`); never the copy in the backup.
  Otherwise `setup_lab_tool_source_missing`, nothing changes.
- `--commit-config` refuses a proposal that changes either key
  (`setup_lab_options_locked`) and commits other changes as today.
- `actinglab.exe` becomes an optional member of the Tools installation.
- acsetup speaks install-control [0, 2] and uses only the upgrade state with a Runtime
  that speaks 2 (section Upgrade state, with its time limits and Fail Loud table).
- Every flow that closes the Runtime and starts it again holds `install\writer.lock` from
  before the close until after the start; `maintenance::Transaction::commit` takes the
  held writer.
- The console binds `ui` on both connections, sends request shutdown as today, and adds
  the new codes to its name table.

## Strength of the identity

- A channel is a declaration, not authentication: loopback, no credentials (the shared
  secret was ruled out on 09-15). Any local process can bind any channel. The gate
  prevents misuse (a script sending taps through the CLI, an MCP read connection sending
  a debug operation), not malice.
- The two Lab options are enforced by the Runtime, not by the frontends: a copied-back
  `actinglab.exe` is still refused. Only the installer changes them (acsetup's Lab
  transaction through it); editing a configuration generation by hand is not prevented.
- The installer page is a threshold, not authentication: its labels say "I/the agent",
  and whoever ticks counts.
- After U-6 the Runtime's identity rules are four, all by channel: option kinds only on
  the Lab channel and only with their option installed; general instructions only on the
  counters; the whole Lab channel closed when neither option is installed; external
  approvals on no channel. Approval records keep their provenance `(Governance, User,
  Ui)`.
